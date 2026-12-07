//! Job options through the admin routes: only the kind's listed options within bounds are queued or stored
//! (`boothdex_core::jobs::check_params`), and the extractor's own limits still answer before a handler runs.

use serde_json::{Value, json};
use sqlx::PgPool;

use crate::account;

struct Console {
    base: String,
    http: reqwest::Client,
}

impl Console {
    /// `routes()` served on loopback, with the admin `boss` signed in.
    async fn start(pool: &PgPool) -> Self {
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
        let app = super::routes().with_state(account::test_state(pool.clone()));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await });
        Self {
            base,
            http: reqwest::Client::new(),
        }
    }

    /// The status and JSON body (Null when there is none) of a request with a raw body.
    async fn send(&self, method: reqwest::Method, path: &str, body: String) -> (u16, Value) {
        let r = self
            .http
            .request(method, format!("{}{path}", self.base))
            .header("cookie", "session=tok-boss")
            .header("content-type", "application/json")
            .body(body)
            .send()
            .await
            .unwrap();
        (r.status().as_u16(), r.json().await.unwrap_or(Value::Null))
    }

    /// The status of a POST whose body the server may refuse before reading it all: the server then answers and closes
    /// while the body is still being written, which a client library reports as a failed request.
    async fn status_of_large_post(&self, path: &str, body: String) -> u16 {
        use std::io::{Read, Write};
        let addr = self.base.trim_start_matches("http://").to_owned();
        let path = path.to_owned();
        tokio::task::spawn_blocking(move || {
            let mut stream = std::net::TcpStream::connect(&addr).unwrap();
            let head = format!(
                "POST {path} HTTP/1.1\r\nhost: {addr}\r\ncookie: session=tok-boss\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                body.len()
            );
            let mut writer = stream.try_clone().unwrap();
            let sending = std::thread::spawn(move || _ = writer.write_all(head.as_bytes()).and_then(|_| writer.write_all(body.as_bytes())));
            let mut answer = [0u8; 12];
            stream.read_exact(&mut answer).unwrap();
            _ = sending.join();
            std::str::from_utf8(&answer[9..12]).unwrap().parse().unwrap()
        })
        .await
        .unwrap()
    }

    async fn job(&self, kind: &str, params: &str) -> (u16, Value) {
        self.send(
            reqwest::Method::POST,
            "/api/admin/jobs",
            format!(r#"{{"kind": "{kind}", "params": {params}}}"#),
        )
        .await
    }

    async fn schedule(&self, kind: &str, params: &str) -> (u16, Value) {
        self.send(
            reqwest::Method::PUT,
            &format!("/api/admin/schedules/{kind}"),
            format!(r#"{{"params": {params}}}"#),
        )
        .await
    }
}

/// (kind, raw params, the message of the refusal)
const REFUSED: &[(&str, &str, &str)] = &[
    (
        "refresh",
        r#"{"delay_ms": 0}"#,
        "delay_ms must be a whole number from 300 to 10000",
    ),
    (
        "refresh",
        r#"{"batch": 5001}"#,
        "batch must be a whole number from 1 to 5000",
    ),
    (
        "refresh",
        r#"{"batch": null}"#,
        "batch must be a whole number from 1 to 5000",
    ),
    (
        "refresh",
        r#"{"batch": 40.0}"#,
        "batch must be a whole number from 1 to 5000",
    ),
    (
        "refresh",
        r#"{"batch": 9223372036854775808}"#,
        "batch must be a whole number from 1 to 5000",
    ),
    (
        "embed",
        r#"{"batch": 257}"#,
        "batch must be a whole number from 1 to 256",
    ),
    (
        "localize",
        r#"{"max_tags": -1}"#,
        "max_tags must be a whole number from 0 to 2000",
    ),
    (
        "details",
        r#"{"limit": "x\u0000"}"#,
        "limit must be a whole number from 0 to 1000000",
    ),
    ("embed", r#"{"note": 1}"#, "unknown option for embed"),
    ("embed", r#"{"a\u0000": 1}"#, "unknown option for embed"),
    (
        "incremental",
        r#"{"tag": "VRChat"}"#,
        "unknown option for incremental",
    ),
    ("sweep", r#"{"tag": "VRChat"}"#, "unknown option for sweep"),
    ("refresh", r#"[1]"#, "options must be an object"),
];

#[sqlx::test(migrations = "../core/migrations")]
#[ignore = "requires PostgreSQL with pgvector"]
async fn options_outside_the_table_are_refused_and_nothing_is_stored(pool: PgPool) {
    let console = Console::start(&pool).await;
    let schedules = || {
        sqlx::query_scalar::<_, Value>("select jsonb_object_agg(kind, params) from job_schedules")
            .fetch_one(&pool)
    };
    let stored = schedules().await.unwrap();
    for &(kind, params, message) in REFUSED {
        let (status, body) = console.job(kind, params).await;
        assert_eq!(
            (status, &body["code"], &body["error"]),
            (400, &json!("bad_job"), &json!(message)),
            "job {kind} {params}"
        );
        let (status, body) = console.schedule(kind, params).await;
        assert_eq!(
            (status, &body["code"], &body["error"]),
            (400, &json!("bad_schedule"), &json!(message)),
            "schedule {kind} {params}"
        );
    }
    assert_eq!(
        sqlx::query_scalar::<_, i64>("select count(*) from jobs")
            .fetch_one(&pool)
            .await
            .unwrap(),
        0
    );
    assert_eq!(schedules().await.unwrap(), stored);
}

#[sqlx::test(migrations = "../core/migrations")]
#[ignore = "requires PostgreSQL with pgvector"]
async fn listed_options_are_queued_and_null_keeps_its_meaning(pool: PgPool) {
    // every schedule the migrations seed is within the table, so "Run with the schedule's settings" queues it
    for (kind, params) in
        sqlx::query_as::<_, (String, Value)>("select kind, params from job_schedules")
            .fetch_all(&pool)
            .await
            .unwrap()
    {
        let kind = boothdex_core::jobs::JobKind::parse(&kind).unwrap();
        assert_eq!(
            boothdex_core::jobs::check_params(kind, &params),
            Ok(()),
            "{kind:?} {params}"
        );
    }
    let console = Console::start(&pool).await;
    let params = |id: &Value| {
        sqlx::query_scalar::<_, Value>("select params from jobs where id = $1")
            .bind(id.as_i64().unwrap())
            .fetch_one(&pool)
    };

    // a top-level null is stored as no options
    let (status, body) = console.job("refresh", "null").await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(params(&body["id"]).await.unwrap(), json!({}));
    let (status, body) = console
        .job("localize", r#"{"max_tags": 0, "force": true}"#)
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(
        params(&body["id"]).await.unwrap(),
        json!({ "max_tags": 0, "force": true })
    );

    let (status, body) = console
        .schedule("refresh", r#"{"batch": 99, "delay_ms": 300}"#)
        .await;
    assert_eq!(
        (status, &body["params"]),
        (200, &json!({ "batch": 99, "delay_ms": 300 }))
    );
    // null params keep the stored ones
    let (status, body) = console.schedule("refresh", "null").await;
    assert_eq!(
        (status, &body["params"]),
        (200, &json!({ "batch": 99, "delay_ms": 300 }))
    );
}

#[sqlx::test(migrations = "../core/migrations")]
#[ignore = "requires PostgreSQL with pgvector"]
async fn the_json_extractor_refuses_large_and_deep_bodies(pool: PgPool) {
    let console = Console::start(&pool).await;
    // axum's default body limit, 2 MB
    let large = format!(
        r#"{{"kind": "refresh", "params": {{"x": "{}"}}}}"#,
        "a".repeat(3 << 20)
    );
    assert_eq!(
        console.status_of_large_post("/api/admin/jobs", large).await,
        413
    );
    // serde_json's recursion limit, 128
    let deep = format!(
        r#"{{"kind": "refresh", "params": {{"x": {}{}}}}}"#,
        "[".repeat(200),
        "]".repeat(200)
    );
    let (status, _) = console
        .send(reqwest::Method::POST, "/api/admin/jobs", deep.clone())
        .await;
    assert!([400, 422].contains(&status), "{status}");
    let (status, _) = console
        .send(
            reqwest::Method::PUT,
            "/api/admin/schedules/refresh",
            deep.replace(r#""kind": "refresh", "#, ""),
        )
        .await;
    assert!([400, 422].contains(&status), "{status}");
    assert_eq!(
        sqlx::query_scalar::<_, i64>("select count(*) from jobs")
            .fetch_one(&pool)
            .await
            .unwrap(),
        0
    );
}
