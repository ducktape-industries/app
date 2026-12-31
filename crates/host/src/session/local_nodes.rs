//! This computer's nodes as the app shows them: each workspace's node started apart from the app,
//! watched to its end, and started again or left stopped by why it ended; whose founder has yet to be told to copy
//! its key; and that copy saved, which settles the key (`KeySettled`) as its node's removal does.
//! A node that was started comes up until it answers (`Command::Ask`) and runs from then on: that its process is there
//! says nothing. The binary it runs is its workspace's own: the app exchanges it only for a node that failed or has yet
//! to answer, once its person asks for that node back.
//! Another keeper, as the service manager is, may bring one of them back too: it is read again as the network answers.
//! A node its person started without the app is only read, and shown while it is down: that same press takes it over.
use ducktape_locale::Phrase;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use futures::StreamExt as _;
use futures::channel::{mpsc, oneshot};
use gpui_kit::{App, Context, Entity, EventEmitter, Global, Task};
use noded_client::endpoint::local_url;
use noded_client::wire::OnRouter;
use noded_client::words::{failed_at, own};

use super::{Down, Failure, KnownNetwork, Outside, Prefs, Renewal, Slice, spawn_on_runtime};
use crate::contract::{Apart, Door, Fetched, Kept, LocalNode, NodeEnd, Release, Stands, Started};

/// Why the app stopped a node, which decides what follows its end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// The person stopped it; it stays stopped.
    User,
    /// The person restarted it.
    Restart,
    /// Its network is being removed from this computer.
    Remove,
}

/// One workspace's node as the app last heard it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NodeRun {
    /// Being started.
    Starting,
    /// Started, its process there, and asked at `address`, where it has yet to answer; `refused` as in `Running`.
    ComingUp {
        address: String,
        refused: Option<Phrase>,
    },
    /// Running: it answered at `address`; `refused` says why the last stop was refused.
    Running {
        address: String,
        refused: Option<Phrase>,
    },
    /// Asked to stop, for `why`; `address` where its process was heard there, none where it was not.
    Stopping { address: Option<String>, why: Why },
    /// Stopped by the person; it stays stopped until they start it.
    Stopped,
    /// Ended on an error, said here, with the log the node wrote.
    Failed { said: Phrase, log: Option<PathBuf> },
    /// Its `ducktape` being exchanged for the newest, this much of it fetched in percent; it starts after. `address`
    /// where one is there that has yet to answer, none where none was heard.
    Renewing {
        percent: u8,
        address: Option<String>,
    },
    /// Its person runs it without the app, and it is down.
    Apart(Outside),
    /// As `Apart`, asked back: the newest `ducktape` being fetched for it, this much of it in percent; it is the app's
    /// and starts after.
    TakingOver { percent: u8, outside: Outside },
}

impl NodeRun {
    /// The app runs it, so it goes with its network as the network is taken off this computer.
    pub fn is_the_apps(&self) -> bool {
        !matches!(self, Self::Apart(_) | Self::TakingOver { .. })
    }
}

/// What Settings shows of this computer's nodes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LocalNodesShown {
    /// Each node the app runs and each down that it does not, by the name and founding time of the network it holds.
    pub of_network: BTreeMap<(String, u64), (PathBuf, NodeRun)>,
    pub doors: BTreeMap<PathBuf, Door>,
    pub down: BTreeMap<PathBuf, Down>,
    /// The workspaces whose node the app runs were read, or `unlisted` says why not.
    pub read: bool,
    /// Why this computer's workspaces could not all be read, so a node may run here unshown.
    pub unlisted: Option<Phrase>,
    /// Each workspace whose network did not read, and why.
    pub unnamed: BTreeMap<PathBuf, Phrase>,
    /// Why the workspaces still without a `ducktape` of their own were not given one.
    pub ungiven: Option<Phrase>,
    /// Whether the OS opens the app at login, as last read or set.
    pub login: Option<Result<bool, Phrase>>,
}

impl LocalNodesShown {
    /// Whether `network` may be forgotten here. Not while the app keeps a node of it, which would run on where no list
    /// shows it, so such a network goes only by being ended; nor before the workspaces here told whether it does.
    pub fn may_forget(&self, network: &KnownNetwork) -> bool {
        self.read & !self.keeps(network)
    }

    pub fn keeps(&self, network: &KnownNetwork) -> bool {
        let key = (network.name.clone(), network.founded);
        let its_node = self.of_network.get(&key);
        its_node.is_some_and(|(_, run)| !matches!(run, NodeRun::Apart(_)))
    }
}

/// This computer's own node of one network. One the app runs is it by answering where the network is reached too: one
/// just founded has its network read only later.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NodeHere {
    /// The nodes here are still being read, or one of them did not read, and why.
    Unread(Option<Phrase>),
    /// None is here.
    None,
    /// One is, and it does not run now.
    Down,
    /// One runs, and answers at this address.
    At(String),
}

/// What moves a workspace's node.
#[derive(Debug)]
pub enum Event {
    /// The workspace was found at launch, stopped by the person or not.
    Found { stopped: bool },
    /// The node there was read, whoever started it: the address it says it serves at, none where it says no such thing.
    Answers(Option<String>),
    /// A node the app does not run was read there, down with what it ended on, or no more.
    ReadApart(Option<Outside>),
    /// A founding asks for its node to run there.
    Run,
    /// `start` answered.
    Started(Result<Started, Phrase>),
    /// `serves` answered: where the node serves, none where it was not the node that answered.
    Served(Option<String>),
    /// `watch` answered: the node ended.
    Ended(Result<NodeEnd, Phrase>),
    /// `stop` answered: the node has ended, or why it was not stopped.
    StopAnswered(Result<(), Phrase>),
    /// The person stops it.
    Stop,
    /// The person starts it again.
    Restart,
    /// The person asks for one that is down or comes up back: one they stopped starts, others on the newest `ducktape`.
    BringBack,
    /// This much of the newest `ducktape` is fetched, in percent.
    Fetched(u8),
    /// The workspace has the newest `ducktape`, given it now or before, or why not.
    Renewed(Result<Release, Phrase>),
    /// Its network is being removed from this computer.
    Remove,
    /// Its workspace was deleted, whether or not the node ended.
    Gone,
    /// Its workspace was given a `ducktape` of its own, which its node runs from its next start.
    Given,
}

/// What the app does next for a workspace's node.
#[derive(Debug, PartialEq)]
pub enum Command {
    /// Run `start`.
    Start,
    /// Run `start_anew`: the workspace was just given another `ducktape`.
    StartAnew,
    /// Run `serves` at this address, which the node answers as it begins to serve.
    Ask(String),
    /// Run `watch` until the node ends.
    Watch,
    /// Run `stop`.
    Stop,
    /// Exchange the workspace's `ducktape` for the newest.
    Renew,
    /// Give that exchange up: the node answered.
    RenewNoMore,
    /// Exchange it, and make the workspace one whose node the app runs.
    TakeOver,
    /// Tell whoever asked it to run how its start went.
    Tell(Result<Started, Phrase>),
    /// Tell whoever removes it that it is gone, or why not.
    Removed(Result<(), Phrase>),
}

type Next = (Option<NodeRun>, Vec<Command>);

fn running_at(run: &NodeRun) -> Option<String> {
    match run {
        NodeRun::Running { address, .. } => Some(address.clone()),
        _ => None,
    }
}

pub fn step(run: Option<&NodeRun>, event: Event) -> Next {
    match event {
        Event::Found { stopped } => found(run, stopped),
        Event::Answers(address) => read_answering(run, address),
        Event::Served(address) => served(run, address),
        Event::ReadApart(down) => read_apart(run, down),
        Event::Run => asked_to_run(run),
        Event::Started(started) => started_with(run, started),
        Event::Ended(end) => ended(run, end),
        Event::StopAnswered(answer) => stop_answered(run, answer),
        Event::Stop => asked_to_stop(run),
        Event::Restart => asked_to_restart(run),
        Event::BringBack => asked_back(run),
        Event::Fetched(percent) => fetched(run, percent),
        Event::Renewed(release) => renewed(run, release),
        Event::Remove => asked_to_remove(run),
        Event::Gone => (None, Vec::new()),
        Event::Given => given(run),
    }
}

fn unmoved(run: Option<&NodeRun>) -> Next {
    (run.cloned(), Vec::new())
}

fn starting() -> Next {
    (Some(NodeRun::Starting), vec![Command::Start])
}

fn starting_anew() -> Next {
    (Some(NodeRun::Starting), vec![Command::StartAnew])
}

/// One whose process is there, and what hears that it serves.
fn coming_up(address: String, refused: Option<Phrase>) -> (Option<NodeRun>, Command) {
    let ask = Command::Ask(address.clone());
    (Some(NodeRun::ComingUp { address, refused }), ask)
}

/// The newest `ducktape` is asked for, for a node that is down, or that has yet to answer at `address`.
fn renewing(address: Option<String>) -> Next {
    let percent = 0;
    (
        Some(NodeRun::Renewing { percent, address }),
        vec![Command::Renew],
    )
}

fn stopping(address: Option<String>, why: Why) -> Next {
    (
        Some(NodeRun::Stopping { address, why }),
        vec![Command::Stop],
    )
}

fn found(run: Option<&NodeRun>, stopped: bool) -> Next {
    match (run, stopped) {
        (None, true) => (Some(NodeRun::Stopped), Vec::new()),
        (None, false) => starting(),
        (Some(_), _) => unmoved(run),
    }
}

/// One that is down as far as the app knows came back by what else keeps it. It is watched and never started, so that a
/// read from before its person stopped it ends as that stop did. One that ran and says so no more was run again by its
/// keeper, or moved to the core its network voted for: it is to answer anew.
fn read_answering(run: Option<&NodeRun>, answers: Option<String>) -> Next {
    match (run, answers) {
        (Some(NodeRun::Stopped | NodeRun::Failed { .. }), Some(address)) => {
            let (run, ask) = coming_up(address, None);
            (run, vec![Command::Watch, ask])
        }
        (Some(NodeRun::ComingUp { refused, .. }), Some(address)) => {
            let (run, ask) = coming_up(address, refused.clone());
            (run, vec![ask])
        }
        (Some(NodeRun::Running { address, refused }), None) => {
            let (run, ask) = coming_up(address.clone(), refused.clone());
            (run, vec![ask])
        }
        (Some(NodeRun::Running { .. }), Some(_))
        | (Some(NodeRun::Stopped | NodeRun::Failed { .. } | NodeRun::ComingUp { .. }), None)
        | (
            None
            | Some(
                NodeRun::Starting
                | NodeRun::Stopping { .. }
                | NodeRun::Renewing { .. }
                | NodeRun::Apart(_)
                | NodeRun::TakingOver { .. },
            ),
            _,
        ) => unmoved(run),
    }
}

/// The one way into `Running`. An ask that something else answered leaves the node coming up until it is read again. A
/// node that answers while the newest `ducktape` is fetched for it needs none, and is left to run.
fn served(run: Option<&NodeRun>, address: Option<String>) -> Next {
    let Some(address) = address else {
        return unmoved(run);
    };
    match run {
        Some(NodeRun::ComingUp { refused, .. }) => {
            let refused = refused.clone();
            (Some(NodeRun::Running { address, refused }), Vec::new())
        }
        Some(NodeRun::Renewing {
            address: Some(_), ..
        }) => {
            let refused = None;
            let running = NodeRun::Running { address, refused };
            (Some(running), vec![Command::RenewNoMore])
        }
        _ => unmoved(run),
    }
}

fn read_apart(run: Option<&NodeRun>, down: Option<Outside>) -> Next {
    let known = match run {
        None => None,
        Some(NodeRun::Apart(outside)) => outside.untaken.clone(),
        Some(_) => return unmoved(run),
    };
    let read = down.map(|outside| {
        NodeRun::Apart(Outside {
            untaken: known,
            ..outside
        })
    });
    (read, Vec::new())
}

fn asked_to_run(run: Option<&NodeRun>) -> Next {
    match run {
        None | Some(NodeRun::Stopped) | Some(NodeRun::Failed { .. }) => starting(),
        Some(NodeRun::ComingUp { .. } | NodeRun::Running { .. }) => starting(),
        Some(NodeRun::Stopping {
            why: Why::Remove, ..
        }) => (run.cloned(), vec![Command::Tell(Err(REMOVING))]),
        Some(NodeRun::Stopping {
            address,
            why: Why::User,
        }) => {
            let address = address.clone();
            let why = Why::Restart;
            (Some(NodeRun::Stopping { address, why }), Vec::new())
        }
        Some(NodeRun::Stopping {
            why: Why::Restart, ..
        })
        | Some(NodeRun::Starting)
        | Some(NodeRun::Renewing { .. })
        | Some(NodeRun::TakingOver { .. }) => unmoved(run),
        Some(NodeRun::Apart(_)) => (run.cloned(), vec![Command::Tell(Err(NOT_ITS_OWN))]),
    }
}

fn started_with(run: Option<&NodeRun>, started: Result<Started, Phrase>) -> Next {
    if let Some(NodeRun::Stopping { why, .. }) = run {
        let address = started.ok().map(|started| started.address);
        return stopping(address, *why);
    }
    let was_starting = run == Some(&NodeRun::Starting);
    if !was_starting {
        return (run.cloned(), vec![Command::Tell(started)]);
    }
    match started {
        Ok(started) => {
            let (run, ask) = coming_up(started.address.clone(), None);
            (run, vec![Command::Watch, ask, Command::Tell(Ok(started))])
        }
        Err(said) => {
            let failed = NodeRun::Failed {
                said: said.clone(),
                log: None,
            };
            (Some(failed), vec![Command::Tell(Err(said))])
        }
    }
}

fn ended(run: Option<&NodeRun>, end: Result<NodeEnd, Phrase>) -> Next {
    match run {
        Some(NodeRun::ComingUp { .. } | NodeRun::Running { .. }) => ended_unasked(end),
        None
        | Some(NodeRun::Starting)
        | Some(NodeRun::Stopping { .. })
        | Some(NodeRun::Stopped)
        | Some(NodeRun::Failed { .. })
        | Some(NodeRun::Renewing { .. })
        | Some(NodeRun::Apart(_))
        | Some(NodeRun::TakingOver { .. }) => unmoved(run),
    }
}

fn ended_unasked(end: Result<NodeEnd, Phrase>) -> Next {
    match end {
        Ok(NodeEnd::Crashed) | Ok(NodeEnd::Outdated { .. }) => starting(),
        Ok(NodeEnd::Asked) => (Some(NodeRun::Stopped), Vec::new()),
        Ok(NodeEnd::Failed { said, log }) => {
            let failed = NodeRun::Failed {
                said: Phrase::as_is(said),
                log: Some(log),
            };
            (Some(failed), Vec::new())
        }
        Err(said) => (Some(NodeRun::Failed { said, log: None }), Vec::new()),
    }
}

fn ended_as_asked(why: Why) -> Next {
    match why {
        Why::User => (Some(NodeRun::Stopped), Vec::new()),
        Why::Restart => starting(),
        Why::Remove => (None, vec![Command::Removed(Ok(()))]),
    }
}

fn stop_answered(run: Option<&NodeRun>, answer: Result<(), Phrase>) -> Next {
    let Some(NodeRun::Stopping { address, why }) = run else {
        return unmoved(run);
    };
    let Err(said) = answer else {
        return ended_as_asked(*why);
    };
    let (back, ask) = match address {
        Some(address) => {
            let (back, ask) = coming_up(address.clone(), Some(said.clone()));
            (back, Some(ask))
        }
        None => {
            let (said, log) = (said.clone(), None);
            (Some(NodeRun::Failed { said, log }), None)
        }
    };
    let told = match why {
        Why::Remove => Some(Command::Removed(Err(said))),
        Why::Restart => Some(Command::Tell(Err(said))),
        Why::User => None,
    };
    (back, ask.into_iter().chain(told).collect())
}

fn asked_to_stop(run: Option<&NodeRun>) -> Next {
    match run {
        Some(NodeRun::ComingUp { address, .. } | NodeRun::Running { address, .. }) => {
            stopping(Some(address.clone()), Why::User)
        }
        Some(NodeRun::Failed { .. }) => stopping(None, Why::User),
        None
        | Some(NodeRun::Starting)
        | Some(NodeRun::Stopping { .. })
        | Some(NodeRun::Stopped)
        | Some(NodeRun::Renewing { .. })
        | Some(NodeRun::Apart(_))
        | Some(NodeRun::TakingOver { .. }) => unmoved(run),
    }
}

fn asked_to_restart(run: Option<&NodeRun>) -> Next {
    match run {
        Some(NodeRun::ComingUp { address, .. } | NodeRun::Running { address, .. }) => {
            stopping(Some(address.clone()), Why::Restart)
        }
        Some(NodeRun::Stopped) | Some(NodeRun::Failed { .. }) => starting(),
        Some(NodeRun::Starting) => {
            let (address, why) = (None, Why::Restart);
            (Some(NodeRun::Stopping { address, why }), Vec::new())
        }
        None
        | Some(NodeRun::Stopping { .. })
        | Some(NodeRun::Renewing { .. })
        | Some(NodeRun::Apart(_))
        | Some(NodeRun::TakingOver { .. }) => unmoved(run),
    }
}

fn asked_back(run: Option<&NodeRun>) -> Next {
    match run {
        Some(NodeRun::Stopped) => starting(),
        Some(NodeRun::ComingUp { address, .. }) => renewing(Some(address.clone())),
        Some(NodeRun::Failed { .. }) => renewing(None),
        Some(NodeRun::Apart(outside)) => {
            let (percent, outside) = (0, outside.clone());
            let taking = NodeRun::TakingOver { percent, outside };
            (Some(taking), vec![Command::TakeOver])
        }
        None
        | Some(NodeRun::Starting)
        | Some(NodeRun::Running { .. })
        | Some(NodeRun::Stopping { .. })
        | Some(NodeRun::Renewing { .. })
        | Some(NodeRun::TakingOver { .. }) => unmoved(run),
    }
}

fn fetched(run: Option<&NodeRun>, percent: u8) -> Next {
    match run {
        Some(NodeRun::Renewing { address, .. }) => {
            let address = address.clone();
            (Some(NodeRun::Renewing { percent, address }), Vec::new())
        }
        Some(NodeRun::TakingOver { outside, .. }) => {
            let outside = outside.clone();
            (Some(NodeRun::TakingOver { percent, outside }), Vec::new())
        }
        _ => unmoved(run),
    }
}

/// A node that has yet to answer is ended first, as for a restart: one that hangs may have served before, and a start
/// would leave it there for what its record says.
fn renewed(run: Option<&NodeRun>, renewed: Result<Release, Phrase>) -> Next {
    match (run, renewed) {
        (
            Some(NodeRun::Renewing {
                address: Some(address),
                ..
            }),
            _,
        ) => stopping(Some(address.clone()), Why::Restart),
        (Some(NodeRun::Renewing { .. } | NodeRun::TakingOver { .. }), Ok(Release::Placed)) => {
            starting_anew()
        }
        (Some(NodeRun::Renewing { .. } | NodeRun::TakingOver { .. }), Ok(Release::Held))
        | (Some(NodeRun::Renewing { .. }), Err(_)) => starting(),
        (Some(NodeRun::TakingOver { outside, .. }), Err(why)) => {
            let outside = Outside {
                untaken: Some(why),
                ..outside.clone()
            };
            (Some(NodeRun::Apart(outside)), Vec::new())
        }
        _ => unmoved(run),
    }
}

fn given(run: Option<&NodeRun>) -> Next {
    match run {
        Some(NodeRun::Failed { .. }) => starting_anew(),
        None
        | Some(NodeRun::Starting)
        | Some(NodeRun::ComingUp { .. })
        | Some(NodeRun::Running { .. })
        | Some(NodeRun::Stopping { .. })
        | Some(NodeRun::Stopped)
        | Some(NodeRun::Renewing { .. })
        | Some(NodeRun::Apart(_))
        | Some(NodeRun::TakingOver { .. }) => unmoved(run),
    }
}

fn asked_to_remove(run: Option<&NodeRun>) -> Next {
    match run {
        None
        | Some(NodeRun::Stopped)
        | Some(NodeRun::Failed { .. })
        | Some(NodeRun::Apart(_))
        | Some(NodeRun::TakingOver { .. }) => stopping(None, Why::Remove),
        Some(NodeRun::Renewing { address, .. }) => stopping(address.clone(), Why::Remove),
        Some(NodeRun::ComingUp { address, .. } | NodeRun::Running { address, .. }) => {
            stopping(Some(address.clone()), Why::Remove)
        }
        Some(NodeRun::Stopping { address, .. }) => {
            let removing = NodeRun::Stopping {
                address: address.clone(),
                why: Why::Remove,
            };
            (Some(removing), Vec::new())
        }
        Some(NodeRun::Starting) => (
            Some(NodeRun::Stopping {
                address: None,
                why: Why::Remove,
            }),
            vec![Command::Tell(Err(REMOVING))],
        ),
    }
}

const REMOVING: Phrase = crate::sentences::its_network_is_being_removed;

const NOT_ITS_OWN: Phrase = crate::sentences::its_node_was_started_outside;

/// What is asked of a workspace's node from outside the app's entities.
enum Removal {
    /// It ends, and who asked hears that it did.
    End {
        workspace: PathBuf,
        done: oneshot::Sender<Result<(), Phrase>>,
    },
    /// Its workspace was deleted.
    Gone(PathBuf),
}

static REMOVALS: OnceLock<mpsc::UnboundedSender<Removal>> = OnceLock::new();

pub async fn removed(workspace: PathBuf) -> Result<(), Phrase> {
    let Some(removals) = REMOVALS.get() else {
        return Err(NO_LOCAL_NODE);
    };
    let (done, hearing) = oneshot::channel();
    let removal = Removal::End { workspace, done };
    let sent = removals.unbounded_send(removal);
    sent.map_err(|_| NODES_GONE)?;
    hearing.await.map_err(|_| NODES_GONE)?
}

/// Tells the app that `workspace` was deleted, so it starts no node there again.
pub fn forgotten(workspace: PathBuf) {
    if let Some(removals) = REMOVALS.get() {
        let _ = removals.unbounded_send(Removal::Gone(workspace));
    }
}

type Starts = fn(&'static dyn LocalNode, PathBuf) -> rt::Fut<'static, Result<Started, Phrase>>;
type Renews =
    fn(&'static dyn LocalNode, PathBuf, Fetched) -> rt::Fut<'static, Result<Release, Phrase>>;

struct NodesOfThisApp(Entity<LocalNodes>);

impl Global for NodesOfThisApp {}

pub struct KeySettled(pub PathBuf);

impl EventEmitter<KeySettled> for LocalNodes {}

pub struct LocalNodes {
    local: Option<&'static dyn LocalNode>,
    runs: BTreeMap<PathBuf, NodeRun>,
    telling: BTreeMap<PathBuf, Vec<oneshot::Sender<Result<Started, Phrase>>>>,
    removing: BTreeMap<PathBuf, Vec<oneshot::Sender<Result<(), Phrase>>>>,
    watching: BTreeMap<PathBuf, Task<()>>,
    asking: BTreeMap<PathBuf, Task<()>>,
    calls: BTreeMap<PathBuf, Task<()>>,
    doors: BTreeMap<PathBuf, Door>,
    asking_doors: BTreeMap<PathBuf, Task<()>>,
    renewed: BTreeMap<PathBuf, Renewal>,
    networks: BTreeMap<PathBuf, (String, u64)>,
    /// Each down node the app does not run, by the network it holds and the port it answers at.
    apart: BTreeMap<PathBuf, ((String, u64), u16)>,
    up_apart: BTreeMap<(String, u64), Option<String>>,
    own_read: bool,
    apart_read: bool,
    unlisted: Option<Phrase>,
    unread_apart: Option<Phrase>,
    looking: Option<Task<()>>,
    unnamed: BTreeMap<PathBuf, Phrase>,
    ungiven: Option<Phrase>,
    giving: Option<Task<()>>,
    keys_untold: BTreeSet<PathBuf>,
    login: Option<Result<bool, Phrase>>,
    login_call: Option<Task<()>>,
    rereading: Option<Task<()>>,
    prefs: Entity<Slice<Prefs>>,
    _launch: Option<Task<()>>,
    _removals: Option<Task<()>>,
}

impl LocalNodes {
    pub fn new(prefs: Entity<Slice<Prefs>>, cx: &mut Context<Self>) -> Self {
        Self::on(crate::contract::os().local_node(), prefs, cx)
    }

    fn on(
        local: Option<&'static dyn LocalNode>,
        prefs: Entity<Slice<Prefs>>,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut nodes = Self {
            local,
            runs: BTreeMap::new(),
            telling: BTreeMap::new(),
            removing: BTreeMap::new(),
            watching: BTreeMap::new(),
            asking: BTreeMap::new(),
            calls: BTreeMap::new(),
            doors: BTreeMap::new(),
            asking_doors: BTreeMap::new(),
            renewed: BTreeMap::new(),
            networks: BTreeMap::new(),
            apart: BTreeMap::new(),
            up_apart: BTreeMap::new(),
            own_read: false,
            apart_read: false,
            unlisted: None,
            unread_apart: None,
            looking: None,
            unnamed: BTreeMap::new(),
            ungiven: None,
            giving: None,
            keys_untold: BTreeSet::new(),
            login: None,
            login_call: None,
            rereading: None,
            prefs,
            _launch: None,
            _removals: None,
        };
        let Some(local) = local else {
            return nodes;
        };
        nodes._removals = Some(Self::hear_removals(cx));
        nodes._launch = Some(spawn_on_runtime(cx, local.workspaces(), Self::found));
        nodes.look_apart(cx);
        nodes
    }

    pub fn keep(nodes: Entity<LocalNodes>, cx: &mut App) {
        cx.set_global(NodesOfThisApp(nodes));
    }

    pub fn of(cx: &App) -> Option<Entity<LocalNodes>> {
        let kept = cx.try_global::<NodesOfThisApp>()?;
        Some(kept.0.clone())
    }

    pub fn runs(&self) -> &BTreeMap<PathBuf, NodeRun> {
        &self.runs
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn seed(
        &mut self,
        workspace: PathBuf,
        network: (String, u64),
        run: NodeRun,
        cx: &mut Context<Self>,
    ) {
        self.networks.insert(workspace.clone(), network);
        self.runs.insert(workspace, run);
        cx.notify();
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn seed_door(&mut self, workspace: PathBuf, door: Door, cx: &mut Context<Self>) {
        self.doors.insert(workspace, door);
        cx.notify();
    }

    #[cfg(test)]
    pub fn unseed(&mut self, workspace: &Path, cx: &mut Context<Self>) {
        self.networks.remove(workspace);
        self.runs.remove(workspace);
        cx.notify();
    }

    pub fn here(&self, origin: &str, network: &(String, u64)) -> NodeHere {
        let own = (self.networks.iter()).filter(|(_, held)| *held == network);
        let own: Vec<_> = (own.map(|(workspace, _)| self.runs.get(workspace))).collect();
        let up_own = own.iter().find_map(|run| running_at((*run)?));
        let up_apart = self.up_apart.get(network);
        let up = up_own
            .or_else(|| self.own_reached_at(origin))
            .or_else(|| up_apart.cloned().flatten());
        if let Some(address) = up {
            return NodeHere::At(address);
        }
        let down_apart = self.apart.values().any(|(held, _)| held == network);
        let is_down = !own.is_empty() || up_apart.is_some() || down_apart;
        if is_down {
            return NodeHere::Down;
        }
        let why = (self.unlisted.as_ref())
            .or(self.unread_apart.as_ref())
            .or(self.unnamed.values().next());
        let is_read = self.local.is_none() || (self.own_read && self.apart_read);
        match (why, is_read) {
            (None, true) => NodeHere::None,
            (why, _) => NodeHere::Unread(why.cloned()),
        }
    }

    fn own_reached_at(&self, origin: &str) -> Option<String> {
        let port = noded_client::endpoint::port_now(origin)?;
        let mut up = self.runs.values().filter_map(running_at);
        up.find(|address| noded_client::endpoint::port_on_this_computer(address) == Some(port))
    }

    pub fn asks_login(&self, prefs: &Prefs) -> bool {
        let offered = crate::contract::os().login_item().is_some();
        let running = (self.runs.values()).any(|run| matches!(run, NodeRun::Running { .. }));
        offered && running && !prefs.login_asked
    }

    pub fn shown(&self) -> LocalNodesShown {
        let apart = (self.apart.iter()).map(|(workspace, (network, _))| (workspace, network));
        let of_network = apart
            .chain(&self.networks)
            .filter_map(|(workspace, network)| {
                let run = self.runs.get(workspace)?;
                Some((network.clone(), (workspace.clone(), run.clone())))
            });
        let down = (self.runs.keys())
            .filter_map(|workspace| Some((workspace.clone(), self.down_in(workspace)?)));
        LocalNodesShown {
            of_network: of_network.collect(),
            doors: self.doors.clone(),
            down: down.collect(),
            read: self.local.is_none() | self.own_read,
            unlisted: (self.unlisted.as_ref())
                .or(self.unread_apart.as_ref())
                .cloned(),
            unnamed: self.unnamed.clone(),
            ungiven: self.ungiven.clone(),
            login: self.login.clone(),
        }
    }

    fn down_in(&self, workspace: &Path) -> Option<Down> {
        Some(match self.runs.get(workspace)? {
            NodeRun::Starting
            | NodeRun::Stopping {
                why: Why::Restart, ..
            } => Down::Starting(self.renewed.get(workspace).cloned()),
            NodeRun::ComingUp { .. } => Down::ComingUp(self.renewed.get(workspace).cloned()),
            NodeRun::Renewing { percent, .. } | NodeRun::TakingOver { percent, .. } => {
                Down::Renewing(*percent)
            }
            NodeRun::Stopped => Down::Stopped,
            NodeRun::Apart(outside) => Down::Apart(outside.clone()),
            NodeRun::Failed { said, log } => Down::Failed(Failure {
                said: said.clone(),
                log: log.clone(),
                renewed: self.renewed.get(workspace).cloned(),
            }),
            NodeRun::Running { .. } | NodeRun::Stopping { .. } => return None,
        })
    }

    /// How the node this computer runs for `network` at `origin` is down, and its workspace. One the app does not run
    /// is it only by the port it answers at too: another copy of that workspace holds the same network and key.
    fn down_at(&self, origin: &str, network: &(String, u64)) -> Option<(&PathBuf, Down)> {
        let port = noded_client::endpoint::port_now(origin)?;
        let own = (self.networks.iter()).filter(|(_, held)| *held == network);
        let own = own.map(|(workspace, _)| workspace);
        let apart = (self.apart.iter()).filter(|(_, (held, at))| (held == network) & (*at == port));
        let apart = apart.map(|(workspace, _)| workspace);
        let mut held = own.chain(apart);
        held.find_map(|workspace| Some((workspace, self.down_in(workspace)?)))
    }

    pub fn down(&self, origin: &str, network: &(String, u64)) -> Option<Down> {
        let (_, down) = self.down_at(origin, network)?;
        Some(down)
    }

    pub fn bring_back_at(&mut self, origin: &str, network: &(String, u64), cx: &mut Context<Self>) {
        let down = self.down_at(origin, network);
        if let Some(workspace) = down.map(|(workspace, _)| workspace.clone()) {
            self.bring_back(workspace, cx);
        }
    }

    /// Runs the node of the founding in `workspace`: one already there on the `ducktape` this
    /// `release` took the place of is stopped and started again.
    pub fn run(
        &mut self,
        workspace: PathBuf,
        release: Release,
        cx: &mut Context<Self>,
    ) -> oneshot::Receiver<Result<Started, Phrase>> {
        let (told, hearing) = oneshot::channel();
        match release {
            Release::Placed => self.heard(workspace.clone(), Event::Restart, cx),
            Release::Held => {}
        }
        self.telling
            .entry(workspace.clone())
            .or_default()
            .push(told);
        self.heard(workspace, Event::Run, cx);
        hearing
    }

    pub fn stop(&mut self, workspace: PathBuf, cx: &mut Context<Self>) {
        self.heard(workspace, Event::Stop, cx);
    }

    pub fn restart(&mut self, workspace: PathBuf, cx: &mut Context<Self>) {
        self.heard(workspace, Event::Restart, cx);
    }

    pub fn bring_back(&mut self, workspace: PathBuf, cx: &mut Context<Self>) {
        self.heard(workspace, Event::BringBack, cx);
    }

    pub fn answer_login(&mut self, open_at_login: bool, cx: &mut Context<Self>) {
        self.prefs
            .update(cx, |prefs, cx| prefs.set_login_asked(true, cx));
        if open_at_login {
            self.set_login(true, cx);
        }
        cx.notify();
    }

    pub fn login(&self) -> Option<&Result<bool, Phrase>> {
        self.login.as_ref()
    }

    pub fn reread(&mut self, cx: &mut Context<Self>) {
        self.look(cx);
        self.give(cx);
        self.reread_what_the_os_lets(cx);
    }

    /// Reads again what a person may have changed in the OS's own settings since: whether it opens the app at login, and
    /// what each node says of its door.
    pub fn reread_what_the_os_lets(&mut self, cx: &mut Context<Self>) {
        self.read_login(cx);
        for workspace in self.runs.keys().cloned().collect::<Vec<_>>() {
            self.ask_door(workspace, false, cx);
        }
    }

    fn ask_door(&mut self, workspace: PathBuf, settled: bool, cx: &mut Context<Self>) {
        let (Some(local), Some(NodeRun::Running { address, .. })) =
            (self.local, self.runs.get(&workspace))
        else {
            self.asking_doors.remove(&workspace);
            if self.doors.remove(&workspace).is_some() {
                cx.notify();
            }
            return;
        };
        let asking = local.door(address.clone(), settled);
        let named = workspace.clone();
        let task = spawn_on_runtime(cx, asking, move |this, door, cx| {
            this.heard_door(named, settled, door, cx)
        });
        self.asking_doors.insert(workspace, task);
    }

    fn heard_door(
        &mut self,
        workspace: PathBuf,
        settled: bool,
        door: Option<Door>,
        cx: &mut Context<Self>,
    ) {
        let Some(door) = door else {
            self.doors.remove(&workspace);
            cx.notify();
            return;
        };
        let asked_again = !settled && door.router == OnRouter::Asking;
        self.doors.insert(workspace.clone(), door);
        if asked_again {
            self.ask_door(workspace, true, cx);
        }
        cx.notify();
    }

    fn relist(&mut self, cx: &mut Context<Self>) {
        let Some(local) = self.local else {
            return;
        };
        let reading = local.workspaces();
        self.rereading = Some(spawn_on_runtime(cx, reading, Self::read_again));
    }

    /// Reads this computer's nodes anew, those the app runs and the others: one of them came up or went down.
    pub fn look(&mut self, cx: &mut Context<Self>) {
        self.look_apart(cx);
        self.relist(cx);
    }

    fn look_apart(&mut self, cx: &mut Context<Self>) {
        let Some(local) = self.local else {
            return;
        };
        self.looking = Some(spawn_on_runtime(cx, local.apart(), Self::looked));
    }

    fn looked(&mut self, read: Vec<Result<Apart, Phrase>>, cx: &mut Context<Self>) {
        self.unread_apart = read.iter().find_map(|one| one.clone().err());
        self.apart_read = true;
        self.up_apart = up_apart_of(&read);
        let mut gone: BTreeSet<PathBuf> = self.apart.keys().cloned().collect();
        for one in read.into_iter().flatten() {
            let (said, log) = match one.stands {
                Stands::Runs => continue,
                Stands::Starts => {
                    gone.remove(&one.workspace);
                    continue;
                }
                Stands::Down { said, log } => (said, log),
            };
            gone.remove(&one.workspace);
            let outside = Outside {
                said,
                log,
                untaken: None,
            };
            let down = Event::ReadApart(Some(outside));
            self.heard(one.workspace.clone(), down, cx);
            let is_apart = matches!(self.runs.get(&one.workspace), Some(NodeRun::Apart(_)));
            if is_apart {
                self.apart
                    .insert(one.workspace, (one.network, one.at.port()));
            }
        }
        for workspace in gone {
            self.heard(workspace, Event::ReadApart(None), cx);
        }
        cx.notify();
    }

    fn read_again(&mut self, kept: Result<Vec<Kept>, Phrase>, cx: &mut Context<Self>) {
        let kept = self.listed(kept);
        self.hear_answers(kept, cx);
        cx.notify();
    }

    fn hear_answers(&mut self, kept: Vec<Kept>, cx: &mut Context<Self>) {
        for one in kept {
            let is_followed = self.runs.contains_key(&one.workspace);
            if is_followed {
                self.heard(one.workspace, Event::Answers(one.answers), cx);
            }
        }
    }

    pub fn founded(&mut self, workspace: PathBuf, cx: &mut Context<Self>) {
        let Some(local) = self.local else {
            return;
        };
        let keeping = local.keep_key_untold(workspace, true);
        let kept = |this: &mut Self, kept, cx: &mut Context<Self>| match kept {
            Ok(()) => this.relist(cx),
            Err(why) => this.read_again(Err(why), cx),
        };
        spawn_on_runtime(cx, keeping, kept).detach();
    }

    pub fn untold_key(&self, network: &(String, u64)) -> Option<(PathBuf, PathBuf)> {
        let local = self.local?;
        let workspace = (self.keys_untold.iter())
            .find(|workspace| self.networks.get(*workspace) == Some(network))?;
        Some((workspace.clone(), local.node_key(workspace)))
    }

    pub fn key_told(&mut self, workspace: PathBuf, cx: &mut Context<Self>) {
        let Some(local) = self.local else {
            return;
        };
        self.keys_untold.remove(&workspace);
        let keeping = local.keep_key_untold(workspace, false);
        spawn_on_runtime(cx, keeping, |_, _, _| {}).detach();
    }

    fn read_login(&mut self, cx: &mut Context<Self>) {
        let Some(login) = crate::contract::os().login_item() else {
            return;
        };
        let reading = login.registered();
        self.login_call = Some(spawn_on_runtime(cx, reading, |this, read, cx| {
            this.login = Some(read);
            cx.notify();
        }));
    }

    pub fn set_login(&mut self, open_at_login: bool, cx: &mut Context<Self>) {
        let Some(login) = crate::contract::os().login_item() else {
            return;
        };
        let registering = login.register(open_at_login);
        self.login_call = Some(spawn_on_runtime(cx, registering, move |this, set, cx| {
            this.login = Some(set.map(|()| open_at_login));
            cx.notify();
        }));
    }

    fn hear_removals(cx: &mut Context<Self>) -> Task<()> {
        let (removals, mut hearing) = mpsc::unbounded::<Removal>();
        let _ = REMOVALS.set(removals);
        cx.spawn(async move |this, cx| {
            while let Some(removal) = hearing.next().await {
                let heard = this.update(cx, |this, cx| this.remove(removal, cx));
                if heard.is_err() {
                    break;
                }
            }
        })
    }

    fn remove(&mut self, removal: Removal, cx: &mut Context<Self>) {
        match removal {
            Removal::End { workspace, done } => {
                self.removing
                    .entry(workspace.clone())
                    .or_default()
                    .push(done);
                self.heard(workspace, Event::Remove, cx);
            }
            Removal::Gone(workspace) => {
                self.heard(workspace, Event::Gone, cx);
                self.relist(cx);
            }
        }
    }

    fn found(&mut self, kept: Result<Vec<Kept>, Phrase>, cx: &mut Context<Self>) {
        let kept = self.listed(kept);
        for one in &kept {
            let stopped = one.stopped;
            self.heard(one.workspace.clone(), Event::Found { stopped }, cx);
        }
        self.hear_answers(kept, cx);
        self.give(cx);
        cx.notify();
    }

    /// Gives each workspace still without one a `ducktape` of its own, unless that is under way.
    fn give(&mut self, cx: &mut Context<Self>) {
        let (Some(local), None) = (self.local, &self.giving) else {
            return;
        };
        let giving = local.give_each_its_own();
        self.giving = Some(spawn_on_runtime(cx, giving, Self::gave));
    }

    fn gave(&mut self, given: Result<Vec<PathBuf>, Phrase>, cx: &mut Context<Self>) {
        self.giving = None;
        let (given, ungiven) = match given {
            Ok(given) => (given, None),
            Err(why) => (Vec::new(), Some(why)),
        };
        self.ungiven = ungiven;
        for workspace in given {
            self.heard(workspace, Event::Given, cx);
        }
        cx.notify();
    }

    fn listed(&mut self, kept: Result<Vec<Kept>, Phrase>) -> Vec<Kept> {
        self.own_read = true;
        match kept {
            Ok(kept) => {
                self.networks = networks_of(&kept);
                self.unnamed = unnamed_of(&kept);
                let untold = kept.iter().filter(|one| one.key_untold);
                self.keys_untold = untold.map(|one| one.workspace.clone()).collect();
                self.unlisted = None;
                kept
            }
            Err(said) => {
                self.unlisted = Some(said);
                Vec::new()
            }
        }
    }

    fn heard(&mut self, workspace: PathBuf, event: Event, cx: &mut Context<Self>) {
        let was = self.runs.get(&workspace).and_then(running_at);
        if let Event::Renewed(renewed) = &event {
            let renewal = renewed.clone().map(drop);
            self.renewed.insert(workspace.clone(), renewal);
        }
        let (next, commands) = step(self.runs.get(&workspace), event);
        let its_start_is_over = matches!(
            next,
            Some(NodeRun::Running { .. } | NodeRun::Stopped | NodeRun::Apart(_))
        );
        if its_start_is_over {
            self.renewed.remove(&workspace);
        }
        match next {
            Some(run) => {
                self.runs.insert(workspace.clone(), run);
            }
            None => {
                self.runs.remove(&workspace);
                self.networks.remove(&workspace);
                self.apart.remove(&workspace);
                self.unnamed.remove(&workspace);
                self.keys_untold.remove(&workspace);
                self.watching.remove(&workspace);
                self.asking.remove(&workspace);
                self.calls.remove(&workspace);
                self.renewed.remove(&workspace);
                self.telling.remove(&workspace);
            }
        }
        for command in commands {
            self.perform(&workspace, command, cx);
        }
        let moved = was != self.runs.get(&workspace).and_then(running_at);
        if moved {
            self.ask_door(workspace, false, cx);
        }
        cx.notify();
    }

    fn perform(&mut self, workspace: &Path, command: Command, cx: &mut Context<Self>) {
        match command {
            Command::Start => self.start(workspace, |local, at| local.start(at), cx),
            Command::StartAnew => self.start(workspace, |local, at| local.start_anew(at), cx),
            Command::Watch => self.watch(workspace, cx),
            Command::Ask(address) => self.ask(workspace, address, cx),
            Command::Stop => self.stop_now(workspace, cx),
            Command::Renew => self.renew(workspace, |local, at, told| local.renew(at, told), cx),
            Command::RenewNoMore => drop(self.calls.remove(workspace)),
            Command::TakeOver => {
                self.renew(workspace, |local, at, told| local.take_over(at, told), cx)
            }
            Command::Tell(started) => self.tell(workspace, started),
            Command::Removed(removed) => self.answer_removal(workspace, removed, cx),
        }
    }

    fn start(&mut self, workspace: &Path, by: Starts, cx: &mut Context<Self>) {
        let Some(local) = self.local else {
            return;
        };
        let named = workspace.to_path_buf();
        let starting = by(local, named.clone());
        let task = spawn_on_runtime(cx, starting, move |this, started, cx| {
            this.heard(named, Event::Started(started), cx)
        });
        self.calls.insert(workspace.to_path_buf(), task);
    }

    fn watch(&mut self, workspace: &Path, cx: &mut Context<Self>) {
        let Some(local) = self.local else {
            return;
        };
        let named = workspace.to_path_buf();
        let watching = local.watch(named.clone());
        let task = spawn_on_runtime(cx, watching, move |this, end, cx| {
            this.heard(named, Event::Ended(end), cx)
        });
        self.watching.insert(workspace.to_path_buf(), task);
    }

    /// Asks the node once. An ask that is out for the workspace is given up, so what is heard is of the node there now.
    fn ask(&mut self, workspace: &Path, address: String, cx: &mut Context<Self>) {
        let Some(local) = self.local else {
            return;
        };
        let named = workspace.to_path_buf();
        let asking = local.serves(named.clone(), address);
        let task = spawn_on_runtime(cx, asking, move |this, address, cx| {
            this.heard(named, Event::Served(address), cx)
        });
        self.asking.insert(workspace.to_path_buf(), task);
    }

    fn stop_now(&mut self, workspace: &Path, cx: &mut Context<Self>) {
        let Some(local) = self.local else {
            return;
        };
        let named = workspace.to_path_buf();
        let stopping = local.stop(named.clone());
        let task = spawn_on_runtime(cx, stopping, move |this, stopped, cx| {
            this.heard(named, Event::StopAnswered(stopped), cx)
        });
        self.calls.insert(workspace.to_path_buf(), task);
    }

    fn renew(&mut self, workspace: &Path, by: Renews, cx: &mut Context<Self>) {
        let Some(local) = self.local else {
            return;
        };
        let (told, mut hearing) = mpsc::unbounded();
        let fetching: Fetched = Arc::new(move |percent| {
            let _ = told.unbounded_send(percent);
        });
        let renewing = by(local, workspace.to_path_buf(), fetching);
        let named = workspace.to_path_buf();
        cx.spawn(async move |this, cx| {
            while let Some(percent) = hearing.next().await {
                let named = named.clone();
                let heard = this.update(cx, |this, cx| {
                    this.heard(named, Event::Fetched(percent), cx)
                });
                if heard.is_err() {
                    break;
                }
            }
        })
        .detach();
        let named = workspace.to_path_buf();
        let task = spawn_on_runtime(cx, renewing, move |this, renewed, cx| {
            let taken = renewed.is_ok().then(|| this.apart.remove(&named)).flatten();
            if let Some((network, _)) = taken {
                this.networks.insert(named.clone(), network);
                this.relist(cx);
            }
            this.heard(named, Event::Renewed(renewed), cx)
        });
        self.calls.insert(workspace.to_path_buf(), task);
    }

    fn tell(&mut self, workspace: &Path, started: Result<Started, Phrase>) {
        let tellers = self.telling.remove(workspace).unwrap_or_default();
        for told in tellers {
            let _ = told.send(started.clone());
        }
    }

    pub fn copy_key(
        &mut self,
        network: &str,
        key: PathBuf,
        cx: &mut Context<Self>,
    ) -> Task<Result<bool, Phrase>> {
        let name = format!("{network}-identity.key");
        let prompt = cx.prompt_for_new_path(&crate::files::downloads(), Some(&name));
        cx.spawn(async move |this, cx| {
            let to = match prompt.await {
                Err(_) | Ok(Ok(None)) => return Ok(false),
                Ok(Err(error)) => return Err(uncopied(&own(error))),
                Ok(Ok(Some(to))) => to,
            };
            let from = key.clone();
            let copying = rt::task::blocking(move || copied(&from, &to));
            copying
                .await
                .map_err(|error| uncopied(&own(error)))?
                .map_err(|why| uncopied(&why))?;
            let _ = this.update(cx, |_, cx| cx.emit(KeySettled(key)));
            Ok(true)
        })
    }

    fn answer_removal(
        &mut self,
        workspace: &Path,
        removed: Result<(), Phrase>,
        cx: &mut Context<Self>,
    ) {
        if let (Ok(()), Some(local)) = (&removed, self.local) {
            cx.emit(KeySettled(local.node_key(workspace)));
        }
        let removers = self.removing.remove(workspace).unwrap_or_default();
        for done in removers {
            let _ = done.send(removed.clone());
        }
    }
}

fn up_apart_of(read: &[Result<Apart, Phrase>]) -> BTreeMap<(String, u64), Option<String>> {
    (read.iter().flatten())
        .filter_map(|one| match one.stands {
            Stands::Runs => Some((one.network.clone(), Some(local_url(one.at)))),
            Stands::Starts => Some((one.network.clone(), None)),
            Stands::Down { .. } => None,
        })
        .collect()
}

fn copied(key: &Path, to: &Path) -> Result<(), Phrase> {
    let bytes = std::fs::read(key).map_err(|error| failed_at(key.display(), error))?;
    noded_client::fs::atomic_write(to, &bytes, true).map_err(|error| failed_at(to.display(), error))
}

fn uncopied(why: &Phrase) -> Phrase {
    phrase!(nodes_key_was_not_copied, why)
}

const NO_LOCAL_NODE: Phrase = crate::sentences::this_app_runs_no_node;

const NODES_GONE: Phrase = crate::sentences::app_stopped_looking_after_its;

fn networks_of(kept: &[Kept]) -> BTreeMap<PathBuf, (String, u64)> {
    let held = kept.iter().filter_map(|one| {
        let network = one.network.clone().ok()??;
        Some((one.workspace.clone(), network))
    });
    held.collect()
}

fn unnamed_of(kept: &[Kept]) -> BTreeMap<PathBuf, Phrase> {
    let unnamed = kept.iter().filter_map(|one| {
        let why = one.network.clone().err()?;
        Some((one.workspace.clone(), why))
    });
    unnamed.collect()
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::{Command, Event, NodeRun, Why, step};
    use crate::contract::{NodeEnd, Release, Started};
    use ducktape_locale::Phrase;

    fn started() -> Started {
        Started {
            address: "http://127.0.0.1:8545".to_owned(),
            setup_code: None,
            workspace: PathBuf::from("/w"),
            pid: 40,
            started: true,
        }
    }

    fn running() -> NodeRun {
        NodeRun::Running {
            address: started().address,
            refused: None,
        }
    }

    fn coming_up(refused: Option<Phrase>) -> NodeRun {
        NodeRun::ComingUp {
            address: started().address,
            refused,
        }
    }

    fn ask() -> Command {
        Command::Ask(started().address)
    }

    fn fetching(address: Option<String>) -> NodeRun {
        let percent = 42;
        NodeRun::Renewing { percent, address }
    }

    fn stopping(why: Why) -> NodeRun {
        NodeRun::Stopping {
            address: Some(started().address),
            why,
        }
    }

    fn unheard(why: Why) -> NodeRun {
        NodeRun::Stopping { address: None, why }
    }

    fn failed() -> NodeEnd {
        NodeEnd::Failed {
            said: "its log does not read".into(),
            log: PathBuf::from("/w/service.log"),
        }
    }

    #[test]
    fn a_workspace_found_at_launch_starts_unless_the_person_stopped_it() {
        let found = step(None, Event::Found { stopped: false });
        assert_eq!(found, (Some(NodeRun::Starting), vec![Command::Start]));
        let kept = step(None, Event::Found { stopped: true });
        assert_eq!(kept, (Some(NodeRun::Stopped), vec![]));
    }

    #[test]
    fn a_started_node_is_watched_and_whoever_asked_hears_it() {
        let (run, commands) = step(Some(&NodeRun::Starting), Event::Started(Ok(started())));
        assert_eq!(run, Some(coming_up(None)));
        let told = Command::Tell(Ok(started()));
        assert_eq!(commands, vec![Command::Watch, ask(), told]);
        let refused = Err(Phrase::as_is("no ducktape start"));
        let (run, commands) = step(Some(&NodeRun::Starting), Event::Started(refused.clone()));
        let said = Phrase::as_is("no ducktape start");
        assert_eq!(run, Some(NodeRun::Failed { said, log: None }));
        assert_eq!(commands, vec![Command::Tell(refused)]);
    }

    #[test]
    fn a_node_runs_only_once_it_answered_and_is_asked_anew_as_it_says_so_no_more() {
        let answered = || Event::Served(Some(started().address));
        let heard = step(Some(&coming_up(None)), answered());
        assert_eq!(heard, (Some(running()), vec![]));
        let by_another = step(Some(&coming_up(None)), Event::Served(None));
        assert_eq!(by_another, (Some(coming_up(None)), vec![]));

        let says_so_no_more = step(Some(&running()), Event::Answers(None));
        assert_eq!(says_so_no_more, (Some(coming_up(None)), vec![ask()]));
        let moved = "http://127.0.0.1:8546".to_owned();
        let elsewhere = NodeRun::ComingUp {
            address: moved.clone(),
            refused: None,
        };
        let read = step(Some(&coming_up(None)), Event::Answers(Some(moved.clone())));
        assert_eq!(read, (Some(elsewhere), vec![Command::Ask(moved)]));

        let failed = NodeRun::Failed {
            said: Phrase::as_is("its port is held"),
            log: None,
        };
        let not_asked = [
            None,
            Some(NodeRun::Starting),
            Some(running()),
            Some(stopping(Why::User)),
            Some(NodeRun::Stopped),
            Some(failed),
            Some(fetching(None)),
        ];
        for run in not_asked {
            assert_eq!(
                step(run.as_ref(), answered()),
                (run, vec![]),
                "a late answer"
            );
        }
    }

    #[test]
    fn an_end_nobody_asked_for_starts_a_crash_again_and_shows_a_failure() {
        for up in [coming_up(None), running()] {
            let crashed = step(Some(&up), Event::Ended(Ok(NodeEnd::Crashed)));
            assert_eq!(crashed, (Some(NodeRun::Starting), vec![Command::Start]));
            let outdated = Event::Ended(Ok(NodeEnd::Outdated { version: 3 }));
            let adopted = step(Some(&up), outdated);
            assert_eq!(adopted, (Some(NodeRun::Starting), vec![Command::Start]));
            let (run, commands) = step(Some(&up), Event::Ended(Ok(failed())));
            let said = Phrase::as_is("its log does not read");
            let log = Some(PathBuf::from("/w/service.log"));
            assert_eq!(run, Some(NodeRun::Failed { said, log }));
            assert_eq!(commands, vec![]);
            let stopped_outside = step(Some(&up), Event::Ended(Ok(NodeEnd::Asked)));
            assert_eq!(stopped_outside, (Some(NodeRun::Stopped), vec![]));
        }
    }

    #[test]
    fn a_node_read_answering_is_watched_where_it_was_down_and_never_started() {
        let failed = NodeRun::Failed {
            said: Phrase::as_is("its port is held"),
            log: None,
        };
        let answers = || Event::Answers(Some(started().address));
        for down in [NodeRun::Stopped, failed] {
            let read = step(Some(&down), answers());
            assert_eq!(read, (Some(coming_up(None)), vec![Command::Watch, ask()]));
            let still_down = step(Some(&down), Event::Answers(None));
            assert_eq!(still_down, (Some(down), vec![]));
        }
        let on_their_way = [
            None,
            Some(NodeRun::Starting),
            Some(running()),
            Some(stopping(Why::User)),
            Some(fetching(None)),
        ];
        for run in on_their_way {
            assert_eq!(step(run.as_ref(), answers()), (run, vec![]));
        }
    }

    #[test]
    fn a_ducktape_of_its_own_starts_a_node_that_failed_without_one_and_moves_no_other() {
        let without = NodeRun::Failed {
            said: Phrase::as_is("it does not run protocol 4"),
            log: None,
        };
        let started = step(Some(&without), Event::Given);
        assert_eq!(started, (Some(NodeRun::Starting), vec![Command::StartAnew]));
        let unmoved = [
            coming_up(None),
            running(),
            stopping(Why::User),
            NodeRun::Stopped,
        ];
        for run in unmoved {
            assert_eq!(step(Some(&run), Event::Given), (Some(run), vec![]));
        }
    }

    #[test]
    fn an_end_the_app_asked_for_is_its_stops_answer_and_follows_why_it_asked() {
        let ended = || Event::StopAnswered(Ok(()));
        let by_person = step(Some(&stopping(Why::User)), ended());
        assert_eq!(by_person, (Some(NodeRun::Stopped), vec![]));
        let restarted = step(Some(&stopping(Why::Restart)), ended());
        assert_eq!(restarted, (Some(NodeRun::Starting), vec![Command::Start]));
        let removed = step(Some(&stopping(Why::Remove)), ended());
        assert_eq!(removed, (None, vec![Command::Removed(Ok(()))]));
        let ends = [Ok(NodeEnd::Asked), Ok(NodeEnd::Crashed), Ok(failed())];
        for end in ends {
            let watched = step(Some(&stopping(Why::Restart)), Event::Ended(end));
            assert_eq!(watched, (Some(stopping(Why::Restart)), vec![]));
        }
    }

    #[test]
    fn the_person_stops_and_restarts_a_node_that_runs_comes_up_is_stopped_or_failed() {
        for up in [coming_up(None), running()] {
            let stop = step(Some(&up), Event::Stop);
            assert_eq!(stop, (Some(stopping(Why::User)), vec![Command::Stop]));
            let restart = step(Some(&up), Event::Restart);
            assert_eq!(restart, (Some(stopping(Why::Restart)), vec![Command::Stop]));
        }
        let again = step(Some(&NodeRun::Stopped), Event::Restart);
        assert_eq!(again, (Some(NodeRun::Starting), vec![Command::Start]));
        let failed_run = NodeRun::Failed {
            said: Phrase::as_is("refused"),
            log: None,
        };
        let stop_failed = step(Some(&failed_run), Event::Stop);
        assert_eq!(stop_failed, (Some(unheard(Why::User)), vec![Command::Stop]));
    }

    #[test]
    fn a_refused_stop_asks_the_node_whether_it_serves_and_answers_whoever_waits_on_it() {
        let said = Phrase::as_is("another process keeps this workspace");
        let refused = || Event::StopAnswered(Err(said.clone()));
        let (run, commands) = step(Some(&stopping(Why::User)), refused());
        assert_eq!(run, Some(coming_up(Some(said.clone()))));
        assert_eq!(commands, vec![ask()]);
        let running = NodeRun::Running {
            address: started().address,
            refused: Some(said.clone()),
        };
        let answered = Event::Served(Some(started().address));
        assert_eq!(step(run.as_ref(), answered), (Some(running), vec![]));
        let (_, commands) = step(Some(&stopping(Why::Remove)), refused());
        assert_eq!(commands, vec![ask(), Command::Removed(Err(said.clone()))]);
        let (_, commands) = step(Some(&stopping(Why::Restart)), refused());
        assert_eq!(commands, vec![ask(), Command::Tell(Err(said.clone()))]);
        let (run, commands) = step(Some(&unheard(Why::Remove)), refused());
        let failed_run = NodeRun::Failed {
            said: said.clone(),
            log: None,
        };
        assert_eq!(run, Some(failed_run));
        assert_eq!(commands, vec![Command::Removed(Err(said))]);
    }

    #[test]
    fn a_founding_runs_its_node_and_adopts_one_already_running() {
        let fresh = step(None, Event::Run);
        assert_eq!(fresh, (Some(NodeRun::Starting), vec![Command::Start]));
        for up in [coming_up(None), running()] {
            let adopted = step(Some(&up), Event::Run);
            assert_eq!(adopted, (Some(NodeRun::Starting), vec![Command::Start]));
        }
        let stopped_by_person = step(Some(&stopping(Why::User)), Event::Run);
        assert_eq!(stopped_by_person, (Some(stopping(Why::Restart)), vec![]));
        let (run, commands) = step(Some(&stopping(Why::Remove)), Event::Run);
        assert_eq!(run, Some(stopping(Why::Remove)));
        assert!(matches!(commands.as_slice(), [Command::Tell(Err(_))]));
    }

    #[test]
    fn a_restart_while_it_starts_waits_for_the_start_then_stops_and_starts_it_again() {
        let (run, commands) = step(Some(&NodeRun::Starting), Event::Restart);
        assert_eq!(run, Some(unheard(Why::Restart)));
        assert_eq!(commands, vec![]);
        let asked_again = step(run.as_ref(), Event::Run);
        assert_eq!(asked_again, (Some(unheard(Why::Restart)), vec![]));
        for answer in [Ok(started()), Err(Phrase::as_is("could not read setup"))] {
            let (stopping, commands) = step(run.as_ref(), Event::Started(answer));
            assert_eq!(commands, [Command::Stop]);
            let again = step(stopping.as_ref(), Event::StopAnswered(Ok(())));
            assert_eq!(again, (Some(NodeRun::Starting), vec![Command::Start]));
        }
    }

    #[test]
    fn a_failed_node_asked_back_starts_once_renewed_whatever_the_renewal_answered() {
        let failed_run = NodeRun::Failed {
            said: Phrase::as_is("refused"),
            log: None,
        };
        let (run, commands) = step(Some(&failed_run), Event::BringBack);
        assert_eq!(commands, vec![Command::Renew]);
        let fetched = step(run.as_ref(), Event::Fetched(42));
        assert_eq!(fetched, (Some(fetching(None)), vec![]));
        let unfetched = Err(Phrase::as_is("no route to the server"));
        let renewals = [
            (Ok(Release::Placed), Command::StartAnew),
            (Ok(Release::Held), Command::Start),
            (unfetched, Command::Start),
        ];
        for (renewed, start) in renewals {
            let started = step(fetched.0.as_ref(), Event::Renewed(renewed));
            assert_eq!(started, (Some(NodeRun::Starting), vec![start]));
        }
    }

    #[test]
    fn a_node_asked_back_before_it_answers_is_ended_once_renewed_unless_it_answers_meanwhile() {
        let silent = || Some(started().address);
        let (run, commands) = step(Some(&coming_up(None)), Event::BringBack);
        assert_eq!(commands, vec![Command::Renew]);
        let fetched = step(run.as_ref(), Event::Fetched(42));
        assert_eq!(fetched, (Some(fetching(silent())), vec![]));
        let unfetched = Err(Phrase::as_is("no route to the server"));
        for renewed in [Ok(Release::Placed), Ok(Release::Held), unfetched] {
            let ends = step(fetched.0.as_ref(), Event::Renewed(renewed));
            assert_eq!(ends, (Some(stopping(Why::Restart)), vec![Command::Stop]));
        }
        let by_another = step(fetched.0.as_ref(), Event::Served(None));
        assert_eq!(by_another, (Some(fetching(silent())), vec![]));
        let answered = step(fetched.0.as_ref(), Event::Served(silent()));
        assert_eq!(answered, (Some(running()), vec![Command::RenewNoMore]));
    }

    #[test]
    fn a_stopped_node_asked_back_starts_as_it_is_and_one_on_its_way_is_left_to_it() {
        let asked = step(Some(&NodeRun::Stopped), Event::BringBack);
        assert_eq!(asked, (Some(NodeRun::Starting), vec![Command::Start]));
        let on_their_way = [
            NodeRun::Starting,
            running(),
            stopping(Why::User),
            fetching(None),
            fetching(Some(started().address)),
        ];
        for run in on_their_way {
            assert_eq!(step(Some(&run), Event::BringBack), (Some(run), vec![]));
        }
        for late in [Event::Fetched(43), Event::Renewed(Ok(Release::Placed))] {
            assert_eq!(step(Some(&running()), late), (Some(running()), vec![]));
        }
    }

    #[test]
    fn a_removal_always_asks_the_workspaces_hold_through_stop() {
        let silent = fetching(Some(started().address));
        for up in [coming_up(None), running(), silent] {
            let removal = step(Some(&up), Event::Remove);
            assert_eq!(removal, (Some(stopping(Why::Remove)), vec![Command::Stop]));
        }
        let failed_run = NodeRun::Failed {
            said: Phrase::as_is("refused"),
            log: None,
        };
        let renewing = fetching(None);
        let at_rest = [
            None,
            Some(&NodeRun::Stopped),
            Some(&failed_run),
            Some(&renewing),
        ];
        for run in at_rest {
            let removal = step(run, Event::Remove);
            assert_eq!(removal, (Some(unheard(Why::Remove)), vec![Command::Stop]));
        }
    }

    #[test]
    fn removing_during_launch_waits_for_start_then_stops_even_a_partial_launch() {
        let (run, commands) = step(Some(&NodeRun::Starting), Event::Remove);
        assert_eq!(run, Some(unheard(Why::Remove)));
        assert!(matches!(commands.as_slice(), [Command::Tell(Err(_))]));
        for answer in [Ok(started()), Err(Phrase::as_is("could not read setup"))] {
            let (stopping, commands) = step(run.as_ref(), Event::Started(answer));
            assert_eq!(commands, [Command::Stop]);
            let removed = step(stopping.as_ref(), Event::StopAnswered(Ok(())));
            assert_eq!(removed, (None, vec![Command::Removed(Ok(()))]));
        }
    }

    #[test]
    fn a_node_whose_workspace_was_deleted_is_kept_no_more_and_never_started_again() {
        let unstopped = NodeRun::Running {
            address: started().address,
            refused: Some(Phrase::as_is("still running")),
        };
        for run in [Some(unstopped), Some(stopping(Why::Remove)), None] {
            assert_eq!(step(run.as_ref(), Event::Gone), (None, vec![]));
        }
        let crashed = step(None, Event::Ended(Ok(NodeEnd::Crashed)));
        assert_eq!(crashed, (None, vec![]));
    }
}

#[cfg(test)]
#[path = "local_nodes_played.rs"]
pub(super) mod played;
