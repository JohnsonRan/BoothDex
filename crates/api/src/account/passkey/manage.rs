//! The account's passkeys in Settings: list, rename, remove. An admin removes one only from a session fresh by
//! passkey (step_up.rs), so a stolen admin session cannot strip the keys that guard the console.

use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use serde::{Deserialize, Serialize};

use super::register::{ITEM, PasskeyItem};
use super::step_up::lock_session;
use super::stored::{credential_id, to_b64url};
use super::{name, relying_party};
use crate::account::{cookie_token, require_user, token_hash};
use crate::error::Refusal;
use crate::{ApiError, AppState};

/// What `GET /me/passkeys` answers: the relying party and user handle the browser's Signal API needs
/// (`signalAllAcceptedCredentials`), and the passkeys, newest first.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct PasskeyList {
    pub(crate) rp_id: String,
    /// the WebAuthn user handle, Base64URL
    pub(crate) user_id: String,
    pub(crate) items: Vec<PasskeyItem>,
}

pub(crate) async fn list(
    State(s): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Result<Json<PasskeyList>, ApiError> {
    let u = require_user(&s, &headers).await?;
    let rp = relying_party(&s)?;
    let handle: Vec<u8> =
        sqlx::query_scalar("select uuid_send(webauthn_id) from users where id = $1")
            .bind(u.id)
            .fetch_one(&s.pool)
            .await?;
    let items = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "select {ITEM} from user_passkeys where user_id = $1 order by created_at desc, id desc"
    )))
    .bind(u.id)
    .fetch_all(&s.pool)
    .await?;
    Ok(Json(PasskeyList {
        rp_id: rp.rp_id.clone(),
        user_id: to_b64url(&handle),
        items,
    }))
}

#[derive(Deserialize)]
pub(crate) struct Rename {
    pub(crate) name: String,
}

/// The credential id of a path, refused as unknown before any query when it cannot be one.
fn path_id(id: &str) -> Result<Vec<u8>, ApiError> {
    credential_id(id).ok_or_else(|| Refusal::UnknownPasskey.into())
}

pub(crate) async fn rename(
    State(s): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(b): Json<Rename>,
) -> Result<Json<PasskeyItem>, ApiError> {
    let u = require_user(&s, &headers).await?;
    relying_party(&s)?;
    let id = path_id(&id)?;
    let label = name::valid(&b.name).ok_or(Refusal::BadPasskeyName)?;
    let item: Option<PasskeyItem> = sqlx::query_as(sqlx::AssertSqlSafe(format!("update user_passkeys set name = $3 where credential_id = $1 and user_id = $2 returning {ITEM}")))
        .bind(&id)
        .bind(u.id)
        .bind(&label)
        .fetch_optional(&s.pool)
        .await?;
    Ok(Json(item.ok_or(Refusal::UnknownPasskey)?))
}

pub(crate) async fn remove(
    State(s): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    let u = require_user(&s, &headers).await?;
    relying_party(&s)?;
    let id = path_id(&id)?;
    let session = token_hash(&cookie_token(&headers).ok_or(Refusal::SignInRequired)?);
    // users, then user_passkeys, then sessions
    let mut tx = s.pool.begin().await?;
    let admin: Option<bool> =
        sqlx::query_scalar("select is_admin from users where id = $1 for update")
            .bind(u.id)
            .fetch_optional(&mut *tx)
            .await?;
    let admin = admin.ok_or(Refusal::SignInRequired)?;
    let owned: Option<i64> = sqlx::query_scalar(
        "select id from user_passkeys where credential_id = $1 and user_id = $2 for update",
    )
    .bind(&id)
    .bind(u.id)
    .fetch_optional(&mut *tx)
    .await?;
    let owned = owned.ok_or(Refusal::UnknownPasskey)?;
    let locked = lock_session(&mut tx, &session, u.id)
        .await?
        .ok_or(Refusal::SignInRequired)?;
    if admin && !locked.fresh_by_passkey() {
        return Err(Refusal::ReauthRequired.into());
    }
    sqlx::query("delete from user_passkeys where id = $1")
        .bind(owned)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}
