use axum::extract::{Path, Query};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{Value, json};

use super::*;
use crate::ApiError;
use crate::limit::RateLimited;

#[derive(serde::Deserialize)]
struct Number {
    #[allow(dead_code)]
    n: i64,
}

/// Each kind of error, under `/api/v1` and under `/api`.
fn errors() -> Router {
    let routes = Router::new()
        .route(
            "/refused",
            get(|| async { Err::<(), _>(ApiError::from(Refusal::SignInRequired)) }),
        )
        .route(
            "/refused-with",
            get(|| async { Err::<(), _>(Refusal::BadPreferences.with("unknown preference")) }),
        )
        .route(
            "/offered",
            get(|| async {
                Err::<(), _>(RateLimited {
                    retry_after: 7,
                    offer: Some("0x-site".into()),
                })
            }),
        )
        .route(
            "/limited",
            get(|| async { Err::<(), _>(RateLimited::after(3)) }),
        )
        .route(
            "/locked",
            get(|| async { Err::<(), _>(ApiError::Locked(Refusal::TooManyAttempts, 9)) }),
        )
        .route(
            "/failed",
            get(|| async { Err::<(), _>(ApiError::from(std::io::Error::other("the cause"))) }),
        )
        .route("/body", post(|Json(_): Json<Number>| async { "read" }))
        .route("/query", get(|Query(_): Query<Number>| async { "read" }))
        .route("/items/{id}", get(|Path(_): Path<i64>| async { "read" }))
        // a route written wrongly: Axum answers 500 with what is wrong in the code
        .route(
            "/broken/{id}",
            get(|Path(_): Path<(i64, i64)>| async { "read" }),
        );
    Router::new()
        .nest("/api/v1", routes.clone())
        .nest("/api", routes)
        .layer(axum::middleware::from_fn(answer))
}

async fn serve(app: Router) -> String {
    crate::install_tls();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        axum::serve(
            listener,
            app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
        )
        .await
    });
    base
}

/// Status, media type, `Retry-After` and body of an answer.
async fn read(r: reqwest::RequestBuilder) -> (u16, String, Option<String>, Value) {
    let r = r.send().await.unwrap();
    let header = |name: &str| {
        r.headers()
            .get(name)
            .map(|v| v.to_str().unwrap().to_owned())
    };
    let (status, media, retry) = (
        r.status().as_u16(),
        header("content-type").unwrap_or_default(),
        header("retry-after"),
    );
    let text = r.text().await.unwrap();
    (
        status,
        media,
        retry,
        serde_json::from_str(&text).unwrap_or(Value::String(text)),
    )
}

/// An answer of the router `main` serves, which must be one the spec gives.
fn checked(
    method: reqwest::Method,
    path: &str,
    answer: (u16, String, Option<String>, Value),
) -> (u16, String, Option<String>, Value) {
    crate::v1::spec_tests::check(
        &method,
        path,
        StatusCode::from_u16(answer.0).unwrap(),
        Some(&answer.1),
        &answer.3.to_string(),
    );
    answer
}

fn problem(status: u16, code: &str, title: &str) -> Value {
    json!({ "type": format!("https://boothdex.dev/problems/{code}"), "title": title, "status": status, "code": code })
}

#[tokio::test]
async fn errors_under_v1_are_problems_with_their_status_and_headers() {
    let base = serve(errors()).await;
    let http = reqwest::Client::new();
    let get = |path: &str| read(http.get(format!("{base}/api/v1{path}")));
    let pj = "application/problem+json".to_owned();

    assert_eq!(
        get("/refused").await,
        (
            401,
            pj.clone(),
            None,
            problem(401, "sign_in_required", "Sign in required")
        )
    );
    let mut with = problem(400, "bad_preferences", "Invalid preferences.");
    with["detail"] = json!("unknown preference");
    assert_eq!(get("/refused-with").await, (400, pj.clone(), None, with));
    let mut offered = problem(
        429,
        "verification_offered",
        "Too many requests. Try again shortly.",
    );
    offered["site_key"] = json!("0x-site");
    assert_eq!(
        get("/offered").await,
        (429, pj.clone(), Some("7".into()), offered)
    );
    assert_eq!(
        get("/limited").await,
        (
            429,
            pj.clone(),
            Some("3".into()),
            problem(429, "rate_limited", "Too many requests. Try again shortly.")
        )
    );
    let locked = problem(
        429,
        "too_many_attempts",
        "Too many attempts. Try again later.",
    );
    assert_eq!(
        get("/locked").await,
        (429, pj.clone(), Some("9".into()), locked)
    );
    // the cause goes to the log, never to the caller
    assert_eq!(
        get("/failed").await,
        (
            500,
            pj.clone(),
            None,
            problem(500, "internal", "Internal error.")
        )
    );
    assert_eq!(
        get("/broken/1").await,
        (
            500,
            pj.clone(),
            None,
            problem(500, "internal", "Internal error.")
        )
    );
    assert_eq!(
        get("/nothing").await,
        (
            404,
            pj.clone(),
            None,
            problem(404, "not_found", "Not Found")
        )
    );

    // Axum's rejections, with what it could not read as the detail
    let rejected = |answer: (u16, String, Option<String>, Value), status: u16, detail: &str| {
        assert_eq!((answer.0, &answer.1), (status, &pj), "{detail}");
        assert_eq!(answer.3["code"], "bad_request");
        assert_eq!(answer.3["status"], status);
        assert!(
            answer.3["detail"].as_str().unwrap().contains(detail),
            "{}",
            answer.3
        );
    };
    rejected(
        read(
            http.post(format!("{base}/api/v1/body"))
                .json(&json!({ "n": "x" })),
        )
        .await,
        422,
        "n: invalid type",
    );
    rejected(
        read(http.post(format!("{base}/api/v1/body")).body("{}")).await,
        415,
        "Content-Type",
    );
    let oversized = http
        .post(format!("{base}/api/v1/body"))
        .header("content-type", "application/json")
        .body(vec![b' '; 2 * 1024 * 1024 + 1]);
    rejected(read(oversized).await, 413, "length limit exceeded");
    rejected(get("/query?n=x").await, 400, "n: invalid digit");
    rejected(get("/items/abc").await, 400, "Cannot parse");
    let wrong_method = http
        .get(format!("{base}/api/v1/body"))
        .send()
        .await
        .unwrap();
    assert_eq!(wrong_method.headers()["allow"], "POST");
    assert_eq!(
        read(http.get(format!("{base}/api/v1/body"))).await,
        (
            405,
            pj,
            None,
            problem(405, "method_not_allowed", "Method Not Allowed")
        )
    );

    // success is left alone
    assert_eq!(get("/query?n=1").await.3, json!("read"));
}

#[tokio::test]
async fn the_old_routes_keep_their_json() {
    let base = serve(errors()).await;
    let http = reqwest::Client::new();
    let get = |path: &str| read(http.get(format!("{base}/api{path}")));
    let js = "application/json".to_owned();

    assert_eq!(
        get("/refused").await,
        (
            401,
            js.clone(),
            None,
            json!({ "ok": false, "code": "sign_in_required", "error": "Sign in required" })
        )
    );
    let offered = json!({ "ok": false, "code": "verification_offered", "error": "Too many requests. Try again shortly.", "site_key": "0x-site" });
    assert_eq!(
        get("/offered").await,
        (429, js.clone(), Some("7".into()), offered)
    );
    let locked = json!({ "ok": false, "code": "too_many_attempts", "error": "Too many attempts. Try again later." });
    assert_eq!(
        get("/locked").await,
        (429, js.clone(), Some("9".into()), locked)
    );
    assert_eq!(
        get("/failed").await,
        (
            500,
            js,
            None,
            json!({ "ok": false, "error": "internal error" })
        )
    );
    assert_eq!(get("/query?n=x").await.1, "text/plain; charset=utf-8");
}

/// Through the router `main` serves: a write refused before any route runs is a problem too.
#[tokio::test]
async fn the_served_router_answers_v1_with_problems() {
    let base = serve(crate::app(crate::state::test_state())).await;
    let http = reqwest::Client::new();
    let pj = "application/problem+json".to_owned();
    let nothing = checked(
        reqwest::Method::GET,
        "/nothing",
        read(http.get(format!("{base}/api/v1/nothing"))).await,
    );
    assert_eq!(
        nothing,
        (
            404,
            pj.clone(),
            None,
            problem(404, "not_found", "Not Found")
        )
    );
    let cross_site = http
        .post(format!("{base}/api/v1/nothing"))
        .header("sec-fetch-site", "cross-site");
    let refused = problem(
        403,
        "cross_site_request",
        "Requests from another site can't change anything.",
    );
    assert_eq!(
        checked(reqwest::Method::POST, "/nothing", read(cross_site).await),
        (403, pj, None, refused)
    );
    assert_eq!(
        http.get(format!("{base}/api/nothing"))
            .send()
            .await
            .unwrap()
            .headers()
            .get("content-type"),
        None
    );
}

#[tokio::test]
async fn while_starting_v1_answers_a_problem_and_the_old_routes_their_json() {
    let base = serve(crate::starting_app()).await;
    let http = reqwest::Client::new();
    let starting = problem(503, "starting", "The service is starting.");
    let items = checked(
        reqwest::Method::GET,
        "/items",
        read(http.get(format!("{base}/api/v1/items"))).await,
    );
    assert_eq!(
        items,
        (
            503,
            "application/problem+json".into(),
            Some("5".into()),
            starting
        )
    );
    let old = json!({ "ok": false, "starting": true, "error": "Starting up" });
    assert_eq!(
        read(http.get(format!("{base}/api/health"))).await,
        (503, "application/json".into(), Some("5".into()), old)
    );
}
