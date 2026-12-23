//! `hand-over`: the newest release key names the key that follows it, for `crates/updater/release-keys.json`.
//! It prints the whole new file, and nothing when the seed is not the newest key's (ops/signer/README.md, Changing the release key).
use std::process::ExitCode;

use ducktape_updater::release::signing_key_from_hex;
use ducktape_updater::{Handover, PublicKey, RESERVE, TrustedKeys};

const USAGE: &str =
    "usage: RELEASE_SIGNING_KEY=<64 hex> hand-over <public key, 64 hex> <first sequence | reserve>";

fn handed_over(
    seed: &str,
    keys: &TrustedKeys,
    to: &str,
    from_sequence: &str,
) -> Result<String, String> {
    let signer = signing_key_from_hex(seed)
        .ok_or("RELEASE_SIGNING_KEY is not 64 hex characters (a 32-byte ed25519 seed)")?;
    let public = PublicKey::of(&signer);
    if public != keys.newest() {
        return Err(format!(
            "the seed's public key {public} is not the newest release key {}: nothing was signed",
            keys.newest()
        ));
    }
    let to = to
        .parse()
        .map_err(|_| "the new key is not 64 hex characters")?;
    let from_sequence = match from_sequence {
        "reserve" => RESERVE,
        sequence => sequence
            .parse()
            .map_err(|_| "the first sequence is a number or `reserve`")?,
    };
    let mut handovers = keys.handovers().to_vec();
    handovers.push(Handover::signed(&signer, to, from_sequence));
    let text = serde_json::to_string_pretty(&handovers).expect("handovers serialize");
    Ok(format!("{text}\n"))
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let made = match args.as_slice() {
        [to, from_sequence] => std::env::var("RELEASE_SIGNING_KEY")
            .map_err(|_| "RELEASE_SIGNING_KEY is not set".to_string())
            .and_then(|seed| handed_over(&seed, &TrustedKeys::published(), to, from_sequence)),
        _ => Err(USAGE.to_string()),
    };
    match made {
        Ok(file) => {
            print!("{file}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("hand-over: {error}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_printed_file_carries_the_chain_on_and_a_strangers_seed_prints_nothing() {
        let seed = |byte: &str| byte.repeat(32);
        let key = |byte: &str| PublicKey::of(&signing_key_from_hex(&seed(byte)).unwrap());
        let keys = TrustedKeys::pinned(key("01"));
        let file = handed_over(&seed("01"), &keys, &key("02").to_string(), "reserve").unwrap();
        let chain: Vec<Handover> = serde_json::from_str(&file).unwrap();
        let keys = keys.walked(&chain).unwrap();
        assert_eq!((keys.newest(), keys.signer_at(7)), (key("02"), key("01")));
        let to = key("03").to_string();
        let refused = handed_over(&seed("01"), &keys, &to, "8").unwrap_err();
        assert!(refused.contains("nothing was signed"), "{refused}");
        let file = handed_over(&seed("02"), &keys, &to, "8").unwrap();
        let chain: Vec<Handover> = serde_json::from_str(&file).unwrap();
        assert_eq!(keys.walked(&chain).unwrap().signer_at(8), key("03"));
    }
}
