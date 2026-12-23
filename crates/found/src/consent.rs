//! The founder keys this machine keeps: each a wallet of the workspace's keystore, beside a record
//! of the node it founded through and the exact network, founding time and public key it was made for.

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
    pub node: String,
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

pub fn founded_through<'a>(kept: &'a [Kept], node: &str) -> Option<&'a Kept> {
    kept.iter().find(|kept| kept.node == node)
}

pub fn made(
    workspace: &Path,
    node: &str,
    network: &str,
    founded: u64,
    password: &str,
) -> Result<Kept, String> {
    let made_before = kept(workspace)?
        .into_iter()
        .find(|kept| kept.network == network && kept.founded == founded);
    if let Some(kept) = made_before {
        return Ok(kept);
    }
    let wallet = wallet::sanitize_name(&format!("founder-{founded}-{network}"));
    wallet::create(workspace, &wallet, Kind::MlDsa65, password)?;
    let key = opened(workspace, &wallet, password)?;
    let kept = Kept {
        node: node.to_owned(),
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
    const NODE: &str = "http://127.0.0.1:7070";

    #[test]
    fn a_key_is_made_once_for_a_network_and_founding_time_and_found_again() {
        let workspace = tempfile::tempdir().unwrap();
        let made = made(workspace.path(), NODE, "pond", 9, PASSWORD).unwrap();
        assert_eq!(made.node, NODE);
        assert_eq!(made.network, "pond");
        assert_eq!(made.founded, 9);
        let again = super::made(workspace.path(), NODE, "pond", 9, "another password").unwrap();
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
        let kept = made(workspace.path(), NODE, network, 1796812189537, PASSWORD).unwrap();
        let consent = kept.consent();
        assert_eq!(consent.network, network);
        assert_eq!(consent.founded, 1796812189537);
        assert_eq!(consent.key, kept.key);
    }

    #[test]
    fn a_wallet_name_already_taken_is_refused_not_written_over() {
        let workspace = tempfile::tempdir().unwrap();
        let network = "a network whose name is far longer than any wallet name holds";
        let first = made(workspace.path(), NODE, network, 9, PASSWORD).unwrap();
        let clash = format!("{network}, and then some");
        let refused = made(workspace.path(), NODE, &clash, 9, PASSWORD);
        assert!(refused.is_err());
        assert_eq!(kept(workspace.path()).unwrap(), [first]);
    }

    #[test]
    fn a_founding_is_this_machines_through_the_node_its_key_was_made_through() {
        let workspace = tempfile::tempdir().unwrap();
        let ours = made(workspace.path(), NODE, "pond", 9, PASSWORD).unwrap();
        let kept = kept(workspace.path()).unwrap();
        assert_eq!(founded_through(&kept, NODE), Some(&ours));
        assert_eq!(founded_through(&kept, "http://127.0.0.1:7171"), None);
    }

    #[test]
    fn a_workspace_with_no_founding_keeps_no_founder_key() {
        let workspace = tempfile::tempdir().unwrap();
        assert_eq!(kept(workspace.path()).unwrap(), Vec::<Kept>::new());
    }
}
