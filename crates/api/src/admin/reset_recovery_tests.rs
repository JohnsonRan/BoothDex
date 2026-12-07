//! The ways back in when the primary admin forgets the password (`docs/DEPLOY.md`, "Operations"): each leaves the old
//! password and every old session refused, and opens the account only through the reset's new password.

use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, header};
use axum::response::IntoResponse;
use serde_json::{Value, json};
use sqlx::PgPool;

use super::reset_tests::{OLD, accounts, admins, answer, cookie, refused, reset, reset_as, start};
use crate::AppState;
use crate::limit::ClientIp;
use crate::v1::account as v1;

/// The statements `docs/DEPLOY.md` gives to open and close registration, as `/admin` saves the switch.
const OPEN: &str = "insert into app_settings (key, value) values ('registration', jsonb_build_object('open', true)) on conflict (key) do update set value = excluded.value, updated_at = now()";
const CLOSE: &str = "insert into app_settings (key, value) values ('registration', jsonb_build_object('open', false)) on conflict (key) do update set value = excluded.value, updated_at = now()";

const IP: ClientIp = ClientIp(std::net::IpAddr::V4(std::net::Ipv4Addr::new(
    198, 51, 100, 9,
)));

async fn login(state: &Arc<AppState>, name: &str, password: &str) -> (u16, Value) {
    let form = serde_json::from_value(json!({ "login": name, "password": password })).unwrap();
    answer(v1::login(State(state.clone()), IP, HeaderMap::new(), Json(form)).await).await
}

async fn me(state: &Arc<AppState>, session: HeaderMap) -> u16 {
    v1::me(State(state.clone()), session)
        .await
        .into_response()
        .status()
        .as_u16()
}

/// The old password and the old session are refused; the reset's password signs in.
async fn only_the_new_password_opens(state: &Arc<AppState>, name: &str, new: &str) {
    assert_eq!(login(state, name, OLD).await.1["code"], "bad_credentials");
    assert_eq!(me(state, cookie(&format!("tok-{name}"))).await, 401);
    assert_eq!(login(state, name, new).await.0, 200);
}

#[sqlx::test(migrations = "../core/migrations")]
#[ignore = "requires PostgreSQL with pgvector"]
async fn another_admin_listed_first_resets_the_primary_admin(pool: PgPool) {
    accounts(&pool, &["boss", "deputy"]).await;
    let (state, _) = start(&pool, Some("deputy, boss")).await;
    let (status, body) = reset(&state, "deputy", "boss").await;
    assert_eq!(status, 200);
    only_the_new_password_opens(&state, "boss", body["password"].as_str().unwrap()).await;

    // the order restored: boss is primary again
    let (state, lines) = start(&pool, Some("boss, deputy")).await;
    assert!(lines.is_empty(), "{lines:?}");
    assert_eq!(
        reset(&state, "deputy", "boss").await,
        refused("admin_cannot_be_reset")
    );
}

#[sqlx::test(migrations = "../core/migrations")]
#[ignore = "requires PostgreSQL with pgvector"]
async fn a_sole_admin_is_reset_through_a_temporary_account(pool: PgPool) {
    let deploy = include_str!("../../../../docs/DEPLOY.md");
    assert!(
        deploy.contains(OPEN) && deploy.contains(CLOSE),
        "docs/DEPLOY.md gives other statements"
    );
    accounts(&pool, &["boss"]).await;
    let (state, _) = start(&pool, Some("boss")).await;
    sqlx::raw_sql(CLOSE).execute(&pool).await.unwrap();
    let register = |state: Arc<AppState>| async move {
        let form = serde_json::from_value(json!({ "display_name": "Rescue", "username": "rescue", "email": "rescue@example.test", "password": "rescue-password-1" })).unwrap();
        v1::register(State(state), IP, HeaderMap::new(), Json(form))
            .await
            .into_response()
    };
    assert_eq!(
        answer(register(state.clone()).await).await.1["code"],
        "registration_closed"
    );

    sqlx::raw_sql(OPEN).execute(&pool).await.unwrap();
    let registered = register(state.clone()).await;
    assert_eq!(registered.status().as_u16(), 201);
    let set_cookie = registered.headers()[header::SET_COOKIE].to_str().unwrap();
    let token = set_cookie
        .split(';')
        .next()
        .unwrap()
        .strip_prefix("session=")
        .unwrap()
        .to_owned();
    sqlx::raw_sql(CLOSE).execute(&pool).await.unwrap();
    assert!(!crate::account::registration_open(&pool).await.unwrap());

    let (state, lines) = start(&pool, Some("rescue, boss")).await;
    assert_eq!(
        lines,
        [
            "info: ADMIN_USERNAMES changing rescue to admin",
            "info: ADMIN_USERNAMES made rescue an admin"
        ]
    );
    // a console write needs a step-up (H4); the temporary account has no passkey, so its password gives one
    assert_eq!(
        reset_as(&state, cookie(&token), "boss").await,
        refused("reauth_required")
    );
    let form = serde_json::from_value(json!({ "password": "rescue-password-1" })).unwrap();
    let stepped = crate::account::passkey::reauth::password(
        State(state.clone()),
        IP,
        cookie(&token),
        Json(form),
    )
    .await
    .into_response();
    assert_eq!(stepped.status().as_u16(), 200);
    let set_cookie = stepped.headers()[header::SET_COOKIE].to_str().unwrap();
    let token = set_cookie
        .split(';')
        .next()
        .unwrap()
        .strip_prefix("session=")
        .unwrap()
        .to_owned();
    let (status, body) = reset_as(&state, cookie(&token), "boss").await;
    assert_eq!(status, 200);
    only_the_new_password_opens(&state, "boss", body["password"].as_str().unwrap()).await;

    // the list restored; the temporary account, a member again, deletes itself
    let (state, lines) = start(&pool, Some("boss")).await;
    assert_eq!(
        lines,
        [
            "info: ADMIN_USERNAMES removing admin from rescue",
            "info: ADMIN_USERNAMES removed admin from rescue"
        ]
    );
    let form = serde_json::from_value(json!({ "password": "rescue-password-1" })).unwrap();
    assert_eq!(
        answer(v1::delete_me(State(state.clone()), IP, cookie(&token), Json(form)).await)
            .await
            .0,
        204
    );
    assert_eq!(admins(&pool).await, ["boss"]);
    assert_eq!(
        sqlx::query_scalar::<_, i64>("select count(*) from users")
            .fetch_one(&pool)
            .await
            .unwrap(),
        1
    );
}
