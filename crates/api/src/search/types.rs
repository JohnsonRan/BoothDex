use std::collections::BTreeMap;
use std::time::Instant;

use crate::db;
use crate::recommend::RecommendationStatus;

/// The `/api/search` response. The site's `SearchResult` type is generated from this (see `api_types`).
#[derive(serde::Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub(crate) struct SearchResponse {
    pub(super) count: u64,
    pub(super) page: usize,
    pub(super) total_pages: usize,
    pub(super) page_size: usize,
    pub(super) sort: &'static str,
    pub(super) dir: &'static str,
    pub(super) booth_counts: BTreeMap<String, u64>,
    pub(super) smart_counts: BTreeMap<String, u64>,
    pub(super) feature_counts: BTreeMap<String, u64>,
    pub(super) items: Vec<db::ItemResponse>,
    pub(super) semantic: SemanticStatus,
    /// what the search read the query's words as: the site marks those tokens
    pub(super) recognized: Vec<Recognized>,
    pub(super) trace: Vec<TraceStep>,
    pub(super) timing: Timing,
    /// for a search that finds nothing, asked with `without=`: what it finds without each group, in order
    pub(super) wider_counts: Vec<u64>,
    /// the query's words matched nothing as typed, so its word matches allow one typo per long word; or a word was
    /// read as the model whose name it misspells
    pub(super) typo_tolerant: bool,
    /// a word was read as the model whose name it misspells; `typo=0` asks for the words as typed
    pub(super) name_typo: bool,
    /// BOOTH tags that translate the query, searched too, when items only they found are among the results;
    /// `xl=0` asks for the words alone
    pub(super) expanded_with: Vec<String>,
    pub(super) recommendation: RecommendationStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub(super) recommendation_version: Option<u64>,
}

/// Query words the search took as a model (matching what fits it) or a smart category (matching what is in it):
/// the models in query order, then the category.
#[derive(serde::Serialize, Debug, PartialEq)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub(crate) struct Recognized {
    pub(crate) kind: RecognizedKind,
    pub(crate) slug: String,
    /// as typed
    pub(crate) words: Vec<String>,
    /// the words misspell the model's name, which no item has as a word
    pub(crate) typo: bool,
}

#[derive(serde::Serialize, Debug, PartialEq)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub(crate) enum RecognizedKind {
    Model,
    Category,
}

/// `models` and `typos`: as `split_names` returns them; `category`: the smart category `meaning` names as a whole,
/// all its words.
pub(super) fn recognized(models: &[(String, Vec<&str>)], typos: &[&str], category: Option<&String>, meaning: &str) -> Vec<Recognized> {
    let entry = |kind, slug: &String, words: Vec<&str>, typo| Recognized { kind, slug: slug.clone(), words: words.into_iter().map(str::to_owned).collect(), typo };
    let models = models.iter().map(|(slug, words)| entry(RecognizedKind::Model, slug, words.clone(), words.iter().all(|w| typos.contains(w))));
    models.chain(category.map(|c| entry(RecognizedKind::Category, c, meaning.split_whitespace().collect(), false))).collect()
}

/// Whether meaning-based matches were used for this search.
#[derive(serde::Serialize, Clone, Copy)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub(crate) enum SemanticStatus {
    Used,
    /// no embeddings model, or no text query
    Off,
    /// the provider failed, an embedding budget refused the request, or no provider slot came free in time
    Unavailable,
    /// the provider is still working on the query's embedding after the search's wait; the request runs on and fills
    /// the caches, so the same search a moment later uses it
    Pending,
    /// not needed (sem=0 from a later page, the query only names models, or it names an item by its link or number)
    Skipped,
}

#[derive(serde::Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct TraceStep {
    step: &'static str,
    ms: f64,
}

#[derive(serde::Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub(crate) struct Timing {
    // Catalogue CPU work only; embedding, permit wait and item hydration are separate trace steps.
    pub(crate) search_ms: f64,
    pub(crate) total_ms: f64,
}

/// Per-request timing, returned as `trace` so the site can show where the time went.
#[derive(Default)]
pub(super) struct Trace {
    pub(super) steps: Vec<TraceStep>,
    last: Option<Instant>,
}

impl Trace {
    pub(super) fn start(&mut self) {
        self.last = Some(Instant::now());
    }
    /// Records the time since `start` or the previous step.
    pub(super) fn step(&mut self, name: &'static str) {
        let now = Instant::now();
        let ms = self.last.map_or(0.0, |t| now.duration_since(t).as_secs_f64() * 1e3);
        self.steps.push(TraceStep { step: name, ms: (ms * 10.0).round() / 10.0 });
        self.last = Some(now);
    }
}

#[cfg(test)]
mod recognized_tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn models_then_the_category_with_their_words() {
        let named = vec![("mao".to_owned(), vec!["Mao"]), ("shinano".to_owned(), vec!["shinnano"])];
        let r = serde_json::to_value(recognized(&named, &["shinnano"], Some(&"hair--short".to_owned()), "short hair")).unwrap();
        assert_eq!(
            r,
            json!([
                { "kind": "model", "slug": "mao", "words": ["Mao"], "typo": false },
                { "kind": "model", "slug": "shinano", "words": ["shinnano"], "typo": true },
                { "kind": "category", "slug": "hair--short", "words": ["short", "hair"], "typo": false },
            ])
        );
        assert_eq!(recognized(&[], &[], None, "dress"), vec![]);
    }
}
