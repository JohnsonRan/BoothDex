//! The query string as the browser sent it. The site forwards `/api` through Next.js, whose rewrite decodes the query
//! as a form and encodes it again: the `+` that separates list values (params.rs) arrives as `%20`, the same as a
//! space inside a value, so a list of avatars or tags read as one value. The site's proxy (web/src/proxy.ts) sets the
//! string as sent in this header on every `/api` request, and this layer puts it back into the URI before a handler
//! reads it.
//! The header only restores an encoding: it is used when it decodes, as a form, to the same pairs as the URI's query,
//! and ignored otherwise. A caller that reaches the API past the site's proxy can change how the query it sent splits
//! into list values, as the query alone could, and nothing else; the path the router matched stays.

use std::borrow::Cow;
use std::collections::BTreeMap;

use axum::extract::Request;
use axum::http::Uri;
use axum::http::uri::PathAndQuery;
use axum::middleware::Next;
use axum::response::Response;

/// Shared with the site (web/src/lib/catalog.ts `RAW_QUERY_HEADER`).
const HEADER: &str = "x-raw-query";

pub async fn restore(mut req: Request, next: Next) -> Response {
    if let Some(raw) = req.headers_mut().remove(HEADER)
        && let Some(uri) = raw.to_str().ok().and_then(|raw| with_query(req.uri(), raw))
    {
        *req.uri_mut() = uri;
    }
    next.run(req).await
}

/// `uri` with the query `raw` (`""`, or `?` and the query): `None` when `raw` is not that, holds a fragment, says
/// something other than the URI's query, or would change the path.
fn with_query(uri: &Uri, raw: &str) -> Option<Uri> {
    let query = if raw.is_empty() { "" } else { raw.strip_prefix('?')? };
    // a browser's search never holds a "#": it starts the fragment, which a request does not carry
    if query.contains('#') || !same_pairs(query, uri.query().unwrap_or_default()) {
        return None;
    }
    let path_and_query = PathAndQuery::try_from(format!("{}{raw}", uri.path())).ok()?;
    if path_and_query.path() != uri.path() {
        return None;
    }
    let mut parts = uri.clone().into_parts();
    parts.path_and_query = Some(path_and_query);
    Uri::from_parts(parts).ok()
}

/// Whether two query strings decode, as forms, to the same values under each name, in the same order: Next.js's
/// rewrite reads the query as a form, groups a repeated name and writes it again, so only the names may move. A
/// repeated name keeps its order, as `Params` reads its first value.
fn same_pairs(a: &str, b: &str) -> bool {
    fn by_name(q: &str) -> BTreeMap<Cow<'_, str>, Vec<Cow<'_, str>>> {
        let mut names: BTreeMap<_, Vec<_>> = BTreeMap::new();
        for (name, value) in form_urlencoded::parse(q.as_bytes()) {
            names.entry(name).or_default().push(value);
        }
        names
    }
    by_name(a) == by_name(b)
}

#[cfg(test)]
mod tests {
    use super::with_query;

    #[test]
    fn puts_the_query_as_sent_back_and_keeps_the_path() {
        // as Next.js forwards "?avatars=shinano+kipfel&q=a%20b&tag=x&if=ma&tag=y"
        let proxied: axum::http::Uri = "/api/search?avatars=shinano%20kipfel&q=a%20b&tag=x&tag=y&if=ma".parse().unwrap();
        let raw = "?avatars=shinano+kipfel&q=a%20b&tag=x&if=ma&tag=y";
        assert_eq!(with_query(&proxied, raw).unwrap(), format!("/api/search{raw}").as_str());
        let bare: axum::http::Uri = "/api/categories".parse().unwrap();
        assert_eq!(with_query(&bare, "").unwrap(), "/api/categories");
        let absolute: axum::http::Uri = "http://api:3000/api/items?ids=1%202".parse().unwrap();
        assert_eq!(with_query(&absolute, "?ids=1+2").unwrap(), "http://api:3000/api/items?ids=1+2");
    }

    #[test]
    fn refuses_what_is_not_the_same_query() {
        let uri: axum::http::Uri = "/api/search?q=x%23y".parse().unwrap();
        for raw in ["q=x%23y", "/api/admin/users?q=x%23y", " ?q=x%23y", "?q=x y", "?q=\n", "?q=x#y", "?q=other", "?q=x%23y&v=avatars", "", "?q=x%23y&q=z"] {
            assert_eq!(with_query(&uri, raw), None, "{raw:?}");
        }
        assert_eq!(with_query(&uri, "?q=x%23y").unwrap(), "/api/search?q=x%23y");
        // a repeated name's values keep their order: the first is the one read
        let repeated: axum::http::Uri = "/api/avatars?q=kipfel&q=shinano".parse().unwrap();
        assert_eq!(with_query(&repeated, "?q=shinano&q=kipfel"), None);
    }
}
