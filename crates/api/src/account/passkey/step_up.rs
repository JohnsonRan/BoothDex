//! Step-up re-authentication (security review H4): a session that confirmed the account within the last 10 minutes,
//! by passkey or, while the account has no passkey, by password, is fresh. Admin writes, a further passkey, and an
//! admin's passkey removal need a fresh session; once an account has a passkey, only a passkey makes it fresh.
//!
//! A step-up rotates the session's token in place: the row keeps its id, start, expiry, address and Turnstile mark,
//! so signing out that session by id (Settings, the admin console) still reaches it.

use axum::http::HeaderMap;
use chrono::{DateTime, Utc};
use serde::Serialize;
use sqlx::PgConnection;

use crate::account::session::{SHORT_HOURS, new_token, session_cookie};
use crate::account::{cookie_token, token_hash};
use crate::error::Refusal;
use crate::{ApiError, AppState};

/// How long a step-up lasts.
pub(crate) const FRESH: chrono::TimeDelta = chrono::TimeDelta::minutes(10);

/// How a session stepped up; the `sessions.reauth_method` values.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Method {
    Password,
    Passkey,
}

impl Method {
    fn as_str(self) -> &'static str {
        match self {
            Self::Password => "password",
            Self::Passkey => "passkey",
        }
    }
}

/// The request's live session, locked until the transaction ends, so a sign-out of it waits (or wins) instead of
/// racing the write that depends on it.
pub(crate) struct Locked {
    /// stepped up within `FRESH`, by the database's clock
    pub(crate) fresh: bool,
    pub(crate) method: Option<String>,
}

impl Locked {
    pub(crate) fn fresh_by_passkey(&self) -> bool {
        self.fresh && self.method.as_deref() == Some(Method::Passkey.as_str())
    }
}

/// Locks the live session `token_hash` of `user_id`; `None` once it is signed out or expired. Callers lock `users`
/// and `user_passkeys` first: the order is users, user_passkeys, sessions.
pub(crate) async fn lock_session(
    conn: &mut PgConnection,
    token_hash: &[u8],
    user_id: i64,
) -> Result<Option<Locked>, sqlx::Error> {
    let row: Option<(Option<bool>, Option<String>)> =
        sqlx::query_as("select reauth_at > now() - $3, reauth_method from sessions where token_hash = $1 and user_id = $2 and expires_at > now() for update")
            .bind(token_hash)
            .bind(user_id)
            .bind(FRESH)
            .fetch_optional(conn)
            .await?;
    Ok(row.map(|(fresh, method)| Locked {
        fresh: fresh == Some(true),
        method,
    }))
}

/// Gives the live session whose token hashes to `old`, of `user_id` a new token and marks it fresh by `method`. Returns the new
/// Set-Cookie value and the step-up's time, `None` when the session was signed out, expired or rotated meanwhile. A session that was kept
/// ("keep me signed in", longer than `SHORT_HOURS`) keeps a persistent cookie for the time it has left.
pub(crate) async fn rotate(
    conn: &mut PgConnection,
    old: &[u8],
    user_id: i64,
    method: Method,
) -> Result<Option<(String, DateTime<Utc>)>, ApiError> {
    let token = new_token()?;
    let row: Option<(bool, i64, DateTime<Utc>)> = sqlx::query_as(
        "update sessions set token_hash = $1, reauth_at = now(), reauth_method = $2
         where token_hash = $3 and user_id = $4 and expires_at > now()
         returning expires_at - created_at > $5, greatest(1, extract(epoch from expires_at - now())::bigint), reauth_at",
    )
    .bind(token_hash(&token))
    .bind(method.as_str())
    .bind(old)
    .bind(user_id)
    .bind(chrono::Duration::hours(SHORT_HOURS))
    .fetch_optional(conn)
    .await?;
    Ok(row.map(|(kept, left, at)| (session_cookie(&token, kept.then_some(left)), at)))
}

/// Clears every password step-up of `user_id`: its first passkey makes them stale at once.
pub(crate) async fn clear_password_freshness(
    conn: &mut PgConnection,
    user_id: i64,
) -> Result<(), sqlx::Error> {
    sqlx::query("update sessions set reauth_at = null, reauth_method = null where user_id = $1 and reauth_method = 'password'")
        .bind(user_id)
        .execute(conn)
        .await?;
    Ok(())
}

/// What `GET /me/reauth` answers: how this account steps up here, and whether this session is fresh.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct ReauthStatus {
    pub(crate) method: ReauthMethod,
    pub(crate) has_passkeys: bool,
    /// whether this site offers passkeys (`SITE_URL`)
    pub(crate) passkeys_available: bool,
    pub(crate) fresh: bool,
    pub(crate) fresh_until: Option<DateTime<Utc>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub(crate) enum ReauthMethod {
    /// the account has passkeys: only a passkey steps up
    Passkey,
    /// the account has none: its password steps up
    Password,
    /// the account has passkeys and this site offers none: no step-up is possible here (docs/DEPLOY.md, recovery)
    Unavailable,
}

/// The step-up state of the request's session.
pub(crate) async fn status(
    s: &AppState,
    headers: &HeaderMap,
    user_id: i64,
) -> Result<ReauthStatus, ApiError> {
    let token = cookie_token(headers).ok_or(Refusal::SignInRequired)?;
    // when it stepped up, whether that was within `FRESH`, how, and whether the account has a passkey
    type Row = (Option<DateTime<Utc>>, Option<bool>, Option<String>, bool);
    let row: Option<Row> = sqlx::query_as(
        "select s.reauth_at, s.reauth_at > now() - $3, s.reauth_method, exists (select 1 from user_passkeys p where p.user_id = s.user_id)
         from sessions s where s.token_hash = $1 and s.user_id = $2 and s.expires_at > now()",
    )
    .bind(token_hash(&token))
    .bind(user_id)
    .bind(FRESH)
    .fetch_optional(&s.pool)
    .await?;
    let (reauth_at, fresh, method, has_passkeys) = row.ok_or(Refusal::SignInRequired)?;
    let session = Locked {
        fresh: fresh == Some(true),
        method,
    };
    let available = s.webauthn.is_some();
    let (method, fresh) = match (has_passkeys, available) {
        (false, _) => (ReauthMethod::Password, session.fresh),
        (true, true) => (ReauthMethod::Passkey, session.fresh_by_passkey()),
        (true, false) => (ReauthMethod::Unavailable, false),
    };
    let fresh_until = reauth_at.filter(|_| fresh).map(|at| at + FRESH);
    Ok(ReauthStatus {
        method,
        has_passkeys,
        passkeys_available: available,
        fresh,
        fresh_until,
    })
}

/// The admin's username, when the request's session is fresh: within 10 minutes of a step-up, and by passkey when
/// the admin has one. Every `/api/admin` write starts here, before it changes anything or calls an upstream.
pub(crate) async fn require_admin_fresh(
    s: &AppState,
    headers: &HeaderMap,
    who: String,
) -> Result<String, ApiError> {
    let token = cookie_token(headers).ok_or(Refusal::SignInRequired)?;
    let fresh: Option<Option<bool>> = sqlx::query_scalar(
        "select s.reauth_at > now() - $2 and (s.reauth_method = 'passkey' or not exists (select 1 from user_passkeys p where p.user_id = s.user_id))
         from sessions s where s.token_hash = $1 and s.expires_at > now()",
    )
    .bind(token_hash(&token))
    .bind(FRESH)
    .fetch_optional(&s.pool)
    .await?;
    if fresh.flatten() == Some(true) {
        Ok(who)
    } else {
        Err(Refusal::ReauthRequired.into())
    }
}
