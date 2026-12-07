//! Structured user profile extraction and scoring; `recall` gathers the candidates it scores.

use rustc_hash::FxHashMap;

use crate::catalog::Catalog;

mod recall;

const BROAD_TAG_SHARE: f32 = 0.15;
const MAX_CLUSTER_AVATARS: usize = 3;
const MIN_AVATAR_SHARE: f32 = 0.15;
/// The tag score divides the matched affinity by the root of an item's tag count, at least this many, so a long tag
/// list does not match by volume and a single shared tag does not score fully.
const TAG_NORM_FLOOR: usize = 4;
/// What a parent category counts for against a matching subcategory: a jacket is half a match for a dress history.
const PARENT_CAT_SHARE: f32 = 0.5;
/// A subcategory the history knows carries at least this share of its main one; below it, a seed's secondary
/// category (a hat also filed as casual wear) does not make the whole subcategory familiar.
const KNOWN_LEAF_SHARE: f32 = 0.25;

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

            let (parents, leaves): (Vec<u32>, Vec<u32>) = catalog
                .profile
                .cats_of(s.doc)
                .iter()
                .partition(|&&c| catalog.profile.is_parent_cat(c));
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
        let shop_aff = raw_shop
            .into_iter()
            .map(|(k, w)| (k, (w / total_w).sqrt().clamp(0.0, 1.0)))
            .collect();

        let smart_tag_aff = idf_normalize(raw_smart, listed, |id| {
            catalog.smart_tags.len(catalog.profile.smart_tag_name(id)) as f32
        });
        let booth_tag_aff = idf_normalize(raw_booth, listed, |id| {
            catalog.booth_tags.len(catalog.profile.booth_tag_name(id)) as f32
        });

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
            avs.iter()
                .filter_map(|a| self.avatar_aff.get(a))
                .copied()
                .fold(0.0f32, f32::max)
        };

        let smart = catalog.profile.smart_tags_of(doc);
        let booth = catalog.profile.booth_tags_of(doc);
        let matched: f32 = smart
            .iter()
            .filter_map(|t| self.smart_tag_aff.get(t))
            .chain(booth.iter().filter_map(|t| self.booth_tag_aff.get(t)))
            .sum();
        let tag_score =
            (matched / ((smart.len() + booth.len()).max(TAG_NORM_FLOOR) as f32).sqrt()).min(1.0);

        let cat_score = catalog
            .profile
            .cats_of(doc)
            .iter()
            .map(|c| {
                self.leaf_cat_aff
                    .get(c)
                    .copied()
                    .unwrap_or(0.0)
                    .max(PARENT_CAT_SHARE * self.parent_cat_aff.get(c).copied().unwrap_or(0.0))
            })
            .fold(0.0f32, f32::max);
        let shop_score = self
            .shop_aff
            .get(&catalog.shop_of(doc))
            .copied()
            .unwrap_or(0.0);

        let likes_norm = ((1.0 + catalog.likes(doc).max(0) as f32).ln() / 9.0).clamp(0.0, 1.0);
        let age_days = ((now - catalog.published(doc)).max(0) as f32) / 86_400.0;
        let recency = 0.5_f32.powf(age_days / 180.0);
        let quality_score = 0.5 * likes_norm + 0.5 * recency;

        0.35 * avatar_score
            + 0.30 * tag_score
            + 0.15 * cat_score
            + 0.12 * shop_score
            + 0.08 * quality_score
    }

    /// Whether `doc` lies outside the subcategories the history knows (an item without a category does too).
    pub(super) fn explores(&self, catalog: &Catalog, doc: u32) -> bool {
        !catalog.profile.cats_of(doc).iter().any(|c| {
            self.leaf_cat_aff
                .get(c)
                .is_some_and(|&a| a >= KNOWN_LEAF_SHARE)
        })
    }
}

fn idf_normalize(
    raw: FxHashMap<u32, f32>,
    listed: f32,
    df_of: impl Fn(u32) -> f32,
) -> FxHashMap<u32, f32> {
    scale_to_max(
        raw.into_iter()
            .filter_map(|(id, w)| {
                let df = df_of(id);
                (df > 0.0 && df <= BROAD_TAG_SHARE * listed)
                    .then(|| (id, w * (1.0 + listed / (10.0 + df)).ln()))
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
