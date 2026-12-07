//! The answers of version 1 have the spec's shapes and statuses, through the router `main` serves, against a database.

use std::sync::Arc;

use reqwest::{Method, StatusCode};
use serde_json::{Value, json};
use sqlx::PgPool;

use crate::AppState;
use crate::catalog::Catalog;
use crate::snapshot::Lookup;

pub(super) struct Site {
    pub(super) base: String,
    pub(super) http: reqwest::Client,
    /// the session cookie the last sign-in set
    session: std::sync::Mutex<Option<String>>,
}

/// Status, headers and JSON body (`null` when there is none) of an answer.
pub(super) struct Answer {
    pub(super) status: StatusCode,
    pub(super) headers: reqwest::header::HeaderMap,
    pub(super) body: Value,
}

impl Site {
    async fn new(state: Arc<AppState>) -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}/api/v1", listener.local_addr().unwrap());
        let app = crate::app(state);
        tokio::spawn(async move {
            axum::serve(
                listener,
                app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
            )
            .await
        });
        Self {
            base,
            http: reqwest::Client::new(),
            session: Default::default(),
        }
    }

    /// The answer to `method` `path`, which must be one the spec gives, as must a body it accepted (spec_tests.rs,
    /// `check` and `check_request`).
    pub(super) async fn ask(&self, method: Method, path: &str, body: Option<Value>) -> Answer {
        let mut request = self
            .http
            .request(method.clone(), format!("{}{path}", self.base));
        if let Some(cookie) = self.session.lock().unwrap().clone() {
            request = request.header("cookie", cookie);
        }
        if let Some(body) = &body {
            request = request.json(body);
        }
        let r = request.send().await.unwrap();
        let (status, headers) = (r.status(), r.headers().clone());
        if let Some(body) = &body {
            super::spec_tests::check_request(
                &method,
                path,
                status,
                "application/json",
                &body.to_string(),
            );
        }
        if let Some(cookie) = headers
            .get("set-cookie")
            .and_then(|c| c.to_str().unwrap().strip_prefix("session="))
        {
            let token = cookie.split(';').next().unwrap();
            *self.session.lock().unwrap() = (!token.is_empty()).then(|| format!("session={token}"));
        }
        let text = r.text().await.unwrap();
        super::spec_tests::check(
            &method,
            path,
            status,
            headers.get("content-type").map(|m| m.to_str().unwrap()),
            &text,
        );
        let body = serde_json::from_str(&text).unwrap_or(Value::Null);
        Answer {
            status,
            headers,
            body,
        }
    }

    pub(super) async fn get(&self, path: &str) -> Answer {
        self.ask(Method::GET, path, None).await
    }
}

pub(super) fn keys(v: &Value) -> Vec<&str> {
    let mut keys: Vec<&str> = v.as_object().unwrap().keys().map(String::as_str).collect();
    keys.sort_unstable();
    keys
}

fn avatar(slug: &str, name: &str) -> Value {
    json!({ "slug": slug, "en": name, "ja": null, "ko": null, "image_url": null })
}

/// Three listed items, the first for the avatar `shinano`, and the avatars `shinano` and `airi`, in the database and
/// in the API's catalogue.
async fn site(pool: &PgPool) -> Site {
    site_with(pool, "select 1").await
}

/// `site`, with the statements `sql` run before the catalogue is built.
pub(super) async fn site_with(pool: &PgPool, sql: &'static str) -> Site {
    crate::account::tests::items(pool, 3).await;
    sqlx::raw_sql("insert into avatars (slug, name_en) values ('shinano', 'Shinano'), ('airi', 'Airi') on conflict (slug) do nothing;
                   insert into item_avatars (item_id, avatar_slug) values (1, 'shinano');")
        .execute(pool)
        .await
        .unwrap();
    sqlx::raw_sql(sql).execute(pool).await.unwrap();
    let catalog = Catalog::build(crate::db::load_docs(pool).await.unwrap(), 0, None).unwrap();
    let avatars = Lookup::new(vec![
        (vec!["shinano".into()], avatar("shinano", "Shinano"), 2),
        (vec!["airi".into()], avatar("airi", "Airi"), 1),
    ]);
    Site::new(crate::search_tests::app(pool.clone(), catalog, avatars)).await
}

#[sqlx::test(migrations = "../core/migrations")]
#[ignore = "requires PostgreSQL with pgvector"]
async fn the_catalogue_answers_in_the_specs_shapes(pool: PgPool) {
    crate::search_tests::multi_thread(async move {
        let site = site(&pool).await;
        let page = site.get("/items?per_page=2&sort=newest&order=asc").await;
        assert_eq!(page.status, StatusCode::OK);
        assert!(page.headers.contains_key("server-timing"));
        let expected = [
            "expanded_with",
            "items",
            "name_typo",
            "order",
            "page",
            "per_page",
            "recognized",
            "semantic",
            "sort",
            "total",
            "total_pages",
            "trace",
            "typo_tolerant",
        ];
        assert_eq!(keys(&page.body), expected);
        let b = &page.body;
        assert_eq!(
            (
                &b["total"],
                &b["page"],
                &b["per_page"],
                &b["total_pages"],
                &b["sort"],
                &b["order"]
            ),
            (
                &json!(3),
                &json!(1),
                &json!(2),
                &json!(2),
                &json!("newest"),
                &json!("asc")
            )
        );
        assert_eq!(b["items"].as_array().unwrap().len(), 2);
        assert_eq!(site.get("/items").await.body["sort"], "trending");
        assert_eq!(
            site.get("/items?q=t&semantic=false").await.body["sort"],
            "relevance"
        );
        let misspelt = site.get("/items?q=Shinnano&semantic=false").await.body;
        let recognized =
            json!([{ "kind": "avatar", "slug": "shinano", "words": ["Shinnano"], "typo": true }]);
        assert_eq!(
            (
                &misspelt["recognized"],
                &misspelt["typo_tolerant"],
                &misspelt["name_typo"]
            ),
            (&recognized, &json!(true), &json!(true)),
            "{misspelt}"
        );
        // head loads the first records only; the page stays the whole page
        let head = site.get("/items?per_page=2&head=1").await.body;
        assert_eq!(
            (head["items"].as_array().unwrap().len(), &head["per_page"]),
            (1, &json!(2))
        );
        assert_eq!(
            site.get("/items?per_page=2&head=0").await.body["items"]
                .as_array()
                .unwrap()
                .len(),
            2
        );

        let facets = site
            .get("/items/facets?category=none&without=category&without=free")
            .await;
        assert_eq!(
            keys(&facets.body),
            ["booth_categories", "categories", "features", "wider_counts"]
        );
        assert_eq!(facets.body["wider_counts"], json!([3, 0]));
        // without `kind` the search counts the items view, which leaves the avatar bodies out
        assert_eq!(
            site.get("/items/facets?kind=avatar&without=kind")
                .await
                .body["wider_counts"],
            json!([3])
        );

        let batch = site.get("/items/batch?id=2&id=1&id=99").await;
        let ids: Vec<&Value> = batch.body["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| &i["id"])
            .collect();
        assert_eq!(
            (ids, batch.headers.get("cache-control")),
            (vec![&json!(2), &json!(1)], None)
        );
        let one = site.get("/items/1").await;
        assert_eq!(
            (
                one.status,
                &one.body["id"],
                one.headers["cache-control"].to_str().unwrap()
            ),
            (StatusCode::OK, &json!(1), crate::items::ITEMS_CACHE)
        );
        let unknown = site.get("/items/99").await;
        assert_eq!(
            (unknown.status, unknown.body["code"].as_str()),
            (StatusCode::NOT_FOUND, Some("unknown_item"))
        );
        assert_eq!(site.get("/items/x").await.body["code"], "bad_request");
        let feed = site.get("/items/feed?tag=none").await;
        assert_eq!(
            feed.headers["content-type"],
            "application/rss+xml; charset=utf-8"
        );

        let avatars = site.get("/avatars?q=SHI").await.body;
        assert_eq!(avatars["items"][0]["slug"], "shinano");
        assert_eq!(
            site.get("/avatars?per_page=1&page=2").await.body["items"][0]["slug"],
            "airi"
        );
        assert_eq!(site.get("/categories").await.body, json!({ "items": [] }));
        // a required parameter missing: the problem names it
        for path in [
            "/search/suggestions",
            "/search/suggestions?q=%20",
            "/items/batch",
            "/items/batch?id=x",
        ] {
            let refused = site.get(path).await;
            assert_eq!(
                (refused.status, &refused.body["code"]),
                (StatusCode::BAD_REQUEST, &json!("bad_request")),
                "{path}"
            );
            assert_eq!(
                refused.headers["content-type"], "application/problem+json",
                "{path}"
            );
            let name = if path.starts_with("/items") {
                "`id`"
            } else {
                "`q`"
            };
            assert!(
                refused.body["detail"].as_str().unwrap().contains(name),
                "{path}: {}",
                refused.body
            );
        }
        let suggested = site.get("/search/suggestions?q=shinano").await.body;
        assert_eq!(
            keys(&suggested),
            [
                "avatars",
                "categories",
                "item_count",
                "items",
                "shops",
                "tags"
            ]
        );
        assert_eq!(
            site.get("/search/related?q=t").await.body,
            json!({ "searches": [] })
        );
    })
    .await;
}

#[sqlx::test(migrations = "../core/migrations")]
#[ignore = "requires PostgreSQL with pgvector"]
async fn an_account_answers_in_the_specs_shapes(pool: PgPool) {
    crate::search_tests::multi_thread(async move {
        let site = &site(&pool).await;
        let form = json!({ "display_name": "Ann", "username": "ann", "email": "ann@example.test", "password": "0123456789" });
        let registered = site.ask(Method::POST, "/auth/register", Some(form)).await;
        assert_eq!(registered.status, StatusCode::CREATED);
        assert_eq!(keys(&registered.body), ["display_name", "email", "id", "is_admin", "preferences", "username"]);
        assert_eq!(site.get("/me").await.body["username"], "ann");
        assert_eq!(site.ask(Method::PATCH, "/me", Some(json!({ "display_name": "Bea" }))).await.body["display_name"], "Bea");
        let prefs = site.http.patch(format!("{}/me/preferences", site.base)).header("cookie", site.session.lock().unwrap().clone().unwrap());
        let prefs = prefs.header("content-type", "application/merge-patch+json").body(r#"{"ui":"ja"}"#).send().await.unwrap();
        let (status, media) = (prefs.status(), prefs.headers().get("content-type").map(|m| m.to_str().unwrap().to_owned()));
        let prefs = prefs.text().await.unwrap();
        super::spec_tests::check_request(&Method::PATCH, "/me/preferences", status, "application/merge-patch+json", r#"{"ui":"ja"}"#);
        super::spec_tests::check(&Method::PATCH, "/me/preferences", status, media.as_deref(), &prefs);
        assert_eq!(serde_json::from_str::<Value>(&prefs).unwrap(), json!({ "ui": "ja" }));

        let both = json!({ "items": [avatar("airi", "Airi"), avatar("shinano", "Shinano")] });
        assert_eq!(site.ask(Method::PUT, "/me/avatars", Some(json!({ "slugs": ["airi", "shinano"] }))).await.body, both);
        assert_eq!(site.get("/me/avatars").await.body, both);
        let refused = |slugs: Value| async move {
            let r = site.ask(Method::PUT, "/me/avatars", Some(json!({ "slugs": slugs }))).await;
            (r.status, r.body["code"].as_str().map(str::to_owned))
        };
        assert_eq!(refused(json!(["kipfel"])).await, (StatusCode::BAD_REQUEST, Some("unknown_avatar".into())));
        assert_eq!(refused(json!(["shinano", "shinano"])).await, (StatusCode::BAD_REQUEST, Some("bad_request".into())));
        let too_many: Vec<String> = (0..51).map(|n| format!("a{n}")).collect();
        assert_eq!(refused(json!(too_many)).await, (StatusCode::BAD_REQUEST, Some("bad_request".into())));
        assert_eq!(site.get("/me/avatars").await.body, both);
        // two devices writing at once: each write is whole, and the last one stays
        for _ in 0..10 {
            let (a, b) = tokio::join!(
                site.ask(Method::PUT, "/me/avatars", Some(json!({ "slugs": ["shinano", "airi"] }))),
                site.ask(Method::PUT, "/me/avatars", Some(json!({ "slugs": ["airi"] })))
            );
            assert_eq!((a.status, b.status), (StatusCode::OK, StatusCode::OK), "{} {}", a.body, b.body);
        }
        site.ask(Method::PUT, "/me/avatars", Some(json!({ "slugs": ["airi", "shinano"] }))).await;
        // an avatar the catalogue drops leaves the list
        sqlx::raw_sql("delete from item_avatars where avatar_slug = 'shinano'; delete from avatars where slug = 'shinano';").execute(&pool).await.unwrap();
        assert_eq!(site.get("/me/avatars").await.body, json!({ "items": [avatar("airi", "Airi")] }));
        // the catalogue's copy still lists it until the next snapshot
        assert_eq!(refused(json!(["shinano"])).await, (StatusCode::BAD_REQUEST, Some("unknown_avatar".into())));

        assert_eq!(site.ask(Method::PUT, "/me/favorites/1", None).await.status, StatusCode::NO_CONTENT);
        assert_eq!(site.get("/me/favorites/ids").await.body, json!({ "ids": [1] }));
        assert_eq!(site.get("/me/favorites").await.body["total"], 1);
        assert_eq!(site.get("/me/favorites/facets").await.status, StatusCode::OK);
        assert_eq!(site.ask(Method::DELETE, "/me/favorites/1", None).await.status, StatusCode::NO_CONTENT);
        assert_eq!(site.get("/me/recommendations").await.body["recommendation"], "empty");
        assert_eq!(site.ask(Method::POST, "/me/views", Some(json!({ "views": [{ "id": 2 }] }))).await.body, json!({ "ids": [2] }));
        assert_eq!(site.ask(Method::DELETE, "/me/views", None).await.status, StatusCode::NO_CONTENT);
        let (user, db) = (registered.body["id"].as_i64().unwrap(), &pool);
        let elsewhere = move |token: &'static str| async move {
            sqlx::query_scalar::<_, i64>("insert into sessions (token_hash, user_id, expires_at) values ($1, $2, now() + interval '1 day') returning id")
                .bind(crate::account::token_hash(token))
                .bind(user)
                .fetch_one(db)
                .await
                .unwrap()
        };
        let other = elsewhere("tok-phone").await;
        let sessions = site.get("/me/sessions").await.body;
        assert_eq!(keys(&sessions), ["items"]);
        assert_eq!(sessions["items"].as_array().unwrap().iter().filter(|s| s["current"] == true).count(), 1);
        assert_eq!(site.ask(Method::DELETE, &format!("/me/sessions/{other}"), None).await.status, StatusCode::NO_CONTENT);
        assert_eq!(site.get("/me/sessions").await.body["items"].as_array().unwrap().len(), 1);
        // a new password signs out every other session and keeps this one
        elsewhere("tok-tablet").await;
        let changed = site.ask(Method::PUT, "/me/password", Some(json!({ "current": "0123456789", "new": "9876543210" }))).await;
        assert_eq!(changed.status, StatusCode::NO_CONTENT);
        assert_eq!(site.get("/me/sessions").await.body["items"].as_array().unwrap().len(), 1);

        let logout = site.ask(Method::POST, "/auth/logout", None).await;
        assert_eq!((logout.status, logout.headers["set-cookie"].to_str().unwrap().starts_with("session=;")), (StatusCode::NO_CONTENT, true));
        assert_eq!(site.get("/me").await.status, StatusCode::UNAUTHORIZED);
        let signed_in = site.ask(Method::POST, "/auth/login", Some(json!({ "login": "ann", "password": "9876543210" }))).await;
        assert_eq!((signed_in.status, &signed_in.body["display_name"]), (StatusCode::OK, &json!("Bea")));
        let deleted = site.ask(Method::DELETE, "/me", Some(json!({ "password": "9876543210" }))).await;
        assert_eq!((deleted.status, deleted.headers["set-cookie"].to_str().unwrap().starts_with("session=;")), (StatusCode::NO_CONTENT, true));
        assert_eq!(sqlx::query_scalar::<_, i64>("select count(*) from users").fetch_one(&pool).await.unwrap(), 0);
    })
    .await;
}
