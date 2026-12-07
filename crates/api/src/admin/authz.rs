//! Gate for crates/AGENTS.md#authz: every admin route answers 401 to a signed-out visitor and 403 to a member.
//! The routes are read from `routes()` in admin.rs, so a route added there later is checked as well.

use crate::account;

/// One body every admin payload accepts (serde skips the fields a payload lacks), so extraction succeeds and the
/// handler's own check answers. A new payload with another required field answers 422 here until it is added.
pub(crate) const BODY: &str =
    r#"{"kind": "x", "open": false, "username": "x", "disabled": false, "hidden": false}"#;

/// Method and path of every route in `routes()`, with each path parameter set to 1. Panics on a route it cannot
/// read, so a route written in another shape fails the test instead of going unchecked.
pub(crate) fn admin_routes() -> Vec<(String, String)> {
    parse_admin_routes(include_str!("../admin.rs"))
}

fn parse_admin_routes(source: &str) -> Vec<(String, String)> {
    let body: String = source
        .lines()
        .skip_while(|l| !l.starts_with("pub fn routes()"))
        .skip(1)
        .take_while(|l| *l != "}")
        .map(str::trim)
        .filter(|l| !l.starts_with("//"))
        .collect::<Vec<_>>()
        .join(" ");
    let mut found = Vec::new();
    let mut rest = body.as_str();
    while let Some((idx, call)) = [".route(", ".nest(", ".merge("]
        .iter()
        .filter_map(|&call| rest.find(call).map(|i| (i, call)))
        .min_by_key(|(i, _)| *i)
    {
        rest = &rest[idx..];
        if call != ".route(" {
            unreadable(rest);
        }
        let args_start = call.len();
        let Some(args_end) = closing_paren(rest, args_start) else {
            unreadable(rest);
        };
        let call_text = &rest[..=args_end];
        let args = rest[args_start..args_end].trim();
        let Some(after_quote) = args.strip_prefix('"') else {
            unreadable(call_text);
        };
        let Some((path, handlers)) = after_quote.split_once('"') else {
            unreadable(call_text);
        };
        let before = found.len();
        let mut path = path.to_owned();
        while let Some(open) = path.find('{') {
            let close = open + path[open..].find('}').unwrap();
            path.replace_range(open..=close, "1");
        }
        // in `get(a).patch(b)` and `axum::routing::delete(c)`, the word before each "(" is a method or a handler
        let words: Vec<&str> = handlers.split('(').collect();
        for word in &words[..words.len() - 1] {
            let word = word
                .rsplit(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                .next()
                .unwrap();
            if ["get", "post", "put", "patch", "delete"].contains(&word) {
                found.push((word.to_uppercase(), path.clone()));
            }
        }
        if found.len() == before {
            unreadable(call_text);
        }
        rest = &rest[args_end + 1..];
    }
    found
}

fn closing_paren(text: &str, args_start: usize) -> Option<usize> {
    let mut depth = 1usize;
    let mut in_str = false;
    let mut escaped = false;
    for (off, ch) in text[args_start..].char_indices() {
        if in_str {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_str = false;
            }
        } else {
            match ch {
                '"' => in_str = true,
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 {
                        return Some(args_start + off);
                    }
                }
                _ => {}
            }
        }
    }
    None
}

fn unreadable(call: &str) -> ! {
    panic!("cannot read this route; write it as .route(\"path\", get(handler)): {call}");
}

#[test]
fn parse_admin_routes_reads_multiline_calls() {
    let source = r#"
pub fn routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/api/admin/users", get(users::list))
        .route(
            "/api/admin/guestbook/{id}",
            axum::routing::patch(guestbook::patch).delete(guestbook::delete),
        )
}
"#;
    assert_eq!(
        parse_admin_routes(source),
        vec![
            ("GET".into(), "/api/admin/users".into()),
            ("PATCH".into(), "/api/admin/guestbook/1".into()),
            ("DELETE".into(), "/api/admin/guestbook/1".into()),
        ]
    );
}

#[test]
#[should_panic(expected = "cannot read this route")]
fn parse_admin_routes_rejects_nest() {
    let source = r#"
pub fn routes() -> Router<Arc<AppState>> {
    Router::new().nest("/api/admin/x", sub())
}
"#;
    parse_admin_routes(source);
}

#[test]
#[should_panic(expected = "cannot read this route")]
fn parse_admin_routes_rejects_non_literal_path() {
    let source = r#"
pub fn routes() -> Router<Arc<AppState>> {
    Router::new().route(PATH, get(handler))
}
"#;
    parse_admin_routes(source);
}

#[sqlx::test(migrations = "../core/migrations")]
#[ignore = "requires PostgreSQL with pgvector"]
async fn admin_routes_refuse_visitors_and_members(pool: sqlx::PgPool) {
    let member: i64 = sqlx::query_scalar("insert into users (username, email, display_name, password_hash) values ('ann', 'ann@example.test', 'Ann', 'x') returning id")
        .fetch_one(&pool)
        .await
        .unwrap();
    sqlx::query("insert into sessions (token_hash, user_id, expires_at) values ($1, $2, now() + interval '1 day')")
        .bind(account::token_hash("tok-ann"))
        .bind(member)
        .execute(&pool)
        .await
        .unwrap();
    let app = super::routes().with_state(account::test_state(pool));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await });
    let http = reqwest::Client::new();

    let routes = admin_routes();
    assert!(!routes.is_empty(), "no route read from admin.rs");
    for (method, path) in routes {
        for (cookie, want) in [(None, 401), (Some("session=tok-ann"), 403)] {
            let mut request = http
                .request(method.parse().unwrap(), format!("{base}{path}"))
                .header("content-type", "application/json")
                .body(BODY);
            if let Some(cookie) = cookie {
                request = request.header("cookie", cookie);
            }
            assert_eq!(
                request.send().await.unwrap().status().as_u16(),
                want,
                "{method} {path}, cookie {cookie:?}"
            );
        }
    }
}
