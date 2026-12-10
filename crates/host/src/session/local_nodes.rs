//! This computer's nodes as the app keeps them: each workspace's node started apart from the app,
//! watched to its end, and started again or left stopped by why it ended.
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use futures::StreamExt as _;
use futures::channel::{mpsc, oneshot};
use gpui_kit::{App, Context, Entity, Global, Task};

use super::{Prefs, Slice, spawn_on_runtime};
use crate::contract::{Kept, LocalNode, NodeEnd, Started};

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
        refused: Option<String>,
    },
    /// Asked to stop, for `why`; `address` where it was heard running, none where it was not.
    Stopping { address: Option<String>, why: Why },
    /// Stopped by the person; it stays stopped until they start it.
    Stopped,
    /// Ended on an error, said here, with the log the node wrote.
    Failed { said: String, log: Option<PathBuf> },
}

/// What Settings shows of this computer's nodes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LocalNodesShown {
    /// Each node whose workspace holds a network, by that network's name and founding time.
    pub of_network: BTreeMap<(String, u64), (PathBuf, NodeRun)>,
    /// Whether the OS opens the app at login, as last read or set.
    pub login: Option<Result<bool, String>>,
}

/// What moves a workspace's node.
#[derive(Debug)]
pub enum Event {
    /// The workspace was found at launch, stopped by the person or not.
    Found { stopped: bool },
    /// A founding asks for the release's node to run there.
    Run,
    /// `start` answered.
    Started(Result<Started, String>),
    /// `watch` answered: the node ended.
    Ended(Result<NodeEnd, String>),
    /// `stop` answered: the node has ended, or why it was not stopped.
    StopAnswered(Result<(), String>),
    /// The person stops it.
    Stop,
    /// The person starts it again.
    Restart,
    /// Its network is being removed from this computer.
    Remove,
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
    Tell(Result<Started, String>),
    /// Tell whoever removes it that it is gone, or why not.
    Removed(Result<(), String>),
}

type Next = (Option<NodeRun>, Vec<Command>);

pub fn step(run: Option<&NodeRun>, event: Event) -> Next {
    match event {
        Event::Found { stopped } => found(run, stopped),
        Event::Run => asked_to_run(run),
        Event::Started(started) => started_with(run, started),
        Event::Ended(end) => ended(run, end),
        Event::StopAnswered(answer) => stop_answered(run, answer),
        Event::Stop => asked_to_stop(run),
        Event::Restart => asked_to_restart(run),
        Event::Remove => asked_to_remove(run),
    }
}

fn unmoved(run: Option<&NodeRun>) -> Next {
    (run.cloned(), Vec::new())
}

fn starting(forget_stop: bool) -> Next {
    let mut commands = Vec::new();
    if forget_stop {
        commands.push(Command::KeepStopped(false));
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

fn found(run: Option<&NodeRun>, stopped: bool) -> Next {
    match (run, stopped) {
        (None, true) => (Some(NodeRun::Stopped), Vec::new()),
        (None, false) => starting(false),
        (Some(_), _) => unmoved(run),
    }
}

fn asked_to_run(run: Option<&NodeRun>) -> Next {
    match run {
        None | Some(NodeRun::Stopped) | Some(NodeRun::Failed { .. }) => starting(true),
        Some(NodeRun::Running { address, .. }) => stopping(Some(address.clone()), Why::Update),
        Some(NodeRun::Stopping {
            why: Why::Remove, ..
        }) => (run.cloned(), vec![Command::Tell(Err(REMOVING.to_owned()))]),
        Some(NodeRun::Stopping { address, .. }) => {
            let address = address.clone();
            let why = Why::Update;
            (Some(NodeRun::Stopping { address, why }), Vec::new())
        }
        Some(NodeRun::Starting) => unmoved(run),
    }
}

fn started_with(run: Option<&NodeRun>, started: Result<Started, String>) -> Next {
    let was_starting = run == Some(&NodeRun::Starting);
    if !was_starting {
        return (run.cloned(), vec![Command::Tell(started)]);
    }
    match started {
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

fn ended(run: Option<&NodeRun>, end: Result<NodeEnd, String>) -> Next {
    match run {
        Some(NodeRun::Running { .. }) => ended_unasked(end),
        None
        | Some(NodeRun::Starting)
        | Some(NodeRun::Stopping { .. })
        | Some(NodeRun::Stopped)
        | Some(NodeRun::Failed { .. }) => unmoved(run),
    }
}

fn ended_unasked(end: Result<NodeEnd, String>) -> Next {
    match end {
        Ok(NodeEnd::Crashed) => starting(false),
        Ok(NodeEnd::Asked) => (Some(NodeRun::Stopped), vec![Command::KeepStopped(true)]),
        Ok(NodeEnd::Failed { said, log }) => {
            let failed = NodeRun::Failed {
                said,
                log: Some(log),
            };
            (Some(failed), Vec::new())
        }
        Err(said) => (Some(NodeRun::Failed { said, log: None }), Vec::new()),
    }
}

fn ended_as_asked(why: Why) -> Next {
    match why {
        Why::User => (Some(NodeRun::Stopped), vec![Command::KeepStopped(true)]),
        Why::Restart | Why::Update => starting(false),
        Why::Remove => (None, vec![Command::Removed(Ok(()))]),
    }
}

fn stop_answered(run: Option<&NodeRun>, answer: Result<(), String>) -> Next {
    let Some(NodeRun::Stopping { address, why }) = run else {
        return unmoved(run);
    };
    let Err(said) = answer else {
        return ended_as_asked(*why);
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
        Why::Update => vec![Command::Tell(Err(said))],
        Why::User | Why::Restart => Vec::new(),
    };
    (Some(back), commands)
}

fn asked_to_stop(run: Option<&NodeRun>) -> Next {
    match run {
        Some(NodeRun::Running { address, .. }) => stopping(Some(address.clone()), Why::User),
        Some(NodeRun::Failed { .. }) => stopping(None, Why::User),
        None
        | Some(NodeRun::Starting)
        | Some(NodeRun::Stopping { .. })
        | Some(NodeRun::Stopped) => unmoved(run),
    }
}

fn asked_to_restart(run: Option<&NodeRun>) -> Next {
    match run {
        Some(NodeRun::Running { address, .. }) => stopping(Some(address.clone()), Why::Restart),
        Some(NodeRun::Stopped) | Some(NodeRun::Failed { .. }) => starting(true),
        None | Some(NodeRun::Starting) | Some(NodeRun::Stopping { .. }) => unmoved(run),
    }
}

fn asked_to_remove(run: Option<&NodeRun>) -> Next {
    match run {
        None | Some(NodeRun::Stopped) | Some(NodeRun::Failed { .. }) => stopping(None, Why::Remove),
        Some(NodeRun::Running { address, .. }) => stopping(Some(address.clone()), Why::Remove),
        Some(NodeRun::Stopping { address, why }) => {
            let removing = NodeRun::Stopping {
                address: address.clone(),
                why: Why::Remove,
            };
            let commands = match why {
                Why::Update => vec![Command::Tell(Err(REMOVING.to_owned()))],
                Why::User | Why::Restart | Why::Remove => Vec::new(),
            };
            (Some(removing), commands)
        }
        Some(NodeRun::Starting) => {
            let said = "its node is still starting; remove it once it runs".to_owned();
            (run.cloned(), vec![Command::Removed(Err(said))])
        }
    }
}

const REMOVING: &str = "its network is being removed from this computer";

/// A removal asked from outside the app's entities: its workspace and who hears it is done.
struct Removal {
    workspace: PathBuf,
    done: oneshot::Sender<Result<(), String>>,
}

static REMOVALS: OnceLock<mpsc::UnboundedSender<Removal>> = OnceLock::new();

pub async fn removed(workspace: PathBuf) -> Result<(), String> {
    let Some(removals) = REMOVALS.get() else {
        return Err("this app keeps no nodes".to_owned());
    };
    let (done, hearing) = oneshot::channel();
    let removal = Removal { workspace, done };
    let sent = removals.unbounded_send(removal);
    sent.map_err(|_| "the app's nodes are gone".to_owned())?;
    hearing
        .await
        .map_err(|_| "the app's nodes are gone".to_owned())?
}

struct NodesOfThisApp(Entity<LocalNodes>);

impl Global for NodesOfThisApp {}

pub struct LocalNodes {
    runs: BTreeMap<PathBuf, NodeRun>,
    telling: BTreeMap<PathBuf, Vec<oneshot::Sender<Result<Started, String>>>>,
    removing: BTreeMap<PathBuf, Vec<oneshot::Sender<Result<(), String>>>>,
    watching: BTreeMap<PathBuf, Task<()>>,
    calls: BTreeMap<PathBuf, Task<()>>,
    networks: BTreeMap<PathBuf, (String, u64)>,
    login: Option<Result<bool, String>>,
    login_call: Option<Task<()>>,
    rereading: Option<Task<()>>,
    prefs: Entity<Slice<Prefs>>,
    _launch: Option<Task<()>>,
    _removals: Option<Task<()>>,
}

impl LocalNodes {
    pub fn new(prefs: Entity<Slice<Prefs>>, cx: &mut Context<Self>) -> Self {
        let mut nodes = Self {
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
            _launch: None,
            _removals: None,
        };
        let Some(local) = crate::contract::os().local_node() else {
            return nodes;
        };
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
    ) -> oneshot::Receiver<Result<Started, String>> {
        let (told, hearing) = oneshot::channel();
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

    pub fn answer_login(&mut self, open_at_login: bool, cx: &mut Context<Self>) {
        self.prefs
            .update(cx, |prefs, cx| prefs.set_login_asked(true, cx));
        if open_at_login {
            self.set_login(true, cx);
        }
        cx.notify();
    }

    pub fn login(&self) -> Option<&Result<bool, String>> {
        self.login.as_ref()
    }

    pub fn reread(&mut self, cx: &mut Context<Self>) {
        self.read_login(cx);
        let Some(local) = crate::contract::os().local_node() else {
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
        let Removal { workspace, done } = removal;
        self.removing
            .entry(workspace.clone())
            .or_default()
            .push(done);
        self.heard(workspace, Event::Remove, cx);
    }

    fn found(&mut self, kept: Result<Vec<Kept>, String>, cx: &mut Context<Self>) {
        let Ok(kept) = kept else {
            return;
        };
        self.networks = networks_of(&kept);
        for one in kept {
            let stopped = one.stopped;
            self.heard(one.workspace, Event::Found { stopped }, cx);
        }
    }

    fn heard(&mut self, workspace: PathBuf, event: Event, cx: &mut Context<Self>) {
        let (next, commands) = step(self.runs.get(&workspace), event);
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
        }
    }

    fn start(&mut self, workspace: &Path, cx: &mut Context<Self>) {
        let Some(local) = crate::contract::os().local_node() else {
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
        let Some(local) = crate::contract::os().local_node() else {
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
        let Some(local) = crate::contract::os().local_node() else {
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
        let Some(local) = crate::contract::os().local_node() else {
            return;
        };
        let keeping = local.keep_stopped(workspace.to_path_buf(), stopped);
        spawn_on_runtime(cx, keeping, |_, _, _| {}).detach();
    }

    fn tell(&mut self, workspace: &Path, started: Result<Started, String>) {
        let tellers = self.telling.remove(workspace).unwrap_or_default();
        for told in tellers {
            let _ = told.send(started.clone());
        }
    }

    fn answer_removal(&mut self, workspace: &Path, removed: Result<(), String>) {
        let removers = self.removing.remove(workspace).unwrap_or_default();
        for done in removers {
            let _ = done.send(removed.clone());
        }
    }
}

async fn launched(local: &'static dyn LocalNode) -> Result<Vec<Kept>, String> {
    let placed = local.fetch(std::sync::Arc::new(|_| {})).await;
    if let Err(said) = placed {
        tracing::warn!(target: "ducktape::nodes", "the release's node was not fetched: {said}");
    }
    local.workspaces().await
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

    use super::{Command, Event, NodeRun, Why, step};
    use crate::contract::{NodeEnd, Started};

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
        let refused = Err("no ducktape start".to_owned());
        let (run, commands) = step(Some(&NodeRun::Starting), Event::Started(refused.clone()));
        let said = "no ducktape start".to_owned();
        assert_eq!(run, Some(NodeRun::Failed { said, log: None }));
        assert_eq!(commands, vec![Command::Tell(refused)]);
    }

    #[test]
    fn an_end_nobody_asked_for_starts_a_crash_again_and_shows_a_failure() {
        let crashed = step(Some(&running()), Event::Ended(Ok(NodeEnd::Crashed)));
        assert_eq!(crashed, (Some(NodeRun::Starting), vec![Command::Start]));
        let (run, commands) = step(Some(&running()), Event::Ended(Ok(failed())));
        let said = "past the roll height".to_owned();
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
            said: "refused".to_owned(),
            log: None,
        };
        let stop_failed = step(Some(&failed_run), Event::Stop);
        assert_eq!(stop_failed, (Some(unheard(Why::User)), vec![Command::Stop]));
    }

    #[test]
    fn a_refused_stop_leaves_the_node_as_heard_and_answers_whoever_waits_on_it() {
        let said = "roll keeps this workspace".to_owned();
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
        let (_, commands) = step(Some(&stopping(Why::Update)), refused());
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
    fn a_founding_runs_the_release_node_and_one_already_running_is_replaced() {
        let fresh = step(None, Event::Run);
        let commands = vec![Command::KeepStopped(false), Command::Start];
        assert_eq!(fresh, (Some(NodeRun::Starting), commands));
        let replaced = step(Some(&running()), Event::Run);
        assert_eq!(replaced, (Some(stopping(Why::Update)), vec![Command::Stop]));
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
            said: "refused".to_owned(),
            log: None,
        };
        for run in [None, Some(&NodeRun::Stopped), Some(&failed_run)] {
            let removal = step(run, Event::Remove);
            assert_eq!(removal, (Some(unheard(Why::Remove)), vec![Command::Stop]));
        }
        let (run, commands) = step(Some(&NodeRun::Starting), Event::Remove);
        assert_eq!(run, Some(NodeRun::Starting));
        assert!(matches!(commands.as_slice(), [Command::Removed(Err(_))]));
    }
}
