//! The avatars an account owns (`/api/v1/me/avatars`): at most `MAX_AVATARS`, each once, in the order the account
//! registered them. A write replaces the whole list, so two devices end on the last one written.

use axum::http::HeaderMap;
use serde::{Deserialize, Serialize};

use super::require_user;
use crate::db::LinkedAvatar;
use crate::error::Refusal;
use crate::snapshot::Snapshot;
use crate::v1::query::MAX_AVATARS;
use crate::{ApiError, AppState};

#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct OwnedAvatars {
    /// in the order registered; an avatar the catalogue no longer lists is left out
    items: Vec<LinkedAvatar>,
}

#[derive(Deserialize)]
pub(crate) struct Slugs {
    pub(crate) slugs: Vec<String>,
}

fn listed(snap: &Snapshot, slugs: &[String]) -> OwnedAvatars {
    let items = slugs
        .iter()
        .filter_map(|slug| serde_json::from_value(snap.avatars.by_slug(slug)?.clone()).ok())
        .collect();
    OwnedAvatars { items }
}

/// The slugs `user_id` owns, in registration order.
pub(crate) async fn owned_slugs(
    pool: &sqlx::PgPool,
    user_id: i64,
) -> Result<Vec<String>, sqlx::Error> {
    sqlx::query_scalar("select slug from owned_avatars where user_id = $1 order by position")
        .bind(user_id)
        .fetch_all(pool)
        .await
}

pub(crate) async fn owned(s: &AppState, headers: &HeaderMap) -> Result<OwnedAvatars, ApiError> {
    let u = require_user(s, headers).await?;
    let slugs = owned_slugs(&s.pool, u.id).await?;
    Ok(listed(&s.snap(), &slugs))
}

/// Replaces the list with `b.slugs`; an avatar the catalogue does not list refuses the whole list.
pub(crate) async fn replace(
    s: &AppState,
    headers: &HeaderMap,
    b: Slugs,
) -> Result<OwnedAvatars, ApiError> {
    let u = require_user(s, headers).await?;
    // the length first: the pairwise check runs on at most MAX_AVATARS slugs
    if b.slugs.len() > MAX_AVATARS
        || b.slugs
            .iter()
            .enumerate()
            .any(|(i, slug)| b.slugs[..i].contains(slug))
    {
        return Err(Refusal::BadRequest.with(format!("At most {MAX_AVATARS} avatars, each once.")));
    }
    let snap = s.snap.load_full();
    if b.slugs
        .iter()
        .any(|slug| snap.avatars.by_slug(slug).is_none())
    {
        return Err(Refusal::UnknownAvatar.into());
    }
    let mut tx = s.pool.begin().await?;
    // two writes of one account take turns; otherwise both delete the same rows and the second insert collides
    sqlx::query("select 1 from users where id = $1 for update")
        .bind(u.id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("delete from owned_avatars where user_id = $1")
        .bind(u.id)
        .execute(&mut *tx)
        .await?;
    let insert = sqlx::query("insert into owned_avatars (user_id, slug, position) select $1, slug, n - 1 from unnest($2::text[]) with ordinality as o(slug, n)")
        .bind(u.id)
        .bind(&b.slugs)
        .execute(&mut *tx)
        .await;
    match insert {
        // listed in the snapshot but deleted since
        Err(e) if e.as_database_error().and_then(|d| d.code()).as_deref() == Some("23503") => {
            return Err(Refusal::UnknownAvatar.into());
        }
        r => r?,
    };
    tx.commit().await?;
    s.recommendations.invalidate(u.id);
    Ok(listed(&snap, &b.slugs))
}
