//! The founder keys this machine keeps: each a wallet of the workspace's keystore, beside a record,
//! written once its recovery words were shown, of the network, founding time and key it was made for.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use ducktape_founding::Consent;
use keystore::{Kind, userkey, wallet};
use noded_client::Signer;
use serde::{Deserialize, Serialize};

const RECORDS: &str = "founding";
const RECORD: &str = "json";

/// A founder key kept here: what it was made for and the wallet that holds it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Kept {
    pub network: String,
    pub founded: u64,
    pub key: Vec<u8>,
    pub wallet: String,
}

impl Kept {
    pub fn consent(&self) -> Consent {
        Consent {
            network: self.network.clone(),
            founded: self.founded,
            key: self.key.clone(),
        }
    }
}

pub fn kept(workspace: &Path) -> Result<Vec<Kept>, String> {
    let folder = workspace.join(RECORDS);
    let entries = match std::fs::read_dir(&folder) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(format!("{}: {error}", folder.display())),
    };
    let mut kept = Vec::new();
    for entry in entries {
        let path = entry.map_err(|error| error.to_string())?.path();
        let is_record = path
            .extension()
            .is_some_and(|extension| extension == RECORD);
        if !is_record {
            continue;
        }
        let text = std::fs::read_to_string(&path)
            .map_err(|error| format!("{}: {error}", path.display()))?;
        let record =
            serde_json::from_str(&text).map_err(|error| format!("{}: {error}", path.display()))?;
        kept.push(record);
    }
    Ok(kept)
}

pub fn founder<'a>(kept: &'a [Kept], network: &str, founded: u64) -> Option<&'a Kept> {
    kept.iter()
        .find(|kept| kept.consent().is_for(network, founded))
}

pub fn made(
    workspace: &Path,
    network: &str,
    founded: u64,
    password: &str,
    show: impl FnOnce(&str) -> Result<(), String>,
) -> Result<Kept, String> {
    let held = kept(workspace)?;
    if let Some(kept) = founder(&held, network, founded) {
        return Ok(kept.clone());
    }
    let wallet = wallet::sanitize_name(&format!("founder-{founded}-{network}"));
    let file = wallet::key_file(workspace, &wallet);
    let recorded = held.iter().any(|kept| kept.wallet == wallet);
    let minted = match (recorded, file.exists()) {
        (false, true) => wallet::reopen(workspace, &wallet, password)?,
        (_, _) => wallet::create(workspace, &wallet, Kind::MlDsa65, password)?,
    };
    minted.shown(|_, words| show(words))?;
    let key = opened(workspace, &wallet, password)?;
    let kept = Kept {
        network: network.to_owned(),
        founded,
        key: key.public_key(),
        wallet,
    };
    record(workspace, &kept)?;
    Ok(kept)
}

pub fn signer(workspace: &Path, kept: &Kept, password: &str) -> Result<Arc<dyn Signer>, String> {
    opened(workspace, &kept.wallet, password)
}

fn opened(workspace: &Path, wallet: &str, password: &str) -> Result<Arc<dyn Signer>, String> {
    let key = userkey::open_user_key_at(&wallet::key_file(workspace, wallet), password)?;
    Ok(Arc::new(key))
}

pub fn closing(workspace: &Path, kept: &Kept, node: &str) -> String {
    let wallet = wallet::key_file(workspace, &kept.wallet);
    format!(
        "The founding of {network} is done. Its node answers at {node}.\n\n\
         Two keys nothing can bring back, not even a later release:\n\
         - Your account's key: {wallet}, opened with its password. Lost with its 24 recovery words, the account is gone.\n\
         - The node's key: identity.key in the node's workspace on the computer that runs it, or in the folder its --node-keys names. \
         It is the network's only validator key. Lost, the network never makes another block. \
         While the network runs on one computer, losing that computer loses the network, and a copy of the key does not bring it back. \
         Once a second computer has joined, copy that file somewhere private, so the computer that is left can go on. \
         Whoever holds a copy can decide for the network.",
        network = kept.network,
        wallet = wallet.display(),
    )
}

fn record(workspace: &Path, kept: &Kept) -> Result<(), String> {
    let folder = workspace.join(RECORDS);
    std::fs::create_dir_all(&folder).map_err(|error| format!("{}: {error}", folder.display()))?;
    let path: PathBuf = folder.join(format!("{}.{RECORD}", kept.wallet));
    let text = serde_json::to_string_pretty(kept).map_err(|error| error.to_string())?;
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .map_err(|error| format!("{}: {error}", path.display()))?;
    std::io::Write::write_all(&mut file, text.as_bytes())
        .map_err(|error| format!("{}: {error}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const PASSWORD: &str = "a password long enough";

    fn seen(_: &str) -> Result<(), String> {
        Ok(())
    }

    fn unasked(words: &str) -> Result<(), String> {
        panic!("shown again: {} words", words.split_whitespace().count())
    }

    #[test]
    fn a_key_is_made_once_for_a_network_and_founding_time_and_found_again() {
        let workspace = tempfile::tempdir().unwrap();
        let made = made(workspace.path(), "pond", 9, PASSWORD, seen).unwrap();
        assert_eq!(made.network, "pond");
        assert_eq!(made.founded, 9);
        let again = super::made(workspace.path(), "pond", 9, "another password", unasked).unwrap();
        assert_eq!(again, made);
        assert_eq!(kept(workspace.path()).unwrap(), std::slice::from_ref(&made));
        let opened = signer(workspace.path(), &made, PASSWORD).unwrap();
        assert_eq!(opened.scheme(), abi::Scheme::MlDsa65);
        assert_eq!(opened.public_key(), made.key);
    }

    #[test]
    fn a_consent_holds_the_network_and_time_exactly_as_made() {
        let workspace = tempfile::tempdir().unwrap();
        let network = "a network whose name is far longer than any wallet name holds";
        let kept = made(workspace.path(), network, 1796812189537, PASSWORD, seen).unwrap();
        let consent = kept.consent();
        assert_eq!(consent.network, network);
        assert_eq!(consent.founded, 1796812189537);
        assert_eq!(consent.key, kept.key);
    }

    #[test]
    fn a_wallet_name_already_taken_is_refused_not_written_over() {
        let workspace = tempfile::tempdir().unwrap();
        let network = "a network whose name is far longer than any wallet name holds";
        let first = made(workspace.path(), network, 9, PASSWORD, seen).unwrap();
        let clash = format!("{network}, and then some");
        let refused = made(workspace.path(), &clash, 9, PASSWORD, seen);
        assert!(refused.is_err());
        assert_eq!(kept(workspace.path()).unwrap(), [first]);
    }

    #[test]
    fn a_network_is_this_machines_by_its_name_and_founding_time_whatever_node_answers() {
        let workspace = tempfile::tempdir().unwrap();
        let ours = made(workspace.path(), "pond", 9, PASSWORD, seen).unwrap();
        let kept = kept(workspace.path()).unwrap();
        assert_eq!(founder(&kept, "pond", 9), Some(&ours));
        assert_eq!(founder(&kept, "pond", 10), None);
        assert_eq!(founder(&kept, "lake", 9), None);
    }

    #[test]
    fn a_record_an_older_build_wrote_with_its_nodes_address_still_reads() {
        let workspace = tempfile::tempdir().unwrap();
        let folder = workspace.path().join(RECORDS);
        std::fs::create_dir_all(&folder).unwrap();
        let older = r#"{"node":"http://127.0.0.1:7070","network":"pond","founded":9,"key":[5],"wallet":"founder-9-pond"}"#;
        std::fs::write(folder.join("founder-9-pond.json"), older).unwrap();
        let kept = kept(workspace.path()).unwrap();
        assert!(founder(&kept, "pond", 9).is_some());
    }

    #[test]
    fn the_founders_recovery_words_are_shown_once_and_open_the_key_again() {
        let workspace = tempfile::tempdir().unwrap();
        let mut shown = String::new();
        let made = made(workspace.path(), "pond", 9, PASSWORD, |words| {
            shown = words.to_owned();
            Ok(())
        })
        .unwrap();
        assert_eq!(shown.split_whitespace().count(), 24);
        let elsewhere = tempfile::tempdir().unwrap();
        let restored =
            wallet::import(elsewhere.path(), "again", Kind::MlDsa65, &shown, PASSWORD).unwrap();
        let key: String = made.key.iter().map(|byte| format!("{byte:02x}")).collect();
        assert_eq!(restored.pubkey, key);
        super::made(workspace.path(), "pond", 9, PASSWORD, unasked).unwrap();
    }

    #[test]
    fn words_that_could_not_be_shown_leave_no_record_and_are_shown_by_the_next_run() {
        let workspace = tempfile::tempdir().unwrap();
        let mut unseen = String::new();
        let failed = made(workspace.path(), "pond", 9, PASSWORD, |words| {
            unseen = words.to_owned();
            Err("the terminal went away".to_owned())
        });
        assert_eq!(failed, Err("the terminal went away".to_owned()));
        assert_eq!(kept(workspace.path()).unwrap(), Vec::<Kept>::new());
        let mut shown = String::new();
        let made = made(workspace.path(), "pond", 9, PASSWORD, |words| {
            shown = words.to_owned();
            Ok(())
        });
        assert_eq!(shown, unseen);
        assert_eq!(kept(workspace.path()).unwrap(), [made.unwrap()]);
    }

    #[test]
    fn a_done_founding_names_both_keys_and_where_each_is() {
        let workspace = tempfile::tempdir().unwrap();
        let kept = made(workspace.path(), "pond", 9, PASSWORD, seen).unwrap();
        let said = closing(workspace.path(), &kept, "http://127.0.0.1:7070");
        let wallet = wallet::key_file(workspace.path(), &kept.wallet);
        for named in [
            "http://127.0.0.1:7070",
            &wallet.display().to_string(),
            "identity.key",
            "only validator key",
            "24 recovery words",
        ] {
            assert!(said.contains(named), "{named} in {said}");
        }
    }

    #[test]
    fn a_workspace_with_no_founding_keeps_no_founder_key() {
        let workspace = tempfile::tempdir().unwrap();
        assert_eq!(kept(workspace.path()).unwrap(), Vec::<Kept>::new());
    }
}
