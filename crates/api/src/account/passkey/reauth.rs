//! `/me/reauth`: the session's step-up status, and the step-up itself (step_up.rs), by passkey or, while the account
//! has no passkey, by password. Either rotates the session's token in place and answers the new status.

use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, header};
use axum::response::{IntoResponse, Response};
use passkey_auth::{CosePublicKey, CredentialId, PasskeyCredential};
use serde::Deserialize;
use serde_json::Value;

use super::assertion::{self, AssertionJson, Handle};
use super::login::failed;
use super::step_up::{self, FRESH, Method, ReauthMethod, ReauthStatus};
use super::store::{Binding, Purpose, State as Ceremony};
use super::stored::{Row, StoredPasskey, record_use};
use super::{NO_STORE, permit, relying_party, request_options};
use crate::account::password::check_own_password;
use crate::account::{cookie_token, require_user, token_hash};
use crate::error::Refusal;
use crate::limit::ClientIp;
use crate::{ApiError, AppState};

pub(crate) async fn status(
    State(s): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Result<Json<ReauthStatus>, ApiError> {
    let u = require_user(&s, &headers).await?;
    Ok(Json(step_up::status(&s, &headers, u.id).await?))
}

/// The session's token hash, from the cookie `require_user` accepted.
fn session(headers: &HeaderMap) -> Result<Vec<u8>, ApiError> {
    Ok(token_hash(
        &cookie_token(headers).ok_or(Refusal::SignInRequired)?,
    ))
}

/// A step-up challenge for the account's passkeys, which are the only ones the assertion may use.
pub(crate) async fn options(
    State(s): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let u = require_user(&s, &headers).await?;
    let rp = relying_party(&s)?;
    let handle: Vec<u8> =
        sqlx::query_scalar("select uuid_send(webauthn_id) from users where id = $1")
            .bind(u.id)
            .fetch_one(&s.pool)
            .await?;
    let rows: Vec<(Vec<u8>, Value)> = sqlx::query_as("select credential_id, passkey from user_passkeys where user_id = $1 order by created_at, id")
        .bind(u.id)
        .fetch_all(&s.pool)
        .await?;
    if rows.is_empty() {
        return Err(Refusal::NoPasskeys.into());
    }
    let credentials: Vec<PasskeyCredential> = rows
        .into_iter()
        .map(|(id, passkey)| {
            let mut c = PasskeyCredential::new(CredentialId(id), CosePublicKey(Vec::new()), 0);
            c.transports = StoredPasskey::read(passkey)
                .map(|p| p.transports)
                .unwrap_or_default();
            c
        })
        .collect();
    let (challenge, state) = rp
        .webauthn
        .start_authentication_with_creds_for_user(&handle, &credentials);
    let binding = Binding::Session {
        purpose: Purpose::Reauth,
        user_id: u.id,
        session: session(&headers)?,
    };
    let id = s.ceremonies.user.put(binding, Ceremony::Reauth(state))?;
    Ok((
        [NO_STORE],
        Json(super::Ceremony {
            challenge_id: id,
            options: request_options(&challenge),
        }),
    )
        .into_response())
}

#[derive(Deserialize)]
pub(crate) struct Finish {
    pub(crate) challenge_id: String,
    pub(crate) credential: AssertionJson,
}

fn stepped_up(
    cookie: String,
    method: ReauthMethod,
    passkeys_available: bool,
    at: chrono::DateTime<chrono::Utc>,
) -> Response {
    let has_passkeys = method == ReauthMethod::Passkey;
    let status = ReauthStatus {
        method,
        has_passkeys,
        passkeys_available,
        fresh: true,
        fresh_until: Some(at + FRESH),
    };
    ([(header::SET_COOKIE, cookie)], Json(status)).into_response()
}

/// Steps the session up with one of the passkeys the options listed.
pub(crate) async fn finish(
    State(s): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(b): Json<Finish>,
) -> Result<Response, ApiError> {
    let u = require_user(&s, &headers).await?;
    let rp = relying_party(&s)?;
    let session = session(&headers)?;
    let _permit = permit(&s.ceremonies.auth_verify).await?;
    let binding = Binding::Session {
        purpose: Purpose::Reauth,
        user_id: u.id,
        session: session.clone(),
    };
    let Ok(Ceremony::Reauth(state)) = s.ceremonies.user.take(&b.challenge_id, &binding) else {
        return Err(failed());
    };
    let handle = state.user_handle.clone().unwrap_or_default();
    let a = assertion::check(
        rp,
        state.challenge.as_bytes(),
        &b.credential,
        Handle::Expect(&handle),
    )
    .map_err(|_| failed())?;
    // a passkey added after the options were issued is not one they offered
    if !state
        .allow_credentials
        .iter()
        .any(|c| c.as_bytes() == a.credential_id.as_slice())
    {
        return Err(failed());
    }

    let mut tx = s.pool.begin().await?;
    let live: Option<i64> =
        sqlx::query_scalar("select id from users where id = $1 and disabled_at is null for update")
            .bind(u.id)
            .fetch_optional(&mut *tx)
            .await?;
    if live.is_none() {
        return Err(Refusal::SignInRequired.into());
    }
    let row: Option<(i64, i32, Value)> = sqlx::query_as("select id, algorithm, passkey from user_passkeys where user_id = $1 and credential_id = $2 for update")
        .bind(u.id)
        .bind(&a.credential_id)
        .fetch_optional(&mut *tx)
        .await?;
    let row = row.map(|(id, algorithm, passkey)| Row::new(id, algorithm, passkey));
    let verified = assertion::verify_once(&a, row.as_ref()).map_err(|_| failed())?;
    let Some(Row {
        id,
        passkey: Some(stored),
        ..
    }) = row
    else {
        return Err(failed());
    };
    let (cookie, at) = step_up::rotate(&mut tx, &session, u.id, Method::Passkey)
        .await?
        .ok_or(Refusal::SignInRequired)?;
    record_use(&mut tx, id, stored, &verified).await?;
    tx.commit().await?;
    Ok(stepped_up(cookie, ReauthMethod::Passkey, true, at))
}

#[derive(Deserialize)]
pub(crate) struct Password {
    pub(crate) password: String,
}

async fn has_passkeys(conn: impl sqlx::PgExecutor<'_>, user_id: i64) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar("select exists (select 1 from user_passkeys where user_id = $1)")
        .bind(user_id)
        .fetch_one(conn)
        .await
}

/// Steps the session up with the password, only while the account has no passkey: an account with one is refused,
/// whether or not this site offers passkeys, so a password never stands in for them.
pub(crate) async fn password(
    State(s): State<Arc<AppState>>,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    Json(b): Json<Password>,
) -> Result<Response, ApiError> {
    let u = require_user(&s, &headers).await?;
    let session = session(&headers)?;
    if has_passkeys(&s.pool, u.id).await? {
        return Err(Refusal::PasskeyReauthRequired.into());
    }
    let checked = check_own_password(&s, ip, u.id, b.password, Refusal::WrongPassword).await?;
    let mut tx = s.pool.begin().await?;
    let hash: Option<String> = sqlx::query_scalar(
        "select password_hash from users where id = $1 and disabled_at is null for update",
    )
    .bind(u.id)
    .fetch_optional(&mut *tx)
    .await?;
    // changed by a reset or another session while the hash ran
    if hash.as_deref() != Some(checked.as_str()) {
        return Err(Refusal::WrongPassword.into());
    }
    if has_passkeys(&mut *tx, u.id).await? {
        return Err(Refusal::PasskeyReauthRequired.into());
    }
    let (cookie, at) = step_up::rotate(&mut tx, &session, u.id, Method::Password)
        .await?
        .ok_or(Refusal::SignInRequired)?;
    tx.commit().await?;
    Ok(stepped_up(
        cookie,
        ReauthMethod::Password,
        s.webauthn.is_some(),
        at,
    ))
}
