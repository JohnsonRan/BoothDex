//! Avatar affinities of a profile and the avatars that scope a cluster's neighbour search; owned avatars lead both.

use rustc_hash::FxHashMap;

use super::scale_to_max;
use crate::catalog::Catalog;

const MAX_CLUSTER_AVATARS: usize = 3;
const MIN_AVATAR_SHARE: f32 = 0.15;
/// Every owned avatar scores at least this, above any avatar the account browsed but does not own.
const OWNED_AVATAR_FLOOR: f32 = 0.85;
const OWNED_HISTORY_BONUS: f32 = 0.15;
const UNOWNED_AVATAR_SCALE: f32 = 0.6;

/// Catalogue ids of the owned avatar `slugs` in registration order; an avatar the catalogue no longer lists is left
/// out. The account's list holds each slug once (`owned_avatars` primary key).
pub(super) fn owned_ids(catalog: &Catalog, slugs: &[String]) -> Vec<u32> {
    slugs
        .iter()
        .filter_map(|slug| catalog.profile.avatar_id(slug))
        .collect()
}

/// Scales the history's avatar weights so the strongest is 1. With owned avatars, each owned one scores
/// `OWNED_AVATAR_FLOOR` plus a bonus for its share of the history, and a browsed avatar the account does not own scores
/// at most `UNOWNED_AVATAR_SCALE`.
pub(super) fn avatar_affinity(raw: FxHashMap<u32, f32>, owned: &[u32]) -> FxHashMap<u32, f32> {
    if owned.is_empty() {
        return scale_to_max(raw);
    }
    let owned_w: Vec<f32> = owned
        .iter()
        .map(|id| raw.get(id).copied().unwrap_or(0.0))
        .collect();
    let max_owned = owned_w.iter().copied().fold(0.0f32, f32::max);
    let mut aff: FxHashMap<u32, f32> = scale_to_max(raw)
        .into_iter()
        .map(|(id, a)| (id, a * UNOWNED_AVATAR_SCALE))
        .collect();
    for (&id, w) in owned.iter().zip(owned_w) {
        let bonus = if max_owned > 0.0 {
            OWNED_HISTORY_BONUS * w / max_owned
        } else {
            0.0
        };
        aff.insert(id, OWNED_AVATAR_FLOOR + bonus);
    }
    aff
}

/// Avatar slugs that scope a cluster's neighbour search; none for a cluster without avatar items. Owned avatars large
/// enough for scoped HNSW come first by their weight in the cluster, then in registration order; without an eligible
/// owned avatar, the cluster's top avatars that carry at least `MIN_AVATAR_SHARE` of its avatar weight.
pub(crate) fn cluster_top_avatars(
    catalog: &Catalog,
    cluster_docs: &[(u32, f32)],
    owned_slugs: &[String],
) -> Vec<String> {
    cluster_top_avatars_with_min(
        catalog,
        cluster_docs,
        owned_slugs,
        super::super::hnsw::MIN_SCOPED_AVATAR_ITEMS,
    )
}

pub(crate) fn cluster_top_avatars_with_min(
    catalog: &Catalog,
    cluster_docs: &[(u32, f32)],
    owned_slugs: &[String],
    min_items: u64,
) -> Vec<String> {
    let mut avatar_seed_w = 0.0f32;
    let mut counts: FxHashMap<u32, f32> = FxHashMap::default();
    for &(doc, w) in cluster_docs {
        let avs = catalog.profile.avatars_of(doc);
        if !avs.is_empty() {
            avatar_seed_w += w;
            let add = w / (avs.len() as f32).sqrt();
            for &a in avs {
                *counts.entry(a).or_default() += add;
            }
        }
    }
    if avatar_seed_w <= 0.0 {
        return Vec::new();
    }
    let mut owned: Vec<u32> = owned_ids(catalog, owned_slugs)
        .into_iter()
        .filter(|&a| catalog.avatars.len(catalog.profile.avatar_name(a)) >= min_items)
        .collect();
    if !owned.is_empty() {
        let weight = |a: &u32| counts.get(a).copied().unwrap_or(0.0);
        // a stable sort keeps registration order among equal weights
        owned.sort_by(|a, b| weight(b).total_cmp(&weight(a)));
        return owned
            .into_iter()
            .take(MAX_CLUSTER_AVATARS)
            .map(|a| catalog.profile.avatar_name(a).to_owned())
            .collect();
    }
    let mut kept: Vec<(u32, f32)> = counts
        .into_iter()
        .filter(|&(_, w)| w / avatar_seed_w >= MIN_AVATAR_SHARE)
        .collect();
    kept.sort_unstable_by(|a, b| {
        b.1.total_cmp(&a.1).then_with(|| {
            catalog
                .profile
                .avatar_name(a.0)
                .cmp(catalog.profile.avatar_name(b.0))
        })
    });
    kept.into_iter()
        .take(MAX_CLUSTER_AVATARS)
        .map(|(a, _)| catalog.profile.avatar_name(a).to_owned())
        .collect()
}
