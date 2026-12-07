//! What the catalogue lookups of version 1 share (`/api/v1/avatars`, `/shops`, `/tags`, `/booth-tags`,
//! `/categories`, v1/catalogue.rs): their browser and CDN caching and the rate limit of the group.

use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use serde_json::Value;

use crate::{AppState, limit};

/// The lists change only when the catalogue snapshot is rebuilt: normally at most once per 5 minutes (snapshot.rs;
/// an admin "reload now" can rebuild sooner). A browser or the CDN may keep an answer 5 minutes, so a repeated
/// typeahead word or picker opening is not asked again; after a forced reload a kept list lags up to that long.
const LOOKUP_CACHE: &str = "public, max-age=300";

pub(crate) fn cached(body: Value) -> Response {
    (
        [(axum::http::header::CACHE_CONTROL, LOOKUP_CACHE)],
        Json(body),
    )
        .into_response()
}

pub(crate) async fn lookup_rate_limit(
    State(s): State<Arc<AppState>>,
    limit::ClientIp(ip): limit::ClientIp,
    tier: limit::Tier,
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    if let Err(r) = s.limits.lookup.check(ip, &tier).await {
        return r.into_response();
    }
    next.run(req).await
}

#[cfg(test)]
mod tests {
    use axum::extract::{RawQuery, State};
    use axum::http::header::CACHE_CONTROL;
    use axum::response::IntoResponse;

    #[tokio::test]
    async fn lookups_may_be_kept_for_a_few_minutes() {
        let state = crate::state::test_state();
        let tags =
            crate::v1::lookup(|s| &s.tags)(State(state.clone()), RawQuery(Some("q=hair".into())))
                .await
                .into_response();
        assert_eq!(tags.headers()[CACHE_CONTROL], super::LOOKUP_CACHE);
        let categories = crate::v1::categories(State(state)).await.into_response();
        assert_eq!(categories.headers()[CACHE_CONTROL], super::LOOKUP_CACHE);
    }
}
