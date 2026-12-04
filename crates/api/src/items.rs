//! `/api/items`: item records by id.

use std::net::IpAddr;
use std::sync::Arc;

use axum::Json;
use axum::extract::{RawQuery, State};
use axum::response::{IntoResponse, Response};
use serde_json::json;

use crate::{ApiError, AppState, db, limit};

/// Full records by id (the item dialog, the recent view, other clients): `/api/items?ids=1+2+3`, at most 100. One id is
/// the item dialog's record and every other shape (none, several, duplicates) a list's; each has a tiered bucket of its
/// own.
pub(crate) async fn items_by_id(
    State(s): State<Arc<AppState>>,
    limit::ClientIp(ip): limit::ClientIp,
    tier: limit::Tier,
    RawQuery(q): RawQuery,
) -> Result<Response, ApiError> {
    let ids = item_ids(q.as_deref().unwrap_or(""));
    let items = records(&s, ip, &tier, &ids).await?;
    Ok(listed(items, ids.len()))
}

/// The full records of `ids`, in that order, after the rate limit of their shape.
pub(crate) async fn records(s: &AppState, ip: IpAddr, tier: &limit::Tier, ids: &[i64]) -> Result<Vec<db::ItemResponse>, ApiError> {
    // a list's ids count as records for a visitor without a pass, each as asked (duplicates and unknown ids too)
    if ids.len() == 1 {
        s.limits.item.check(ip, tier).await
    } else {
        s.limits.items.check_records(ip, tier, Some((&s.limits.records, ids.len()))).await
    }?;
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let _permit = s.acquire_search().await?;
    Ok(db::load_items(&s.pool, ids, false).await?)
}

/// `{ "items": [...] }`, kept by browsers and the CDN when it holds every one of the `asked` ids: an id the catalogue
/// lacks may come in later.
pub(crate) fn listed(items: Vec<db::ItemResponse>, asked: usize) -> Response {
    let whole = items.len() == asked;
    let body = Json(json!({ "items": items }));
    if whole { ([(axum::http::header::CACHE_CONTROL, ITEMS_CACHE)], body).into_response() } else { body.into_response() }
}

/// Records are the same for everyone, and visitors come for the search: browsers and the CDN may keep them
/// 12 hours, a price or title change included (owner). The CDN keeps them only through a cache rule (docs/DEPLOY.md).
pub(crate) const ITEMS_CACHE: &str = "public, max-age=43200";

/// `ids=` from a raw query, at most 100. Not `Params`: that caps a list's length and splits on a literal `+` only; ids
/// take any separator, encoded or not (`,`, `%2C`, `+`, `%2B`), so they're split after decoding.
fn item_ids(query: &str) -> Vec<i64> {
    let raw = query.split('&').find_map(|kv| kv.strip_prefix("ids=")).unwrap_or("");
    percent_encoding::percent_decode_str(raw).decode_utf8_lossy().split([',', '+', ' ']).filter_map(|v| v.parse().ok()).take(100).collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn item_ids_accept_any_separator_encoding() {
        assert_eq!(super::item_ids("ids=1,2+3%2C4%2B5%206&x=7"), [1, 2, 3, 4, 5, 6]);
        assert_eq!(super::item_ids(&format!("ids={}", (1..=150).map(|i| i.to_string()).collect::<Vec<_>>().join(","))).len(), 100);
        assert!(super::item_ids("q=1").is_empty());
    }
}
