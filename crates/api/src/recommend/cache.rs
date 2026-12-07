//! In-memory recommendation pool cache, concurrency budget, and instant patch on favourite changes.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rustc_hash::FxHashMap;
use tokio::sync::Semaphore;

use crate::AppState;
use crate::catalog::Recommendations;
use crate::search_request::Adult;

const CACHE_CAP: u64 = 2_000;
const CACHE_TTL_SECS: u64 = 120;
const FANOUT_PERMITS: usize = 8;
const MAX_TRACKED_USERS: usize = 8_192;
const ADULT_KEYS: [u8; 4] = [0, 1, 2, 3];

#[derive(Default)]
struct UserWrites {
    seq: u64,
    floor: u64,
    by_user: FxHashMap<i64, u64>,
}

impl UserWrites {
    fn current(&self, user_id: i64) -> u64 {
        self.by_user.get(&user_id).copied().unwrap_or(self.floor)
    }

    fn advance(&mut self, user_id: i64) -> u64 {
        self.seq += 1;
        if self.by_user.len() >= MAX_TRACKED_USERS && !self.by_user.contains_key(&user_id) {
            self.by_user.clear();
            self.floor = self.seq;
        }
        self.by_user.insert(user_id, self.seq);
        self.seq
    }
}

/// How the personalized recommendation pool was produced (`ItemPage.recommendation`, v1/items.rs).
#[derive(serde::Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub(crate) enum RecommendationStatus {
    /// Non-personalized views (`items`, `avatars`, `favourites`).
    Off,
    /// Multi-cluster pgvector HNSW retrieval fused with structured affinity scoring.
    Hybrid,
    /// Structured affinity scoring only (no item embeddings available or neighbour lookup failed).
    Signals,
    /// Signed-in user has no browsing history or favourites in the current catalogue.
    Empty,
}

pub(crate) struct Recommended {
    pub(crate) status: RecommendationStatus,
    pub(crate) version: u64,
    pub(crate) data: Recommendations,
}

/// Per-user, per-snapshot, per-adult recommendation pool cache with generation-guarded invalidation.
pub struct RecommendationCache {
    pub(super) entries: moka::sync::Cache<(i64, i64, u8), Arc<Recommended>>,
    writes: Mutex<UserWrites>,
    pool_ver: AtomicU64,
    fanout: Arc<Semaphore>,
}

impl RecommendationCache {
    pub fn new() -> Self {
        Self {
            entries: moka::sync::Cache::builder()
                .max_capacity(CACHE_CAP)
                .time_to_live(Duration::from_secs(CACHE_TTL_SECS))
                .support_invalidation_closures()
                .build(),
            writes: Mutex::new(UserWrites::default()),
            pool_ver: AtomicU64::new(1),
            fanout: Arc::new(Semaphore::new(FANOUT_PERMITS)),
        }
    }

    pub(super) fn next_version(&self) -> u64 {
        self.pool_ver.fetch_add(1, Ordering::Relaxed)
    }

    pub(super) fn writes(&self, user_id: i64) -> u64 {
        self.writes.lock().unwrap().current(user_id)
    }

    pub(super) fn fanout(&self) -> &Arc<Semaphore> {
        &self.fanout
    }

    /// Invalidates all cached recommendation pools for `user_id` after account list changes.
    pub(crate) fn invalidate(&self, user_id: i64) {
        let mut w = self.writes.lock().unwrap();
        w.advance(user_id);
        let _ = self
            .entries
            .invalidate_entries_if(move |&(uid, _, _), _| uid == user_id);
    }

    /// Caches `rec` when `writes` still matches `user_id` and `rec` is not a cold-start `Empty` result.
    pub(super) fn keep(
        &self,
        key @ (user_id, _, _): (i64, i64, u8),
        rec: Arc<Recommended>,
        writes: u64,
    ) {
        if rec.status == RecommendationStatus::Empty {
            return;
        }
        let w = self.writes.lock().unwrap();
        if w.current(user_id) == writes {
            self.entries.insert(key, rec);
        }
    }

    /// Advances write generation for `user_id`, drops `doc` from warm entries of `user_id` on `snap_version`,
    /// and returns `(key, epoch)` pairs needing background refresh.
    pub(super) fn exclude_doc(
        &self,
        user_id: i64,
        snap_version: i64,
        doc: Option<u32>,
    ) -> Vec<((i64, i64, u8), u64)> {
        let mut w = self.writes.lock().unwrap();
        let epoch = w.advance(user_id);
        let mut targets = Vec::new();
        for ak in ADULT_KEYS {
            let key = (user_id, snap_version, ak);
            let Some(cur) = self.entries.get(&key) else {
                continue;
            };
            if cur.status == RecommendationStatus::Empty {
                continue;
            }
            if let Some(d) = doc
                && cur.data.docs.contains(d)
            {
                let mut docs = cur.data.docs.clone();
                docs.remove(d);
                let mut scores = cur.data.scores.clone();
                scores.remove(&d);
                let patched = Arc::new(Recommended {
                    status: cur.status,
                    version: self.next_version(),
                    data: Recommendations { docs, scores },
                });
                self.entries.insert(key, patched);
            }
            targets.push((key, epoch));
        }
        targets
    }
}

/// Drops a newly viewed `item_id` from warm caches and advances write generation without spawning a rebuild.
pub(crate) fn on_item_viewed(s: &AppState, user_id: i64, item_id: i64) {
    let snap = s.snap.load_full();
    let doc = snap.catalog.doc(item_id);
    s.recommendations.exclude_doc(user_id, snap.version, doc);
}

/// Immediately hides newly favourited `item_id` from warm caches and triggers a bounded background refresh.
pub(crate) fn on_favourite_added(s: &Arc<AppState>, user_id: i64, item_id: i64) {
    let snap = s.snap.load_full();
    let doc = snap.catalog.doc(item_id);
    let targets = s.recommendations.exclude_doc(user_id, snap.version, doc);
    if targets.is_empty() {
        return;
    }
    let state = Arc::clone(s);
    tokio::spawn(async move {
        let Ok(_permit) = state.search_permits.try_acquire() else {
            return;
        };
        for (key @ (uid, ver, adult_key), epoch) in targets {
            let Some(adult) = Adult::from_key(adult_key) else {
                continue;
            };
            if state.recommendations.writes(uid) != epoch || state.snap.load().version != ver {
                return;
            }
            let now = chrono::Utc::now().timestamp();
            if let Ok(rec) = super::compute_for_user(&state, &snap, uid, adult, now).await {
                state.recommendations.keep(key, rec, epoch);
            }
        }
    });
}
