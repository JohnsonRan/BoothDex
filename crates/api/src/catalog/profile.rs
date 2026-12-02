//! Compact per-document forward profile indexes for recommendation scoring and diversity.

use roaring::RoaringBitmap;
use rustc_hash::FxHashMap;

use super::{Catalog, Index};
use crate::search_request::Adult;

#[derive(Default)]
pub struct Recommendations {
    pub docs: RoaringBitmap,
    pub scores: FxHashMap<u32, f32>,
}

#[derive(Clone, Copy)]
pub enum Scope<'a> {
    Favourites(&'a RoaringBitmap),
    ForYou(&'a Recommendations),
}

/// Compressed sparse row mapping from document index (`u32`) to sorted feature IDs (`u32`).
pub(crate) struct Csr {
    names: Vec<String>,
    starts: Vec<u32>,
    ids: Vec<u32>,
}

impl Csr {
    /// Builds a forward CSR lookup from an inverted `Index`, sorting feature keys deterministically.
    pub(crate) fn from_index(index: &Index, doc_count: usize) -> Self {
        let mut entries: Vec<(&String, &RoaringBitmap)> = index.entries().collect();
        entries.sort_unstable_by(|a, b| a.0.cmp(b.0));

        let mut names = Vec::with_capacity(entries.len());
        let mut doc_entries: Vec<Vec<u32>> = vec![Vec::new(); doc_count];
        for (id, (key, bitmap)) in entries.into_iter().enumerate() {
            names.push((*key).clone());
            let fid = id as u32;
            for d in bitmap {
                if let Some(slot) = doc_entries.get_mut(d as usize) {
                    slot.push(fid);
                }
            }
        }

        let mut starts = Vec::with_capacity(doc_count + 1);
        starts.push(0);
        let total: usize = doc_entries.iter().map(Vec::len).sum();
        let mut ids = Vec::with_capacity(total);
        for list in doc_entries {
            ids.extend(list);
            starts.push(ids.len() as u32);
        }
        Self { names, starts, ids }
    }

    pub(crate) fn ids_of(&self, doc: u32) -> &[u32] {
        let idx = doc as usize;
        let start = self.starts[idx] as usize;
        let end = self.starts[idx + 1] as usize;
        &self.ids[start..end]
    }

    pub(crate) fn name(&self, id: u32) -> &str {
        &self.names[id as usize]
    }
}

/// Forward metadata profile for every document in `Catalog`.
pub(crate) struct DocProfile {
    shop_of: Vec<u32>,
    shop_names: Vec<String>,
    avatars: Csr,
    cats: Csr,
    smart_tags: Csr,
    booth_tags: Csr,
}

impl DocProfile {
    /// Builds the forward profile from the inverted catalog indexes.
    pub(crate) fn build(
        authors: &Index,
        avatars: &Index,
        cats: &Index,
        smart_tags: &Index,
        booth_tags: &Index,
        doc_count: usize,
    ) -> Self {
        let mut author_entries: Vec<(&String, &RoaringBitmap)> = authors.entries().collect();
        author_entries.sort_unstable_by(|a, b| a.0.cmp(b.0));
        let mut shop_of = vec![0u32; doc_count];
        let mut shop_names = Vec::with_capacity(author_entries.len());
        for (shop_id, (name, bitmap)) in author_entries.into_iter().enumerate() {
            shop_names.push((*name).clone());
            let sid = shop_id as u32;
            for d in bitmap {
                if let Some(slot) = shop_of.get_mut(d as usize) {
                    *slot = sid;
                }
            }
        }

        Self {
            shop_of,
            shop_names,
            avatars: Csr::from_index(avatars, doc_count),
            cats: Csr::from_index(cats, doc_count),
            smart_tags: Csr::from_index(smart_tags, doc_count),
            booth_tags: Csr::from_index(booth_tags, doc_count),
        }
    }

    pub(crate) fn shop_of(&self, doc: u32) -> u32 {
        self.shop_of[doc as usize]
    }

    pub(crate) fn shop_of_slice(&self) -> &[u32] {
        &self.shop_of
    }

    pub(crate) fn shop_name(&self, shop_id: u32) -> &str {
        &self.shop_names[shop_id as usize]
    }

    pub(crate) fn avatars_of(&self, doc: u32) -> &[u32] {
        self.avatars.ids_of(doc)
    }

    pub(crate) fn avatar_name(&self, id: u32) -> &str {
        self.avatars.name(id)
    }

    pub(crate) fn cats_of(&self, doc: u32) -> &[u32] {
        self.cats.ids_of(doc)
    }

    pub(crate) fn cat_name(&self, id: u32) -> &str {
        self.cats.name(id)
    }

    pub(crate) fn smart_tags_of(&self, doc: u32) -> &[u32] {
        self.smart_tags.ids_of(doc)
    }

    pub(crate) fn smart_tag_name(&self, id: u32) -> &str {
        self.smart_tags.name(id)
    }

    pub(crate) fn booth_tags_of(&self, doc: u32) -> &[u32] {
        self.booth_tags.ids_of(doc)
    }

    pub(crate) fn booth_tag_name(&self, id: u32) -> &str {
        self.booth_tags.name(id)
    }
}

impl Catalog {
    pub(crate) fn doc(&self, id: i64) -> Option<u32> {
        self.doc_of.get(&id).copied()
    }

    pub(crate) fn shop_of(&self, doc: u32) -> u32 {
        self.profile.shop_of(doc)
    }

    pub(crate) fn likes(&self, doc: u32) -> i32 {
        self.likes[doc as usize]
    }

    pub(crate) fn published(&self, doc: u32) -> i64 {
        self.published[doc as usize]
    }

    pub(crate) fn trending(&self, doc: u32) -> f32 {
        self.trending[doc as usize]
    }

    pub(crate) fn is_avatar_item(&self, doc: u32) -> bool {
        self.avatar_items.contains(doc)
    }

    /// The listed docs permitted under `adult`, optionally keeping avatar body listings.
    pub(crate) fn allowed_adult(&self, adult: Adult, include_avatar_bodies: bool) -> RoaringBitmap {
        self.adult_allowed[include_avatar_bodies as usize][adult.key() as usize].clone()
    }

    /// Doc set for item ids (e.g. a user's favourites); unknown ids are skipped.
    pub fn docs_for(&self, ids: &[i64]) -> RoaringBitmap {
        ids.iter().filter_map(|id| self.doc_of.get(id)).copied().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csr_and_doc_profile_resolve_deterministic_ids_and_empty_docs() {
        let mut authors = Index::default();
        authors.add("ShopB", 0);
        authors.add("ShopA", 1);
        authors.add("ShopB", 2);

        let mut avatars = Index::default();
        avatars.add("shinano", 0);
        avatars.add("manuka", 0);
        avatars.add("shinano", 2);

        let mut cats = Index::default();
        cats.add("hair", 0);
        cats.add("clothing", 2);

        let mut smart_tags = Index::default();
        smart_tags.add("bob", 0);
        smart_tags.add("dress", 2);

        let mut booth_tags = Index::default();
        booth_tags.add("ショート", 0);

        let profile = DocProfile::build(&authors, &avatars, &cats, &smart_tags, &booth_tags, 3);

        // Deterministic alphabetical order: ShopA -> 0, ShopB -> 1
        assert_eq!(profile.shop_name(profile.shop_of(0)), "ShopB");
        assert_eq!(profile.shop_name(profile.shop_of(1)), "ShopA");
        assert_eq!(profile.shop_name(profile.shop_of(2)), "ShopB");
        assert_eq!(profile.shop_of(1), 0);
        assert_eq!(profile.shop_of(0), 1);

        // Multi-value doc 0 gets sorted avatar IDs ("manuka", "shinano")
        let a0: Vec<&str> = profile.avatars_of(0).iter().map(|&id| profile.avatar_name(id)).collect();
        assert_eq!(a0, ["manuka", "shinano"]);

        // Empty doc 1 has no avatars, categories, or smart tags
        assert!(profile.avatars_of(1).is_empty());
        assert!(profile.cats_of(1).is_empty());
        assert!(profile.smart_tags_of(1).is_empty());

        // Doc 2 lookup
        assert_eq!(profile.cats_of(2).iter().map(|&id| profile.cat_name(id)).collect::<Vec<_>>(), ["clothing"]);
        assert_eq!(profile.smart_tags_of(2).iter().map(|&id| profile.smart_tag_name(id)).collect::<Vec<_>>(), ["dress"]);
    }
}
