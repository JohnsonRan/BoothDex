use std::sync::Arc;

use super::cache::Recommended;
use super::*;

fn sample_rec(docs_list: &[u32], ver: u64) -> Arc<Recommended> {
    let docs: roaring::RoaringBitmap = docs_list.iter().copied().collect();
    let scores = docs_list
        .iter()
        .enumerate()
        .map(|(i, &d)| (d, (docs_list.len() - i) as f32))
        .collect();
    Arc::new(Recommended {
        status: RecommendationStatus::Hybrid,
        version: ver,
        data: Recommendations { docs, scores },
    })
}

#[test]
fn cache_never_stores_empty_and_invalidate_guards_stale_writes() {
    let c = RecommendationCache::new();
    let writes = c.writes(1);
    let empty = Arc::new(Recommended {
        status: RecommendationStatus::Empty,
        version: 0,
        data: Recommendations::default(),
    });
    c.keep((1, 1, 0), empty, writes);
    assert!(c.entries.get(&(1, 1, 0)).is_none());

    let hybrid = sample_rec(&[], 1);
    c.invalidate(1);
    c.keep((1, 1, 0), hybrid.clone(), writes);
    assert!(
        c.entries.get(&(1, 1, 0)).is_none(),
        "stale write racing with invalidate must be dropped"
    );

    c.keep((1, 1, 0), hybrid, c.writes(1));
    assert!(c.entries.get(&(1, 1, 0)).is_some());
    c.invalidate(1);
    c.entries.run_pending_tasks();
    assert!(c.entries.get(&(1, 1, 0)).is_none());
}

#[test]
fn exclude_doc_patches_cached_entry_and_bumps_generation() {
    let c = RecommendationCache::new();
    let v0 = c.next_version();
    let rec = sample_rec(&[10, 20], v0);
    c.keep((1, 7, 0), rec, c.writes(1));

    let targets = c.exclude_doc(1, 7, Some(10));
    assert_eq!(targets.len(), 1);
    let (key, epoch) = targets[0];
    assert_eq!(key, (1, 7, 0));

    let patched = c.entries.get(&(1, 7, 0)).unwrap();
    assert!(!patched.data.docs.contains(10) && patched.data.docs.contains(20));
    assert!(!patched.data.scores.contains_key(&10));
    assert!(patched.version > v0);

    // A later invalidate advances writes so the earlier background refresh generation is rejected
    c.invalidate(1);
    c.keep(key, sample_rec(&[], 99), epoch);
    c.entries.run_pending_tasks();
    assert!(c.entries.get(&key).is_none());
}

#[test]
fn exclude_doc_advances_writes_even_when_cache_is_cold() {
    let c = RecommendationCache::new();
    let stale_writes = c.writes(42);
    let targets = c.exclude_doc(42, 3, Some(10));
    assert!(targets.is_empty());
    assert!(c.writes(42) > stale_writes);

    c.keep((42, 3, 0), sample_rec(&[10, 20], 5), stale_writes);
    assert!(
        c.entries.get(&(42, 3, 0)).is_none(),
        "cold stale write racing with exclude_doc must be dropped"
    );
}

#[test]
fn exclude_doc_bumps_pool_version_only_when_entry_is_patched() {
    let c = RecommendationCache::new();
    let initial = c.next_version();
    c.keep((7, 2, 0), sample_rec(&[10, 20], initial), c.writes(7));

    // Unlisted/non-member doc leaves the pool content and version intact while advancing writes
    let targets_miss = c.exclude_doc(7, 2, Some(999));
    assert_eq!(targets_miss.len(), 1);
    assert_eq!(c.entries.get(&(7, 2, 0)).unwrap().version, initial);

    // Member doc clones, removes the doc, and advances the pool version monotonically
    let targets_hit = c.exclude_doc(7, 2, Some(10));
    assert_eq!(targets_hit.len(), 1);
    let patched = c.entries.get(&(7, 2, 0)).unwrap();
    assert!(!patched.data.docs.contains(10));
    assert!(patched.version > initial);
}

#[test]
fn writes_are_isolated_per_user() {
    let c = RecommendationCache::new();
    let w_a = c.writes(1);

    // Account B's view exclusion and invalidation never block Account A's concurrent keep
    c.exclude_doc(2, 1, Some(10));
    c.invalidate(2);
    c.keep((1, 1, 0), sample_rec(&[10, 20], c.next_version()), w_a);
    assert!(c.entries.get(&(1, 1, 0)).is_some());

    // Account A's own exclude_doc still invalidates Account A's stale write
    let w_a2 = c.writes(1);
    c.exclude_doc(1, 2, Some(10));
    c.keep((1, 2, 0), sample_rec(&[10, 20], c.next_version()), w_a2);
    assert!(c.entries.get(&(1, 2, 0)).is_none());
}
