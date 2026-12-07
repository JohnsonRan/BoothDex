//! Hybrid scoring fusion and diversity-preserving reranking.

use roaring::RoaringBitmap;
use rustc_hash::FxHashMap;

use super::candidates::{Seed, UserProfile};
use crate::catalog::{Catalog, Recommendations};

const MAX_POOL: usize = 500;
const SHOP_CAP_TOP30: usize = 2;
const SHOP_CAP_TOP100: usize = 4;
const SHOP_CAP_ALL: usize = 12;
/// The share of the greedy top that goes to items outside the history's known subcategories: For You guesses, so it
/// shows some items the history does not predict (owner, 2026-12-02).
const EXPLORE_SHARE: f32 = 0.2;
/// Candidates scanned per pick on each side of the exploration split, so a pool led by one side still offers the other.
const SCAN_PER_SIDE: usize = 400;

struct Candidate {
    doc: u32,
    shop: u32,
    cluster: Option<usize>,
    explore: bool,
    base_score: f32,
}

/// Fuses vector neighbours and structured profile matches into a diversity-reranked pool of up to `MAX_POOL` docs.
pub(super) fn rank(
    catalog: &Catalog,
    seeds: &[Seed],
    owned_slugs: &[String],
    cluster_shares: &[f32],
    vector_hits: &[Vec<(u32, f32)>],
    allowed: &RoaringBitmap,
    now: i64,
) -> Recommendations {
    if allowed.is_empty() {
        return Recommendations::default();
    }
    let profile = UserProfile::build(catalog, seeds, owned_slugs);
    let recalled = profile.recall(catalog, allowed, now);
    rank_with_profile(
        catalog,
        &profile,
        &recalled,
        cluster_shares,
        vector_hits,
        now,
    )
}

/// Fuses pre-recalled structured candidates with pgvector hits under `profile`.
pub(super) fn rank_with_profile(
    catalog: &Catalog,
    profile: &UserProfile,
    recalled: &[u32],
    cluster_shares: &[f32],
    vector_hits: &[Vec<(u32, f32)>],
    now: i64,
) -> Recommendations {
    let active_clusters = vector_hits.iter().filter(|h| !h.is_empty()).count();
    if recalled.is_empty() && active_clusters == 0 {
        return Recommendations::default();
    }
    let mut best_vec: FxHashMap<u32, (f32, usize)> = FxHashMap::default();

    for (k, hits) in vector_hits.iter().enumerate() {
        if hits.is_empty() {
            continue;
        }
        let best = hits[0].1;
        let p80 = hits[hits.len().min(100) - 1].1;
        let denom = (best - p80).max(0.05);
        let share_weight = 0.7 + 0.3 * cluster_shares.get(k).copied().unwrap_or(1.0);
        for (rank_idx, &(doc, sim)) in hits.iter().enumerate() {
            let rel_sim = ((sim - p80) / denom).clamp(0.0, 1.0);
            let rank_sim = 1.0 / (1.0 + rank_idx as f32 / 40.0);
            let score = (0.5 * rel_sim + 0.5 * rank_sim) * share_weight;
            best_vec
                .entry(doc)
                .and_modify(|cur| {
                    if score > cur.0 {
                        *cur = (score, k);
                    }
                })
                .or_insert((score, k));
        }
    }

    let mut pool_docs: FxHashMap<u32, Option<(f32, usize)>> =
        best_vec.iter().map(|(&d, &v)| (d, Some(v))).collect();
    for &d in recalled {
        pool_docs.entry(d).or_insert(None);
    }

    let has_vectors = active_clusters > 0;
    let mut candidates: Vec<Candidate> = pool_docs
        .into_iter()
        .map(|(doc, vec_info)| {
            let struct_score = profile.struct_score(catalog, doc, now);
            let (base_score, cluster) = match (has_vectors, vec_info) {
                (true, Some((vec_score, k))) => (0.55 * vec_score + 0.45 * struct_score, Some(k)),
                (true, None) => (0.45 * struct_score, None),
                (false, _) => (struct_score, None),
            };
            Candidate {
                doc,
                shop: catalog.shop_of(doc),
                cluster,
                explore: profile.explores(catalog, doc),
                base_score,
            }
        })
        .collect();
    candidates.sort_unstable_by(|a, b| {
        b.base_score
            .total_cmp(&a.base_score)
            .then_with(|| catalog.trending(b.doc).total_cmp(&catalog.trending(a.doc)))
            .then(a.doc.cmp(&b.doc))
    });

    let targets: Vec<f32> = if active_clusters >= 2 {
        let clamped: Vec<f32> = cluster_shares.iter().map(|s| s.clamp(0.15, 0.60)).collect();
        let sum: f32 = clamped.iter().sum::<f32>().max(1e-6);
        clamped.into_iter().map(|s| s / sum).collect()
    } else {
        Vec::new()
    };

    let selected = rerank_diverse(&candidates, &targets);
    let total = selected.len();
    let docs: RoaringBitmap = selected.iter().copied().collect();
    let scores = selected
        .into_iter()
        .enumerate()
        .map(|(i, doc)| (doc, (total - i) as f32))
        .collect();
    Recommendations { docs, scores }
}

fn rerank_diverse(candidates: &[Candidate], targets: &[f32]) -> Vec<u32> {
    let mut used = vec![false; candidates.len()];
    let mut shop_counts: FxHashMap<u32, usize> = FxHashMap::default();
    let mut cluster_counts = vec![0usize; targets.len()];
    // picks so far that stay in the history's subcategories (0) and that explore (1)
    let mut side_counts = [0usize; 2];
    let mut selected = Vec::with_capacity(candidates.len().min(MAX_POOL));

    let greedy_limit = candidates.len().min(100).min(MAX_POOL);
    for rank_idx in 0..greedy_limit {
        let cap = if rank_idx < 30 {
            SHOP_CAP_TOP30
        } else {
            SHOP_CAP_TOP100
        };
        let mut best: Option<(usize, f32)> = None;
        let mut scanned = [0usize; 2];
        for (i, c) in candidates.iter().enumerate() {
            let side = c.explore as usize;
            if scanned[side] >= SCAN_PER_SIDE {
                if scanned[1 - side] >= SCAN_PER_SIDE {
                    break;
                }
                continue;
            }
            if used[i] {
                continue;
            }
            let sc = shop_counts.get(&c.shop).copied().unwrap_or(0);
            if sc >= cap {
                continue;
            }
            let mut adj = c.base_score / (1.0 + 0.35 * sc as f32);
            if let (false, Some(k)) = (targets.is_empty(), c.cluster) {
                let expected = targets[k] * (rank_idx + 1) as f32;
                let excess = (cluster_counts[k] as f32 - expected).max(0.0);
                adj /= 1.0 + 0.5 * excess;
            }
            let share = if c.explore {
                EXPLORE_SHARE
            } else {
                1.0 - EXPLORE_SHARE
            };
            let excess = (side_counts[side] as f32 - share * (rank_idx + 1) as f32).max(0.0);
            adj /= 1.0 + 0.5 * excess;
            if best.is_none_or(|(_, best_adj)| adj > best_adj) {
                best = Some((i, adj));
            }
            scanned[side] += 1;
        }
        let Some((pick, _)) = best else { break };
        used[pick] = true;
        side_counts[candidates[pick].explore as usize] += 1;
        *shop_counts.entry(candidates[pick].shop).or_default() += 1;
        if let Some(k) = candidates[pick].cluster
            && let Some(slot) = cluster_counts.get_mut(k)
        {
            *slot += 1;
        }
        selected.push(candidates[pick].doc);
    }

    for (i, c) in candidates.iter().enumerate() {
        if selected.len() >= MAX_POOL {
            break;
        }
        if used[i] {
            continue;
        }
        let sc = shop_counts.entry(c.shop).or_default();
        if *sc < SHOP_CAP_ALL {
            *sc += 1;
            used[i] = true;
            selected.push(c.doc);
        }
    }

    if selected.len() < MAX_POOL {
        for (i, c) in candidates.iter().enumerate() {
            if selected.len() >= MAX_POOL {
                break;
            }
            if !used[i] {
                selected.push(c.doc);
            }
        }
    }

    selected
}
