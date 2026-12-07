//! A search as typed values. `v1::query::Query::search` reads them from a query string and applies every default,
//! filter and clamp of the search parameters there, so `Catalog::search` only matches on them.

use chrono::NaiveDate;

use crate::text::fold_width;

#[derive(Clone)]
pub struct SearchRequest {
    /// never blank
    pub q: Option<String>,
    pub view: View,
    /// avatar bodies only, of this support, within a personal view (`kind=avatar` of version 1)
    pub bodies: Option<Support>,
    /// female or male; applies in the avatar view and to `bodies`
    pub gender: Option<String>,
    pub adult: Adult,
    pub avatars: Vec<String>,
    pub authors: Vec<String>,
    pub tags: Vec<String>,
    pub btags: Vec<String>,
    pub bc: Vec<String>,
    pub sc: Vec<String>,
    /// `sc` matches primary categories only
    pub scp: bool,
    pub extags: Vec<String>,
    pub exbtags: Vec<String>,
    /// `if`, known features only
    pub features: Vec<String>,
    pub free: bool,
    pub pmin: i32,
    pub pmax: i32,
    pub range: Option<Range>,
    pub sort: Sort,
    pub asc: bool,
    pub page: usize,
    pub page_size: usize,
}

#[derive(Clone, Copy)]
pub enum View {
    Items,
    Avatars(Support),
    Favourites,
    ForYou,
}

#[derive(Clone, Copy)]
pub enum Support {
    Supported,
    Unsupported,
    All,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Adult {
    Safe,
    Include,
    Only,
    Suggestive,
}

impl Adult {
    pub fn key(self) -> u8 {
        match self {
            Self::Safe => 0,
            Self::Include => 1,
            Self::Only => 2,
            Self::Suggestive => 3,
        }
    }

    pub fn from_key(key: u8) -> Option<Self> {
        match key {
            0 => Some(Self::Safe),
            1 => Some(Self::Include),
            2 => Some(Self::Only),
            3 => Some(Self::Suggestive),
            _ => None,
        }
    }
}

#[derive(Clone, Copy)]
pub enum Range {
    Days(i64),
    Custom {
        from: Option<NaiveDate>,
        to: Option<NaiveDate>,
    },
}

#[derive(Clone, Copy)]
pub enum Sort {
    /// by relevance when there is a text query, else trending
    Relevant,
    Newest,
    Price,
    Likes,
    Title,
    Trending,
    /// the personal view's favourites, newest favourite first
    Favourited,
}

/// What a whole text query names when it refers to one item (`item_reference`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ItemReference {
    /// a BOOTH item link: it names the item whether or not the catalogue has it
    Link(i64),
    /// a number of at least `MIN_ITEM_DIGITS` digits: it names an item only when the catalogue has that id
    Number(i64),
}

/// Shorter numbers are prices and years ("1000", "2024"), searched as text.
const MIN_ITEM_DIGITS: usize = 5;

/// Reads the whole query, trimmed and folded (`fold_width`), as a BOOTH item link or an item number. A link is
/// `booth.pm/<lang>/items/<id>` or `<shop>.booth.pm/items/<id>`, with an optional `http://` or `https://`, `www.`,
/// trailing `/`, query string and fragment; any other path or host is text.
pub fn item_reference(q: &str) -> Option<ItemReference> {
    let q = fold_width(q.trim());
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    if q.len() >= MIN_ITEM_DIGITS && digits(&q) {
        return q.parse().ok().map(ItemReference::Number);
    }
    let rest = q
        .strip_prefix("https://")
        .or_else(|| q.strip_prefix("http://"))
        .unwrap_or(&q);
    let rest = rest.strip_prefix("www.").unwrap_or(rest);
    let rest = rest.split(['?', '#']).next().unwrap_or_default();
    let path: Vec<&str> = rest.strip_suffix('/').unwrap_or(rest).split('/').collect();
    let label =
        |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    let id = match path.as_slice() {
        ["booth.pm", lang, "items", id] if label(lang) => id,
        [host, "items", id] if host.strip_suffix(".booth.pm").is_some_and(label) => id,
        _ => return None,
    };
    if !digits(id) {
        return None;
    }
    id.parse().ok().map(ItemReference::Link)
}

/// A test's search, read from a version 1 query; `view=favorites` or `view=recommendations` sets that personal view,
/// as its route does, and keeps the query's sort.
#[cfg(test)]
pub(crate) fn request(query: &str) -> SearchRequest {
    let query = crate::v1::query::Query::parse(query);
    let r = query.search();
    let view = match query.get("view") {
        Some("favorites") => View::Favourites,
        Some("recommendations") => View::ForYou,
        _ => r.view,
    };
    SearchRequest { view, ..r }
}

#[cfg(test)]
#[path = "search_request_tests.rs"]
mod tests;
