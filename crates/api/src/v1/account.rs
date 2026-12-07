//! Signing in and the account's own data in version 1: `/auth/*` and `/me/*`. A change answers the account, the list
//! it changed, or 204; every `/me` route answers 401 without a session.

use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};

use crate::account::sign_in::{Login, Register};
use crate::account::{favourites, owned, profile, require_user, searches, session, sign_in, views};
use crate::limit::ClientIp;
use crate::{ApiError, AppState, pass};

pub(crate) async fn register(
    State(s): State<Arc<AppState>>,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    Json(b): Json<Register>,
) -> Result<Response, ApiError> {
    let (cookie, id) = sign_in::sign_up(&s, ip, &headers, b).await?;
    Ok((
        StatusCode::CREATED,
        [(header::SET_COOKIE, cookie)],
        Json(profile::account(&s.pool, id).await?),
    )
        .into_response())
}

pub(crate) async fn login(
    State(s): State<Arc<AppState>>,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    Json(b): Json<Login>,
) -> Result<Response, ApiError> {
    let (cookie, id) = sign_in::sign_in(&s, ip, &headers, b).await?;
    Ok((
        [(header::SET_COOKIE, cookie)],
        Json(profile::account(&s.pool, id).await?),
    )
        .into_response())
}

pub(crate) async fn logout(
    State(s): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    session::end_session(&s, &headers).await?;
    Ok((
        StatusCode::NO_CONTENT,
        [(header::SET_COOKIE, session::clear_cookie())],
    )
        .into_response())
}

pub(crate) async fn verify(
    State(s): State<Arc<AppState>>,
    ClientIp(ip): ClientIp,
    Json(b): Json<pass::Verify>,
) -> Result<Response, ApiError> {
    Ok((
        StatusCode::NO_CONTENT,
        [(header::SET_COOKIE, pass::grant(&s, ip, b).await?)],
    )
        .into_response())
}

pub(crate) async fn me(
    State(s): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    let u = require_user(&s, &headers).await?;
    Ok(Json(profile::account(&s.pool, u.id).await?))
}

pub(crate) async fn update_me(
    State(s): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(b): Json<profile::Profile>,
) -> Result<Json<Value>, ApiError> {
    let id = profile::rename(&s, &headers, b).await?;
    Ok(Json(profile::account(&s.pool, id).await?))
}

pub(crate) async fn delete_me(
    State(s): State<Arc<AppState>>,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    Json(b): Json<profile::DeleteAccount>,
) -> Result<Response, ApiError> {
    profile::remove_account(&s, ip, &headers, b).await?;
    Ok((
        StatusCode::NO_CONTENT,
        [(header::SET_COOKIE, session::clear_cookie())],
    )
        .into_response())
}

pub(crate) async fn change_password(
    State(s): State<Arc<AppState>>,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    Json(b): Json<profile::ChangePassword>,
) -> Result<StatusCode, ApiError> {
    profile::set_password(&s, ip, &headers, b).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub(crate) async fn owned_avatars(
    State(s): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Result<Json<owned::OwnedAvatars>, ApiError> {
    Ok(Json(owned::owned(&s, &headers).await?))
}

pub(crate) async fn set_owned_avatars(
    State(s): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(b): Json<owned::Slugs>,
) -> Result<Json<owned::OwnedAvatars>, ApiError> {
    Ok(Json(owned::replace(&s, &headers, b).await?))
}

pub(crate) async fn add_favourite(
    State(s): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(item): Path<i64>,
) -> Result<StatusCode, ApiError> {
    favourites::favourite(&s, &headers, item).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub(crate) async fn remove_favourite(
    State(s): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(item): Path<i64>,
) -> Result<StatusCode, ApiError> {
    favourites::unfavourite(&s, &headers, item).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Records the views and answers the history after them.
pub(crate) async fn add_views(
    State(s): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(b): Json<views::Views>,
) -> Result<Response, ApiError> {
    views::record_views(&s, &headers, b).await?;
    views::list_views(State(s), headers).await
}

pub(crate) async fn clear_views(
    State(s): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Result<StatusCode, ApiError> {
    views::forget_views(&s, &headers).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub(crate) async fn sessions(
    State(s): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    Ok(Json(
        json!({ "items": session::own_sessions(&s, &headers).await? }),
    ))
}

pub(crate) async fn remove_session(
    State(s): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    session::sign_out_session(&s, &headers, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub(crate) async fn saved_searches(
    State(s): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    Ok(Json(
        json!({ "items": searches::list(&s, &headers).await? }),
    ))
}

pub(crate) async fn add_saved_search(
    State(s): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(b): Json<searches::NewSearch>,
) -> Result<Response, ApiError> {
    Ok((
        StatusCode::CREATED,
        Json(searches::add(&s, &headers, b).await?),
    )
        .into_response())
}

pub(crate) async fn rename_saved_search(
    State(s): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Json(b): Json<searches::SearchName>,
) -> Result<Json<searches::SavedSearch>, ApiError> {
    Ok(Json(searches::rename(&s, &headers, id, b).await?))
}

pub(crate) async fn remove_saved_search(
    State(s): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    searches::remove(&s, &headers, id).await?;
    Ok(StatusCode::NO_CONTENT)
}
