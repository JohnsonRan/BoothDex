//! Personalized multi-cluster hybrid recommendations (`/api/v1/me/recommendations`).

mod cache;
#[cfg(test)]
mod cache_tests;
mod candidates;
mod cluster;
#[cfg(test)]
mod db_tests;
#[cfg(test)]
mod eval_tests;
#[cfg(test)]
mod explore_tests;
mod hnsw;
mod score;
#[cfg(test)]
mod tests;

use std::sync::Arc;

use boothdex_core::embed::HalfVector;
use roaring::RoaringBitmap;
use rustc_hash::FxHashMap;

pub use cache::RecommendationCache;
pub(crate) use cache::Recommended;
pub(crate) use cache::{RecommendationStatus, on_favourite_added, on_item_viewed};
use candidates::Seed;
use cluster::EmbeddedSeed;

use crate::catalog::{Catalog, Recommendations};
use crate::search_request::Adult;
use crate::snapshot::Snapshot;
use crate::{ApiError, AppState};

const MAX_SEEDS: usize = 60;

type SeedRow = (i64, Option<i64>, bool, Option<HalfVector>);

fn seed_weight(at: Option<i64>, is_fav: bool, now: i64) -> f32 {
    let age_days = ((now - at.unwrap_or(now)).max(0) as f32) / 86_400.0;
    if is_fav {
        3.0 * (0.5_f32.powf(age_days / 45.0)).max(0.2)
    } else {
        1.0 * (0.5_f32.powf(age_days / 14.0)).max(0.15)
    }
}

fn build_seeds(
    catalog: &Catalog,
    rows: Vec<SeedRow>,
    now: i64,
) -> (Vec<Seed>, RoaringBitmap, Vec<EmbeddedSeed>) {
    let mut excluded = RoaringBitmap::new();
    let mut by_doc: FxHashMap<u32, (i64, Option<f32>, Option<f32>)> = FxHashMap::default();
    let mut raw_vectors: FxHashMap<i64, HalfVector> = FxHashMap::default();

    for (item_id, at, is_fav, emb) in rows {
        let Some(doc) = catalog.doc(item_id) else {
            continue;
        };
        excluded.insert(doc);
        let w = seed_weight(at, is_fav, now);
        let entry = by_doc.entry(doc).or_insert((item_id, None, None));
        if is_fav {
            entry.1 = Some(entry.1.map_or(w, |cur| cur.max(w)));
        } else {
            entry.2 = Some(entry.2.map_or(w, |cur| cur.max(w)));
        }
        if let Some(hv) = emb {
            raw_vectors.entry(item_id).or_insert(hv);
        }
    }

    let mut seeds: Vec<Seed> = by_doc
        .into_iter()
        .map(|(doc, (item_id, fav, view))| {
            let weight = match (fav, view) {
                (Some(f), Some(v)) => f + 0.5 * v,
                (Some(f), None) => f,
                (None, Some(v)) => v,
                (None, None) => 0.0,
            };
            Seed {
                doc,
                item_id,
                weight,
            }
        })
        .collect();
    seeds.sort_unstable_by(|a, b| {
        b.weight
            .total_cmp(&a.weight)
            .then(b.item_id.cmp(&a.item_id))
    });
    seeds.truncate(MAX_SEEDS);

    let embedded_seeds: Vec<EmbeddedSeed> = seeds
        .iter()
        .filter_map(|seed| {
            let hv = raw_vectors.remove(&seed.item_id)?;
            let mut vector: Vec<f32> = hv.as_slice().iter().map(|x| x.to_f32()).collect();
            cluster::normalize(&mut vector).then_some(EmbeddedSeed {
                doc: seed.doc,
                weight: seed.weight,
                vector,
            })
        })
        .collect();
    (seeds, excluded, embedded_seeds)
}

fn run_cpu<T>(f: impl FnOnce() -> T) -> T {
    if tokio::runtime::Handle::try_current()
        .is_ok_and(|h| h.runtime_flavor() == tokio::runtime::RuntimeFlavor::MultiThread)
    {
        tokio::task::block_in_place(f)
    } else {
        f()
    }
}

async fn recall_async(
    snap: Arc<Snapshot>,
    seeds: Arc<[Seed]>,
    allowed: Arc<RoaringBitmap>,
    now: i64,
) -> Result<(candidates::UserProfile, Vec<u32>), ApiError> {
    tokio::task::spawn_blocking(move || {
        let profile = candidates::UserProfile::build(&snap.catalog, &seeds);
        let recalled = profile.recall(&snap.catalog, &allowed, now);
        (profile, recalled)
    })
    .await
    .map_err(|e| anyhow::anyhow!("recommend recall: {e}").into())
}

/// Computes or reads cached personalized recommendations for `user_id` under `adult`.
pub(crate) async fn for_user(
    s: &AppState,
    snap: &Arc<Snapshot>,
    user_id: i64,
    adult: Adult,
    now: i64,
) -> Result<Arc<Recommended>, ApiError> {
    let key = (user_id, snap.version, adult.key());
    if let Some(hit) = s.recommendations.entries.get(&key) {
        return Ok(hit);
    }
    let writes = s.recommendations.writes(user_id);
    let rec = compute_for_user(s, snap, user_id, adult, now).await?;
    s.recommendations.keep(key, rec.clone(), writes);
    Ok(rec)
}

pub(super) async fn compute_for_user(
    s: &AppState,
    snap: &Arc<Snapshot>,
    user_id: i64,
    adult: Adult,
    now: i64,
) -> Result<Arc<Recommended>, ApiError> {
    let rows: Vec<SeedRow> = sqlx::query_as(
        "with raw as (
           (select item_id, extract(epoch from created_at)::bigint as at, true as is_fav,
                   row_number() over (order by created_at desc) as rn
            from favourites where user_id = $1)
           union all
           (select item_id, extract(epoch from viewed_at)::bigint as at, false as is_fav,
                   row_number() over (order by viewed_at desc) as rn
            from item_views where user_id = $1 order by viewed_at desc limit 500)
         )
         select r.item_id, r.at, r.is_fav,
                case when r.rn <= 80 then i.embedding end as embedding
         from raw r
         left join items i on r.rn <= 80 and i.id = r.item_id and i.embedding is not null",
    )
    .bind(user_id)
    .fetch_all(&s.pool)
    .await?;

    let (seeds, excluded, embedded_seeds) = build_seeds(&snap.catalog, rows, now);
    if seeds.is_empty() {
        return Ok(Arc::new(Recommended {
            status: RecommendationStatus::Empty,
            version: 0,
            data: Recommendations::default(),
        }));
    }

    let include_avatar_bodies = seeds
        .iter()
        .any(|seed| snap.catalog.is_avatar_item(seed.doc));
    let mut allowed = snap.catalog.allowed_adult(adult, include_avatar_bodies);
    allowed -= &excluded;
    if allowed.is_empty() {
        return Ok(Arc::new(Recommended {
            status: RecommendationStatus::Signals,
            version: s.recommendations.next_version(),
            data: Recommendations::default(),
        }));
    }

    let (status, data) = if embedded_seeds.is_empty() {
        (
            RecommendationStatus::Signals,
            run_cpu(|| score::rank(&snap.catalog, &seeds, &[], &[], &allowed, now)),
        )
    } else {
        let clusters = run_cpu(|| cluster::build_clusters(&embedded_seeds));
        let cluster_avatars: Vec<Vec<String>> = clusters
            .iter()
            .map(|c| candidates::cluster_top_avatars(&snap.catalog, &c.docs))
            .collect();
        let seeds_arc: Arc<[Seed]> = Arc::from(seeds);
        let allowed_arc = Arc::new(allowed);
        let (hits_res, recall_res) = tokio::join!(
            hnsw::retrieve_neighbours(
                &s.pool,
                &snap.catalog,
                s.recommendations.fanout(),
                &clusters,
                &cluster_avatars,
                &allowed_arc
            ),
            recall_async(Arc::clone(snap), seeds_arc, Arc::clone(&allowed_arc), now),
        );
        let (profile, recalled) = recall_res?;
        let shares: Vec<f32> = clusters.iter().map(|c| c.share).collect();
        match hits_res {
            Ok(hits) => {
                let status = if hits.iter().any(|h| !h.is_empty()) {
                    RecommendationStatus::Hybrid
                } else {
                    RecommendationStatus::Signals
                };
                let data = run_cpu(|| {
                    score::rank_with_profile(
                        &snap.catalog,
                        &profile,
                        &recalled,
                        &shares,
                        &hits,
                        now,
                    )
                });
                (status, data)
            }
            Err(e) => {
                eprintln!("recommendations: neighbours: {e:#}");
                let data = run_cpu(|| {
                    score::rank_with_profile(&snap.catalog, &profile, &recalled, &[], &[], now)
                });
                (RecommendationStatus::Signals, data)
            }
        }
    };

    Ok(Arc::new(Recommended {
        status,
        version: s.recommendations.next_version(),
        data,
    }))
}
