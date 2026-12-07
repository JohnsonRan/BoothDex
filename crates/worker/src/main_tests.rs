use anyhow::anyhow;
use tokio::task::JoinSet;

use super::{cleanup, reap_job, start};

#[tokio::test]
async fn reap_job_frees_completed_lane_and_bails_on_finalization_error_or_panic() {
    let mut busy = vec!["booth".to_owned(), "ai".to_owned()];

    let mut ok_set = JoinSet::new();
    ok_set.spawn(async { Ok("refresh".to_owned()) });
    reap_job(&mut busy, ok_set.join_next().await).unwrap();
    assert_eq!(busy, ["ai"]);

    let mut err_set = JoinSet::new();
    err_set.spawn(async { Err(anyhow!("job 7 (enrich): db write failed")) });
    let err = reap_job(&mut busy, err_set.join_next().await).unwrap_err();
    assert!(err.to_string().contains("db write failed"));
    assert_eq!(busy, ["ai"]);

    let mut panic_set: JoinSet<anyhow::Result<String>> = JoinSet::new();
    panic_set.spawn(async { panic!("boom") });
    let panic_err = reap_job(&mut busy, panic_set.join_next().await).unwrap_err();
    assert!(panic_err.to_string().contains("job task failed"));
}

#[sqlx::test(migrations = "../core/migrations")]
#[ignore = "requires PostgreSQL with pgvector"]
async fn start_fails_jobs_left_running_and_queues_a_relink(pool: sqlx::PgPool) {
    sqlx::raw_sql(
        "insert into jobs (kind, status, started_at) values ('refresh', 'running', now());
         update avatars set aliases = aliases || '{nothing}' where slug = 'manuka';
         update job_schedules set enabled = false where kind = 'enrich';",
    )
    .execute(&pool)
    .await
    .unwrap();
    start(&pool).await.unwrap();
    let jobs: Vec<(String, String, serde_json::Value)> =
        sqlx::query_as("select kind, status, params from jobs order by id")
            .fetch_all(&pool)
            .await
            .unwrap();
    let expected = [
        ("refresh", "failed", serde_json::json!({})),
        (
            "enrich",
            "queued",
            serde_json::json!({ "relink_only": true }),
        ),
    ];
    assert_eq!(
        jobs,
        expected.map(|(k, s, p)| (k.to_owned(), s.to_owned(), p))
    );
}

#[sqlx::test(migrations = "../core/migrations")]
#[ignore = "requires PostgreSQL with pgvector"]
async fn cleanup_drops_only_expired_sessions_and_old_jobs(pool: sqlx::PgPool) {
    sqlx::query("insert into users (id, username, email, display_name, password_hash) values (1, 'u', 'u@x', 'u', 'h')").execute(&pool).await.unwrap();
    sqlx::query("insert into sessions (token_hash, user_id, expires_at) values ('\x01', 1, now() - interval '1 minute'), ('\x02', 1, now() + interval '1 day')")
        .execute(&pool)
        .await
        .unwrap();
    // old finished, recent finished, old but still queued (no finished_at)
    sqlx::query(
        "insert into jobs (id, kind, status, created_at, finished_at) values
                     (1, 'refresh', 'succeeded', now() - interval '100 days', now() - interval '100 days'),
                     (2, 'refresh', 'failed', now() - interval '10 days', now() - interval '10 days'),
                     (3, 'sweep', 'queued', now() - interval '100 days', null)",
    )
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(cleanup(&pool).await.unwrap(), (1, 1));
    let sessions: Vec<Vec<u8>> = sqlx::query_scalar("select token_hash from sessions")
        .fetch_all(&pool)
        .await
        .unwrap();
    assert_eq!(sessions, [vec![2u8]]);
    let jobs: Vec<i64> = sqlx::query_scalar("select id from jobs order by id")
        .fetch_all(&pool)
        .await
        .unwrap();
    assert_eq!(jobs, [2, 3]);
}
