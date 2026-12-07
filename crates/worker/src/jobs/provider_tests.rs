//! A base URL saved before the address check, a loopback literal: AI jobs fail before any request and change nothing.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use boothdex_core::provider::Provider;
use serde_json::{Value, json};
use sqlx::PgPool;

use super::Ctx;
use crate::booth::Booth;

type RequestHook =
    Arc<dyn Fn() -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>> + Send + Sync>;

/// Saves a stand-in on loopback as the provider and counts its requests. `on_request`, when set, runs inside the
/// handler before answering HTTP 200 (used to mutate an item in flight while the provider answers).
async fn saved_provider(
    pool: &PgPool,
    host: &str,
    on_request: Option<RequestHook>,
) -> Arc<AtomicUsize> {
    for key in ["AI_BASE_URL", "AI_API_KEY", "AI_MODEL", "AI_EMBED_MODEL"] {
        assert!(
            std::env::var(key).ok().is_none_or(|v| v.trim().is_empty()),
            "unset {key}: this test's provider is a local stand-in"
        );
    }
    crate::install_tls();
    let calls = Arc::new(AtomicUsize::new(0));
    let counted = calls.clone();
    let app = axum::Router::new().fallback(move |axum::Json(body): axum::Json<Value>| {
        counted.fetch_add(1, Ordering::SeqCst);
        let hook = on_request.clone();
        let n = body["input"].as_array().map_or(1, Vec::len);
        let data: Vec<Value> = (0..n)
            .map(|i| json!({ "index": i, "embedding": vec![0.5; boothdex_core::embed::DIMS] }))
            .collect();
        async move {
            if let Some(h) = hook {
                h().await;
            }
            axum::Json(json!({ "data": data, "choices": [{ "message": { "content": "{}" } }] }))
        }
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://{host}:{}/v1", listener.local_addr().unwrap().port());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    sqlx::query("insert into app_settings (key, value) values ('ai', $1)")
        .bind(json!({ "base_url": base_url, "model": "m", "api_key": "k", "embed_model": "new-model" }))
        .execute(pool)
        .await
        .unwrap();
    calls
}

/// Three items (1 unembedded, 2 and 3 carrying old-model vectors), `embed_state = old-model`, and one cached
/// `old-model` query vector so tests can assert whether old vectors and cached queries survive or clear.
async fn seed_embed_model_change(pool: &PgPool) {
    let vector =
        boothdex_core::embed::HalfVector::from_f32_slice(&[0.25; boothdex_core::embed::DIMS]);
    sqlx::query("insert into items (id, title, author_name, author_uri, is_adult, status, scraped_at, needs_enrichment, embedding)
                 values (1, 'Dress', 'c', 'https://example.test', false, 'ok', now(), false, null),
                        (2, 'Hair', 'c', 'https://example.test', false, 'ok', now(), false, $1::halfvec),
                        (3, 'Hat', 'c', 'https://example.test', false, 'ok', now(), false, $1::halfvec)")
        .bind(&vector)
        .execute(pool)
        .await
        .unwrap();
    sqlx::query("insert into app_settings (key, value) values ('embed_state', '{\"model\": \"old-model\"}')").execute(pool).await.unwrap();
    sqlx::query("insert into query_embeddings (model, query, embedding) values ('old-model', 'hair', $1::halfvec)").bind(&vector).execute(pool).await.unwrap();
}

async fn embed_snapshot(pool: &PgPool) -> (Value, Vec<i64>, Vec<String>) {
    let state: Value =
        sqlx::query_scalar("select value from app_settings where key = 'embed_state'")
            .fetch_one(pool)
            .await
            .unwrap();
    let embedded: Vec<i64> =
        sqlx::query_scalar("select id from items where embedding is not null order by id")
            .fetch_all(pool)
            .await
            .unwrap();
    let cached: Vec<String> =
        sqlx::query_scalar("select model from query_embeddings order by model")
            .fetch_all(pool)
            .await
            .unwrap();
    (state, embedded, cached)
}

async fn job(pool: &PgPool, kind: &str) -> i64 {
    sqlx::query_scalar(
        "insert into jobs (kind, status, started_at) values ($1, 'running', now()) returning id",
    )
    .bind(kind)
    .fetch_one(pool)
    .await
    .unwrap()
}

#[sqlx::test(migrations = "../core/migrations")]
#[ignore = "requires PostgreSQL with pgvector"]
async fn enrich_refuses_a_saved_loopback_url(pool: PgPool) {
    let calls = saved_provider(&pool, "127.0.0.1", None).await;
    sqlx::query("insert into items (id, title, author_name, author_uri, is_adult, status, scraped_at, needs_enrichment) values (1, 'Dress', 'c', 'https://example.test', false, 'ok', now(), true)")
        .execute(&pool).await.unwrap();
    let (booth, provider) = (Booth::new().unwrap(), Provider::new(None).unwrap());
    let error = super::enrich::enrich(
        &mut Ctx::new(&pool, &booth, &provider, job(&pool, "enrich").await),
        &json!({}),
    )
    .await
    .unwrap_err();
    assert!(format!("{error:#}").contains("not allowed"), "{error:#}");
    assert_eq!(calls.load(Ordering::SeqCst), 0);
}

#[sqlx::test(migrations = "../core/migrations")]
#[ignore = "requires PostgreSQL with pgvector"]
async fn embed_refuses_a_saved_loopback_url_before_clearing_vectors(pool: PgPool) {
    let calls = saved_provider(&pool, "127.0.0.1", None).await;
    seed_embed_model_change(&pool).await;
    let (booth, provider) = (Booth::new().unwrap(), Provider::new(None).unwrap());
    let error = super::embed::embed(
        &mut Ctx::new(&pool, &booth, &provider, job(&pool, "embed").await),
        &json!({}),
    )
    .await
    .unwrap_err();
    assert!(format!("{error:#}").contains("not allowed"), "{error:#}");
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    assert_eq!(
        embed_snapshot(&pool).await,
        (
            json!({ "model": "old-model" }),
            vec![2, 3],
            vec!["old-model".into()]
        )
    );
}

/// A saved hostname that resolves only to loopback passes URL-shape validation and fails at `PublicOnly`; old vectors,
/// `embed_state` and cached query vectors must remain untouched because the first new-model batch never succeeded.
#[sqlx::test(migrations = "../core/migrations")]
#[ignore = "requires PostgreSQL with pgvector"]
async fn embed_refuses_a_saved_hostname_before_clearing_vectors(pool: PgPool) {
    let calls = saved_provider(&pool, "localhost", None).await;
    seed_embed_model_change(&pool).await;
    let (booth, provider) = (Booth::new().unwrap(), Provider::new(None).unwrap());
    let error = super::embed::embed(
        &mut Ctx::new(&pool, &booth, &provider, job(&pool, "embed").await),
        &json!({}),
    )
    .await
    .unwrap_err();
    assert!(
        format!("{error:#}").contains("resolves to no public address"),
        "{error:#}"
    );
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    assert_eq!(
        embed_snapshot(&pool).await,
        (
            json!({ "model": "old-model" }),
            vec![2, 3],
            vec!["old-model".into()]
        )
    );
}

/// When every item in the first batch changes in flight (fingerprint mismatch, 0 rows written), the pending model
/// switch rolls back so old vectors, `embed_state` and cached query vectors survive intact.
#[sqlx::test(migrations = "../core/migrations")]
#[ignore = "requires PostgreSQL with pgvector"]
async fn embed_rolls_back_a_model_switch_when_the_first_batch_writes_nothing(pool: PgPool) {
    seed_embed_model_change(&pool).await;
    let edit_pool = pool.clone();
    let calls = saved_provider(
        &pool,
        "127.0.0.1",
        Some(Arc::new(move || {
            let p = edit_pool.clone();
            Box::pin(async move {
                sqlx::query("update items set title = 'Edited Hat' where id = 3")
                    .execute(&p)
                    .await
                    .unwrap();
            })
        })),
    )
    .await;
    let (booth, provider) = (Booth::new().unwrap(), crate::loopback_provider());
    let out = super::embed::embed(
        &mut Ctx::new(&pool, &booth, &provider, job(&pool, "embed").await),
        &json!({ "batch": 1, "concurrency": 1, "limit": 1 }),
    )
    .await
    .unwrap();
    assert_eq!(out, "0 items embedded with new-model");
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert_eq!(
        embed_snapshot(&pool).await,
        (
            json!({ "model": "old-model" }),
            vec![2, 3],
            vec!["old-model".into()]
        )
    );
}

/// One successful batch (`limit: 1`) commits the model switch: item 3 receives its new vector, untouched old-model
/// item 2 is cleared to NULL, `embed_state` advances to `new-model`, and `old-model` query vectors are pruned.
#[sqlx::test(migrations = "../core/migrations")]
#[ignore = "requires PostgreSQL with pgvector"]
async fn embed_clears_old_vectors_once_the_first_new_model_batch_succeeds(pool: PgPool) {
    let calls = saved_provider(&pool, "127.0.0.1", None).await;
    seed_embed_model_change(&pool).await;
    let (booth, provider) = (Booth::new().unwrap(), crate::loopback_provider());
    let out = super::embed::embed(
        &mut Ctx::new(&pool, &booth, &provider, job(&pool, "embed").await),
        &json!({ "batch": 1, "concurrency": 1, "limit": 1 }),
    )
    .await
    .unwrap();
    assert_eq!(out, "1 items embedded with new-model");
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert_eq!(
        embed_snapshot(&pool).await,
        (json!({ "model": "new-model" }), vec![3], vec![])
    );
}
