//! Passkeys (WebAuthn): discoverable sign-in, registration and management in Settings, and the step-up
//! re-authentication that admin writes need (security review H4).
//!
//! Only ML-DSA-87, ML-DSA-65, ML-DSA-44, ES384 and RS256 are offered or accepted; no 256-bit elliptic curve is
//! (owner, 2026-12-07; cose.rs). `passkey-auth` issues challenges and verifies registrations after BoothDex's own
//! checks of the response (attest.rs); every assertion is checked by BoothDex alone, with exactly one full signature
//! verification (assertion.rs).
//!
//! The relying party is `SITE_URL`'s host. A `SITE_URL` on an IP address, or on plain HTTP anywhere but `localhost`,
//! turns passkeys off: their routes answer 503 `passkeys_unavailable`, and `GET /me/reauth` still answers.
//!
//! Ceremonies are kept in this process (store.rs): a restart ends them, and a second `api` replica needs sticky
//! routing.

pub(crate) mod assertion;
pub(crate) mod attest;
pub(crate) mod cbor;
pub(crate) mod cose;
pub(crate) mod login;
pub(crate) mod manage;
pub(crate) mod name;
pub(crate) mod reauth;
pub(crate) mod register;
pub(crate) mod step_up;
pub(crate) mod store;
pub(crate) mod stored;
pub(crate) mod vectors;

#[cfg(test)]
pub(crate) mod harness;
#[cfg(test)]
mod login_tests;
#[cfg(test)]
mod migration_tests;
#[cfg(test)]
mod parity_tests;
#[cfg(test)]
mod race_tests;
#[cfg(test)]
mod reauth_tests;
#[cfg(test)]
mod register_tests;
#[cfg(test)]
mod route_tests;
#[cfg(test)]
pub(crate) mod soft;

use std::time::Duration;

use serde::Serialize;
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::ApiError;
use crate::error::Refusal;
use crate::limit::RateLimited;

/// How long a ceremony's challenge lives, here and in the browser (`timeout`); `passkey-auth` refuses older ones too.
pub(crate) const CEREMONY_TTL: Duration = Duration::from_secs(300);
/// The most passkeys one account keeps.
pub(crate) const MAX_PASSKEYS: i64 = 20;
/// The request bodies that carry a credential: an ML-DSA-87 key or signature is under 7 KB as Base64URL.
pub(crate) const BODY_LIMIT: usize = 64 * 1024;

/// The relying party BoothDex is to the browser, from `SITE_URL`.
pub(crate) struct RelyingParty {
    pub(crate) webauthn: passkey_auth::Webauthn,
    pub(crate) rp_id: String,
    pub(crate) origin: String,
    pub(crate) rp_id_hash: [u8; 32],
    /// whether the ceremony cookie (`pk_ctx`) is `Secure`: the origin is HTTPS
    pub(crate) secure: bool,
}

impl RelyingParty {
    /// The relying party of `site_url`: an `https://` origin on a domain name, or `http://localhost`, with an optional
    /// port and no path, query or credentials. `None` for anything else, an IP address included.
    pub(crate) fn from_site_url(site_url: &str) -> Option<Self> {
        let (scheme, rest) = site_url.trim_end_matches('/').split_once("://")?;
        let host_port = rest.to_ascii_lowercase();
        if host_port.is_empty() || host_port.contains(['/', '?', '#', '@', '[', ']', '\\']) {
            return None;
        }
        let (host, port) = match host_port.split_once(':') {
            None => (host_port.as_str(), None),
            Some((h, p)) => {
                if p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()) {
                    return None;
                }
                let n = p.parse::<u16>().ok().filter(|&n| n > 0)?;
                (h, Some(n))
            }
        };
        let domain = !host.is_empty()
            && host.parse::<std::net::Ipv4Addr>().is_err()
            && host.split('.').all(|label| {
                !label.is_empty()
                    && label.len() <= 63
                    && label
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'-')
            });
        let default_port = match scheme {
            "https" if domain => 443,
            "http" if host == "localhost" => 80,
            _ => return None,
        };
        let origin = match port {
            Some(p) if p != default_port => format!("{scheme}://{host}:{p}"),
            _ => format!("{scheme}://{host}"),
        };
        let webauthn = passkey_auth::Webauthn::new(host, "BoothDex", &origin)
            .require_user_verification(true)
            .authenticator_attachment(passkey_auth::Attachment::Any)
            .strict_base64(true)
            .require_user_handle(false)
            .allow_ml_dsa(true)
            .allow_es384(true);
        Some(Self {
            webauthn,
            rp_id: host.to_owned(),
            rp_id_hash: Sha256::digest(host.as_bytes()).into(),
            secure: scheme == "https",
            origin,
        })
    }
}

/// The ceremonies in flight and the verifications that may run at once. Signed-out and signed-in traffic never share
/// either, so a flood of sign-in attempts cannot hold back an admin's step-up.
pub(crate) struct Ceremonies {
    /// discoverable sign-in, bound to the browser's `pk_ctx` cookie
    pub(crate) anon: store::Store,
    /// registration and step-up, bound to the account, the purpose and the session
    pub(crate) user: store::Store,
    /// `POST /auth/passkey/login` only
    pub(crate) anon_verify: tokio::sync::Semaphore,
    /// `POST /me/reauth` and `POST /me/passkeys` only
    pub(crate) auth_verify: tokio::sync::Semaphore,
}

impl Default for Ceremonies {
    fn default() -> Self {
        Self {
            anon: store::Store::new(2048, None),
            user: store::Store::new(2048, Some(8)),
            anon_verify: tokio::sync::Semaphore::new(16),
            auth_verify: tokio::sync::Semaphore::new(16),
        }
    }
}

/// A verification permit from `pool`, or a 429 after a second of waiting.
pub(crate) async fn permit(
    pool: &tokio::sync::Semaphore,
) -> Result<tokio::sync::SemaphorePermit<'_>, RateLimited> {
    tokio::time::timeout(Duration::from_secs(1), pool.acquire())
        .await
        .ok()
        .and_then(Result::ok)
        .ok_or(RateLimited::after(1))
}

/// The relying party, or 503 `passkeys_unavailable` while `SITE_URL` allows none.
pub(crate) fn relying_party(s: &crate::AppState) -> Result<&RelyingParty, ApiError> {
    s.webauthn
        .as_ref()
        .ok_or(Refusal::PasskeysUnavailable.into())
}

/// What an options route answers: the ceremony's id, which the finishing request names, and the WebAuthn options
/// as `PublicKeyCredential.parseCreationOptionsFromJSON` or `parseRequestOptionsFromJSON` read them.
#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct Ceremony {
    pub(crate) challenge_id: String,
    /// `PublicKeyCredentialCreationOptionsJSON` or `PublicKeyCredentialRequestOptionsJSON`
    #[cfg_attr(test, ts(type = "Record<string, unknown>"))]
    pub(crate) options: Value,
}

/// `PublicKeyCredentialRequestOptionsJSON` for a sign-in or step-up challenge.
pub(crate) fn request_options(challenge: &passkey_auth::AuthenticationChallenge) -> Value {
    let mut options = serde_json::to_value(challenge).expect("a challenge serialises");
    options["timeout"] = (CEREMONY_TTL.as_secs() * 1000).into();
    options
}

/// `Cache-Control: no-store`, which every options answer carries: a challenge is good for one ceremony.
pub(crate) const NO_STORE: (axum::http::HeaderName, &str) =
    (axum::http::header::CACHE_CONTROL, "no-store");

#[cfg(test)]
mod tests {
    use super::RelyingParty;

    #[test]
    fn the_relying_party_is_site_urls_domain() {
        let rp =
            |url: &str| RelyingParty::from_site_url(url).map(|rp| (rp.rp_id, rp.origin, rp.secure));
        assert_eq!(
            rp("https://BoothDex.dev/"),
            Some(("boothdex.dev".into(), "https://boothdex.dev".into(), true))
        );
        assert_eq!(
            rp("https://boothdex.dev:443"),
            Some(("boothdex.dev".into(), "https://boothdex.dev".into(), true))
        );
        assert_eq!(
            rp("https://boothdex.dev:8443"),
            Some((
                "boothdex.dev".into(),
                "https://boothdex.dev:8443".into(),
                true
            ))
        );
        assert_eq!(
            rp("http://localhost:80"),
            Some(("localhost".into(), "http://localhost".into(), false))
        );
        assert_eq!(
            rp("http://localhost:3000"),
            Some(("localhost".into(), "http://localhost:3000".into(), false))
        );
        for off in [
            "http://127.0.0.1:3000",
            "https://192.0.2.1",
            "https://[2001:db8::1]",
            "http://boothdex.dev",
            "https://boothdex.dev/app",
            "https://user@boothdex.dev",
            "https://boothdex..dev",
            "https://boothdex.dev:",
            "https://boothdex.dev:0",
            "https://boothdex.dev:65536",
            "ftp://boothdex.dev",
            "",
        ] {
            assert!(rp(off).is_none(), "{off}");
        }
    }
}
