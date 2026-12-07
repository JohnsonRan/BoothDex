//! The crawl jobs read their stored options through the bounds in `boothdex_core::jobs`: out-of-range values are
//! clamped, absent ones take the default, and a stored `tag` is ignored. Booth is a local stand-in.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use sqlx::PgPool;

use super::Ctx;
use crate::booth::Booth;

/// The requests the stand-in got: when, and the path with its query.
type Seen = Arc<Mutex<Vec<(Instant, String)>>>;

/// A local Booth with `pages` listing pages; page `n` carries the card of item `100 + n` and a link to the last page.
/// Every item page answers 404.
async fn booth_stand_in(pages: u32) -> (Booth, Seen) {
    use axum::response::IntoResponse;
    crate::install_tls();
    let seen = Seen::default();
    let log = seen.clone();
    let app = axum::Router::new().fallback(move |uri: axum::http::Uri| {
        let target = uri.path_and_query().map_or_else(String::new, |p| p.to_string());
        log.lock().unwrap().push((Instant::now(), target.clone()));
        let page = target.rsplit_once("&page=").and_then(|(_, n)| n.parse::<u32>().ok());
        async move {
            match page {
                Some(n) if uri.path() == "/ja/items" && n <= pages => axum::response::Html(format!(
                    r#"<ul><li class="item-card" data-product-id="{}" data-product-price="500"></li></ul><a href="?page={pages}">last</a>"#,
                    100 + n
                ))
                .into_response(),
                _ => axum::http::StatusCode::NOT_FOUND.into_response(),
            }
        }
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (Booth::stand_in(&origin).unwrap(), seen)
}

/// Runs `kind` with `params` against `booth`; returns its summary and the requests it made.
async fn crawl(
    pool: &PgPool,
    booth: &(Booth, Seen),
    kind: &str,
    params: Value,
) -> anyhow::Result<(String, Vec<(Instant, String)>)> {
    booth.1.lock().unwrap().clear();
    let job: i64 = sqlx::query_scalar("insert into jobs (kind, params, status, started_at) values ($1, $2, 'running', now()) returning id")
        .bind(kind)
        .bind(&params)
        .fetch_one(pool)
        .await?;
    let provider = crate::loopback_provider();
    let summary = tokio::time::timeout(
        Duration::from_secs(60),
        super::run(&mut Ctx::new(pool, &booth.0, &provider, job), kind, &params),
    )
    .await?;
    sqlx::query("update jobs set status = 'succeeded' where id = $1")
        .bind(job)
        .execute(pool)
        .await?;
    Ok((summary?, booth.1.lock().unwrap().clone()))
}

fn listing(page: u32) -> String {
    format!("/ja/items?tags%5B%5D=VRChat&sort=new&page={page}")
}

fn targets(requests: &[(Instant, String)]) -> Vec<&str> {
    requests.iter().map(|r| r.1.as_str()).collect()
}

/// Every pause between two requests lasts at least the 300 ms floor of `delay_ms`.
fn paced(requests: &[(Instant, String)]) -> bool {
    requests
        .windows(2)
        .all(|w| w[1].0 - w[0].0 >= Duration::from_millis(300))
}

async fn listed_items(pool: &PgPool, ids: &[i64], tags: &str) {
    sqlx::query("insert into items (id, title, author_name, author_uri, is_adult, status, scraped_at, needs_enrichment, booth_tags) select id, 'Item', 'c', 'https://example.test', false, 'ok', now(), false, $2::text[] from unnest($1::bigint[]) id")
        .bind(ids)
        .bind(tags)
        .execute(pool)
        .await
        .unwrap();
}

#[sqlx::test(migrations = "../core/migrations")]
#[ignore = "requires PostgreSQL with pgvector"]
async fn incremental_reads_its_options_within_bounds(pool: PgPool) {
    let booth = booth_stand_in(4).await;
    // pages below 1 read as 1, and the walk keeps to the VRChat listing whatever `tag` says
    let (_, requests) = crawl(
        &pool,
        &booth,
        "incremental",
        json!({"max_pages": 0, "start_page": 0, "delay_ms": 0, "tag": "other"}),
    )
    .await
    .unwrap();
    assert_eq!(targets(&requests), [listing(1)]);
    // `full` walks to the last page; a pause below 300 ms reads as 300 ms
    let (_, requests) = crawl(
        &pool,
        &booth,
        "incremental",
        json!({"full": true, "delay_ms": 0}),
    )
    .await
    .unwrap();
    assert_eq!(
        targets(&requests),
        [listing(1), listing(2), listing(3), listing(4)]
    );
    assert!(paced(&requests));
}

#[sqlx::test(migrations = "../core/migrations")]
#[ignore = "requires PostgreSQL with pgvector"]
async fn details_and_refresh_read_their_options_within_bounds(pool: PgPool) {
    let booth = booth_stand_in(1).await;
    listed_items(&pool, &[1, 2, 3], "{VRChat}").await;
    // a negative limit reads as 0
    assert_eq!(
        crawl(&pool, &booth, "details", json!({"limit": -1}))
            .await
            .unwrap(),
        ("0 updated, 0 delisted of 0".into(), vec![])
    );
    let (summary, requests) = crawl(&pool, &booth, "details", json!({"limit": 2, "delay_ms": 0}))
        .await
        .unwrap();
    assert_eq!(
        (summary.as_str(), targets(&requests)),
        (
            "0 updated, 2 delisted of 2",
            vec!["/en/items/3.json", "/en/items/2.json"]
        )
    );
    assert!(paced(&requests));

    listed_items(&pool, &[4, 5], "{VRChat}").await;
    // a batch below 1 reads as 1
    let (_, requests) = crawl(&pool, &booth, "refresh", json!({"batch": 0, "delay_ms": 0}))
        .await
        .unwrap();
    assert_eq!(requests.len(), 1);
    let (_, requests) = crawl(&pool, &booth, "refresh", json!({"batch": 2, "delay_ms": 0}))
        .await
        .unwrap();
    assert_eq!(requests.len(), 2);
    assert!(paced(&requests));
}

#[sqlx::test(migrations = "../core/migrations")]
#[ignore = "requires PostgreSQL with pgvector"]
async fn sweep_reads_its_options_within_bounds(pool: PgPool) {
    let booth = booth_stand_in(2).await;
    listed_items(&pool, &[7], "{vrchat}").await;
    listed_items(&pool, &[8], "{other}").await;
    // only VRChat-tagged items the VRChat walk missed get the confirming fetch, after the same pause
    let (summary, requests) = crawl(
        &pool,
        &booth,
        "sweep",
        json!({"tag": "other", "delay_ms": 0, "max_confirm": 5}),
    )
    .await
    .unwrap();
    assert_eq!(
        targets(&requests),
        [listing(1), listing(2), "/en/items/7.json".into()],
        "{summary}"
    );
    assert!(paced(&requests[..2]));

    // a negative max_confirm reads as 0: the walk completes and confirms nothing
    listed_items(&pool, &[9], "{VRChat}").await;
    let (summary, requests) = crawl(
        &pool,
        &booth,
        "sweep",
        json!({"max_confirm": -1, "delay_ms": 0}),
    )
    .await
    .unwrap();
    assert_eq!(
        (summary.as_str(), targets(&requests)),
        (
            "2 seen on 2 pages; missing items: 0 updated, 0 delisted of 0",
            vec![&listing(1)[..], &listing(2)[..]]
        )
    );

    // max_pages stops the walk early, which skips the delisting check
    let (summary, requests) = crawl(&pool, &booth, "sweep", json!({"max_pages": 1}))
        .await
        .unwrap();
    assert_eq!(
        (summary.as_str(), targets(&requests)),
        (
            "partial walk: 1 seen on 1/2 pages, delisting check skipped",
            vec![&listing(1)[..]]
        )
    );
}
