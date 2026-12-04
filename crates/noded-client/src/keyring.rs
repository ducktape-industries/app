//! Where a network's keys live on a device: a directory under the device's
//! `remotes` directory, bound to the chain first seen under that name.

use std::path::Path;

const CHAIN_FOUNDING_TIME_FILE: &str = "network-founded";

/// Where a network's keys live on this device, and whether its NAME was
/// already here for another chain.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Keyring {
    /// The directory under `remotes`.
    pub dir: String,
    /// Another chain holds this name's directory: this one is a different
    /// network that happens to share it.
    pub other_chain: bool,
}

/// Binds `network` as the node names it, founded at `founded` (the node's
/// `Status::time`), to a key directory under `remotes`. A name is not an
/// identity — two chains can both be called "testkit" — but a name AND its
/// founding time are: the genesis block is built from exactly those two
/// (`Block::genesis(name, time)` in core). So the first chain seen under a
/// name keeps `<remotes>/<name>` (a directory from before this binding is
/// claimed by whichever chain connects first, and keeps working for it),
/// and any other chain with that name gets `<remotes>/<name>+<founded>` —
/// its own keys, never the first chain's.
pub fn bind(
    disk: &dyn crate::fs::Disk,
    remotes: &Path,
    network: &str,
    founded: u64,
) -> Result<Keyring, String> {
    let name = dir_name(network)?;
    let mark = remotes.join(&name).join(CHAIN_FOUNDING_TIME_FILE);
    let damaged = |error: &dyn std::fmt::Display| {
        format!(
            "This device can't tell which network its {network} keys belong to: {} is damaged ({error}). Remove it only if this node is the network those keys were made on.",
            mark.display()
        )
    };
    let known = match disk.read(&mark).map_err(|error| damaged(&error))? {
        Some(bytes) => Some(
            std::str::from_utf8(&bytes)
                .map_err(|error| damaged(&error))?
                .trim()
                .parse::<u64>()
                .map_err(|error| damaged(&error))?,
        ),
        None => None,
    };
    match known {
        Some(known) if known != founded => Ok(Keyring {
            dir: format!("{name}+{founded}"),
            other_chain: true,
        }),
        Some(_) => Ok(Keyring {
            dir: name,
            other_chain: false,
        }),
        None => {
            let written = disk.write(&mark, founded.to_string().as_bytes(), false);
            if let Err(error) = written {
                tracing::warn!(target: "ducktape::app", %error, network, "chain mark not written");
            }
            Ok(Keyring {
                dir: name,
                other_chain: false,
            })
        }
    }
}

pub fn bound(
    disk: &dyn crate::fs::Disk,
    remotes: &Path,
    network: &str,
    founded: u64,
) -> Result<Option<String>, String> {
    let name = dir_name(network)?;
    let mark = remotes.join(&name).join(CHAIN_FOUNDING_TIME_FILE);
    let unread = |error: &dyn std::fmt::Display| format!("{}: {error}", mark.display());
    let Some(bytes) = disk.read(&mark).map_err(|error| unread(&error))? else {
        return Ok(None);
    };
    let first = std::str::from_utf8(&bytes).map_err(|error| unread(&error))?;
    match first.trim() == founded.to_string() {
        true => Ok(Some(name)),
        false => Ok(Some(format!("{name}+{founded}"))),
    }
}

fn dir_name(network: &str) -> Result<String, String> {
    let name: String = network
        .chars()
        .map(
            |c| match c.is_ascii_alphanumeric() || c == '-' || c == '.' {
                true => c,
                false => '_',
            },
        )
        .collect();
    let unnamed = name.is_empty() || name.chars().all(|c| c == '.');
    if unnamed {
        return Err("the node named no network".into());
    }
    Ok(name)
}

/// The chain the keyring directory `dir` ([`bind`]'s answer) holds keys for, as `<name>+<founded>`.
pub fn chain(disk: &dyn crate::fs::Disk, remotes: &Path, dir: &str) -> Result<String, String> {
    if dir.contains('+') {
        return Ok(dir.to_owned());
    }
    let mark = remotes.join(dir).join(CHAIN_FOUNDING_TIME_FILE);
    let unread = |error: &dyn std::fmt::Display| format!("{}: {error}", mark.display());
    let bytes = disk
        .read(&mark)
        .map_err(|error| unread(&error))?
        .ok_or_else(|| format!("{} is not there", mark.display()))?;
    let founded = std::str::from_utf8(&bytes)
        .map_err(|error| unread(&error))?
        .trim()
        .parse::<u64>()
        .map_err(|error| unread(&error))?;
    Ok(format!("{dir}+{founded}"))
}

#[cfg(all(test, not(target_family = "wasm")))]
mod tests {
    use super::*;

    #[test]
    fn a_chains_directory_reads_as_bound_without_binding_one() {
        let remotes = tempfile::tempdir().unwrap();
        let read = |founded| bound(&crate::fs::Native, remotes.path(), "testkit", founded).unwrap();
        assert_eq!(read(100), None);
        assert!(!remotes.path().join("testkit").exists());
        bind(&crate::fs::Native, remotes.path(), "testkit", 100).unwrap();
        assert_eq!(read(100), Some("testkit".to_owned()));
        assert_eq!(read(200), Some("testkit+200".to_owned()));
    }

    #[test]
    fn a_name_binds_to_the_chain_first_seen_under_it() {
        let remotes = tempfile::tempdir().unwrap();
        let first = bind(&crate::fs::Native, remotes.path(), "testkit", 100).unwrap();
        assert_eq!(first.dir, "testkit");
        assert!(!first.other_chain);
        assert_eq!(
            bind(&crate::fs::Native, remotes.path(), "testkit", 100).unwrap(),
            first
        );
        let other = bind(&crate::fs::Native, remotes.path(), "testkit", 200).unwrap();
        assert_eq!(other.dir, "testkit+200");
        assert!(other.other_chain);
        assert_eq!(
            bind(&crate::fs::Native, remotes.path(), "testkit", 200).unwrap(),
            other
        );
        assert_eq!(
            bind(&crate::fs::Native, remotes.path(), "testkit", 100).unwrap(),
            first
        );
        assert!(bind(&crate::fs::Native, remotes.path(), "", 1).is_err());
        assert!(bind(&crate::fs::Native, remotes.path(), "..", 1).is_err());
    }

    #[test]
    fn a_keyrings_chain_is_its_name_and_founding_time() {
        let remotes = tempfile::tempdir().unwrap();
        let disk = &crate::fs::Native;
        let first = bind(disk, remotes.path(), "testkit", 100).unwrap();
        assert_eq!(
            chain(disk, remotes.path(), &first.dir).unwrap(),
            "testkit+100"
        );
        let other = bind(disk, remotes.path(), "testkit", 200).unwrap();
        assert_eq!(
            chain(disk, remotes.path(), &other.dir).unwrap(),
            "testkit+200"
        );
        assert!(chain(disk, remotes.path(), "unbound").is_err());
    }

    #[test]
    fn a_damaged_chain_mark_is_never_claimed() {
        let remotes = tempfile::tempdir().unwrap();
        let mark = remotes
            .path()
            .join("testkit")
            .join(CHAIN_FOUNDING_TIME_FILE);
        std::fs::create_dir_all(mark.parent().unwrap()).unwrap();
        for damaged in ["", "10O", "\u{0}\u{0}"] {
            std::fs::write(&mark, damaged).unwrap();
            let refused = bind(&crate::fs::Native, remotes.path(), "testkit", 100).unwrap_err();
            assert!(refused.contains(CHAIN_FOUNDING_TIME_FILE), "{refused}");
            let left = std::fs::read_to_string(&mark).unwrap();
            assert_eq!(left, damaged, "the mark was claimed");
        }
        std::fs::remove_file(&mark).unwrap();
        std::fs::create_dir(&mark).unwrap();
        assert!(bind(&crate::fs::Native, remotes.path(), "testkit", 100).is_err());
        assert!(mark.is_dir());
    }

    #[test]
    fn a_key_directory_from_before_the_binding_goes_to_the_first_chain_that_connects() {
        let remotes = tempfile::tempdir().unwrap();
        let keys = remotes
            .path()
            .join("testkit")
            .join("keys")
            .join("default.key");
        std::fs::create_dir_all(keys.parent().unwrap()).unwrap();
        std::fs::write(&keys, "sealed").unwrap();
        assert_eq!(
            bind(&crate::fs::Native, remotes.path(), "testkit", 7)
                .unwrap()
                .dir,
            "testkit"
        );
        assert!(keys.exists(), "the old key is left where it was");
        assert!(
            bind(&crate::fs::Native, remotes.path(), "testkit", 8)
                .unwrap()
                .other_chain
        );
    }
}
