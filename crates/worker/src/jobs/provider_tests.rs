//! A base URL saved before the address check, a loopback literal: AI jobs fail before any request and change nothing.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use boothdex_core::provider::Provider;
use serde_json::{Value, json};
use sqlx::PgPool;

use super::Ctx;
use crate::booth::Booth;

/// Saves a stand-in on loopback as the provider and counts its requests. It answers chat and embeddings requests
/// alike (sizing `data` to the input batch), so a request that got through would succeed at once.
async fn saved_provider(pool: &PgPool, host: &str) -> Arc<AtomicUsize> {
    for key in ["AI_BASE_URL", "AI_API_KEY", "AI_MODEL", "AI_EMBED_MODEL"] {
        assert!(std::env::var(key).ok().is_none_or(|v| v.trim().is_empty()), "unset {key}: this test's provider is a local stand-in");
    }
    crate::install_tls();
    let calls = Arc::new(AtomicUsize::new(0));
    let counted = calls.clone();
    let app = axum::Router::new().fallback(move |axum::Json(body): axum::Json<Value>| {
        counted.fetch_add(1, Ordering::SeqCst);
        let n = body["input"].as_array().map_or(1, Vec::len);
        let data: Vec<Value> = (0..n).map(|i| json!({ "index": i, "embedding": vec![0.5; boothdex_core::embed::DIMS] })).collect();
        async move { axum::Json(json!({ "data": data, "choices": [{ "message": { "content": "{}" } }] })) }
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

async fn seed_embed_model_change(pool: &PgPool) {
    let vector = boothdex_core::embed::HalfVector::from_f32_slice(&[0.25; boothdex_core::embed::DIMS]);
    sqlx::query("insert into items (id, title, author_name, author_uri, is_adult, status, scraped_at, needs_enrichment, embedding)
                 values (1, 'Dress', 'c', 'https://example.test', false, 'ok', now(), false, null),
                        (2, 'Hair', 'c', 'https://example.test', false, 'ok', now(), false, $1::halfvec)")
        .bind(vector)
        .execute(pool)
        .await
        .unwrap();
    sqlx::query("insert into app_settings (key, value) values ('embed_state', '{\"model\": \"old-model\"}')").execute(pool).await.unwrap();
}

async fn job(pool: &PgPool, kind: &str) -> i64 {
    sqlx::query_scalar("insert into jobs (kind, status, started_at) values ($1, 'running', now()) returning id").bind(kind).fetch_one(pool).await.unwrap()
}

#[sqlx::test(migrations = "../core/migrations")]
#[ignore = "requires PostgreSQL with pgvector"]
async fn enrich_refuses_a_saved_loopback_url(pool: PgPool) {
    let calls = saved_provider(&pool, "127.0.0.1").await;
    sqlx::query("insert into items (id, title, author_name, author_uri, is_adult, status, scraped_at, needs_enrichment) values (1, 'Dress', 'c', 'https://example.test', false, 'ok', now(), true)")
        .execute(&pool).await.unwrap();
    let (booth, provider) = (Booth::new().unwrap(), Provider::new(None).unwrap());
    let error = super::enrich::enrich(&mut Ctx::new(&pool, &booth, &provider, job(&pool, "enrich").await), &json!({})).await.unwrap_err();
    assert!(format!("{error:#}").contains("not allowed"), "{error:#}");
    assert_eq!(calls.load(Ordering::SeqCst), 0);
}

#[sqlx::test(migrations = "../core/migrations")]
#[ignore = "requires PostgreSQL with pgvector"]
async fn embed_refuses_a_saved_loopback_url_before_clearing_vectors(pool: PgPool) {
    let calls = saved_provider(&pool, "127.0.0.1").await;
    seed_embed_model_change(&pool).await;
    let (booth, provider) = (Booth::new().unwrap(), Provider::new(None).unwrap());
    let error = super::embed::embed(&mut Ctx::new(&pool, &booth, &provider, job(&pool, "embed").await), &json!({})).await.unwrap_err();
    assert!(format!("{error:#}").contains("not allowed"), "{error:#}");
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    let state: Value = sqlx::query_scalar("select value from app_settings where key = 'embed_state'").fetch_one(&pool).await.unwrap();
    let kept: Vec<i64> = sqlx::query_scalar("select id from items where embedding is not null").fetch_all(&pool).await.unwrap();
    assert_eq!((state, kept), (json!({ "model": "old-model" }), vec![2]));
}

/// A saved hostname that resolves only to loopback passes URL-shape validation and fails at `PublicOnly`; old vectors
/// and `embed_state` must remain untouched because the first new-model batch never succeeded.
#[sqlx::test(migrations = "../core/migrations")]
#[ignore = "requires PostgreSQL with pgvector"]
async fn embed_refuses_a_saved_hostname_before_clearing_vectors(pool: PgPool) {
    let calls = saved_provider(&pool, "localhost").await;
    seed_embed_model_change(&pool).await;
    let (booth, provider) = (Booth::new().unwrap(), Provider::new(None).unwrap());
    let error = super::embed::embed(&mut Ctx::new(&pool, &booth, &provider, job(&pool, "embed").await), &json!({})).await.unwrap_err();
    assert!(format!("{error:#}").contains("resolves to no public address"), "{error:#}");
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    let state: Value = sqlx::query_scalar("select value from app_settings where key = 'embed_state'").fetch_one(&pool).await.unwrap();
    let kept: Vec<i64> = sqlx::query_scalar("select id from items where embedding is not null").fetch_all(&pool).await.unwrap();
    assert_eq!((state, kept), (json!({ "model": "old-model" }), vec![2]));
}

#[sqlx::test(migrations = "../core/migrations")]
#[ignore = "requires PostgreSQL with pgvector"]
async fn embed_clears_old_vectors_once_the_first_new_model_batch_succeeds(pool: PgPool) {
    let calls = saved_provider(&pool, "127.0.0.1").await;
    seed_embed_model_change(&pool).await;
    let (booth, provider) = (Booth::new().unwrap(), crate::loopback_provider());
    let out = super::embed::embed(&mut Ctx::new(&pool, &booth, &provider, job(&pool, "embed").await), &json!({ "batch": 1, "concurrency": 1 })).await.unwrap();
    assert_eq!(out, "2 items embedded with new-model");
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    let state: Value = sqlx::query_scalar("select value from app_settings where key = 'embed_state'").fetch_one(&pool).await.unwrap();
    let embedded: Vec<i64> = sqlx::query_scalar("select id from items where embedding is not null order by id").fetch_all(&pool).await.unwrap();
    assert_eq!((state, embedded), (json!({ "model": "new-model" }), vec![1, 2]));
}
