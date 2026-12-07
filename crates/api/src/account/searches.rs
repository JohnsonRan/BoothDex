//! Saved searches (`/api/v1/me/saved-searches`): a name and a query of `GET /api/v1/items`, which the site opens and
//! the feed reads. A search saved before version 1 that migration 0035 could not read keeps its old text in
//! `legacy_query`, with an empty query and no feed.

use axum::http::HeaderMap;
use serde::{Deserialize, Serialize};

use super::require_user;
use crate::error::Refusal;
use crate::{ApiError, AppState};

pub(super) const MAX_SAVED_SEARCHES: i64 = 100;
/// docs/openapi.yaml, `SearchQuery`
const MAX_QUERY_CHARS: usize = 4000;

#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct SavedSearch {
    id: i64,
    name: String,
    query: String,
    /// null with `legacy_query`
    feed_url: Option<String>,
    /// a search saved before version 1 that could not be read: its old query; `query` is empty
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    legacy_query: Option<String>,
}

type Row = (i64, String, String, Option<String>);

fn saved(s: &AppState, (id, name, query, legacy_query): Row) -> SavedSearch {
    let feed_url = legacy_query
        .is_none()
        .then(|| format!("{}/api/v1/items/feed?{query}", s.site_url));
    SavedSearch {
        id,
        name,
        query,
        feed_url,
        legacy_query,
    }
}

/// Newest first.
pub(crate) async fn list(s: &AppState, headers: &HeaderMap) -> Result<Vec<SavedSearch>, ApiError> {
    let u = require_user(s, headers).await?;
    let rows: Vec<Row> = sqlx::query_as("select id, name, query, legacy_query from saved_searches where user_id = $1 order by created_at desc, id desc")
        .bind(u.id)
        .fetch_all(&s.pool)
        .await?;
    Ok(rows.into_iter().map(|row| saved(s, row)).collect())
}

/// A saved search's name: 1 to 100 characters once trimmed.
fn valid_name(name: &str) -> bool {
    (1..=100).contains(&name.trim().chars().count()) && crate::error::storable(name)
}

#[derive(Deserialize)]
pub(crate) struct NewSearch {
    pub(crate) name: String,
    pub(crate) query: String,
}

pub(crate) async fn add(
    s: &AppState,
    headers: &HeaderMap,
    b: NewSearch,
) -> Result<SavedSearch, ApiError> {
    let u = require_user(s, headers).await?;
    let query = b.query.trim().trim_start_matches('?');
    if !valid_name(&b.name)
        || query.chars().count() > MAX_QUERY_CHARS
        || query.contains(char::is_whitespace)
        || !crate::error::storable(query)
    {
        return Err(Refusal::BadSavedSearch.into());
    }
    let row: Option<Row> = sqlx::query_as(
        "insert into saved_searches (user_id, name, query) select $1, $2, $3
         where (select count(*) from saved_searches where user_id = $1) < $4 returning id, name, query, legacy_query",
    )
    .bind(u.id)
    .bind(b.name.trim())
    .bind(query)
    .bind(MAX_SAVED_SEARCHES)
    .fetch_optional(&s.pool)
    .await?;
    Ok(saved(s, row.ok_or(Refusal::SavedSearchLimit)?))
}

#[derive(Deserialize)]
pub(crate) struct SearchName {
    pub(crate) name: String,
}

/// Another account's search answers as an unknown one.
pub(crate) async fn rename(
    s: &AppState,
    headers: &HeaderMap,
    id: i64,
    b: SearchName,
) -> Result<SavedSearch, ApiError> {
    let u = require_user(s, headers).await?;
    if !valid_name(&b.name) {
        return Err(Refusal::BadSavedSearch.into());
    }
    let row: Option<Row> = sqlx::query_as("update saved_searches set name = $1 where id = $2 and user_id = $3 returning id, name, query, legacy_query")
        .bind(b.name.trim())
        .bind(id)
        .bind(u.id)
        .fetch_optional(&s.pool)
        .await?;
    Ok(saved(s, row.ok_or(Refusal::UnknownSavedSearch)?))
}

/// Deleting a search that is gone, or another account's, changes nothing.
pub(crate) async fn remove(s: &AppState, headers: &HeaderMap, id: i64) -> Result<(), ApiError> {
    let u = require_user(s, headers).await?;
    sqlx::query("delete from saved_searches where id = $1 and user_id = $2")
        .bind(id)
        .bind(u.id)
        .execute(&s.pool)
        .await?;
    Ok(())
}
