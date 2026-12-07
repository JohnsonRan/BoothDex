use std::sync::Arc;

use super::types::Trace;
use crate::AppState;

pub(crate) const EMBED_CACHE_CAP: u64 = 2000;
pub(crate) type EmbedWatch = tokio::sync::watch::Receiver<Embedding>;

/// Where a query embedding's provider request stands; the searches waiting for it watch this.
#[derive(Clone)]
pub(crate) enum Embedding {
    /// waiting for one of the provider slots (`embed_permits`)
    Queued,
    /// the provider has the request
    Asking,
    /// the vector, or none: the request failed or no slot came free in time
    Done(Option<Vec<f32>>),
}

pub(super) enum EmbedPlan {
    Vector(Vec<f32>, String),
    Off,
    Skipped,
    Unavailable,
    Pending,
}

/// Resolves the query embedding (or why there isn't one) before acquiring a search execution permit.
pub(super) async fn semantic_vector(
    s: Arc<AppState>,
    ip: std::net::IpAddr,
    q: &str,
    trace: &mut Trace,
) -> EmbedPlan {
    let config = s.ai_config().await;
    trace.step("settings");
    let Ok(c) = config else {
        return EmbedPlan::Unavailable;
    };
    if c.base_url.is_none() || c.api_key.is_none() || c.embed_model.is_none() {
        return EmbedPlan::Off;
    }
    query_embedding(s, ip, q, c, trace).await
}

/// The search text the embedding is cached under: case and spacing don't change the meaning.
pub(crate) fn normalize_query(q: &str) -> String {
    // a NUL breaks words like a space: query_embeddings cannot store it
    q.split(|c: char| c.is_whitespace() || c == '\0')
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

struct ClearInflight {
    state: Arc<AppState>,
    key: String,
}

impl Drop for ClearInflight {
    fn drop(&mut self) {
        self.state.embed_inflight.lock().unwrap().remove(&self.key);
    }
}

fn embed_cache_key(model: &str, text: &str) -> String {
    format!("{model}\n{text}")
}

async fn stored_embedding(pool: &sqlx::PgPool, model: &str, text: &str) -> Option<Vec<f32>> {
    sqlx::query_scalar(
        "select embedding::vector::real[] from query_embeddings where model = $1 and query = $2",
    )
    .bind(model)
    .bind(text)
    .fetch_optional(pool)
    .await
    .map_err(|e| eprintln!("query embedding cache: {e}"))
    .ok()
    .flatten()
}

/// The embedding a search stored for `q` (process memory, then the query_embeddings table), read only: it counts no
/// use and never asks the provider.
pub(crate) async fn stored_query_embedding(s: &AppState, model: &str, q: &str) -> Option<Vec<f32>> {
    let text = normalize_query(q);
    match s.embed_cache.get(&embed_cache_key(model, &text)) {
        Some(v) => Some(v),
        None => stored_embedding(&s.pool, model, &text).await,
    }
}

/// Embedding of a search text: process memory, then the query_embeddings table, then the provider. `Vector`,
/// `Unavailable`, or `Pending` when the provider request outlasts the wait.
async fn query_embedding(
    s: Arc<AppState>,
    ip: std::net::IpAddr,
    q: &str,
    config: Arc<boothdex_core::settings::AiConfig>,
    trace: &mut Trace,
) -> EmbedPlan {
    use boothdex_core::embed;
    let model = config
        .embed_model
        .clone()
        .expect("checked in semantic_vector");
    let text = normalize_query(q);
    let cache_key = embed_cache_key(&model, &text);
    if let Some(v) = s.embed_cache.get(&cache_key) {
        trace.step("embed_memory");
        return EmbedPlan::Vector(v, model);
    }
    if let Some(v) = stored_embedding(&s.pool, &model, &text).await {
        trace.step("embed_db");
        s.embed_cache.insert(cache_key, v.clone());
        let pool = s.pool.clone();
        let model_owned = model.clone();
        tokio::spawn(async move {
            let _ = sqlx::query("update query_embeddings set hits = hits + 1, last_used_at = now() where model = $1 and query = $2")
                .bind(&model_owned)
                .bind(&text)
                .execute(&pool)
                .await;
        });
        return EmbedPlan::Vector(v, model);
    }
    let mut rx = {
        let mut inflight = s.embed_inflight.lock().unwrap();
        if let Some(existing) = inflight.get(&cache_key) {
            existing.clone()
        } else if let Some(v) = s.embed_cache.get(&cache_key) {
            trace.step("embed_memory");
            return EmbedPlan::Vector(v, model);
        } else if s.limits.embed_ip.take(ip).is_err()
            || s.limits.embed_global.take_global().is_err()
        {
            // per-IP checked first so one noisy IP never drains the global uncached budget; search falls back to words
            trace.step("embed_failed");
            return EmbedPlan::Unavailable;
        } else {
            let (tx, rx) = tokio::sync::watch::channel(Embedding::Queued);
            inflight.insert(cache_key.clone(), rx.clone());
            let input = vec![format!("{}{text}", embed::QUERY_PREFIX)];
            // the request runs on: if it outlasts the wait below, it still fills both caches for the next page or visitor
            let state = s.clone();
            let key_owned = cache_key.clone();
            tokio::spawn(async move {
                let _guard = ClearInflight {
                    state: state.clone(),
                    key: key_owned.clone(),
                };
                // abandon before calling the provider if all 4 slots stay busy past the search timeout
                let Ok(Ok(_permit)) = tokio::time::timeout(
                    std::time::Duration::from_millis(2500),
                    state.embed_permits.acquire(),
                )
                .await
                else {
                    let _ = tx.send(Embedding::Done(None));
                    return;
                };
                let _ = tx.send(Embedding::Asking);
                // checked only now: a refused base URL still leaves the cached vectors above in use
                let (key, model) = (
                    config.api_key.as_deref().unwrap_or_default(),
                    config.embed_model.as_deref().unwrap_or_default(),
                );
                let vector = match state.provider.destination(&config) {
                    Ok(dest) => embed::embed(&dest, key, model, &input, 1)
                        .await
                        .and_then(|mut v| v.pop().ok_or_else(|| anyhow::anyhow!("no embedding"))),
                    Err(e) => Err(e.into()),
                };
                match vector {
                    Ok(v) => {
                        state.embed_cache.insert(key_owned, v.clone());
                        let _ = tx.send(Embedding::Done(Some(v.clone())));
                        if let Err(e) = sqlx::query(
                            "insert into query_embeddings (model, query, embedding) values ($1, $2, $3::halfvec) on conflict (model, query) do nothing",
                        )
                        .bind(model)
                        .bind(&text)
                        .bind(embed::HalfVector::from_f32_slice(&v))
                        .execute(&state.pool)
                        .await
                        {
                            eprintln!("query embedding store: {e}");
                        }
                    }
                    Err(e) => {
                        eprintln!("query embedding: {e:#}");
                        let _ = tx.send(Embedding::Done(None));
                    }
                }
            });
            rx
        }
    };
    // measured on the development provider: median 0.7 s, 95th percentile 1.2 s, occasional spikes past 3 s
    let done = tokio::time::timeout(std::time::Duration::from_millis(2500), async {
        let done = rx
            .wait_for(|e| matches!(e, Embedding::Done(_)))
            .await
            .ok()?;
        match &*done {
            Embedding::Done(v) => v.clone(),
            _ => None,
        }
    })
    .await;
    match done {
        Ok(Some(v)) => {
            trace.step("embed_provider");
            EmbedPlan::Vector(v, model)
        }
        Ok(None) => {
            trace.step("embed_failed");
            EmbedPlan::Unavailable
        }
        Err(_) => {
            let (step, plan) = plan_on_timeout(&rx.borrow(), &model);
            trace.step(step);
            if step == "embed_timeout" {
                eprintln!(
                    "query embedding: still waiting after 2.5 s; searching by words only this time"
                );
            }
            plan
        }
    }
}

/// Decides the embed plan when `wait_for` times out: if the embedding finished right as the deadline fired, use it
/// instead of discarding the vector and showing an unavailable note.
fn plan_on_timeout(state: &Embedding, model: &str) -> (&'static str, EmbedPlan) {
    match state {
        Embedding::Done(Some(v)) => (
            "embed_provider",
            EmbedPlan::Vector(v.clone(), model.to_owned()),
        ),
        Embedding::Done(None) => ("embed_failed", EmbedPlan::Unavailable),
        Embedding::Asking => ("embed_timeout", EmbedPlan::Pending),
        Embedding::Queued => ("embed_timeout", EmbedPlan::Unavailable),
    }
}

/// Listed items nearest to the vector, cut where they stop resembling the best match. Checks `embed_state` in the same
/// snapshot so a query vector from a new model is never compared against item vectors from an older model.
pub(super) async fn nearest(
    s: &AppState,
    vector: &[f32],
    model: &str,
    models: &[String],
) -> Option<Vec<i64>> {
    let mut tx = s.pool.begin().await.ok()?;
    sqlx::query("set transaction isolation level repeatable read")
        .execute(&mut *tx)
        .await
        .ok()?;
    let item_model: Option<String> =
        sqlx::query_scalar("select value->>'model' from app_settings where key = 'embed_state'")
            .fetch_optional(&mut *tx)
            .await
            .ok()?
            .flatten();
    if item_model.as_deref().is_some_and(|m| m != model) {
        return None;
    }
    sqlx::query("set local hnsw.ef_search = 200")
        .execute(&mut *tx)
        .await
        .ok()?;
    if !models.is_empty() {
        sqlx::query("set local hnsw.iterative_scan = relaxed_order")
            .execute(&mut *tx)
            .await
            .ok()?;
    }
    let mut rows: Vec<(i64, f64)> = nearest_query(vector, models)
        .fetch_all(&mut *tx)
        .await
        .map_err(|e| eprintln!("semantic search: {e}"))
        .ok()?;
    // relaxed order comes back almost sorted
    rows.sort_by(|a, b| b.1.total_cmp(&a.1));
    let cutoff = semantic_cutoff(rows.first()?.1, !models.is_empty());
    Some(
        rows.into_iter()
            .take_while(|r| r.1 >= cutoff)
            .map(|r| r.0)
            .collect(),
    )
}

pub(crate) fn nearest_query<'a>(
    vector: &[f32],
    models: &'a [String],
) -> sqlx::query::QueryAs<'a, sqlx::Postgres, (i64, f64), sqlx::postgres::PgArguments> {
    let sql = if models.is_empty() {
        "select id, 1 - (embedding <=> $1::halfvec) from items where embedding is not null and status = 'ok'
         order by embedding <=> $1::halfvec limit 200"
    } else {
        "select id, 1 - (embedding <=> $1::halfvec) from items where embedding is not null and status = 'ok'
           and id in (select item_id from item_avatars where avatar_slug = any($2))
         order by embedding <=> $1::halfvec limit 400"
    };
    let query = sqlx::query_as(sql).bind(boothdex_core::embed::HalfVector::from_f32_slice(vector));
    if models.is_empty() {
        query
    } else {
        query.bind(models)
    }
}

/// Similarities from Qwen3-Embedding-4B sit in a narrow band (about 0.65-0.82 for the 200 nearest, even for
/// gibberish), so a fixed threshold can't separate matches from noise. Keep neighbours close to the best one,
/// and nothing when even the best is weak.
/// shortcut: calibrated by hand on a few queries for this one model; other models may need other numbers.
/// Among one model's items the margin is wider: sampled on Shinano, "short hair" neighbours down to 0.72 were
/// ~90% hair items, below that hair pins and clothes take over.
pub(crate) fn semantic_cutoff(best: f64, scoped: bool) -> f64 {
    const FLOOR: f64 = 0.72;
    let margin = if scoped { 0.10 } else { 0.06 };
    FLOOR.max(best - margin)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timeout_keeps_a_vector_that_landed_at_the_deadline() {
        assert!(
            matches!(plan_on_timeout(&Embedding::Done(Some(vec![1.0])), "m"), ("embed_provider", EmbedPlan::Vector(v, m)) if v == [1.0] && m == "m")
        );
        assert!(matches!(
            plan_on_timeout(&Embedding::Done(None), "m"),
            ("embed_failed", EmbedPlan::Unavailable)
        ));
        assert!(matches!(
            plan_on_timeout(&Embedding::Asking, "m"),
            ("embed_timeout", EmbedPlan::Pending)
        ));
        assert!(matches!(
            plan_on_timeout(&Embedding::Queued, "m"),
            ("embed_timeout", EmbedPlan::Unavailable)
        ));
    }
}
