//! A passkey as `user_passkeys` keeps it, and the strict unpadded Base64URL every WebAuthn field and passkey id uses.

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::cose::{self, ALLOWED_COSE_ALGS, PublicKey};

/// The longest credential id WebAuthn allows (WebAuthn-3 §7.1 step 26).
pub(crate) const MAX_CREDENTIAL_ID: usize = 1023;

/// Unpadded Base64URL only, and only its canonical form: the decoded bytes must encode back to `s`, so the unused low
/// bits of the last character are zero.
pub(crate) fn b64url(s: &str) -> Option<Vec<u8>> {
    let bytes = URL_SAFE_NO_PAD.decode(s).ok()?;
    (URL_SAFE_NO_PAD.encode(&bytes) == s).then_some(bytes)
}

pub(crate) fn to_b64url(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

/// A credential id from a path or a request: canonical Base64URL of 1 to 1023 bytes.
pub(crate) fn credential_id(s: &str) -> Option<Vec<u8>> {
    b64url(s).filter(|id| (1..=MAX_CREDENTIAL_ID).contains(&id.len()))
}

/// The `passkey` column. Both backup flags are known for every credential BoothDex stored, so neither is optional:
/// an assertion that changes `backup_eligible` is refused.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct StoredPasskey {
    /// the canonical public COSE key (cose.rs `PublicKey::canonical`), Base64URL
    pub(crate) public_key_cose: String,
    /// Base64URL
    pub(crate) aaguid: String,
    pub(crate) counter: u32,
    pub(crate) transports: Vec<String>,
    pub(crate) backup_eligible: bool,
    pub(crate) backup_state: bool,
}

impl StoredPasskey {
    /// The stored value, or `None` when it is not one BoothDex writes.
    pub(crate) fn read(passkey: Value) -> Option<Self> {
        serde_json::from_value(passkey).ok()
    }

    /// The public key, only when it parses, is one of the allowed algorithms and is the algorithm of the row's
    /// `algorithm` column: anything else fails closed, whatever the database holds.
    pub(crate) fn key(&self, algorithm: i32) -> Option<PublicKey> {
        let key = cose::parse(&b64url(&self.public_key_cose)?).ok()?;
        (key.alg() == i64::from(algorithm) && ALLOWED_COSE_ALGS.contains(&key.alg())).then_some(key)
    }

    pub(crate) fn json(&self) -> Value {
        serde_json::to_value(self).expect("a passkey serialises")
    }
}

/// A row of `user_passkeys` as the assertion checks read it.
#[derive(Clone, Debug)]
pub(crate) struct Row {
    pub(crate) id: i64,
    pub(crate) algorithm: i32,
    pub(crate) passkey: Option<StoredPasskey>,
}

impl Row {
    pub(crate) fn new(id: i64, algorithm: i32, passkey: Value) -> Self {
        Self {
            id,
            algorithm,
            passkey: StoredPasskey::read(passkey),
        }
    }
}

/// Stores what a verified assertion changed: the counter, the backup state and when the passkey was last used.
pub(crate) async fn record_use(
    conn: &mut sqlx::PgConnection,
    id: i64,
    mut passkey: StoredPasskey,
    verified: &super::assertion::Verified,
) -> Result<(), sqlx::Error> {
    passkey.counter = verified.counter;
    passkey.backup_state = verified.backup_state;
    sqlx::query(
        "update user_passkeys set passkey = $2, backed_up = $3, last_used_at = now() where id = $1",
    )
    .bind(id)
    .bind(passkey.json())
    .bind(passkey.backup_state)
    .execute(conn)
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_canonical_unpadded_base64url_reads() {
        assert_eq!(b64url("AQI"), Some(vec![1, 2]));
        // padded, standard alphabet, and a last character with non-zero unused bits
        for bad in ["AQI=", "+/8", "AQJ", "A"] {
            assert_eq!(b64url(bad), None, "{bad}");
        }
        assert_eq!(credential_id(""), None);
        assert_eq!(
            credential_id(&to_b64url(&[7; MAX_CREDENTIAL_ID])).map(|id| id.len()),
            Some(MAX_CREDENTIAL_ID)
        );
        assert_eq!(credential_id(&to_b64url(&[7; MAX_CREDENTIAL_ID + 1])), None);
    }

    #[test]
    fn a_stored_passkey_has_every_field_and_no_other() {
        let full = serde_json::json!({ "public_key_cose": "", "aaguid": "", "counter": 0, "transports": [], "backup_eligible": true, "backup_state": false });
        assert!(StoredPasskey::read(full.clone()).is_some());
        let mut missing = full.clone();
        missing.as_object_mut().unwrap().remove("backup_state");
        assert!(StoredPasskey::read(missing).is_none());
        let mut extra = full;
        extra["backup_eligible"] = Value::Null;
        assert!(StoredPasskey::read(extra).is_none());
    }
}
