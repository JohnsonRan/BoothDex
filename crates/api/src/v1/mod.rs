//! Version 1 of the API, under `/api/v1` (docs/openapi.yaml): every public and account route. The admin console keeps
//! `/api/admin` (admin.rs), and the readiness probe `/api/health` (main.rs) stays outside version 1.

pub(crate) mod account;
mod catalogue;
#[cfg(test)]
mod filter_tests;
mod items;
pub(crate) mod problem;
pub(crate) mod query;
#[cfg(test)]
mod saved_tests;
#[cfg(test)]
mod shape_tests;
#[cfg(test)]
pub(crate) mod spec_tests;
#[cfg(test)]
mod tests;

use std::sync::Arc;

use axum::extract::State;
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, patch, post, put};
use axum::{Json, Router};

use crate::account::passkey;
use crate::limit::ClientIp;
use crate::{ApiError, AppState, gallery, guestbook};

#[cfg(test)]
pub(crate) use catalogue::{categories, lookup, related, suggestions};
#[cfg(test)]
pub(crate) use items::{
    Facets, ItemPage, Recognition, RecognitionKind, batch, favourites, feed, list, list_facets,
    recommendations,
};

/// docs/openapi.yaml, built into the binary, so the document a server hands out describes that server's API.
pub(crate) const SPEC: &str = include_str!("../../../../docs/openapi.yaml");
/// The document changes only with a deploy. A browser keeps it 5 minutes, as it keeps the lookups (lookups.rs): a kept
/// copy lags a deploy by at most that long, and a second download within the window asks nothing.
const SPEC_CACHE: &str = "public, max-age=300";

/// Every version 1 route.
pub(crate) fn routes(state: Arc<AppState>) -> Router<Arc<AppState>> {
    // public: catalogue lookups, and this API's specification
    let lookups = Router::new()
        .route("/avatars", get(catalogue::lookup(|s| &s.avatars)))
        .route("/shops", get(catalogue::lookup(|s| &s.authors)))
        .route("/tags", get(catalogue::lookup(|s| &s.tags)))
        .route("/booth-tags", get(catalogue::lookup(|s| &s.booth_tags)))
        .route("/categories", get(catalogue::categories))
        .route("/openapi.yaml", get(spec))
        .route_layer(axum::middleware::from_fn_with_state(
            state.clone(),
            crate::lookups::lookup_rate_limit,
        ));
    // public: signing up, in and out and whether sign-up is open; every /me route reads the session itself
    let account = Router::new()
        .route(
            "/auth/registration",
            get(crate::account::sign_in::registration),
        )
        .route("/auth/register", post(account::register))
        .route("/auth/login", post(account::login))
        .route("/auth/logout", post(account::logout))
        .route(
            "/me",
            get(account::me)
                .patch(account::update_me)
                .delete(account::delete_me),
        )
        .route("/me/password", put(account::change_password))
        .route(
            "/me/preferences",
            get(crate::account::profile::get_preferences)
                .patch(crate::account::profile::put_preferences),
        )
        .route(
            "/me/avatars",
            get(account::owned_avatars).put(account::set_owned_avatars),
        )
        .route("/me/favorites", get(items::favourites))
        .route("/me/favorites/facets", get(items::favourite_facets))
        .route(
            "/me/favorites/ids",
            get(crate::account::favourites::list_favourites),
        )
        .route(
            "/me/favorites/{id}",
            put(account::add_favourite).delete(account::remove_favourite),
        )
        .route("/me/recommendations", get(items::recommendations))
        .route(
            "/me/recommendations/facets",
            get(items::recommendation_facets),
        )
        .route(
            "/me/views",
            get(crate::account::views::list_views)
                .post(account::add_views)
                .delete(account::clear_views),
        )
        .route(
            "/me/saved-searches",
            get(account::saved_searches).post(account::add_saved_search),
        )
        .route(
            "/me/saved-searches/{id}",
            patch(account::rename_saved_search).delete(account::remove_saved_search),
        )
        .route("/me/sessions", get(account::sessions))
        .route("/me/sessions/{id}", delete(account::remove_session))
        // step-up and passkeys (account/passkey/); a body that carries a credential is held to `BODY_LIMIT`
        .route(
            "/me/reauth",
            get(passkey::reauth::status)
                .post(passkey::reauth::finish)
                .layer(credential_limit()),
        )
        .route("/me/reauth/options", post(passkey::reauth::options))
        .route("/me/reauth/password", post(passkey::reauth::password))
        .route(
            "/me/passkeys",
            get(passkey::manage::list)
                .post(passkey::register::finish)
                .layer(credential_limit()),
        )
        .route("/me/passkeys/options", post(passkey::register::options))
        .route(
            "/me/passkeys/{id}",
            patch(passkey::manage::rename).delete(passkey::manage::remove),
        )
        .route_layer(axum::middleware::from_fn_with_state(
            state,
            crate::account::account_write_rate_limit,
        ));
    let routes = Router::new()
        // public: the search, its facets, item records and galleries, the feed and the search helps
        .route("/items", get(items::list))
        .route("/items/facets", get(items::list_facets))
        .route("/items/batch", get(items::batch))
        .route("/items/feed", get(items::feed))
        .route("/items/{id}", get(items::one))
        .route("/items/{id}/images", get(gallery::gallery))
        .route("/search/suggestions", get(catalogue::suggestions))
        .route("/search/related", get(catalogue::related))
        // public: passkey sign-in, outside the account writes' limit: the challenge draws from `passkey_options`, the
        // sign-in from `auth`
        .route("/auth/passkey/options", post(passkey::login::options))
        .route(
            "/auth/passkey/login",
            post(passkey::login::login).layer(credential_limit()),
        )
        // public: a Turnstile check that lifts the stricter limits for a while
        .route("/auth/verification", post(account::verify))
        // public: anyone reads and posts
        .route(
            "/guestbook/entries",
            get(guestbook::list).post(add_guestbook_entry),
        )
        .merge(lookups)
        .merge(account);
    Router::new().nest("/api/v1", routes)
}

pub(crate) async fn add_guestbook_entry(
    State(s): State<Arc<AppState>>,
    ClientIp(ip): ClientIp,
    Json(b): Json<guestbook::NewEntry>,
) -> Result<Response, ApiError> {
    Ok((StatusCode::CREATED, Json(guestbook::add(&s, ip, b).await?)).into_response())
}

/// The body limit of the routes that carry a WebAuthn credential.
fn credential_limit() -> axum::extract::DefaultBodyLimit {
    axum::extract::DefaultBodyLimit::max(passkey::BODY_LIMIT)
}

/// `application/yaml` is YAML's registered media type (RFC 9512).
async fn spec() -> Response {
    (
        [
            (header::CONTENT_TYPE, "application/yaml"),
            (header::CACHE_CONTROL, SPEC_CACHE),
        ],
        SPEC,
    )
        .into_response()
}
