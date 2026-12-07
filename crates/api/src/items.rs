//! Item records by id, for `/api/v1/items/{id}` and `/api/v1/items/batch` (v1/items.rs).

use std::net::IpAddr;

use axum::Json;
use axum::response::{IntoResponse, Response};
use serde_json::json;

use crate::{ApiError, AppState, db, limit};

/// The full records of `ids`, in that order, after the rate limit of their shape: one id is the item dialog's record
/// and every other count a list's; each has a tiered bucket of its own.
pub(crate) async fn records(
    s: &AppState,
    ip: IpAddr,
    tier: &limit::Tier,
    ids: &[i64],
) -> Result<Vec<db::ItemResponse>, ApiError> {
    // a list's ids count as records for a visitor without a pass, each as asked (duplicates and unknown ids too)
    if ids.len() == 1 {
        s.limits.item.check(ip, tier).await
    } else {
        s.limits
            .items
            .check_records(ip, tier, Some((&s.limits.records, ids.len())))
            .await
    }?;
    let _permit = s.acquire_search().await?;
    Ok(db::load_items(&s.pool, ids, false).await?)
}

/// `{ "items": [...] }`, kept by browsers and the CDN when it holds every one of the `asked` ids: an id the catalogue
/// lacks may come in later.
pub(crate) fn listed(items: Vec<db::ItemResponse>, asked: usize) -> Response {
    let whole = items.len() == asked;
    let body = Json(json!({ "items": items }));
    if whole {
        ([(axum::http::header::CACHE_CONTROL, ITEMS_CACHE)], body).into_response()
    } else {
        body.into_response()
    }
}

/// Records are the same for everyone, and visitors come for the search: browsers and the CDN may keep them
/// 12 hours, a price or title change included (owner). The CDN keeps them only through a cache rule (docs/DEPLOY.md).
pub(crate) const ITEMS_CACHE: &str = "public, max-age=43200";
