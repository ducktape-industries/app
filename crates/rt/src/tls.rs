//! The TLS a native client connection speaks: rustls on ring, TLS 1.3 and 1.2, the webpki roots,
//! decided here whatever providers the dependency graph has built rustls with.

use std::sync::{Arc, LazyLock};

static CLIENT: LazyLock<Arc<rustls::ClientConfig>> = LazyLock::new(|| {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let roots = rustls::RootCertStore {
        roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
    };
    let config = rustls::ClientConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13, &rustls::version::TLS12])
        .expect("ring serves TLS 1.3 and 1.2")
        .with_root_certificates(roots)
        .with_no_client_auth();
    Arc::new(config)
});

pub fn client() -> Arc<rustls::ClientConfig> {
    CLIENT.clone()
}

#[cfg(test)]
mod tests;
