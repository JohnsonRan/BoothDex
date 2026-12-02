//! `/api/search`: keyword and facet search over the snapshot, fused with semantic neighbours from pgvector.

mod embed;
mod scope;
mod types;

use std::sync::Arc;
use std::time::Instant;

use axum::Json;
use axum::extract::{RawQuery, State};
use axum::response::{IntoResponse, Response};

use self::embed::{EmbedPlan, nearest, semantic_vector};
use self::scope::{SearchScope, resolve_auth};
use self::types::{Trace, recognized};
#[cfg(not(test))]
use self::types::{SearchResponse, SemanticStatus, Timing};
#[cfg(test)]
pub(crate) use self::types::{Recognized, RecognizedKind, SearchResponse, SemanticStatus, Timing, TraceStep};
use crate::params::Params;
use crate::search_request::{SearchRequest, query_without, without_groups};
use crate::{ApiError, AppState, catalog, db, limit};

pub(crate) use embed::{EMBED_CACHE_CAP, EmbedWatch, stored_query_embedding};
#[cfg(test)]
pub(crate) use embed::{nearest_query, normalize_query, semantic_cutoff};

pub(crate) async fn search(
    State(s): State<Arc<AppState>>,
    limit::ClientIp(ip): limit::ClientIp,
    tier: limit::Tier,
    headers: axum::http::HeaderMap,
    RawQuery(q): RawQuery,
) -> Result<Response, ApiError> {
    let raw = q.as_deref().unwrap_or("");
    let p = Params::parse(raw);
    let req = SearchRequest::from(&p);
    let head = p.get("head").and_then(|v| v.parse::<usize>().ok()).filter(|&n| n > 0);
    let count_facets = p.get("facets").as_deref() != Some("0");
    // without a pass the page's records count too, capped to what head= asks to load, before any work for them
    let charged_records = head.map_or(req.page_size, |n| req.page_size.min(n));
    s.limits.search.check_records(ip, &tier, Some((&s.limits.records, charged_records))).await?;
    let t0 = Instant::now();
    let mut trace = Trace::default();
    trace.start();
    // one snapshot for the whole request, so a reload during it cannot mix two catalogues
    let snap = s.snap.load_full();
    let auth = resolve_auth(&s, &snap, &req, &headers, &mut trace).await?;
    // page 1 decides whether meaning-based matches are used; the site sends sem=0 for later pages when they
    // weren't, so the result set can't change between pages if the provider answers late
    // model names in the query become a requirement for meaning-based matches and are left out of the
    // embedding, so "shinano short hair" adds short hair that fits Shinano, not other Shinano items
    let q = req.q.as_deref().unwrap_or_default();
    // a BOOTH item link, or the number of an item, names that item (catalog.rs): it is neither embedded nor searched
    // as the tags that translate it
    let names_item = snap.catalog.referenced(q).is_some();
    // typo=0 (the site's "search instead for"): every word counts as known, so none is read as a misspelt model
    let typos = p.get("typo").as_deref() != Some("0");
    let (meaning, named, misspelt) = snap.avatars.split_names(q, |w| !typos || snap.catalog.knows_word(w));
    let name_typo = !misspelt.is_empty();
    let models: Vec<String> = named.iter().map(|(slug, _)| slug.clone()).collect();
    trace.step("prepare");
    let embed_plan = match req.q {
        Some(_) if p.get("sem").as_deref() == Some("0") => EmbedPlan::Skipped,
        Some(_) if meaning.is_empty() || names_item => EmbedPlan::Skipped,
        Some(_) => semantic_vector(s.clone(), ip, &meaning, &mut trace).await,
        None => EmbedPlan::Off,
    };
    // acquired after any external provider wait so slow embeddings cannot block keyword/filter searches
    let _permit = s.acquire_search().await?;
    trace.step("queue");
    let (semantic, semantic_status) = match embed_plan {
        EmbedPlan::Vector(vector) => {
            let ids = nearest(&s, &vector, &models).await;
            trace.step("neighbours");
            match ids {
                Some(ids) => (Some(ids), SemanticStatus::Used),
                None => (None, SemanticStatus::Unavailable),
            }
        }
        EmbedPlan::Off => (None, SemanticStatus::Off),
        EmbedPlan::Skipped => (None, SemanticStatus::Skipped),
        EmbedPlan::Unavailable => (None, SemanticStatus::Unavailable),
        EmbedPlan::Pending => (None, SemanticStatus::Pending),
    };
    // a query that names a category ("short hair", "shorthair") also matches the items enriched into it, so
    // spellings of one meaning end up with the same results
    let categories: Vec<String> =
        snap.category_phrases.get(&crate::text::fold(&meaning.split_whitespace().collect::<String>())).cloned().into_iter().collect();
    let recognized = recognized(&named, &misspelt, categories.first(), &meaning);
    let catalog_now = chrono::Utc::now().timestamp();
    let resolved = SearchScope::resolve(auth, &s, &snap, &req, catalog_now, &mut trace).await?;
    let semantic = (semantic.is_some() || !categories.is_empty() || !models.is_empty())
        .then(|| catalog::Semantic { ids: semantic.as_deref().unwrap_or_default(), categories: &categories, models: &models, rest: &meaning });
    // xl=0 (the site's "without translated matches"): the words are not also searched as the tags that translate them
    let expand = (!names_item && p.get("xl").as_deref() != Some("0")).then_some(meaning.as_str());
    let search_start = Instant::now();
    let (r, wider_counts) = tokio::task::block_in_place(|| -> anyhow::Result<_> {
        let scope = resolved.as_catalog_scope();
        let r = snap.catalog.search(&req, catalog_now, scope, semantic, expand, count_facets)?;
        let wider = if r.count > 0 { Vec::new() } else { wider_counts(&snap.catalog, raw, &req, catalog_now, scope, semantic, expand)? };
        Ok((r, wider))
    })?;
    let search_ms = search_start.elapsed().as_secs_f64() * 1e3;
    trace.step("search");
    let load_ids = match head {
        Some(n) => &r.ids[..r.ids.len().min(n)],
        None => &r.ids,
    };
    let items = db::load_items(&s.pool, load_ids, p.get("fields").as_deref() == Some("card")).await?;
    trace.step("items");
    Ok(Json(SearchResponse {
        count: r.count,
        page: r.page,
        total_pages: r.total_pages,
        page_size: r.page_size,
        sort: r.sort,
        dir: r.dir,
        booth_counts: r.facets.booth,
        smart_counts: r.facets.smart,
        feature_counts: r.facets.features,
        items,
        semantic: semantic_status,
        recognized,
        trace: trace.steps,
        timing: Timing { search_ms, total_ms: t0.elapsed().as_secs_f64() * 1e3 },
        wider_counts,
        typo_tolerant: r.typo || name_typo,
        name_typo,
        expanded_with: r.expanded_with,
        recommendation: resolved.recommendation_status(),
        recommendation_version: resolved.recommendation_version(),
    })
    .into_response())
}

/// Counts what a zero-hit search finds without each `without=` group of `raw`, using the request's own text and
/// meaning-based matches so the site learns which one clause to drop at no extra request.
fn wider_counts(
    catalog: &catalog::Catalog,
    raw: &str,
    req: &SearchRequest,
    now: i64,
    scope: Option<catalog::Scope<'_>>,
    semantic: Option<catalog::Semantic>,
    expand: Option<&str>,
) -> anyhow::Result<Vec<u64>> {
    let wider: Vec<SearchRequest> = without_groups(raw).iter().map(|g| SearchRequest::from(&Params::parse(&query_without(raw, g)))).collect();
    if wider.is_empty() { Ok(Vec::new()) } else { catalog.counts(req, &wider, now, scope, semantic, expand) }
}

#[cfg(test)]
pub(crate) fn search_and_wider(
    catalog: &catalog::Catalog,
    raw: &str,
    req: &SearchRequest,
    now: i64,
    scope: Option<catalog::Scope<'_>>,
    semantic: Option<catalog::Semantic>,
    expand: Option<&str>,
) -> anyhow::Result<(catalog::SearchResult, Vec<u64>)> {
    let r = catalog.search(req, now, scope, semantic, expand, true)?;
    let wider = if r.count > 0 { Vec::new() } else { wider_counts(catalog, raw, req, now, scope, semantic, expand)? };
    Ok((r, wider))
}
