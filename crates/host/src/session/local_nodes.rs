//! This computer's nodes as the app keeps them: each workspace's node started apart from the app,
//! watched to its end, and started again or left stopped by why it ended.
use ducktape_locale::{Both, Phrase, Tongue};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use futures::StreamExt as _;
use futures::channel::{mpsc, oneshot};
use gpui_kit::{App, Context, Entity, Global, Task};

use super::{Prefs, Slice, spawn_on_runtime};
use crate::contract::{Fetched, Kept, LocalNode, NodeEnd, Release, Started};

/// Why the app stopped a node, which decides what follows its end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// The person stopped it; it stays stopped.
    User,
    /// The person restarted it.
    Restart,
    /// The release's node takes its place.
    Update,
    /// Its network is being removed from this computer.
    Remove,
}

/// One workspace's node as the app last heard it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NodeRun {
    /// Being started.
    Starting,
    /// Running at `address`; `refused` says why the last stop was refused.
    Running {
        address: String,
        refused: Option<Phrase>,
    },
    /// Asked to stop, for `why`; `address` where it was heard running, none where it was not.
    Stopping { address: Option<String>, why: Why },
    /// Stopped by the person; it stays stopped until they start it.
    Stopped,
    /// Ended on an error, said here, with the log the node wrote.
    Failed { said: Phrase, log: Option<PathBuf> },
    /// Stopped for the release's node, which it starts on once that is placed.
    Updating,
}

/// What Settings shows of this computer's nodes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LocalNodesShown {
    /// Each node whose workspace holds a network, by that network's name and founding time.
    pub of_network: BTreeMap<(String, u64), (PathBuf, NodeRun)>,
    /// Whether the OS opens the app at login, as last read or set.
    pub login: Option<Result<bool, Phrase>>,
}

/// What moves a workspace's node.
#[derive(Debug)]
pub enum Event {
    /// The workspace was found at launch, stopped by the person or not.
    Found { stopped: bool },
    /// A founding asks for the release's node to run there.
    Run,
    /// `start` answered.
    Started(Result<Started, Phrase>),
    /// `watch` answered: the node ended.
    Ended(Result<NodeEnd, Phrase>),
    /// `stop` answered: the node has ended, or why it was not stopped.
    StopAnswered(Result<(), Phrase>),
    /// The person stops it.
    Stop,
    /// The person starts it again.
    Restart,
    /// Its network is being removed from this computer.
    Remove,
    /// Its workspace was deleted, whether or not the node ended.
    Gone,
    /// The release's node is fetched and waits for no node to run before it is placed.
    Replace,
    /// The release's node was placed, or will not be, so a node waiting on it starts.
    Placed,
}

/// What the app does next for a workspace's node.
#[derive(Debug, PartialEq)]
pub enum Command {
    /// Run `start`.
    Start,
    /// Run `watch` until the node ends.
    Watch,
    /// Run `stop`.
    Stop,
    /// Keep the person's stop across launches, or forget it.
    KeepStopped(bool),
    /// Tell whoever asked it to run how its start went.
    Tell(Result<Started, Phrase>),
    /// Tell whoever removes it that it is gone, or why not.
    Removed(Result<(), Phrase>),
    /// Leave the release's node unplaced: a node still runs the one in place, said here.
    Unplaced(Phrase),
}

type Next = (Option<NodeRun>, Vec<Command>);

pub fn step(run: Option<&NodeRun>, event: Event, placing: bool) -> Next {
    match event {
        Event::Found { stopped } => found(run, stopped, placing),
        Event::Run => asked_to_run(run, placing),
        Event::Started(started) => started_with(run, started, placing),
        Event::Ended(end) => ended(run, end, placing),
        Event::StopAnswered(answer) => stop_answered(run, answer, placing),
        Event::Stop => asked_to_stop(run),
        Event::Restart => asked_to_restart(run, placing),
        Event::Remove => asked_to_remove(run),
        Event::Gone => (None, Vec::new()),
        Event::Replace => release_fetched(run),
        Event::Placed => release_placed(run),
    }
}

fn unmoved(run: Option<&NodeRun>) -> Next {
    (run.cloned(), Vec::new())
}

fn starting(forget_stop: bool, placing: bool) -> Next {
    let mut commands = Vec::new();
    if forget_stop {
        commands.push(Command::KeepStopped(false));
    }
    if placing {
        return (Some(NodeRun::Updating), commands);
    }
    commands.push(Command::Start);
    (Some(NodeRun::Starting), commands)
}

fn stopping(address: Option<String>, why: Why) -> Next {
    (
        Some(NodeRun::Stopping { address, why }),
        vec![Command::Stop],
    )
}

fn found(run: Option<&NodeRun>, stopped: bool, placing: bool) -> Next {
    match (run, stopped) {
        (None, true) => (Some(NodeRun::Stopped), Vec::new()),
        (None, false) if placing => stopping(None, Why::Update),
        (None, false) => starting(false, false),
        (Some(_), _) => unmoved(run),
    }
}

fn asked_to_run(run: Option<&NodeRun>, placing: bool) -> Next {
    match run {
        None | Some(NodeRun::Stopped) | Some(NodeRun::Failed { .. }) => starting(true, placing),
        Some(NodeRun::Running { .. }) => (Some(NodeRun::Starting), vec![Command::Start]),
        Some(NodeRun::Stopping {
            why: Why::Remove, ..
        }) => (run.cloned(), vec![Command::Tell(Err(REMOVING.into()))]),
        Some(NodeRun::Stopping {
            address,
            why: Why::User,
        }) => {
            let address = address.clone();
            let why = Why::Restart;
            (Some(NodeRun::Stopping { address, why }), Vec::new())
        }
        Some(NodeRun::Stopping { .. }) | Some(NodeRun::Starting) | Some(NodeRun::Updating) => {
            unmoved(run)
        }
    }
}

fn started_with(run: Option<&NodeRun>, started: Result<Started, Phrase>, placing: bool) -> Next {
    if matches!(
        run,
        Some(NodeRun::Stopping {
            why: Why::Remove,
            ..
        })
    ) {
        let address = started.ok().map(|started| started.address);
        return stopping(address, Why::Remove);
    }
    let was_starting = run == Some(&NodeRun::Starting);
    if !was_starting {
        return (run.cloned(), vec![Command::Tell(started)]);
    }
    match started {
        Ok(started) if placing => {
            let address = Some(started.address.clone());
            let (run, mut commands) = stopping(address, Why::Update);
            commands.push(Command::Tell(Ok(started)));
            (run, commands)
        }
        Ok(started) => {
            let address = started.address.clone();
            let running = NodeRun::Running {
                address,
                refused: None,
            };
            (
                Some(running),
                vec![Command::Watch, Command::Tell(Ok(started))],
            )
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

fn ended(run: Option<&NodeRun>, end: Result<NodeEnd, Phrase>, placing: bool) -> Next {
    match run {
        Some(NodeRun::Running { .. }) => ended_unasked(end, placing),
        None
        | Some(NodeRun::Starting)
        | Some(NodeRun::Stopping { .. })
        | Some(NodeRun::Stopped)
        | Some(NodeRun::Failed { .. })
        | Some(NodeRun::Updating) => unmoved(run),
    }
}

fn ended_unasked(end: Result<NodeEnd, Phrase>, placing: bool) -> Next {
    match end {
        Ok(NodeEnd::Crashed) => starting(false, placing),
        Ok(NodeEnd::Outdated { .. }) => starting(false, placing),
        Ok(NodeEnd::Asked) => (Some(NodeRun::Stopped), vec![Command::KeepStopped(true)]),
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

fn ended_as_asked(why: Why, placing: bool) -> Next {
    match why {
        Why::User => (Some(NodeRun::Stopped), vec![Command::KeepStopped(true)]),
        Why::Restart | Why::Update => starting(false, placing),
        Why::Remove => (None, vec![Command::Removed(Ok(()))]),
    }
}

fn stop_answered(run: Option<&NodeRun>, answer: Result<(), Phrase>, placing: bool) -> Next {
    let Some(NodeRun::Stopping { address, why }) = run else {
        return unmoved(run);
    };
    let Err(said) = answer else {
        return ended_as_asked(*why, placing);
    };
    let back = match address {
        Some(address) => NodeRun::Running {
            address: address.clone(),
            refused: Some(said.clone()),
        },
        None => NodeRun::Failed {
            said: said.clone(),
            log: None,
        },
    };
    let commands = match why {
        Why::Remove => vec![Command::Removed(Err(said))],
        Why::Update => vec![Command::Tell(Err(said.clone())), Command::Unplaced(said)],
        Why::Restart => vec![Command::Tell(Err(said))],
        Why::User => Vec::new(),
    };
    (Some(back), commands)
}

fn asked_to_stop(run: Option<&NodeRun>) -> Next {
    match run {
        Some(NodeRun::Running { address, .. }) => stopping(Some(address.clone()), Why::User),
        Some(NodeRun::Failed { .. }) => stopping(None, Why::User),
        Some(NodeRun::Updating) => (Some(NodeRun::Stopped), vec![Command::KeepStopped(true)]),
        None
        | Some(NodeRun::Starting)
        | Some(NodeRun::Stopping { .. })
        | Some(NodeRun::Stopped) => unmoved(run),
    }
}

fn asked_to_restart(run: Option<&NodeRun>, placing: bool) -> Next {
    match run {
        Some(NodeRun::Running { address, .. }) => stopping(Some(address.clone()), Why::Restart),
        Some(NodeRun::Stopped) | Some(NodeRun::Failed { .. }) => starting(true, placing),
        None
        | Some(NodeRun::Starting)
        | Some(NodeRun::Stopping { .. })
        | Some(NodeRun::Updating) => unmoved(run),
    }
}

fn asked_to_remove(run: Option<&NodeRun>) -> Next {
    match run {
        None | Some(NodeRun::Stopped) | Some(NodeRun::Failed { .. }) | Some(NodeRun::Updating) => {
            stopping(None, Why::Remove)
        }
        Some(NodeRun::Running { address, .. }) => stopping(Some(address.clone()), Why::Remove),
        Some(NodeRun::Stopping { address, why }) => {
            let removing = NodeRun::Stopping {
                address: address.clone(),
                why: Why::Remove,
            };
            let commands = match why {
                Why::Update => vec![Command::Tell(Err(REMOVING.into()))],
                Why::User | Why::Restart | Why::Remove => Vec::new(),
            };
            (Some(removing), commands)
        }
        Some(NodeRun::Starting) => (
            Some(NodeRun::Stopping {
                address: None,
                why: Why::Remove,
            }),
            vec![Command::Tell(Err(REMOVING.into()))],
        ),
    }
}

fn release_fetched(run: Option<&NodeRun>) -> Next {
    match run {
        Some(NodeRun::Running { address, .. }) => stopping(Some(address.clone()), Why::Update),
        None
        | Some(NodeRun::Starting)
        | Some(NodeRun::Stopping { .. })
        | Some(NodeRun::Stopped)
        | Some(NodeRun::Failed { .. })
        | Some(NodeRun::Updating) => unmoved(run),
    }
}

fn release_placed(run: Option<&NodeRun>) -> Next {
    match run {
        Some(NodeRun::Updating) => starting(false, false),
        None
        | Some(NodeRun::Starting)
        | Some(NodeRun::Running { .. })
        | Some(NodeRun::Stopping { .. })
        | Some(NodeRun::Stopped)
        | Some(NodeRun::Failed { .. }) => unmoved(run),
    }
}

fn placing_waits_on(run: &NodeRun) -> bool {
    match run {
        NodeRun::Running { .. } | NodeRun::Starting | NodeRun::Stopping { .. } => true,
        NodeRun::Stopped | NodeRun::Failed { .. } | NodeRun::Updating => false,
    }
}

const REMOVING: Both<&str> = Both::new(
    "Its network is being removed from this computer.",
    "이 컴퓨터에서 네트워크를 제거하는 중입니다.",
);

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
        return Err(NO_LOCAL_NODE.into());
    };
    let (done, hearing) = oneshot::channel();
    let removal = Removal::End { workspace, done };
    let sent = removals.unbounded_send(removal);
    sent.map_err(|_| Phrase::from(NODES_GONE))?;
    hearing.await.map_err(|_| Phrase::from(NODES_GONE))?
}

/// Tells the app that `workspace` was deleted, so it starts no node there again.
pub fn forgotten(workspace: PathBuf) {
    if let Some(removals) = REMOVALS.get() {
        let _ = removals.unbounded_send(Removal::Gone(workspace));
    }
}

struct NodesOfThisApp(Entity<LocalNodes>);

impl Global for NodesOfThisApp {}

type Waiters = Vec<oneshot::Sender<Result<(), Phrase>>>;

/// How far the release's node is on its way to where nodes run from.
enum Current {
    /// Nothing is being fetched or placed.
    Idle,
    /// Its release.json is being read and its node fetched, for those waiting.
    Fetching(Waiters),
    /// Fetched beside the one in place; `placing` once `place` is asked, when no node runs.
    Replacing { placing: bool, waiters: Waiters },
}

pub struct LocalNodes {
    local: Option<&'static dyn LocalNode>,
    runs: BTreeMap<PathBuf, NodeRun>,
    telling: BTreeMap<PathBuf, Vec<oneshot::Sender<Result<Started, Phrase>>>>,
    removing: BTreeMap<PathBuf, Vec<oneshot::Sender<Result<(), Phrase>>>>,
    watching: BTreeMap<PathBuf, Task<()>>,
    calls: BTreeMap<PathBuf, Task<()>>,
    networks: BTreeMap<PathBuf, (String, u64)>,
    login: Option<Result<bool, Phrase>>,
    login_call: Option<Task<()>>,
    rereading: Option<Task<()>>,
    prefs: Entity<Slice<Prefs>>,
    current: Current,
    current_call: Option<Task<()>>,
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
            calls: BTreeMap::new(),
            networks: BTreeMap::new(),
            login: None,
            login_call: None,
            rereading: None,
            prefs,
            current: Current::Idle,
            current_call: None,
            _launch: None,
            _removals: None,
        };
        let Some(local) = local else {
            return nodes;
        };
        nodes.current = Current::Fetching(Vec::new());
        nodes._removals = Some(Self::hear_removals(cx));
        nodes._launch = Some(spawn_on_runtime(cx, launched(local), Self::found));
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

    pub fn asks_login(&self, prefs: &Prefs) -> bool {
        let offered = crate::contract::os().login_item().is_some();
        let running = (self.runs.values()).any(|run| matches!(run, NodeRun::Running { .. }));
        offered && running && !prefs.login_asked
    }

    pub fn shown(&self) -> LocalNodesShown {
        let of_network = self.networks.iter().filter_map(|(workspace, network)| {
            let run = self.runs.get(workspace)?;
            Some((network.clone(), (workspace.clone(), run.clone())))
        });
        LocalNodesShown {
            of_network: of_network.collect(),
            login: self.login.clone(),
        }
    }

    pub fn run(
        &mut self,
        workspace: PathBuf,
        cx: &mut Context<Self>,
    ) -> oneshot::Receiver<Result<Started, Phrase>> {
        let (told, hearing) = oneshot::channel();
        self.telling
            .entry(workspace.clone())
            .or_default()
            .push(told);
        self.heard(workspace, Event::Run, cx);
        hearing
    }

    pub fn current(
        &mut self,
        fetching: Fetched,
        cx: &mut Context<Self>,
    ) -> oneshot::Receiver<Result<(), Phrase>> {
        let (told, hearing) = oneshot::channel();
        let Some(local) = self.local else {
            let _ = told.send(Err(NO_LOCAL_NODE.into()));
            return hearing;
        };
        let waiting = match &mut self.current {
            Current::Fetching(waiters) | Current::Replacing { waiters, .. } => Some(waiters),
            Current::Idle => None,
        };
        if let Some(waiters) = waiting {
            waiters.push(told);
            return hearing;
        }
        self.current = Current::Fetching(vec![told]);
        let fetched = local.fetch(fetching);
        let took = spawn_on_runtime(cx, fetched, |this, fetched, cx| {
            this.took_release(fetched, cx);
            this.place_once_none_runs(cx);
        });
        self.current_call = Some(took);
        hearing
    }

    pub fn stop(&mut self, workspace: PathBuf, cx: &mut Context<Self>) {
        self.heard(workspace, Event::Stop, cx);
    }

    pub fn restart(&mut self, workspace: PathBuf, cx: &mut Context<Self>) {
        self.heard(workspace, Event::Restart, cx);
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
        self.read_login(cx);
        let Some(local) = self.local else {
            return;
        };
        let reading = local.workspaces();
        self.rereading = Some(spawn_on_runtime(cx, reading, |this, kept, cx| {
            if let Ok(kept) = kept {
                this.networks = networks_of(&kept);
                cx.notify();
            }
        }));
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
            Removal::Gone(workspace) => self.heard(workspace, Event::Gone, cx),
        }
    }

    fn found(&mut self, launched: Launched, cx: &mut Context<Self>) {
        let (fetched, kept) = launched;
        if let Err(said) = &fetched {
            tracing::warn!(target: "ducktape::nodes", "the release's node was not fetched: {}", said.of(Tongue::English));
        }
        self.took_release(fetched, cx);
        let kept = match kept {
            Ok(kept) => kept,
            Err(said) => return self.replaced(Err(said), cx),
        };
        self.networks = networks_of(&kept);
        for one in kept {
            let stopped = one.stopped;
            self.moved(one.workspace, Event::Found { stopped }, cx);
        }
        self.place_once_none_runs(cx);
    }

    fn took_release(&mut self, fetched: Result<Release, Phrase>, cx: &mut Context<Self>) {
        let current = std::mem::replace(&mut self.current, Current::Idle);
        let Current::Fetching(waiters) = current else {
            self.current = current;
            return;
        };
        match fetched {
            Ok(Release::Placed) => answer(waiters, Ok(())),
            Err(said) => answer(waiters, Err(said)),
            Ok(Release::Fetched) => {
                let placing = false;
                self.current = Current::Replacing { placing, waiters };
                let workspaces: Vec<PathBuf> = self.runs.keys().cloned().collect();
                for workspace in workspaces {
                    self.moved(workspace, Event::Replace, cx);
                }
            }
        }
    }

    fn place_once_none_runs(&mut self, cx: &mut Context<Self>) {
        let Current::Replacing { placing, .. } = &mut self.current else {
            return;
        };
        let asked = *placing;
        let one_runs = self.runs.values().any(placing_waits_on);
        if asked {
            return;
        }
        if one_runs {
            return;
        }
        let Some(local) = self.local else {
            return;
        };
        *placing = true;
        let placed = local.place();
        self.current_call = Some(spawn_on_runtime(cx, placed, Self::replaced));
    }

    fn replaced(&mut self, outcome: Result<(), Phrase>, cx: &mut Context<Self>) {
        let current = std::mem::replace(&mut self.current, Current::Idle);
        let Current::Replacing { waiters, .. } = current else {
            self.current = current;
            return;
        };
        answer(waiters, outcome);
        let updating = self
            .runs
            .iter()
            .filter(|(_, run)| **run == NodeRun::Updating);
        let updating: Vec<PathBuf> = updating.map(|(workspace, _)| workspace.clone()).collect();
        for workspace in updating {
            self.moved(workspace, Event::Placed, cx);
        }
    }

    fn heard(&mut self, workspace: PathBuf, event: Event, cx: &mut Context<Self>) {
        self.moved(workspace, event, cx);
        self.place_once_none_runs(cx);
    }

    fn moved(&mut self, workspace: PathBuf, event: Event, cx: &mut Context<Self>) {
        let placing = matches!(self.current, Current::Replacing { .. });
        let (next, commands) = step(self.runs.get(&workspace), event, placing);
        match next {
            Some(run) => {
                self.runs.insert(workspace.clone(), run);
            }
            None => {
                self.runs.remove(&workspace);
                self.networks.remove(&workspace);
                self.watching.remove(&workspace);
                self.calls.remove(&workspace);
                self.telling.remove(&workspace);
            }
        }
        for command in commands {
            self.perform(&workspace, command, cx);
        }
        cx.notify();
    }

    fn perform(&mut self, workspace: &Path, command: Command, cx: &mut Context<Self>) {
        match command {
            Command::Start => self.start(workspace, cx),
            Command::Watch => self.watch(workspace, cx),
            Command::Stop => self.stop_now(workspace, cx),
            Command::KeepStopped(stopped) => self.keep_stopped(workspace, stopped, cx),
            Command::Tell(started) => self.tell(workspace, started),
            Command::Removed(removed) => self.answer_removal(workspace, removed),
            Command::Unplaced(said) => self.replaced(Err(said), cx),
        }
    }

    fn start(&mut self, workspace: &Path, cx: &mut Context<Self>) {
        let Some(local) = self.local else {
            return;
        };
        let named = workspace.to_path_buf();
        let starting = local.start(named.clone());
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

    fn keep_stopped(&mut self, workspace: &Path, stopped: bool, cx: &mut Context<Self>) {
        let Some(local) = self.local else {
            return;
        };
        let keeping = local.keep_stopped(workspace.to_path_buf(), stopped);
        spawn_on_runtime(cx, keeping, |_, _, _| {}).detach();
    }

    fn tell(&mut self, workspace: &Path, started: Result<Started, Phrase>) {
        let tellers = self.telling.remove(workspace).unwrap_or_default();
        for told in tellers {
            let _ = told.send(started.clone());
        }
    }

    fn answer_removal(&mut self, workspace: &Path, removed: Result<(), Phrase>) {
        let removers = self.removing.remove(workspace).unwrap_or_default();
        for done in removers {
            let _ = done.send(removed.clone());
        }
    }
}

const NO_LOCAL_NODE: Both<&str> = Both::new(
    "This app runs no node on this computer.",
    "이 앱은 이 컴퓨터에서 노드를 돌리지 않습니다.",
);

const NODES_GONE: Both<&str> = Both::new(
    "The app stopped looking after its nodes.",
    "앱이 더 이상 노드를 돌보지 않습니다.",
);

type Launched = (Result<Release, Phrase>, Result<Vec<Kept>, Phrase>);

async fn launched(local: &'static dyn LocalNode) -> Launched {
    let unheard: Fetched = std::sync::Arc::new(|_| {});
    let fetched = local.fetch(unheard).await;
    (fetched, local.workspaces().await)
}

fn answer(waiters: Waiters, outcome: Result<(), Phrase>) {
    for told in waiters {
        let _ = told.send(outcome.clone());
    }
}

fn networks_of(kept: &[Kept]) -> BTreeMap<PathBuf, (String, u64)> {
    let held = kept.iter().filter_map(|one| {
        let network = one.network.clone()?;
        Some((one.workspace.clone(), network))
    });
    held.collect()
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::{Command, Event, Next, NodeRun, Why, placing_waits_on};
    use crate::contract::{NodeEnd, Started};
    use ducktape_locale::Phrase;

    fn step(run: Option<&NodeRun>, event: Event) -> Next {
        super::step(run, event, false)
    }

    fn placing(run: Option<&NodeRun>, event: Event) -> Next {
        super::step(run, event, true)
    }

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
            said: "past the roll height".to_owned(),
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
        assert_eq!(run, Some(running()));
        assert_eq!(commands, vec![Command::Watch, Command::Tell(Ok(started()))]);
        let refused = Err(Phrase::as_is("no ducktape start"));
        let (run, commands) = step(Some(&NodeRun::Starting), Event::Started(refused.clone()));
        let said = Phrase::as_is("no ducktape start");
        assert_eq!(run, Some(NodeRun::Failed { said, log: None }));
        assert_eq!(commands, vec![Command::Tell(refused)]);
    }

    #[test]
    fn an_end_nobody_asked_for_starts_a_crash_again_and_shows_a_failure() {
        let crashed = step(Some(&running()), Event::Ended(Ok(NodeEnd::Crashed)));
        assert_eq!(crashed, (Some(NodeRun::Starting), vec![Command::Start]));
        let outdated = Event::Ended(Ok(NodeEnd::Outdated { version: 3 }));
        let adopted = step(Some(&running()), outdated);
        assert_eq!(adopted, (Some(NodeRun::Starting), vec![Command::Start]));
        let (run, commands) = step(Some(&running()), Event::Ended(Ok(failed())));
        let said = Phrase::as_is("past the roll height");
        let log = Some(PathBuf::from("/w/service.log"));
        assert_eq!(run, Some(NodeRun::Failed { said, log }));
        assert_eq!(commands, vec![]);
        let stopped_outside = step(Some(&running()), Event::Ended(Ok(NodeEnd::Asked)));
        let kept = vec![Command::KeepStopped(true)];
        assert_eq!(stopped_outside, (Some(NodeRun::Stopped), kept));
    }

    #[test]
    fn an_end_the_app_asked_for_is_its_stops_answer_and_follows_why_it_asked() {
        let ended = || Event::StopAnswered(Ok(()));
        let by_person = step(Some(&stopping(Why::User)), ended());
        let kept = vec![Command::KeepStopped(true)];
        assert_eq!(by_person, (Some(NodeRun::Stopped), kept));
        let restarted = step(Some(&stopping(Why::Restart)), ended());
        assert_eq!(restarted, (Some(NodeRun::Starting), vec![Command::Start]));
        let updated = step(Some(&stopping(Why::Update)), ended());
        assert_eq!(updated, (Some(NodeRun::Starting), vec![Command::Start]));
        let removed = step(Some(&stopping(Why::Remove)), ended());
        assert_eq!(removed, (None, vec![Command::Removed(Ok(()))]));
        let ends = [Ok(NodeEnd::Asked), Ok(NodeEnd::Crashed), Ok(failed())];
        for end in ends {
            let watched = step(Some(&stopping(Why::Restart)), Event::Ended(end));
            assert_eq!(watched, (Some(stopping(Why::Restart)), vec![]));
        }
    }

    #[test]
    fn the_person_stops_and_restarts_a_node_and_a_stop_is_kept_until_they_start_it() {
        let stop = step(Some(&running()), Event::Stop);
        assert_eq!(stop, (Some(stopping(Why::User)), vec![Command::Stop]));
        let restart = step(Some(&running()), Event::Restart);
        assert_eq!(restart, (Some(stopping(Why::Restart)), vec![Command::Stop]));
        let again = step(Some(&NodeRun::Stopped), Event::Restart);
        let commands = vec![Command::KeepStopped(false), Command::Start];
        assert_eq!(again, (Some(NodeRun::Starting), commands));
        let failed_run = NodeRun::Failed {
            said: Phrase::as_is("refused"),
            log: None,
        };
        let stop_failed = step(Some(&failed_run), Event::Stop);
        assert_eq!(stop_failed, (Some(unheard(Why::User)), vec![Command::Stop]));
    }

    #[test]
    fn a_refused_stop_leaves_the_node_as_heard_and_answers_whoever_waits_on_it() {
        let said = Phrase::as_is("roll keeps this workspace");
        let refused = || Event::StopAnswered(Err(said.clone()));
        let (run, commands) = step(Some(&stopping(Why::User)), refused());
        let address = started().address;
        let refused_why = Some(said.clone());
        let running = NodeRun::Running {
            address,
            refused: refused_why,
        };
        assert_eq!(run, Some(running));
        assert_eq!(commands, vec![]);
        let (_, commands) = step(Some(&stopping(Why::Remove)), refused());
        assert_eq!(commands, vec![Command::Removed(Err(said.clone()))]);
        let (_, commands) = step(Some(&stopping(Why::Restart)), refused());
        assert_eq!(commands, vec![Command::Tell(Err(said.clone()))]);
        let (run, commands) = step(Some(&unheard(Why::Remove)), refused());
        let failed_run = NodeRun::Failed {
            said: said.clone(),
            log: None,
        };
        assert_eq!(run, Some(failed_run));
        assert_eq!(commands, vec![Command::Removed(Err(said))]);
    }

    #[test]
    fn a_founding_runs_the_release_node_and_adopts_one_already_running() {
        let fresh = step(None, Event::Run);
        let commands = vec![Command::KeepStopped(false), Command::Start];
        assert_eq!(fresh, (Some(NodeRun::Starting), commands));
        let adopted = step(Some(&running()), Event::Run);
        assert_eq!(adopted, (Some(NodeRun::Starting), vec![Command::Start]));
        let stopped_by_person = step(Some(&stopping(Why::User)), Event::Run);
        assert_eq!(stopped_by_person, (Some(stopping(Why::Restart)), vec![]));
        let (run, commands) = step(Some(&stopping(Why::Remove)), Event::Run);
        assert_eq!(run, Some(stopping(Why::Remove)));
        assert!(matches!(commands.as_slice(), [Command::Tell(Err(_))]));
        let (run, commands) = step(Some(&stopping(Why::Update)), Event::Remove);
        assert_eq!(run, Some(stopping(Why::Remove)));
        assert!(matches!(commands.as_slice(), [Command::Tell(Err(_))]));
    }

    #[test]
    fn a_removal_always_asks_the_workspaces_hold_through_stop() {
        let running_one = step(Some(&running()), Event::Remove);
        assert_eq!(
            running_one,
            (Some(stopping(Why::Remove)), vec![Command::Stop])
        );
        let failed_run = NodeRun::Failed {
            said: Phrase::as_is("refused"),
            log: None,
        };
        for run in [None, Some(&NodeRun::Stopped), Some(&failed_run)] {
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

    #[test]
    fn a_fetched_release_stops_each_running_node_and_starts_it_once_placed() {
        let replaced = placing(Some(&running()), Event::Replace);
        let stop = vec![Command::Stop];
        assert_eq!(replaced, (Some(stopping(Why::Update)), stop));
        let stopped = placing(Some(&stopping(Why::Update)), Event::StopAnswered(Ok(())));
        assert_eq!(stopped, (Some(NodeRun::Updating), vec![]));
        let placed = step(Some(&NodeRun::Updating), Event::Placed);
        assert_eq!(placed, (Some(NodeRun::Starting), vec![Command::Start]));
        let not_running = [
            NodeRun::Starting,
            stopping(Why::User),
            NodeRun::Stopped,
            NodeRun::Updating,
        ];
        for run in not_running {
            let unmoved = placing(Some(&run), Event::Replace);
            assert_eq!(unmoved, (Some(run), vec![]));
        }
        assert_eq!(placing(None, Event::Replace), (None, vec![]));
    }

    #[test]
    fn while_the_release_is_placed_no_node_starts_and_one_found_at_launch_is_stopped() {
        let found = placing(None, Event::Found { stopped: false });
        assert_eq!(found, (Some(unheard(Why::Update)), vec![Command::Stop]));
        let kept = placing(None, Event::Found { stopped: true });
        assert_eq!(kept, (Some(NodeRun::Stopped), vec![]));
        let crashed = placing(Some(&running()), Event::Ended(Ok(NodeEnd::Crashed)));
        assert_eq!(crashed, (Some(NodeRun::Updating), vec![]));
        let restarted = placing(Some(&NodeRun::Stopped), Event::Restart);
        let forget = || vec![Command::KeepStopped(false)];
        assert_eq!(restarted, (Some(NodeRun::Updating), forget()));
        let founding = placing(None, Event::Run);
        assert_eq!(founding, (Some(NodeRun::Updating), forget()));
        let restart_ended = placing(Some(&stopping(Why::Restart)), Event::StopAnswered(Ok(())));
        assert_eq!(restart_ended, (Some(NodeRun::Updating), vec![]));
        let (run, commands) = placing(Some(&NodeRun::Starting), Event::Started(Ok(started())));
        assert_eq!(run, Some(stopping(Why::Update)));
        assert_eq!(commands, vec![Command::Stop, Command::Tell(Ok(started()))]);
    }

    #[test]
    fn a_stop_for_the_release_refused_leaves_it_unplaced_and_one_ended_after_starts_again() {
        let said = Phrase::as_is("roll keeps this workspace");
        let refused = Event::StopAnswered(Err(said.clone()));
        let (run, commands) = placing(Some(&stopping(Why::Update)), refused);
        let address = started().address;
        let refused_why = Some(said.clone());
        let running_refused = NodeRun::Running {
            address,
            refused: refused_why,
        };
        assert_eq!(run, Some(running_refused));
        let told = vec![Command::Tell(Err(said.clone())), Command::Unplaced(said)];
        assert_eq!(commands, told);
        let after = step(Some(&stopping(Why::Update)), Event::StopAnswered(Ok(())));
        assert_eq!(after, (Some(NodeRun::Starting), vec![Command::Start]));
    }

    #[test]
    fn the_person_stops_or_removes_a_node_waiting_on_the_release() {
        let updating = Some(&NodeRun::Updating);
        let stop = placing(updating, Event::Stop);
        let kept = vec![Command::KeepStopped(true)];
        assert_eq!(stop, (Some(NodeRun::Stopped), kept));
        let removal = placing(updating, Event::Remove);
        assert_eq!(removal, (Some(unheard(Why::Remove)), vec![Command::Stop]));
        let unmoving = [Event::Restart, Event::Run];
        for event in unmoving {
            assert_eq!(placing(updating, event), (Some(NodeRun::Updating), vec![]));
        }
        let ended = placing(updating, Event::Ended(Ok(NodeEnd::Crashed)));
        assert_eq!(ended, (Some(NodeRun::Updating), vec![]));
    }

    #[test]
    fn placing_the_release_waits_on_every_node_running_starting_or_stopping() {
        let waited = [running(), NodeRun::Starting, stopping(Why::User)];
        assert!(waited.iter().all(placing_waits_on));
        let failed_run = NodeRun::Failed {
            said: Phrase::as_is("refused"),
            log: None,
        };
        let not_waited = [NodeRun::Stopped, failed_run, NodeRun::Updating];
        assert!(!not_waited.iter().any(placing_waits_on));
    }
}

#[cfg(test)]
#[path = "local_nodes_played.rs"]
mod played;
