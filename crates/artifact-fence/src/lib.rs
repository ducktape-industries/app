//! What an artifact may reach, for every surface that shows one: the policy its pages carry, on the desktop and
//! phone as `duck:` pages and in a browser from the artifact origin, the address check, and WebKit's content rules.

mod registry;
mod webkit;

pub use webkit::webkit_content_rules;

pub const CONTENT_SECURITY_POLICY: &str = "default-src duck: data: blob: 'unsafe-inline'; script-src duck: data: blob: 'unsafe-inline' 'unsafe-eval' https://cdnjs.cloudflare.com; worker-src duck: data: blob:; object-src 'none'";

/// [`CONTENT_SECURITY_POLICY`] where an artifact is served from an origin of its own: `'self'` for `duck:`.
pub fn origin_policy() -> String {
    CONTENT_SECURITY_POLICY.replace("duck:", "'self'")
}

pub fn private(address: &str) -> bool {
    let Ok(url) = url::Url::parse(address) else {
        return false;
    };
    if !matches!(url.scheme(), "http" | "https" | "ws" | "wss") {
        return false;
    }
    match url.host() {
        Some(url::Host::Domain(name)) => {
            let name = name.trim_end_matches('.');
            name == "localhost" || name.ends_with(".localhost")
        }
        Some(url::Host::Ipv4(ip)) => !registry::reachable_v4(ip),
        Some(url::Host::Ipv6(ip)) => !registry::reachable_v6(ip),
        None => false,
    }
}

#[cfg(test)]
mod tests;
