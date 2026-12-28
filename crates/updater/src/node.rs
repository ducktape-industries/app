//! The node release as the signer publishes it: `release.signed.json`, core's `release.json` text, the release key's
//! signature over it and the handovers that lead to that key, in one file. Core's `node_home` reads it.

use crate::keys::TrustedKeys;
use crate::release::Signature;
use crate::verify::SignedManifest;

/// `release`, core's `release.json` text, signed as the file `release.signed.json` holds.
pub fn signed_node_release(
    signer: &ed25519_dalek::SigningKey,
    keys: &TrustedKeys,
    release: Vec<u8>,
) -> SignedManifest {
    let signature = Signature::sign_node_release(signer, &release);
    SignedManifest {
        manifest_bytes: release,
        signature,
        handovers: keys.handovers().to_vec(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::{Handover, RESERVE};
    use crate::release::PublicKey;
    use crate::release::testkit::key_pair;

    fn handed_over() -> TrustedKeys {
        let key = |seed: u8| PublicKey::of(&key_pair(seed));
        let handovers = [
            Handover::signed(&key_pair(1), key(2), 110),
            Handover::signed(&key_pair(2), key(3), RESERVE),
        ];
        TrustedKeys::pinned(key(1)).walked(&handovers).unwrap()
    }

    #[test]
    fn the_file_is_the_one_cores_nodes_read_after_a_handover() {
        let text = b"{\"pack\": \"p\"}\n".to_vec();
        let file = signed_node_release(&key_pair(2), &handed_over(), text).file();
        assert_eq!(file, include_str!("handed_over.json"));
    }
}
