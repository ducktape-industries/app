//! `sign-record`: the release key's signature over one file under RECORD_NS, for the records a contract roll waits on (r2.sh).
//! `RELEASE_SIGNING_KEY=<64 hex> sign-record SEQUENCE FILE` prints it as 128 hex characters; it signs with the key that
//! signs the release at SEQUENCE, the one the record names, and nothing with any other seed.
use std::process::ExitCode;

use ducktape_updater::{Signature, TrustedKeys};

const USAGE: &str = "usage: RELEASE_SIGNING_KEY=<64 hex> sign-record SEQUENCE FILE";

fn signed(
    seed: &str,
    keys: &TrustedKeys,
    sequence: u64,
    bytes: &[u8],
) -> Result<Signature, String> {
    let signer = keys.signing_key_for(seed, sequence)?;
    Ok(Signature::sign_record(&signer, bytes))
}

fn sign(sequence: &str, path: &str) -> Result<Signature, String> {
    let sequence = sequence
        .parse()
        .map_err(|error| format!("SEQUENCE {sequence}: {error}"))?;
    let seed = std::env::var("RELEASE_SIGNING_KEY")
        .map_err(|_| "RELEASE_SIGNING_KEY is not set".to_string())?;
    let bytes = std::fs::read(path).map_err(|error| format!("{path}: {error}"))?;
    signed(&seed, &TrustedKeys::published(), sequence, &bytes)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let made = match args.as_slice() {
        [sequence, path] => sign(sequence, path),
        _ => Err(USAGE.to_string()),
    };
    match made {
        Ok(signature) => {
            println!("{signature}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("sign-record: {error}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ducktape_updater::keys::RESERVE;
    use ducktape_updater::release::signing_key_from_hex;
    use ducktape_updater::{Handover, PublicKey};

    fn seed(byte: u8) -> String {
        format!("{byte:02x}").repeat(32)
    }

    fn key(byte: u8) -> PublicKey {
        PublicKey::of(&signing_key_from_hex(&seed(byte)).unwrap())
    }

    #[test]
    fn a_seed_signs_the_files_bytes_as_a_record_never_as_a_release() {
        let signature = signed(&seed(7), &TrustedKeys::pinned(key(7)), 1, b"record").unwrap();
        assert!(signature.verifies_record(&key(7), b"record"));
        assert!(!signature.verifies_record(&key(7), b"another record"));
        assert!(!signature.verifies(&key(7), b"record"));
        assert_eq!(signature.to_string().len(), 128);
    }

    #[test]
    fn a_record_is_signed_by_the_key_of_the_release_it_names() {
        let handover = |from: u8, to: u8, from_sequence: u64| {
            let signer = signing_key_from_hex(&seed(from)).unwrap();
            Handover::signed(&signer, key(to), from_sequence)
        };
        let keys = TrustedKeys::pinned(key(7))
            .walked(&[handover(7, 8, 18), handover(8, 9, RESERVE)])
            .unwrap();
        for (sequence, signer) in [(17, 7), (18, 8), (u64::MAX - 1, 8)] {
            for held in [7, 8, 9] {
                let made = signed(&seed(held), &keys, sequence, b"record");
                assert_eq!(made.is_ok(), held == signer, "{held} at {sequence}");
            }
        }
    }
}
