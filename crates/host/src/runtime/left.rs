//! A pane's view state past its instance: the snapshot its view handed over as the pane left,
//! kept beside its program's store and taken up by the next instance seated on the same route,
//! while the shell keeps view snapshots on disk (`Limits::snapshot_to_disk`).
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

use sha2::{Digest, Sha256};

use super::{Connection, lock};

type Writing = Mutex<HashMap<PathBuf, Vec<u8>>>;

fn writing() -> &'static Writing {
    static WRITING: OnceLock<Writing> = OnceLock::new();
    WRITING.get_or_init(Mutex::default)
}

pub(super) fn located(
    connection: &Connection,
    program: &str,
    route: &str,
    props: &Option<Vec<u8>>,
) -> Option<PathBuf> {
    let kept_on_disk = crate::contract::os().limits().snapshot_to_disk;
    let folder =
        super::store::left_beside(&connection.chain, program, props).filter(|_| kept_on_disk)?;
    let route = Sha256::digest(route.as_bytes());
    Some(folder.join(noded_client::hex::hex_encode(route.as_slice())))
}

pub(super) fn keep(path: PathBuf, state: Vec<u8>) {
    lock(writing()).insert(path.clone(), state.clone());
    let name = path.to_string_lossy().into_owned();
    super::kernel::in_order(&name, move || {
        let written = crate::contract::os().disk().write(&path, &state, false);
        if let Err(error) = written {
            tracing::warn!(target: "ducktape::app", path = %path.display(), %error, "a pane's view state was not kept");
        }
        let mut writing = lock(writing());
        let still_this_state = writing.get(&path) == Some(&state);
        if still_this_state {
            writing.remove(&path);
        }
    });
}

pub(super) fn take(
    connection: &Connection,
    program: &'static str,
    instance: u64,
    props: &Option<Vec<u8>>,
) -> Option<Vec<u8>> {
    let waiting = connection
        .on
        .get()
        .and_then(|network| super::route_waiting(&network, program, instance));
    let path = located(connection, program, &waiting.unwrap_or_default(), props)?;
    let kept = lock(writing())
        .remove(&path)
        .or_else(|| std::fs::read(&path).ok());
    let name = path.to_string_lossy().into_owned();
    super::kernel::in_order(&name, move || {
        let _ = std::fs::remove_file(&path);
    });
    kept
}
