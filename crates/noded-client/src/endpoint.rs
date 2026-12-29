//! Node addresses: what an endpoint is (an http(s) origin, nothing more).

use ducktape_locale::Phrase;

pub const ENDPOINT_REFUSAL: Phrase = crate::sentences::node_address_is_host_and;

/// What access info copied from an earlier app begins with: no address does.
const ACCESS_MARK: &str = "🦆";

/// How the URL of a node this device holds no address for ends: only access info reaches it.
pub const UNADDRESSED: &str = ".invalid";

/// Whether `url` is an address, which a person may be shown and a request may be sent to.
pub fn has_address(url: &str) -> bool {
    !host_of(url).ends_with(UNADDRESSED)
}

/// The origin of a node URL, or `None` for anything that is not one. A bare
/// `host:port`, IP or `localhost` is what a node prints for itself and what
/// people paste, so no scheme there means `http://`; a bare name with no
/// port is a hosted node behind TLS (`garage.ducktape.industries`), so
/// `https://`. The scheme is checked by `://`, since `localhost:8844` would
/// otherwise parse as a URL whose scheme is `localhost`.
pub fn endpoint_origin(url: &str) -> Option<String> {
    let url = url.trim();
    if url.starts_with(ACCESS_MARK) {
        return None;
    }
    let url = match url.contains("://") {
        true => url::Url::parse(url).ok()?,
        false => {
            let http = url::Url::parse(&format!("http://{url}")).ok()?;
            let hosted = http.port().is_none()
                && http.host_str().is_some_and(|host| {
                    host != "localhost"
                        && !host.starts_with('[')
                        && host.parse::<std::net::IpAddr>().is_err()
                });
            match hosted {
                true => url::Url::parse(&format!("https://{url}")).ok()?,
                false => http,
            }
        }
    };
    let origin = matches!(url.scheme(), "http" | "https")
        && url.host_str().is_some()
        && url.username().is_empty()
        && url.password().is_none()
        && url.query().is_none()
        && url.fragment().is_none()
        && matches!(url.path(), "" | "/");
    origin.then(|| url.as_str().trim_end_matches('/').to_string())
}

/// A node URL's host and port — the URL without its scheme.
pub fn host_of(url: &str) -> &str {
    url.split_once("://").map_or(url, |(_, host)| host)
}

/// Where the node known by `url` answers now. One of this computer started again on another port, as where something
/// else holds its usual one, is still known by the address this device first reached it at.
pub fn address_now(url: &str) -> String {
    #[cfg(not(target_family = "wasm"))]
    if let Some(address) = crate::ways::address_of(url) {
        return address;
    }
    url.to_owned()
}

/// The port the node known by `origin` answers at now, where that is this computer.
pub fn port_now(origin: &str) -> Option<u16> {
    port_on_this_computer(origin)?;
    let address = url::Url::parse(&address_now(origin)).ok()?;
    address.port_or_known_default()
}

pub fn is_on_this_computer(origin: &str) -> bool {
    port_on_this_computer(origin).is_some()
}

/// The port of the node at `origin`, where that is this computer.
pub fn port_on_this_computer(origin: &str) -> Option<u16> {
    let url = url::Url::parse(origin).ok()?;
    let here = match url.host()? {
        url::Host::Domain(name) => name == "localhost",
        url::Host::Ipv4(ip) => ip.is_loopback(),
        url::Host::Ipv6(ip) => ip.is_loopback(),
    };
    url.port_or_known_default().filter(|_| here)
}

/// Where a client on this computer reaches a node of it that is bound at `at`: one bound at every address is at this
/// computer's own.
pub fn local_url(at: std::net::SocketAddr) -> String {
    use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
    let is_every_address = at.ip().is_unspecified();
    let ip = match at {
        _ if !is_every_address => at.ip(),
        SocketAddr::V4(_) => Ipv4Addr::LOCALHOST.into(),
        SocketAddr::V6(_) => Ipv6Addr::LOCALHOST.into(),
    };
    format!("http://{}", SocketAddr::new(ip, at.port()))
}

#[cfg(all(test, not(target_family = "wasm")))]
mod tests {
    use super::*;

    #[test]
    fn a_node_bound_at_every_address_is_reached_at_this_computers_own() {
        for (bound, url) in [
            ("127.0.0.1:8545", "http://127.0.0.1:8545"),
            ("0.0.0.0:8545", "http://127.0.0.1:8545"),
            ("[::]:8545", "http://[::1]:8545"),
            ("192.0.2.7:8545", "http://192.0.2.7:8545"),
        ] {
            assert_eq!(local_url(bound.parse().unwrap()), url);
        }
    }

    #[test]
    fn a_node_at_a_loopback_address_runs_on_this_computer() {
        for here in [
            "http://127.0.0.1:62409",
            "http://localhost:62409",
            "http://[::1]:62409",
        ] {
            assert_eq!(port_on_this_computer(here), Some(62409), "{here}");
        }
        for elsewhere in ["http://192.168.0.7:62409", "https://duckpond.test", ""] {
            assert_eq!(port_on_this_computer(elsewhere), None, "{elsewhere}");
        }
    }

    #[test]
    fn an_endpoint_is_an_origin_and_nothing_else() {
        assert_eq!(
            endpoint_origin(" http://127.0.0.1:8844/ ").as_deref(),
            Some("http://127.0.0.1:8844")
        );
        assert_eq!(endpoint_origin("http://a:b@host"), None);
        assert_eq!(endpoint_origin("http://host/v1"), None);
        assert_eq!(endpoint_origin("ftp://host"), None);
        assert_eq!(
            endpoint_origin("127.0.0.1:34329").as_deref(),
            Some("http://127.0.0.1:34329")
        );
        assert_eq!(
            endpoint_origin(" localhost:8844 ").as_deref(),
            Some("http://localhost:8844")
        );
        for (bare, origin) in [
            (
                "garage.ducktape.industries",
                "https://garage.ducktape.industries",
            ),
            (
                "garage.ducktape.industries/",
                "https://garage.ducktape.industries",
            ),
            ("node.lan:8844", "http://node.lan:8844"),
            ("localhost", "http://localhost"),
            ("10.0.0.2", "http://10.0.0.2"),
            ("[::1]:8844", "http://[::1]:8844"),
            (
                "http://garage.ducktape.industries",
                "http://garage.ducktape.industries",
            ),
        ] {
            assert_eq!(endpoint_origin(bare).as_deref(), Some(origin), "{bare:?}");
        }
        for junk in [
            "",
            "hello world",
            "host:port",
            "host/v1",
            "a:b@host",
            "host?x=1",
            "🦆aebagbaf",
        ] {
            assert_eq!(endpoint_origin(junk), None, "{junk:?}");
        }
    }
}
