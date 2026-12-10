//! A client connection's TLS is ring's even when rustls is also built with aws-lc-rs, as this
//! crate's dev-dependencies build it.
use super::*;

#[test]
fn a_client_connection_speaks_ring_whatever_providers_rustls_was_built_with() {
    let speaks = format!("{:?}", client().crypto_provider());
    let ring = format!("{:?}", rustls::crypto::ring::default_provider());
    assert_eq!(speaks, ring);
}
