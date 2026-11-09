//! An HTTP client held to an address rule: natively each address a name resolves to and each redirect
//! hop's literal host must pass it, and no proxy stands between; in a browser the page's fetch.
use std::net::IpAddr;

pub fn literal(url: &reqwest::Url) -> Option<IpAddr> {
    let host = url.host_str()?;
    host.trim_start_matches('[')
        .trim_end_matches(']')
        .parse()
        .ok()
}

#[cfg(not(target_family = "wasm"))]
pub fn client(allowed: fn(IpAddr) -> bool) -> reqwest::Result<reqwest::Client> {
    let hop = reqwest::redirect::Policy::custom(move |attempt| {
        if literal(attempt.url()).is_none_or(allowed) {
            return reqwest::redirect::Policy::default().redirect(attempt);
        }
        let why = format!("{} is not an allowed address", attempt.url());
        attempt.error(why)
    });
    reqwest::Client::builder()
        .redirect(hop)
        .no_proxy()
        .dns_resolver(std::sync::Arc::new(Allowed(allowed)))
        .build()
}

#[cfg(target_family = "wasm")]
pub fn client(_: fn(IpAddr) -> bool) -> reqwest::Result<reqwest::Client> {
    reqwest::Client::builder().build()
}

#[cfg(not(target_family = "wasm"))]
struct Allowed(fn(IpAddr) -> bool);

#[cfg(not(target_family = "wasm"))]
impl reqwest::dns::Resolve for Allowed {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        let host = name.as_str().to_owned();
        let allowed = self.0;
        Box::pin(async move {
            let found = tokio::net::lookup_host((host.as_str(), 0)).await?;
            let kept: Vec<std::net::SocketAddr> =
                found.filter(|address| allowed(address.ip())).collect();
            if kept.is_empty() {
                return Err(format!("{host} has no allowed address").into());
            }
            let addresses: reqwest::dns::Addrs = Box::new(kept.into_iter());
            Ok(addresses)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_literal_host_is_read_and_a_name_is_not() {
        let url = |link: &str| reqwest::Url::parse(link).unwrap();
        assert_eq!(
            literal(&url("http://127.0.0.1:8848/")),
            Some([127, 0, 0, 1].into())
        );
        assert_eq!(literal(&url("http://[::1]/")), "::1".parse().ok());
        assert_eq!(literal(&url("https://example.com/")), None);
    }

    #[cfg(not(target_family = "wasm"))]
    #[tokio::test]
    async fn a_name_with_no_allowed_address_does_not_resolve() {
        use reqwest::dns::Resolve as _;
        let name: reqwest::dns::Name = "localhost".parse().unwrap();
        let resolver = Allowed(|ip: IpAddr| !ip.is_loopback());
        assert!(resolver.resolve(name).await.is_err());
    }
}
