//! Concurrent pgvector HNSW candidate retrieval across interest clusters.

use std::sync::Arc;

use anyhow::Result;
use boothdex_core::embed::HalfVector;
use roaring::RoaringBitmap;
use rustc_hash::FxHashMap;
use sqlx::PgPool;
use tokio::sync::Semaphore;
use tokio::task::JoinSet;

use super::cluster::InterestCluster;
use crate::catalog::Catalog;

const PRIMARY_EF_SEARCH: i32 = 150;
const SECONDARY_EF_SEARCH: i32 = 90;
const SCOPED_EF_SEARCH: i32 = 100;
const PRIMARY_LIMIT: i64 = 150;
const SECONDARY_LIMIT: i64 = 100;
const SCOPED_LIMIT: i64 = 100;
const MAX_SCOPED_CLUSTERS: usize = 2;
const MAX_SCOPED_AVATARS: usize = 3;
pub(super) const MIN_SCOPED_AVATAR_ITEMS: u64 = 5_000;
const MAX_PARALLEL_WORKERS: usize = 4;

struct QuerySpec {
    cluster_idx: usize,
    center: Vec<f32>,
    ef: i32,
    limit: i64,
    avatars: Option<Vec<String>>,
}

/// Queries pgvector HNSW across clusters concurrently (bounded by `fanout`) using read-only transactions.
pub(super) async fn retrieve_neighbours(
    pool: &PgPool,
    catalog: &Catalog,
    fanout: &Arc<Semaphore>,
    clusters: &[InterestCluster],
    cluster_avatars: &[Vec<String>],
    allowed: &RoaringBitmap,
) -> Result<Vec<Vec<(u32, f32)>>> {
    if clusters.is_empty() {
        return Ok(Vec::new());
    }

    let mut tasks = Vec::with_capacity(clusters.len() + MAX_SCOPED_CLUSTERS);
    for (k, c) in clusters.iter().enumerate() {
        let (ef, limit) = if k == 0 {
            (PRIMARY_EF_SEARCH, PRIMARY_LIMIT)
        } else {
            (SECONDARY_EF_SEARCH, SECONDARY_LIMIT)
        };
        tasks.push(QuerySpec {
            cluster_idx: k,
            center: c.center.clone(),
            ef,
            limit,
            avatars: None,
        });
    }
    let mut scoped_added = 0usize;
    for (k, avatars) in cluster_avatars.iter().enumerate() {
        if scoped_added >= MAX_SCOPED_CLUSTERS {
            break;
        }
        // Only run DB avatar-scoped HNSW for large avatars; Postgres otherwise abandons HNSW for a slow table sort.
        let popular: Vec<String> = avatars
            .iter()
            .filter(|slug| catalog.avatars.len(slug) >= MIN_SCOPED_AVATAR_ITEMS)
            .take(MAX_SCOPED_AVATARS)
            .cloned()
            .collect();
        if !popular.is_empty() {
            tasks.push(QuerySpec {
                cluster_idx: k,
                center: clusters[k].center.clone(),
                ef: SCOPED_EF_SEARCH,
                limit: SCOPED_LIMIT,
                avatars: Some(popular),
            });
            scoped_added += 1;
        }
    }

    let extra_wanted = tasks.len().saturating_sub(1).min(MAX_PARALLEL_WORKERS - 1);
    let mut permits = Vec::with_capacity(extra_wanted);
    for _ in 0..extra_wanted {
        let Ok(p) = fanout.clone().try_acquire_owned() else {
            break;
        };
        permits.push(p);
    }
    let worker_count = 1 + permits.len();
    let mut buckets: Vec<Vec<QuerySpec>> = (0..worker_count).map(|_| Vec::new()).collect();
    for (idx, task) in tasks.into_iter().enumerate() {
        buckets[idx % worker_count].push(task);
    }

    let mut set = JoinSet::new();
    for bucket in buckets {
        let pool = pool.clone();
        set.spawn(run_worker(pool, bucket));
    }

    let mut per_cluster: Vec<FxHashMap<u32, f32>> =
        (0..clusters.len()).map(|_| FxHashMap::default()).collect();
    while let Some(res) = set.join_next().await {
        for (k, rows) in res?? {
            collect_allowed(catalog, allowed, rows, &mut per_cluster[k]);
        }
    }
    drop(permits);

    Ok(per_cluster
        .into_iter()
        .map(|map| {
            let mut list: Vec<(u32, f32)> = map.into_iter().collect();
            list.sort_unstable_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
            list
        })
        .collect())
}

async fn run_worker(pool: PgPool, tasks: Vec<QuerySpec>) -> Result<Vec<(usize, Vec<(i64, f64)>)>> {
    let mut tx = pool.begin().await?;
    sqlx::query("set transaction read only")
        .execute(&mut *tx)
        .await?;
    let mut cur_ef = 0i32;
    let mut cur_relaxed = false;
    let mut out = Vec::with_capacity(tasks.len());

    for task in tasks {
        if task.ef != cur_ef {
            let sql = match task.ef {
                150 => "set local hnsw.ef_search = 150",
                100 => "set local hnsw.ef_search = 100",
                _ => "set local hnsw.ef_search = 90",
            };
            sqlx::query(sql).execute(&mut *tx).await?;
            cur_ef = task.ef;
        }
        if task.avatars.is_some() && !cur_relaxed {
            sqlx::query("set local hnsw.iterative_scan = relaxed_order")
                .execute(&mut *tx)
                .await?;
            cur_relaxed = true;
        }
        let rows: Vec<(i64, f64)> = match &task.avatars {
            None => {
                sqlx::query_as(
                    "select id, 1 - (embedding <=> $1::halfvec) from items
                     where embedding is not null and status = 'ok'
                     order by embedding <=> $1::halfvec limit $2",
                )
                .bind(HalfVector::from_f32_slice(&task.center))
                .bind(task.limit)
                .fetch_all(&mut *tx)
                .await?
            }
            Some(avatars) => {
                sqlx::query_as(
                    "select id, 1 - (embedding <=> $1::halfvec) from items
                     where embedding is not null and status = 'ok'
                       and id in (select item_id from item_avatars where avatar_slug = any($2))
                     order by embedding <=> $1::halfvec limit $3",
                )
                .bind(HalfVector::from_f32_slice(&task.center))
                .bind(avatars)
                .bind(task.limit)
                .fetch_all(&mut *tx)
                .await?
            }
        };
        out.push((task.cluster_idx, rows));
    }

    tx.commit().await?;
    Ok(out)
}

fn collect_allowed(
    catalog: &Catalog,
    allowed: &RoaringBitmap,
    rows: Vec<(i64, f64)>,
    out: &mut FxHashMap<u32, f32>,
) {
    for (id, sim) in rows {
        let sim = sim as f32;
        if !sim.is_finite() {
            continue;
        }
        if let Some(doc) = catalog.doc(id)
            && allowed.contains(doc)
        {
            out.entry(doc)
                .and_modify(|s| *s = s.max(sim))
                .or_insert(sim);
        }
    }
}
