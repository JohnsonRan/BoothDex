//! BoothDex's checks of a new credential before `passkey_auth::finish_registration` sees it.
//!
//! Only `none` attestation with an empty statement is taken, so no certificate or self-attestation signature, of any
//! curve, is ever verified. The credential id in the attested data must be the response's id, the transports a short
//! list of known tokens, and the public key one of the allowed algorithms in its exact canonical form (cose.rs); that
//! form is what BoothDex stores.

use serde::Deserialize;

use super::cbor::{self, Value};
use super::cose::{self, CoseError, PublicKey};
use super::stored::{b64url, credential_id};

/// The transports WebAuthn-3 defines (`AuthenticatorTransport`).
const TRANSPORTS: [&str; 6] = ["usb", "nfc", "ble", "smart-card", "hybrid", "internal"];
/// Longer than an attestation object with an ML-DSA-87 key and extensions.
const MAX_ATTESTATION: usize = 8192;
const AT: u8 = 0x40;
const ED: u8 = 0x80;

/// `PublicKeyCredential.toJSON()` of a new credential (WebAuthn-3 `RegistrationResponseJSON`); fields BoothDex does not
/// read are ignored.
#[derive(Clone, Debug, Deserialize)]
pub(crate) struct RegistrationJson {
    pub(crate) id: String,
    #[serde(rename = "rawId", default)]
    pub(crate) raw_id: Option<String>,
    #[serde(rename = "type")]
    pub(crate) kind: String,
    pub(crate) response: RegistrationResponseJson,
}

#[derive(Clone, Debug, Deserialize)]
pub(crate) struct RegistrationResponseJson {
    #[serde(rename = "clientDataJSON")]
    pub(crate) client_data_json: String,
    #[serde(rename = "attestationObject")]
    pub(crate) attestation_object: String,
    #[serde(default)]
    pub(crate) transports: Option<Vec<String>>,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Refused {
    /// 400 `bad_request`
    Malformed,
    /// 400 `unsupported_passkey_algorithm`: a key of an algorithm outside `ALLOWED_COSE_ALGS`
    Unsupported,
}

/// A credential that passed BoothDex's checks, and what `finish_registration` still verifies.
pub(crate) struct Checked {
    pub(crate) key: PublicKey,
    pub(crate) credential_id: Vec<u8>,
    pub(crate) transports: Vec<String>,
    pub(crate) response: passkey_auth::RegistrationResponse,
}

fn ensure(ok: bool) -> Result<(), Refused> {
    if ok { Ok(()) } else { Err(Refused::Malformed) }
}

pub(crate) fn check(json: &RegistrationJson) -> Result<Checked, Refused> {
    ensure(json.kind == "public-key" && json.raw_id.as_ref().is_none_or(|raw| *raw == json.id))?;
    let id = credential_id(&json.id).ok_or(Refused::Malformed)?;
    let transports = json.response.transports.clone().unwrap_or_default();
    let unique = transports
        .iter()
        .enumerate()
        .all(|(i, t)| !transports[..i].contains(t));
    ensure(
        transports.len() <= TRANSPORTS.len()
            && unique
            && transports.iter().all(|t| TRANSPORTS.contains(&t.as_str())),
    )?;

    let attestation = b64url(&json.response.attestation_object)
        .filter(|a| a.len() <= MAX_ATTESTATION)
        .ok_or(Refused::Malformed)?;
    let object = cbor::decode_all(&attestation).map_err(|_| Refused::Malformed)?;
    let Value::Map(fields) = &object else {
        return Err(Refused::Malformed);
    };
    ensure(fields.len() == 3)?;
    ensure(object.get(&Value::Text("fmt")) == Some(&Value::Text("none")))?;
    ensure(object.get(&Value::Text("attStmt")) == Some(&Value::Map(Vec::new())))?;
    let Some(Value::Bytes(auth_data)) = object.get(&Value::Text("authData")) else {
        return Err(Refused::Malformed);
    };

    // rpIdHash 32, flags 1, signCount 4, AAGUID 16, credentialIdLength 2, credentialId, credentialPublicKey, extensions
    ensure(auth_data.len() >= 55 && auth_data[32] & AT != 0)?;
    let id_len = usize::from(u16::from_be_bytes([auth_data[53], auth_data[54]]));
    let rest = auth_data.get(55..).ok_or(Refused::Malformed)?;
    ensure(id_len == id.len() && rest.len() > id_len && rest[..id_len] == id[..])?;
    let (_, key_len) = cbor::decode(&rest[id_len..]).map_err(|_| Refused::Malformed)?;
    let key = cose::parse(&rest[id_len..id_len + key_len]).map_err(|e| match e {
        CoseError::Unsupported => Refused::Unsupported,
        CoseError::Malformed => Refused::Malformed,
    })?;
    let after = &rest[id_len + key_len..];
    ensure(if auth_data[32] & ED != 0 {
        matches!(cbor::decode_all(after), Ok(Value::Map(_)))
    } else {
        after.is_empty()
    })?;

    let response = passkey_auth::RegistrationResponse {
        id: json.id.clone(),
        transports: transports.clone(),
        attestation_object: json.response.attestation_object.clone(),
        client_data_json: json.response.client_data_json.clone(),
    };
    Ok(Checked {
        key,
        credential_id: id,
        transports,
        response,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::account::passkey::cose::{ES384, ML_DSA_44};
    use crate::account::passkey::soft::{AT as AT_FLAG, Authenticator, Key, UP, UV};
    use crate::account::passkey::stored::to_b64url;

    const ORIGIN: &str = "https://boothdex.test";

    fn options() -> serde_json::Value {
        serde_json::json!({ "challenge": "AAAA", "user": { "id": "AQIDBAUGBwgJCgsMDQ4PEA" } })
    }

    fn checked(json: serde_json::Value) -> Result<Checked, Refused> {
        check(&serde_json::from_value(json).unwrap())
    }

    #[test]
    fn every_allowed_algorithm_passes_with_its_canonical_key() {
        for mut a in crate::account::passkey::soft::every_allowed(ORIGIN) {
            let c = checked(a.register(&options()))
                .unwrap_or_else(|e| panic!("{}: {e:?}", a.key.alg()));
            assert_eq!(c.key.canonical(), a.key.cose());
            assert_eq!(
                (c.credential_id, c.transports),
                (
                    a.credential_id.clone(),
                    vec!["internal".to_owned(), "hybrid".to_owned()]
                )
            );
        }
    }

    #[test]
    fn a_256_bit_curve_is_unsupported_before_anything_is_verified() {
        for key in [Key::es256(), Key::ed25519()] {
            let mut a = Authenticator::new(key, ORIGIN);
            assert_eq!(
                checked(a.register(&options())).err(),
                Some(Refused::Unsupported)
            );
        }
    }

    #[test]
    fn only_none_attestation_with_an_empty_statement_passes() {
        let mut a = Authenticator::new(Key::ml_dsa(ML_DSA_44, 9), ORIGIN);
        let client_data = a.client_data("webauthn.create", "AAAA");
        let auth_data = a.auth_data(UP | UV | AT_FLAG, Some(&a.key.cose()));
        // {"sig": h'00'} and {"alg": -7, "sig": h'00'}
        let statements: [(&str, &[u8]); 4] = [
            ("packed", &[0xa0]),
            ("fido-u2f", &[0xa0]),
            ("none", &[0xa1, 0x63, b's', b'i', b'g', 0x41, 0x00]),
            (
                "packed",
                &[
                    0xa2, 0x63, b'a', b'l', b'g', 0x26, 0x63, b's', b'i', b'g', 0x41, 0x00,
                ],
            ),
        ];
        for (fmt, statement) in statements {
            let json = a.registration_json(
                &client_data,
                &Authenticator::attestation(fmt, statement, &auth_data),
            );
            assert_eq!(checked(json).err(), Some(Refused::Malformed), "{fmt}");
        }
        assert!(checked(a.register(&options())).is_ok());
    }

    #[test]
    fn the_credential_and_its_key_are_exactly_what_was_attested() {
        let mut a = Authenticator::new(Key::es384(7), ORIGIN);
        let good = a.register(&options());
        let with = |path: &str, value: serde_json::Value| {
            let mut json = good.clone();
            *json.pointer_mut(path).unwrap() = value;
            checked(json).err()
        };
        // an id other than the attested one, as `id` and `rawId` alike
        let other = to_b64url(&[9; 32]);
        let mut json = good.clone();
        (json["id"], json["rawId"]) = (other.clone().into(), other.into());
        assert_eq!(checked(json).err(), Some(Refused::Malformed));
        assert_eq!(with("/rawId", "AQ".into()), Some(Refused::Malformed));
        assert_eq!(with("/type", "password".into()), Some(Refused::Malformed));
        assert_eq!(
            with("/response/transports", serde_json::json!(["usb", "usb"])),
            Some(Refused::Malformed)
        );
        assert_eq!(
            with(
                "/response/transports",
                serde_json::json!(["carrier-pigeon"])
            ),
            Some(Refused::Malformed)
        );
        assert_eq!(
            with(
                "/response/transports",
                serde_json::json!([
                    "usb",
                    "nfc",
                    "ble",
                    "smart-card",
                    "hybrid",
                    "internal",
                    "usb"
                ])
            ),
            Some(Refused::Malformed)
        );

        // the key: a label too many, labels out of canonical order, bytes after the key
        let cose = a.key.cose();
        let mut extra = cose.clone();
        extra[0] += 1;
        extra.extend([0x24, 0x00]); // -5: 0
        let mut reordered = vec![0xa5];
        reordered.extend(&cose[3..5]); // -1: 2 (crv) first
        reordered.extend(&cose[1..3]);
        reordered.extend(&cose[5..]);
        for (what, key, tail) in [
            ("extra label", extra, vec![]),
            ("order", reordered, vec![]),
            ("trailing", cose.clone(), vec![0x00]),
        ] {
            let auth_data = [a.auth_data(UP | UV | AT_FLAG, Some(&key)), tail].concat();
            let json = a.registration_json(
                &a.client_data("webauthn.create", "AAAA"),
                &Authenticator::attestation("none", &[0xa0], &auth_data),
            );
            assert_eq!(checked(json).err(), Some(Refused::Malformed), "{what}");
        }
        assert!(checked(good).is_ok());
        assert_eq!(cose::parse(&cose).unwrap().alg(), ES384);
    }
}
