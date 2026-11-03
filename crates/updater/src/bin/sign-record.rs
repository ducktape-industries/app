//! `sign-record`: the release key's signature over one file under RECORD_NS, for the records a contract roll waits on (r2.sh):
//! `RELEASE_SIGNING_KEY=<64 hex> sign-record FILE` prints it as 128 hex characters, and signs nothing with a seed whose
//! public half is not the key installs pin.
use std::process::ExitCode;

use ducktape_updater::release::signing_key_from_hex;
use ducktape_updater::{PublicKey, RELEASE_KEY, Signature};

const USAGE: &str = "usage: RELEASE_SIGNING_KEY=<64 hex> sign-record FILE";

fn signed(seed: &str, expect: &PublicKey, bytes: &[u8]) -> Result<Signature, String> {
    let signer = signing_key_from_hex(seed)
        .ok_or_else(|| "RELEASE_SIGNING_KEY is not 64 hex characters".to_string())?;
    let public = PublicKey::of(&signer);
    if public != *expect {
        return Err(format!(
            "RELEASE_SIGNING_KEY's public half is {public}, not the pinned {expect}: nothing signed"
        ));
    }
    Ok(Signature::sign_record(&signer, bytes))
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let made = match args.as_slice() {
        [path] => std::env::var("RELEASE_SIGNING_KEY")
            .map_err(|_| "RELEASE_SIGNING_KEY is not set".to_string())
            .and_then(|seed| {
                let bytes = std::fs::read(path).map_err(|error| format!("{path}: {error}"))?;
                signed(&seed, &RELEASE_KEY, &bytes)
            }),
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

    #[test]
    fn a_pinned_seed_signs_the_files_bytes_as_a_record_never_as_a_release() {
        let seed = "07".repeat(32);
        let public = PublicKey::of(&signing_key_from_hex(&seed).unwrap());
        let signature = signed(&seed, &public, b"record").unwrap();
        assert!(signature.verifies_record(&public, b"record"));
        assert!(!signature.verifies_record(&public, b"another record"));
        assert!(!signature.verifies(&public, b"record"));
        assert_eq!(signature.to_string().len(), 128);
    }

    #[test]
    fn a_seed_that_is_not_the_pinned_keys_signs_nothing() {
        let refused = signed(&"07".repeat(32), &RELEASE_KEY, b"record").unwrap_err();
        assert!(refused.contains("nothing signed"), "{refused}");
    }
}
