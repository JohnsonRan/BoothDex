//! The embed and enrich jobs read their stored options through the bounds in `boothdex_core::jobs`: out-of-range
//! values are clamped and absent ones take the default. The AI provider is a local stand-in.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};
use sqlx::PgPool;

use super::Ctx;
use crate::booth::Booth;

/// What the stand-in saw: every request body, and the most requests it held at once.
#[derive(Default)]
struct Seen {
    bodies: Mutex<Vec<Value>>,
    open: AtomicUsize,
    most_open: AtomicUsize,
}

/// A local AI provider that holds each request 400 ms, so requests sent together overlap, and then answers both an
/// embeddings request and a valid enrichment of a dress.
async fn provider_stand_in(pool: &PgPool) -> Arc<Seen> {
    for key in ["AI_BASE_URL", "AI_API_KEY", "AI_MODEL", "AI_EMBED_MODEL"] {
        assert!(
            std::env::var(key).ok().is_none_or(|v| v.trim().is_empty()),
            "unset {key}: this test's provider is a local stand-in"
        );
    }
    crate::install_tls();
    let seen = Arc::new(Seen::default());
    let log = seen.clone();
    let enrichment = json!({
        "categories": ["clothing--outfit-dresses"], "content_rating": "SFW", "quest_compatible": "No", "smart_price": 1500, "features": [],
        "translations": {"en": {"title": "Dress"}, "ja": {"title": "ドレス"}, "ko": {"title": "드레스"}, "zh": {"title": "连衣裙"}},
        "original_language": "ja",
    })
    .to_string();
    let app = axum::Router::new().fallback(move |axum::Json(body): axum::Json<Value>| {
        let (seen, content) = (log.clone(), enrichment.clone());
        async move {
            let inputs = body["input"].as_array().map_or(0, Vec::len);
            seen.bodies.lock().unwrap().push(body);
            let open = seen.open.fetch_add(1, Ordering::SeqCst) + 1;
            seen.most_open.fetch_max(open, Ordering::SeqCst);
            tokio::time::sleep(Duration::from_millis(400)).await;
            seen.open.fetch_sub(1, Ordering::SeqCst);
            let data: Vec<Value> = (0..inputs)
                .map(|i| json!({ "index": i, "embedding": vec![0.5; boothdex_core::embed::DIMS] }))
                .collect();
            axum::Json(json!({ "data": data, "choices": [{ "message": { "content": content } }] }))
        }
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://{}/v1", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    sqlx::query("insert into app_settings (key, value) values ('ai', $1)")
        .bind(json!({ "base_url": base_url, "model": "m", "api_key": "k", "embed_model": "e" }))
        .execute(pool)
        .await
        .unwrap();
    seen
}

/// Twenty listed items titled ドレス, waiting for enrichment when `enrich` is set and for embedding otherwise.
async fn dresses(pool: &PgPool, enrich: bool) {
    sqlx::query("insert into items (id, title, author_name, author_uri, is_adult, status, scraped_at, needs_enrichment) select id, 'ドレス', 'c', 'https://example.test', false, 'ok', now(), $1 from generate_series(1, 20) id")
        .bind(enrich)
        .execute(pool)
        .await
        .unwrap();
}

/// Runs `kind` with `params`; returns its summary and what the provider saw since the last run.
async fn run(pool: &PgPool, seen: &Seen, kind: &str, params: Value) -> (String, Vec<Value>, usize) {
    seen.bodies.lock().unwrap().clear();
    seen.most_open.store(0, Ordering::SeqCst);
    let job: i64 = sqlx::query_scalar("insert into jobs (kind, params, status, started_at) values ($1, $2, 'running', now()) returning id")
        .bind(kind)
        .bind(&params)
        .fetch_one(pool)
        .await
        .unwrap();
    let (booth, provider) = (Booth::new().unwrap(), crate::loopback_provider());
    // a concurrency of 0 would never poll a request: the timeout turns that hang into a failure
    let summary = tokio::time::timeout(
        Duration::from_secs(60),
        super::run(&mut Ctx::new(pool, &booth, &provider, job), kind, &params),
    )
    .await
    .unwrap()
    .unwrap();
    sqlx::query("update jobs set status = 'succeeded' where id = $1")
        .bind(job)
        .execute(pool)
        .await
        .unwrap();
    (
        summary,
        seen.bodies.lock().unwrap().clone(),
        seen.most_open.load(Ordering::SeqCst),
    )
}

#[sqlx::test(migrations = "../core/migrations")]
#[ignore = "requires PostgreSQL with pgvector"]
async fn embed_reads_its_options_within_bounds(pool: PgPool) {
    let seen = provider_stand_in(&pool).await;
    dresses(&pool, false).await;
    // a negative limit reads as 0: nothing is sent
    let (summary, bodies, _) = run(&pool, &seen, "embed", json!({"limit": -1})).await;
    assert_eq!(
        (summary.as_str(), bodies.len()),
        ("0 items embedded with e", 0)
    );
    // a batch below 1 reads as 1 item per request, a concurrency above 16 as 16 requests at once
    let (summary, bodies, most_open) = run(
        &pool,
        &seen,
        "embed",
        json!({"batch": 0, "concurrency": 99}),
    )
    .await;
    assert_eq!(summary, "20 items embedded with e");
    assert_eq!(
        bodies
            .iter()
            .map(|b| b["input"].as_array().unwrap().len())
            .collect::<Vec<_>>(),
        [1; 20]
    );
    assert_eq!(most_open, 16);
}

#[sqlx::test(migrations = "../core/migrations")]
#[ignore = "requires PostgreSQL with pgvector"]
async fn enrich_reads_its_options_within_bounds(pool: PgPool) {
    let seen = provider_stand_in(&pool).await;
    dresses(&pool, true).await;
    crate::relink::record_current(&pool).await;
    // `relink_only` links avatars and sends nothing
    let (summary, bodies, _) = run(&pool, &seen, "enrich", json!({"relink_only": true})).await;
    assert_eq!(
        (summary.as_str(), bodies.len()),
        ("no avatar names added", 0)
    );
    // a batch below 1 reads as 1 item
    let (summary, _, _) = run(&pool, &seen, "enrich", json!({"batch": 0})).await;
    assert_eq!(summary, "1 enriched, 0 failed of 1");
    // a concurrency above 16 reads as 16 requests at once
    let (summary, _, most_open) = run(&pool, &seen, "enrich", json!({"concurrency": 99})).await;
    assert_eq!(
        (summary.as_str(), most_open),
        ("19 enriched, 0 failed of 19", 16)
    );
}
