//! Migration 0036 on a database that already holds accounts and sessions, applied twice, and the constraints it
//! adds. A label that looks like a secret is refused by a trigger with a fixed message, so neither PostgreSQL's log
//! nor the API's echoes it: the test reads the server's log through `$PODMAN logs $PG_CONTAINER` (`docker` and
//! `boothdex-pg` unless set; CI sets them to its service container) and fails when it cannot.

use sqlx::PgPool;

use super::name::tests::SENSITIVE;
const MIGRATION: &str = include_str!("../../../../core/migrations/0036_passkeys.sql");

/// The schema before 0036.
const BEFORE: &str = "
    drop table user_passkeys;
    drop function reject_sensitive_passkey_name();
    alter table sessions drop constraint sessions_reauth_pair_check, drop constraint sessions_reauth_method_check;
    alter table sessions drop column reauth_at, drop column reauth_method;
    drop index users_webauthn_id_key;
    alter table users drop column webauthn_id;";

fn marker(prefix: &str) -> String {
    let mut raw = [0u8; 12];
    getrandom::fill(&mut raw).unwrap();
    format!(
        "{prefix}{}",
        raw.iter().map(|b| format!("{b:02x}")).collect::<String>()
    )
}

/// The SQLSTATE, constraint and message of a refused statement, and the whole error as the API would log it.
async fn refusal<'q>(
    pool: &PgPool,
    query: sqlx::query::Query<'q, sqlx::Postgres, sqlx::postgres::PgArguments>,
) -> (String, String, String, String) {
    let e = query.execute(pool).await.unwrap_err();
    let db = e.as_database_error().unwrap();
    let (code, constraint, message) = (
        db.code().unwrap().into_owned(),
        db.constraint().unwrap_or_default().to_owned(),
        db.message().to_owned(),
    );
    // what `ApiError::Internal` would print
    let debug = format!("{e:?}");
    let logged = format!("{debug} {:#}", anyhow::Error::from(e));
    (code, constraint, message, logged)
}

async fn insert_passkey<'a>(
    pool: &PgPool,
    user: i64,
    id: &'a [u8],
    algorithm: i32,
    name: &'a str,
) -> Result<(), sqlx::Error> {
    sqlx::query("insert into user_passkeys (user_id, credential_id, algorithm, passkey, name) values ($1, $2, $3, '{}', $4)")
        .bind(user)
        .bind(id)
        .bind(algorithm)
        .bind(name)
        .execute(pool)
        .await
        .map(drop)
}

#[sqlx::test(migrations = "../core/migrations")]
#[ignore = "requires PostgreSQL with pgvector"]
async fn the_migration_applies_twice_on_existing_accounts(pool: PgPool) {
    sqlx::raw_sql(BEFORE).execute(&pool).await.unwrap();
    sqlx::query("insert into users (username, email, display_name, password_hash) select 'u' || g, 'u' || g || '@example.test', 'U', 'x' from generate_series(1, 3) g")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("insert into sessions (token_hash, user_id, expires_at) select decode(md5(id::text), 'hex'), id, now() + interval '1 day' from users")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::raw_sql(MIGRATION).execute(&pool).await.unwrap();
    let handles = || {
        sqlx::query_as::<_, (i64, String)>("select id, webauthn_id::text from users order by id")
            .fetch_all(&pool)
    };
    let first = handles().await.unwrap();
    sqlx::raw_sql(MIGRATION).execute(&pool).await.unwrap();
    assert_eq!(
        handles().await.unwrap(),
        first,
        "a second run keeps every handle"
    );
    let distinct: i64 = sqlx::query_scalar("select count(distinct webauthn_id) from users")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(distinct, 3);
    let sessions: (i64, i64) =
        sqlx::query_as("select count(*), count(reauth_at) + count(reauth_method) from sessions")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(sessions, (3, 0), "existing sessions stay, not stepped up");
    let new: Option<String> = sqlx::query_scalar("insert into users (username, email, display_name, password_hash) values ('n', 'n@example.test', 'N', 'x') returning webauthn_id::text")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert!(new.is_some());

    let user = first[0].0;
    for alg in [-7, -8, -9, -19, -36, -257 - 1] {
        let refused = refusal(&pool, sqlx::query("insert into user_passkeys (user_id, credential_id, algorithm, passkey, name) values ($1, '\\x01', $2, '{}', 'n')").bind(user).bind(alg)).await;
        assert_eq!(
            (refused.0.as_str(), refused.1.as_str()),
            ("23514", "user_passkeys_algorithm_check"),
            "{alg}"
        );
    }
    for id in [vec![], vec![1; 1024]] {
        assert!(
            insert_passkey(&pool, user, &id, -35, "n").await.is_err(),
            "{} bytes",
            id.len()
        );
    }
    for name in ["", "   ", &"x".repeat(65)] {
        assert!(
            insert_passkey(&pool, user, &[2], -35, name).await.is_err(),
            "{name:?}"
        );
    }
    for name in [
        "MacBook Pro 2024",
        "YubiKey 5C NFC",
        "Pixel 9",
        "iPhone 16 (work)",
        "1Password",
    ] {
        insert_passkey(&pool, user, name.as_bytes(), -50, name)
            .await
            .unwrap();
    }
    for (at, method) in [
        ("now()", "'magic'"),
        ("now()", "null"),
        ("null", "'password'"),
    ] {
        let sql = format!(
            "update sessions set reauth_at = {at}, reauth_method = {method} where user_id = $1"
        );
        assert!(
            sqlx::query(sqlx::AssertSqlSafe(sql))
                .bind(user)
                .execute(&pool)
                .await
                .is_err(),
            "{at} {method}"
        );
    }
    sqlx::query("delete from users where id = $1")
        .bind(user)
        .execute(&pool)
        .await
        .unwrap();
    let left: i64 = sqlx::query_scalar("select count(*) from user_passkeys")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(left, 0, "deleting the account deletes its passkeys");
}

#[sqlx::test(migrations = "../core/migrations")]
#[ignore = "requires PostgreSQL with pgvector"]
async fn a_secret_label_is_refused_without_being_logged(pool: PgPool) {
    let since = chrono::Utc::now() - chrono::Duration::seconds(5);
    let user: i64 = sqlx::query_scalar("insert into users (username, email, display_name, password_hash) values ('ann', 'ann@example.test', 'Ann', 'x') returning id")
        .fetch_one(&pool)
        .await
        .unwrap();
    insert_passkey(&pool, user, &[1], -35, "Laptop")
        .await
        .unwrap();
    let secret = marker("");
    let labels: Vec<String> = SENSITIVE
        .iter()
        .map(|s| s.to_string())
        .chain([
            format!("my key sk-{secret}"),
            format!("Bearer {secret}{secret}"),
        ])
        .collect();
    for (i, label) in labels.iter().enumerate() {
        let id = [i as u8 + 10];
        let inserted = refusal(&pool, sqlx::query("insert into user_passkeys (user_id, credential_id, algorithm, passkey, name) values ($1, $2, -35, '{}', $3)").bind(user).bind(&id[..]).bind(label)).await;
        let updated = refusal(
            &pool,
            sqlx::query("update user_passkeys set name = $2 where user_id = $1")
                .bind(user)
                .bind(label),
        )
        .await;
        for (code, constraint, message, logged) in [inserted, updated] {
            assert_eq!(
                (code.as_str(), constraint.as_str(), message.as_str()),
                (
                    "23514",
                    "user_passkeys_name_no_sensitive",
                    "sensitive value rejected"
                ),
                "{label}"
            );
            assert!(
                !logged.contains(label.as_str()) && !logged.contains(&secret),
                "the API's log line holds the label: {logged}"
            );
        }
    }
    // a statement that fails with its text in the log, so the log read below is shown to hold this test's lines
    let control = marker("control");
    assert!(
        sqlx::raw_sql(sqlx::AssertSqlSafe(format!("select '{control}'::int")))
            .execute(&pool)
            .await
            .is_err()
    );

    let engine = std::env::var("PODMAN").unwrap_or_else(|_| "docker".into());
    let container = std::env::var("PG_CONTAINER").unwrap_or_else(|_| "boothdex-pg".into());
    let log = std::process::Command::new(&engine)
        .args(["logs", "--since", &since.to_rfc3339(), &container])
        .output();
    let log = log.unwrap_or_else(|e| panic!("cannot read the PostgreSQL log with `{engine} logs {container}`: {e}; set PODMAN and PG_CONTAINER"));
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&log.stdout),
        String::from_utf8_lossy(&log.stderr)
    );
    assert!(
        log.status.success() && text.contains(&control),
        "`{engine} logs {container}` did not show this test's statements: {text}"
    );
    assert!(text.contains("sensitive value rejected"));
    assert!(!text.contains(&secret), "PostgreSQL logged a refused label");
    for label in SENSITIVE {
        assert!(!text.contains(label), "PostgreSQL logged {label:?}");
    }
}
