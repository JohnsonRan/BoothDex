//! Loopback only: every request goes to a stand-in on 127.0.0.1, and names resolve through an injected lookup or to
//! loopback, so nothing leaves the host.

use std::net::IpAddr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::json;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

use super::*;
use crate::settings::resolve;

fn from_db(url: &str) -> AiConfig {
    resolve(&json!({ "base_url": url }), |_| None)
}

fn from_env(url: &str) -> AiConfig {
    resolve(&json!({}), |k| (k == "AI_BASE_URL").then(|| url.to_owned()))
}

fn provider() -> Provider {
    rustls::crypto::aws_lc_rs::default_provider()
        .install_default()
        .ok();
    Provider::new(None).unwrap()
}

fn loopback(lookup: Option<Lookup>) -> Provider {
    rustls::crypto::aws_lc_rs::default_provider()
        .install_default()
        .ok();
    Provider::loopback(None, lookup).unwrap()
}

/// An HTTP/1.1 stand-in that records the path of every request in order and answers each with `head` (status line
/// and headers) and an empty JSON body.
struct StandIn {
    port: u16,
    paths: Arc<Mutex<Vec<String>>>,
}

impl StandIn {
    async fn start(head: String) -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let paths = Arc::new(Mutex::new(Vec::new()));
        let seen = paths.clone();
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let (seen, head) = (seen.clone(), head.clone());
                tokio::spawn(async move {
                    let mut stream = BufReader::new(stream);
                    loop {
                        let mut line = String::new();
                        if stream.read_line(&mut line).await.unwrap_or(0) == 0 {
                            return;
                        }
                        seen.lock()
                            .unwrap()
                            .push(line.split(' ').nth(1).unwrap_or_default().to_owned());
                        let mut header = String::new();
                        while stream.read_line(&mut header).await.unwrap_or(0) > 2 {
                            header.clear();
                        }
                        let reply = format!("HTTP/1.1 {head}Content-Length: 2\r\n\r\n{{}}");
                        if stream.get_mut().write_all(reply.as_bytes()).await.is_err()
                            || head.contains("Connection: close")
                        {
                            return;
                        }
                    }
                });
            }
        });
        Self { port, paths }
    }

    async fn ok() -> Self {
        Self::start("200 OK\r\n".into()).await
    }

    fn paths(&self) -> Vec<String> {
        self.paths.lock().unwrap().clone()
    }
}

/// Resolves every name to `ip` and counts the lookups.
fn counting(ip: &str) -> (Lookup, Arc<AtomicUsize>) {
    let (ip, calls) = (ip.parse::<IpAddr>().unwrap(), Arc::new(AtomicUsize::new(0)));
    let counted = calls.clone();
    let lookup: Lookup = Arc::new(move |_| {
        counted.fetch_add(1, Ordering::SeqCst);
        Box::pin(async move { Ok(vec![ip]) })
    });
    (lookup, calls)
}

#[test]
fn endpoints_are_appended_as_path_segments_of_the_checked_url() {
    let p = provider();
    for (base, prefix) in [
        ("http://h", "http://h/"),
        ("http://h/v1", "http://h/v1/"),
        ("http://h/v1/", "http://h/v1/"),
    ] {
        let dest = p.destination(&from_db(base)).unwrap();
        for (segments, path) in [
            (&["models"][..], "models"),
            (&["embeddings"], "embeddings"),
            (&["chat", "completions"], "chat/completions"),
        ] {
            let url = dest.post(segments).build().unwrap().url().to_string();
            assert_eq!(url, format!("{prefix}{path}"), "{base} {segments:?}");
        }
    }
}

#[test]
fn a_database_url_needs_its_shape_and_a_public_literal() {
    let (checked, open) = (provider(), loopback(None));
    for url in [
        "http://h/v1?x=",
        "http://h/v1#f",
        "http://u:p@h/v1",
        "ftp://h/v1",
        "data:text/plain,x",
        "not a url",
        &format!("http://h/{}", "v".repeat(300)),
    ] {
        assert!(checked.destination(&from_db(url)).is_err(), "{url}");
        assert!(open.destination(&from_db(url)).is_err(), "loopback: {url}");
    }
    for url in [
        "http://127.0.0.1:9/v1",
        "http://2130706433/v1",
        "http://[::1]/v1",
        "http://[::ffff:127.0.0.1]/v1",
        "http://10.0.0.1/v1",
        "http://169.254.169.254/v1",
    ] {
        assert!(checked.destination(&from_db(url)).is_err(), "{url}");
        assert!(open.destination(&from_db(url)).is_ok(), "loopback: {url}");
    }
    assert!(checked.destination(&from_db("https://1.1.1.1/v1")).is_ok());
}

#[tokio::test]
async fn a_database_name_that_resolves_to_loopback_reaches_nothing() {
    let stand_in = StandIn::ok().await;
    let url = format!("http://localhost:{}/v1", stand_in.port);
    let refused = provider()
        .destination(&from_db(&url))
        .unwrap()
        .get(&["models"])
        .send()
        .await
        .unwrap_err();
    assert!(
        format!("{refused:?}").contains("resolves to no public address"),
        "{refused:?}"
    );
    assert!(stand_in.paths().is_empty(), "{:?}", stand_in.paths());

    // the same URL from AI_BASE_URL is not checked, so the stand-in does see a request when one gets through
    let reached = provider()
        .destination(&from_env(&url))
        .unwrap()
        .get(&["models"])
        .send()
        .await
        .unwrap();
    assert_eq!(
        (reached.status().as_u16(), stand_in.paths()),
        (200, vec!["/v1/models".to_owned()])
    );
    // and so does the test seam, from the database
    let literal = format!("http://127.0.0.1:{}/v1", stand_in.port);
    loopback(None)
        .destination(&from_db(&literal))
        .unwrap()
        .get(&["models"])
        .send()
        .await
        .unwrap();
    assert_eq!(stand_in.paths(), ["/v1/models", "/v1/models"]);
}

/// The resolver runs again for every new connection, so `PublicOnly` sees the answer of the moment; the filtering of
/// that answer is proven in `boothdex_limit`. A pooled connection keeps the address it was opened to.
#[tokio::test]
async fn a_new_connection_resolves_the_name_again() {
    for (head, lookups) in [("200 OK\r\nConnection: close\r\n", 2), ("200 OK\r\n", 1)] {
        let stand_in = StandIn::start(head.into()).await;
        let (lookup, calls) = counting("127.0.0.1");
        let dest = loopback(Some(lookup))
            .destination(&from_db(&format!("http://probe.test:{}/v1", stand_in.port)))
            .unwrap();
        for _ in 0..2 {
            assert_eq!(dest.get(&["models"]).send().await.unwrap().status(), 200);
        }
        assert_eq!(stand_in.paths(), ["/v1/models", "/v1/models"]);
        assert_eq!(calls.load(Ordering::SeqCst), lookups, "{head:?}");
    }
}

#[tokio::test]
async fn no_client_follows_a_redirect() {
    for (name, p, config) in [
        ("database", loopback(None), from_db as fn(&str) -> AiConfig),
        ("environment", provider(), from_env),
    ] {
        let target = StandIn::ok().await;
        let head = format!(
            "307 Temporary Redirect\r\nLocation: http://127.0.0.1:{}/v1/models\r\n",
            target.port
        );
        let first = StandIn::start(head).await;
        let reply = p
            .destination(&config(&format!("http://127.0.0.1:{}/v1", first.port)))
            .unwrap()
            .get(&["models"])
            .send()
            .await
            .unwrap();
        assert_eq!(
            (reply.status().as_u16(), first.paths()),
            (307, vec!["/v1/models".to_owned()]),
            "{name}"
        );
        assert!(
            target.paths().is_empty(),
            "{name}: the redirect target got {:?}",
            target.paths()
        );
    }
}

/// Set only in the child process of `no_client_uses_a_proxy`, to the stand-in's base URL.
const PROXY_CHILD: &str = "BOOTHDEX_TEST_PROVIDER_PROXY_CHILD";

/// A proxy named in the environment would resolve the host itself. The environment is process-wide, so the request
/// runs in a child copy of this test binary (`proxy_child`) with the proxy variables pointing at a listener here.
#[tokio::test]
async fn no_client_uses_a_proxy() {
    let stand_in = StandIn::ok().await;
    let proxy = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let proxy_url = format!("http://127.0.0.1:{}", proxy.local_addr().unwrap().port());
    let connections = Arc::new(AtomicUsize::new(0));
    let seen = connections.clone();
    // a connection is counted, then dropped, so a proxied request fails at once instead of waiting
    tokio::spawn(async move {
        while proxy.accept().await.is_ok() {
            seen.fetch_add(1, Ordering::SeqCst);
        }
    });
    let mut child = std::process::Command::new(std::env::current_exe().unwrap());
    child.args(["--exact", "provider::tests::proxy_child"]).env(
        PROXY_CHILD,
        format!("http://127.0.0.1:{}/v1", stand_in.port),
    );
    child.env_remove("NO_PROXY").env_remove("no_proxy");
    for var in [
        "HTTP_PROXY",
        "http_proxy",
        "HTTPS_PROXY",
        "https_proxy",
        "ALL_PROXY",
        "all_proxy",
    ] {
        child.env(var, &proxy_url);
    }
    let out = tokio::task::spawn_blocking(move || child.output())
        .await
        .unwrap()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );
    assert_eq!(stand_in.paths(), ["/v1/models"]);
    assert_eq!(
        connections.load(Ordering::SeqCst),
        0,
        "the request went to the proxy"
    );
}

/// The child half of `no_client_uses_a_proxy`; it passes without doing anything in a normal run.
#[tokio::test]
async fn proxy_child() {
    let Some(url) = std::env::var_os(PROXY_CHILD) else {
        return;
    };
    let dest = provider()
        .destination(&from_env(url.to_str().unwrap()))
        .unwrap();
    assert_eq!(dest.get(&["models"]).send().await.unwrap().status(), 200);
}

/// Resolution only: `mixed.test` and `public.test` resolve through the injected lookup, and nothing is connected to.
#[tokio::test]
async fn a_saved_url_needs_every_address_public() {
    let lookup: Lookup = Arc::new(|host| {
        let answer: &[&str] = match host {
            "mixed.test" => &["8.8.8.8", "10.0.0.1"],
            "public.test" => &["8.8.8.8"],
            _ => &[],
        };
        let answer = answer.iter().map(|a| a.parse().unwrap()).collect();
        Box::pin(async move { Ok(answer) })
    });
    rustls::crypto::aws_lc_rs::default_provider()
        .install_default()
        .ok();
    let checked = Provider::with_lookup(None, lookup).unwrap();
    for (url, admitted) in [
        ("https://public.test/v1", true),
        ("https://1.1.1.1/v1", true),
        ("https://mixed.test/v1", false),
        ("https://unknown.test/v1", false),
        ("http://127.0.0.1:9/v1", false),
        ("https://public.test/v1?x=", false),
    ] {
        assert_eq!(checked.admits(url).await, admitted, "{url}");
    }
    let open = loopback(None);
    assert!(open.admits("http://127.0.0.1:9/v1").await);
    assert!(!open.admits("ftp://127.0.0.1/v1").await);
}
