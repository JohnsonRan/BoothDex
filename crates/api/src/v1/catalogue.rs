//! The catalogue lookups and the search helps of version 1: `/avatars`, `/shops`, `/tags`, `/booth-tags`,
//! `/categories`, `/search/suggestions` and `/search/related`.

use std::sync::Arc;

use axum::Json;
use axum::extract::{RawQuery, State};
use axum::response::{IntoResponse, Response};
use serde_json::json;

use super::query::Query;
use crate::error::Refusal;
use crate::lookups::cached;
use crate::snapshot::{Lookup, Snapshot};
use crate::{ApiError, AppState, limit, palette, related};

/// One page of a lookup: the entries one of whose names contains `q`, most items first.
pub(crate) fn lookup(
    f: fn(&Snapshot) -> &Lookup,
) -> impl Fn(State<Arc<AppState>>, RawQuery) -> std::future::Ready<Response> + Clone {
    move |State(s), RawQuery(q)| {
        let q = Query::parse(q.as_deref().unwrap_or_default());
        let (page, per_page) = q.paging();
        let found = f(&s.snap()).find(
            q.get("q").unwrap_or_default(),
            (page - 1).saturating_mul(per_page),
            per_page,
        );
        std::future::ready(cached(found))
    }
}

pub(crate) async fn categories(State(s): State<Arc<AppState>>) -> Response {
    cached(json!({ "items": s.snap().categories["categories"] }))
}

/// The palette's matches of each kind for `q`, which is required.
pub(crate) async fn suggestions(
    State(s): State<Arc<AppState>>,
    limit::ClientIp(ip): limit::ClientIp,
    tier: limit::Tier,
    RawQuery(q): RawQuery,
) -> Result<Response, ApiError> {
    let q = Query::parse(q.as_deref().unwrap_or_default());
    let (text, adult) = (q.get("q"), q.adult());
    let Some(text) = text else {
        return Err(Refusal::BadRequest.with("`q` is required."));
    };
    s.limits.palette.check(ip, &tier).await?;
    let found = palette::suggest(&s, text.to_owned(), adult).await?;
    Ok(Json(json!({
        "items": found.items,
        "item_count": found.item_count,
        "avatars": found.avatars,
        "shops": found.shops,
        "tags": found.tags,
        "categories": found.categories,
    }))
    .into_response())
}

/// Related searches; a refusal offers no check, as the site only hides their row.
pub(crate) async fn related(
    State(s): State<Arc<AppState>>,
    limit::ClientIp(ip): limit::ClientIp,
    RawQuery(q): RawQuery,
) -> Result<Response, ApiError> {
    use limit::Check as _;
    s.limits.related.check(ip)?;
    let q = Query::parse(q.as_deref().unwrap_or_default());
    let searches =
        related::searches_for(&s, &q.filters(), q.flag("typo", true), q.get("lang")).await?;
    Ok(Json(related::RelatedResponse { searches }).into_response())
}
