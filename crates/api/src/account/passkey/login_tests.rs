//! Registration and discoverable sign-in with every allowed algorithm, the refusals before any verification, and
//! the sign-in refusals that must all look alike.

use reqwest::Method;
use serde_json::{Value, json};
use sqlx::PgPool;

use super::cbor;
use super::harness::{ORIGIN, PASSWORD, Site, account, counter};
use super::soft::{AT, Authenticator, BE, BS, Key, UP, UV, every_allowed};
use super::stored::to_b64url;

#[sqlx::test(migrations = "../core/migrations")]
#[ignore = "requires PostgreSQL with pgvector"]
async fn every_allowed_algorithm_registers_and_signs_in(pool: PgPool) {
    let site = Site::new(pool.clone()).await;
    for (i, mut a) in every_allowed(ORIGIN).into_iter().enumerate() {
        let (user, session) = account(&pool, &format!("user{i}"), false, false).await;
        let options = site
            .post(
                "/me/passkeys/options",
                &session,
                Some(json!({ "password": PASSWORD })),
            )
            .await;
        assert_eq!(options.status, 200, "{options:?}");
        assert_eq!(options.headers["cache-control"], "no-store");
        let o = &options.body["options"];
        let algs: Vec<i64> = o["pubKeyCredParams"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p["alg"].as_i64().unwrap())
            .collect();
        assert_eq!(algs, [-50, -49, -48, -35, -257]);
        assert_eq!(
            o["authenticatorSelection"],
            json!({ "residentKey": "required", "requireResidentKey": true, "userVerification": "required" })
        );
        assert_eq!(
            (
                o["attestation"].as_str(),
                o["timeout"].as_u64(),
                o["rp"]["id"].as_str()
            ),
            (Some("none"), Some(300_000), Some("localhost"))
        );
        let added = site
            .finish_enrol(&session, &options.body["challenge_id"], a.register(o))
            .await;
        assert_eq!(added.status, 201, "{} {added:?}", a.key.alg());
        assert_eq!(added.body["id"], to_b64url(&a.credential_id));
        let stored: (i32, bool, Value) = sqlx::query_as(
            "select algorithm, backed_up, passkey from user_passkeys where user_id = $1",
        )
        .bind(user)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!((i64::from(stored.0), stored.1), (a.key.alg(), true));
        assert_eq!(stored.2["public_key_cose"], to_b64url(&a.key.cose()));
        assert_eq!(stored.2["transports"], json!(["internal", "hybrid"]));

        for expected in [1, 2] {
            let signed_in = site.login(&mut a).await;
            assert_eq!(
                (signed_in.status, signed_in.body["username"].as_str()),
                (200, Some(format!("user{i}").as_str())),
                "{signed_in:?}"
            );
            assert_eq!(counter(&pool, &a).await, Some(expected));
            let token = signed_in.session();
            let row: (bool, Option<String>, bool) = sqlx::query_as("select turnstile_passed, reauth_method, p.last_used_at is not null from sessions s join user_passkeys p using (user_id) where s.token_hash = $1")
                .bind(crate::account::token_hash(&token))
                .fetch_one(&pool)
                .await
                .unwrap();
            assert_eq!(
                row,
                (false, None, true),
                "a passkey sign-in is unchecked by Turnstile and not a step-up"
            );
        }
    }
}

#[sqlx::test(migrations = "../core/migrations")]
#[ignore = "requires PostgreSQL with pgvector"]
async fn banned_curves_and_other_attestations_are_refused_before_verification(pool: PgPool) {
    let site = Site::new(pool.clone()).await;
    let (user, session) = account(&pool, "ann", false, true).await;
    for key in [Key::es256(), Key::ed25519()] {
        let mut a = Authenticator::new(key, ORIGIN);
        let options = site
            .post("/me/passkeys/options", &session, Some(json!({})))
            .await;
        let mut credential = a.register(&options.body["options"]);
        assert_eq!(
            site.finish_enrol(&session, &options.body["challenge_id"], credential.clone())
                .await
                .code(),
            (400, "unsupported_passkey_algorithm")
        );
        // refused before passkey-auth checks anything: a wrong challenge and origin do not change the answer
        let options = site
            .post("/me/passkeys/options", &session, Some(json!({})))
            .await;
        credential["response"]["clientDataJSON"] =
            json!(to_b64url(&a.client_data("webauthn.create", "AAAA")));
        assert_eq!(
            site.finish_enrol(&session, &options.body["challenge_id"], credential)
                .await
                .code(),
            (400, "unsupported_passkey_algorithm")
        );
    }
    let mut a = Authenticator::new(Key::es384(4), ORIGIN);
    let mut statement = Vec::new();
    cbor::write_map_head(&mut statement, 1);
    cbor::write_text(&mut statement, "alg");
    cbor::write_int(&mut statement, -35);
    for (fmt, att_stmt) in [
        ("packed", &[0xa0][..]),
        ("fido-u2f", &[0xa0][..]),
        ("none", &statement[..]),
    ] {
        let options = site
            .post("/me/passkeys/options", &session, Some(json!({})))
            .await;
        a.user_handle =
            super::stored::b64url(options.body["options"]["user"]["id"].as_str().unwrap()).unwrap();
        let client_data = a.client_data(
            "webauthn.create",
            options.body["options"]["challenge"].as_str().unwrap(),
        );
        let attestation = Authenticator::attestation(
            fmt,
            att_stmt,
            &a.auth_data(a.flags | AT, Some(&a.key.cose())),
        );
        let refused = site
            .finish_enrol(
                &session,
                &options.body["challenge_id"],
                a.registration_json(&client_data, &attestation),
            )
            .await;
        assert_eq!(refused.code(), (400, "bad_request"), "{fmt}");
    }
    let stored: i64 = sqlx::query_scalar("select count(*) from user_passkeys where user_id = $1")
        .bind(user)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(stored, 0);
}

#[sqlx::test(migrations = "../core/migrations")]
#[ignore = "requires PostgreSQL with pgvector"]
async fn failed_sign_ins_answer_alike(pool: PgPool) {
    let site = Site::new(pool.clone()).await;
    let (_, ann) = account(&pool, "ann", false, true).await;
    let (_, bob) = account(&pool, "bob", false, true).await;
    let mut a = Authenticator::new(Key::ml_dsa(super::cose::ML_DSA_65, 1), ORIGIN);
    assert_eq!(site.enrol(&ann, &mut a, None).await.status, 201);
    let mut b = Authenticator::new(Key::rs256(2048), ORIGIN);
    assert_eq!(site.enrol(&bob, &mut b, None).await.status, 201);
    let mut unknown = Authenticator::new(Key::es384(4), ORIGIN);
    unknown.user_handle = a.user_handle.clone();

    // each signs a fresh challenge, then `edit` changes the answer
    let mut refusals = Vec::new();
    type Edit = fn(&Authenticator, &mut Value);
    let cases: [(&str, &mut Authenticator, Edit); 3] = [
        ("unknown credential", &mut unknown, |_, _| {}),
        ("another account's handle", &mut a, |_, c| {
            c["response"]["userHandle"] = json!(to_b64url(&[1; 16]))
        }),
        ("bad signature", &mut b, |b, c| {
            c["response"]["signature"] = json!(to_b64url(&b.key.sign(b"another message")))
        }),
    ];
    for (what, who, edit) in cases {
        let (ceremony, context) = site.login_options().await;
        let mut credential = who.assert(&ceremony["options"]);
        edit(who, &mut credential);
        let answer = site
            .finish_login(&context, &ceremony["challenge_id"], credential)
            .await;
        refusals.push((what, json!([answer.status, answer.body])));
    }
    for (what, flags, origin) in [
        ("UV off", UP | BE | BS, ORIGIN),
        ("AT set", UP | UV | BE | BS | AT, ORIGIN),
        ("BE flipped", UP | UV, ORIGIN),
        ("origin", a.flags, "http://localhost:3001"),
    ] {
        let (ceremony, context) = site.login_options().await;
        a.counter += 1;
        let challenge = ceremony["options"]["challenge"].as_str().unwrap();
        let client = json!({ "type": "webauthn.get", "challenge": challenge, "origin": origin })
            .to_string()
            .into_bytes();
        let answer = site
            .finish_login(
                &context,
                &ceremony["challenge_id"],
                a.assertion_json(&client, &a.auth_data(flags, None)),
            )
            .await;
        refusals.push((what, json!([answer.status, answer.body])));
    }
    // the database's key no longer of its column's algorithm
    sqlx::query("update user_passkeys set algorithm = -50 where credential_id = $1")
        .bind(&b.credential_id)
        .execute(&pool)
        .await
        .unwrap();
    let answer = site.login(&mut b).await;
    refusals.push(("tampered algorithm", json!([answer.status, answer.body])));

    let expected = json!([401, {
        "type": "https://boothdex.dev/problems/bad_credentials", "title": "Incorrect username or password.", "status": 401,
        "code": "bad_credentials", "detail": "The passkey could not be verified.",
    }]);
    for (what, refusal) in refusals {
        assert_eq!(refusal, expected, "{what}");
    }
    assert_eq!(
        counter(&pool, &a).await,
        Some(0),
        "no refused sign-in moved the counter"
    );
}

#[sqlx::test(migrations = "../core/migrations")]
#[ignore = "requires PostgreSQL with pgvector"]
async fn a_challenge_is_used_once_and_only_by_its_browser(pool: PgPool) {
    let site = Site::new(pool.clone()).await;
    let (user, session) = account(&pool, "ann", false, true).await;
    let mut a = Authenticator::new(Key::es384(4), ORIGIN);
    assert_eq!(site.enrol(&session, &mut a, None).await.status, 201);

    let (ceremony, context) = site.login_options().await;
    let (_, other) = site.login_options().await;
    let credential = a.assert(&ceremony["options"]);
    // another browser's context, or none, neither consumes nor uses it
    assert_eq!(
        site.finish_login(&other, &ceremony["challenge_id"], credential.clone())
            .await
            .code(),
        (401, "bad_credentials")
    );
    assert_eq!(
        site.finish_login("", &ceremony["challenge_id"], credential.clone())
            .await
            .code(),
        (401, "bad_credentials")
    );
    let (first, second) = tokio::join!(
        site.finish_login(&context, &ceremony["challenge_id"], credential.clone()),
        site.finish_login(&context, &ceremony["challenge_id"], credential.clone()),
    );
    let mut statuses = [first.status, second.status];
    statuses.sort();
    assert_eq!(statuses, [200, 401], "one sign-in per challenge");
    assert_eq!(
        site.finish_login(&context, &ceremony["challenge_id"], credential)
            .await
            .code(),
        (401, "bad_credentials")
    );

    // an expired challenge
    let (ceremony, context) = site.login_options().await;
    site.state.ceremonies.anon.expire_all();
    assert_eq!(
        site.finish_login(
            &context,
            &ceremony["challenge_id"],
            a.assert(&ceremony["options"])
        )
        .await
        .code(),
        (401, "bad_credentials")
    );

    // a disabled account learns it only with a valid assertion, and the counter stays
    sqlx::query("update users set disabled_at = now() where id = $1")
        .bind(user)
        .execute(&pool)
        .await
        .unwrap();
    let before = counter(&pool, &a).await;
    let (ceremony, context) = site.login_options().await;
    let mut bad = a.assert(&ceremony["options"]);
    bad["response"]["signature"] = json!(to_b64url(&[1; 96]));
    assert_eq!(
        site.finish_login(&context, &ceremony["challenge_id"], bad)
            .await
            .code(),
        (401, "bad_credentials")
    );
    assert_eq!(site.login(&mut a).await.code(), (403, "account_disabled"));
    assert_eq!(counter(&pool, &a).await, before);
    let options = site
        .send(Method::POST, "/auth/passkey/options", &context, None)
        .await;
    assert_eq!(
        options.cookie("pk_ctx").unwrap(),
        (
            context.trim_start_matches("pk_ctx=").to_owned(),
            "Path=/api/v1/auth/passkey; HttpOnly; SameSite=Lax; Max-Age=300".to_owned()
        )
    );
}
