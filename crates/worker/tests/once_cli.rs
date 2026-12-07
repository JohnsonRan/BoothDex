//! `worker once` as an operator runs it: a kind or options the console would refuse stop the process before it writes
//! a job. Only kinds that send no request on an empty database without an AI provider are run, so a check that let
//! one through would still reach no outside service.

use std::process::Command;

/// The URL of the test's own database: `DATABASE_URL` with the database name replaced.
async fn url_of(pool: &sqlx::PgPool) -> String {
    let name: String = sqlx::query_scalar("select current_database()")
        .fetch_one(pool)
        .await
        .unwrap();
    let base = std::env::var("DATABASE_URL").unwrap();
    let (server, _) = base.split('?').next().unwrap().rsplit_once('/').unwrap();
    format!("{server}/{name}")
}

#[sqlx::test(migrations = "../core/migrations")]
#[ignore = "requires PostgreSQL with pgvector"]
async fn worker_once_refuses_what_the_console_refuses_before_writing_a_job(pool: sqlx::PgPool) {
    let url = url_of(&pool).await;
    let once = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_worker"))
            .arg("once")
            .args(args)
            .env("DATABASE_URL", &url)
            .output()
            .unwrap()
    };
    for (args, message) in [
        (&["nope", "{}"][..], "unknown job kind nope"),
        (
            &["refresh", r#"{"batch": 0}"#],
            "batch must be a whole number from 1 to 5000",
        ),
        (
            &["refresh", r#"{"delay_ms": 40.0}"#],
            "delay_ms must be a whole number from 300 to 10000",
        ),
        (&["embed", r#"{"note": 1}"#], "unknown option for embed"),
        (
            &["localize", r#"{"max_tags": -1}"#],
            "max_tags must be a whole number from 0 to 2000",
        ),
        (&["details", "[]"], "options must be an object"),
        (&["details", "{"], "options must be JSON"),
    ] {
        let out = once(args);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            !out.status.success(),
            "{args:?} succeeded: {}",
            String::from_utf8_lossy(&out.stdout)
        );
        assert!(stderr.contains(message), "{args:?}: {stderr}");
    }
    assert_eq!(
        sqlx::query_scalar::<_, i64>("select count(*) from jobs")
            .fetch_one(&pool)
            .await
            .unwrap(),
        0
    );

    // listed options run; without a provider the job skips its work
    let out = once(&["localize", r#"{"max_tags": 0}"#]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let jobs: Vec<(String, serde_json::Value, String)> =
        sqlx::query_as("select kind, params, status from jobs")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(
        jobs,
        [(
            "localize".to_owned(),
            serde_json::json!({ "max_tags": 0 }),
            "succeeded".to_owned()
        )]
    );
}
