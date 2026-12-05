//! Version 1 through the router `main` serves: every operation of the spec is routed, every `/me` operation needs a
//! session, each route draws from its rate-limit bucket, and the answers have the spec's shapes.

use std::sync::Arc;

use reqwest::{Method, StatusCode};
use serde_json::{Value, json};
use sqlx::PgPool;

use crate::AppState;

/// Each operation of docs/openapi.yaml: method, path, and whether it reads the session.
fn operations() -> Vec<(Method, String, bool)> {
    let mut found: Vec<(Method, String, bool)> = Vec::new();
    let mut path = None;
    for line in super::SPEC.lines().take_while(|l| *l != "components:") {
        if let Some(p) = line.strip_prefix("  /").and_then(|p| p.strip_suffix(':')) {
            path = Some(format!("/{p}"));
        } else if let Some(method) = line.strip_prefix("    ").and_then(|m| m.strip_suffix(':')).filter(|m| ["get", "post", "put", "patch", "delete"].contains(m)) {
            found.push((method.to_uppercase().parse().unwrap(), path.clone().unwrap(), false));
        } else if line.starts_with("      security: [{ session") {
            found.last_mut().unwrap().2 = true;
        }
    }
    assert!(found.len() > 40, "read {} operations", found.len());
    found
}

/// A body each operation's own check reads, so a request without a session reaches it.
fn body(method: &Method, path: &str) -> Value {
    match (method.as_str(), path) {
        ("DELETE", "/me") => json!({ "password": "x" }),
        ("PUT", "/me/password") => json!({ "current": "x", "new": "0123456789" }),
        ("PUT", "/me/avatars") => json!({ "slugs": [] }),
        ("POST", "/me/views") => json!({ "views": [] }),
        ("POST", "/me/saved-searches") => json!({ "name": "n", "query": "" }),
        ("PATCH", "/me/saved-searches/{id}") => json!({ "name": "n" }),
        _ => json!({}),
    }
}

async fn serve(state: Arc<AppState>) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/api/v1", listener.local_addr().unwrap());
    let app = crate::app(state);
    tokio::spawn(async move { axum::serve(listener, app.into_make_service_with_connect_info::<std::net::SocketAddr>()).await });
    base
}

async fn send(base: &str, method: Method, path: &str, headers: &[(&str, &str)], body: Option<Value>) -> (StatusCode, Value) {
    let mut request = reqwest::Client::new().request(method, format!("{base}{path}"));
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    if let Some(body) = body {
        request = request.json(&body);
    }
    let r = request.send().await.unwrap();
    let status = r.status();
    (status, serde_json::from_str(&r.text().await.unwrap()).unwrap_or(Value::Null))
}

#[sqlx::test(migrations = "../core/migrations")]
#[ignore = "requires PostgreSQL with pgvector"]
async fn every_operation_of_the_spec_is_routed(pool: PgPool) {
    crate::search_tests::multi_thread(async move {
        crate::account::tests::signed_in(&pool).await;
        let base = serve(crate::account::test_state(pool)).await;
        for (method, path, _) in operations() {
            let concrete = path.replace("{id}", "1");
            let (status, answer) = send(&base, method.clone(), &concrete, &[("cookie", "session=tok-a")], Some(body(&method, &path))).await;
            assert!(!["not_found", "method_not_allowed"].contains(&answer["code"].as_str().unwrap_or_default()), "{method} {path}: {status} {answer}");
        }
        // a route missing from the spec's list is not served
        let (status, answer) = send(&base, Method::GET, "/me/searches", &[], None).await;
        assert_eq!((status, answer["code"].as_str()), (StatusCode::NOT_FOUND, Some("not_found")));
    })
    .await;
}

/// The API before version 1 is not served (owner, 2026-12-04: no compatibility layer).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_routes_before_version_1_are_gone() {
    let base = serve(crate::state::test_state()).await;
    let root = base.trim_end_matches("/v1");
    let get = ["/search", "/related", "/rss", "/palette", "/items", "/items/1/gallery", "/avatars", "/authors", "/tags", "/booth-tags"];
    let more = ["/categories", "/guestbook", "/account", "/account/registration", "/account/sessions", "/account/preferences"];
    let gone = get.iter().chain(&more).chain(&["/account/favourites", "/account/views"]).map(|p| (Method::GET, *p));
    let writes = [
        (Method::POST, "/verify"),
        (Method::POST, "/guestbook"),
        (Method::POST, "/account/register"),
        (Method::POST, "/account/login"),
        (Method::POST, "/account/logout"),
        (Method::POST, "/account/password"),
        (Method::PATCH, "/account/profile"),
        (Method::PUT, "/account/favourites/1"),
        (Method::DELETE, "/account/sessions/1"),
    ];
    for (method, path) in gone.chain(writes) {
        let (status, _) = send(root, method.clone(), path, &[], None).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{method} /api{path}");
    }
}

/// The served document is docs/openapi.yaml as built, in YAML's media type.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_specification_is_served() {
    let state = crate::state::test_state();
    // no Turnstile: the lookups' bucket reads these settings instead of the database
    state.turnstile.store(Some(Arc::new(crate::turnstile::resolve(&json!({}), |_| None))));
    let base = serve(state).await;
    let r = reqwest::get(format!("{base}/openapi.yaml")).await.unwrap();
    let header = |name: &str| r.headers()[name].to_str().unwrap().to_owned();
    assert_eq!((r.status(), header("content-type"), header("cache-control")), (StatusCode::OK, "application/yaml".into(), "public, max-age=300".into()));
    assert_eq!(r.text().await.unwrap(), super::SPEC);
}

#[sqlx::test(migrations = "../core/migrations")]
#[ignore = "requires PostgreSQL with pgvector"]
async fn every_account_operation_needs_a_session(pool: PgPool) {
    crate::search_tests::multi_thread(async move {
        let base = serve(crate::account::test_state(pool)).await;
        let secured: Vec<_> = operations().into_iter().filter(|(_, _, secured)| *secured).collect();
        assert!(secured.len() >= 20, "read {} operations", secured.len());
        for (method, path, _) in secured {
            let (status, answer) = send(&base, method.clone(), &path.replace("{id}", "1"), &[], Some(body(&method, &path))).await;
            assert_eq!((status, answer["code"].as_str()), (StatusCode::UNAUTHORIZED, Some("sign_in_required")), "{method} {path}");
        }
    })
    .await;
}

/// Takes a token for an address; false once the bucket is empty.
type Drain<'a> = Box<dyn Fn(std::net::IpAddr) -> bool + 'a>;

/// Today's numbers of a tiered bucket, which every request draws from.
fn tiered(bucket: &crate::limit::Tiered) -> Drain<'_> {
    Box::new(move |ip| bucket.base.take(ip).is_ok())
}

fn single(bucket: &crate::limit::RateLimiter) -> Drain<'_> {
    Box::new(move |ip| bucket.take(ip).is_ok())
}

/// Each route answers 429 once its bucket (limit.rs `Limits`) is empty for the visitor; a visitor's address is its own.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn each_route_draws_from_its_bucket() {
    let state = crate::state::test_state();
    // no Turnstile: the tiered buckets read these settings instead of the database
    state.turnstile.store(Some(Arc::new(crate::turnstile::resolve(&json!({}), |_| None))));
    let base = serve(state.clone()).await;
    let l = &state.limits;
    let login = json!({ "login": "ann", "password": "0123456789" });
    let register = json!({ "display_name": "Ann", "username": "ann", "email": "ann@example.test", "password": "0123456789" });
    let entry = json!({ "nickname": "Ann", "body": "hi", "token": "x" });
    let cases: Vec<(Method, &str, Option<Value>, Drain<'_>)> = vec![
        (Method::GET, "/items", None, tiered(&l.search)),
        (Method::GET, "/items/facets", None, tiered(&l.search)),
        (Method::GET, "/me/favorites", None, tiered(&l.search)),
        (Method::GET, "/me/favorites/facets", None, tiered(&l.search)),
        (Method::GET, "/me/recommendations", None, tiered(&l.search)),
        (Method::GET, "/me/recommendations/facets", None, tiered(&l.search)),
        (Method::GET, "/search/suggestions?q=x", None, tiered(&l.palette)),
        (Method::GET, "/items/1", None, tiered(&l.item)),
        (Method::GET, "/items/batch?id=1", None, tiered(&l.item)),
        (Method::GET, "/items/batch?id=1&id=2", None, tiered(&l.items)),
        (Method::GET, "/items/1/images", None, tiered(&l.gallery)),
        (Method::GET, "/avatars", None, tiered(&l.lookup)),
        (Method::GET, "/shops", None, tiered(&l.lookup)),
        (Method::GET, "/tags", None, tiered(&l.lookup)),
        (Method::GET, "/booth-tags", None, tiered(&l.lookup)),
        (Method::GET, "/categories", None, tiered(&l.lookup)),
        (Method::GET, "/openapi.yaml", None, tiered(&l.lookup)),
        (Method::GET, "/guestbook/entries", None, tiered(&l.lookup)),
        (Method::GET, "/items/feed", None, single(&l.rss)),
        (Method::GET, "/search/related?q=x", None, single(&l.related)),
        (Method::POST, "/auth/login", Some(login), single(&l.auth)),
        (Method::POST, "/auth/register", Some(register), single(&l.auth)),
        (Method::POST, "/guestbook/entries", Some(entry), single(&l.guestbook)),
        (Method::PUT, "/me/favorites/1", None, single(&l.account)),
        (Method::POST, "/auth/logout", None, single(&l.account)),
        (Method::DELETE, "/me/views", None, single(&l.account)),
    ];
    for (i, (method, path, body, drain)) in cases.into_iter().enumerate() {
        let ip = format!("198.51.100.{i}");
        while drain(ip.parse().unwrap()) {}
        let (status, answer) = send(&base, method.clone(), path, &[("x-forwarded-for", &ip)], body).await;
        assert_eq!((status, answer["code"].as_str()), (StatusCode::TOO_MANY_REQUESTS, Some("rate_limited")), "{method} {path}");
    }
}
