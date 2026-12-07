//! The HTTP clients for the AI provider, and the one place that decides which base URL they may reach.
//!
//! A base URL saved in /admin is checked when it is saved (`Provider::admits`) and again on every new connection: its
//! client resolves through `PublicOnly`, so a DNS answer that turns private after the save is refused. AI_BASE_URL is
//! not checked: whoever sets the environment runs the containers, and may point it at a provider on their network.
//! Neither client follows a redirect, which would send the key on to an address nobody checked, or uses a proxy,
//! which would resolve the host itself.

use std::net::IpAddr;
use std::time::Duration;

use boothdex_limit::{PublicOnly, all_public, is_public};
use reqwest::{Client, ClientBuilder, RequestBuilder, Url};

use crate::settings::AiConfig;

#[cfg(any(test, feature = "test-util"))]
pub use boothdex_limit::Lookup;

/// The base URL may not be used; the message names no URL, so it can reach a log or an admin as it is.
#[derive(Debug)]
pub struct NotAllowed;

impl std::fmt::Display for NotAllowed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the AI provider base URL is not allowed")
    }
}

impl std::error::Error for NotAllowed {}

/// A base URL as /admin takes it: http(s) with a host, and nothing that would change what the appended endpoint path
/// (`/models`, `/embeddings`, `/chat/completions`) points at: no query, fragment or credentials.
pub fn base_url(u: &str) -> Option<Url> {
    let url = Url::parse(u).ok()?;
    let plain = url.username().is_empty()
        && url.password().is_none()
        && url.query().is_none()
        && url.fragment().is_none();
    (u.len() <= 300 && matches!(url.scheme(), "http" | "https") && url.host().is_some() && plain)
        .then_some(url)
}

/// The host when it is an address literal. A client connects to one without asking its resolver, so a literal is
/// checked here instead.
fn literal(url: &Url) -> Option<IpAddr> {
    // the URL parser has already turned every IPv4 form (`2130706433`) into dotted decimal and bracketed IPv6
    url.host_str()?
        .trim_start_matches('[')
        .trim_end_matches(']')
        .parse()
        .ok()
}

fn builder(timeout: Option<Duration>) -> ClientBuilder {
    let b = Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy();
    match timeout {
        Some(t) => b.timeout(t),
        None => b,
    }
}

pub struct Provider {
    /// for a base URL from the database
    admin_url: Client,
    /// for AI_BASE_URL
    env_url: Client,
    /// the resolver `admin_url` connects through and `admits` asks; none in tests whose provider is on loopback
    dns: Option<PublicOnly>,
}

impl Provider {
    pub fn new(timeout: Option<Duration>) -> reqwest::Result<Self> {
        Self::checked(timeout, PublicOnly::new())
    }

    fn checked(timeout: Option<Duration>, dns: PublicOnly) -> reqwest::Result<Self> {
        Ok(Self {
            admin_url: builder(timeout).dns_resolver(dns.clone()).build()?,
            env_url: builder(timeout).build()?,
            dns: Some(dns),
        })
    }

    /// For tests whose provider is a loopback stand-in: no address check, but the URL shape, redirect and proxy rules
    /// hold. `lookup` resolves names unfiltered (a `.test` name to the stand-in), in place of the system resolver.
    #[cfg(any(test, feature = "test-util"))]
    pub fn loopback(timeout: Option<Duration>, lookup: Option<Lookup>) -> reqwest::Result<Self> {
        let admin_url = match lookup {
            Some(l) => builder(timeout).dns_resolver(Unchecked(l)),
            None => builder(timeout),
        };
        Ok(Self {
            admin_url: admin_url.build()?,
            env_url: builder(timeout).build()?,
            dns: None,
        })
    }

    /// The production checks with names resolved by `lookup`, at save and on every connection.
    #[cfg(any(test, feature = "test-util"))]
    pub fn with_lookup(timeout: Option<Duration>, lookup: Lookup) -> reqwest::Result<Self> {
        Self::checked(timeout, PublicOnly::with_lookup(lookup))
    }

    /// Where requests for `c` go, or `NotAllowed`. A base URL from the database must have the shape `base_url` takes
    /// and, when it is an address literal, a public address; its host name is checked on each connection.
    pub fn destination(&self, c: &AiConfig) -> Result<Destination, NotAllowed> {
        let raw = c.base_url.as_deref().ok_or(NotAllowed)?;
        if c.base_url_from_env {
            let base = Url::parse(raw)
                .ok()
                .filter(|u| matches!(u.scheme(), "http" | "https"))
                .ok_or(NotAllowed)?;
            return Ok(Destination {
                http: self.env_url.clone(),
                base,
            });
        }
        let base = base_url(raw).ok_or(NotAllowed)?;
        if self.dns.is_some() && literal(&base).is_some_and(|ip| !is_public(ip)) {
            return Err(NotAllowed);
        }
        Ok(Destination {
            http: self.admin_url.clone(),
            base,
        })
    }

    /// Whether /admin may save `u` as the base URL: the shape `base_url` takes, and every address of its host public.
    pub async fn admits(&self, u: &str) -> bool {
        let Some(url) = base_url(u) else { return false };
        let Some(dns) = &self.dns else { return true };
        match (literal(&url), url.host_str()) {
            (Some(ip), _) => is_public(ip),
            (None, Some(host)) => dns.addresses(host).await.is_ok_and(|a| all_public(&a)),
            (None, None) => false,
        }
    }
}

/// A checked base URL and the client for it. Endpoints are appended as path segments to that same URL, so what was
/// checked is what is requested.
#[derive(Clone)]
pub struct Destination {
    http: Client,
    base: Url,
}

impl Destination {
    /// `segments` one path segment each (`["chat", "completions"]`): a `/` inside one would be sent as `%2F`.
    fn url(&self, segments: &[&str]) -> Url {
        let mut url = self.base.clone();
        // an http(s) URL always has path segments; the empty one a trailing slash leaves is dropped
        if let Ok(mut path) = url.path_segments_mut() {
            path.pop_if_empty().extend(segments);
        }
        url
    }

    pub fn get(&self, segments: &[&str]) -> RequestBuilder {
        self.http.get(self.url(segments))
    }

    pub fn post(&self, segments: &[&str]) -> RequestBuilder {
        self.http.post(self.url(segments))
    }
}

/// `Provider::loopback`'s resolver: `lookup`'s answer as it is.
#[cfg(any(test, feature = "test-util"))]
struct Unchecked(Lookup);

#[cfg(any(test, feature = "test-util"))]
impl reqwest::dns::Resolve for Unchecked {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        let answer = (self.0)(name.as_str());
        Box::pin(async move {
            let addrs = answer
                .await?
                .into_iter()
                .map(|ip| std::net::SocketAddr::new(ip, 0));
            Ok(Box::new(addrs) as reqwest::dns::Addrs)
        })
    }
}

#[cfg(test)]
#[path = "provider_tests.rs"]
mod tests;
