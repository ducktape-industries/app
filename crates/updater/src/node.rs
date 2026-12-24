//! The node release a workspace is given its `ducktape` from: `release.signed.json`, core's `release.json` text, the
//! release key's signature over it and the handovers that lead to that key, in one file. The server it is read from is
//! trusted for nothing: the signed text names each platform's binary by its sha256.

use std::collections::BTreeMap;

use serde::Deserialize;

use crate::keys::TrustedKeys;
use crate::release::Signature;
use crate::sha::Sha;
use crate::verify::{Refusal, SignedManifest};

/// One platform's `ducktape` as a signed release names it, and that release's time: a later release's is higher.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodeBinary {
    pub url: String,
    pub sha256: Sha,
    pub time: u64,
}

#[derive(Deserialize)]
struct Named {
    url: String,
    sha256: Sha,
}

#[derive(Deserialize)]
struct NodeRelease {
    time: u64,
    binaries: BTreeMap<String, Named>,
}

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

/// The `ducktape` `file` names for `platform` (`macos-aarch64`), once a key signed it that `keys` or the handovers
/// beside it lead to, and that no other replaced before `built`, the sequence of the app that asks.
pub fn node_binary(
    file: &[u8],
    keys: &TrustedKeys,
    built: u64,
    platform: &str,
) -> Result<NodeBinary, Refusal> {
    let signed = SignedManifest::from_file(file)?;
    let keys = keys.walked(&signed.handovers)?.signing_since(built);
    let theirs = keys.iter().any(|key| {
        signed
            .signature
            .verifies_node_release(key, &signed.manifest_bytes)
    });
    if !theirs {
        return Err(Refusal::BadSignature);
    }
    let mut release: NodeRelease =
        serde_json::from_slice(&signed.manifest_bytes).map_err(|_| Refusal::MalformedManifest)?;
    let Named { url, sha256 } = release
        .binaries
        .remove(platform)
        .ok_or(Refusal::NoArtifactForPlatform)?;
    let time = release.time;
    Ok(NodeBinary { url, sha256, time })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::{Handover, RESERVE};
    use crate::release::PublicKey;
    use crate::release::testkit::key_pair;

    const MAC: &str = "macos-aarch64";
    const URL: &str = "https://downloads.test/ducktape/ducktape-macos-aarch64";

    fn release() -> Vec<u8> {
        let sha256 = Sha::digest(b"ducktape").to_string();
        let binary = serde_json::json!({ "url": URL, "sha256": sha256, "size": 8 });
        let release = serde_json::json!({ "commit": "c", "time": 1, "binaries": { MAC: binary } });
        release.to_string().into_bytes()
    }

    fn pinned(seed: u8) -> TrustedKeys {
        TrustedKeys::pinned(PublicKey::of(&key_pair(seed)))
    }

    fn handed_over() -> TrustedKeys {
        let key = |seed: u8| PublicKey::of(&key_pair(seed));
        let handovers = [
            Handover::signed(&key_pair(1), key(2), 110),
            Handover::signed(&key_pair(2), key(3), RESERVE),
        ];
        pinned(1).walked(&handovers).unwrap()
    }

    #[test]
    fn the_file_is_the_one_cores_nodes_read_after_a_handover() {
        let text = b"{\"pack\": \"p\"}\n".to_vec();
        let file = signed_node_release(&key_pair(2), &handed_over(), text).file();
        assert_eq!(file, include_str!("handed_over.json"));
    }

    #[test]
    fn an_app_built_after_a_handover_takes_nothing_the_old_key_signs() {
        let keys = handed_over();
        let read = |seed: u8, trusted: &TrustedKeys, built: u64| {
            let file = signed_node_release(&key_pair(seed), &keys, release()).file();
            node_binary(file.as_bytes(), trusted, built, MAC).map(|_| ())
        };
        assert_eq!(read(1, &pinned(1), 109), Ok(()));
        assert_eq!(read(2, &pinned(1), 109), Ok(()), "a key it never saw");
        assert_eq!(read(2, &keys, 110), Ok(()));
        assert_eq!(read(1, &keys, 110), Err(Refusal::BadSignature));
        assert_eq!(read(4, &keys, 110), Err(Refusal::BadSignature));
    }

    #[test]
    fn a_signed_release_names_each_platforms_binary() {
        let (signer, keys) = (key_pair(1), pinned(1));
        let file = signed_node_release(&signer, &keys, release()).file();
        let named = node_binary(file.as_bytes(), &keys, 0, MAC).unwrap();
        assert_eq!(named.url, URL);
        assert_eq!(named.sha256, Sha::digest(b"ducktape"));
        assert_eq!(named.time, 1);
        let missing = node_binary(file.as_bytes(), &keys, 0, "linux-x86_64");
        assert_eq!(missing, Err(Refusal::NoArtifactForPlatform));
    }

    #[test]
    fn a_release_unsigned_signed_by_another_or_changed_after_names_nothing() {
        let (signer, keys) = (key_pair(1), pinned(1));
        let unsigned = node_binary(&release(), &keys, 0, MAC);
        assert_eq!(unsigned, Err(Refusal::MalformedManifest));
        let anothers = signed_node_release(&key_pair(2), &keys, release()).file();
        let refused = node_binary(anothers.as_bytes(), &keys, 0, MAC);
        assert_eq!(refused, Err(Refusal::BadSignature));
        let changed = signed_node_release(&signer, &keys, release()).file();
        let changed = changed.replace("downloads.test", "downloads.other");
        let refused = node_binary(changed.as_bytes(), &keys, 0, MAC);
        assert_eq!(refused, Err(Refusal::BadSignature));
        let app_release = SignedManifest {
            signature: Signature::sign(&signer, &release()),
            manifest_bytes: release(),
            handovers: Vec::new(),
        };
        let refused = node_binary(app_release.file().as_bytes(), &keys, 0, MAC);
        assert_eq!(refused, Err(Refusal::BadSignature));
    }
}
