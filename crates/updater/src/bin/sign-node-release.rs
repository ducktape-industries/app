//! `sign-node-release`: `RELEASE_SIGNING_KEY=<64 hex> sign-node-release SEQUENCE RELEASE.JSON` prints the `release.signed.json`
//! a node and a founding read a core release from; it signs with the key that signs releases at SEQUENCE, the newest date
//! the release names, and nothing with any other seed.
use std::process::ExitCode;

use ducktape_updater::TrustedKeys;
use ducktape_updater::node::signed_node_release;

const USAGE: &str = "usage: RELEASE_SIGNING_KEY=<64 hex> sign-node-release SEQUENCE RELEASE.JSON";

fn signed(
    seed: &str,
    keys: &TrustedKeys,
    sequence: u64,
    release: Vec<u8>,
) -> Result<String, String> {
    let signer = keys.signing_key_for(seed, sequence)?;
    Ok(signed_node_release(&signer, keys, release).file())
}

fn sign(sequence: &str, path: &str) -> Result<String, String> {
    let sequence = sequence
        .parse()
        .map_err(|error| format!("SEQUENCE {sequence}: {error}"))?;
    let seed = std::env::var("RELEASE_SIGNING_KEY")
        .map_err(|_| "RELEASE_SIGNING_KEY is not set".to_string())?;
    let release = std::fs::read(path).map_err(|error| format!("{path}: {error}"))?;
    signed(&seed, &TrustedKeys::published(), sequence, release)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let made = match args.as_slice() {
        [sequence, path] => sign(sequence, path),
        _ => Err(USAGE.to_string()),
    };
    match made {
        Ok(file) => {
            print!("{file}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("sign-node-release: {error}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ducktape_updater::release::signing_key_from_hex;
    use ducktape_updater::{Handover, PublicKey, SignedManifest};

    fn seed(byte: u8) -> String {
        format!("{byte:02x}").repeat(32)
    }

    fn key(byte: u8) -> PublicKey {
        PublicKey::of(&signing_key_from_hex(&seed(byte)).unwrap())
    }

    #[test]
    fn a_seed_signs_the_releases_text_as_it_is_and_as_no_app_release() {
        let release = b"{\"commit\": \"c\"}\n".to_vec();
        let keys = TrustedKeys::pinned(key(7));
        let file = signed(&seed(7), &keys, 1, release.clone()).unwrap();
        let read = SignedManifest::from_file(file.as_bytes()).unwrap();
        assert_eq!(read.manifest_bytes, release);
        assert!(read.signature.verifies_node_release(&key(7), &release));
        assert!(!read.signature.verifies(&key(7), &release));
    }

    #[test]
    fn a_release_is_signed_by_the_key_of_its_sequence_and_carries_the_handovers() {
        let handover = Handover::signed(&signing_key_from_hex(&seed(7)).unwrap(), key(8), 18);
        let keys = TrustedKeys::pinned(key(7))
            .walked(std::slice::from_ref(&handover))
            .unwrap();
        for (sequence, signer) in [(17, 7), (18, 8)] {
            for held in [7, 8, 9] {
                let made = signed(&seed(held), &keys, sequence, b"{}".to_vec());
                assert_eq!(made.is_ok(), held == signer, "{held} at {sequence}");
            }
        }
        let file = signed(&seed(8), &keys, 18, b"{}".to_vec()).unwrap();
        let read = SignedManifest::from_file(file.as_bytes()).unwrap();
        assert_eq!(read.handovers, [handover]);
    }
}
