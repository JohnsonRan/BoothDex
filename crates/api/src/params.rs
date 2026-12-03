//! Query-string parsing compatible with VRCatalogue URLs: list values are joined with a literal `+`
//! and spaces inside values are `%20`, so standard form decoding (which maps `+` to space) can't be used.

use std::collections::HashMap;

use percent_encoding::percent_decode_str;

const MAX_PAIRS: usize = 48;
const MAX_KEY_LEN: usize = 32;
const MAX_LIST: usize = 10;
/// A visitor's own avatars go in one list (`avatars=`), so it holds as many as the site lets them register
/// (web/src/lib/owned-avatars.ts `OWNED_MAX`).
pub(crate) const MAX_AVATARS: usize = 50;
const MAX_VALUE_LEN: usize = 100;

#[derive(Default, Debug)]
pub struct Params(HashMap<String, Vec<String>>);

impl Params {
    pub fn parse(query: &str) -> Self {
        let mut map = HashMap::new();
        for pair in query.split('&').filter(|p| !p.is_empty()).take(MAX_PAIRS) {
            let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
            let key = percent_decode_str(k).decode_utf8_lossy();
            if key.len() > MAX_KEY_LEN {
                continue;
            }
            let cap = if key == "avatars" { MAX_AVATARS } else { MAX_LIST };
            let values = v
                .split('+')
                .map(|s| percent_decode_str(s).decode_utf8_lossy().trim().chars().take(MAX_VALUE_LEN).collect::<String>())
                .filter(|s| !s.is_empty())
                .take(cap)
                .collect();
            // first occurrence wins, like URLSearchParams.get
            map.entry(key.into_owned()).or_insert(values);
        }
        Self(map)
    }

    pub fn list(&self, key: &str) -> &[String] {
        self.0.get(key).map(Vec::as_slice).unwrap_or(&[])
    }

    /// Single value; a `+` inside it is kept (e.g. free-text search).
    pub fn get(&self, key: &str) -> Option<String> {
        self.0
            .get(key)
            .filter(|v| !v.is_empty())
            .map(|v| v.join(" ").chars().take(MAX_VALUE_LEN).collect())
    }

    pub fn num<T: std::str::FromStr>(&self, key: &str) -> Option<T> {
        self.get(key).and_then(|v| v.parse().ok())
    }
}

#[cfg(test)]
mod tests {
    use super::Params;

    #[test]
    fn plus_separates_and_percent20_is_space() {
        let p = Params::parse("avatars=manuka+shinano&btags=3D%20Model&q=gothic+dress&avatars=ignored&pmin=100");
        assert_eq!(p.list("avatars"), ["manuka", "shinano"]);
        assert_eq!(p.list("btags"), ["3D Model"]);
        assert_eq!(p.get("q").as_deref(), Some("gothic dress"));
        assert_eq!(p.num::<i32>("pmin"), Some(100));
        assert!(p.list("missing").is_empty());
    }

    #[test]
    fn caps_list_length() {
        let list = |n: usize| (0..n).map(|i| i.to_string()).collect::<Vec<_>>().join("+");
        let q = format!("tags={}&avatars={}", list(super::MAX_AVATARS + 10), list(super::MAX_AVATARS + 10));
        assert_eq!(Params::parse(&q).list("tags").len(), super::MAX_LIST);
        assert_eq!(Params::parse(&q).list("avatars").len(), super::MAX_AVATARS);
        let many_keys = (0..100).map(|i| format!("k{i}=1")).collect::<Vec<_>>().join("&");
        assert_eq!(Params::parse(&many_keys).0.len(), super::MAX_PAIRS);
        let long_q = format!("q={}", vec!["a".repeat(30); 6].join("+"));
        assert_eq!(Params::parse(&long_q).get("q").unwrap().chars().count(), super::MAX_VALUE_LEN);
    }
}
