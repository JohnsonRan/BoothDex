//! Who may add, rename and remove a passkey: the password only until the first passkey, which ends every password
//! step-up of the account; then a passkey step-up. The cap, duplicate credentials, labels, ids and other accounts'
//! passkeys.

use reqwest::Method;
use serde_json::json;
use sqlx::PgPool;

use super::harness::{Answer, ORIGIN, PASSWORD, Site, account};
use super::soft::{Authenticator, Key};
use super::stored::{MAX_CREDENTIAL_ID, StoredPasskey, to_b64url};

async fn rename(site: &Site, session: &str, path: &str, name: &str) -> Answer {
    site.send(
        Method::PATCH,
        path,
        &format!("session={session}"),
        Some(&json!({ "name": name })),
    )
    .await
}

fn es384() -> Authenticator {
    Authenticator::new(Key::es384(4), ORIGIN)
}

/// Adds `n` passkeys to `user` straight in the database, each a fresh ES384 credential.
async fn stored(pool: &PgPool, user: i64, n: usize) {
    for _ in 0..n {
        let a = es384();
        let passkey = StoredPasskey {
            public_key_cose: to_b64url(&a.key.cose()),
            aaguid: to_b64url(&[0; 16]),
            counter: 0,
            transports: vec![],
            backup_eligible: true,
            backup_state: true,
        };
        sqlx::query("insert into user_passkeys (user_id, credential_id, algorithm, passkey, name) values ($1, $2, -35, $3, 'Key')")
            .bind(user)
            .bind(&a.credential_id)
            .bind(passkey.json())
            .execute(pool)
            .await
            .unwrap();
    }
}

async fn count(pool: &PgPool, user: i64) -> i64 {
    sqlx::query_scalar("select count(*) from user_passkeys where user_id = $1")
        .bind(user)
        .fetch_one(pool)
        .await
        .unwrap()
}

/// A session of `user` that stepped up with a passkey a moment ago.
async fn passkey_fresh(pool: &PgPool, user: i64, token: &str) {
    sqlx::query("insert into sessions (token_hash, user_id, expires_at, reauth_at, reauth_method) values ($1, $2, now() + interval '1 day', now(), 'passkey')")
        .bind(crate::account::token_hash(token))
        .bind(user)
        .execute(pool)
        .await
        .unwrap();
}

#[sqlx::test(migrations = "../core/migrations")]
#[ignore = "requires PostgreSQL with pgvector"]
async fn the_first_passkey_takes_the_password_and_ends_password_step_ups(pool: PgPool) {
    let site = Site::new(pool.clone()).await;
    let (_, stale) = account(&pool, "boss", true, false).await;
    assert_eq!(
        site.post("/me/passkeys/options", &stale, Some(json!({})))
            .await
            .code(),
        (403, "reauth_required")
    );
    assert_eq!(
        site.post(
            "/me/passkeys/options",
            &stale,
            Some(json!({ "password": "wrong" }))
        )
        .await
        .code(),
        (403, "wrong_password")
    );
    assert_eq!(
        site.post(
            "/me/passkeys/options",
            &stale,
            Some(json!({ "password": PASSWORD }))
        )
        .await
        .status,
        200
    );
    // another session of the account, stepped up by password: it may add the first passkey and write as an admin
    let user: i64 = sqlx::query_scalar("select id from users where username = 'boss'")
        .fetch_one(&pool)
        .await
        .unwrap();
    sqlx::query("insert into sessions (token_hash, user_id, expires_at, reauth_at, reauth_method) values ($1, $2, now() + interval '1 day', now(), 'password')")
        .bind(crate::account::token_hash("tok-fresh"))
        .bind(user)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        site.send(Method::POST, "/api/admin/reload", "session=tok-fresh", None)
            .await
            .status,
        200
    );
    let mut first = es384();
    assert_eq!(site.enrol("tok-fresh", &mut first, None).await.status, 201);

    // the first passkey ended that step-up: no admin write, no second passkey by password
    assert_eq!(
        site.send(Method::POST, "/api/admin/reload", "session=tok-fresh", None)
            .await
            .code(),
        (403, "reauth_required")
    );
    assert_eq!(
        site.post(
            "/me/passkeys/options",
            "tok-fresh",
            Some(json!({ "password": PASSWORD }))
        )
        .await
        .code(),
        (403, "passkey_reauth_required")
    );
    assert_eq!(
        site.post("/me/passkeys/options", "tok-fresh", Some(json!({})))
            .await
            .code(),
        (403, "reauth_required")
    );
    let reauth = site.reauth("tok-fresh", &mut first).await;
    assert_eq!(reauth.status, 200, "{reauth:?}");
    let session = reauth.session();
    assert_eq!(site.enrol(&session, &mut es384(), None).await.status, 201);
    assert_eq!(
        site.send(
            Method::POST,
            "/api/admin/reload",
            &format!("session={session}"),
            None
        )
        .await
        .status,
        200
    );
    assert_eq!(count(&pool, user).await, 2);
}

#[sqlx::test(migrations = "../core/migrations")]
#[ignore = "requires PostgreSQL with pgvector"]
async fn two_first_passkeys_at_once_leave_one(pool: PgPool) {
    let site = Site::new(pool.clone()).await;
    let (user, session) = account(&pool, "ann", false, false).await;
    let (mut a, mut b) = (es384(), es384());
    let first = site
        .post(
            "/me/passkeys/options",
            &session,
            Some(json!({ "password": PASSWORD })),
        )
        .await;
    let second = site
        .post(
            "/me/passkeys/options",
            &session,
            Some(json!({ "password": PASSWORD })),
        )
        .await;
    let (x, y) = tokio::join!(
        site.finish_enrol(
            &session,
            &first.body["challenge_id"],
            a.register(&first.body["options"])
        ),
        site.finish_enrol(
            &session,
            &second.body["challenge_id"],
            b.register(&second.body["options"])
        ),
    );
    let mut codes = [x.code(), y.code()];
    codes.sort();
    assert_eq!(codes, [(201, ""), (403, "passkey_reauth_required")]);
    assert_eq!(count(&pool, user).await, 1);
}

#[sqlx::test(migrations = "../core/migrations")]
#[ignore = "requires PostgreSQL with pgvector"]
async fn an_account_keeps_at_most_20_passkeys(pool: PgPool) {
    let site = Site::new(pool.clone()).await;
    let user: i64 = account(&pool, "ann", false, false).await.0;
    passkey_fresh(&pool, user, "tok-key").await;
    stored(&pool, user, 19).await;
    let (mut a, mut b) = (es384(), es384());
    let first = site
        .post("/me/passkeys/options", "tok-key", Some(json!({})))
        .await;
    let second = site
        .post("/me/passkeys/options", "tok-key", Some(json!({})))
        .await;
    let (x, y) = tokio::join!(
        site.finish_enrol(
            "tok-key",
            &first.body["challenge_id"],
            a.register(&first.body["options"])
        ),
        site.finish_enrol(
            "tok-key",
            &second.body["challenge_id"],
            b.register(&second.body["options"])
        ),
    );
    let mut codes = [x.code(), y.code()];
    codes.sort();
    assert_eq!(codes, [(201, ""), (409, "passkey_limit_reached")]);
    assert_eq!(count(&pool, user).await, 20);
    assert_eq!(
        site.post("/me/passkeys/options", "tok-key", Some(json!({})))
            .await
            .code(),
        (409, "passkey_limit_reached")
    );
}

#[sqlx::test(migrations = "../core/migrations")]
#[ignore = "requires PostgreSQL with pgvector"]
async fn labels_ids_and_other_accounts_passkeys(pool: PgPool) {
    let site = Site::new(pool.clone()).await;
    let (ann, ann_session) = account(&pool, "ann", false, true).await;
    let (_, bob_session) = account(&pool, "bob", false, true).await;
    let mut a = es384();
    for name in ["", "   ", "a\0b", &"x".repeat(65)] {
        let options = site
            .post("/me/passkeys/options", &ann_session, Some(json!({})))
            .await;
        let body = json!({ "challenge_id": options.body["challenge_id"], "name": name, "credential": a.register(&options.body["options"]) });
        assert_eq!(
            site.post("/me/passkeys", &ann_session, Some(body))
                .await
                .code(),
            (400, "bad_passkey_name"),
            "{name:?}"
        );
    }
    let added = site.enrol(&ann_session, &mut a, None).await;
    assert_eq!(
        (added.status, added.body["name"].as_str()),
        (201, Some("Laptop"))
    );
    let id = to_b64url(&a.credential_id);
    // the same credential on another account
    let mut copy = Authenticator {
        key: Key::es384(4),
        credential_id: a.credential_id.clone(),
        ..es384()
    };
    assert_eq!(
        site.enrol(&bob_session, &mut copy, None).await.code(),
        (409, "passkey_exists")
    );

    let path = format!("/me/passkeys/{id}");
    for name in ["", "   ", "a\0b", &"x".repeat(65)] {
        assert_eq!(
            rename(&site, &ann_session, &path, name).await.code(),
            (400, "bad_passkey_name"),
            "{name:?}"
        );
    }
    for name in ["4111 1111 1111 1111", "sk-abcdefghijklmnop"] {
        let renamed = rename(&site, &ann_session, &path, name).await;
        assert_eq!(
            (renamed.status, renamed.body["name"].as_str()),
            (200, Some(name)),
            "{name}"
        );
    }
    let renamed = rename(&site, &ann_session, &path, "  Phone  ").await;
    assert_eq!(
        (renamed.status, renamed.body["name"].as_str()),
        (200, Some("Phone"))
    );
    assert_eq!(
        rename(&site, &bob_session, &path, "Mine").await.code(),
        (404, "unknown_passkey")
    );
    assert_eq!(
        site.send(
            Method::DELETE,
            &path,
            &format!("session={bob_session}"),
            None
        )
        .await
        .code(),
        (404, "unknown_passkey")
    );
    let long = to_b64url(&[7; MAX_CREDENTIAL_ID + 1]);
    for bad in [
        "AQI=",
        "%2B%2F8",
        "A",
        long.as_str(),
        to_b64url(&[7; 32]).as_str(),
    ] {
        let path = format!("/me/passkeys/{bad}");
        assert_eq!(
            rename(&site, &ann_session, &path, "x").await.code(),
            (404, "unknown_passkey"),
            "{bad}"
        );
    }

    // the longest id lists as it was written, whatever PostgreSQL's base64 does with long values
    let longest = Authenticator {
        credential_id: vec![0xfb; MAX_CREDENTIAL_ID],
        ..es384()
    };
    sqlx::query("insert into user_passkeys (user_id, credential_id, algorithm, passkey, name) select user_id, $2, algorithm, passkey, 'Long' from user_passkeys where credential_id = $1")
        .bind(&a.credential_id)
        .bind(&longest.credential_id)
        .execute(&pool)
        .await
        .unwrap();
    let list = site
        .send(
            Method::GET,
            "/me/passkeys",
            &format!("session={ann_session}"),
            None,
        )
        .await;
    let ids: Vec<&str> = list.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, [to_b64url(&longest.credential_id), id.clone()]);
    assert_eq!(list.body["rp_id"], "localhost");
    let handle: Vec<u8> =
        sqlx::query_scalar("select uuid_send(webauthn_id) from users where id = $1")
            .bind(ann)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(list.body["user_id"], to_b64url(&handle));

    // a member removes a passkey without a step-up
    assert_eq!(
        site.send(
            Method::DELETE,
            &path,
            &format!("session={ann_session}"),
            None
        )
        .await
        .status,
        204
    );
    assert_eq!(count(&pool, ann).await, 1);
}

#[sqlx::test(migrations = "../core/migrations")]
#[ignore = "requires PostgreSQL with pgvector"]
async fn an_admin_removes_a_passkey_only_after_a_passkey_step_up(pool: PgPool) {
    let site = Site::new(pool.clone()).await;
    let (boss, session) = account(&pool, "boss", true, true).await;
    let mut a = es384();
    assert_eq!(site.enrol(&session, &mut a, None).await.status, 201);
    let path = format!("/me/passkeys/{}", to_b64url(&a.credential_id));
    assert_eq!(
        site.send(Method::DELETE, &path, &format!("session={session}"), None)
            .await
            .code(),
        (403, "reauth_required")
    );
    let session = site.reauth(&session, &mut a).await.session();
    assert_eq!(
        site.send(Method::DELETE, &path, &format!("session={session}"), None)
            .await
            .status,
        204
    );
    assert_eq!(count(&pool, boss).await, 0);
}

#[sqlx::test(migrations = "../core/migrations")]
#[ignore = "requires PostgreSQL with pgvector"]
async fn admin_recovery_revokes_passkeys_and_disabling_keeps_them(pool: PgPool) {
    let site = Site::new(pool.clone()).await;
    let (_, boss) = account(&pool, "boss", true, true).await;
    let (ann, ann_session) = account(&pool, "ann", false, true).await;
    let mut a = es384();
    assert_eq!(site.enrol(&ann_session, &mut a, None).await.status, 201);
    let boss = format!("session={boss}");

    let disabled = site
        .send(
            Method::PATCH,
            &format!("/api/admin/users/{ann}"),
            &boss,
            Some(&json!({ "disabled": true })),
        )
        .await;
    assert_eq!(disabled.status, 200, "{disabled:?}");
    let sessions: i64 = sqlx::query_scalar("select count(*) from sessions where user_id = $1")
        .bind(ann)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(
        (sessions, count(&pool, ann).await),
        (0, 1),
        "disabling signs out and keeps the passkey"
    );
    assert_eq!(site.login(&mut a).await.code(), (403, "account_disabled"));
    site.send(
        Method::PATCH,
        &format!("/api/admin/users/{ann}"),
        &boss,
        Some(&json!({ "disabled": false })),
    )
    .await;
    let signed_in = site.login(&mut a).await;
    assert_eq!(signed_in.status, 200);

    let reset = site
        .send(
            Method::POST,
            "/api/admin/users/reset-password",
            &boss,
            Some(&json!({ "username": "ann" })),
        )
        .await;
    assert_eq!(
        (
            reset.status,
            reset.body["passkeys_revoked"].as_u64(),
            reset.body["sessions_revoked"].as_u64()
        ),
        (200, Some(1), Some(1))
    );
    assert_eq!(count(&pool, ann).await, 0);
    assert_eq!(site.login(&mut a).await.code(), (401, "bad_credentials"));
    assert_eq!(
        site.send(
            Method::GET,
            "/me",
            &format!("session={}", signed_in.session()),
            None
        )
        .await
        .status,
        401
    );
}
