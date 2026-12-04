//! `/api/palette`: the Ctrl+K search.

use std::sync::Arc;

use axum::Json;
use axum::extract::{RawQuery, State};
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};

use crate::params::Params;
use crate::search_request::{Adult, SearchRequest, Sort};
use crate::{ApiError, AppState, catalog, db, limit};

/// Ctrl+K: one query across items, avatars, authors, tags and categories, in the old grammar.
pub(crate) async fn palette(
    State(s): State<Arc<AppState>>,
    limit::ClientIp(ip): limit::ClientIp,
    tier: limit::Tier,
    RawQuery(q): RawQuery,
) -> Result<Response, ApiError> {
    s.limits.palette.check(ip, &tier).await?;
    let p = Params::parse(q.as_deref().unwrap_or_default());
    let user = SearchRequest::from(&p);
    let Some(found) = suggest(&s, user.q, user.adult, p.num("offset").unwrap_or(0)).await? else {
        return Ok(Json(json!({ "items": [], "avatars": [], "authors": [], "tags": [], "categories": [] })).into_response());
    };
    Ok(Json(json!({
        "items": found.items,
        "itemCount": found.item_count,
        "avatars": found.avatars,
        "authors": found.shops,
        "tags": found.tags,
        "categories": found.categories,
    }))
    .into_response())
}

/// The best matches of each kind for a text (`None` without one), whose rate limit the route has already checked.
pub(crate) struct Suggestions {
    pub(crate) items: Vec<Value>,
    pub(crate) item_count: u64,
    pub(crate) avatars: Value,
    pub(crate) shops: Value,
    pub(crate) tags: Value,
    pub(crate) categories: Vec<Value>,
}

/// `offset` skips that many of each lookup's matches.
pub(crate) async fn suggest(s: &AppState, text: Option<String>, adult: Adult, offset: usize) -> Result<Option<Suggestions>, ApiError> {
    let Some(text) = text else { return Ok(None) };
    let _permit = s.acquire_search().await?;
    let needle = crate::text::fold(&text);
    // one snapshot for the whole request, so a reload during it cannot mix two catalogues
    let snap = s.snap.load_full();
    let categories: Vec<Value> = snap.categories["categories"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|p| std::iter::once(p).chain(p["children"].as_array().into_iter().flatten()))
        .filter(|c| ["en", "ja", "ko", "zh"].iter().any(|k| c[*k].as_str().is_some_and(|n| crate::text::fold(n).contains(&needle))))
        .take(5)
        .map(|c| json!({ "slug": c["slug"], "en": c["en"], "ja": c["ja"], "ko": c["ko"], "zh": c["zh"] }))
        .collect();
    // the words are also searched as the BOOTH tags that translate them, as the main search does (expansion.rs): the
    // model names left out, a translated match held to the models named, and nothing for a query naming an item
    let (meaning, named, _) = snap.avatars.split_names(&text, |w| snap.catalog.knows_word(w));
    let models: Vec<String> = named.into_iter().map(|(slug, _)| slug).collect();
    let semantic = (!models.is_empty()).then(|| catalog::Semantic { ids: &[], categories: &[], models: &models, rest: &meaning });
    let expand = snap.catalog.referenced(&text).is_none().then_some(meaning.as_str());
    // items honour the caller's adult setting (default safe) like the main search
    let items_req = SearchRequest { q: Some(text.clone()), adult, sort: Sort::Relevant, page_size: 8, ..SearchRequest::from(&Params::default()) };
    let now = chrono::Utc::now().timestamp();
    let r = tokio::task::block_in_place(|| snap.catalog.search(&items_req, now, None, semantic, expand, false))?;
    let items: Vec<Value> = db::load_items(&s.pool, &r.ids, true)
        .await?
        .into_iter()
        .map(|it| {
            let image = it.booth_images.as_ref().and_then(|imgs| imgs.first().cloned())
                .or_else(|| it.media.first().cloned());
            json!({
                "id": it.id, "title": it.title, "author_name": it.author_name,
                "price_jpy": it.price_jpy, "smart_price": it.smart_price,
                "image": image,
            })
        })
        .collect();
    let five = |lookup: &crate::snapshot::Lookup| lookup.find(&text, offset, 5)["items"].take();
    Ok(Some(Suggestions {
        items,
        item_count: r.count,
        avatars: five(&snap.avatars),
        shops: five(&snap.authors),
        tags: five(&snap.tags),
        categories,
    }))
}
