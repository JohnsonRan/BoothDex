//! Version 1 answers every error as `application/problem+json` (RFC 9457) with a stable `code` (docs/openapi.yaml,
//! `Problem`). Whoever refuses a request attaches its `Problem` to the response (`ApiError`, `RateLimited`), and
//! `answer` renders it for a request under `/api/v1`; the admin routes keep their JSON. An error response without one,
//! Axum's rejection of a path, query or body, an unknown path or a wrong method, is read from its status.

use std::borrow::Cow;

use axum::body::Body;
use axum::extract::Request;
use axum::http::{HeaderValue, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use serde_json::json;

use crate::error::Refusal;

const MEDIA_TYPE: &str = "application/problem+json";
/// An identifier, not a page to fetch (docs/openapi.yaml, `Problem.type`).
const TYPE_BASE: &str = "https://boothdex.dev/problems/";
/// Axum's rejections say what in the request it could not read in a line or two.
const MAX_DETAIL: usize = 4096;

#[derive(Clone, Debug)]
pub(crate) struct Problem {
    status: StatusCode,
    code: Cow<'static, str>,
    title: Cow<'static, str>,
    detail: Option<Cow<'static, str>>,
    /// the Turnstile site key of the check that lifts a rate limit (`verification_offered`)
    site_key: Option<String>,
}

impl Problem {
    pub(crate) fn new(status: StatusCode, code: &'static str, title: &'static str) -> Self {
        Self {
            status,
            code: code.into(),
            title: title.into(),
            detail: None,
            site_key: None,
        }
    }

    /// The refusal's listed message is the title; a message of its own (`Refusal::with`) is the detail.
    pub(crate) fn refused(refusal: Refusal, message: Cow<'static, str>) -> Self {
        let (status, title) = refusal.parts();
        let code = serde_json::to_value(refusal)
            .ok()
            .and_then(|v| v.as_str().map(str::to_owned))
            .unwrap_or_default();
        let detail = (message != title).then_some(message);
        Self {
            status,
            code: code.into(),
            title: title.into(),
            detail,
            site_key: None,
        }
    }

    pub(crate) fn internal() -> Self {
        Self::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal",
            "Internal error.",
        )
    }

    pub(crate) fn rate_limited(title: &'static str, site_key: Option<String>) -> Self {
        let code = if site_key.is_some() {
            "verification_offered"
        } else {
            "rate_limited"
        };
        Self {
            site_key,
            ..Self::new(StatusCode::TOO_MANY_REQUESTS, code, title)
        }
    }

    /// An error response nobody described: Axum's own, whose body says what it could not read.
    fn from_status(status: StatusCode, detail: Option<String>) -> Self {
        let title = status.canonical_reason().unwrap_or("Error");
        let problem = match status {
            StatusCode::NOT_FOUND => Self::new(status, "not_found", title),
            StatusCode::METHOD_NOT_ALLOWED => Self::new(status, "method_not_allowed", title),
            s if s.is_server_error() => {
                return Self {
                    status,
                    ..Self::internal()
                };
            }
            _ => Self::new(status, "bad_request", title),
        };
        Self {
            detail: detail.map(Into::into),
            ..problem
        }
    }

    fn body(&self) -> String {
        let mut body = json!({ "type": format!("{TYPE_BASE}{}", self.code), "title": self.title, "status": self.status.as_u16(), "code": self.code });
        if let Some(detail) = &self.detail {
            body["detail"] = json!(detail);
        }
        if let Some(site_key) = &self.site_key {
            body["site_key"] = json!(site_key);
        }
        body.to_string()
    }
}

impl IntoResponse for Problem {
    fn into_response(self) -> Response {
        (
            self.status,
            [(header::CONTENT_TYPE, MEDIA_TYPE)],
            self.body(),
        )
            .into_response()
    }
}

pub(crate) fn is_v1(path: &str) -> bool {
    path == "/api/v1" || path.starts_with("/api/v1/")
}

/// Renders the error responses of `/api/v1` as problems, keeping their status and headers (`Retry-After`, `Allow`).
pub(crate) async fn answer(req: Request, next: Next) -> Response {
    let v1 = is_v1(req.uri().path());
    let response = next.run(req).await;
    if !v1 || !(response.status().is_client_error() || response.status().is_server_error()) {
        return response;
    }
    let (mut parts, body) = response.into_parts();
    let problem = match parts.extensions.remove::<Problem>() {
        Some(problem) => problem,
        None => {
            let text = axum::body::to_bytes(body, MAX_DETAIL)
                .await
                .ok()
                .and_then(|b| String::from_utf8(b.to_vec()).ok());
            Problem::from_status(parts.status, text.filter(|t| !t.is_empty()))
        }
    };
    parts.headers.remove(header::CONTENT_LENGTH);
    parts
        .headers
        .insert(header::CONTENT_TYPE, HeaderValue::from_static(MEDIA_TYPE));
    Response::from_parts(parts, Body::from(problem.body()))
}

#[cfg(test)]
#[path = "problem_tests.rs"]
mod tests;
