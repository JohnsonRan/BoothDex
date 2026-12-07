//! The item routes of version 1, and the personal views that search the same way: `/items` with its facets, records
//! and feed, `/me/favorites` and `/me/recommendations` with their facets. A page asks for no facets and the facets
//! load no records; each is one draw from the search's rate limit.

use std::collections::BTreeMap;
use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, RawQuery, State};
use axum::http::{HeaderMap, header};
use axum::response::{IntoResponse, Response};
use serde::Serialize;

use super::query::Query;
use crate::error::Refusal;
use crate::recommend::RecommendationStatus;
use crate::search::{RecognizedKind, SearchInput, Searched, SemanticStatus, TraceStep};
use crate::search_request::{SearchRequest, Sort, View};
use crate::{ApiError, AppState, db, items, limit, rss, search};

/// One page of a search (docs/openapi.yaml, `ItemPage`).
#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct ItemPage {
    items: Vec<db::ItemResponse>,
    total: u64,
    page: usize,
    per_page: usize,
    total_pages: usize,
    sort: &'static str,
    order: &'static str,
    semantic: SemanticStatus,
    recognized: Vec<Recognition>,
    typo_tolerant: bool,
    name_typo: bool,
    expanded_with: Vec<String>,
    trace: Vec<TraceStep>,
    /// recommendations only
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    recommendation: Option<RecommendationStatus>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    recommendation_version: Option<u64>,
}

/// What the search read some of the query's words as.
#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct Recognition {
    kind: RecognitionKind,
    slug: String,
    /// as typed
    words: Vec<String>,
    /// the words misspell the avatar's name
    typo: bool,
}

#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub(crate) enum RecognitionKind {
    Avatar,
    Category,
}

/// The facet counts of a search (docs/openapi.yaml, `Facets`).
#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct Facets {
    booth_categories: BTreeMap<String, u64>,
    categories: BTreeMap<String, u64>,
    features: BTreeMap<String, u64>,
    /// for a search that finds nothing, asked with `without`: what it finds without each group, in order
    wider_counts: Vec<u64>,
}

impl From<Searched> for ItemPage {
    fn from(found: Searched) -> Self {
        let r = found.result;
        let recognized = found
            .recognized
            .into_iter()
            .map(|m| Recognition {
                kind: match m.kind {
                    RecognizedKind::Model => RecognitionKind::Avatar,
                    RecognizedKind::Category => RecognitionKind::Category,
                },
                slug: m.slug,
                words: m.words,
                typo: m.typo,
            })
            .collect();
        Self {
            items: found.items,
            total: r.count,
            page: r.page,
            per_page: r.page_size,
            total_pages: r.total_pages,
            sort: match r.sort {
                "relevant" => "relevance",
                "favourited" => "favorited",
                sort => sort,
            },
            order: r.dir,
            semantic: found.semantic,
            recognized,
            typo_tolerant: r.typo || found.name_typo,
            name_typo: found.name_typo,
            expanded_with: r.expanded_with,
            trace: found.trace,
            recommendation: Some(found.recommendation).filter(|r| *r != RecommendationStatus::Off),
            recommendation_version: found.recommendation_version,
        }
    }
}

/// Which items a search route searches.
#[derive(Clone, Copy)]
pub(super) enum Over {
    Catalogue,
    Favourites,
    Recommendations,
}

/// The search `req` over the route's items. A personal view narrows to avatar bodies as `/items` does with
/// `kind=avatar`.
fn scoped(mut req: SearchRequest, over: Over) -> SearchRequest {
    if let (View::Avatars(support), Over::Favourites | Over::Recommendations) = (req.view, over) {
        req.bodies = Some(support);
    }
    match over {
        Over::Catalogue => {}
        Over::Favourites => req.view = View::Favourites,
        Over::Recommendations => req.view = View::ForYou,
    }
    req
}

/// The page `query` asks of the route's items; favourites come newest first unless `sort` names another order.
pub(super) fn request(query: &Query, over: Over) -> SearchRequest {
    let mut req = scoped(query.search(), over);
    if let (Over::Favourites, None) = (over, query.sort()) {
        req.sort = Sort::Favourited;
    }
    req
}

/// A page reads the order, the page and `head`; the facets read `without` instead.
fn input(query: &Query, over: Over, facets: bool) -> SearchInput {
    let (req, head, wider) = if facets {
        let wider = query
            .without_groups()
            .iter()
            .map(|group| scoped(query.without(group).filters(), over))
            .collect();
        (scoped(query.filters(), over), None, wider)
    } else {
        (
            request(query, over),
            query.num("head").filter(|&n: &usize| n > 0),
            Vec::new(),
        )
    };
    SearchInput {
        req,
        head,
        records: !facets,
        facets,
        wider,
        semantic: query.flag("semantic", true),
        expand: query.flag("expand", true),
        typo: query.flag("typo", true),
    }
}

async fn page(
    s: Arc<AppState>,
    ip: limit::ClientIp,
    tier: limit::Tier,
    headers: HeaderMap,
    q: RawQuery,
    over: Over,
) -> Result<Response, ApiError> {
    let input = input(
        &Query::parse(q.0.as_deref().unwrap_or_default()),
        over,
        false,
    );
    s.limits
        .search
        .check_records(
            ip.0,
            &tier,
            Some((&s.limits.records, input.records_charged())),
        )
        .await?;
    let found = search::run(&s, ip.0, &headers, input).await?;
    let timing = format!(
        "search;dur={:.1}, total;dur={:.1}",
        found.timing.search_ms, found.timing.total_ms
    );
    Ok((
        [(header::HeaderName::from_static("server-timing"), timing)],
        Json(ItemPage::from(found)),
    )
        .into_response())
}

async fn facets(
    s: Arc<AppState>,
    ip: limit::ClientIp,
    tier: limit::Tier,
    headers: HeaderMap,
    q: RawQuery,
    over: Over,
) -> Result<Response, ApiError> {
    let input = input(
        &Query::parse(q.0.as_deref().unwrap_or_default()),
        over,
        true,
    );
    s.limits.search.check(ip.0, &tier).await?;
    let found = search::run(&s, ip.0, &headers, input).await?;
    let counts = found.result.facets;
    Ok(Json(Facets {
        booth_categories: counts.booth,
        categories: counts.smart,
        features: counts.features,
        wider_counts: found.wider_counts,
    })
    .into_response())
}

pub(crate) async fn list(
    State(s): State<Arc<AppState>>,
    ip: limit::ClientIp,
    tier: limit::Tier,
    headers: HeaderMap,
    q: RawQuery,
) -> Result<Response, ApiError> {
    page(s, ip, tier, headers, q, Over::Catalogue).await
}

pub(crate) async fn list_facets(
    State(s): State<Arc<AppState>>,
    ip: limit::ClientIp,
    tier: limit::Tier,
    headers: HeaderMap,
    q: RawQuery,
) -> Result<Response, ApiError> {
    facets(s, ip, tier, headers, q, Over::Catalogue).await
}

pub(crate) async fn favourites(
    State(s): State<Arc<AppState>>,
    ip: limit::ClientIp,
    tier: limit::Tier,
    headers: HeaderMap,
    q: RawQuery,
) -> Result<Response, ApiError> {
    page(s, ip, tier, headers, q, Over::Favourites).await
}

pub(crate) async fn favourite_facets(
    State(s): State<Arc<AppState>>,
    ip: limit::ClientIp,
    tier: limit::Tier,
    headers: HeaderMap,
    q: RawQuery,
) -> Result<Response, ApiError> {
    facets(s, ip, tier, headers, q, Over::Favourites).await
}

pub(crate) async fn recommendations(
    State(s): State<Arc<AppState>>,
    ip: limit::ClientIp,
    tier: limit::Tier,
    headers: HeaderMap,
    q: RawQuery,
) -> Result<Response, ApiError> {
    page(s, ip, tier, headers, q, Over::Recommendations).await
}

pub(crate) async fn recommendation_facets(
    State(s): State<Arc<AppState>>,
    ip: limit::ClientIp,
    tier: limit::Tier,
    headers: HeaderMap,
    q: RawQuery,
) -> Result<Response, ApiError> {
    facets(s, ip, tier, headers, q, Over::Recommendations).await
}

/// `/items/batch`: one id is the item dialog's record and draws from its bucket, any other count from the list's.
pub(crate) async fn batch(
    State(s): State<Arc<AppState>>,
    limit::ClientIp(ip): limit::ClientIp,
    tier: limit::Tier,
    RawQuery(q): RawQuery,
) -> Result<Response, ApiError> {
    let ids = Query::parse(q.as_deref().unwrap_or_default()).ids();
    if ids.is_empty() {
        return Err(Refusal::BadRequest.with("`id` is required: at least one item id."));
    }
    let found = items::records(&s, ip, &tier, &ids).await?;
    Ok(items::listed(found, ids.len()))
}

pub(crate) async fn one(
    State(s): State<Arc<AppState>>,
    limit::ClientIp(ip): limit::ClientIp,
    tier: limit::Tier,
    Path(id): Path<i64>,
) -> Result<Response, ApiError> {
    let item = items::records(&s, ip, &tier, &[id])
        .await?
        .pop()
        .ok_or(Refusal::UnknownItem)?;
    Ok(([(header::CACHE_CONTROL, items::ITEMS_CACHE)], Json(item)).into_response())
}

pub(crate) async fn feed(
    State(s): State<Arc<AppState>>,
    limit::ClientIp(ip): limit::ClientIp,
    tier: limit::Tier,
    RawQuery(q): RawQuery,
) -> Result<Response, ApiError> {
    let raw = q.unwrap_or_default();
    rss::respond(&s, ip, &tier, Query::parse(&raw).filters(), &raw).await
}
