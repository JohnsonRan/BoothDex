//! Background worker: runs jobs from the `jobs` queue and `job_schedules`, one at a time per lane (see `lane`):
//! crawls stay serial (polite to Booth) while AI and embedding jobs run alongside them.
//!   worker            daemon: enqueue due schedules, claim queued jobs, heartbeat into worker_status
//!   worker once <kind> [params-json]   run a single job now (still recorded in `jobs`)
//! Job kinds: incremental (new items + image links), details (items missing images), refresh (re-check stalest),
//! enrich (AI; not configured yet). Needs DATABASE_URL.

mod ai;
mod avatars;
mod booth;
mod jobs;
#[cfg(test)]
mod main_tests;
mod relink;

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use anyhow::{Context, Result};
use serde_json::Value;
use sqlx::PgPool;

use booth::Booth;
use boothdex_core::jobs::JobKind;
use boothdex_core::provider::Provider;

/// The provider for tests whose stand-in is on loopback.
#[cfg(test)]
fn loopback_provider() -> Provider {
    install_tls();
    Provider::loopback(None, None).unwrap()
}

#[cfg(test)]
async fn retry_test_server(
    status: axum::http::StatusCode,
    retry_after: Option<&'static str>,
) -> (String, Arc<std::sync::atomic::AtomicU64>) {
    use axum::response::IntoResponse;
    let requests = Arc::new(std::sync::atomic::AtomicU64::new(0));
    let count = requests.clone();
    let app = axum::Router::new().fallback(move || {
        count.fetch_add(1, Ordering::Relaxed);
        async move {
            // keeps the connection out of the client's pool, whose 90 s idle timer a paused test clock can jump to
            let mut response = (status, [("connection", "close")], "busy").into_response();
            if let Some(wait) = retry_after {
                response
                    .headers_mut()
                    .insert("retry-after", wait.parse().unwrap());
            }
            response
        }
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (url, requests)
}

async fn heartbeat(pool: PgPool, booth: Arc<Booth>) {
    let pid = sysinfo::get_current_pid().ok();
    let mut sys = sysinfo::System::new().ok();
    loop {
        let rss = match (&mut sys, pid) {
            (Some(s), Some(pid)) => {
                s.refresh_processes_specifics(
                    sysinfo::ProcessesToUpdate::Some(&[pid]),
                    true,
                    sysinfo::ProcessRefreshKind::nothing().with_memory(),
                );
                s.process(pid).map(|p| p.memory() as i64)
            }
            _ => None,
        };
        let c = &booth.http.counters;
        let r = sqlx::query(
            "update worker_status set heartbeat_at = now(), rss_bytes = $1, booth_requests = $2, booth_errors = $3, booth_rate_limited = $4,
               current_job = (select id from jobs where status in ('running', 'cancelling') order by started_at desc limit 1)",
        )
        .bind(rss)
        .bind(c.requests.load(Ordering::Relaxed) as i64)
        .bind(c.errors.load(Ordering::Relaxed) as i64)
        .bind(c.rate_limited.load(Ordering::Relaxed) as i64)
        .execute(&pool)
        .await;
        if let Err(e) = r {
            eprintln!("heartbeat: {e}");
        }
        tokio::time::sleep(Duration::from_secs(5)).await;
    }
}

/// Deletes rows nothing reads any more: expired login sessions, and job history (with its logs) older than 90 days.
async fn cleanup(pool: &PgPool) -> Result<(u64, u64)> {
    let sessions = sqlx::query("delete from sessions where expires_at < now()")
        .execute(pool)
        .await?
        .rows_affected();
    let jobs = sqlx::query("delete from jobs where finished_at < now() - interval '90 days'")
        .execute(pool)
        .await?
        .rows_affected();
    Ok((sessions, jobs))
}

async fn housekeeping(pool: PgPool) {
    loop {
        match cleanup(&pool).await {
            Ok((0, 0)) => {}
            Ok((s, j)) => println!("cleanup: {s} expired sessions, {j} old jobs deleted"),
            Err(e) => eprintln!("cleanup: {e:#}"),
        }
        tokio::time::sleep(Duration::from_secs(3600)).await;
    }
}

async fn execute(
    pool: &PgPool,
    booth: &Booth,
    provider: &Provider,
    id: i64,
    kind: &str,
    params: &Value,
    chain: bool,
) -> Result<()> {
    println!("job {id} {kind} started");
    let mut ctx = jobs::Ctx::new(pool, booth, provider, id);
    let result = jobs::run(&mut ctx, kind, params).await;
    let (ok, summary, error) = match &result {
        Ok(s) => (true, Some(s.clone()), None),
        Err(e) => (false, None, Some(format!("{e:#}"))),
    };
    // one transaction: a continuation shows up the moment its parent ends, so the embed lane never sees a gap
    // without a live enrich job (and the unique index checks per statement, so the insert doesn't collide)
    let mut tx = pool.begin().await?;
    let status: String = sqlx::query_scalar(
        "update jobs set
            status = case when not $2 then 'failed' when status = 'cancelling' then 'cancelled' else 'succeeded' end,
            finished_at = now(),
            message = coalesce($3, message),
            error = $4
         where id = $1
         returning status",
    )
    .bind(id)
    .bind(ok)
    .bind(&summary)
    .bind(&error)
    .fetch_one(&mut *tx)
    .await?;
    if chain && ctx.again && status == "succeeded" {
        sqlx::query("insert into jobs (kind, params, created_by) values ($1, $2, $3) on conflict do nothing")
            .bind(kind)
            .bind(params)
            .bind(format!("job {id}"))
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    if let Err(e) = ctx
        .log(&format!(
            "{status}: {}",
            summary.or(error).unwrap_or_default()
        ))
        .await
    {
        eprintln!("job {id} {kind} log: {e:#}");
    }
    println!("job {id} {kind} {status}");
    Ok(())
}

/// Frees the finished job's lane, or stops the daemon if the task panicked or failed to update the `jobs` row
/// (leaving the row stuck in `'running'`, which `start` clears when the container restarts).
fn reap_job(
    busy: &mut Vec<String>,
    done: Option<std::result::Result<Result<String>, tokio::task::JoinError>>,
) -> Result<()> {
    match done {
        Some(Ok(Ok(kind))) => {
            busy.retain(|l| l != lane(&kind));
            Ok(())
        }
        Some(Ok(Err(e))) => Err(e),
        Some(Err(e)) => anyhow::bail!("job task failed: {e}"),
        None => Ok(()),
    }
}

/// Jobs in one lane run one at a time; lanes run side by side. Grouped by the outside service they load.
fn lane(kind: &str) -> &str {
    match JobKind::parse(kind) {
        Some(JobKind::Incremental | JobKind::Details | JobKind::Refresh | JobKind::Sweep) => {
            "booth"
        }
        Some(JobKind::Enrich | JobKind::Localize) => "ai",
        Some(JobKind::Embed) | None => kind,
    }
}

/// Before the daemon claims jobs: jobs a previous process left running fail, since they can't be resumed, and a relink
/// is queued when avatar names were added (relink.rs).
async fn start(pool: &PgPool) -> Result<()> {
    sqlx::query("update jobs set status = 'failed', finished_at = now(), error = 'worker restarted' where status in ('running', 'cancelling')").execute(pool).await?;
    sqlx::query("update worker_status set started_at = now(), version = $1")
        .bind(env!("CARGO_PKG_VERSION"))
        .execute(pool)
        .await?;
    relink::queue(pool).await
}

async fn daemon(pool: PgPool, booth: Arc<Booth>, provider: Arc<Provider>) -> Result<()> {
    start(&pool).await?;
    tokio::spawn(heartbeat(pool.clone(), booth.clone()));
    tokio::spawn(housekeeping(pool.clone()));
    println!("worker running");
    let mut running = tokio::task::JoinSet::new();
    let mut busy: Vec<String> = Vec::new(); // lanes with a job running
    loop {
        // the partial unique index keeps one live job per kind, so a busy kind just skips its tick
        sqlx::query(
            "with due as (update job_schedules set next_run_at = now() + make_interval(mins => interval_minutes)
                          where enabled and next_run_at <= now() returning kind, params)
             insert into jobs (kind, params, created_by) select kind, params, 'schedule' from due on conflict do nothing",
        )
        .execute(&pool)
        .await?;
        // oldest queued job whose lane is free; embed waits until no enrich job is live, because enrichment
        // clears the vectors of the items it touches and they would be embedded twice
        let busy_kinds: Vec<&str> = JobKind::ALL
            .into_iter()
            .map(JobKind::as_str)
            .filter(|k| busy.iter().any(|l| l == lane(k)))
            .collect();
        let claimed: Option<(i64, String, Value)> = sqlx::query_as(
            "update jobs set status = 'running', started_at = now()
             where id = (select id from jobs where status = 'queued' and kind <> all($1)
                           and not (kind = 'embed' and exists (select 1 from jobs e where e.kind = 'enrich' and e.status in ('queued', 'running', 'cancelling')))
                         order by created_at limit 1 for update skip locked)
             returning id, kind, params",
        )
        .bind(&busy_kinds)
        .fetch_optional(&pool)
        .await?;
        if let Some((id, kind, params)) = claimed {
            busy.push(lane(&kind).to_owned());
            let (pool, booth, provider) = (pool.clone(), booth.clone(), provider.clone());
            running.spawn(async move {
                execute(&pool, &booth, &provider, id, &kind, &params, true)
                    .await
                    .with_context(|| format!("job {id} ({kind})"))?;
                Ok(kind)
            });
            continue; // another lane may have work too
        }
        tokio::select! {
            done = running.join_next(), if !running.is_empty() => {
                reap_job(&mut busy, done)?;
            }
            _ = tokio::time::sleep(Duration::from_secs(5)) => {}
        }
    }
}

/// The job `worker once <kind> [params-json]` runs, checked as the console's requests are (`jobs::check_params`)
/// before anything is written; no options, or `null`, are stored as `{}`.
fn once_job(kind: &str, params: Option<&str>) -> Result<(JobKind, Value)> {
    let kind = JobKind::parse(kind).with_context(|| format!("unknown job kind {kind}"))?;
    let params: Value = params
        .map(serde_json::from_str)
        .transpose()
        .context("options must be JSON")?
        .unwrap_or(Value::Null);
    boothdex_core::jobs::check_params(kind, &params).map_err(anyhow::Error::msg)?;
    Ok((
        kind,
        if params.is_null() {
            serde_json::json!({})
        } else {
            params
        },
    ))
}

/// reqwest is built without a default crypto provider: install aws-lc-rs once, before any client is built.
fn install_tls() {
    rustls::crypto::aws_lc_rs::default_provider()
        .install_default()
        .ok();
}

#[tokio::main]
async fn main() -> Result<()> {
    install_tls();
    let pool =
        PgPool::connect(&std::env::var("DATABASE_URL").context("DATABASE_URL not set")?).await?;
    boothdex_core::MIGRATOR.run(&pool).await?;
    let booth = Arc::new(Booth::new()?);
    let provider = Arc::new(Provider::new(Some(Duration::from_secs(120)))?);
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        None | Some("run") => daemon(pool, booth, provider).await,
        Some("once") => {
            let (kind, params) = once_job(
                args.get(2)
                    .context("usage: worker once <kind> [params-json]")?,
                args.get(3).map(String::as_str),
            )?;
            let id: i64 = sqlx::query_scalar("insert into jobs (kind, params, created_by, status, started_at) values ($1, $2, 'cli', 'running', now()) returning id")
                .bind(kind.as_str()).bind(&params).fetch_one(&pool).await.context("could not create job (is one of this kind already running?)")?;
            execute(&pool, &booth, &provider, id, kind.as_str(), &params, false).await
        }
        Some("migrate") => Ok(()), // migrations already ran above
        Some(other) => {
            anyhow::bail!("unknown command {other}; use `run`, `once <kind>` or `migrate`")
        }
    }
}
