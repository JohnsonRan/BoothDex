//! An admin's reset of another account's password.

use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use serde_json::json;

use super::require_admin_fresh;
use crate::error::Refusal;
use crate::{ApiError, AppState, account};

#[derive(Deserialize)]
pub(super) struct ResetPassword {
    pub(super) username: String,
}

/// 16 characters from an alphabet without look-alikes (no 0/O, 1/l/I), ~92 bits of entropy.
fn random_password() -> anyhow::Result<String> {
    const ALPHABET: &[u8] = b"abcdefghijkmnpqrstuvwxyzABCDEFGHJKLMNPQRSTUVWXYZ23456789";
    let mut raw = [0u8; 16];
    getrandom::fill(&mut raw).map_err(|e| anyhow::anyhow!("rng: {e}"))?;
    // modulo bias over 56 symbols from a byte is < 0.5% per symbol; acceptable for a one-time password
    Ok(raw
        .iter()
        .map(|b| ALPHABET[*b as usize % ALPHABET.len()] as char)
        .collect())
}

/// Sets a random password for a user, signs them out everywhere, removes their passkeys and lifts their sign-in
/// lockout. The password is returned once, to the admin, who passes it on; it is never stored in plain text.
///
/// Only the primary admin (`AppState::primary_admin`) resets another admin's password (owner ruling 2026-12-06). No
/// admin resets their own here: the reset would sign them out of the console that shows the new password, so
/// Settings changes it. A refusal writes nothing.
pub(super) async fn reset_password(
    State(s): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(b): Json<ResetPassword>,
) -> Result<Response, ApiError> {
    let who = require_admin_fresh(&s, &headers).await?;
    // no stored name holds a NUL
    if !crate::error::storable(&b.username) {
        return Err(Refusal::NoSuchUser.into());
    }
    // hashed before the row is locked, so the lock is not held while Argon2 runs
    let password = random_password()?;
    let hash = account::hash_password(password.clone()).await?;
    let mut tx = s.pool.begin().await?;
    // the lock makes a promotion of the target that is not yet committed finish first, so the check reads it
    let target: Option<(i64, String, bool)> = sqlx::query_as(
        "select id, username, is_admin from users where lower(username) = lower($1) for update",
    )
    .bind(b.username.trim())
    .fetch_optional(&mut *tx)
    .await?;
    let Some((id, username, is_admin)) = target else {
        return Err(Refusal::NoSuchUser.into());
    };
    let caller = who.to_lowercase();
    if username.to_lowercase() == caller {
        return Err(Refusal::OwnPasswordInSettings.into());
    }
    if is_admin && s.primary_admin() != Some(caller.as_str()) {
        return Err(Refusal::AdminCannotBeReset.into());
    }
    sqlx::query("update users set password_hash = $2 where id = $1")
        .bind(id)
        .bind(hash)
        .execute(&mut *tx)
        .await?;
    // a lost passkey must not outlive the recovery (docs/DEPLOY.md): the account comes back with its new password only
    let passkeys = sqlx::query("delete from user_passkeys where user_id = $1")
        .bind(id)
        .execute(&mut *tx)
        .await?
        .rows_affected();
    let sessions = sqlx::query("delete from sessions where user_id = $1")
        .bind(id)
        .execute(&mut *tx)
        .await?
        .rows_affected();
    tx.commit().await?;
    s.throttle.clear(&username.to_lowercase());
    println!("admin {who} reset the password of {username}");
    Ok(Json(json!({ "username": username, "password": password, "sessions_revoked": sessions, "passkeys_revoked": passkeys })).into_response())
}

#[cfg(test)]
mod tests {
    #[test]
    fn random_passwords_are_long_and_distinct() {
        let a = super::random_password().unwrap();
        let b = super::random_password().unwrap();
        assert_eq!(a.chars().count(), 16);
        assert_ne!(a, b);
        assert!(
            a.chars()
                .all(|c| c.is_ascii_alphanumeric() && !"0O1lI".contains(c))
        );
    }
}
