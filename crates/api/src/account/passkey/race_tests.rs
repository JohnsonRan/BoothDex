//! Requests that race: two step-ups of one session, a sign-out against a step-up, an enrolment or a removal, a
//! recovery against a ceremony in flight, and a flood of signed-out traffic against signed-in step-ups.

use std::future::Future;
use std::time::Duration;

use reqwest::Method;
use serde_json::json;
use sqlx::PgPool;

use super::harness::{Answer, ORIGIN, Site, account};
use super::soft::{Authenticator, Key};
use super::store::{Binding, State};
use super::stored::to_b64url;

fn es384() -> Authenticator {
    Authenticator::new(Key::es384(4), ORIGIN)
}

async fn session_id(pool: &PgPool, token: &str) -> i64 {
    sqlx::query_scalar("select id from sessions where token_hash = $1")
        .bind(crate::account::token_hash(token))
        .fetch_one(pool)
        .await
        .unwrap()
}

/// Runs `request` while a sign-out of the session `token` holds its row, and commits the sign-out 300 ms later.
async fn while_signing_out(
    pool: &PgPool,
    token: &str,
    request: impl Future<Output = Answer>,
) -> Answer {
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("delete from sessions where token_hash = $1")
        .bind(crate::account::token_hash(token))
        .execute(&mut *tx)
        .await
        .unwrap();
    let commit = async {
        tokio::time::sleep(Duration::from_millis(300)).await;
        tx.commit().await.unwrap();
    };
    tokio::join!(request, commit).0
}

/// An account with a passkey `a`, and a session that stepped up with it.
async fn enrolled(
    site: &Site,
    pool: &PgPool,
    name: &str,
    admin: bool,
    a: &mut Authenticator,
) -> String {
    let (_, session) = account(pool, name, admin, true).await;
    assert_eq!(site.enrol(&session, a, None).await.status, 201);
    site.reauth(&session, a).await.session()
}

#[sqlx::test(migrations = "../core/migrations")]
#[ignore = "requires PostgreSQL with pgvector"]
async fn two_step_ups_of_one_session_leave_one(pool: PgPool) {
    let site = Site::new(pool.clone()).await;
    let mut a = es384();
    let session = enrolled(&site, &pool, "ann", false, &mut a).await;
    let first = site.post("/me/reauth/options", &session, None).await;
    let second = site.post("/me/reauth/options", &session, None).await;
    let finish = |o: &Answer, credential| json!({ "challenge_id": o.body["challenge_id"], "credential": credential });
    let (x, y) = (
        finish(&first, a.assert(&first.body["options"])),
        finish(&second, a.assert(&second.body["options"])),
    );
    let (x, y) = tokio::join!(
        site.post("/me/reauth", &session, Some(x)),
        site.post("/me/reauth", &session, Some(y))
    );
    let mut statuses = [x.status, y.status];
    statuses.sort();
    assert_eq!(statuses, [200, 401]);
    let sessions: i64 = sqlx::query_scalar("select count(*) from sessions")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(sessions, 1);
}

#[sqlx::test(migrations = "../core/migrations")]
#[ignore = "requires PostgreSQL with pgvector"]
async fn a_sign_out_by_the_original_id_reaches_a_rotated_session(pool: PgPool) {
    let site = Site::new(pool.clone()).await;
    let (_, boss) = account(&pool, "boss", true, true).await;
    let (ann, first) = account(&pool, "ann", false, true).await;
    let mut a = es384();
    assert_eq!(site.enrol(&first, &mut a, None).await.status, 201);
    let other = site.login(&mut a).await.session();
    for revoke in ["settings", "admin"] {
        let (_, token) = account_session(&pool, ann).await;
        let id = session_id(&pool, &token).await;
        let rotated = site.reauth(&token, &mut a).await.session();
        assert_eq!(session_id(&pool, &rotated).await, id);
        let answer = match revoke {
            "settings" => {
                site.send(
                    Method::DELETE,
                    &format!("/me/sessions/{id}"),
                    &format!("session={other}"),
                    None,
                )
                .await
            }
            _ => {
                site.send(
                    Method::DELETE,
                    &format!("/api/admin/users/{ann}/sessions/{id}"),
                    &format!("session={boss}"),
                    None,
                )
                .await
            }
        };
        assert!(answer.status < 300, "{revoke}: {answer:?}");
        assert_eq!(
            site.send(Method::GET, "/me", &format!("session={rotated}"), None)
                .await
                .status,
            401,
            "{revoke}"
        );
    }
}

/// Another session of `user`, a day long.
async fn account_session(pool: &PgPool, user: i64) -> (i64, String) {
    let token = format!("tok-{}", uuid_like());
    sqlx::query("insert into sessions (token_hash, user_id, expires_at) values ($1, $2, now() + interval '1 day')")
        .bind(crate::account::token_hash(&token))
        .bind(user)
        .execute(pool)
        .await
        .unwrap();
    (user, token)
}

fn uuid_like() -> String {
    let mut raw = [0u8; 12];
    getrandom::fill(&mut raw).unwrap();
    to_b64url(&raw)
}

#[sqlx::test(migrations = "../core/migrations")]
#[ignore = "requires PostgreSQL with pgvector"]
async fn a_sign_out_holding_the_session_wins_over_what_depends_on_it(pool: PgPool) {
    let site = Site::new(pool.clone()).await;
    let mut a = es384();
    let session = enrolled(&site, &pool, "boss", true, &mut a).await;
    let user: i64 = sqlx::query_scalar("select id from users where username = 'boss'")
        .fetch_one(&pool)
        .await
        .unwrap();
    let passkeys =
        || sqlx::query_scalar::<_, i64>("select count(*) from user_passkeys").fetch_one(&pool);

    // a step-up
    let options = site.post("/me/reauth/options", &session, None).await;
    let body = json!({ "challenge_id": options.body["challenge_id"], "credential": a.assert(&options.body["options"]) });
    let answer = while_signing_out(
        &pool,
        &session,
        site.post("/me/reauth", &session, Some(body)),
    )
    .await;
    assert_eq!(answer.code(), (401, "sign_in_required"));

    // an enrolment
    let (_, session) = account_session(&pool, user).await;
    let session = site.reauth(&session, &mut a).await.session();
    let options = site
        .post("/me/passkeys/options", &session, Some(json!({})))
        .await;
    let mut b = es384();
    let enrol = site.finish_enrol(
        &session,
        &options.body["challenge_id"],
        b.register(&options.body["options"]),
    );
    assert_eq!(
        while_signing_out(&pool, &session, enrol).await.code(),
        (401, "sign_in_required")
    );
    assert_eq!(passkeys().await.unwrap(), 1);

    // an admin's removal of a passkey
    let (_, session) = account_session(&pool, user).await;
    let session = site.reauth(&session, &mut a).await.session();
    let path = format!("/me/passkeys/{}", to_b64url(&a.credential_id));
    let cookie = format!("session={session}");
    let remove = site.send(Method::DELETE, &path, &cookie, None);
    assert_eq!(
        while_signing_out(&pool, &session, remove).await.code(),
        (401, "sign_in_required")
    );
    assert_eq!(passkeys().await.unwrap(), 1);

    // the other way round: what finished first stays, and the sign-out still signs out
    let (_, session) = account_session(&pool, user).await;
    let session = site.reauth(&session, &mut a).await.session();
    assert_eq!(site.enrol(&session, &mut b, None).await.status, 201);
    let id = session_id(&pool, &session).await;
    sqlx::query("delete from sessions where id = $1")
        .bind(id)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(passkeys().await.unwrap(), 2);
}

#[sqlx::test(migrations = "../core/migrations")]
#[ignore = "requires PostgreSQL with pgvector"]
async fn signed_out_and_signed_in_ceremonies_do_not_share_capacity(pool: PgPool) {
    let site = Site::new(pool.clone()).await;
    let mut a = es384();
    let session = enrolled(&site, &pool, "ann", false, &mut a).await;
    let c = &site.state.ceremonies;

    // every sign-in verification busy: a sign-in waits a second and gets 429, a step-up goes through
    let held = c.anon_verify.acquire_many(16).await.unwrap();
    let (ceremony, context) = site.login_options().await;
    let refused = site
        .finish_login(
            &context,
            &ceremony["challenge_id"],
            a.assert(&ceremony["options"]),
        )
        .await;
    assert_eq!(refused.code(), (429, "rate_limited"));
    let session = site.reauth(&session, &mut a).await.session();
    drop(held);
    // and the other way round
    let held = c.auth_verify.acquire_many(16).await.unwrap();
    assert_eq!(
        site.reauth(&session, &mut a).await.code(),
        (429, "rate_limited")
    );
    assert_eq!(site.login(&mut a).await.status, 200);
    drop(held);

    // every sign-in ceremony slot taken: no more sign-in challenges, step-up challenges still
    let rp = site.state.webauthn.as_ref().unwrap();
    while c
        .anon
        .put(
            Binding::Browser([0; 32]),
            State::Login(rp.webauthn.start_authentication(&[]).1),
        )
        .is_ok()
    {}
    assert_eq!(c.anon.len(), 2048);
    assert_eq!(
        site.send(Method::POST, "/auth/passkey/options", "", None)
            .await
            .code(),
        (429, "rate_limited")
    );
    assert_eq!(
        site.post("/me/reauth/options", &session, None).await.status,
        200
    );

    // one account holds at most 8 signed-in ceremonies: a ninth ends its oldest
    let first = site.post("/me/reauth/options", &session, None).await;
    for _ in 0..8 {
        assert_eq!(
            site.post("/me/reauth/options", &session, None).await.status,
            200
        );
    }
    let body = json!({ "challenge_id": first.body["challenge_id"], "credential": a.assert(&first.body["options"]) });
    assert_eq!(
        site.post("/me/reauth", &session, Some(body)).await.code(),
        (401, "bad_credentials")
    );
}

#[sqlx::test(migrations = "../core/migrations")]
#[ignore = "requires PostgreSQL with pgvector"]
async fn a_recovery_ends_the_ceremonies_in_flight(pool: PgPool) {
    let site = Site::new(pool.clone()).await;
    let (_, boss) = account(&pool, "boss", true, true).await;
    let mut a = es384();
    let session = enrolled(&site, &pool, "ann", false, &mut a).await;
    let (ceremony, context) = site.login_options().await;
    let sign_in = a.assert(&ceremony["options"]);
    let options = site.post("/me/reauth/options", &session, None).await;
    let step_up = json!({ "challenge_id": options.body["challenge_id"], "credential": a.assert(&options.body["options"]) });

    let reset = site
        .send(
            Method::POST,
            "/api/admin/users/reset-password",
            &format!("session={boss}"),
            Some(&json!({ "username": "ann" })),
        )
        .await;
    assert_eq!(reset.status, 200);
    assert_eq!(
        site.finish_login(&context, &ceremony["challenge_id"], sign_in)
            .await
            .code(),
        (401, "bad_credentials")
    );
    assert_eq!(
        site.post("/me/reauth", &session, Some(step_up))
            .await
            .code(),
        (401, "sign_in_required")
    );
}

#[sqlx::test(migrations = "../core/migrations")]
#[ignore = "requires PostgreSQL with pgvector"]
async fn a_concurrent_passkey_update_refuses_stale_sign_in(pool: PgPool) {
    let site = Site::new(pool.clone()).await;
    let (_, ann) = account(&pool, "ann", false, true).await;
    let mut a = es384();
    assert_eq!(site.enrol(&ann, &mut a, None).await.status, 201);
    let (ceremony, context) = site.login_options().await;
    let assertion = a.assert(&ceremony["options"]);

    // Hold the passkey row in a transaction that advances its counter: under READ COMMITTED, sign_in's
    // unlocked Phase 2 read sees counter 0 and verifies the signature, then Phase 3 blocks on FOR UPDATE
    // until this commits and must refuse the stale snapshot without rolling the counter back.
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("update user_passkeys set passkey = jsonb_set(passkey, '{counter}', '99'::jsonb) where credential_id = $1")
        .bind(&a.credential_id)
        .execute(&mut *tx)
        .await
        .unwrap();
    let commit = async {
        tokio::time::sleep(Duration::from_millis(300)).await;
        tx.commit().await.unwrap();
    };
    let answer = tokio::join!(
        site.finish_login(&context, &ceremony["challenge_id"], assertion),
        commit
    )
    .0;
    assert_eq!(answer.code(), (401, "bad_credentials"));
    let stored: i64 = sqlx::query_scalar(
        "select (passkey->>'counter')::bigint from user_passkeys where credential_id = $1",
    )
    .bind(&a.credential_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(stored, 99);
}

#[sqlx::test(migrations = "../core/migrations")]
#[ignore = "requires PostgreSQL with pgvector"]
async fn a_session_lock_blocks_concurrent_revocation(pool: PgPool) {
    let (user, token) = account(&pool, "boss", true, true).await;
    let id = session_id(&pool, &token).await;
    let hash = crate::account::token_hash(&token);

    // Hold the live-session lock used by enrolment and admin passkey deletion; a concurrent session
    // revocation must wait for this transaction to finish rather than interleaving mid-mutation.
    let mut tx = pool.begin().await.unwrap();
    let locked = super::step_up::lock_session(&mut tx, &hash, user)
        .await
        .unwrap();
    assert!(locked.is_some());

    let started = std::time::Instant::now();
    let revoke = async {
        sqlx::query("delete from sessions where id = $1")
            .bind(id)
            .execute(&pool)
            .await
            .unwrap();
        started.elapsed()
    };
    let release = async {
        tokio::time::sleep(Duration::from_millis(250)).await;
        tx.commit().await.unwrap();
    };
    let elapsed = tokio::join!(revoke, release).0;
    assert!(
        elapsed >= Duration::from_millis(200),
        "revocation did not wait for lock_session FOR UPDATE: {elapsed:?}"
    );
}
