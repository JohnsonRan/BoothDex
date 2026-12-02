//! Structured user profile extraction and in-memory candidate recall.

use roaring::RoaringBitmap;
use rustc_hash::FxHashMap;

use crate::catalog::Catalog;

const STRUCTURED_CANDIDATES: usize = 800;
const BROAD_TAG_SHARE: f32 = 0.15;
const MAX_CLUSTER_AVATARS: usize = 3;
const MIN_AVATAR_SHARE: f32 = 0.15;
const TAG_FULL_LIMIT: u64 = 2_000;
const TAG_BROAD_TRENDING: usize = 500;
const TAG_UNSCOPED_TRENDING: usize = 1_500;
/// The tag score divides the matched affinity by the root of an item's tag count, at least this many, so a long tag
/// list does not match by volume and a single shared tag does not score fully.
const TAG_NORM_FLOOR: usize = 4;
/// What a parent category counts for against a matching subcategory: a jacket is half a match for a dress history.
const PARENT_CAT_SHARE: f32 = 0.5;
/// A subcategory the history knows carries at least this share of its main one; below it, a seed's secondary
/// category (a hat also filed as casual wear) does not make the whole subcategory familiar.
const KNOWN_LEAF_SHARE: f32 = 0.25;
/// Trending items outside the known subcategories added to the pool, so the exploration share has candidates.
const EXPLORE_CANDIDATES: usize = 100;

#[derive(Clone)]
pub(super) struct Seed {
    pub(super) doc: u32,
    pub(super) item_id: i64,
    pub(super) weight: f32,
}

pub(super) struct UserProfile {
    avatar_aff: FxHashMap<u32, f32>,
    avatar_focus: f32,
    shop_aff: FxHashMap<u32, f32>,
    leaf_cat_aff: FxHashMap<u32, f32>,
    parent_cat_aff: FxHashMap<u32, f32>,
    smart_tag_aff: FxHashMap<u32, f32>,
    booth_tag_aff: FxHashMap<u32, f32>,
}

impl UserProfile {
    pub(super) fn build(catalog: &Catalog, seeds: &[Seed]) -> Self {
        let total_w = seeds.iter().map(|s| s.weight).sum::<f32>().max(1e-6);
        let listed = catalog.listed().max(1) as f32;

        let mut avatar_seed_w = 0.0f32;
        let mut raw_avatar: FxHashMap<u32, f32> = FxHashMap::default();
        let mut raw_shop: FxHashMap<u32, f32> = FxHashMap::default();
        let mut raw_leaf: FxHashMap<u32, f32> = FxHashMap::default();
        let mut raw_parent: FxHashMap<u32, f32> = FxHashMap::default();
        let mut raw_smart: FxHashMap<u32, f32> = FxHashMap::default();
        let mut raw_booth: FxHashMap<u32, f32> = FxHashMap::default();

        for s in seeds {
            *raw_shop.entry(catalog.shop_of(s.doc)).or_default() += s.weight;

            let avs = catalog.profile.avatars_of(s.doc);
            if !avs.is_empty() {
                avatar_seed_w += s.weight;
                let add = s.weight / (avs.len() as f32).sqrt();
                for &a in avs {
                    *raw_avatar.entry(a).or_default() += add;
                }
            }

            let (parents, leaves): (Vec<u32>, Vec<u32>) = catalog.profile.cats_of(s.doc).iter().partition(|&&c| catalog.profile.is_parent_cat(c));
            for (cats, raw) in [(&leaves, &mut raw_leaf), (&parents, &mut raw_parent)] {
                for &c in cats {
                    *raw.entry(c).or_default() += s.weight / cats.len() as f32;
                }
            }

            for &t in catalog.profile.smart_tags_of(s.doc) {
                *raw_smart.entry(t).or_default() += s.weight;
            }
            for &t in catalog.profile.booth_tags_of(s.doc) {
                *raw_booth.entry(t).or_default() += s.weight;
            }
        }

        let avatar_focus = (avatar_seed_w / total_w).clamp(0.0, 1.0);
        let shop_aff = raw_shop.into_iter().map(|(k, w)| (k, (w / total_w).sqrt().clamp(0.0, 1.0))).collect();

        let smart_tag_aff = idf_normalize(raw_smart, listed, |id| catalog.smart_tags.len(catalog.profile.smart_tag_name(id)) as f32);
        let booth_tag_aff = idf_normalize(raw_booth, listed, |id| catalog.booth_tags.len(catalog.profile.booth_tag_name(id)) as f32);

        Self {
            avatar_aff: scale_to_max(raw_avatar),
            avatar_focus,
            shop_aff,
            leaf_cat_aff: scale_to_max(raw_leaf),
            parent_cat_aff: scale_to_max(raw_parent),
            smart_tag_aff,
            booth_tag_aff,
        }
    }

    pub(super) fn struct_score(&self, catalog: &Catalog, doc: u32, now: i64) -> f32 {
        let avs = catalog.profile.avatars_of(doc);
        let avatar_score = if avs.is_empty() {
            // an item without an avatar fits any avatar: half a match for a history of avatar items, a full one for a
            // history without them; categories and the exploration share decide how often it shows
            1.0 - 0.5 * self.avatar_focus
        } else {
            avs.iter().filter_map(|a| self.avatar_aff.get(a)).copied().fold(0.0f32, f32::max)
        };

        let smart = catalog.profile.smart_tags_of(doc);
        let booth = catalog.profile.booth_tags_of(doc);
        let matched: f32 = smart.iter().filter_map(|t| self.smart_tag_aff.get(t)).chain(booth.iter().filter_map(|t| self.booth_tag_aff.get(t))).sum();
        let tag_score = (matched / ((smart.len() + booth.len()).max(TAG_NORM_FLOOR) as f32).sqrt()).min(1.0);

        let cat_score = catalog
            .profile
            .cats_of(doc)
            .iter()
            .map(|c| self.leaf_cat_aff.get(c).copied().unwrap_or(0.0).max(PARENT_CAT_SHARE * self.parent_cat_aff.get(c).copied().unwrap_or(0.0)))
            .fold(0.0f32, f32::max);
        let shop_score = self.shop_aff.get(&catalog.shop_of(doc)).copied().unwrap_or(0.0);

        let likes_norm = ((1.0 + catalog.likes(doc).max(0) as f32).ln() / 9.0).clamp(0.0, 1.0);
        let age_days = ((now - catalog.published(doc)).max(0) as f32) / 86_400.0;
        let recency = 0.5_f32.powf(age_days / 180.0);
        let quality_score = 0.5 * likes_norm + 0.5 * recency;

        0.35 * avatar_score + 0.30 * tag_score + 0.15 * cat_score + 0.12 * shop_score + 0.08 * quality_score
    }

    /// Whether `doc` lies outside the subcategories the history knows (an item without a category does too).
    pub(super) fn explores(&self, catalog: &Catalog, doc: u32) -> bool {
        !catalog.profile.cats_of(doc).iter().any(|c| self.leaf_cat_aff.get(c).is_some_and(|&a| a >= KNOWN_LEAF_SHARE))
    }

    pub(super) fn recall(&self, catalog: &Catalog, allowed: &RoaringBitmap, now: i64) -> Vec<u32> {
        let mut seen = RoaringBitmap::new();
        let top_avatars = top_keys(&self.avatar_aff, 3);
        let cat_aff: FxHashMap<u32, f32> = self.leaf_cat_aff.iter().chain(&self.parent_cat_aff).map(|(&c, &a)| (c, a)).collect();
        let top_cats = top_keys(&cat_aff, 4);
        let mut avatar_mask = RoaringBitmap::new();
        for &(aid, _) in &top_avatars {
            if let Some(abm) = catalog.avatars.get(catalog.profile.avatar_name(aid)) {
                avatar_mask |= abm;
            }
        }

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

        for &(aid, _) in &top_avatars {
            let Some(abm) = catalog.avatars.get(catalog.profile.avatar_name(aid)) else { continue };
            for &(cid, _) in &top_cats {
                let Some(cbm) = catalog.cats.get(catalog.profile.cat_name(cid)) else { continue };
                let combined = (abm & cbm) & allowed;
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
            for &(aid, _) in &top_avatars {
                if let Some(abm) = catalog.avatars.get(catalog.profile.avatar_name(aid)) {
                    top_trending_from(catalog, &(abm & allowed), 150, &mut seen);
                }
            }
        }
        if seen.len() < 200 {
            top_trending_from(catalog, allowed, 200, &mut seen);
        }

        let mut ranked: Vec<(u32, f32)> = seen.iter().map(|d| (d, self.struct_score(catalog, d, now))).collect();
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
        let mut out: Vec<u32> = ranked.into_iter().map(|(d, _)| d).collect();

        // the exploration share (score.rs) needs items outside the known subcategories, and they would lose the cut above
        let mut known = RoaringBitmap::new();
        for (&c, _) in self.leaf_cat_aff.iter().filter(|&(_, &a)| a >= KNOWN_LEAF_SHARE) {
            if let Some(bm) = catalog.cats.get(catalog.profile.cat_name(c)) {
                known |= bm;
            }
        }
        let scope = if avatar_mask.is_empty() { allowed - &known } else { (allowed & &avatar_mask) - &known };
        let mut explore = RoaringBitmap::new();
        top_trending_from(catalog, &scope, EXPLORE_CANDIDATES, &mut explore);
        explore -= out.iter().copied().collect::<RoaringBitmap>();
        out.extend(&explore);
        out
    }
}

fn idf_normalize(raw: FxHashMap<u32, f32>, listed: f32, df_of: impl Fn(u32) -> f32) -> FxHashMap<u32, f32> {
    scale_to_max(
        raw.into_iter()
            .filter_map(|(id, w)| {
                let df = df_of(id);
                (df > 0.0 && df <= BROAD_TAG_SHARE * listed).then(|| (id, w * (1.0 + listed / (10.0 + df)).ln()))
            })
            .collect(),
    )
}

/// Scales affinities so the strongest is 1: the main interest of a broad history counts as fully as that of a narrow
/// one, and the profile's signals share one scale.
fn scale_to_max(raw: FxHashMap<u32, f32>) -> FxHashMap<u32, f32> {
    let max = raw.values().copied().fold(0.0f32, f32::max);
    if max <= 0.0 {
        return FxHashMap::default();
    }
    raw.into_iter().map(|(k, w)| (k, w / max)).collect()
}

/// Top avatar slugs representing at least `MIN_AVATAR_SHARE` of a cluster's avatar-carrying seed weight.
pub(super) fn cluster_top_avatars(catalog: &Catalog, cluster_docs: &[(u32, f32)]) -> Vec<String> {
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
    let mut kept: Vec<(u32, f32)> = counts.into_iter().filter(|&(_, w)| w / avatar_seed_w >= MIN_AVATAR_SHARE).collect();
    kept.sort_unstable_by(|a, b| b.1.total_cmp(&a.1).then_with(|| catalog.profile.avatar_name(a.0).cmp(catalog.profile.avatar_name(b.0))));
    kept.into_iter().take(MAX_CLUSTER_AVATARS).map(|(a, _)| catalog.profile.avatar_name(a).to_owned()).collect()
}

fn top_keys(map: &FxHashMap<u32, f32>, limit: usize) -> Vec<(u32, f32)> {
    let mut items: Vec<(u32, f32)> = map.iter().map(|(&k, &v)| (k, v)).collect();
    items.sort_unstable_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    items.truncate(limit);
    items
}

fn add_tag_candidates(catalog: &Catalog, bm: &RoaringBitmap, allowed: &RoaringBitmap, avatar_mask: &RoaringBitmap, seen: &mut RoaringBitmap) {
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

fn top_trending_from(catalog: &Catalog, bitmap: &RoaringBitmap, limit: usize, out: &mut RoaringBitmap) {
    let mut docs: Vec<u32> = bitmap.iter().collect();
    if docs.len() > limit {
        docs.select_nth_unstable_by(limit - 1, |a, b| catalog.trending(*b).total_cmp(&catalog.trending(*a)).then(a.cmp(b)));
        docs.truncate(limit);
    }
    out.extend(docs);
}
