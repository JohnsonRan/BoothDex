//! Semantic-search embedding job, model-change invalidation and query-embedding cache pruning.

use anyhow::Result;
use boothdex_core::jobs::{JobKind, int_param};
use serde_json::Value;
use sqlx::PgPool;

use super::Ctx;

/// Hash of the text an item's embedding is made from, over unqualified `items` columns: the embed job takes it when it
/// reads an item and writes the vector only while it still matches. A macro, so the queries stay static strings.
macro_rules! embedding_fingerprint {
    () => {
        "md5(concat_ws(E'\\x1f', title, bio, translations->'en'->>'title', array_to_string(booth_tags, E'\\x1e')))"
    };
}

/// (id, title, booth_tags, translations.en.title, bio, input_fingerprint)
pub(super) type EmbedRow = (i64, String, Vec<String>, Option<String>, String, String);

macro_rules! embed_rows_select {
    ($filter:literal) => {
        concat!(
            "select id, title, booth_tags, translations->'en'->>'title', bio,
                    ",
            embedding_fingerprint!(),
            "
             from items
             where status = 'ok'",
            $filter,
            " and id < $1 order by id desc limit $2"
        )
    };
}

pub(super) const EMBED_ROWS_SELECT: &str = embed_rows_select!(" and embedding is null");
const ALL_EMBED_ROWS_SELECT: &str = embed_rows_select!("");

pub(super) const EMBEDDING_UPDATE: &str = concat!(
    "update items i set embedding = v.e
    from unnest($1::bigint[], $2::halfvec[], $3::text[]) as v(id, e, fp)
    where i.id = v.id and ",
    embedding_fingerprint!(),
    " = v.fp"
);

pub(super) async fn queue_embed(pool: &PgPool) -> Result<()> {
    sqlx::query(
        "insert into jobs (kind, params, created_by) select 'embed', '{}', 'enrich'
         where exists (select 1 from items where status = 'ok' and not needs_enrichment and embedding is null)
         on conflict do nothing",
    )
    .execute(pool)
    .await?;
    Ok(())
}

/// Embeddings for semantic search: every listed item without one (new, edited, or after a model change).
/// Runs until done; requests go out `batch` items at a time, `concurrency` at once.
pub async fn embed(ctx: &mut Ctx<'_>, params: &Value) -> Result<String> {
    use boothdex_core::embed;
    let c = boothdex_core::settings::ai(ctx.pool).await?;
    let (Some(_), Some(key), Some(model)) = (
        c.base_url.as_ref(),
        c.api_key.clone(),
        c.embed_model.clone(),
    ) else {
        return Ok("skipped: embeddings model not configured".into());
    };
    let batch = int_param(JobKind::Embed, params, "batch") as usize;
    let concurrency = int_param(JobKind::Embed, params, "concurrency") as usize;
    // for trial runs
    let limit = int_param(JobKind::Embed, params, "limit");

    // validate the destination first; when the model changes, keep old vectors and `embed_state` until the first
    // new-model batch succeeds through the checked client (a hostname refused by PublicOnly then erases nothing)
    let dest = ctx.provider.destination(&c)?;
    let previous: Option<String> =
        sqlx::query_scalar("select value->>'model' from app_settings where key = 'embed_state'")
            .fetch_optional(ctx.pool)
            .await?
            .flatten();
    let mut model_changed = previous.as_deref() != Some(model.as_str());
    let mut pending_clear = previous.is_some() && model_changed;

    let total: i64 = if pending_clear {
        sqlx::query_scalar("select count(*) from items where status = 'ok'")
            .fetch_one(ctx.pool)
            .await?
    } else {
        sqlx::query_scalar("select count(*) from items where status = 'ok' and embedding is null")
            .fetch_one(ctx.pool)
            .await?
    };
    // done: vectors written; sent: items sent to the provider, which bounds a trial run's `limit` even when
    // vectors are discarded because the item changed meanwhile
    let (mut done, mut sent, mut below) = (0i64, 0i64, i64::MAX);
    loop {
        // keyset paging: an item the provider can't embed is not fetched again in this run
        let query = if pending_clear {
            ALL_EMBED_ROWS_SELECT
        } else {
            EMBED_ROWS_SELECT
        };
        let rows: Vec<EmbedRow> = sqlx::query_as(query)
            .bind(below)
            .bind(((batch * concurrency) as i64).min(limit - sent))
            .fetch_all(ctx.pool)
            .await?;
        let Some(last) = rows.last() else { break };
        below = last.0;
        sent += rows.len() as i64;
        let chunks: Vec<Vec<(i64, String, String)>> = rows
            .chunks(batch)
            .map(|c| {
                c.iter()
                    .map(|(id, title, tags, en, bio, fp)| {
                        (
                            *id,
                            embed::document_text(title, en.as_deref(), tags, bio),
                            fp.clone(),
                        )
                    })
                    .collect()
            })
            .collect();
        let results = futures_util::future::try_join_all(chunks.iter().map(|c| {
            let inputs: Vec<String> = c.iter().map(|r| r.1.clone()).collect();
            let (dest, key, model) = (&dest, &key, &model);
            async move { embed::embed(dest, key, model, &inputs, 4).await }
        }))
        .await?;
        let (mut ids, mut vecs, mut fps) = (Vec::new(), Vec::new(), Vec::new());
        for (chunk, vectors) in chunks.iter().zip(results) {
            for ((id, _, fp), v) in chunk.iter().zip(vectors) {
                ids.push(*id);
                vecs.push(embed::HalfVector::from_f32_slice(&v));
                fps.push(fp.clone());
            }
        }
        let written = if model_changed {
            let mut tx = ctx.pool.begin().await?;
            let cleared = if pending_clear {
                Some(
                    sqlx::query("update items set embedding = null where embedding is not null")
                        .execute(&mut *tx)
                        .await?
                        .rows_affected(),
                )
            } else {
                None
            };
            save_embed_state(&mut *tx, &model).await?;
            let written = sqlx::query(EMBEDDING_UPDATE)
                .bind(&ids)
                .bind(&vecs)
                .bind(&fps)
                .execute(&mut *tx)
                .await?
                .rows_affected();
            if written == 0 {
                // every item in this batch changed in flight: roll back so old vectors and `embed_state` survive
                tx.rollback().await?;
            } else {
                tx.commit().await?;
                if let Some(n) = cleared {
                    ctx.log(&format!(
                        "model changed from {} to {model}: cleared {n} embeddings",
                        previous.as_deref().unwrap_or("-")
                    ))
                    .await?;
                }
                pending_clear = false;
                model_changed = false;
            }
            written
        } else {
            sqlx::query(EMBEDDING_UPDATE)
                .bind(&ids)
                .bind(&vecs)
                .bind(&fps)
                .execute(ctx.pool)
                .await?
                .rows_affected()
        };
        done += written as i64;
        if !ctx
            .progress(
                done,
                Some(total.min(limit)),
                &format!("embed: {done} of {}", total.min(limit)),
                false,
            )
            .await?
        {
            ctx.log("cancelled").await?;
            break;
        }
        if sent >= limit {
            break;
        }
    }
    if model_changed && !pending_clear {
        save_embed_state(ctx.pool, &model).await?;
    }
    if !pending_clear {
        prune_query_embeddings(ctx, &model).await?;
    }
    Ok(format!("{done} items embedded with {model}"))
}

async fn save_embed_state<'e, E: sqlx::PgExecutor<'e>>(exec: E, model: &str) -> Result<()> {
    sqlx::query("insert into app_settings (key, value) values ('embed_state', $1) on conflict (key) do update set value = excluded.value, updated_at = now()")
        .bind(serde_json::json!({ "model": model }))
        .execute(exec)
        .await?;
    Ok(())
}

/// Search-text cache: other models' rows are useless, stale ones and the long tail go.
async fn prune_query_embeddings(ctx: &Ctx<'_>, model: &str) -> Result<()> {
    let pruned = sqlx::query(
        "delete from query_embeddings where model <> $1 or last_used_at < now() - interval '90 days'
            or ctid in (select ctid from query_embeddings order by last_used_at desc offset 50000)",
    )
    .bind(model)
    .execute(ctx.pool)
    .await?
    .rows_affected();
    if pruned > 0 {
        ctx.log(&format!("pruned {pruned} cached search embeddings"))
            .await?;
    }
    Ok(())
}
