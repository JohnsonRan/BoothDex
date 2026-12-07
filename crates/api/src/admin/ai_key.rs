//! The AI key goes only to the base URL it was entered for (`key_follows_url` in admin.rs).

use std::sync::{Arc, Mutex};

use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, header};
use axum::response::IntoResponse;
use serde_json::{Value, json};
use sqlx::PgPool;

use boothdex_core::provider::{Lookup, Provider};

use super::{AiSettings, put_ai, save_ai, test_ai};
use crate::account;
use crate::state::AppState;

const NO_ENV: fn(&str) -> Option<String> = |_| None;

/// The test state with the public-address check off: these tests are about which URL a key follows, and their
/// providers are `.example` names that never resolve or loopback stand-ins.
fn loopback_state(pool: &PgPool) -> Arc<AppState> {
    with_provider(pool, || Provider::loopback(None, None))
}

/// The test state with the provider `make` builds, once `account::test_state` has installed TLS.
fn with_provider(pool: &PgPool, make: impl FnOnce() -> reqwest::Result<Provider>) -> Arc<AppState> {
    let state = Arc::try_unwrap(account::test_state(pool.clone()))
        .ok()
        .unwrap();
    Arc::new(AppState {
        provider: make().unwrap(),
        ..state
    })
}

/// Resolves each name to its addresses in `answers`, and any other to none.
fn lookup(answers: &'static [(&'static str, &'static [&'static str])]) -> Lookup {
    Arc::new(move |host| {
        let found = answers
            .iter()
            .find(|(name, _)| *name == host)
            .map_or(&[][..], |(_, a)| *a);
        let addrs = found.iter().map(|a| a.parse().unwrap()).collect();
        Box::pin(async move { Ok(addrs) })
    })
}

fn ai(base_url: Option<&str>, api_key: Option<&str>) -> AiSettings {
    AiSettings {
        base_url: base_url.map(Into::into),
        model: None,
        api_key: api_key.map(Into::into),
        reasoning_effort: None,
        embed_model: None,
    }
}

async fn stored(pool: &PgPool) -> Value {
    boothdex_core::settings::stored_ai(pool).await.unwrap()
}

/// The code of a refused save, or "ok".
async fn outcome(r: Result<impl Sized, crate::ApiError>) -> String {
    match r {
        Ok(_) => "ok".into(),
        Err(e) => {
            let body = axum::body::to_bytes(e.into_response().into_body(), 1 << 20)
                .await
                .unwrap();
            serde_json::from_slice::<Value>(&body).unwrap()["code"]
                .as_str()
                .unwrap()
                .to_owned()
        }
    }
}

async fn admin_session(pool: &PgPool) -> HeaderMap {
    let boss: i64 = sqlx::query_scalar("insert into users (username, email, display_name, password_hash, is_admin) values ('boss', 'boss@example.test', 'Boss', 'x', true) returning id")
        .fetch_one(pool)
        .await
        .unwrap();
    sqlx::query("insert into sessions (token_hash, user_id, expires_at, reauth_at, reauth_method) values ($1, $2, now() + interval '1 day', now(), 'password')")
        .bind(account::token_hash("tok-boss"))
        .bind(boss)
        .execute(pool)
        .await
        .unwrap();
    let mut h = HeaderMap::new();
    h.insert(header::COOKIE, "session=tok-boss".parse().unwrap());
    h
}

#[sqlx::test(migrations = "../core/migrations")]
#[ignore = "requires PostgreSQL with pgvector"]
async fn a_new_base_url_needs_the_key_again(pool: PgPool) {
    let state = loopback_state(&pool);
    let save = |b: AiSettings| save_ai(&state, b, NO_ENV);

    // first setup: no key stored yet, so the URL may move freely
    assert_eq!(
        outcome(save(ai(Some("https://a.example/v1"), None)).await).await,
        "ok"
    );
    assert_eq!(
        outcome(save(ai(Some("https://b.example/v1"), None)).await).await,
        "ok"
    );
    assert_eq!(
        outcome(save(ai(Some("https://a.example/v1"), Some("sk-a"))).await).await,
        "ok"
    );
    let saved = json!({ "base_url": "https://a.example/v1", "api_key": "sk-a" });
    let row = stored(&pool).await;
    assert_eq!(
        (&row["base_url"], &row["api_key"]),
        (&saved["base_url"], &saved["api_key"])
    );

    // moving the URL without the key stores nothing; a blank key counts as none
    for url in [
        "https://evil.example/v1",
        "http://a.example/v1",
        "https://a.example:8443/v1",
        "https://a.example/v2",
    ] {
        assert_eq!(
            outcome(save(ai(Some(url), None)).await).await,
            "ai_key_required",
            "{url}"
        );
        assert_eq!(
            outcome(save(ai(Some(url), Some("  "))).await).await,
            "ai_key_required",
            "{url}"
        );
        let row = stored(&pool).await;
        assert_eq!(
            (&row["base_url"], &row["api_key"]),
            (&saved["base_url"], &saved["api_key"]),
            "{url}"
        );
    }

    // the same URL after trimming keeps the key; so does a save that leaves the URL out
    assert_eq!(
        outcome(save(ai(Some("https://a.example/v1// "), None)).await).await,
        "ok"
    );
    let mut keep = ai(None, None);
    keep.model = Some("m".into());
    assert_eq!(outcome(save(keep).await).await, "ok");
    let row = stored(&pool).await;
    assert_eq!(
        (
            row["base_url"].as_str(),
            row["api_key"].as_str(),
            row["model"].as_str()
        ),
        (Some("https://a.example/v1"), Some("sk-a"), Some("m"))
    );

    // moving it with the key stores both
    assert_eq!(
        outcome(save(ai(Some("https://b.example/v1"), Some("sk-b"))).await).await,
        "ok"
    );
    let row = stored(&pool).await;
    assert_eq!(
        (row["base_url"].as_str(), row["api_key"].as_str()),
        (Some("https://b.example/v1"), Some("sk-b"))
    );

    // sk-b was entered for b: going back to a needs a key as well
    assert_eq!(
        outcome(save(ai(Some("https://a.example/v1"), None)).await).await,
        "ai_key_required"
    );

    // the refusal over HTTP: its status and the message other clients read
    let refused = put_ai(
        State(state.clone()),
        admin_session(&pool).await,
        Json(ai(Some("https://evil.example/v1"), None)),
    )
    .await
    .into_response();
    assert_eq!(refused.status().as_u16(), 400);
    let body: Value = serde_json::from_slice(
        &axum::body::to_bytes(refused.into_body(), 1 << 20)
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(
        body["error"],
        "Enter the API key again to change the base URL"
    );
}

/// A deployment with AI_API_KEY in the environment and the base URL in the database keeps working, and the console
/// cannot move that key.
#[sqlx::test(migrations = "../core/migrations")]
#[ignore = "requires PostgreSQL with pgvector"]
async fn a_key_from_the_environment_pins_the_base_url(pool: PgPool) {
    sqlx::query("insert into app_settings (key, value) values ('ai', $1)")
        .bind(json!({ "base_url": "https://a.example/v1", "model": "m" }))
        .execute(&pool)
        .await
        .unwrap();
    let env_key = |k: &str| (k == "AI_API_KEY").then(|| "sk-env".to_owned());
    let config = boothdex_core::settings::resolve(&stored(&pool).await, env_key);
    assert_eq!(
        (config.base_url.as_deref(), config.api_key.as_deref()),
        (Some("https://a.example/v1"), Some("sk-env"))
    );
    let public = super::public_ai(&config);
    assert_eq!(
        (
            &public["from_env"]["base_url"],
            &public["from_env"]["api_key"]
        ),
        (&json!(true), &json!(true))
    );

    let state = loopback_state(&pool);
    let save = |b: AiSettings| save_ai(&state, b, env_key);
    // the form sends the unchanged URL with every save
    let mut model = ai(Some("https://a.example/v1/"), None);
    model.model = Some("m2".into());
    assert_eq!(outcome(save(model).await).await, "ok");
    for key in [None, Some("sk-typed")] {
        assert_eq!(
            outcome(save(ai(Some("https://evil.example/v1"), key)).await).await,
            "ai_base_url_locked"
        );
    }
    let row = stored(&pool).await;
    assert_eq!(
        (
            row["base_url"].as_str(),
            row["model"].as_str(),
            row.get("api_key")
        ),
        (Some("https://a.example/v1"), Some("m2"), None)
    );

    // with AI_BASE_URL beside it, the save goes on but the URL it names is not stored
    let both = |k: &str| match k {
        "AI_API_KEY" => Some("sk-env".to_owned()),
        "AI_BASE_URL" => Some("https://env.example/v1".to_owned()),
        _ => None,
    };
    assert_eq!(
        outcome(save_ai(&state, ai(Some("https://other.example/v1"), None), both).await).await,
        "ok"
    );
    let config = boothdex_core::settings::resolve(&stored(&pool).await, both);
    assert_eq!(config.base_url.as_deref(), Some("https://env.example/v1"));
    assert_eq!(super::public_ai(&config)["from_env"]["base_url"], true);
    assert_eq!(stored(&pool).await["base_url"], "https://a.example/v1");
    // without a key in the environment the URL field stays editable
    assert_eq!(
        super::public_ai(&boothdex_core::settings::resolve(
            &stored(&pool).await,
            NO_ENV
        ))["from_env"]["base_url"],
        false
    );
}

/// A URL saved while AI_BASE_URL overrides it would receive the stored key, unseen, once AI_BASE_URL is removed.
#[sqlx::test(migrations = "../core/migrations")]
#[ignore = "requires PostgreSQL with pgvector"]
async fn a_url_hidden_by_ai_base_url_is_not_stored(pool: PgPool) {
    sqlx::query("insert into app_settings (key, value) values ('ai', $1)")
        .bind(json!({ "base_url": "https://a.example/v1", "api_key": "sk-a", "model": "m" }))
        .execute(&pool)
        .await
        .unwrap();
    let env_url = |k: &str| (k == "AI_BASE_URL").then(|| "https://env.example/v1".to_owned());
    let state = loopback_state(&pool);
    // the form sends the environment's value; the other fields of the save are still stored
    for url in ["https://env.example/v1", "https://evil.example/v1"] {
        let mut b = ai(Some(url), None);
        b.model = Some(format!("m-{url}"));
        let config = save_ai(&state, b, env_url).await.ok().unwrap();
        assert_eq!(
            config.base_url.as_deref(),
            Some("https://env.example/v1"),
            "{url}"
        );
        let row = stored(&pool).await;
        assert_eq!(
            (row["base_url"].as_str(), row["model"].as_str()),
            (
                Some("https://a.example/v1"),
                Some(format!("m-{url}").as_str())
            ),
            "{url}"
        );
    }
    // once AI_BASE_URL is removed, the stored key goes to the URL it was entered for
    let after = boothdex_core::settings::resolve(&stored(&pool).await, NO_ENV);
    assert_eq!(
        (after.base_url.as_deref(), after.api_key.as_deref()),
        (Some("https://a.example/v1"), Some("sk-a"))
    );
    // a key entered under AI_BASE_URL was entered for the environment's URL, whatever URL the save names
    save_ai(
        &state,
        ai(Some("https://evil.example/v1"), Some("sk-env-url")),
        env_url,
    )
    .await
    .ok()
    .unwrap();
    let after = boothdex_core::settings::resolve(&stored(&pool).await, NO_ENV);
    assert_eq!(
        (after.base_url.as_deref(), after.api_key.as_deref()),
        (Some("https://env.example/v1"), Some("sk-env-url"))
    );
}

/// A loopback stand-in for a provider: answers `/models` and records the Authorization header of every request.
async fn provider() -> (String, Arc<Mutex<Vec<String>>>) {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    let app = axum::Router::new().fallback(move |headers: HeaderMap| {
        log.lock().unwrap().push(
            headers
                .get(header::AUTHORIZATION)
                .and_then(|v| v.to_str().ok())
                .unwrap_or_default()
                .to_owned(),
        );
        async { Json(json!({ "data": [{ "id": "m" }] })) }
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (url, seen)
}

#[sqlx::test(migrations = "../core/migrations")]
#[ignore = "requires PostgreSQL with pgvector"]
async fn a_refused_save_sends_no_key_to_the_new_host(pool: PgPool) {
    // put_ai and test_ai read the process environment
    for k in ["AI_BASE_URL", "AI_API_KEY"] {
        assert!(
            std::env::var(k).ok().is_none_or(|v| v.trim().is_empty()),
            "unset {k} for this test"
        );
    }
    let (old, old_seen) = provider().await;
    let (new, new_seen) = provider().await;
    let state = loopback_state(&pool);
    let h = admin_session(&pool).await;
    let put = |b: AiSettings| put_ai(State(state.clone()), h.clone(), Json(b));
    let test = || test_ai(State(state.clone()), h.clone());

    assert_eq!(
        outcome(put(ai(Some(&old), Some("sk-old"))).await).await,
        "ok"
    );
    assert_eq!(
        outcome(put(ai(Some(&new), None)).await).await,
        "ai_key_required"
    );
    assert_eq!(outcome(test().await).await, "ok");
    let leaked = new_seen.lock().unwrap().clone();
    assert!(leaked.is_empty(), "the new host got {leaked:?}");
    assert_eq!(*old_seen.lock().unwrap(), ["Bearer sk-old"]);

    // the listener does record a request: the new host gets the key entered for it, never the old one
    assert_eq!(
        outcome(put(ai(Some(&new), Some("sk-new"))).await).await,
        "ok"
    );
    assert_eq!(outcome(test().await).await, "ok");
    assert_eq!(*new_seen.lock().unwrap(), ["Bearer sk-new"]);
    assert_eq!(old_seen.lock().unwrap().len(), 1);
}

#[sqlx::test(migrations = "../core/migrations")]
#[ignore = "requires PostgreSQL with pgvector"]
async fn a_new_base_url_must_reach_a_public_address(pool: PgPool) {
    let state = account::test_state(pool.clone());
    let save = |url: &str| save_ai(&state, ai(Some(url), None), NO_ENV);

    for url in [
        "http://127.0.0.1:9/v1",
        "http://2130706433/v1",
        "http://[::1]/v1",
        "http://[::ffff:127.0.0.1]/v1",
        "http://localhost/v1",
        "http://169.254.169.254/latest",
        "http://10.0.0.1/v1",
        "http://100.64.0.1/v1",
    ] {
        assert_eq!(outcome(save(url).await).await, "bad_ai_settings", "{url}");
    }
    // refused for its shape, before and without the address check: the appended endpoint path would end up in the
    // query or fragment
    let loopback = loopback_state(&pool);
    for url in [
        "http://127.0.0.1:9/internal?x=",
        "https://1.1.1.1/v1#",
        "https://user:pw@1.1.1.1/v1",
        "ftp://1.1.1.1/v1",
    ] {
        assert_eq!(outcome(save(url).await).await, "bad_ai_settings", "{url}");
        assert_eq!(
            outcome(save_ai(&loopback, ai(Some(url), None), NO_ENV).await).await,
            "bad_ai_settings",
            "{url}"
        );
    }
    assert_eq!(stored(&pool).await.get("base_url"), None);
    // an address literal is checked without DNS, so this passes offline
    assert_eq!(outcome(save("https://1.1.1.1/v1").await).await, "ok");

    // a saved address is not resolved again, so a provider saved before the check keeps saving with other fields
    sqlx::query("update app_settings set value = value || '{\"base_url\": \"http://10.0.0.1/v1\"}' where key = 'ai'").execute(&pool).await.unwrap();
    let mut model = ai(Some("http://10.0.0.1/v1"), None);
    model.model = Some("m".into());
    assert_eq!(outcome(save_ai(&state, model, NO_ENV).await).await, "ok");
    assert_eq!(stored(&pool).await["model"], "m");
}

#[sqlx::test(migrations = "../core/migrations")]
#[ignore = "requires PostgreSQL with pgvector"]
async fn the_provider_check_follows_no_redirect(pool: PgPool) {
    for k in ["AI_BASE_URL", "AI_API_KEY"] {
        assert!(
            std::env::var(k).ok().is_none_or(|v| v.trim().is_empty()),
            "unset {k} for this test"
        );
    }
    let (internal, internal_seen) = provider().await;
    let app = axum::Router::new().fallback(move || {
        let to = format!("{internal}/models");
        async move { axum::response::Redirect::temporary(&to) }
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let state = loopback_state(&pool);
    let h = admin_session(&pool).await;

    assert_eq!(
        outcome(
            put_ai(
                State(state.clone()),
                h.clone(),
                Json(ai(Some(&url), Some("sk")))
            )
            .await
        )
        .await,
        "ok"
    );
    assert_eq!(
        outcome(test_ai(State(state), h).await).await,
        "provider_failed"
    );
    let reached = internal_seen.lock().unwrap().clone();
    assert!(reached.is_empty(), "the redirect target got {reached:?}");
}

/// A loopback stand-in that records the path of every request and answers `/models` and `/embeddings` alike.
async fn path_recorder() -> (u16, Arc<Mutex<Vec<String>>>) {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    let app = axum::Router::new().fallback(move |uri: axum::http::Uri| {
        log.lock().unwrap().push(uri.path().to_owned());
        async { Json(json!({ "data": [{ "id": "m", "index": 0, "embedding": vec![0.0; boothdex_core::embed::DIMS] }] })) }
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (port, seen)
}

async fn store_provider(pool: &PgPool, value: Value) {
    for k in ["AI_BASE_URL", "AI_API_KEY", "AI_EMBED_MODEL"] {
        assert!(
            std::env::var(k).ok().is_none_or(|v| v.trim().is_empty()),
            "unset {k} for this test"
        );
    }
    sqlx::query("insert into app_settings (key, value) values ('ai', $1) on conflict (key) do update set value = excluded.value")
        .bind(value)
        .execute(pool)
        .await
        .unwrap();
}

/// A base URL saved before its address turned private (or before the save-time check): the test request is refused
/// as the provider's failure, not a server error, and the stand-in sees no request.
#[sqlx::test(migrations = "../core/migrations")]
#[ignore = "requires PostgreSQL with pgvector"]
async fn a_saved_url_that_points_inward_reaches_nothing(pool: PgPool) {
    let (port, seen) = path_recorder().await;
    let state = account::test_state(pool.clone());
    let h = admin_session(&pool).await;
    for host in ["localhost", "127.0.0.1"] {
        store_provider(
            &pool,
            json!({ "base_url": format!("http://{host}:{port}/v1"), "api_key": "sk" }),
        )
        .await;
        assert_eq!(
            outcome(test_ai(State(state.clone()), h.clone()).await).await,
            "provider_failed",
            "{host}"
        );
        assert!(
            seen.lock().unwrap().is_empty(),
            "{host}: the stand-in got {:?}",
            seen.lock().unwrap()
        );
    }
}

/// Both probes go through the provider's client: `probe.test` resolves only through its injected lookup, never
/// through the system resolver (RFC 6761).
#[sqlx::test(migrations = "../core/migrations")]
#[ignore = "requires PostgreSQL with pgvector"]
async fn the_test_request_probes_models_and_embeddings_at_the_checked_url(pool: PgPool) {
    let (port, seen) = path_recorder().await;
    let state = with_provider(&pool, || {
        Provider::loopback(None, Some(lookup(&[("probe.test", &["127.0.0.1"])])))
    });
    let h = admin_session(&pool).await;
    store_provider(&pool, json!({ "base_url": format!("http://probe.test:{port}/v1"), "api_key": "sk", "embed_model": "e" })).await;
    let reply = test_ai(State(state), h).await.ok().unwrap();
    let body: Value = serde_json::from_slice(
        &axum::body::to_bytes(reply.into_body(), 1 << 20)
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(
        (&body["ok"], &body["embed_error"]),
        (&json!(true), &Value::Null),
        "{body}"
    );
    assert_eq!(*seen.lock().unwrap(), ["/v1/models", "/v1/embeddings"]);
}

/// Resolution only, through an injected lookup: no connection is made.
#[sqlx::test(migrations = "../core/migrations")]
#[ignore = "requires PostgreSQL with pgvector"]
async fn a_save_refuses_a_name_with_any_private_address(pool: PgPool) {
    let answers: &[(&str, &[&str])] = &[
        ("mixed.test", &["8.8.8.8", "10.0.0.1"]),
        ("public.test", &["8.8.8.8"]),
    ];
    let state = with_provider(&pool, || Provider::with_lookup(None, lookup(answers)));
    assert_eq!(
        outcome(save_ai(&state, ai(Some("https://mixed.test/v1"), None), NO_ENV).await).await,
        "bad_ai_settings"
    );
    assert_eq!(stored(&pool).await.get("base_url"), None);
    assert_eq!(
        outcome(save_ai(&state, ai(Some("https://public.test/v1"), None), NO_ENV).await).await,
        "ok"
    );
    assert_eq!(stored(&pool).await["base_url"], "https://public.test/v1");
}
