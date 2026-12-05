//! The upstream client's DNS resolver. It keeps only publicly routable addresses, so a DNS answer for an upstream
//! host cannot aim the proxy at itself, its own network or a cloud metadata service.

use std::net::SocketAddr;

use boothdex_limit::is_public;
use reqwest::dns::{Addrs, Name, Resolve, Resolving};

/// The system resolver (getaddrinfo, as reqwest's default), less every address `is_public` refuses. A name with no
/// public address fails to resolve, so the request fails before it connects.
pub(crate) struct PublicOnly;

impl Resolve for PublicOnly {
    fn resolve(&self, name: Name) -> Resolving {
        let host = name.as_str().to_owned();
        Box::pin(async move {
            let addrs: Vec<SocketAddr> = tokio::net::lookup_host((host.as_str(), 0)).await?.filter(|a| is_public(a.ip())).collect();
            if addrs.is_empty() {
                return Err(format!("{host} resolves to no public address").into());
            }
            Ok(Box::new(addrs.into_iter()) as Addrs)
        })
    }
}
