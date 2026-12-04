//! A search as typed values, read once from the query string. Every default, filter and clamp of the search
//! parameters is applied here, so `Catalog::search` only matches on them.

use chrono::NaiveDate;

use crate::catalog::FEATURES;
use crate::params::Params;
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
    /// `tags` and `btags` keep items with every one of them (version 1), not any one
    pub every_tag: bool,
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
    Custom { from: Option<NaiveDate>, to: Option<NaiveDate> },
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

impl From<&Params> for SearchRequest {
    fn from(p: &Params) -> Self {
        let date = |k: &str| p.get(k).and_then(|s| NaiveDate::parse_from_str(&s, "%Y-%m-%d").ok());
        Self {
            q: p.get("q").filter(|q| !q.trim().is_empty()),
            view: match p.get("v").as_deref() {
                Some("favourites") => View::Favourites,
                Some("for-you") => View::ForYou,
                Some("avatars") => View::Avatars(match p.get("asup").as_deref() {
                    Some("all") => Support::All,
                    Some("unsupported") => Support::Unsupported,
                    _ => Support::Supported,
                }),
                _ => View::Items,
            },
            bodies: None,
            gender: p.get("gender").filter(|g| g == "female" || g == "male"),
            adult: match p.get("adult").as_deref() {
                Some("include") => Adult::Include,
                Some("adult_only") => Adult::Only,
                Some("suggestive") => Adult::Suggestive,
                _ => Adult::Safe,
            },
            avatars: p.list("avatars").to_vec(),
            authors: p.list("authors").to_vec(),
            tags: p.list("tags").to_vec(),
            btags: p.list("btags").to_vec(),
            every_tag: false,
            bc: p.list("bc").to_vec(),
            sc: p.list("sc").to_vec(),
            scp: p.get("scp").as_deref() == Some("1"),
            extags: p.list("extags").to_vec(),
            exbtags: p.list("exbtags").to_vec(),
            features: p.list("if").iter().filter(|f| FEATURES.contains(&f.as_str())).cloned().collect(),
            free: p.get("free").as_deref() == Some("1"),
            pmin: p.num("pmin").unwrap_or(0).max(0),
            pmax: p.num("pmax").unwrap_or(0),
            range: match p.get("range").as_deref() {
                Some("7d") => Some(Range::Days(7)),
                Some("30d") => Some(Range::Days(30)),
                Some("90d") => Some(Range::Days(90)),
                Some("1y") => Some(Range::Days(365)),
                Some("custom") => Some(Range::Custom { from: date("from"), to: date("to") }),
                _ => None,
            },
            sort: match p.get("sort").as_deref() {
                Some("relevant") | Some("recommended") | None => Sort::Relevant,
                Some("newest") => Sort::Newest,
                Some("price") => Sort::Price,
                Some("likes") => Sort::Likes,
                Some("title") => Sort::Title,
                _ => Sort::Trending,
            },
            asc: p.get("dir").as_deref() == Some("asc"),
            page: p.num("page").unwrap_or(1),
            page_size: p.num("pageSize").unwrap_or(20).clamp(1, 100),
        }
    }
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
    let rest = q.strip_prefix("https://").or_else(|| q.strip_prefix("http://")).unwrap_or(&q);
    let rest = rest.strip_prefix("www.").unwrap_or(rest);
    let rest = rest.split(['?', '#']).next().unwrap_or_default();
    let path: Vec<&str> = rest.strip_suffix('/').unwrap_or(rest).split('/').collect();
    let label = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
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

/// The filter parameters a `without=` group may name. The text query, the view, the order and the page never
/// change in a wider search, so its text and meaning-based matches are the original search's.
const FILTERS: [&str; 19] = [
    "authors", "avatars", "sc", "scp", "bc", "btags", "exbtags", "tags", "extags", "if", "adult", "free", "pmin", "pmax", "range", "from",
    "to", "gender", "asup",
];
/// One group per clause of the site's filter row (search.rs).
const MAX_WITHOUT: usize = 8;

/// `without=` from a raw query: groups of parameter names, a `+` (or a space) between groups and a `,` between
/// names. Read like `item_ids` (items.rs): split after decoding, so an encoded separator counts too. At
/// most 8 groups; a name outside `FILTERS` is dropped, and its group stays in place so the answers keep the order.
pub fn without_groups(query: &str) -> Vec<Vec<&'static str>> {
    let Some(raw) = query.split('&').find_map(|kv| kv.strip_prefix("without=")) else { return Vec::new() };
    let raw = percent_encoding::percent_decode_str(raw).decode_utf8_lossy();
    raw.split(['+', ' '])
        .take(MAX_WITHOUT)
        .map(|group| group.split(',').filter_map(|name| FILTERS.iter().find(|f| **f == name).copied()).collect())
        .collect()
}

/// The raw query with the parameters in `names` left out.
pub fn query_without(query: &str, names: &[&str]) -> String {
    query
        .split('&')
        .filter(|kv| {
            let key = kv.split_once('=').map_or(*kv, |(k, _)| k);
            !names.contains(&percent_encoding::percent_decode_str(key).decode_utf8_lossy().as_ref())
        })
        .collect::<Vec<_>>()
        .join("&")
}

#[cfg(test)]
#[path = "search_request_tests.rs"]
mod tests;
