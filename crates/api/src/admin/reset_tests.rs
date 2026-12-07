//! Who may reset whose password in `/admin`. Roles come from `sync_admins` and the state from `build_state`, as at an
//! `api` start; no test writes `is_admin` itself, except the concurrent promotion in the lock test.

use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, header};
use axum::response::IntoResponse;
use serde_json::{Value, json};
use sqlx::PgPool;

use super::reset::{ResetPassword, reset_password};
use crate::{AppState, account};

pub(super) const OLD: &str = "old-password-0";

/// Accounts that sign in with `OLD`, each with one session, `tok-<name>`.
pub(super) async fn accounts(pool: &PgPool, names: &[&str]) {
    let hash = account::hash_password(OLD.into()).await.ok().unwrap();
    for name in names {
        let id: i64 = sqlx::query_scalar("insert into users (username, email, display_name, password_hash) values ($1, $1 || '@example.test', $1, $2) returning id")
            .bind(name)
            .bind(&hash)
            .fetch_one(pool)
            .await
            .unwrap();
        sqlx::query("insert into sessions (token_hash, user_id, expires_at, reauth_at, reauth_method) values ($1, $2, now() + interval '1 day', now(), 'password')")
            .bind(account::token_hash(&format!("tok-{name}")))
            .bind(id)
            .execute(pool)
            .await
            .unwrap();
    }
}

/// An `api` start with `ADMIN_USERNAMES` set to `list`: the roles it syncs, the state it builds and the lines it logs.
pub(super) async fn start(pool: &PgPool, list: Option<&str>) -> (Arc<AppState>, Vec<String>) {
    let names = super::sync::parse_admin_names(list);
    let mut out = Vec::new();
    super::sync_admins(pool, names.as_deref(), &mut out)
        .await
        .unwrap();
    crate::install_tls();
    let state = Arc::new(crate::build_state(pool.clone(), names, None).await.unwrap());
    (
        state,
        String::from_utf8(out)
            .unwrap()
            .lines()
            .map(str::to_owned)
            .collect(),
    )
}

pub(super) fn cookie(token: &str) -> HeaderMap {
    let mut headers = HeaderMap::new();
    headers.insert(header::COOKIE, format!("session={token}").parse().unwrap());
    headers
}

/// `caller`'s reset of `target`, signed in with the session `tok-<caller>`.
pub(super) async fn reset(state: &Arc<AppState>, caller: &str, target: &str) -> (u16, Value) {
    reset_as(state, cookie(&format!("tok-{caller}")), target).await
}

pub(super) async fn reset_as(
    state: &Arc<AppState>,
    caller: HeaderMap,
    target: &str,
) -> (u16, Value) {
    answer(
        reset_password(
            State(state.clone()),
            caller,
            Json(ResetPassword {
                username: target.into(),
            }),
        )
        .await,
    )
    .await
}

/// The status and the JSON body (Null when there is none) of an answer.
pub(super) async fn answer(r: impl IntoResponse) -> (u16, Value) {
    let r = r.into_response();
    let status = r.status().as_u16();
    (
        status,
        serde_json::from_slice(&axum::body::to_bytes(r.into_body(), 1 << 20).await.unwrap())
            .unwrap_or(Value::Null),
    )
}

/// The stored hash and the number of sessions of an account.
pub(super) async fn credentials(pool: &PgPool, name: &str) -> (String, i64) {
    sqlx::query_as("select password_hash, (select count(*) from sessions s where s.user_id = u.id) from users u where username = $1")
        .bind(name)
        .fetch_one(pool)
        .await
        .unwrap()
}

pub(super) async fn admins(pool: &PgPool) -> Vec<String> {
    sqlx::query_scalar("select username from users where is_admin order by username")
        .fetch_all(pool)
        .await
        .unwrap()
}

pub(super) fn refused(code: &str) -> (u16, Value) {
    let error = match code {
        "admin_cannot_be_reset" => {
            "Only the first admin in ADMIN_USERNAMES can reset another admin's password."
        }
        "own_password_in_settings" => "Change your own password in Settings.",
        "reauth_required" => "Confirm it's you first.",
        _ => unreachable!("{code}"),
    };
    (403, json!({ "ok": false, "code": code, "error": error }))
}

#[sqlx::test(migrations = "../core/migrations")]
#[ignore = "requires PostgreSQL with pgvector"]
async fn only_the_primary_admin_resets_another_admins_password(pool: PgPool) {
    accounts(&pool, &["boss", "deputy", "aide", "ann"]).await;
    let (state, _) = start(&pool, Some("boss, deputy, aide")).await;
    assert_eq!(admins(&pool).await, ["aide", "boss", "deputy"]);

    // any admin resets a member
    let (status, body) = reset(&state, "deputy", "ann").await;
    assert_eq!(
        (status, &body["username"], &body["sessions_revoked"]),
        (200, &json!("ann"), &json!(1))
    );
    assert_eq!(credentials(&pool, "ann").await.1, 0);

    // another admin's password only by the primary admin; a refusal writes nothing
    for target in ["boss", "aide"] {
        let before = credentials(&pool, target).await;
        assert_eq!(
            reset(&state, "deputy", target).await,
            refused("admin_cannot_be_reset"),
            "{target}"
        );
        assert_eq!(credentials(&pool, target).await, before, "{target}");
    }
    while !state.throttle.fail("deputy") {}
    let before = credentials(&pool, "deputy").await;
    let (status, body) = reset(&state, "boss", "Deputy").await;
    assert_eq!(
        (status, &body["username"], &body["sessions_revoked"]),
        (200, &json!("deputy"), &json!(1))
    );
    let after = credentials(&pool, "deputy").await;
    assert!(after.0 != before.0 && after.1 == 0, "{after:?}");
    assert!(!state.throttle.blocked("deputy"));

    // nobody resets their own password here, the primary admin included
    for who in ["boss", "aide"] {
        let before = credentials(&pool, who).await;
        assert_eq!(
            reset(&state, who, &who.to_uppercase()).await,
            refused("own_password_in_settings"),
            "{who}"
        );
        assert_eq!(credentials(&pool, who).await, before, "{who}");
    }
    assert_eq!(reset(&state, "boss", "nobody").await.0, 404);
}

#[sqlx::test(migrations = "../core/migrations")]
#[ignore = "requires PostgreSQL with pgvector"]
async fn without_a_primary_admin_no_admin_password_is_reset(pool: PgPool) {
    accounts(&pool, &["boss", "deputy", "ann"]).await;
    start(&pool, Some("boss,deputy")).await;

    // unset: the flags stay, and no admin is primary
    let (state, lines) = start(&pool, None).await;
    assert!(lines.is_empty(), "{lines:?}");
    assert_eq!(admins(&pool).await, ["boss", "deputy"]);
    assert_eq!(
        reset(&state, "boss", "deputy").await,
        refused("admin_cannot_be_reset")
    );
    assert_eq!(reset(&state, "deputy", "ann").await.0, 200);

    // a first name without an account: no primary admin, and the next name does not stand in
    let (state, lines) = start(&pool, Some("ghost, boss, deputy")).await;
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert_eq!(admins(&pool).await, ["boss", "deputy"]);
    let before = credentials(&pool, "deputy").await;
    assert_eq!(
        reset(&state, "boss", "deputy").await,
        refused("admin_cannot_be_reset")
    );
    assert_eq!(credentials(&pool, "deputy").await, before);
}

/// A promotion committed while a reset waits for the account's row decides the reset: the reset reads the account
/// under `for update`, so it answers as for an admin.
#[sqlx::test(migrations = "../core/migrations")]
#[ignore = "requires PostgreSQL with pgvector"]
async fn a_promotion_during_a_reset_is_read_before_the_reset_writes(pool: PgPool) {
    accounts(&pool, &["boss", "deputy", "ann"]).await;
    let (state, _) = start(&pool, Some("boss,deputy")).await;
    let before = credentials(&pool, "ann").await;

    let mut promotion = pool.begin().await.unwrap();
    let promoter: i32 = sqlx::query_scalar("select pg_backend_pid()")
        .fetch_one(&mut *promotion)
        .await
        .unwrap();
    sqlx::query("update users set is_admin = true where username = 'ann'")
        .execute(&mut *promotion)
        .await
        .unwrap();
    let pending = tokio::spawn({
        let state = state.clone();
        async move { reset(&state, "deputy", "ann").await }
    });
    // PostgreSQL shows the reset waiting on the promotion's row lock, in its select; a reset that ends first did not wait
    let waiting = tokio::time::timeout(std::time::Duration::from_secs(60), async {
        loop {
            if pending.is_finished() {
                return None;
            }
            let query: Option<String> = sqlx::query_scalar("select query from pg_stat_activity where wait_event_type = 'Lock' and $1 = any(pg_blocking_pids(pid))")
                .bind(promoter)
                .fetch_optional(&pool)
                .await
                .unwrap();
            if query.is_some() {
                return query;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("the reset neither waits for the promotion's lock nor ends");
    let Some(waiting) = waiting else {
        panic!(
            "the reset ended before the promotion committed: {:?}",
            pending.await
        )
    };
    assert!(
        waiting.starts_with("select id, username, is_admin from users")
            && waiting.ends_with("for update"),
        "{waiting}"
    );
    assert!(!pending.is_finished());
    promotion.commit().await.unwrap();

    assert_eq!(pending.await.unwrap(), refused("admin_cannot_be_reset"));
    assert_eq!(credentials(&pool, "ann").await, before);
}
