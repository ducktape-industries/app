//! The data an earlier release kept for the networks it opened separately, moved once into the one
//! data folder, and the networks it and `apart.json` named opened again. A file the folder holds
//! too is never replaced: what of a profile did not wholly move stays, under `profiles-kept`.
use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fs::{File, TryLockError};
use std::path::{Path, PathBuf};

const TARGET: &str = "ducktape::app";
const APART: &str = "apart.json";
const LOCK: &str = "lock";
const PREFS: &str = "prefs.json";
const STORE: &str = "store";
const KEPT: &str = "profiles-kept";
const LEFT: [&str; 6] = [
    LOCK,
    APART,
    "windows.json",
    "sockets",
    "app.log",
    "app.previous.log",
];

type StoreMap = BTreeMap<String, Vec<u8>>;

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

/// Where in a profile folder an entry sits, which says how a file there is taken in.
#[derive(Clone, Copy, PartialEq)]
enum Place {
    /// The profile folder itself.
    Top,
    /// Under the views' `store`.
    Store,
    /// Anywhere else.
    Other,
}

/// How a profile's file the one folder holds too is taken in.
#[derive(Clone, Copy)]
enum Fold {
    /// Whole: the profile's copy goes only when the folder's is the same.
    Whole,
    /// A JSON value: the object keys the folder's lacks are added, at every depth.
    Json,
    /// A view's store map: the entries the folder's lacks are added.
    Store,
}

/// The folder's copy of a file both hold, with what the profile's adds to it.
struct Folded {
    bytes: Option<Vec<u8>>,
    whole: bool,
}

impl Place {
    fn within(self, name: &OsStr) -> Place {
        match (self, name == STORE) {
            (Place::Top, true) | (Place::Store, _) => Place::Store,
            _ => Place::Other,
        }
    }

    fn fold(self, name: &OsStr) -> Fold {
        let borsh = Path::new(name)
            .extension()
            .is_some_and(|extension| extension == "borsh");
        match (self, name == PREFS, borsh) {
            (Place::Top, true, _) => Fold::Json,
            (Place::Store, _, true) => Fold::Store,
            _ => Fold::Whole,
        }
    }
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
    let node = networks_taken(&config.join(PREFS));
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

fn networks_taken(prefs: &Path) -> Option<String> {
    let mut kept = read_json(prefs)?;
    let networks = ducktape_host::backend::networks_in(&kept);
    let recent = ducktape_host::backend::recent_of(&networks);
    let node = recent.first().map(|endpoint| endpoint.url.clone());
    let added = ducktape_host::backend::add_networks(networks).into_future();
    if futures::executor::block_on(added).is_err() {
        return node;
    }
    ducktape_host::backend::without_networks(&mut kept);
    let written = serde_json::to_vec_pretty(&kept)
        .map_err(std::io::Error::other)
        .and_then(|bytes| noded_client::fs::atomic_write(prefs, &bytes, false));
    if let Err(error) = written {
        unmoved(prefs, &error);
    }
    node
}

fn move_in(dir: &Path, install: Option<&Path>) {
    let Some(install) = install else {
        if let Err(error) = std::fs::remove_dir_all(dir) {
            tracing::warn!(target: TARGET, event = "profile_unremoved", path = %dir.display(), %error, "a profile's cache stays");
        }
        return;
    };
    take(dir, install, Place::Top);
    let emptied = match std::fs::remove_dir(dir) {
        Ok(()) => true,
        Err(error) => error.kind() == std::io::ErrorKind::NotFound,
    };
    if emptied {
        return;
    }
    let kept = install.join(KEPT).join(dir.file_name().unwrap_or_default());
    let set_aside =
        std::fs::create_dir_all(install.join(KEPT)).and_then(|()| std::fs::rename(dir, &kept));
    match set_aside {
        Ok(()) => {
            tracing::info!(target: TARGET, event = "profile_kept", path = %kept.display(), "what of a profile did not move stays here");
        }
        Err(error) => {
            tracing::warn!(target: TARGET, event = "profile_unremoved", path = %dir.display(), %error, "a profile's folder stays");
        }
    }
}

fn take(from: &Path, into: &Path, place: Place) {
    let entries = match std::fs::read_dir(from) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return,
        Err(error) => return unmoved(from, &error),
    };
    for entry in entries {
        let entry = match entry {
            Ok(entry) => entry,
            Err(error) => {
                unmoved(from, &error);
                continue;
            }
        };
        let name = entry.file_name();
        let left = (place == Place::Top) & LEFT.iter().any(|left| name == *left);
        if left {
            continue;
        }
        let (from, into) = (entry.path(), into.join(&name));
        match entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            true => take_dir(&from, &into, place.within(&name)),
            false => take_file(&from, &into, place.fold(&name)),
        }
    }
}

fn take_dir(from: &Path, into: &Path, place: Place) {
    if let Err(error) = std::fs::create_dir_all(into) {
        return unmoved(from, &error);
    }
    take(from, into, place);
    let _ = std::fs::remove_dir(from);
}

fn take_file(from: &Path, into: &Path, fold: Fold) {
    let taken = match std::fs::symlink_metadata(into) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            std::fs::rename(from, into).map(|()| true)
        }
        Err(error) => Err(error),
        Ok(_) => fold_in(from, into, fold),
    };
    match taken {
        Ok(true) => {}
        Ok(false) => {
            tracing::info!(target: TARGET, event = "profile_file_kept", path = %from.display(), "a profile's file stays: the one data folder holds another");
        }
        Err(error) => unmoved(from, &error),
    }
}

fn fold_in(from: &Path, into: &Path, fold: Fold) -> std::io::Result<bool> {
    let (theirs, ours) = (std::fs::read(from)?, std::fs::read(into)?);
    let folded = match fold {
        Fold::Whole => None,
        Fold::Json => json_folded(&ours, &theirs),
        Fold::Store => store_folded(&ours, &theirs),
    };
    let whole = match folded {
        None => ours == theirs,
        Some(Folded {
            bytes: Some(bytes),
            whole,
        }) => {
            noded_client::fs::atomic_write(into, &bytes, false)?;
            whole
        }
        Some(Folded { bytes: None, whole }) => whole,
    };
    if whole {
        std::fs::remove_file(from)?;
    }
    Ok(whole)
}

fn json_folded(ours: &[u8], theirs: &[u8]) -> Option<Folded> {
    let mut folded: serde_json::Value = serde_json::from_slice(ours).ok()?;
    let theirs = serde_json::from_slice(theirs).ok()?;
    let before = folded.clone();
    let whole = json_fill(&mut folded, theirs);
    let bytes = match folded == before {
        true => None,
        false => Some(serde_json::to_vec_pretty(&folded).ok()?),
    };
    Some(Folded { bytes, whole })
}

fn json_fill(ours: &mut serde_json::Value, theirs: serde_json::Value) -> bool {
    use serde_json::{Value, map::Entry};
    match (ours, theirs) {
        (Value::Object(ours), Value::Object(theirs)) => {
            let mut whole = true;
            for (key, value) in theirs {
                match ours.entry(key) {
                    Entry::Vacant(vacant) => {
                        vacant.insert(value);
                    }
                    Entry::Occupied(mut held) => whole &= json_fill(held.get_mut(), value),
                }
            }
            whole
        }
        (ours, theirs) => *ours == theirs,
    }
}

fn store_folded(ours: &[u8], theirs: &[u8]) -> Option<Folded> {
    use std::collections::btree_map::Entry;
    let mut folded: StoreMap = borsh::from_slice(ours).ok()?;
    let theirs: StoreMap = borsh::from_slice(theirs).ok()?;
    let before = folded.clone();
    let mut whole = true;
    for (key, value) in theirs {
        match folded.entry(key) {
            Entry::Vacant(vacant) => {
                vacant.insert(value);
            }
            Entry::Occupied(held) => whole &= *held.get() == value,
        }
    }
    let bytes = match folded == before {
        true => None,
        false => Some(borsh::to_vec(&folded).ok()?),
    };
    Some(Folded { bytes, whole })
}

fn unmoved(path: &Path, error: &std::io::Error) {
    tracing::warn!(target: TARGET, event = "profile_file_unmoved", path = %path.display(), %error, "a profile's file stays where it is");
}

fn read_json(path: &Path) -> Option<serde_json::Value> {
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folders {
        _root: tempfile::TempDir,
        install: PathBuf,
        profile: PathBuf,
        kept: PathBuf,
    }

    fn folders() -> Folders {
        let root = tempfile::tempdir().unwrap();
        let install = root.path().to_path_buf();
        Folders {
            profile: install.join("profiles/other"),
            kept: install.join(KEPT).join("other"),
            install,
            _root: root,
        }
    }

    fn put(path: &Path, bytes: impl AsRef<[u8]>) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }

    fn read(path: &Path) -> String {
        std::fs::read_to_string(path).unwrap()
    }

    fn json(path: &Path) -> serde_json::Value {
        serde_json::from_str(&read(path)).unwrap()
    }

    fn map(entries: &[(&str, &str)]) -> Vec<u8> {
        let map: StoreMap = (entries.iter())
            .map(|(key, value)| (key.to_string(), value.as_bytes().to_vec()))
            .collect();
        borsh::to_vec(&map).unwrap()
    }

    fn stored(path: &Path) -> StoreMap {
        borsh::from_slice(&std::fs::read(path).unwrap()).unwrap()
    }

    fn newer(path: &Path) {
        let later = std::time::SystemTime::now() + std::time::Duration::from_secs(60);
        let file = File::options().write(true).open(path).unwrap();
        file.set_modified(later).unwrap();
    }

    #[test]
    fn a_profile_whose_files_all_moved_in_leaves_no_folder() {
        let at = folders();
        let sidebar = "store/one_2300000001/aa/sidebar.borsh";
        put(&at.profile.join("notifications/only.json"), "profile");
        put(&at.profile.join(sidebar), map(&[("rows", "1")]));
        put(&at.profile.join("notifications/same.json"), "same");
        put(&at.install.join("notifications/same.json"), "same");
        move_in(&at.profile, Some(&at.install));
        assert_eq!(read(&at.install.join("notifications/only.json")), "profile");
        assert_eq!(read(&at.install.join("notifications/same.json")), "same");
        assert_eq!(
            stored(&at.install.join(sidebar)),
            StoreMap::from([("rows".into(), b"1".to_vec())])
        );
        assert!(!at.profile.exists(), "an emptied profile folder stays");
        assert!(!at.kept.exists(), "nothing was left to keep");
    }

    #[test]
    fn a_file_the_folder_holds_too_stays_and_the_profiles_copy_is_kept() {
        let at = folders();
        put(&at.install.join("notifications/differs.json"), "default");
        put(&at.profile.join("notifications/differs.json"), "profile");
        newer(&at.profile.join("notifications/differs.json"));
        put(&at.profile.join("notifications/only.json"), "profile");
        std::fs::create_dir_all(at.install.join("held.json")).unwrap();
        put(&at.profile.join("held.json"), "profile");
        move_in(&at.profile, Some(&at.install));
        assert_eq!(
            read(&at.install.join("notifications/differs.json")),
            "default"
        );
        assert_eq!(read(&at.install.join("notifications/only.json")), "profile");
        assert_eq!(read(&at.kept.join("notifications/differs.json")), "profile");
        assert_eq!(read(&at.kept.join("held.json")), "profile");
        assert!(!at.kept.join("notifications/only.json").exists());
        assert!(!at.profile.exists(), "the kept folder left its profile");
    }

    #[test]
    fn the_copys_own_files_never_move_in_and_stay_kept() {
        let at = folders();
        put(&at.install.join("windows.json"), "default");
        for own in [LOCK, APART, "windows.json", "app.log", "sockets/one"] {
            put(&at.profile.join(own), "profile");
        }
        move_in(&at.profile, Some(&at.install));
        assert_eq!(read(&at.install.join("windows.json")), "default");
        assert!(!at.install.join(APART).exists());
        assert!(!at.install.join("app.log").exists());
        for own in [LOCK, APART, "windows.json", "app.log", "sockets/one"] {
            assert_eq!(read(&at.kept.join(own)), "profile", "{own} was not kept");
        }
    }

    #[test]
    fn prefs_take_the_keys_the_folder_lacks_at_every_depth() {
        let at = folders();
        let (ours, theirs) = (at.install.join(PREFS), at.profile.join(PREFS));
        put(
            &ours,
            r#"{"appearance":"dark","memory":{"one":"a"},"spotlight_recent":["chat"]}"#,
        );
        put(
            &theirs,
            r#"{"appearance":"light","sidebar_width":320,"open_groups":["dm"],"memory":{"two":"b"}}"#,
        );
        move_in(&at.profile, Some(&at.install));
        assert_eq!(
            json(&ours),
            serde_json::json!({
                "appearance": "dark",
                "sidebar_width": 320,
                "open_groups": ["dm"],
                "memory": {"one": "a", "two": "b"},
                "spotlight_recent": ["chat"],
            })
        );
        assert_eq!(json(&at.kept.join(PREFS))["appearance"], "light");

        put(&theirs, r#"{"sidebar_width":320,"memory":{"one":"a"}}"#);
        assert!(fold_in(&theirs, &ours, Fold::Json).unwrap());
        assert!(!theirs.exists(), "prefs wholly in the folder's stayed");
    }

    #[test]
    fn a_profiles_networks_join_this_devices_records_and_its_prefs_bring_none_back() {
        let at = folders();
        let theirs = at.profile.join(PREFS);
        let genesis = "01".repeat(32);
        let kept = serde_json::json!({
            "appearance": "light",
            "endpoints": [{ "url": "https://one", "network": "home", "genesis": genesis }],
            "notify_views": { "chat": "Allow" },
        });
        put(&theirs, kept.to_string());
        assert_eq!(networks_taken(&theirs).as_deref(), Some("https://one"));
        assert_eq!(json(&theirs), serde_json::json!({ "appearance": "light" }));
        let networks = crate::backend::networks();
        assert_eq!(networks.len(), 1);
        assert_eq!(networks[0].genesis, Some([1; 32]));
        assert_eq!(networks[0].notices["chat"], "Allow");
    }

    #[test]
    fn a_store_map_takes_the_entries_the_folder_lacks() {
        let root = tempfile::tempdir().unwrap();
        let (ours, theirs) = (root.path().join("ours"), root.path().join("theirs"));
        put(&ours, map(&[("rows", "1")]));
        put(&theirs, map(&[("rows", "1"), ("starred", "2")]));
        assert!(fold_in(&theirs, &ours, Fold::Store).unwrap());
        assert!(!theirs.exists());
        put(&theirs, map(&[("rows", "9"), ("open", "3")]));
        assert!(!fold_in(&theirs, &ours, Fold::Store).unwrap());
        assert!(theirs.exists(), "a store whose entry differs went");
        assert_eq!(
            stored(&ours),
            StoreMap::from([
                ("open".into(), b"3".to_vec()),
                ("rows".into(), b"1".to_vec()),
                ("starred".into(), b"2".to_vec()),
            ])
        );
    }

    #[test]
    fn a_store_file_that_is_no_map_is_kept_whole() {
        let at = folders();
        let path = "store/one_2300000001/aa/sidebar.borsh";
        put(&at.install.join(path), "not borsh");
        put(&at.profile.join(path), map(&[("rows", "1")]));
        move_in(&at.profile, Some(&at.install));
        assert_eq!(read(&at.install.join(path)), "not borsh");
        assert_eq!(
            stored(&at.kept.join(path)),
            StoreMap::from([("rows".into(), b"1".to_vec())])
        );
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
