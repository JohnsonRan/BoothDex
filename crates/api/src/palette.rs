//! The suggestions of `/api/v1/search/suggestions` (v1/catalogue.rs): the search field's matches of each kind.

use serde_json::{Value, json};

use crate::search_request::{Adult, SearchRequest, Sort};
use crate::{ApiError, AppState, catalog, db};

/// The best matches of each kind for a text, whose rate limit the route has already checked.
pub(crate) struct Suggestions {
    pub(crate) items: Vec<Value>,
    pub(crate) item_count: u64,
    pub(crate) avatars: Value,
    pub(crate) shops: Value,
    pub(crate) tags: Value,
    pub(crate) categories: Vec<Value>,
}

pub(crate) async fn suggest(
    s: &AppState,
    text: String,
    adult: Adult,
) -> Result<Suggestions, ApiError> {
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
    let (meaning, named, _) = snap
        .avatars
        .split_names(&text, |w| snap.catalog.knows_word(w));
    let models: Vec<String> = named.into_iter().map(|(slug, _)| slug).collect();
    let semantic = (!models.is_empty()).then(|| catalog::Semantic {
        ids: &[],
        categories: &[],
        models: &models,
        rest: &meaning,
    });
    let expand = snap
        .catalog
        .referenced(&text)
        .is_none()
        .then_some(meaning.as_str());
    // items honour the caller's adult setting (default safe) like the main search
    let items_req = SearchRequest {
        q: Some(text.clone()),
        adult,
        sort: Sort::Relevant,
        page_size: 8,
        ..crate::v1::query::Query::default().search()
    };
    let now = chrono::Utc::now().timestamp();
    let r = tokio::task::block_in_place(|| {
        snap.catalog
            .search(&items_req, now, None, semantic, expand, false)
    })?;
    let items: Vec<Value> = db::load_items(&s.pool, &r.ids, true)
        .await?
        .into_iter()
        .map(|it| {
            let image = it
                .booth_images
                .as_ref()
                .and_then(|imgs| imgs.first().cloned())
                .or_else(|| it.media.first().cloned());
            json!({
                "id": it.id, "title": it.title, "author_name": it.author_name,
                "price_jpy": it.price_jpy, "smart_price": it.smart_price,
                "image": image,
            })
        })
        .collect();
    let five = |lookup: &crate::snapshot::Lookup| lookup.find(&text, 0, 5)["items"].take();
    Ok(Suggestions {
        items,
        item_count: r.count,
        avatars: five(&snap.avatars),
        shops: five(&snap.authors),
        tags: five(&snap.tags),
        categories,
    })
}
