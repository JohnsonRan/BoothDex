//! Weighted spherical k-means interest clustering on unit item embeddings.

use boothdex_core::embed::DIMS;

const MAX_CLUSTERS: usize = 4;
const MERGE_SIM: f32 = 0.82;
const KMEANS_ITERS: usize = 3;

pub(super) struct EmbeddedSeed {
    pub(super) doc: u32,
    pub(super) weight: f32,
    pub(super) vector: Vec<f32>,
}

pub(super) struct InterestCluster {
    pub(super) center: Vec<f32>,
    pub(super) weight: f32,
    pub(super) share: f32,
    pub(super) docs: Vec<(u32, f32)>,
}

/// Normalizes `v` to unit length in place; returns `false` for wrong length, non-finite values, or near-zero norm.
pub(super) fn normalize(v: &mut [f32]) -> bool {
    if v.len() != DIMS || !v.iter().all(|x| x.is_finite()) {
        return false;
    }
    let norm_sq = v.iter().map(|x| x * x).sum::<f32>();
    if !norm_sq.is_finite() || norm_sq <= 1e-12 {
        return false;
    }
    let norm = norm_sq.sqrt();
    v.iter_mut().for_each(|x| *x /= norm);
    true
}

/// Vectorized cosine dot product over unit `DIMS`-length vectors (`DIMS` is a multiple of 8).
fn dot(a: &[f32], b: &[f32]) -> f32 {
    let mut lanes = [0.0f32; 8];
    for (x, y) in a.as_chunks::<8>().0.iter().zip(b.as_chunks::<8>().0) {
        for i in 0..8 {
            lanes[i] += x[i] * y[i];
        }
    }
    lanes.iter().sum()
}

/// Clusters normalized seed embeddings into up to `MAX_CLUSTERS` distinct interest centers, ordered by weight.
pub(super) fn build_clusters(seeds: &[EmbeddedSeed]) -> Vec<InterestCluster> {
    if seeds.is_empty() {
        return Vec::new();
    }
    let mut order: Vec<usize> = (0..seeds.len()).collect();
    order.sort_unstable_by(|&a, &b| {
        seeds[b]
            .weight
            .total_cmp(&seeds[a].weight)
            .then(seeds[b].doc.cmp(&seeds[a].doc))
    });

    let mut centers = vec![seeds[order[0]].vector.clone()];
    while centers.len() < MAX_CLUSTERS {
        let mut best: Option<(f32, usize)> = None;
        for &idx in &order {
            let max_sim = centers
                .iter()
                .map(|c| dot(&seeds[idx].vector, c))
                .fold(f32::NEG_INFINITY, f32::max);
            if max_sim >= MERGE_SIM {
                continue;
            }
            let score = seeds[idx].weight * (1.0 - max_sim);
            if best.is_none_or(|(best_score, _)| score > best_score) {
                best = Some((score, idx));
            }
        }
        let Some((_, next_idx)) = best else { break };
        centers.push(seeds[next_idx].vector.clone());
    }

    let mut assignments = vec![0usize; seeds.len()];
    for _ in 0..KMEANS_ITERS {
        assign_seeds(seeds, &centers, &mut assignments);
        let mut sums = vec![vec![0.0f32; DIMS]; centers.len()];
        for (i, &cluster_idx) in assignments.iter().enumerate() {
            let w = seeds[i].weight;
            for (s, &x) in sums[cluster_idx].iter_mut().zip(&seeds[i].vector) {
                *s += w * x;
            }
        }
        centers = sums
            .into_iter()
            .filter(|s| s.iter().any(|&x| x != 0.0))
            .filter_map(|mut s| normalize(&mut s).then_some(s))
            .collect();
        if centers.is_empty() {
            return Vec::new();
        }
    }

    assign_seeds(seeds, &centers, &mut assignments);
    let mut buckets: Vec<Vec<(u32, f32)>> = vec![Vec::new(); centers.len()];
    let mut weights = vec![0.0f32; centers.len()];
    for (i, &cluster_idx) in assignments.iter().enumerate() {
        buckets[cluster_idx].push((seeds[i].doc, seeds[i].weight));
        weights[cluster_idx] += seeds[i].weight;
    }

    let total_weight: f32 = weights.iter().sum();
    if total_weight <= 0.0 {
        return Vec::new();
    }

    let mut clusters: Vec<InterestCluster> = centers
        .into_iter()
        .zip(weights)
        .zip(buckets)
        .filter(|((_, w), docs)| *w > 0.0 && !docs.is_empty())
        .map(|((center, weight), docs)| InterestCluster {
            center,
            weight,
            share: weight / total_weight,
            docs,
        })
        .collect();
    clusters.sort_unstable_by(|a, b| {
        b.weight.total_cmp(&a.weight).then_with(|| {
            b.docs
                .first()
                .map(|d| d.0)
                .cmp(&a.docs.first().map(|d| d.0))
        })
    });
    clusters
}

fn assign_seeds(seeds: &[EmbeddedSeed], centers: &[Vec<f32>], assignments: &mut [usize]) {
    for (seed, slot) in seeds.iter().zip(assignments.iter_mut()) {
        let mut best_idx = 0usize;
        let mut best_sim = f32::NEG_INFINITY;
        for (j, center) in centers.iter().enumerate() {
            let sim = dot(&seed.vector, center);
            if sim > best_sim {
                best_sim = sim;
                best_idx = j;
            }
        }
        *slot = best_idx;
    }
}
