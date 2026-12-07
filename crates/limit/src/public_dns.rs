//! A DNS resolver for outbound clients that keeps only publicly routable addresses, so a DNS answer cannot aim a
//! request at this host, its network or a cloud metadata service. reqwest asks it again for every new connection, so
//! an answer that turns private after an earlier check is refused too.

use std::future::Future;
use std::io;
use std::net::{IpAddr, SocketAddr};
use std::pin::Pin;
use std::sync::Arc;

use reqwest::dns::{Addrs, Name, Resolve, Resolving};

use crate::is_public;

/// `PublicOnly` resolved the name, and none of its addresses were public.
pub struct NoPublicAddress(pub String);

impl std::fmt::Display for NoPublicAddress {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} resolves to no public address", self.0)
    }
}

impl std::fmt::Debug for NoPublicAddress {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(self, f)
    }
}

impl std::error::Error for NoPublicAddress {}

/// Every address a host name resolves to. `PublicOnly::with_lookup` takes one in place of the system resolver.
pub type Lookup = Arc<
    dyn Fn(&str) -> Pin<Box<dyn Future<Output = io::Result<Vec<IpAddr>>> + Send>> + Send + Sync,
>;

/// The public addresses among `addrs`, for a connection; `None` when there is none.
pub fn keep_public(addrs: impl IntoIterator<Item = IpAddr>) -> Option<Vec<IpAddr>> {
    let kept: Vec<IpAddr> = addrs.into_iter().filter(|a| is_public(*a)).collect();
    (!kept.is_empty()).then_some(kept)
}

/// Whether there is an address and every one is public: a saved setting is refused when any answer is private.
pub fn all_public(addrs: &[IpAddr]) -> bool {
    !addrs.is_empty() && addrs.iter().all(|a| is_public(*a))
}

/// The system resolver (getaddrinfo, as reqwest's default) or an injected `Lookup`, less every address `is_public`
/// refuses. Either way the answer passes through `keep_public`, so an injected lookup cannot widen what is reached.
/// A name with no public address fails to resolve, so the request fails before it connects.
#[derive(Clone, Default)]
pub struct PublicOnly {
    lookup: Option<Lookup>,
}

impl PublicOnly {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_lookup(lookup: Lookup) -> Self {
        Self {
            lookup: Some(lookup),
        }
    }

    /// Every address `host` resolves to, public or not.
    pub async fn addresses(&self, host: &str) -> io::Result<Vec<IpAddr>> {
        match &self.lookup {
            Some(lookup) => lookup(host).await,
            None => Ok(tokio::net::lookup_host((host, 0))
                .await?
                .map(|a| a.ip())
                .collect()),
        }
    }
}

impl Resolve for PublicOnly {
    fn resolve(&self, name: Name) -> Resolving {
        let this = self.clone();
        let host = name.as_str().to_owned();
        Box::pin(async move {
            let Some(addrs) = keep_public(this.addresses(&host).await?) else {
                return Err(NoPublicAddress(host).into());
            };
            Ok(Box::new(addrs.into_iter().map(|ip| SocketAddr::new(ip, 0))) as Addrs)
        })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    fn ips(list: &[&str]) -> Vec<IpAddr> {
        list.iter().map(|a| a.parse().unwrap()).collect()
    }

    /// An answer, what a connection keeps of it, and whether a save takes it.
    type Case = (
        &'static [&'static str],
        Option<&'static [&'static str]>,
        bool,
    );

    #[test]
    fn a_connection_keeps_the_public_answers_and_a_save_needs_all_of_them() {
        let cases: [Case; 6] = [
            (
                &["8.8.8.8", "2606:4700::1111"],
                Some(&["8.8.8.8", "2606:4700::1111"]),
                true,
            ),
            (&["8.8.8.8", "10.0.0.1", "::1"], Some(&["8.8.8.8"]), false),
            (&["127.0.0.1", "169.254.169.254", "fd00::1"], None, false),
            (&["::ffff:127.0.0.1"], None, false),
            (&["64:ff9b::808:808", "2002:808:808::1"], None, false),
            (&[], None, false),
        ];
        for (answer, kept, saved) in cases {
            assert_eq!(keep_public(ips(answer)), kept.map(ips), "{answer:?}");
            assert_eq!(all_public(&ips(answer)), saved, "{answer:?}");
        }
    }

    /// Answers each lookup with the next of `answers`.
    fn scripted(answers: Vec<Vec<IpAddr>>) -> Lookup {
        let answers = Arc::new(Mutex::new(answers.into_iter()));
        Arc::new(move |_| {
            let next = answers.lock().unwrap().next().unwrap_or_default();
            Box::pin(async move { Ok(next) })
        })
    }

    async fn resolve(r: &PublicOnly, host: &str) -> Result<Vec<IpAddr>, String> {
        let name: Name = host.parse().unwrap();
        r.resolve(name)
            .await
            .map(|a| a.map(|s| s.ip()).collect())
            .map_err(|e| e.to_string())
    }

    /// Resolution only: no connection is made and nothing leaves the host.
    #[tokio::test]
    async fn every_resolution_filters_the_current_answer() {
        let r = PublicOnly::with_lookup(scripted(vec![
            ips(&["127.0.0.1", "8.8.8.8"]),
            ips(&["8.8.8.8"]),
            ips(&["127.0.0.1"]),
        ]));
        assert_eq!(
            resolve(&r, "provider.test").await.unwrap(),
            ips(&["8.8.8.8"])
        );
        assert_eq!(
            resolve(&r, "provider.test").await.unwrap(),
            ips(&["8.8.8.8"])
        );
        // the answer turned private after an earlier connection was allowed
        let refused = resolve(&r, "provider.test").await.unwrap_err();
        assert!(
            refused.contains("resolves to no public address"),
            "{refused}"
        );
    }
}
