//! In-memory candidate recall for a structured user profile.

use roaring::RoaringBitmap;
use rustc_hash::FxHashMap;

use super::{KNOWN_LEAF_SHARE, UserProfile};
use crate::catalog::Catalog;

const STRUCTURED_CANDIDATES: usize = 800;
/// Trending items recalled per owned avatar without a history, at least.
const OWNED_AVATAR_MIN: usize = 80;
const TAG_FULL_LIMIT: u64 = 2_000;
const TAG_BROAD_TRENDING: usize = 500;
const TAG_UNSCOPED_TRENDING: usize = 1_500;
/// Trending items outside the known subcategories added to the pool, so the exploration share has candidates.
const EXPLORE_CANDIDATES: usize = 100;

impl UserProfile {
    pub(crate) fn recall(&self, catalog: &Catalog, allowed: &RoaringBitmap, now: i64) -> Vec<u32> {
        if !self.has_history {
            return self.recall_owned(catalog, allowed, now);
        }
        let mut seen = RoaringBitmap::new();
        let cat_aff: FxHashMap<u32, f32> = self
            .leaf_cat_aff
            .iter()
            .chain(&self.parent_cat_aff)
            .map(|(&c, &a)| (c, a))
            .collect();
        let top_cats = top_keys(&cat_aff, 4);
        let (top_avatars, owned_rest) = self.avatar_scopes(catalog);
        let scopes: Vec<&RoaringBitmap> = (top_avatars.iter())
            .filter_map(|&a| catalog.avatars.get(catalog.profile.avatar_name(a)))
            .chain(&owned_rest)
            .collect();
        let avatar_mask = scopes.iter().fold(RoaringBitmap::new(), |m, &s| m | s);

        for (tid, _) in top_keys(&self.booth_tag_aff, 8) {
            if let Some(bm) = catalog.booth_tags.get(catalog.profile.booth_tag_name(tid)) {
                add_tag_candidates(catalog, bm, allowed, &avatar_mask, &mut seen);
            }
        }
        for (tid, _) in top_keys(&self.smart_tag_aff, 6) {
            if let Some(bm) = catalog.smart_tags.get(catalog.profile.smart_tag_name(tid)) {
                add_tag_candidates(catalog, bm, allowed, &avatar_mask, &mut seen);
            }
        }
        for (sid, _) in top_keys(&self.shop_aff, 4) {
            if let Some(bm) = catalog.authors.get(catalog.profile.shop_name(sid)) {
                top_trending_from(catalog, &(bm & allowed), 40, &mut seen);
            }
        }

        for abm in &scopes {
            for &(cid, _) in &top_cats {
                let Some(cbm) = catalog.cats.get(catalog.profile.cat_name(cid)) else {
                    continue;
                };
                let combined = (*abm & cbm) & allowed;
                if !combined.is_empty() {
                    top_trending_from(catalog, &combined, 120, &mut seen);
                }
            }
        }

        if seen.len() < 200 {
            for &(cid, _) in &top_cats {
                if let Some(cbm) = catalog.cats.get(catalog.profile.cat_name(cid)) {
                    top_trending_from(catalog, &(cbm & allowed), 150, &mut seen);
                }
            }
            for abm in &scopes {
                top_trending_from(catalog, &(*abm & allowed), 150, &mut seen);
            }
        }
        if seen.len() < 200 {
            top_trending_from(catalog, allowed, 200, &mut seen);
        }

        let mut out = self.top_scored(catalog, &seen, now);

        // the exploration share (score.rs) needs items outside the known subcategories, and they would lose the cut above
        let mut known = RoaringBitmap::new();
        for (&c, _) in self
            .leaf_cat_aff
            .iter()
            .filter(|&(_, &a)| a >= KNOWN_LEAF_SHARE)
        {
            if let Some(bm) = catalog.cats.get(catalog.profile.cat_name(c)) {
                known |= bm;
            }
        }
        let scope = if avatar_mask.is_empty() {
            allowed - &known
        } else {
            (allowed & &avatar_mask) - &known
        };
        let mut explore = RoaringBitmap::new();
        top_trending_from(catalog, &scope, EXPLORE_CANDIDATES, &mut explore);
        explore -= out.iter().copied().collect::<RoaringBitmap>();
        out.extend(&explore);
        out
    }

    /// The three strongest avatars and, as one more scope, the owned avatars past them. A history without avatar items
    /// gets neither, so its recall stays unscoped whatever the account owns.
    fn avatar_scopes(&self, catalog: &Catalog) -> (Vec<u32>, Option<RoaringBitmap>) {
        if self.avatar_focus <= 0.0 {
            return (Vec::new(), None);
        }
        let top: Vec<u32> = top_keys(&self.avatar_aff, 3)
            .into_iter()
            .map(|(a, _)| a)
            .collect();
        let rest: Vec<u32> = (self.owned_avatars.iter().copied())
            .filter(|a| !top.contains(a))
            .collect();
        let owned_rest = (!rest.is_empty()).then(|| avatars_bitmap(catalog, &rest));
        (top, owned_rest)
    }

    /// Without a history, only the owned avatars' trending items, an even share each, so one large avatar does not
    /// crowd out the rest.
    fn recall_owned(&self, catalog: &Catalog, allowed: &RoaringBitmap, now: i64) -> Vec<u32> {
        let per_avatar =
            (STRUCTURED_CANDIDATES / self.owned_avatars.len().max(1)).max(OWNED_AVATAR_MIN);
        let mut seen = RoaringBitmap::new();
        for &a in &self.owned_avatars {
            if let Some(abm) = catalog.avatars.get(catalog.profile.avatar_name(a)) {
                top_trending_from(catalog, &(abm & allowed), per_avatar, &mut seen);
            }
        }
        self.top_scored(catalog, &seen, now)
    }

    fn top_scored(&self, catalog: &Catalog, seen: &RoaringBitmap, now: i64) -> Vec<u32> {
        let mut ranked: Vec<(u32, f32)> = seen
            .iter()
            .map(|d| (d, self.struct_score(catalog, d, now)))
            .collect();
        let cmp = |a: &(u32, f32), b: &(u32, f32)| {
            b.1.total_cmp(&a.1)
                .then_with(|| catalog.trending(b.0).total_cmp(&catalog.trending(a.0)))
                .then(a.0.cmp(&b.0))
        };
        if ranked.len() > STRUCTURED_CANDIDATES {
            ranked.select_nth_unstable_by(STRUCTURED_CANDIDATES - 1, cmp);
            ranked.truncate(STRUCTURED_CANDIDATES);
        }
        ranked.sort_unstable_by(cmp);
        ranked.into_iter().map(|(d, _)| d).collect()
    }
}

fn avatars_bitmap(catalog: &Catalog, avatar_ids: &[u32]) -> RoaringBitmap {
    let mut mask = RoaringBitmap::new();
    for &aid in avatar_ids {
        if let Some(abm) = catalog.avatars.get(catalog.profile.avatar_name(aid)) {
            mask |= abm;
        }
    }
    mask
}

fn top_keys(map: &FxHashMap<u32, f32>, limit: usize) -> Vec<(u32, f32)> {
    let mut items: Vec<(u32, f32)> = map.iter().map(|(&k, &v)| (k, v)).collect();
    items.sort_unstable_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    items.truncate(limit);
    items
}

fn add_tag_candidates(
    catalog: &Catalog,
    bm: &RoaringBitmap,
    allowed: &RoaringBitmap,
    avatar_mask: &RoaringBitmap,
    seen: &mut RoaringBitmap,
) {
    let cand = bm & allowed;
    if cand.len() <= TAG_FULL_LIMIT {
        *seen |= cand;
    } else if !avatar_mask.is_empty() {
        let matched = &cand & avatar_mask;
        if matched.len() <= TAG_FULL_LIMIT {
            *seen |= matched;
        } else {
            top_trending_from(catalog, &matched, TAG_FULL_LIMIT as usize, seen);
        }
        top_trending_from(catalog, &cand, TAG_BROAD_TRENDING, seen);
    } else {
        top_trending_from(catalog, &cand, TAG_UNSCOPED_TRENDING, seen);
    }
}

fn top_trending_from(
    catalog: &Catalog,
    bitmap: &RoaringBitmap,
    limit: usize,
    out: &mut RoaringBitmap,
) {
    let mut docs: Vec<u32> = bitmap.iter().collect();
    if docs.len() > limit {
        docs.select_nth_unstable_by(limit - 1, |a, b| {
            catalog
                .trending(*b)
                .total_cmp(&catalog.trending(*a))
                .then(a.cmp(b))
        });
        docs.truncate(limit);
    }
    out.extend(docs);
}
