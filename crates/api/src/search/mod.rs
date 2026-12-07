//! The search behind `/api/v1/items` and the personal views: keyword and facet search over the snapshot, fused with
//! semantic neighbours from pgvector.

mod embed;
mod scope;
mod types;

use std::sync::Arc;
use std::time::Instant;

use self::embed::{EmbedPlan, nearest, semantic_vector};
use self::scope::{SearchScope, resolve_auth};
pub(crate) use self::types::{Recognized, RecognizedKind, SemanticStatus, Timing, TraceStep};
use self::types::{Trace, recognized};
use crate::recommend::RecommendationStatus;
use crate::search_request::SearchRequest;
use crate::{ApiError, AppState, catalog, db};

pub(crate) use embed::{EMBED_CACHE_CAP, EmbedWatch, stored_query_embedding};
#[cfg(test)]
pub(crate) use embed::{nearest_query, normalize_query, semantic_cutoff};

/// A search as a route asks it.
pub(crate) struct SearchInput {
    pub(crate) req: SearchRequest,
    /// load records for only the page's first `head` items
    pub(crate) head: Option<usize>,
    /// load the page's records at all; a facet count loads none
    pub(crate) records: bool,
    pub(crate) facets: bool,
    /// for a search that finds nothing: what it finds as each of these, the search without one group of its filters
    pub(crate) wider: Vec<SearchRequest>,
    /// merge matches by meaning; page 1 decides, and the site turns it off for later pages when it was not used, so
    /// the result set cannot change between pages if the provider answers late
    pub(crate) semantic: bool,
    /// also search the BOOTH tags that translate the words (the site's "without translated matches" turns it off)
    pub(crate) expand: bool,
    /// read a misspelt word as the avatar whose name it misspells (the site's "search instead for" turns it off)
    pub(crate) typo: bool,
}

impl SearchInput {
    /// The records a visitor without a pass pays before any work for them: the page's, capped to what `head` asks to
    /// load.
    pub(crate) fn records_charged(&self) -> usize {
        if !self.records {
            return 0;
        }
        self.head
            .map_or(self.req.page_size, |n| self.req.page_size.min(n))
    }
}

/// What a search found, for each route to answer in its own shape.
pub(crate) struct Searched {
    pub(crate) result: catalog::SearchResult,
    pub(crate) items: Vec<db::ItemResponse>,
    pub(crate) semantic: SemanticStatus,
    pub(crate) recognized: Vec<Recognized>,
    pub(crate) trace: Vec<TraceStep>,
    pub(crate) timing: Timing,
    pub(crate) wider_counts: Vec<u64>,
    pub(crate) name_typo: bool,
    pub(crate) recommendation: RecommendationStatus,
    pub(crate) recommendation_version: Option<u64>,
}

/// Runs a search whose rate limit the route has already checked.
pub(crate) async fn run(
    s: &Arc<AppState>,
    ip: std::net::IpAddr,
    headers: &axum::http::HeaderMap,
    input: SearchInput,
) -> Result<Searched, ApiError> {
    let req = &input.req;
    let t0 = Instant::now();
    let mut trace = Trace::default();
    trace.start();
    // one snapshot for the whole request, so a reload during it cannot mix two catalogues
    let snap = s.snap.load_full();
    let auth = resolve_auth(s, &snap, req, headers, &mut trace).await?;
    // model names in the query become a requirement for meaning-based matches and are left out of the
    // embedding, so "shinano short hair" adds short hair that fits Shinano, not other Shinano items
    let q = req.q.as_deref().unwrap_or_default();
    // a BOOTH item link, or the number of an item, names that item (catalog.rs): it is neither embedded nor searched
    // as the tags that translate it
    let names_item = snap.catalog.referenced(q).is_some();
    // without typos every word counts as known, so none is read as a misspelt model
    let (meaning, named, misspelt) = snap
        .avatars
        .split_names(q, |w| !input.typo || snap.catalog.knows_word(w));
    let name_typo = !misspelt.is_empty();
    let models: Vec<String> = named.iter().map(|(slug, _)| slug.clone()).collect();
    trace.step("prepare");
    let embed_plan = match req.q {
        Some(_) if !input.semantic => EmbedPlan::Skipped,
        Some(_) if meaning.is_empty() || names_item => EmbedPlan::Skipped,
        Some(_) => semantic_vector(s.clone(), ip, &meaning, &mut trace).await,
        None => EmbedPlan::Off,
    };
    // acquired after any external provider wait so slow embeddings cannot block keyword/filter searches
    let _permit = s.acquire_search().await?;
    trace.step("queue");
    let (semantic, semantic_status) = match embed_plan {
        EmbedPlan::Vector(vector, model) => {
            let ids = nearest(s, &vector, &model, &models).await;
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
    let categories: Vec<String> = snap
        .category_phrases
        .get(&crate::text::fold(
            &meaning.split_whitespace().collect::<String>(),
        ))
        .cloned()
        .into_iter()
        .collect();
    let recognized = recognized(&named, &misspelt, categories.first(), &meaning);
    let catalog_now = chrono::Utc::now().timestamp();
    let resolved = SearchScope::resolve(auth, s, &snap, req, catalog_now, &mut trace).await?;
    let semantic =
        (semantic.is_some() || !categories.is_empty() || !models.is_empty()).then(|| {
            catalog::Semantic {
                ids: semantic.as_deref().unwrap_or_default(),
                categories: &categories,
                models: &models,
                rest: &meaning,
            }
        });
    let expand = (!names_item && input.expand).then_some(meaning.as_str());
    let search_start = Instant::now();
    let (r, wider_counts) = tokio::task::block_in_place(|| -> anyhow::Result<_> {
        let scope = resolved.as_catalog_scope();
        let r = snap
            .catalog
            .search(req, catalog_now, scope, semantic, expand, input.facets)?;
        let wider = if r.count > 0 {
            Vec::new()
        } else {
            wider_counts(
                &snap.catalog,
                req,
                &input.wider,
                catalog_now,
                scope,
                semantic,
                expand,
            )?
        };
        Ok((r, wider))
    })?;
    let search_ms = search_start.elapsed().as_secs_f64() * 1e3;
    trace.step("search");
    let items = if input.records {
        let load_ids = match input.head {
            Some(n) => &r.ids[..r.ids.len().min(n)],
            None => &r.ids,
        };
        let items = db::load_items(&s.pool, load_ids, true).await?;
        trace.step("items");
        items
    } else {
        Vec::new()
    };
    Ok(Searched {
        items,
        semantic: semantic_status,
        recognized,
        trace: trace.steps,
        timing: Timing {
            search_ms,
            total_ms: t0.elapsed().as_secs_f64() * 1e3,
        },
        wider_counts,
        name_typo,
        recommendation: resolved.recommendation_status(),
        recommendation_version: resolved.recommendation_version(),
        result: r,
    })
}

/// Counts what a zero-hit search finds as each of `wider` (the search without one group of its filters), using the
/// request's own text and meaning-based matches so the site learns which one clause to drop at no extra request.
fn wider_counts(
    catalog: &catalog::Catalog,
    req: &SearchRequest,
    wider: &[SearchRequest],
    now: i64,
    scope: Option<catalog::Scope<'_>>,
    semantic: Option<catalog::Semantic>,
    expand: Option<&str>,
) -> anyhow::Result<Vec<u64>> {
    if wider.is_empty() {
        Ok(Vec::new())
    } else {
        catalog.counts(req, wider, now, scope, semantic, expand)
    }
}

#[cfg(test)]
pub(crate) fn search_and_wider(
    catalog: &catalog::Catalog,
    query: &crate::v1::query::Query,
    now: i64,
    scope: Option<catalog::Scope<'_>>,
    semantic: Option<catalog::Semantic>,
    expand: Option<&str>,
) -> anyhow::Result<(catalog::SearchResult, Vec<u64>)> {
    let req = &query.search();
    let r = catalog.search(req, now, scope, semantic, expand, true)?;
    let wider: Vec<SearchRequest> = query
        .without_groups()
        .iter()
        .map(|g| query.without(g).search())
        .collect();
    let wider = if r.count > 0 {
        Vec::new()
    } else {
        wider_counts(catalog, req, &wider, now, scope, semantic, expand)?
    };
    Ok((r, wider))
}
