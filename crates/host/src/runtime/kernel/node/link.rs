//! `link.read`: what a link holds, a range at a time: a `duck://` file or blob off the node its
//! chain names (`artifact::range`), an `http(s)` link fetched from this machine at public
//! addresses only, its name resolved and every redirect hop held to the same rule.
use super::*;
use futures::StreamExt as _;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

pub(in crate::runtime::kernel) fn link_read(_node: Node, ask: Vec<u8>) -> Answered {
    Box::pin(async move {
        let ask: methods::LinkAsk =
            methods::decode(&ask).map_err(|_| malformed("link.read takes a LinkAsk"))?;
        let limit = ask.limit.min(crate::backend::memory_bounds().view_bytes);
        if artifact::serves(&ask.link) {
            let ranged = artifact::range(ask.link, ask.offset, limit).await;
            return Ok(methods::encode(&methods::LinkContent {
                status: ranged.status,
                content_type: Some(ranged.mime),
                total: ranged.total,
                body: ranged.body,
                next: ranged.next,
            }));
        }
        let url = web(&ask.link)
            .ok_or_else(|| malformed("only a file, a blob or an http(s) link is read"))?;
        if !reachable(&url) {
            return Err(malformed(format!("{url} is not a public address")));
        }
        fetched(url, ask.offset, limit).await
    })
}

fn web(link: &str) -> Option<url::Url> {
    let url = url::Url::parse(link).ok()?;
    ["http", "https"].contains(&url.scheme()).then_some(url)
}

fn reachable(url: &url::Url) -> bool {
    let literal = match url.host() {
        Some(url::Host::Ipv4(ip)) => Some(IpAddr::V4(ip)),
        Some(url::Host::Ipv6(ip)) => Some(IpAddr::V6(ip)),
        Some(url::Host::Domain(_)) | None => None,
    };
    literal.is_none_or(public)
}

fn public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => public_v4(ip),
        IpAddr::V6(ip) => match ip.to_ipv4_mapped() {
            Some(mapped) => public_v4(mapped),
            None => public_v6(ip),
        },
    }
}

fn public_v4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    let this_network = a == 0;
    let shared = a == 100 && (64..128).contains(&b);
    let protocol = a == 192 && b == 0 && c == 0;
    let benchmarking = a == 198 && (18..20).contains(&b);
    let reserved = a >= 240;
    let special = this_network || shared || protocol || benchmarking || reserved;
    let local = ip.is_loopback() || ip.is_private() || ip.is_link_local();
    let unrouted = ip.is_multicast() || ip.is_documentation();
    !(special || local || unrouted)
}

fn public_v6(ip: Ipv6Addr) -> bool {
    let local = ip.is_loopback() || ip.is_unique_local() || ip.is_unicast_link_local();
    let unrouted = ip.is_unspecified() || ip.is_multicast();
    !(local || unrouted)
}

#[cfg(not(target_family = "wasm"))]
struct PublicOnly;

#[cfg(not(target_family = "wasm"))]
impl reqwest::dns::Resolve for PublicOnly {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        let host = name.as_str().to_owned();
        Box::pin(async move {
            let found = tokio::net::lookup_host((host.as_str(), 0)).await?;
            let public: Vec<std::net::SocketAddr> =
                found.filter(|address| public(address.ip())).collect();
            if public.is_empty() {
                return Err(format!("{host} has no public address").into());
            }
            let addresses: reqwest::dns::Addrs = Box::new(public.into_iter());
            Ok(addresses)
        })
    }
}

#[cfg(not(target_family = "wasm"))]
fn client() -> reqwest::Result<reqwest::Client> {
    let hop = reqwest::redirect::Policy::custom(|attempt| {
        if reachable(attempt.url()) {
            return reqwest::redirect::Policy::default().redirect(attempt);
        }
        let why = format!("{} is not a public address", attempt.url());
        attempt.error(why)
    });
    reqwest::Client::builder()
        .redirect(hop)
        .no_proxy()
        .dns_resolver(std::sync::Arc::new(PublicOnly))
        .build()
}

#[cfg(target_family = "wasm")]
fn client() -> reqwest::Result<reqwest::Client> {
    reqwest::Client::builder().build()
}

fn content_range(value: &str) -> Option<(u64, Option<u64>)> {
    let (span, total) = value.strip_prefix("bytes ")?.split_once('/')?;
    let (start, _) = span.split_once('-')?;
    Some((start.trim().parse().ok()?, total.trim().parse().ok()))
}

async fn fetched(url: url::Url, offset: u64, limit: u64) -> Answer {
    let last = offset.saturating_add(limit).saturating_sub(1);
    let response = client()
        .map_err(host_fault)?
        .get(url)
        .header(reqwest::header::RANGE, format!("bytes={offset}-{last}"))
        .send()
        .await
        .map_err(host_fault)?;
    let status = response.status().as_u16();
    let header = |name: reqwest::header::HeaderName| {
        response
            .headers()
            .get(name)
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned)
    };
    let content_type = header(reqwest::header::CONTENT_TYPE);
    let ranged = header(reqwest::header::CONTENT_RANGE).and_then(|value| content_range(&value));
    let (mut skip, total, start) = match (status, ranged, response.status().is_success()) {
        (206, Some((start, total)), _) => (offset.saturating_sub(start), total, offset),
        (_, _, true) => (offset, response.content_length(), offset),
        (_, _, false) => (0, None, 0),
    };
    let mut body = Vec::new();
    let mut more = false;
    let mut stream = response.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(host_fault)?;
        let from = skip.min(chunk.len() as u64) as usize;
        skip -= from as u64;
        let room = limit.saturating_sub(body.len() as u64) as usize;
        let taken = (chunk.len() - from).min(room);
        body.extend_from_slice(&chunk[from..from + taken]);
        more = from + taken < chunk.len();
        if more {
            break;
        }
    }
    let end = start + body.len() as u64;
    let next = match total {
        Some(total) => (end < total).then_some(end),
        None => more.then_some(end),
    };
    Ok(methods::encode(&methods::LinkContent {
        status,
        content_type,
        total,
        body,
        next,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_http_or_https_link_is_fetched() {
        assert!(web("https://example.com/a.png").is_some());
        assert!(web("http://example.com/").is_some());
        assert!(web("duck://duckpond-725bcad1/chat/j-928/1").is_none());
        assert!(web("mailto:someone@example.com").is_none());
        assert!(web("not a link").is_none());
    }

    #[test]
    fn a_partial_answer_names_where_its_bytes_start_and_the_whole_length() {
        assert_eq!(content_range("bytes 0-4095/20000"), Some((0, Some(20000))));
        assert_eq!(content_range("bytes 4096-8191/*"), Some((4096, None)));
        assert_eq!(content_range("bytes */20000"), None);
        assert_eq!(content_range("items 0-1/2"), None);
    }

    #[test]
    fn loopback_private_link_local_and_reserved_addresses_are_not_public() {
        let refused = [
            "127.0.0.1",
            "10.1.2.3",
            "172.16.0.1",
            "192.168.75.48",
            "169.254.169.254",
            "100.65.253.102",
            "0.0.0.0",
            "240.0.0.1",
            "::1",
            "fe80::1",
            "fd00::1",
            "::",
            "::ffff:127.0.0.1",
        ];
        for ip in refused {
            assert!(!public(ip.parse().unwrap()), "{ip} is not public");
        }
        for ip in ["93.184.216.34", "1.1.1.1", "2606:4700:4700::1111"] {
            assert!(public(ip.parse().unwrap()), "{ip} is public");
        }
    }

    #[test]
    fn a_link_to_a_private_literal_is_refused_and_a_name_is_left_to_the_resolver() {
        let url = |link: &str| web(link).unwrap();
        assert!(!reachable(&url("http://127.0.0.1:8848/v1/status")));
        assert!(!reachable(&url("http://[::1]/")));
        assert!(!reachable(&url("http://169.254.169.254/latest/meta-data/")));
        assert!(reachable(&url("https://1.1.1.1/")));
        assert!(reachable(&url("https://example.com/")));
    }

    #[cfg(not(target_family = "wasm"))]
    #[tokio::test]
    async fn a_name_with_no_public_address_does_not_resolve() {
        use reqwest::dns::Resolve as _;
        let name: reqwest::dns::Name = "localhost".parse().unwrap();
        assert!(PublicOnly.resolve(name).await.is_err());
    }
}
