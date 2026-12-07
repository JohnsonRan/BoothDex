//! Security review H4: every admin write needs a session that stepped up within 10 minutes, by passkey once the admin
//! has one, and refuses a stale session with 403 `reauth_required` before it changes anything. The writes are read
//! from `routes()` (authz.rs), so a write added later is held to this as well.

use serde_json::Value;
use sqlx::PgPool;

use crate::account;
use crate::admin::authz::{BODY, admin_routes};

/// The writes `routes()` serves: all 16 of the console's changes.
fn writes() -> Vec<(String, String)> {
    admin_routes()
        .into_iter()
        .filter(|(method, _)| method != "GET")
        .collect()
}

/// Everything an admin write could change, as one value.
async fn snapshot(pool: &PgPool) -> Vec<String> {
    let mut out = Vec::new();
    for table in [
        "users",
        "jobs",
        "job_schedules",
        "app_settings",
        "guestbook",
        "items",
        "user_passkeys",
    ] {
        let sql = format!(
            "select coalesce(string_agg(t::text, '|' order by t::text), '') from {table} t"
        );
        out.push(
            sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
                .fetch_one(pool)
                .await
                .unwrap(),
        );
    }
    out.push(sqlx::query_scalar("select string_agg(id || ':' || encode(token_hash, 'hex'), '|' order by id) from sessions").fetch_one(pool).await.unwrap());
    out
}

async fn session(pool: &PgPool, user: i64, token: &str, stepped: &str, method: &str) {
    let sql = format!(
        "insert into sessions (token_hash, user_id, expires_at, reauth_at, reauth_method) values ($1, $2, now() + interval '1 day', {stepped}, {method})"
    );
    sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(account::token_hash(token))
        .bind(user)
        .execute(pool)
        .await
        .unwrap();
}

#[sqlx::test(migrations = "../core/migrations")]
#[ignore = "requires PostgreSQL with pgvector"]
async fn every_admin_write_needs_a_fresh_session_first(pool: PgPool) {
    let ids: Vec<i64> = sqlx::query_scalar(
        "insert into users (username, email, display_name, password_hash, is_admin)
         values ('boss', 'boss@example.test', 'Boss', 'x', true), ('ann', 'ann@example.test', 'Ann', 'x', false) returning id",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    let (boss, ann) = (ids[0], ids[1]);
    sqlx::query("insert into jobs (kind) values ('refresh')")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("insert into guestbook (nickname, body) values ('n', 'hello')")
        .execute(&pool)
        .await
        .unwrap();
    session(&pool, ann, "tok-ann", "null", "null").await;
    // never stepped up, stepped up 11 minutes ago, and stepped up by password while the admin has a passkey
    session(&pool, boss, "tok-never", "null", "null").await;
    session(
        &pool,
        boss,
        "tok-old",
        "now() - interval '11 minutes'",
        "'password'",
    )
    .await;
    session(&pool, boss, "tok-password", "now()", "'password'").await;
    session(&pool, boss, "tok-passkey", "now()", "'passkey'").await;

    let app = crate::admin::routes().with_state(account::test_state(pool.clone()));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await });
    let http = reqwest::Client::new();
    let send = |method: &str, path: &str, token: &str| {
        let request = http
            .request(method.parse().unwrap(), format!("{base}{path}"))
            .header("cookie", format!("session={token}"));
        async move {
            let r = request
                .header("content-type", "application/json")
                .body(BODY)
                .send()
                .await
                .unwrap();
            (
                r.status().as_u16(),
                r.json::<Value>().await.unwrap_or(Value::Null),
            )
        }
    };

    let writes = writes();
    assert_eq!(writes.len(), 16, "{writes:?}");
    let before = snapshot(&pool).await;
    let refused = (
        403,
        serde_json::json!({ "ok": false, "code": "reauth_required", "error": "Confirm it's you first." }),
    );
    for token in ["tok-never", "tok-old"] {
        for (method, path) in &writes {
            assert_eq!(
                send(method, path, token).await,
                refused,
                "{method} {path} with {token}"
            );
        }
    }
    assert_eq!(
        snapshot(&pool).await,
        before,
        "a refused write changed something"
    );

    // once the admin has a passkey, a password step-up no longer counts
    assert_eq!(
        send("POST", "/api/admin/reload", "tok-password").await.0,
        200
    );
    sqlx::query("insert into user_passkeys (user_id, credential_id, algorithm, passkey, name) values ($1, '\\x01', -35, '{}', 'Key')")
        .bind(boss)
        .execute(&pool)
        .await
        .unwrap();
    let before = snapshot(&pool).await;
    for (method, path) in &writes {
        assert_eq!(
            send(method, path, "tok-password").await,
            refused,
            "{method} {path} with a password step-up"
        );
    }
    assert_eq!(snapshot(&pool).await, before);
    assert_eq!(
        send("POST", "/api/admin/reload", "tok-passkey").await.0,
        200
    );
    // the reads need no step-up
    assert_eq!(send("GET", "/api/admin/overview", "tok-never").await.0, 200);
}
