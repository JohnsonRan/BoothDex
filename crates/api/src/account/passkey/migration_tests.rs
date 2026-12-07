//! Migrations 0036 and 0037 on a database that already holds accounts and sessions, applied twice, and the
//! constraints they keep.

use sqlx::PgPool;

const MIGRATION: &str = include_str!("../../../../core/migrations/0036_passkeys.sql");
const DROP_SENSITIVE: &str =
    include_str!("../../../../core/migrations/0037_drop_passkey_name_sensitive_trigger.sql");

/// The schema before 0036.
const BEFORE: &str = "
    drop table user_passkeys;
    drop function if exists reject_sensitive_passkey_name();
    alter table sessions drop constraint sessions_reauth_pair_check, drop constraint sessions_reauth_method_check;
    alter table sessions drop column reauth_at, drop column reauth_method;
    drop index users_webauthn_id_key;
    alter table users drop column webauthn_id;";

/// The SQLSTATE and constraint of a refused statement.
async fn refusal<'q>(
    pool: &PgPool,
    query: sqlx::query::Query<'q, sqlx::Postgres, sqlx::postgres::PgArguments>,
) -> (String, String) {
    let e = query.execute(pool).await.unwrap_err();
    let db = e.as_database_error().unwrap();
    (
        db.code().unwrap().into_owned(),
        db.constraint().unwrap_or_default().to_owned(),
    )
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

    sqlx::raw_sql(DROP_SENSITIVE).execute(&pool).await.unwrap();
    sqlx::raw_sql(DROP_SENSITIVE).execute(&pool).await.unwrap();
    for (i, label) in ["4111 1111 1111 1111", "sk-abcdefghijklmnop"]
        .iter()
        .enumerate()
    {
        let id = [i as u8 + 10];
        insert_passkey(&pool, user, &id, -50, label).await.unwrap();
        sqlx::query("update user_passkeys set name = $2 where user_id = $1 and credential_id = $3")
            .bind(user)
            .bind(label)
            .bind(&id[..])
            .execute(&pool)
            .await
            .unwrap();
    }
    for name in ["", "   ", &"x".repeat(65)] {
        let inserted = refusal(&pool, sqlx::query("insert into user_passkeys (user_id, credential_id, algorithm, passkey, name) values ($1, '\\x09', -35, '{}', $2)").bind(user).bind(name)).await;
        let updated = refusal(
            &pool,
            sqlx::query("update user_passkeys set name = $2 where user_id = $1")
                .bind(user)
                .bind(name),
        )
        .await;
        for (code, constraint) in [inserted, updated] {
            assert_eq!(
                (code.as_str(), constraint.as_str()),
                ("23514", "user_passkeys_name_check"),
                "{name:?}"
            );
        }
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
