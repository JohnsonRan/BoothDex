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
    /// the favourites, and their ranks when the search orders by them (`Catalog::ranks_of`)
    Favourites(&'a RoaringBitmap, Option<&'a FxHashMap<u32, f32>>),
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

    /// Keeps only the features whose names pass `keep`; feature ids and names stay as they were.
    fn retain(&mut self, keep: impl Fn(&str) -> bool) {
        let kept: Vec<bool> = self.names.iter().map(|n| keep(n)).collect();
        let mut starts = Vec::with_capacity(self.starts.len());
        starts.push(0);
        let mut ids = Vec::with_capacity(self.ids.len());
        for span in self.starts.windows(2) {
            ids.extend(
                self.ids[span[0] as usize..span[1] as usize]
                    .iter()
                    .copied()
                    .filter(|&id| kept[id as usize]),
            );
            starts.push(ids.len() as u32);
        }
        self.starts = starts;
        self.ids = ids;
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

    pub(crate) fn id_of(&self, name: &str) -> Option<u32> {
        self.names
            .binary_search_by(|n| n.as_str().cmp(name))
            .ok()
            .map(|i| i as u32)
    }
}

/// Forward metadata profile for every document in `Catalog`.
pub(crate) struct DocProfile {
    shop_of: Vec<u32>,
    shop_names: Vec<String>,
    avatars: Csr,
    cats: Csr,
    /// By category id: a top-level category, which every item of its subcategories carries too.
    parent_cats: Vec<bool>,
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
            parent_cats: Vec::new(),
            smart_tags: Csr::from_index(smart_tags, doc_count),
            booth_tags: Csr::from_index(booth_tags, doc_count),
        }
    }

    /// Leaves the BOOTH tags and smart tags that `drop_booth` and `drop_smart` name out of the profile; the catalogue's
    /// own tag indexes keep them.
    pub(crate) fn drop_tags(
        &mut self,
        drop_booth: impl Fn(&str) -> bool,
        drop_smart: impl Fn(&str) -> bool,
    ) {
        self.booth_tags.retain(|t| !drop_booth(t));
        self.smart_tags.retain(|t| !drop_smart(t));
    }

    /// Marks the categories `is_parent` names as top-level.
    pub(crate) fn mark_parent_cats(&mut self, is_parent: impl Fn(&str) -> bool) {
        self.parent_cats = self.cats.names.iter().map(|n| is_parent(n)).collect();
    }

    pub(crate) fn is_parent_cat(&self, id: u32) -> bool {
        self.parent_cats.get(id as usize).copied().unwrap_or(false)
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

    pub(crate) fn avatar_id(&self, slug: &str) -> Option<u32> {
        self.avatars.id_of(slug)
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
        ids.iter()
            .filter_map(|id| self.doc_of.get(id))
            .copied()
            .collect()
    }

    /// Each doc of `ids` scored by its place there, the first highest.
    pub fn ranks_of(&self, ids: &[i64]) -> FxHashMap<u32, f32> {
        ids.iter()
            .enumerate()
            .filter_map(|(n, id)| Some((*self.doc_of.get(id)?, (ids.len() - n) as f32)))
            .collect()
    }
}
