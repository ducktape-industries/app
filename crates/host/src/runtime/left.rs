//! A pane's view state past its instance: the snapshot its view handed over, kept beside its program's store for the
//! next pane opened on the same route. What a pane that closed left lasts as long as the app runs, or, where its view
//! keeps what a person wrote nowhere else, until a pane starts from it, as what stands open as the app goes (`former`).
//! From the moment it is asked for, whoever opens on that route waits for it. A closed pane's view may go on, so what it
//! leaves goes by when its pane closed, never by when the view was done ([`Close`]).
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use sha2::{Digest, Sha256};
use tokio::sync::watch;

use super::{Connection, Props, lock};

mod former;
#[cfg(test)]
mod tests;
#[cfg(test)]
pub(crate) use tests::{a_key_every_test_shares, a_pane_left, an_older_build_left, waits_sealed};

pub(super) const THIS_RUN: &str = "run";
const IN_TURN: &str = "left";
const KEEPS_ITS_OWN_WORDS: u32 = 95;

type States = Mutex<HashMap<PathBuf, State>>;

/// Who a state is left for.
pub(super) enum LeftFor {
    NextPane(Close, Coming),
    NextStart(PathBuf),
}

/// The close of a pane at its path. What it leaves there counts until another pane closes there, or one starts from what
/// this one left: a view that went on longer brings back neither older words nor ones another pane has.
#[derive(Clone)]
pub(super) struct Close {
    path: PathBuf,
    leave: Arc<Leave>,
}

impl Close {
    pub(super) fn of_a_pane(path: PathBuf, wire: &str) -> Self {
        Self::now(path, super::view::level(wire) < KEEPS_ITS_OWN_WORDS)
    }

    fn now(path: PathBuf, outlives_this_run: bool) -> Self {
        let leave = Arc::new(Leave { outlives_this_run });
        lock(closes()).insert(path.clone(), leave.clone());
        Self { path, leave }
    }

    /// Whether the state is the only copy of what a person wrote there.
    pub(super) fn leaves_the_only_words(&self) -> bool {
        self.leave.outlives_this_run
    }

    fn counts(&self) -> bool {
        let last = lock(closes()).get(&self.path).cloned();
        last.is_some_and(|last| Arc::ptr_eq(&last, &self.leave))
    }

    /// Where its state goes, which is asked for now: nowhere once this close counts no more.
    pub(super) fn leaves(&self) -> Option<LeftFor> {
        let counts = self.counts();
        counts.then(|| LeftFor::NextPane(self.clone(), Coming::to(self.path.clone())))
    }
}

/// The last close at each path that nobody started from yet.
fn closes() -> &'static Mutex<HashMap<PathBuf, Arc<Leave>>> {
    static CLOSES: OnceLock<Mutex<HashMap<PathBuf, Arc<Leave>>>> = OnceLock::new();
    CLOSES.get_or_init(Mutex::default)
}

/// A state on its way to `path`, until it is kept or there is none ([`found`]).
pub(super) struct Coming {
    path: PathBuf,
    until_then: watch::Sender<()>,
}

impl Coming {
    fn to(path: PathBuf) -> Self {
        let (until_then, told) = watch::channel(());
        lock(coming()).insert(path.clone(), told);
        Self { path, until_then }
    }
}

impl Drop for Coming {
    fn drop(&mut self) {
        let mut coming_now = lock(coming());
        let its = self.until_then.subscribe();
        if (coming_now.get(&self.path)).is_some_and(|told| told.same_channel(&its)) {
            coming_now.remove(&self.path);
        }
    }
}

fn coming() -> &'static Mutex<HashMap<PathBuf, watch::Receiver<()>>> {
    static COMING: OnceLock<Mutex<HashMap<PathBuf, watch::Receiver<()>>>> = OnceLock::new();
    COMING.get_or_init(Mutex::default)
}

async fn until_none_comes(path: &Path) {
    loop {
        let Some(mut told) = lock(coming()).get(path).cloned() else {
            return;
        };
        let _ = told.changed().await;
    }
}

impl LeftFor {
    pub(super) fn keep(self, state: Vec<u8>) {
        match self {
            Self::NextPane(close, _coming) => {
                if !close.counts() {
                    return;
                }
                let Close { path, leave } = close;
                if leave.outlives_this_run {
                    former::keep_past_this_run(path.clone(), state.clone());
                }
                keep_as(path, state, leave);
            }
            Self::NextStart(path) => former::keep(path, state),
        }
    }
}

struct Leave {
    outlives_this_run: bool,
}

#[derive(Clone)]
enum State {
    Unwritten(Arc<Leave>, Arc<Vec<u8>>),
    Written(Arc<Leave>),
}

impl State {
    fn leave(&self) -> &Arc<Leave> {
        match self {
            Self::Unwritten(its, _) | Self::Written(its) => its,
        }
    }

    fn is_of(&self, leave: &Arc<Leave>) -> bool {
        Arc::ptr_eq(self.leave(), leave)
    }
}

fn states() -> &'static States {
    static STATES: OnceLock<States> = OnceLock::new();
    STATES.get_or_init(Mutex::default)
}

pub(crate) fn settle_former_runs() {
    if !crate::contract::os().limits().snapshot_to_disk {
        return;
    }
    let store = super::store::device_store();
    former::seal_in_turn(store.clone());
    super::kernel::in_order(IN_TURN, move || {
        for folder in super::store::left_folders(&store, THIS_RUN) {
            if let Err(error) = std::fs::remove_dir_all(&folder) {
                tracing::warn!(target: "ducktape::app", path = %folder.display(), %error, "the view states a former run left are still there");
            }
        }
    });
}

pub(super) fn app_came_back(path: PathBuf) {
    former::forget(path, former::Former::StoodOpen);
}

pub(super) fn located(
    connection: &Connection,
    program: &str,
    route: &str,
    props: &Option<Props>,
) -> Option<PathBuf> {
    let kept_on_disk = crate::contract::os().limits().snapshot_to_disk;
    let folder =
        super::store::left_beside(&connection.chain, program, props).filter(|_| kept_on_disk)?;
    let route = Sha256::digest(route.as_bytes());
    Some(folder.join(noded_client::hex::hex_encode(route.as_slice())))
}

fn keep_as(path: PathBuf, state: Vec<u8>, leave: Arc<Leave>) {
    let state = Arc::new(state);
    let mut states_now = lock(states());
    let unwritten = State::Unwritten(leave.clone(), state.clone());
    states_now.insert(path.clone(), unwritten);
    super::kernel::in_turn(IN_TURN, move || async move {
        let left = move |_: Option<&[u8]>| Ok(Some(state.to_vec()));
        if crate::disk::change(&path, left).await.is_err() {
            return;
        }
        let mut states_now = lock(states());
        if (states_now.get(&path)).is_some_and(|state| state.is_of(&leave)) {
            states_now.insert(path, State::Written(leave));
        }
    });
}

/// Who left a state.
enum LeftBy {
    ThisRun(Arc<Leave>),
    Former(former::Former),
}

/// A left state the next instance starts from.
pub(super) struct Left {
    pub(super) path: PathBuf,
    by: LeftBy,
    pub(super) state: Vec<u8>,
}

impl Left {
    /// The seat holds an instance started from this state, and no other starts from it. A former run's copy lies on
    /// disk until it `ended`.
    pub(super) fn taken_up(&self) {
        let path = self.path.clone();
        let leave = match &self.by {
            LeftBy::ThisRun(leave) => leave,
            LeftBy::Former(former) => return former::take_up(path, *former),
        };
        let mut states_now = lock(states());
        if (states_now.get(&path)).is_some_and(|state| state.is_of(leave)) {
            states_now.remove(&path);
            let mut closes_now = lock(closes());
            if (closes_now.get(&path)).is_some_and(|last| Arc::ptr_eq(last, leave)) {
                closes_now.remove(&path);
            }
            if leave.outlives_this_run {
                former::forget(path.clone(), former::Former::Closed);
            }
            super::kernel::in_turn(IN_TURN, move || async move {
                let _ = crate::disk::change(&path, |_| Ok(None)).await;
            });
        }
    }

    pub(super) fn lies_on_disk(&self) -> bool {
        matches!(self.by, LeftBy::Former(_))
    }

    /// The instance started from this state drew with the app in front, or its pane closed after it drew or failed.
    pub(super) fn ended(self) {
        if let LeftBy::Former(former) = self.by {
            former::forget(self.path, former);
        }
    }

    /// Its pane closed before the instance drew: it waits again for as long as whoever left it had it wait.
    pub(super) fn closed_undrawn(self) {
        let Self { path, by, state } = self;
        match by {
            LeftBy::ThisRun(leave) => {
                if let Some(to) = Close::now(path, leave.outlives_this_run).leaves() {
                    to.keep(state);
                }
            }
            LeftBy::Former(former::Former::Closed) if a_newer_one_took_its_place(&path) => {}
            LeftBy::Former(former) => former::wait_again(path, former),
        }
    }
}

fn a_newer_one_took_its_place(path: &Path) -> bool {
    let states_now = lock(states());
    (states_now.get(path)).is_some_and(|state| state.leave().outlives_this_run)
}

fn opens_on(
    connection: &Connection,
    program: &'static str,
    instance: u64,
    props: &Option<Props>,
) -> Option<PathBuf> {
    let waiting = connection
        .on
        .get()
        .and_then(|network| super::route_waiting(&network, program, instance));
    let is_a_pane = instance != 0;
    located(connection, program, &waiting.unwrap_or_default(), props).filter(|_| is_a_pane)
}

pub(super) fn waits(
    connection: &Connection,
    program: &'static str,
    instance: u64,
    props: &Option<Props>,
) -> bool {
    let Some(path) = opens_on(connection, program, instance, props) else {
        return false;
    };
    former::waits(&path) || lock(states()).contains_key(&path) || lock(coming()).contains_key(&path)
}

pub(super) async fn found(
    connection: &Connection,
    program: &'static str,
    instance: u64,
    props: &Option<Props>,
) -> Option<Left> {
    let path = opens_on(connection, program, instance, props)?;
    until_none_comes(&path).await;
    if let Some((former, state)) = former::read(&path).await {
        let by = LeftBy::Former(former);
        return Some(Left { path, by, state });
    }
    let (leave, state) = left_in_this_run(&path)?;
    let by = LeftBy::ThisRun(leave);
    Some(Left { path, by, state })
}

pub(super) fn of_this_run(
    connection: &Connection,
    program: &'static str,
    instance: u64,
    props: &Option<Props>,
) -> Option<(PathBuf, Vec<u8>)> {
    let path = opens_on(connection, program, instance, props)?;
    let (_, state) = left_in_this_run(&path).filter(|_| !former::waits(&path))?;
    Some((path, state))
}

fn left_in_this_run(path: &Path) -> Option<(Arc<Leave>, Vec<u8>)> {
    let state = lock(states()).get(path).cloned()?;
    Some(match state {
        State::Unwritten(leave, state) => (leave, Arc::unwrap_or_clone(state)),
        State::Written(leave) => {
            let written = crate::contract::os().disk().read(path);
            (leave, written.ok().flatten()?)
        }
    })
}

#[cfg(test)]
pub(crate) fn settled() {
    for queue in [IN_TURN, former::IN_TURN] {
        let (tell, told) = std::sync::mpsc::channel();
        super::kernel::in_order(queue, move || {
            let _ = tell.send(());
        });
        told.recv()
            .expect("the jobs before this one ran, and then it did");
    }
}
