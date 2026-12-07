//! Discoverable passkey sign-in: `POST /auth/passkey/options` and `POST /auth/passkey/login`.
//!
//! An unknown credential, a handle of no account and a bad signature answer alike, 401 `bad_credentials`, after the
//! same public checks and one full verification each (assertion.rs); no row is locked before the signature is proved.
//! Only then does a transaction lock the account (403 `account_disabled` only to a proved key holder) and the passkey,
//! which must be as it was verified, and start the session. Passkey sign-in skips Turnstile, so autofill works, and
//! its session counts as unchecked (`turnstile_passed` false); like a password sign-in it is not a step-up.

use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, header};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use serde_json::Value;
use sha2::{Digest, Sha256};

use super::assertion::{self, AssertionJson, Handle};
use super::store::{Binding, State as Ceremony};
use super::stored::{Row, record_use};
use super::{NO_STORE, permit, relying_party, request_options};
use crate::account::password::log_attempt;
use crate::account::session::{insert_session, new_token};
use crate::account::{cookie, profile};
use crate::error::Refusal;
use crate::limit::{Check, ClientIp};
use crate::{ApiError, AppState};

/// The cookie that binds a sign-in ceremony to the browser that asked for it.
const CONTEXT: &str = "pk_ctx";

pub(crate) fn failed() -> ApiError {
    Refusal::BadCredentials.with("The passkey could not be verified.")
}

/// The browser's ceremony cookie, when it is one this API set (64 hex digits).
fn context(headers: &HeaderMap) -> Option<String> {
    cookie(headers, CONTEXT).filter(|c| c.len() == 64 && c.bytes().all(|b| b.is_ascii_hexdigit()))
}

pub(crate) async fn options(
    State(s): State<Arc<AppState>>,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    s.limits.passkey_options.check(ip)?;
    let rp = relying_party(&s)?;
    let context = match context(&headers) {
        Some(c) => c,
        None => crate::account::session::new_token()?,
    };
    let (challenge, state) = rp.webauthn.start_authentication(&[]);
    let id = s.ceremonies.anon.put(
        Binding::Browser(Sha256::digest(&context).into()),
        Ceremony::Login(state),
    )?;
    let secure = if rp.secure { "; Secure" } else { "" };
    let cookie = format!(
        "{CONTEXT}={context}; Path=/api/v1/auth/passkey; HttpOnly; SameSite=Lax; Max-Age={}{secure}",
        super::CEREMONY_TTL.as_secs()
    );
    let body = super::Ceremony {
        challenge_id: id,
        options: request_options(&challenge),
    };
    Ok((
        [NO_STORE, (header::SET_COOKIE, cookie.as_str())],
        Json(body),
    )
        .into_response())
}

#[derive(Deserialize)]
pub(crate) struct Login {
    pub(crate) challenge_id: String,
    pub(crate) credential: AssertionJson,
    /// keep the session for 30 days instead of 12 hours
    #[serde(default)]
    pub(crate) keep: bool,
}

/// Signs in with a passkey: the session cookie and the account's id.
pub(crate) async fn sign_in(
    s: &AppState,
    ip: std::net::IpAddr,
    headers: &HeaderMap,
    b: Login,
) -> Result<(String, i64), ApiError> {
    if let Err(limited) = s.limits.auth.check(ip) {
        if s.limits.auth_log.take(ip).is_ok() {
            eprintln!("warn: sign-in rate limited from {ip}");
        }
        return Err(limited.into());
    }
    let rp = relying_party(s)?;
    let _permit = permit(&s.ceremonies.anon_verify).await?;
    let binding = Binding::Browser(Sha256::digest(context(headers).ok_or_else(failed)?).into());
    let Ok(Ceremony::Login(state)) = s.ceremonies.anon.take(&b.challenge_id, &binding) else {
        return Err(failed());
    };
    let refused = |account: Option<&str>| {
        log_attempt("sign-in failed (passkey)", account, ip);
        failed()
    };
    // phase 1: nothing here depends on the database
    let a = assertion::check(
        rp,
        state.challenge.as_bytes(),
        &b.credential,
        Handle::Discover,
    )
    .map_err(|_| refused(None))?;
    // phase 2: an unlocked read, then exactly one full verification whatever it found
    let found: Option<(i64, String, i64, i32, Value)> = sqlx::query_as(
        "select u.id, lower(u.username), p.id, p.algorithm, p.passkey from user_passkeys p join users u on u.id = p.user_id
         where p.credential_id = $1 and u.webauthn_id = encode($2, 'hex')::uuid",
    )
    .bind(&a.credential_id)
    .bind(a.user_handle.as_deref())
    .fetch_optional(&s.pool)
    .await?;
    let row = found
        .as_ref()
        .map(|(_, _, id, algorithm, passkey)| Row::new(*id, *algorithm, passkey.clone()));
    let verified = assertion::verify_once(&a, row.as_ref())
        .map_err(|_| refused(found.as_ref().map(|(_, name, ..)| name.as_str())))?;
    // a verified assertion had a stored passkey to verify against
    let (Some((user_id, username, id, algorithm, passkey)), Some(stored)) =
        (found, row.and_then(|r| r.passkey))
    else {
        return Err(failed());
    };

    // phase 3: users, then user_passkeys, then sessions
    let mut tx = s.pool.begin().await?;
    let disabled: Option<bool> =
        sqlx::query_scalar("select disabled_at is not null from users where id = $1 for update")
            .bind(user_id)
            .fetch_optional(&mut *tx)
            .await?;
    match disabled {
        Some(false) => {}
        Some(true) => {
            log_attempt("sign-in refused (disabled, passkey)", Some(&username), ip);
            return Err(Refusal::AccountDisabled.into());
        }
        None => return Err(refused(Some(&username))),
    }
    // removed, or used by another sign-in, since it was read: the verified counter is no longer the stored one
    let now: Option<(i32, Value)> = sqlx::query_as(
        "select algorithm, passkey from user_passkeys where id = $1 and user_id = $2 for update",
    )
    .bind(id)
    .bind(user_id)
    .fetch_optional(&mut *tx)
    .await?;
    if now != Some((algorithm, passkey)) {
        return Err(refused(Some(&username)));
    }
    record_use(&mut tx, id, stored, &verified).await?;
    let cookie =
        insert_session(&mut tx, &new_token()?, user_id, b.keep, headers, ip, false).await?;
    tx.commit().await?;
    log_attempt("sign-in ok (passkey)", Some(&username), ip);
    Ok((cookie, user_id))
}

pub(crate) async fn login(
    State(s): State<Arc<AppState>>,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    Json(b): Json<Login>,
) -> Result<Response, ApiError> {
    let (cookie, id) = sign_in(&s, ip, &headers, b).await?;
    Ok((
        [(header::SET_COOKIE, cookie)],
        Json(profile::account(&s.pool, id).await?),
    )
        .into_response())
}
