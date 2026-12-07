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
mod seeds;
#[cfg(test)]
mod tests;

use std::sync::Arc;

use roaring::RoaringBitmap;

pub use cache::RecommendationCache;
pub(crate) use cache::Recommended;
pub(crate) use cache::{RecommendationStatus, on_favourite_added, on_item_viewed};
use candidates::Seed;

use crate::catalog::Recommendations;
use crate::search_request::Adult;
use crate::snapshot::Snapshot;
use crate::{ApiError, AppState};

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
    owned: Arc<[String]>,
    allowed: Arc<RoaringBitmap>,
    now: i64,
) -> Result<(candidates::UserProfile, Vec<u32>), ApiError> {
    tokio::task::spawn_blocking(move || {
        let profile = candidates::UserProfile::build(&snap.catalog, &seeds, &owned);
        let recalled = profile.recall(&snap.catalog, &allowed, now);
        (profile, recalled)
    })
    .await
    .map_err(|e| anyhow::anyhow!("recommend recall: {e}").into())
}

fn empty() -> Arc<Recommended> {
    Arc::new(Recommended {
        status: RecommendationStatus::Empty,
        version: 0,
        data: Recommendations::default(),
    })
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
    let (rows, owned_slugs) = tokio::try_join!(
        seeds::load(&s.pool, user_id),
        crate::account::owned_slugs(&s.pool, user_id)
    )?;
    let (seeds, excluded, embedded_seeds) = seeds::build_seeds(&snap.catalog, rows, now);
    // without a history, the owned avatars the catalogue lists are the whole profile
    let cold = seeds.is_empty();
    if cold
        && !owned_slugs
            .iter()
            .any(|slug| snap.catalog.profile.avatar_id(slug).is_some())
    {
        return Ok(empty());
    }

    let include_avatar_bodies = seeds
        .iter()
        .any(|seed| snap.catalog.is_avatar_item(seed.doc));
    let mut allowed = snap.catalog.allowed_adult(adult, include_avatar_bodies);
    allowed -= &excluded;
    if allowed.is_empty() && !cold {
        return Ok(Arc::new(Recommended {
            status: RecommendationStatus::Signals,
            version: s.recommendations.next_version(),
            data: Recommendations::default(),
        }));
    }

    let (status, data) = if embedded_seeds.is_empty() {
        (
            RecommendationStatus::Signals,
            run_cpu(|| score::rank(&snap.catalog, &seeds, &owned_slugs, &[], &[], &allowed, now)),
        )
    } else {
        let clusters = run_cpu(|| cluster::build_clusters(&embedded_seeds));
        let cluster_avatars: Vec<Vec<String>> = clusters
            .iter()
            .map(|c| candidates::cluster_top_avatars(&snap.catalog, &c.docs, &owned_slugs))
            .collect();
        let seeds_arc: Arc<[Seed]> = Arc::from(seeds);
        let owned_arc: Arc<[String]> = Arc::from(owned_slugs);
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
            recall_async(
                Arc::clone(snap),
                seeds_arc,
                owned_arc,
                Arc::clone(&allowed_arc),
                now
            ),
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

    // no owned avatar item is left to show, so the account still has no recommendations
    if cold && data.docs.is_empty() {
        return Ok(empty());
    }
    Ok(Arc::new(Recommended {
        status,
        version: s.recommendations.next_version(),
        data,
    }))
}
