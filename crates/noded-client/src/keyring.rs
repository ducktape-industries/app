//! Where a network's keys live on a device: a directory under the device's `remotes` directory,
//! which belongs to the one genesis its `network-genesis` mark names. A name is no identity:
//! directories from when it was one are claimed once, by the chain founded when theirs was.

use std::path::Path;
use std::sync::Arc;

use crate::fs::{Answer, Disk};
use crate::words;
use ducktape_locale::{Phrase, Tongue, phrase};

const FOUNDED: &str = "network-founded";
const GENESIS: &str = "network-genesis";
const KEY_FROM_BEFORE_MARKS: &str = "keys/default.key";
const SALT_BYTES: usize = 4;

/// Binds the network whose genesis block is `genesis` to a key directory under `remotes`, and
/// answers its name: the one marked with that genesis, else the unclaimed one an earlier build kept
/// for a network of this name and founding time, else `<name>#<salt>`. Only an earlier build's is
/// waited for, since another instance may be claiming it for a network of its own; the last is
/// this network's by its name.
pub async fn bind(
    disk: &dyn Disk,
    remotes: &Path,
    network: &str,
    founded: u64,
    genesis: &[u8; 32],
) -> Result<String, Phrase> {
    let name = crate::hex::hex_encode(genesis);
    while let Some(dir) = bound(disk, remotes, network, founded, Some(genesis))? {
        if owner(disk, remotes, &dir)? == Some(*genesis) {
            return Ok(dir);
        }
        let mark = remotes.join(&dir).join(GENESIS);
        let claimed = claim(disk, &mark, name.clone()).await;
        claimed.map_err(|error| failed(&mark, error))?;
    }
    let dir = own_dir(network, genesis)?;
    if owner(disk, remotes, &dir)?.is_some() {
        return Err(phrase(
            format!("Another network's keys are in {dir} on this device."),
            format!("이 기기의 {dir} 폴더에 다른 네트워크의 키가 있습니다."),
        ));
    }
    drop(claim(disk, &remotes.join(&dir).join(GENESIS), name));
    Ok(dir)
}

/// `name` in `mark`, unless another claim stands there as this one lands.
fn claim(disk: &dyn Disk, mark: &Path, name: String) -> Answer<bool> {
    let first = move |kept: Option<&[u8]>| {
        Ok(Some(
            kept.map_or_else(|| name.clone().into_bytes(), <[u8]>::to_vec),
        ))
    };
    disk.change(mark, false, Arc::new(first))
}

/// The key directory a network has on this device, none bound: `genesis` is `None` for a founding
/// whose first block is not made yet.
pub fn bound(
    disk: &dyn Disk,
    remotes: &Path,
    network: &str,
    founded: u64,
    genesis: Option<&[u8; 32]>,
) -> Result<Option<String>, Phrase> {
    let named_so = dir_name(network)?;
    let unclaimed = founded_dir(disk, remotes, network, founded)?;
    let Some(genesis) = genesis else {
        return Ok(unclaimed);
    };
    let own = own_dir(network, genesis)?;
    for dir in [own, named_so.clone(), format!("{named_so}+{founded}")] {
        if owner(disk, remotes, &dir)? == Some(*genesis) {
            return Ok(Some(dir));
        }
    }
    let Some(dir) = unclaimed else {
        return Ok(None);
    };
    let claimed = owner(disk, remotes, &dir)?.is_some();
    Ok((!claimed).then_some(dir))
}

/// The key directory of a network being founded here at `founded`, before its genesis exists;
/// [`bind`] claims it once the network's first status names one.
pub async fn founding(
    disk: &dyn Disk,
    remotes: &Path,
    network: &str,
    founded: u64,
) -> Result<String, Phrase> {
    if let Some(dir) = founded_dir(disk, remotes, network, founded)? {
        return Ok(dir);
    }
    let dir = dir_name(network)?;
    let mark = remotes.join(&dir).join(FOUNDED);
    let claimed = claim(disk, &mark, founded.to_string()).await;
    claimed.map_err(|error| failed(&mark, error))?;
    Ok(founded_dir(disk, remotes, network, founded)?.unwrap_or(dir))
}

/// What a store that keeps keys by network, not by directory, names the network of `dir`:
/// `<name>+<founded>` for a directory named by an earlier build, `dir` itself for one that names
/// its chain.
pub fn chain(disk: &dyn Disk, remotes: &Path, dir: &str) -> Result<String, Phrase> {
    if dir.contains(['+', '#']) {
        return Ok(dir.to_owned());
    }
    let founded = founding_time(disk, remotes, dir)?.ok_or_else(|| {
        let mark = remotes.join(dir).join(FOUNDED);
        phrase(
            format!("{} is not there.", mark.display()),
            format!("{} 파일이 없습니다.", mark.display()),
        )
    })?;
    Ok(format!("{dir}+{founded}"))
}

fn failed(at: &Path, error: std::io::Error) -> Phrase {
    crate::words::failed_for(at.display(), &crate::words::why(&error))
}

fn founded_dir(
    disk: &dyn Disk,
    remotes: &Path,
    network: &str,
    founded: u64,
) -> Result<Option<String>, Phrase> {
    let name = dir_name(network)?;
    if let Some(first) = founding_time(disk, remotes, &name)? {
        return Ok(Some(match first == founded {
            true => name,
            false => format!("{name}+{founded}"),
        }));
    }
    let key = remotes.join(&name).join(KEY_FROM_BEFORE_MARKS);
    let held = disk.read(&key).map_err(|error| failed(&key, error))?;
    Ok(held.map(|_| name))
}

fn founding_time(disk: &dyn Disk, remotes: &Path, dir: &str) -> Result<Option<u64>, Phrase> {
    marked(disk, &remotes.join(dir).join(FOUNDED), |text| {
        text.parse().map_err(|error| format!("{error}"))
    })
}

fn owner(disk: &dyn Disk, remotes: &Path, dir: &str) -> Result<Option<[u8; 32]>, Phrase> {
    marked(disk, &remotes.join(dir).join(GENESIS), |text| {
        let genesis = crate::hex::hex_decode(text).map_err(|error| error.to_string())?;
        <[u8; 32]>::try_from(genesis).map_err(|_| text.to_owned())
    })
}

fn marked<T>(
    disk: &dyn Disk,
    mark: &Path,
    parse: impl FnOnce(&str) -> Result<T, String>,
) -> Result<Option<T>, Phrase> {
    let damaged = |why: Phrase| {
        let mark = mark.display();
        let (english, korean) = (why.of(Tongue::English), why.of(Tongue::Korean));
        phrase(
            format!(
                "This device can't tell which network the keys in this folder belong to: {mark} is damaged ({english})."
            ),
            format!(
                "이 폴더의 키가 어느 네트워크의 것인지 알 수 없습니다. {mark} 파일이 손상됐습니다({korean})."
            ),
        )
    };
    let Some(bytes) = disk
        .read(mark)
        .map_err(|error| damaged(words::why(&error)))?
    else {
        return Ok(None);
    };
    let text = std::str::from_utf8(&bytes).map_err(|error| damaged(words::own(error)))?;
    parse(text.trim())
        .map(Some)
        .map_err(|error| damaged(words::own(error)))
}

fn own_dir(network: &str, genesis: &[u8; 32]) -> Result<String, Phrase> {
    let name = dir_name(network)?;
    let salt = crate::hex::hex_encode(&genesis[..SALT_BYTES]);
    Ok(format!("{name}#{salt}"))
}

fn dir_name(network: &str) -> Result<String, Phrase> {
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
        return Err(phrase(
            "The node named no network.",
            "노드가 네트워크 이름을 알려 주지 않았습니다.",
        ));
    }
    Ok(name)
}

#[cfg(all(test, not(target_family = "wasm")))]
mod tests {
    use super::*;
    use crate::fs::{Bytes, Change, Native};
    use futures::executor::block_on;

    const A: [u8; 32] = [1; 32];
    const B: [u8; 32] = [2; 32];

    fn bind_at(remotes: &tempfile::TempDir, founded: u64, genesis: &[u8; 32]) -> String {
        block_on(bind(&Native, remotes.path(), "home", founded, genesis)).unwrap()
    }

    fn earlier(remotes: &tempfile::TempDir, dir: &str, founded: u64) {
        let dir = remotes.path().join(dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(FOUNDED), founded.to_string()).unwrap();
    }

    #[test]
    fn two_networks_of_one_name_and_time_keep_two_directories() {
        let remotes = tempfile::tempdir().unwrap();
        let (a, b) = (bind_at(&remotes, 100, &A), bind_at(&remotes, 100, &B));
        assert_eq!((a.as_str(), b.as_str()), ("home#01010101", "home#02020202"));
        assert_eq!(bind_at(&remotes, 100, &A), a);
        assert_eq!(bind_at(&remotes, 100, &B), b);
    }

    #[test]
    fn an_earlier_directory_goes_to_the_first_chain_of_its_time_and_to_no_other() {
        let remotes = tempfile::tempdir().unwrap();
        earlier(&remotes, "home", 100);
        assert_eq!(bind_at(&remotes, 100, &A), "home");
        assert_eq!(bind_at(&remotes, 100, &B), "home#02020202");
        assert_eq!(bind_at(&remotes, 200, &[3; 32]), "home+200");
        assert_eq!(bind_at(&remotes, 200, &[4; 32]), "home#04040404");
        assert_eq!(bind_at(&remotes, 100, &A), "home");
        assert_eq!(bind_at(&remotes, 200, &[3; 32]), "home+200");
    }

    /// A disk on which another instance claims `home` for [`A`] just before this one's claim lands.
    struct Claimed<'a>(&'a tempfile::TempDir);

    impl Disk for Claimed<'_> {
        fn read(&self, path: &Path) -> std::io::Result<Bytes> {
            Native.read(path)
        }

        fn latest(&self, path: &Path) -> Answer<Bytes> {
            Native.latest(path)
        }

        fn change(&self, path: &Path, private: bool, change: Change) -> Answer<bool> {
            let mark = self.0.path().join("home").join(GENESIS);
            if path == mark {
                std::fs::write(mark, crate::hex::hex_encode(&A)).unwrap();
            }
            Native.change(path, private, change)
        }

        fn append(&self, path: &Path, bytes: Vec<u8>) -> Answer<bool> {
            Native.append(path, bytes)
        }

        fn hold(&self, path: &Path) -> Answer<Box<dyn Send>> {
            Native.hold(path)
        }
    }

    #[test]
    fn a_directory_another_instance_claims_first_stays_its_own() {
        let remotes = tempfile::tempdir().unwrap();
        earlier(&remotes, "home", 100);
        let claimed = Claimed(&remotes);
        let second = block_on(bind(&claimed, remotes.path(), "home", 100, &B)).unwrap();
        assert_eq!(second, "home#02020202");
        assert_eq!(bind_at(&remotes, 100, &A), "home");
    }

    #[test]
    fn a_claimed_directory_outlives_the_one_that_told_the_names_apart() {
        let remotes = tempfile::tempdir().unwrap();
        earlier(&remotes, "home", 100);
        assert_eq!(bind_at(&remotes, 200, &B), "home+200");
        std::fs::remove_dir_all(remotes.path().join("home")).unwrap();
        assert_eq!(bind_at(&remotes, 200, &B), "home+200");
    }

    #[test]
    fn a_founding_keeps_the_directory_its_network_is_bound_to_once_it_has_a_genesis() {
        let remotes = tempfile::tempdir().unwrap();
        let founded = |time| block_on(founding(&Native, remotes.path(), "home", time)).unwrap();
        let held = |time| bound(&Native, remotes.path(), "home", time, None).unwrap();
        assert_eq!(held(100), None);
        assert_eq!(founded(100), "home");
        assert_eq!(founded(200), "home+200");
        assert_eq!(held(100).as_deref(), Some("home"));
        assert_eq!(bind_at(&remotes, 100, &A), "home");
        assert_eq!(bind_at(&remotes, 200, &B), "home+200");
    }

    #[test]
    fn a_directory_reads_as_bound_without_binding_one() {
        let remotes = tempfile::tempdir().unwrap();
        let read = |genesis| bound(&Native, remotes.path(), "home", 100, Some(genesis)).unwrap();
        assert_eq!(read(&A), None);
        assert_eq!(std::fs::read_dir(remotes.path()).unwrap().count(), 0);
        bind_at(&remotes, 100, &A);
        assert_eq!(read(&A).as_deref(), Some("home#01010101"));
        assert_eq!(read(&B), None);
    }

    #[test]
    fn a_name_that_names_no_directory_is_refused() {
        let remotes = tempfile::tempdir().unwrap();
        for name in ["", ".."] {
            assert!(block_on(bind(&Native, remotes.path(), name, 1, &A)).is_err());
        }
    }

    #[test]
    fn a_store_kept_by_network_finds_earlier_directories_under_their_old_name() {
        let remotes = tempfile::tempdir().unwrap();
        earlier(&remotes, "home", 100);
        let named = |dir: &str| chain(&Native, remotes.path(), dir).unwrap();
        assert_eq!(named(&bind_at(&remotes, 100, &A)), "home+100");
        assert_eq!(named(&bind_at(&remotes, 200, &B)), "home+200");
        assert_eq!(named(&bind_at(&remotes, 100, &[3; 32])), "home#03030303");
        assert!(chain(&Native, remotes.path(), "unbound").is_err());
    }

    #[test]
    fn a_damaged_mark_is_never_claimed() {
        let remotes = tempfile::tempdir().unwrap();
        for (file, damaged) in [(FOUNDED, ""), (FOUNDED, "10O"), (GENESIS, "0101")] {
            earlier(&remotes, "home", 100);
            let mark = remotes.path().join("home").join(file);
            std::fs::write(&mark, damaged).unwrap();
            let refused = block_on(bind(&Native, remotes.path(), "home", 100, &A)).unwrap_err();
            let refused = refused.of(ducktape_locale::Tongue::English);
            assert!(refused.contains(file), "{refused}");
            assert_eq!(std::fs::read_to_string(&mark).unwrap(), damaged);
        }
    }

    #[test]
    fn a_key_from_before_the_marks_goes_to_the_first_chain_that_connects() {
        let remotes = tempfile::tempdir().unwrap();
        let key = remotes.path().join("home").join(KEY_FROM_BEFORE_MARKS);
        std::fs::create_dir_all(key.parent().unwrap()).unwrap();
        std::fs::write(&key, "sealed").unwrap();
        assert_eq!(bind_at(&remotes, 7, &A), "home");
        assert_eq!(bind_at(&remotes, 8, &B), "home#02020202");
    }
}
