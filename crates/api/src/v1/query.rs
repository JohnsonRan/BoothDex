//! Version 1 query strings (docs/openapi.yaml): form-encoded, so a `+` is a space and `%2B` a plus, and a list repeats
//! its name (`avatar=shinano&avatar=kipfel`). A single-valued name reads its first value; a value outside its
//! parameter's schema reads as the parameter's default; a list keeps its first values up to its cap.

use chrono::NaiveDate;

use crate::catalog::FEATURES;
use crate::search_request::{Adult, Range, SearchRequest, Sort, Support, View};

/// Values a list keeps; `avatar` keeps as many as an account may own, `id` a batch of records.
const MAX_LIST: usize = 10;
/// The avatars an account may own (`/me/avatars`), all of which one search may name (web/src/lib/owned-avatars.ts
/// `OWNED_MAX`).
pub(crate) const MAX_AVATARS: usize = 50;
const MAX_IDS: usize = 100;
/// One `without` group per clause of the site's filter row, and one for the avatar-body view.
const MAX_WITHOUT: usize = 9;
const MAX_VALUE_CHARS: usize = 100;
const PER_PAGE: usize = 20;

/// The filter parameters a `without` group may name. The text, the order and the page never change in a wider search,
/// so its text and meaning-based matches are the original search's.
const FILTERS: [&str; 20] = [
    "avatar",
    "shop",
    "category",
    "primary_category",
    "booth_category",
    "booth_tag",
    "exclude_booth_tag",
    "tag",
    "exclude_tag",
    "feature",
    "content_rating",
    "free",
    "price_min",
    "price_max",
    "published_within",
    "published_after",
    "published_before",
    "gender",
    "avatar_support",
    "kind",
];

fn cap(name: &str) -> usize {
    match name {
        "avatar" => MAX_AVATARS,
        "id" => MAX_IDS,
        "without" => MAX_WITHOUT,
        _ => MAX_LIST,
    }
}

/// A query's values by name, in the order sent: each trimmed to at most 100 characters. Empty values are left out,
/// except a name's first, so that a single-valued name reads an empty first value as its default.
#[derive(Default, Debug, PartialEq)]
pub(crate) struct Query(Vec<(String, Vec<String>)>);

impl Query {
    pub(crate) fn parse(query: &str) -> Self {
        let mut names: Vec<(String, Vec<String>)> = Vec::new();
        for (name, value) in form_urlencoded::parse(query.as_bytes()) {
            let value: String = value.trim().chars().take(MAX_VALUE_CHARS).collect();
            match names.iter_mut().find(|(n, _)| *n == name) {
                Some((_, values)) if !value.is_empty() && kept(values).len() < cap(&name) => {
                    values.push(value)
                }
                Some(_) => {}
                None => names.push((name.into_owned(), vec![value])),
            }
        }
        Self(names)
    }

    /// Every read of a parameter comes through here.
    fn values(&self, name: &str) -> &[String] {
        #[cfg(test)]
        let _ = READ.try_with(|read| read.borrow_mut().insert(name.to_owned()));
        self.0
            .iter()
            .find(|(n, _)| n == name)
            .map_or(&[], |(_, values)| values.as_slice())
    }

    pub(crate) fn list(&self, name: &str) -> &[String] {
        kept(self.values(name))
    }

    /// The first value; `None` when it is empty.
    pub(crate) fn get(&self, name: &str) -> Option<&str> {
        self.values(name)
            .first()
            .map(String::as_str)
            .filter(|v| !v.is_empty())
    }

    pub(crate) fn num<T: std::str::FromStr>(&self, name: &str) -> Option<T> {
        self.get(name)?.parse().ok()
    }

    /// A boolean parameter: `true` or `false`, else `default`.
    pub(crate) fn flag(&self, name: &str, default: bool) -> bool {
        match self.get(name) {
            Some("true") => true,
            Some("false") => false,
            _ => default,
        }
    }

    /// `page` (from 1) and `per_page` (1 to 100, default 20).
    pub(crate) fn paging(&self) -> (usize, usize) {
        let page = self.num("page").filter(|&n| n >= 1).unwrap_or(1);
        (
            page,
            self.num("per_page")
                .filter(|n| (1..=100).contains(n))
                .unwrap_or(PER_PAGE),
        )
    }

    /// `id`: the numbers among the first 100 values.
    pub(crate) fn ids(&self) -> Vec<i64> {
        self.list("id")
            .iter()
            .filter_map(|v| v.parse().ok())
            .collect()
    }

    /// The search of `GET /items`, in its order and on its page.
    pub(crate) fn search(&self) -> SearchRequest {
        let (page, page_size) = self.paging();
        SearchRequest {
            sort: self.sort().unwrap_or(Sort::Relevant),
            asc: self.get("order") == Some("asc"),
            page,
            page_size,
            ..self.filters()
        }
    }

    /// The search of `GET /items` without its order and page, which facets, feeds and related searches do not read: the
    /// items, or the avatar bodies with `kind=avatar`. A personal view sets its own.
    pub(crate) fn filters(&self) -> SearchRequest {
        let list = |name: &str| self.list(name).to_vec();
        let date = |name: &str| {
            self.get(name)
                .and_then(|s| NaiveDate::parse_from_str(s, "%Y-%m-%d").ok())
        };
        let support = match self.get("avatar_support") {
            Some("unsupported") => Support::Unsupported,
            Some("all") => Support::All,
            _ => Support::Supported,
        };
        SearchRequest {
            q: self.get("q").map(str::to_owned),
            bodies: None,
            view: if self.get("kind") == Some("avatar") {
                View::Avatars(support)
            } else {
                View::Items
            },
            gender: self
                .get("gender")
                .filter(|g| ["female", "male"].contains(g))
                .map(str::to_owned),
            adult: self.adult(),
            avatars: list("avatar"),
            authors: list("shop"),
            tags: list("tag"),
            btags: list("booth_tag"),
            bc: list("booth_category"),
            sc: list("category"),
            scp: self.flag("primary_category", false),
            extags: list("exclude_tag"),
            exbtags: list("exclude_booth_tag"),
            features: self
                .list("feature")
                .iter()
                .filter(|f| FEATURES.contains(&f.as_str()))
                .cloned()
                .collect(),
            free: self.flag("free", false),
            pmin: self.num("price_min").unwrap_or(0).max(0),
            pmax: self.num("price_max").unwrap_or(0).max(0),
            range: match self.get("published_within") {
                Some("7d") => Some(Range::Days(7)),
                Some("30d") => Some(Range::Days(30)),
                Some("90d") => Some(Range::Days(90)),
                Some("1y") => Some(Range::Days(365)),
                _ => match (date("published_after"), date("published_before")) {
                    (None, None) => None,
                    (from, to) => Some(Range::Custom { from, to }),
                },
            },
            sort: Sort::Relevant,
            asc: false,
            page: 1,
            page_size: PER_PAGE,
        }
    }

    /// `content_rating`.
    pub(crate) fn adult(&self) -> Adult {
        match self.get("content_rating") {
            Some("suggestive") => Adult::Suggestive,
            Some("nsfw") => Adult::Only,
            Some("all") => Adult::Include,
            _ => Adult::Safe,
        }
    }

    /// `sort` when it names an order of the spec's.
    pub(crate) fn sort(&self) -> Option<Sort> {
        match self.get("sort")? {
            "relevance" | "recommended" => Some(Sort::Relevant),
            "trending" => Some(Sort::Trending),
            "newest" => Some(Sort::Newest),
            "price" => Some(Sort::Price),
            "likes" => Some(Sort::Likes),
            "title" => Some(Sort::Title),
            _ => None,
        }
    }

    /// `without`: groups of filter names, `,` between the names of a group, at most 9 groups. A name outside `FILTERS`
    /// is dropped, and its group stays in place so the counts keep the order.
    pub(crate) fn without_groups(&self) -> Vec<Vec<&'static str>> {
        let known = |name: &str| FILTERS.iter().find(|f| **f == name.trim()).copied();
        self.list("without")
            .iter()
            .map(|group| group.split(',').filter_map(known).collect())
            .collect()
    }

    /// This query with the parameters in `names` left out.
    pub(crate) fn without(&self, names: &[&str]) -> Self {
        Self(
            self.0
                .iter()
                .filter(|(n, _)| !names.contains(&n.as_str()))
                .cloned()
                .collect(),
        )
    }
}

/// A list's values, without an empty first one.
fn kept(values: &[String]) -> &[String] {
    match values {
        [first, rest @ ..] if first.is_empty() => rest,
        _ => values,
    }
}

#[cfg(test)]
tokio::task_local! {
    /// The names a request's handler read (`Query::list`), for the check against the spec (v1/spec_tests.rs).
    pub(crate) static READ: std::cell::RefCell<std::collections::BTreeSet<String>>;
}

#[cfg(test)]
#[path = "query_tests.rs"]
mod tests;
