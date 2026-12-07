//! Assertions (sign-in and step-up), checked by BoothDex alone in two phases.
//!
//! `check` reads everything public in the response against the ceremony before any database lookup, so its answer
//! does not depend on whether an account or credential exists (WebAuthn-3 §7.2: type, ids, clientDataJSON's type,
//! challenge and origin, no cross-origin, rpIdHash, UP, UV, no attested credential data, BE/BS). `verify_once` then
//! runs exactly one full signature verification, the stored key's when everything fits and otherwise the dummy of the
//! signature's shape (vectors.rs), and only after a valid signature checks the counter and the backup eligibility.

use serde::Deserialize;
use serde_json::Value;
use sha2::{Digest, Sha256};

use super::RelyingParty;
use super::stored::{Row, b64url, credential_id};

const UP: u8 = 0x01;
const UV: u8 = 0x04;
const BE: u8 = 0x08;
const BS: u8 = 0x10;
const AT: u8 = 0x40;
const ED: u8 = 0x80;
/// Longer than any clientDataJSON a browser writes.
const MAX_CLIENT_DATA: usize = 4096;
/// The longest signature an allowed algorithm makes: ML-DSA-87's.
const MAX_SIGNATURE: usize = 4627;

/// `PublicKeyCredential.toJSON()` of an assertion (WebAuthn-3 `AuthenticationResponseJSON`). Fields BoothDex does not
/// read (`authenticatorAttachment`, `clientExtensionResults`) are ignored.
#[derive(Clone, Debug, Deserialize)]
pub(crate) struct AssertionJson {
    pub(crate) id: String,
    #[serde(rename = "rawId", default)]
    pub(crate) raw_id: Option<String>,
    #[serde(rename = "type")]
    pub(crate) kind: String,
    pub(crate) response: AssertionResponseJson,
}

#[derive(Clone, Debug, Deserialize)]
pub(crate) struct AssertionResponseJson {
    #[serde(rename = "clientDataJSON")]
    pub(crate) client_data_json: String,
    #[serde(rename = "authenticatorData")]
    pub(crate) authenticator_data: String,
    pub(crate) signature: String,
    #[serde(rename = "userHandle", default)]
    pub(crate) user_handle: Option<String>,
}

/// What the user handle must be.
pub(crate) enum Handle<'a> {
    /// discoverable sign-in: present, a 16-byte `users.webauthn_id`
    Discover,
    /// step-up of a known account: absent, or this handle
    Expect(&'a [u8]),
}

/// An assertion whose public parts passed `check`.
#[derive(Debug)]
pub(crate) struct Assertion {
    pub(crate) credential_id: Vec<u8>,
    pub(crate) user_handle: Option<Vec<u8>>,
    /// `authenticatorData || SHA-256(clientDataJSON)`, what the authenticator signed
    signed: Vec<u8>,
    signature: Vec<u8>,
    sign_count: u32,
    backup_eligible: bool,
    backup_state: bool,
}

/// An assertion that failed; every failure answers the same.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Rejected;

fn ensure(ok: bool) -> Result<(), Rejected> {
    if ok { Ok(()) } else { Err(Rejected) }
}

/// Phase 1: the response's public parts against the ceremony's `challenge`.
pub(crate) fn check(
    rp: &RelyingParty,
    challenge: &[u8],
    json: &AssertionJson,
    handle: Handle<'_>,
) -> Result<Assertion, Rejected> {
    ensure(json.kind == "public-key" && json.raw_id.as_ref().is_none_or(|raw| *raw == json.id))?;
    let credential_id = credential_id(&json.id).ok_or(Rejected)?;
    let r = &json.response;

    let client_data = b64url(&r.client_data_json)
        .filter(|c| c.len() <= MAX_CLIENT_DATA)
        .ok_or(Rejected)?;
    let fields: Value = serde_json::from_slice(&client_data).map_err(|_| Rejected)?;
    ensure(fields["type"] == "webauthn.get")?;
    ensure(
        fields["challenge"]
            .as_str()
            .and_then(b64url)
            .is_some_and(|c| c == challenge),
    )?;
    ensure(fields["origin"] == rp.origin.as_str())?;
    ensure(
        matches!(fields.get("crossOrigin"), None | Some(Value::Bool(false)))
            && fields.get("topOrigin").is_none(),
    )?;

    let auth_data = b64url(&r.authenticator_data).ok_or(Rejected)?;
    ensure(auth_data.len() >= 37 && auth_data[..32] == rp.rp_id_hash)?;
    let flags = auth_data[32];
    ensure(flags & UP != 0 && flags & UV != 0 && flags & AT == 0)?;
    ensure(flags & BS == 0 || flags & BE != 0)?;
    // extensions, when flagged, are one CBOR map and the end of the data; nothing else may follow the 37 bytes
    let rest = &auth_data[37..];
    ensure(if flags & ED != 0 {
        matches!(
            super::cbor::decode_all(rest),
            Ok(super::cbor::Value::Map(_))
        )
    } else {
        rest.is_empty()
    })?;
    let sign_count = u32::from_be_bytes(auth_data[33..37].try_into().unwrap());

    let signature = b64url(&r.signature)
        .filter(|s| (1..=MAX_SIGNATURE).contains(&s.len()))
        .ok_or(Rejected)?;
    let user_handle = match &r.user_handle {
        Some(h) => Some(b64url(h).ok_or(Rejected)?),
        None => None,
    };
    match handle {
        Handle::Discover => ensure(user_handle.as_ref().is_some_and(|h| h.len() == 16))?,
        Handle::Expect(expected) => ensure(user_handle.as_deref().is_none_or(|h| h == expected))?,
    }

    let signed = [&auth_data[..], &Sha256::digest(&client_data)[..]].concat();
    Ok(Assertion {
        credential_id,
        user_handle,
        signed,
        signature,
        sign_count,
        backup_eligible: flags & BE != 0,
        backup_state: flags & BS != 0,
    })
}

/// What a verified assertion changes in the stored passkey.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Verified {
    pub(crate) counter: u32,
    pub(crate) backup_state: bool,
}

/// Phase 2: exactly one full verification. `row` is the stored credential the assertion names, `None` when the lookup
/// found none. Any row that does not fit (unreadable, its key not of its `algorithm`, a signature of another shape or
/// one that fails a pre-arithmetic check) runs the dummy instead and fails.
pub(crate) fn verify_once(a: &Assertion, row: Option<&Row>) -> Result<Verified, Rejected> {
    let stored = row.and_then(|row| row.passkey.as_ref().map(|p| (row, p)));
    let real = stored
        .and_then(|(row, p)| p.key(row.algorithm))
        .and_then(|key| key.prepare(&a.signature));
    let Some(real) = real else {
        super::vectors::dummy(a.signature.len()).run(&a.signed);
        return Err(Rejected);
    };
    ensure(real.run(&a.signed))?;
    let (_, stored) = stored.ok_or(Rejected)?;
    // WebAuthn-3 §7.2 steps 17 and 22: BE never changes; a counter that either side reports must grow
    ensure(a.backup_eligible == stored.backup_eligible)?;
    ensure((a.sign_count == 0 && stored.counter == 0) || a.sign_count > stored.counter)?;
    Ok(Verified {
        counter: a.sign_count,
        backup_state: a.backup_state,
    })
}

#[cfg(test)]
#[path = "assertion_tests.rs"]
mod tests;
