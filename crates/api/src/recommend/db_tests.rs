use std::sync::Arc;

use axum::http::StatusCode;
use boothdex_core::embed::HalfVector;
use serde_json::{Value, json};
use sqlx::PgPool;

use super::tests::unit;
use super::*;
use crate::catalog::Catalog;
use crate::search_request::Adult;

async fn multi_thread(check: impl Future<Output = ()> + Send + 'static) {
    tokio::task::spawn_blocking(move || {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap()
            .block_on(check);
    })
    .await
    .unwrap();
}

async fn setup_fixture(pool: &PgPool) -> i64 {
    let user_id: i64 = sqlx::query_scalar(
        "insert into users (username, email, display_name, password_hash) values ('u', 'u@example.test', 'U', 'x') returning id",
    )
    .fetch_one(pool)
    .await
    .unwrap();
    sqlx::query("insert into sessions (token_hash, user_id, expires_at) values ($1, $2, now() + interval '1 day')")
        .bind(crate::account::token_hash("tok-u"))
        .bind(user_id)
        .execute(pool)
        .await
        .unwrap();
    for (id, shop, adult) in [
        (1i64, "s1", false),
        (2, "s2", false),
        (3, "s3", false),
        (4, "s4", false),
        (5, "s5", true),
    ] {
        sqlx::query(
            "insert into items (id, title, author_name, author_uri, is_adult, status, scraped_at, booth_tags)
             values ($1, $2, $3, 'https://example.test', $4, 'ok', now(), $5)",
        )
        .bind(id)
        .bind(format!("Item {id}"))
        .bind(shop)
        .bind(adult)
        .bind(if id == 1 || id == 2 { &["hair"][..] } else { &["dress"][..] })
        .execute(pool)
        .await
        .unwrap();
    }
    sqlx::raw_sql(
        "insert into avatars (slug, name_en) values ('shinano', 'Shinano') on conflict (slug) do nothing;
         insert into item_avatars (item_id, avatar_slug) values (1, 'shinano'), (2, 'shinano'), (3, 'shinano'), (5, 'shinano');
         insert into item_categories (item_id, category_slug, is_primary) values (1, 'hair', true), (2, 'hair', true);",
    )
    .execute(pool)
    .await
    .unwrap();
    user_id
}

async fn build_state_now(pool: PgPool, version: i64) -> Arc<AppState> {
    let mut state = crate::account::test_state(pool.clone());
    let catalog = Catalog::build(
        crate::db::load_docs(&pool).await.unwrap(),
        chrono::Utc::now().timestamp(),
        None,
    )
    .unwrap();
    let snap = crate::Snapshot {
        catalog,
        category_phrases: Default::default(),
        related: Default::default(),
        avatars: crate::Lookup::new(
            [
                ("shinano", "Shinano"),
                ("manuka", "Manuka"),
                ("kikyo", "Kikyo"),
            ]
            .map(|(slug, en)| {
                let entry =
                    json!({ "slug": slug, "en": en, "ja": null, "ko": null, "image_url": null });
                (vec![slug.to_owned()], entry, 1)
            })
            .into(),
        ),
        authors: crate::Lookup::new(Vec::new()),
        tags: crate::Lookup::new(Vec::new()),
        booth_tags: crate::Lookup::new(Vec::new()),
        categories: json!({ "categories": [] }),
        version,
        loaded_at: chrono::Utc::now(),
        build_secs: 0.0,
    };
    Arc::get_mut(&mut state).unwrap().snap = arc_swap::ArcSwap::from_pointee(snap);
    state
}

async fn serve(state: Arc<AppState>) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let app = crate::app(state);
    tokio::spawn(async move {
        axum::serve(
            listener,
            app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
        )
        .await
    });
    base
}

#[sqlx::test(migrations = "../core/migrations")]
#[ignore = "requires PostgreSQL with pgvector"]
async fn for_you_end_to_end_cold_start_signals_and_hybrid_with_invalidation(pool: PgPool) {
    multi_thread(async move {
        let user_id = setup_fixture(&pool).await;
        let state = build_state_now(pool.clone(), 1).await;
        let base = serve(state.clone()).await;
        let http = reqwest::Client::new();
        let get = |q: &str| {
            http.get(format!("{base}/api/v1/me/recommendations?{q}"))
                .header("cookie", "session=tok-u")
                .send()
        };

        // 1. Cold start -> empty (and NOT cached; no recommendation_version)
        let body: Value = get("").await.unwrap().json().await.unwrap();
        assert_eq!(
            (body["total"].as_u64(), body["recommendation"].as_str()),
            (Some(0), Some("empty"))
        );
        assert!(body.get("recommendation_version").is_none());

        // 2. Signals fallback (no embeddings) after viewing item 1
        sqlx::query("insert into item_views (user_id, item_id) values ($1, 1)")
            .bind(user_id)
            .execute(&pool)
            .await
            .unwrap();
        let body: Value = get("").await.unwrap().json().await.unwrap();
        assert_eq!(body["recommendation"], "signals");
        assert!(
            body["recommendation_version"]
                .as_u64()
                .is_some_and(|v| v > 0)
        );
        let ids: Vec<i64> = body["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| i["id"].as_i64().unwrap())
            .collect();
        assert!(!ids.contains(&1) && !ids.contains(&5) && ids[0] == 2);

        let newest: Value = get("category=hair&sort=newest")
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(
            (
                newest["sort"].as_str(),
                newest["items"].as_array().unwrap().len()
            ),
            (Some("newest"), 1)
        );

        // 3. Hybrid pgvector with 2 clusters, head=1, content_rating=all, and invalidation
        for (id, dim) in [(1i64, 0usize), (2, 0), (3, 1), (4, 1)] {
            sqlx::query("update items set embedding = $2::halfvec where id = $1")
                .bind(id)
                .bind(HalfVector::from_f32_slice(&unit(dim)))
                .execute(&pool)
                .await
                .unwrap();
        }
        sqlx::query("insert into favourites (user_id, item_id) values ($1, 4)")
            .bind(user_id)
            .execute(&pool)
            .await
            .unwrap();
        let state2 = build_state_now(pool.clone(), 2).await;
        let base2 = serve(state2.clone()).await;
        let get2 = |q: &str| {
            http.get(format!("{base2}/api/v1/me/recommendations?{q}"))
                .header("cookie", "session=tok-u")
                .send()
        };

        let hybrid: Value = get2("").await.unwrap().json().await.unwrap();
        assert_eq!(hybrid["recommendation"], "hybrid");
        let h_ids: Vec<i64> = hybrid["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| i["id"].as_i64().unwrap())
            .collect();
        assert_eq!(h_ids, vec![3, 2]);

        let head1: Value = get2("head=1").await.unwrap().json().await.unwrap();
        assert_eq!(
            (
                head1["total"].as_u64(),
                head1["items"].as_array().unwrap().len(),
                head1["items"][0]["id"].as_i64()
            ),
            (Some(2), 1, Some(3))
        );

        let adult: Value = get2("content_rating=all")
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let a_ids: Vec<i64> = adult["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| i["id"].as_i64().unwrap())
            .collect();
        assert!(a_ids.contains(&5));

        sqlx::query("delete from favourites where user_id = $1")
            .bind(user_id)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("delete from item_views where user_id = $1")
            .bind(user_id)
            .execute(&pool)
            .await
            .unwrap();
        state2.recommendations.invalidate(user_id);
        let after_clear: Value = get2("").await.unwrap().json().await.unwrap();
        assert_eq!(after_clear["recommendation"], "empty");
    })
    .await;
}

#[sqlx::test(migrations = "../core/migrations")]
#[ignore = "requires PostgreSQL with pgvector"]
async fn for_you_cold_race_with_add_favourite_drops_stale_cache(pool: PgPool) {
    multi_thread(async move {
        let user_id = setup_fixture(&pool).await;
        sqlx::query("insert into item_views (user_id, item_id) values ($1, 1)")
            .bind(user_id)
            .execute(&pool)
            .await
            .unwrap();
        let state = build_state_now(pool, 10).await;
        let base = serve(state.clone()).await;
        let http = reqwest::Client::new();

        // In-flight cold computation starts before favourite 2 is added
        let snap = state.snap.load_full();
        let stale_writes = state.recommendations.writes(user_id);
        let stale_rec = compute_for_user(
            &state,
            &snap,
            user_id,
            Adult::Safe,
            chrono::Utc::now().timestamp(),
        )
        .await
        .ok()
        .unwrap();
        assert!(stale_rec.data.docs.contains(snap.catalog.doc(2).unwrap()));

        let fav_res = http
            .put(format!("{base}/api/v1/me/favorites/2"))
            .header("cookie", "session=tok-u")
            .send()
            .await
            .unwrap();
        assert_eq!(fav_res.status(), StatusCode::NO_CONTENT);

        // Stale cold completion racing with PUT /me/favorites/2 must be rejected
        state.recommendations.keep(
            (user_id, snap.version, Adult::Safe.key()),
            stale_rec,
            stale_writes,
        );
        assert!(
            state
                .recommendations
                .entries
                .get(&(user_id, snap.version, Adult::Safe.key()))
                .is_none()
        );

        let body: Value = http
            .get(format!("{base}/api/v1/me/recommendations"))
            .header("cookie", "session=tok-u")
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let ids: Vec<i64> = body["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| i["id"].as_i64().unwrap())
            .collect();
        assert!(
            !ids.contains(&2),
            "newly favourited item 2 must not remain recommended: {ids:?}"
        );
    })
    .await;
}

#[sqlx::test(migrations = "../core/migrations")]
#[ignore = "requires PostgreSQL with pgvector"]
async fn for_you_single_item_view_excludes_cached_candidate_and_bumps_version(pool: PgPool) {
    multi_thread(async move {
        let user_id = setup_fixture(&pool).await;
        sqlx::query("insert into item_views (user_id, item_id) values ($1, 1)")
            .bind(user_id)
            .execute(&pool)
            .await
            .unwrap();
        let state = build_state_now(pool, 20).await;
        let base = serve(state).await;
        let http = reqwest::Client::new();

        let before: Value = http
            .get(format!("{base}/api/v1/me/recommendations"))
            .header("cookie", "session=tok-u")
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let v1 = before["recommendation_version"].as_u64().unwrap();
        let before_ids: Vec<i64> = before["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| i["id"].as_i64().unwrap())
            .collect();
        assert_eq!(before_ids[0], 2);

        let view_res = http
            .post(format!("{base}/api/v1/me/views"))
            .header("cookie", "session=tok-u")
            .json(&json!({ "views": [{ "id": 2 }] }))
            .send()
            .await
            .unwrap();
        assert_eq!(view_res.status(), StatusCode::OK);

        let after: Value = http
            .get(format!("{base}/api/v1/me/recommendations"))
            .header("cookie", "session=tok-u")
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let v2 = after["recommendation_version"].as_u64().unwrap();
        let after_ids: Vec<i64> = after["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| i["id"].as_i64().unwrap())
            .collect();
        assert!(
            v2 > v1,
            "expected pool version to advance on viewed candidate exclusion ({v2} <= {v1})"
        );
        assert!(
            !after_ids.contains(&2),
            "single viewed item 2 must be excluded from cached pool: {after_ids:?}"
        );
    })
    .await;
}

#[sqlx::test(migrations = "../core/migrations")]
#[ignore = "requires PostgreSQL with pgvector"]
async fn for_you_other_users_view_does_not_prevent_caching(pool: PgPool) {
    multi_thread(async move {
        let user_a = setup_fixture(&pool).await;
        sqlx::query("insert into item_views (user_id, item_id) values ($1, 1)").bind(user_a).execute(&pool).await.unwrap();
        let user_b: i64 = sqlx::query_scalar(
            "insert into users (username, email, display_name, password_hash) values ('u2', 'u2@example.test', 'U2', 'x') returning id",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        sqlx::query("insert into sessions (token_hash, user_id, expires_at) values ($1, $2, now() + interval '1 day')")
            .bind(crate::account::token_hash("tok-u2"))
            .bind(user_b)
            .execute(&pool)
            .await
            .unwrap();

        let state = build_state_now(pool, 30).await;
        let base = serve(state.clone()).await;
        let http = reqwest::Client::new();

        let snap = state.snap.load_full();
        let writes_a = state.recommendations.writes(user_a);
        let rec_a = compute_for_user(&state, &snap, user_a, Adult::Safe, chrono::Utc::now().timestamp()).await.ok().unwrap();

        let view_b = http
            .post(format!("{base}/api/v1/me/views"))
            .header("cookie", "session=tok-u2")
            .json(&json!({ "views": [{ "id": 1 }] }))
            .send()
            .await
            .unwrap();
        assert_eq!(view_b.status(), StatusCode::OK);

        // User B's view must not reject User A's concurrent cache fill
        state.recommendations.keep((user_a, snap.version, Adult::Safe.key()), rec_a, writes_a);
        assert!(state.recommendations.entries.get(&(user_a, snap.version, Adult::Safe.key())).is_some());

        let r1: Value = http.get(format!("{base}/api/v1/me/recommendations")).header("cookie", "session=tok-u").send().await.unwrap().json().await.unwrap();
        let r2: Value = http.get(format!("{base}/api/v1/me/recommendations")).header("cookie", "session=tok-u").send().await.unwrap().json().await.unwrap();
        assert_eq!(r1["recommendation_version"], r2["recommendation_version"]);
    })
    .await;
}

/// Adds to `setup_fixture` the avatar `manuka` with two hair items of their own shops, 6 and 7, and the avatar `kikyo`
/// with one adult item, 8.
async fn add_owned_fixture(pool: &PgPool) {
    sqlx::raw_sql(
        "insert into items (id, title, author_name, author_uri, is_adult, status, scraped_at)
         values (6, 'Item 6', 's6', 'https://example.test', false, 'ok', now()),
                (7, 'Item 7', 's7', 'https://example.test', false, 'ok', now()),
                (8, 'Item 8', 's8', 'https://example.test', true, 'ok', now());
         insert into avatars (slug, name_en) values ('manuka', 'Manuka'), ('kikyo', 'Kikyo') on conflict (slug) do nothing;
         insert into item_avatars (item_id, avatar_slug) values (6, 'manuka'), (7, 'manuka'), (8, 'kikyo');
         insert into item_categories (item_id, category_slug, is_primary) values (6, 'hair', true), (7, 'hair', true);",
    )
    .execute(pool)
    .await
    .unwrap();
}

fn item_ids(body: &Value) -> Vec<i64> {
    body["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["id"].as_i64().unwrap())
        .collect()
}

#[sqlx::test(migrations = "../core/migrations")]
#[ignore = "requires PostgreSQL with pgvector"]
async fn for_you_cold_start_follows_owned_avatars(pool: PgPool) {
    multi_thread(async move {
        setup_fixture(&pool).await;
        add_owned_fixture(&pool).await;
        let state = build_state_now(pool, 40).await;
        let base = serve(state).await;
        let http = reqwest::Client::new();
        let get = || async {
            let res = http
                .get(format!("{base}/api/v1/me/recommendations"))
                .header("cookie", "session=tok-u")
                .send()
                .await
                .unwrap();
            res.json::<Value>().await.unwrap()
        };
        let own = |slugs: &'static [&'static str]| {
            http.put(format!("{base}/api/v1/me/avatars"))
                .header("cookie", "session=tok-u")
                .json(&json!({ "slugs": slugs }))
                .send()
        };

        let body = get().await;
        assert_eq!(body["recommendation"], "empty");
        // an owned avatar with no safe item leaves the account without recommendations
        assert_eq!(own(&["kikyo"]).await.unwrap().status(), StatusCode::OK);
        let body = get().await;
        assert_eq!(body["recommendation"], "empty");
        assert!(body.get("recommendation_version").is_none());

        assert_eq!(own(&["manuka"]).await.unwrap().status(), StatusCode::OK);
        let body = get().await;
        assert_eq!(body["recommendation"], "signals");
        let v1 = body["recommendation_version"].as_u64().unwrap();
        let mut ids = item_ids(&body);
        ids.sort_unstable();
        assert_eq!(ids, [6, 7]);

        // the warm entry gives way to the new list: the safe shinano items only
        assert_eq!(own(&["shinano"]).await.unwrap().status(), StatusCode::OK);
        let body = get().await;
        assert!(body["recommendation_version"].as_u64().unwrap() > v1);
        let mut ids = item_ids(&body);
        ids.sort_unstable();
        assert_eq!(ids, [1, 2, 3]);

        assert_eq!(own(&[]).await.unwrap().status(), StatusCode::OK);
        let body = get().await;
        assert_eq!(body["recommendation"], "empty");
        assert!(body.get("recommendation_version").is_none());
    })
    .await;
}

#[sqlx::test(migrations = "../core/migrations")]
#[ignore = "requires PostgreSQL with pgvector"]
async fn for_you_history_moves_toward_a_newly_owned_avatar(pool: PgPool) {
    multi_thread(async move {
        let user_id = setup_fixture(&pool).await;
        add_owned_fixture(&pool).await;
        sqlx::query("insert into item_views (user_id, item_id) values ($1, 1)")
            .bind(user_id)
            .execute(&pool)
            .await
            .unwrap();
        let state = build_state_now(pool, 50).await;
        let base = serve(state).await;
        let http = reqwest::Client::new();
        let get = || async {
            let res = http
                .get(format!("{base}/api/v1/me/recommendations"))
                .header("cookie", "session=tok-u")
                .send()
                .await
                .unwrap();
            res.json::<Value>().await.unwrap()
        };

        let before = get().await;
        assert_eq!(item_ids(&before)[0], 2);
        let v1 = before["recommendation_version"].as_u64().unwrap();
        assert_eq!(get().await["recommendation_version"].as_u64(), Some(v1));

        let res = http
            .put(format!("{base}/api/v1/me/avatars"))
            .header("cookie", "session=tok-u")
            .json(&json!({ "slugs": ["manuka"] }))
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let after = get().await;
        assert!(after["recommendation_version"].as_u64().unwrap() > v1);
        let ids = item_ids(&after);
        let at = |id: i64| ids.iter().position(|&i| i == id).unwrap();
        assert!(at(6) < at(2) && at(7) < at(2), "{ids:?}");
    })
    .await;
}
