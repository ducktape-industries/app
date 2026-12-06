//! The data an earlier release kept for the networks it opened separately, moved once into the one
//! data folder: each profile's files, the newer kept where both hold one, and the networks it and
//! `apart.json` named opened again. A profile whose copy still runs is that copy's until it quits.
use std::fs::{File, TryLockError};
use std::path::{Path, PathBuf};

const TARGET: &str = "ducktape::app";
const APART: &str = "apart.json";
const LOCK: &str = "lock";
const LEFT: [&str; 7] = [
    LOCK,
    APART,
    "prefs.json",
    "windows.json",
    "sockets",
    "app.log",
    "app.previous.log",
];

/// What the app takes up from the move.
#[derive(Debug, PartialEq)]
pub(crate) enum Moved {
    /// The profile's copy still runs: its network is reached at `socket` until it quits.
    Held {
        profile: String,
        socket: Option<PathBuf>,
    },
    /// The profile's copy is gone and its data moved in.
    Freed { profile: String, open: Option<Open> },
    /// A network `apart.json` named.
    Open(Open),
}

/// A network whose windows open again, on its node, with the windows a copy kept for it.
#[derive(Debug, PartialEq)]
pub(crate) struct Open {
    pub(crate) chain: String,
    pub(crate) node: Option<String>,
    pub(crate) windows: Option<serde_json::Value>,
}

/// Every profile and `apart.json`, as they stand now: a profile whose copy runs is said held, and
/// said to `later` moved once that copy lets its lock go.
pub(crate) fn start(later: impl Fn(Moved) + Clone + Send + 'static) -> Vec<Moved> {
    let mut now = Vec::new();
    if let Ok(config) = crate::backend::config_dir() {
        now.extend(apart(&config.join(APART)).into_iter().map(Moved::Open));
    }
    for profile in crate::backend::profile_names() {
        let Ok(dirs) = crate::backend::profile_dirs(&profile) else {
            continue;
        };
        let opened = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(dirs[0].join(LOCK));
        let lock = match opened {
            Ok(lock) => lock,
            Err(error) => {
                tracing::warn!(target: TARGET, event = "profile_unmoved", %profile, %error, "a profile's lock did not open: its data stays where it is");
                continue;
            }
        };
        match lock.try_lock() {
            Ok(()) => now.push(freed(&profile, &dirs)),
            Err(TryLockError::WouldBlock) => {
                let socket = crate::profile::socket_of_profile(&dirs[0]);
                now.push(Moved::Held {
                    profile: profile.clone(),
                    socket,
                });
                let told = later.clone();
                let waited = std::thread::Builder::new()
                    .name("profile-wait".into())
                    .spawn(move || match lock.lock() {
                        Ok(()) => told(freed(&profile, &dirs)),
                        Err(error) => {
                            tracing::warn!(target: TARGET, event = "profile_unmoved", %profile, %error, "a profile's copy was not waited for: its data stays where it is");
                        }
                    });
                if let Err(error) = waited {
                    tracing::warn!(target: TARGET, event = "profile_unmoved", %error, "a profile's copy was not waited for: its data stays where it is");
                }
            }
            Err(TryLockError::Error(error)) => {
                tracing::warn!(target: TARGET, event = "profile_unmoved", %profile, %error, "a profile's lock did not lock: its data stays where it is");
            }
        }
    }
    now
}

fn apart(path: &Path) -> Vec<Open> {
    let Some(kept) = read_json(path) else {
        return Vec::new();
    };
    let opens = (kept.as_object().into_iter().flatten()).map(|(chain, reopen)| Open {
        chain: chain.clone(),
        node: reopen["node"].as_str().map(str::to_owned),
        windows: None,
    });
    let opens = opens.collect();
    if let Err(error) = std::fs::remove_file(path) {
        tracing::warn!(target: TARGET, event = "apart_unremoved", %error, "apart.json stays");
    }
    opens
}

fn freed(profile: &str, dirs: &[PathBuf]) -> Moved {
    let config = &dirs[0];
    let recent = read_json(&config.join("prefs.json"))
        .map(|prefs| ducktape_host::backend::endpoints_in(&prefs))
        .unwrap_or_default();
    let node = recent.first().map(|endpoint| endpoint.url.clone());
    ducktape_host::backend::add_endpoints(recent);
    let windows = read_json(&config.join("windows.json"));
    let records = windows.as_ref().and_then(serde_json::Value::as_object);
    let open = (records.into_iter().flatten())
        .find(|(chain, _)| crate::profile::of_chain(chain).is_ok_and(|named| named == profile))
        .map(|(chain, record)| Open {
            chain: chain.clone(),
            node,
            windows: Some(record.clone()),
        });
    let cache = crate::backend::cache_dir().ok();
    for dir in dirs {
        let install = dir.parent().and_then(Path::parent);
        let cached = cache.as_deref() == install;
        move_in(dir, install.filter(|_| !cached));
    }
    tracing::info!(target: TARGET, event = "profile_moved", %profile, "a profile's data moved into the one data folder");
    Moved::Freed {
        profile: profile.to_owned(),
        open,
    }
}

fn move_in(dir: &Path, install: Option<&Path>) {
    let stays = install.is_some_and(|install| !move_newer(dir, install, true));
    if stays {
        tracing::warn!(target: TARGET, event = "profile_unremoved", path = %dir.display(), "a profile's folder stays: a file in it did not move");
        return;
    }
    if let Err(error) = std::fs::remove_dir_all(dir) {
        tracing::warn!(target: TARGET, event = "profile_unremoved", path = %dir.display(), %error, "a profile's folder stays");
    }
}

fn move_newer(from: &Path, into: &Path, top: bool) -> bool {
    let entries = match std::fs::read_dir(from) {
        Ok(entries) => entries,
        Err(error) => return error.kind() == std::io::ErrorKind::NotFound,
    };
    let mut moved = true;
    for entry in entries {
        let Ok(entry) = entry else {
            moved = false;
            continue;
        };
        let name = entry.file_name();
        if top & LEFT.iter().any(|left| name == *left) {
            continue;
        }
        let (from, into) = (entry.path(), into.join(&name));
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            moved &= match std::fs::create_dir_all(&into) {
                Ok(()) => move_newer(&from, &into, false),
                Err(error) => {
                    tracing::warn!(target: TARGET, event = "profile_file_unmoved", path = %from.display(), %error, "a profile's folder stays");
                    false
                }
            };
            continue;
        }
        if !newer(&from, &into) {
            continue;
        }
        if let Err(error) = std::fs::rename(&from, &into) {
            tracing::warn!(target: TARGET, event = "profile_file_unmoved", path = %from.display(), %error, "a profile's file stays");
            moved = false;
        }
    }
    moved
}

fn newer(from: &Path, into: &Path) -> bool {
    let modified = |path: &Path| {
        std::fs::metadata(path)
            .and_then(|meta| meta.modified())
            .ok()
    };
    match (modified(from), modified(into)) {
        (_, None) => true,
        (Some(from), Some(into)) => from > into,
        (None, Some(_)) => false,
    }
}

fn read_json(path: &Path) -> Option<serde_json::Value> {
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_profiles_files_move_in_the_newer_kept_and_its_own_files_stay_behind() {
        let root = tempfile::tempdir().unwrap();
        let (from, into) = (root.path().join("profile"), root.path().join("default"));
        std::fs::create_dir_all(from.join("notifications")).unwrap();
        std::fs::create_dir_all(into.join("notifications")).unwrap();
        std::fs::write(into.join("notifications/older.json"), "default").unwrap();
        std::fs::write(into.join("notifications/newer.json"), "default").unwrap();
        std::fs::write(from.join("notifications/only.json"), "profile").unwrap();
        std::fs::write(from.join("notifications/older.json"), "profile").unwrap();
        std::fs::write(from.join("prefs.json"), "profile").unwrap();
        let earlier = std::time::SystemTime::now() - std::time::Duration::from_secs(60);
        File::options()
            .write(true)
            .open(from.join("notifications/older.json"))
            .unwrap()
            .set_modified(earlier + std::time::Duration::from_secs(120))
            .unwrap();
        std::fs::write(from.join("notifications/newer.json"), "profile").unwrap();
        File::options()
            .write(true)
            .open(from.join("notifications/newer.json"))
            .unwrap()
            .set_modified(earlier)
            .unwrap();
        assert!(move_newer(&from, &into, true), "every file moved");
        let read = |name: &str| std::fs::read_to_string(into.join(name)).unwrap();
        assert_eq!(read("notifications/only.json"), "profile");
        assert_eq!(read("notifications/older.json"), "profile");
        assert_eq!(read("notifications/newer.json"), "default");
        assert!(!into.join("prefs.json").exists());
    }

    #[test]
    fn a_profile_folder_stays_until_every_file_in_it_moved() {
        let root = tempfile::tempdir().unwrap();
        let (from, into) = (root.path().join("profile"), root.path().join("default"));
        std::fs::create_dir_all(into.join("held.json")).unwrap();
        std::fs::create_dir_all(&from).unwrap();
        std::fs::write(from.join("held.json"), "profile").unwrap();
        std::fs::write(from.join("moves.json"), "profile").unwrap();
        let later = std::time::SystemTime::now() + std::time::Duration::from_secs(60);
        File::options()
            .write(true)
            .open(from.join("held.json"))
            .unwrap()
            .set_modified(later)
            .unwrap();
        move_in(&from, Some(&into));
        let read = |path: PathBuf| std::fs::read_to_string(path).unwrap();
        assert_eq!(
            read(from.join("held.json")),
            "profile",
            "a file that did not move was removed"
        );
        assert_eq!(read(into.join("moves.json")), "profile");

        std::fs::remove_dir(into.join("held.json")).unwrap();
        move_in(&from, Some(&into));
        assert_eq!(read(into.join("held.json")), "profile");
        assert!(!from.exists(), "a folder whose files all moved stays");
    }

    #[test]
    fn apart_json_names_each_network_with_its_node_and_goes() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join(APART);
        std::fs::write(&path, r#"{"one#00000001":{"node":"https://one"}}"#).unwrap();
        let opens = apart(&path);
        assert_eq!(
            opens,
            [Open {
                chain: "one#00000001".into(),
                node: Some("https://one".into()),
                windows: None,
            }]
        );
        assert!(!path.exists());
        assert!(apart(&path).is_empty());
    }
}
