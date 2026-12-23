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
    super::kernel::in_turn(&name, move || async move {
        let left = state.clone();
        let _ = crate::disk::change(&path, move |_| Ok(Some(left.clone()))).await;
        let mut writing = lock(writing());
        let still_this_state = writing.get(&path) == Some(&state);
        if still_this_state {
            writing.remove(&path);
        }
    });
}

/// A left state the next instance starts from: it stays kept until that instance took it up.
pub(super) struct Left {
    path: PathBuf,
    pub(super) state: Vec<u8>,
}

impl Left {
    /// The seat holds an instance started from this state: it is forgotten, unless a newer one was left meanwhile.
    pub(super) fn taken_up(self) {
        let Self { path, state } = self;
        let mut writing = lock(writing());
        if writing.get(&path) == Some(&state) {
            writing.remove(&path);
        }
        drop(writing);
        let name = path.to_string_lossy().into_owned();
        super::kernel::in_turn(&name, move || async move {
            let newer = move |kept: Option<&[u8]>| {
                Ok(kept.filter(|kept| *kept != state).map(<[u8]>::to_vec))
            };
            let _ = crate::disk::change(&path, newer).await;
        });
    }
}

pub(super) fn found(
    connection: &Connection,
    program: &'static str,
    instance: u64,
    props: &Option<Vec<u8>>,
) -> Option<Left> {
    let waiting = connection
        .on
        .get()
        .and_then(|network| super::route_waiting(&network, program, instance));
    let path = located(connection, program, &waiting.unwrap_or_default(), props)?;
    let being_written = lock(writing()).get(&path).cloned();
    let state =
        being_written.or_else(|| crate::contract::os().disk().read(&path).ok().flatten())?;
    Some(Left { path, state })
}
