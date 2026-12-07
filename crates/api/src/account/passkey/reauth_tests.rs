//! Step-up: the session keeps its row and gets a new token, a kept session keeps a persistent cookie, only the
//! passkeys the options listed count, and the password steps up only an account without passkeys, on any site.

use reqwest::Method;
use serde_json::{Value, json};
use sqlx::PgPool;

use super::harness::{Answer, ORIGIN, PASSWORD, Site, account};
use super::soft::{Authenticator, Key};
use super::stored::to_b64url;

type SessionRow = (
    i64,
    chrono::DateTime<chrono::Utc>,
    chrono::DateTime<chrono::Utc>,
    bool,
    Option<String>,
);

async fn session_row(pool: &PgPool, token: &str) -> Option<SessionRow> {
    sqlx::query_as("select id, created_at, expires_at, turnstile_passed, reauth_method from sessions where token_hash = $1")
        .bind(crate::account::token_hash(token))
        .fetch_optional(pool)
        .await
        .unwrap()
}

async fn get(site: &Site, path: &str, session: &str) -> Answer {
    site.send(Method::GET, path, &format!("session={session}"), None)
        .await
}

/// A step-up challenge for the session and `a`'s assertion of it, edited by `edit`.
async fn step_up(
    site: &Site,
    session: &str,
    a: &mut Authenticator,
    edit: impl FnOnce(&mut Value),
) -> Answer {
    let options = site.post("/me/reauth/options", session, None).await;
    assert_eq!(options.status, 200, "{options:?}");
    let mut credential = a.assert(&options.body["options"]);
    edit(&mut credential);
    site.post(
        "/me/reauth",
        session,
        Some(json!({ "challenge_id": options.body["challenge_id"], "credential": credential })),
    )
    .await
}

/// An assertion of the right shape, for routes that refuse before reading it.
fn fake() -> Value {
    json!({ "id": "AA", "type": "public-key", "response": { "clientDataJSON": "AA", "authenticatorData": "AA", "signature": "AA" } })
}

#[sqlx::test(migrations = "../core/migrations")]
#[ignore = "requires PostgreSQL with pgvector"]
async fn a_passkey_step_up_gives_the_same_session_a_new_token(pool: PgPool) {
    let site = Site::new(pool.clone()).await;
    let (_, session) = account(&pool, "ann", false, true).await;
    let mut a = Authenticator::new(Key::ml_dsa(super::cose::ML_DSA_87, 1), ORIGIN);
    assert_eq!(site.enrol(&session, &mut a, None).await.status, 201);
    sqlx::query("update sessions set turnstile_passed = true, expires_at = created_at + interval '12 hours'").execute(&pool).await.unwrap();
    let before = session_row(&pool, &session).await.unwrap();
    assert_eq!(
        before.4, None,
        "the first passkey ended the password step-up"
    );
    let status = get(&site, "/me/reauth", &session).await;
    assert_eq!(
        status.body,
        json!({ "method": "passkey", "has_passkeys": true, "passkeys_available": true, "fresh": false, "fresh_until": null })
    );

    let stepped = step_up(&site, &session, &mut a, |_| {}).await;
    assert_eq!(
        (
            stepped.status,
            &stepped.body["method"],
            &stepped.body["fresh"]
        ),
        (200, &json!("passkey"), &json!(true))
    );
    let (token, attributes) = stepped.cookie("session").unwrap();
    assert!(
        !attributes.contains("Max-Age"),
        "a 12-hour session stays a browser-session cookie: {attributes}"
    );
    assert_eq!(session_row(&pool, &session).await, None);
    let after = session_row(&pool, &token).await.unwrap();
    assert_eq!(
        (after.0, after.1, after.2, after.3),
        (before.0, before.1, before.2, true)
    );
    assert_eq!(after.4.as_deref(), Some("passkey"));
    assert_eq!(get(&site, "/me", &session).await.status, 401);
    let status = get(&site, "/me/reauth", &token).await;
    assert_eq!(
        (
            status.body["fresh"].as_bool(),
            status.body["fresh_until"].is_string()
        ),
        (Some(true), true)
    );

    // the handle may be left out, but not swapped for another
    let absent = step_up(&site, &token, &mut a, |c| {
        c["response"]["userHandle"] = Value::Null
    })
    .await;
    assert_eq!(absent.status, 200);
    let token = absent.session();
    assert_eq!(
        step_up(&site, &token, &mut a, |c| c["response"]["userHandle"] =
            json!(to_b64url(&[3; 16])))
        .await
        .code(),
        (401, "bad_credentials")
    );
}

#[sqlx::test(migrations = "../core/migrations")]
#[ignore = "requires PostgreSQL with pgvector"]
async fn a_kept_session_keeps_a_persistent_cookie(pool: PgPool) {
    let site = Site::new(pool.clone()).await;
    let (_, ann) = account(&pool, "ann", false, true).await;
    let (_, bob) = account(&pool, "bob", false, false).await;
    let mut a = Authenticator::new(Key::es384(4), ORIGIN);
    assert_eq!(site.enrol(&ann, &mut a, None).await.status, 201);
    // both kept for 30 days, with 10 hours left: less than a 12-hour session's whole life
    sqlx::query("update sessions set created_at = now() - interval '29 days 14 hours', expires_at = now() + interval '10 hours'").execute(&pool).await.unwrap();
    let by_passkey = step_up(&site, &ann, &mut a, |_| {}).await;
    let by_password = site
        .post(
            "/me/reauth/password",
            &bob,
            Some(json!({ "password": PASSWORD })),
        )
        .await;
    for answer in [by_passkey, by_password] {
        assert_eq!(answer.status, 200, "{answer:?}");
        let attributes = answer.cookie("session").unwrap().1;
        let max_age: i64 = attributes
            .split("; ")
            .find_map(|a| a.strip_prefix("Max-Age="))
            .unwrap()
            .parse()
            .unwrap();
        assert!((35_990..=36_000).contains(&max_age), "{attributes}");
    }
}

#[sqlx::test(migrations = "../core/migrations")]
#[ignore = "requires PostgreSQL with pgvector"]
async fn only_the_passkeys_the_options_listed_step_up(pool: PgPool) {
    let site = Site::new(pool.clone()).await;
    let (_, ann) = account(&pool, "ann", false, true).await;
    let (_, bob) = account(&pool, "bob", false, true).await;
    let (mut a, mut later, mut b) = (
        Authenticator::new(Key::es384(4), ORIGIN),
        Authenticator::new(Key::rs256(3072), ORIGIN),
        Authenticator::new(Key::es384(5), ORIGIN),
    );
    assert_eq!(site.enrol(&ann, &mut a, None).await.status, 201);
    assert_eq!(site.enrol(&bob, &mut b, None).await.status, 201);
    let options = site.post("/me/reauth/options", &ann, None).await;
    let listed: Vec<&str> = options.body["options"]["allowCredentials"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["id"].as_str().unwrap())
        .collect();
    assert_eq!(listed, [to_b64url(&a.credential_id)]);
    // a passkey of the account added after the options, and another account's passkey
    let ann_session = site.reauth(&ann, &mut a).await.session();
    let options = site.post("/me/reauth/options", &ann_session, None).await;
    assert_eq!(site.enrol(&ann_session, &mut later, None).await.status, 201);
    for (who, other) in [(&mut later, "added later"), (&mut b, "another account's")] {
        who.user_handle = a.user_handle.clone();
        let credential = who.assert(&options.body["options"]);
        let refused = site.post("/me/reauth", &ann_session, Some(json!({ "challenge_id": options.body["challenge_id"], "credential": credential }))).await;
        assert_eq!(refused.code(), (401, "bad_credentials"), "{other}");
    }
    // a step-up challenge is the session's own: another session of the account cannot answer it
    let (_, other) = account(&pool, "other", false, false).await;
    let options = site.post("/me/reauth/options", &ann_session, None).await;
    let credential = a.assert(&options.body["options"]);
    let foreign = site
        .post(
            "/me/reauth",
            &other,
            Some(json!({ "challenge_id": options.body["challenge_id"], "credential": credential })),
        )
        .await;
    assert_eq!(foreign.code(), (401, "bad_credentials"));
    assert_eq!(
        site.post("/me/reauth/options", &other, None).await.code(),
        (400, "no_passkeys")
    );
}

#[sqlx::test(migrations = "../core/migrations")]
#[ignore = "requires PostgreSQL with pgvector"]
async fn the_password_steps_up_only_an_account_without_passkeys(pool: PgPool) {
    let site = Site::new(pool.clone()).await;
    let (_, ann) = account(&pool, "ann", false, true).await;
    let mut a = Authenticator::new(Key::es384(4), ORIGIN);
    assert_eq!(site.enrol(&ann, &mut a, None).await.status, 201);
    assert_eq!(
        site.post(
            "/me/reauth/password",
            &ann,
            Some(json!({ "password": PASSWORD }))
        )
        .await
        .code(),
        (403, "passkey_reauth_required")
    );

    // the same database behind a site on an IP address, which offers no passkeys
    let ip = Site::without_passkeys(pool.clone()).await;
    let registration = ip.send(Method::GET, "/auth/registration", "", None).await;
    assert_eq!(registration.body["passkeys"], false);
    let status = get(&ip, "/me/reauth", &ann).await;
    assert_eq!(
        status.body,
        json!({ "method": "unavailable", "has_passkeys": true, "passkeys_available": false, "fresh": false, "fresh_until": null })
    );
    assert_eq!(
        ip.post(
            "/me/reauth/password",
            &ann,
            Some(json!({ "password": PASSWORD }))
        )
        .await
        .code(),
        (403, "passkey_reauth_required")
    );
    let cookie = format!("session={ann}");
    for (method, path, body) in [
        (Method::POST, "/auth/passkey/options", None),
        (
            Method::POST,
            "/auth/passkey/login",
            Some(json!({ "challenge_id": "x", "credential": fake() })),
        ),
        (Method::POST, "/me/reauth/options", None),
        (
            Method::POST,
            "/me/reauth",
            Some(json!({ "challenge_id": "x", "credential": fake() })),
        ),
        (Method::GET, "/me/passkeys", None),
        (Method::POST, "/me/passkeys/options", Some(json!({}))),
        (
            Method::PATCH,
            "/me/passkeys/AAAA",
            Some(json!({ "name": "n" })),
        ),
        (Method::DELETE, "/me/passkeys/AAAA", None),
    ] {
        assert_eq!(
            ip.send(method.clone(), path, &cookie, body.as_ref())
                .await
                .code(),
            (503, "passkeys_unavailable"),
            "{method} {path}"
        );
    }

    // the recovery: an admin's reset removes the passkeys, and the new password steps up
    let (_, boss) = account(&pool, "boss", true, true).await;
    let reset = ip
        .send(
            Method::POST,
            "/api/admin/users/reset-password",
            &format!("session={boss}"),
            Some(&json!({ "username": "ann" })),
        )
        .await;
    assert_eq!(reset.status, 200, "{reset:?}");
    let login = ip
        .send(
            Method::POST,
            "/auth/login",
            "",
            Some(&json!({ "login": "ann", "password": reset.body["password"] })),
        )
        .await;
    let session = login.session();
    assert_eq!(
        get(&ip, "/me/reauth", &session).await.body["method"],
        "password"
    );
    assert_eq!(
        ip.post(
            "/me/reauth/password",
            &session,
            Some(json!({ "password": "wrong" }))
        )
        .await
        .code(),
        (403, "wrong_password")
    );
    let stepped = ip
        .post(
            "/me/reauth/password",
            &session,
            Some(json!({ "password": reset.body["password"] })),
        )
        .await;
    assert_eq!(
        (
            stepped.status,
            &stepped.body["method"],
            &stepped.body["fresh"]
        ),
        (200, &json!("password"), &json!(true))
    );
}
