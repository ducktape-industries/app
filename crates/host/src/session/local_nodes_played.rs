//! LocalNodes driven against a played `LocalNode`: each call it makes waits for the test to answer it, and each that
//! does more than read is recorded, so its starts, stops and what each workspace is given are seen in turn.
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use ducktape_locale::Phrase;
use futures::channel::oneshot;
use gpui_kit::{AppContext as _, Entity, TestAppContext};
use noded_client::ways;
use noded_client::wire::OnRouter;

use super::super::tests::{Heads, heads, session, source, status};
use super::super::{
    Down, Failure, KnownState, Link, Outside, Prefs, Renewal, Session, SessionState, Silence,
    Slice, StatusSource, known_networks, telling,
};
use super::{LocalNodes, NodeHere, NodeRun, Removal};
use crate::contract::{Apart, Door, Fetched, Kept, LocalNode, NodeEnd, Release, Stands, Started};
use crate::runtime::notify::CenterHandle;

const ADDRESS: &str = "http://127.0.0.1:8545";
const NEVER_ANSWERED: &str = "never answered";

type Answer<T> = oneshot::Sender<Result<T, Phrase>>;
type Looked = Vec<Result<Apart, Phrase>>;

#[derive(Default)]
pub(in crate::session) struct Played {
    asked: Mutex<Vec<String>>,
    gives: Mutex<Vec<Answer<Vec<PathBuf>>>>,
    workspaces: Mutex<Vec<Answer<Vec<Kept>>>>,
    starts: Mutex<BTreeMap<PathBuf, Answer<Started>>>,
    stops: Mutex<BTreeMap<PathBuf, Answer<()>>>,
    watches: Mutex<Vec<Answer<NodeEnd>>>,
    serving: Mutex<Vec<(String, oneshot::Sender<Option<String>>)>>,
    doors: Mutex<Vec<(String, oneshot::Sender<Option<Door>>)>>,
    renewals: Mutex<Vec<(Answer<Release>, Fetched)>>,
    looks: Mutex<Vec<oneshot::Sender<Looked>>>,
}

fn waiting<T: Send + 'static>(
    asked: oneshot::Receiver<Result<T, Phrase>>,
) -> rt::Fut<'static, Result<T, Phrase>> {
    Box::pin(async move {
        let answered = asked.await;
        answered.unwrap_or_else(|_| Err(Phrase::as_is(NEVER_ANSWERED)))
    })
}

impl Played {
    fn ask(&self, asked: String) {
        self.asked.lock().unwrap().push(asked);
    }

    pub(in crate::session) fn asked(&self) -> Vec<String> {
        std::mem::take(&mut *self.asked.lock().unwrap())
    }

    fn gave(&self, given: Result<Vec<PathBuf>, Phrase>) {
        let answer = self.gives.lock().unwrap().remove(0);
        let _ = answer.send(given);
    }

    /// Answers each read of the app's own nodes that waits.
    fn found(&self, kept: Result<Vec<Kept>, Phrase>) {
        let reads = std::mem::take(&mut *self.workspaces.lock().unwrap());
        assert!(!reads.is_empty(), "nothing read them");
        for read in reads {
            let _ = read.send(kept.clone());
        }
    }

    fn started(&self, workspace: &str) {
        let answer = self.starts.lock().unwrap().remove(Path::new(workspace));
        let _ = answer.unwrap().send(Ok(started(workspace)));
    }

    /// Each node that was asked begins to serve, and answers where it was asked.
    fn served(&self) {
        let asks = std::mem::take(&mut *self.serving.lock().unwrap());
        let mut heard = 0;
        for (address, answer) in asks {
            heard += usize::from(answer.send(Some(address)).is_ok());
        }
        assert!(heard > 0, "no node was asked");
    }

    fn stopped(&self, workspace: &str) {
        let answer = self.stops.lock().unwrap().remove(Path::new(workspace));
        let _ = answer.unwrap().send(Ok(()));
    }

    fn door_said(&self, door: Option<Door>) -> String {
        let (asked, answer) = self.doors.lock().unwrap().remove(0);
        let _ = answer.send(door);
        asked
    }

    fn ended(&self, end: NodeEnd) {
        let answer = self.watches.lock().unwrap().remove(0);
        let _ = answer.send(Ok(end));
    }

    fn fetched(&self, percent: u8) {
        let renewals = self.renewals.lock().unwrap();
        let (_, fetching) = &renewals[0];
        fetching(percent);
    }

    fn renewed(&self, renewed: Result<Release, Phrase>) {
        let (answer, _) = self.renewals.lock().unwrap().remove(0);
        let _ = answer.send(renewed);
    }

    /// Answers the newest look at the nodes the app does not run, the one that counts.
    fn looked(&self, read: Looked) {
        let looks = std::mem::take(&mut *self.looks.lock().unwrap());
        let newest = looks.into_iter().next_back().expect("nothing looked");
        let _ = newest.send(read);
    }
}

impl LocalNode for Played {
    fn workspace(&self) -> rt::Fut<'static, Result<PathBuf, Phrase>> {
        Box::pin(std::future::ready(Ok(PathBuf::from("/new"))))
    }

    fn workspaces(&self) -> rt::Fut<'static, Result<Vec<Kept>, Phrase>> {
        let (answer, asked) = oneshot::channel();
        self.workspaces.lock().unwrap().push(answer);
        waiting(asked)
    }

    fn apart(&self) -> rt::Fut<'static, Looked> {
        let (answer, asked) = oneshot::channel();
        self.looks.lock().unwrap().push(answer);
        Box::pin(async move { asked.await.unwrap_or_default() })
    }

    fn take_over(
        &self,
        workspace: PathBuf,
        fetching: Fetched,
    ) -> rt::Fut<'static, Result<Release, Phrase>> {
        self.ask(format!("take over {}", workspace.display()));
        let (answer, asked) = oneshot::channel();
        self.renewals.lock().unwrap().push((answer, fetching));
        waiting(asked)
    }

    fn fetch(
        &self,
        workspace: PathBuf,
        fetching: Fetched,
    ) -> rt::Fut<'static, Result<Release, Phrase>> {
        self.ask(format!("fetch {}", workspace.display()));
        let (answer, asked) = oneshot::channel();
        self.renewals.lock().unwrap().push((answer, fetching));
        waiting(asked)
    }

    fn give_each_its_own(&self) -> rt::Fut<'static, Result<Vec<PathBuf>, Phrase>> {
        self.ask("give".to_owned());
        let (answer, asked) = oneshot::channel();
        self.gives.lock().unwrap().push(answer);
        waiting(asked)
    }

    fn renew(
        &self,
        workspace: PathBuf,
        fetching: Fetched,
    ) -> rt::Fut<'static, Result<Release, Phrase>> {
        self.ask(format!("renew {}", workspace.display()));
        let (answer, asked) = oneshot::channel();
        self.renewals.lock().unwrap().push((answer, fetching));
        waiting(asked)
    }

    fn start(&self, workspace: PathBuf) -> rt::Fut<'static, Result<Started, Phrase>> {
        self.ask(format!("start {}", workspace.display()));
        let (answer, asked) = oneshot::channel();
        self.starts.lock().unwrap().insert(workspace, answer);
        waiting(asked)
    }

    fn start_anew(&self, workspace: PathBuf) -> rt::Fut<'static, Result<Started, Phrase>> {
        self.ask(format!("start anew {}", workspace.display()));
        let (answer, asked) = oneshot::channel();
        self.starts.lock().unwrap().insert(workspace, answer);
        waiting(asked)
    }

    fn watch(&self, workspace: PathBuf) -> rt::Fut<'static, Result<NodeEnd, Phrase>> {
        self.ask(format!("watch {}", workspace.display()));
        let (answer, asked) = oneshot::channel();
        self.watches.lock().unwrap().push(answer);
        waiting(asked)
    }

    fn serves(&self, _: PathBuf, address: String) -> rt::Fut<'static, Option<String>> {
        let (answer, asked) = oneshot::channel();
        self.serving.lock().unwrap().push((address, answer));
        Box::pin(async move { asked.await.ok().flatten() })
    }

    fn stop(&self, workspace: PathBuf) -> rt::Fut<'static, Result<(), Phrase>> {
        self.ask(format!("stop {}", workspace.display()));
        let (answer, asked) = oneshot::channel();
        self.stops.lock().unwrap().insert(workspace, answer);
        waiting(asked)
    }

    fn keep_key_untold(
        &self,
        workspace: PathBuf,
        untold: bool,
    ) -> rt::Fut<'static, Result<(), Phrase>> {
        self.ask(format!("untold {} {untold}", workspace.display()));
        Box::pin(std::future::ready(Ok(())))
    }

    fn node_key(&self, workspace: &Path) -> PathBuf {
        workspace.join("identity.key")
    }

    fn door(&self, address: String, settled: bool) -> rt::Fut<'static, Option<Door>> {
        let (answer, asked) = oneshot::channel();
        let named = format!("{address} {settled}");
        self.doors.lock().unwrap().push((named, answer));
        Box::pin(async move { asked.await.ok().flatten() })
    }
}

fn started(workspace: &str) -> Started {
    Started {
        address: ADDRESS.to_owned(),
        setup_code: None,
        workspace: PathBuf::from(workspace),
        pid: 40,
        started: true,
    }
}

fn kept(workspace: &str, stopped: bool) -> Kept {
    Kept {
        workspace: PathBuf::from(workspace),
        network: Ok(None),
        stopped,
        answers: None,
        key_untold: false,
    }
}

/// The node that was just asked to start in `workspace` starts, and serves.
fn comes_up(played: &Played, workspace: &str, cx: &mut TestAppContext) {
    played.started(workspace);
    cx.run_until_parked();
    played.served();
    cx.run_until_parked();
}

fn launched(cx: &mut TestAppContext) -> (&'static Played, Entity<LocalNodes>) {
    let played: &'static Played = Box::leak(Box::default());
    let local: &'static dyn LocalNode = played;
    let prefs = cx.new(|_| Slice::new(Prefs::load()));
    let nodes = cx.new(|cx| LocalNodes::on(Some(local), prefs, cx));
    cx.run_until_parked();
    (played, nodes)
}

fn run_of(nodes: &Entity<LocalNodes>, workspace: &str, cx: &mut TestAppContext) -> Option<NodeRun> {
    nodes.read_with(cx, |nodes, _| {
        nodes.runs().get(Path::new(workspace)).cloned()
    })
}

fn running(nodes: &Entity<LocalNodes>, workspace: &str, cx: &mut TestAppContext) -> bool {
    matches!(run_of(nodes, workspace, cx), Some(NodeRun::Running { .. }))
}

#[gpui_kit::test]
fn at_launch_each_kept_node_starts_and_is_watched_while_the_download_server_answers_nothing(
    cx: &mut TestAppContext,
) {
    let (played, nodes) = launched(cx);
    assert!(played.asked().is_empty());
    played.found(Ok(vec![kept("/a", false), kept("/b", true)]));
    cx.run_until_parked();
    assert_eq!(played.asked(), ["start /a", "give"]);
    comes_up(played, "/a", cx);
    assert_eq!(played.asked(), ["watch /a"]);
    assert!(running(&nodes, "/a", cx));
    assert_eq!(run_of(&nodes, "/b", cx), Some(NodeRun::Stopped));
    played.gave(Err(Phrase::as_is("no route to the server")));
    cx.run_until_parked();
    assert!(played.asked().is_empty());
    assert!(running(&nodes, "/a", cx));
}

#[gpui_kit::test]
fn a_workspace_that_does_not_read_is_shown_as_why_and_each_is_given_a_ducktape_one_giving_at_a_time(
    cx: &mut TestAppContext,
) {
    let (played, nodes) = launched(cx);
    let shown = |cx: &mut TestAppContext| nodes.read_with(cx, |nodes, _| nodes.shown());
    let why = Phrase::as_is("its descriptor does not read");
    let unread = Kept {
        network: Err(why.clone()),
        ..kept("/a", false)
    };
    played.found(Ok(vec![unread]));
    cx.run_until_parked();
    comes_up(played, "/a", cx);
    assert_eq!(played.asked(), ["start /a", "give", "watch /a"]);
    let unnamed = BTreeMap::from([(PathBuf::from("/a"), why)]);
    assert_eq!(shown(cx).unnamed, unnamed);

    nodes.update(cx, |nodes, cx| nodes.reread(cx));
    cx.run_until_parked();
    assert!(played.asked().is_empty(), "one giving at a time");
    let named = Kept {
        network: Ok(Some(home())),
        answers: Some(started("/a").address),
        ..kept("/a", false)
    };
    played.found(Ok(vec![named]));
    let refused = Phrase::as_is("no route to the server");
    played.gave(Err(refused.clone()));
    cx.run_until_parked();
    let read = shown(cx);
    assert_eq!(
        (read.unnamed, read.ungiven),
        (BTreeMap::new(), Some(refused))
    );
    let (workspace, _) = &read.of_network[&home()];
    assert_eq!(workspace, Path::new("/a"));

    nodes.update(cx, |nodes, cx| nodes.reread(cx));
    cx.run_until_parked();
    assert_eq!(played.asked(), ["give"]);
    played.gave(Ok(vec![PathBuf::from("/a")]));
    cx.run_until_parked();
    assert!(played.asked().is_empty(), "a node that runs was touched");
    assert_eq!(shown(cx).ungiven, None);
    assert!(running(&nodes, "/a", cx));
}

#[gpui_kit::test]
fn workspaces_that_do_not_list_are_shown_as_why_until_they_do(cx: &mut TestAppContext) {
    let (played, nodes) = launched(cx);
    let said = Phrase::as_is("/home/.ducktape/nodes: denied");
    played.found(Err(said.clone()));
    cx.run_until_parked();
    let unlisted = |cx: &mut TestAppContext| nodes.read_with(cx, |nodes, _| nodes.shown().unlisted);
    assert_eq!(unlisted(cx), Some(said));
    nodes.update(cx, |nodes, cx| nodes.reread(cx));
    cx.run_until_parked();
    played.found(Ok(Vec::new()));
    cx.run_until_parked();
    assert_eq!(unlisted(cx), None);
}

#[gpui_kit::test]
fn a_founding_in_a_folder_new_to_the_app_hears_its_node_start(cx: &mut TestAppContext) {
    let (played, nodes) = launched(cx);
    played.found(Ok(Vec::new()));
    cx.run_until_parked();
    played.asked();
    let workspace = PathBuf::from("/a");
    let mut placed = nodes.update(cx, |nodes, cx| nodes.run(workspace, Release::Placed, cx));
    cx.run_until_parked();
    assert_eq!(played.asked(), ["start /a"]);
    assert_eq!(placed.try_recv(), Ok(None));
    played.started("/a");
    cx.run_until_parked();
    assert_eq!(placed.try_recv(), Ok(Some(Ok(started("/a")))));
}

#[gpui_kit::test]
fn a_founding_on_a_newer_ducktape_restarts_the_node_waiting_there_and_hears_the_new_one(
    cx: &mut TestAppContext,
) {
    let (played, nodes) = launched(cx);
    played.found(Ok(vec![kept("/a", false)]));
    cx.run_until_parked();
    played.started("/a");
    cx.run_until_parked();
    played.asked();
    let workspace = PathBuf::from("/a");
    let mut placed = nodes.update(cx, |nodes, cx| {
        nodes.run(workspace.clone(), Release::Placed, cx)
    });
    cx.run_until_parked();
    assert_eq!(played.asked(), ["stop /a"]);
    played.ended(NodeEnd::Asked);
    played.stopped("/a");
    cx.run_until_parked();
    assert_eq!(played.asked(), ["start /a"]);
    assert_eq!(placed.try_recv(), Ok(None));
    played.started("/a");
    cx.run_until_parked();
    assert_eq!(placed.try_recv(), Ok(Some(Ok(started("/a")))));
    assert_eq!(played.asked(), ["watch /a"]);
    let mut held = nodes.update(cx, |nodes, cx| nodes.run(workspace, Release::Held, cx));
    cx.run_until_parked();
    assert_eq!(played.asked(), ["start /a"]);
    played.started("/a");
    cx.run_until_parked();
    assert_eq!(held.try_recv(), Ok(Some(Ok(started("/a")))));
}

#[gpui_kit::test]
fn a_founder_is_told_to_copy_the_nodes_key_once_and_only_when_another_computer_joins(
    cx: &mut TestAppContext,
) {
    let (played, nodes) = launched(cx);
    played.found(Ok(Vec::new()));
    cx.run_until_parked();
    assert_eq!(played.asked(), ["give"]);
    let pond = ("pond".to_owned(), 7);
    let founded = |key_untold| Kept {
        network: Ok(Some(pond.clone())),
        key_untold,
        ..kept("/a", false)
    };
    nodes.update(cx, |nodes, cx| nodes.founded("/a".into(), cx));
    cx.run_until_parked();
    assert_eq!(played.asked(), ["untold /a true"]);
    played.found(Ok(vec![founded(true), kept("/b", false)]));
    cx.run_until_parked();

    let center = CenterHandle::default();
    let told = |network: &(String, u64), members: usize, cx: &mut TestAppContext| {
        cx.update(|cx| telling::members_heard(&nodes, &center, network, members, cx));
        cx.run_until_parked();
        let center = center.lock();
        let rows = center.entries("pond#0b0b0b0b");
        rows.map(|row| row.tag.clone()).collect::<Vec<String>>()
    };
    assert!(told(&pond, 1, cx).is_empty(), "told while it is alone");
    let refounded = ("pond".to_owned(), 8);
    assert!(told(&refounded, 2, cx).is_empty(), "told of another pond");
    assert!(played.asked().is_empty());
    let row = ["node-key/pond//a/identity.key"];
    assert_eq!(told(&pond, 2, cx), row);
    assert_eq!(played.asked(), ["untold /a false"]);
    center.lock().withdraw_host(row[0]);
    assert!(told(&pond, 3, cx).is_empty(), "told twice");
    assert!(played.asked().is_empty());
}

#[gpui_kit::test]
fn a_running_node_says_what_became_of_its_routers_port_once_the_router_answered(
    cx: &mut TestAppContext,
) {
    let (played, nodes) = launched(cx);
    played.found(Ok(vec![kept("/a", false)]));
    cx.run_until_parked();
    comes_up(played, "/a", cx);
    let said = |router| {
        let door = Door {
            port: 50060,
            router,
            kept_from_beside: false,
        };
        Some(door)
    };
    let shown = |cx: &mut TestAppContext| {
        cx.run_until_parked();
        let doors = nodes.read_with(cx, |nodes, _| nodes.shown().doors);
        doors.get(Path::new("/a")).cloned()
    };
    assert_eq!(shown(cx), None);
    assert_eq!(
        played.door_said(said(OnRouter::Asking)),
        format!("{ADDRESS} false")
    );
    assert_eq!(shown(cx), said(OnRouter::Asking));
    let open = said(OnRouter::Open { port: 40001 });
    assert_eq!(played.door_said(open.clone()), format!("{ADDRESS} true"));
    assert_eq!(shown(cx), open);
    nodes.update(cx, |nodes, cx| nodes.reread(cx));
    cx.run_until_parked();
    assert_eq!(played.door_said(open.clone()), format!("{ADDRESS} false"));
    assert_eq!(shown(cx), open);
    nodes.update(cx, |nodes, cx| nodes.stop("/a".into(), cx));
    assert_eq!(shown(cx), None, "a node that stops has no way in");
}

const REFUSES: &str = "the protocol trust record could not be read or installed";
const UNFETCHED: &str = "no route to the server";
const SOMEWHERE_ELSE: &str = "http://192.0.2.7:8545";

fn home() -> (String, u64) {
    ("home-net".to_owned(), 7)
}

fn holds_home(stopped: bool) -> Kept {
    Kept {
        network: Ok(Some(home())),
        ..kept("/a", stopped)
    }
}

fn refuses_its_network() -> NodeEnd {
    NodeEnd::Failed {
        said: REFUSES.into(),
        log: PathBuf::from("/a/service.log"),
    }
}

fn failed(renewed: Option<Renewal>) -> Down {
    Down::Failed(Failure {
        said: Phrase::as_is(REFUSES),
        log: Some(PathBuf::from("/a/service.log")),
        renewed,
    })
}

fn launched_with(kept: Kept, cx: &mut TestAppContext) -> (&'static Played, Entity<LocalNodes>) {
    let (played, nodes) = launched(cx);
    cx.update(|cx| LocalNodes::keep(nodes.clone(), cx));
    played.found(Ok(vec![kept]));
    cx.run_until_parked();
    (played, nodes)
}

fn launched_with_a_node_that_refuses(
    cx: &mut TestAppContext,
) -> (&'static Played, Entity<LocalNodes>) {
    let (played, nodes) = launched_with(holds_home(false), cx);
    played.started("/a");
    cx.run_until_parked();
    played.ended(refuses_its_network());
    cx.run_until_parked();
    played.asked();
    (played, nodes)
}

fn unanswered_on(
    origin: &str,
    (network, founded): (String, u64),
    cx: &mut TestAppContext,
) -> (Entity<Session>, Heads) {
    let refused = || {
        let why = noded_client::words::own("connection refused");
        noded_client::Error::Unreachable(why)
    };
    let session = cx.update(session);
    let (source, _) = source(move |_| Err(refused()));
    let (fed, heads) = heads();
    let state = SessionState {
        connected: true,
        connected_rpc: origin.to_owned(),
        endpoint: origin.to_owned(),
        network,
        founded,
        ..SessionState::booted(&KnownState::load())
    };
    session.update(cx, |session, cx| {
        session.heads_through(fed);
        session.seed_connected(state, source, cx);
    });
    cx.run_until_parked();
    heads.fail(refused());
    cx.run_until_parked();
    (session, heads)
}

fn link(session: &Entity<Session>, cx: &mut TestAppContext) -> Link {
    session.read_with(cx, |session, _| session.get().link.clone())
}

fn press(session: &Entity<Session>, cx: &mut TestAppContext) {
    session.update(cx, |session, cx| session.poll_now(cx));
    cx.run_until_parked();
}

#[gpui_kit::test]
fn a_node_that_refuses_its_network_is_said_and_one_press_renews_it_and_opens_the_network(
    cx: &mut TestAppContext,
) {
    let (played, _nodes) = launched_with(holds_home(false), cx);
    comes_up(played, "/a", cx);
    let (session, heads) = unanswered_on(ADDRESS, home(), cx);
    assert_eq!(link(&session, cx), Link::Away(Silence::Unexplained));
    played.ended(refuses_its_network());
    cx.run_until_parked();
    assert_eq!(link(&session, cx), Link::Down(failed(None)));
    assert!(link(&session, cx).given_up());
    played.asked();

    press(&session, cx);
    assert_eq!(played.asked(), ["renew /a"]);
    played.fetched(42);
    cx.run_until_parked();
    assert_eq!(link(&session, cx), Link::Down(Down::Renewing(42)));
    press(&session, cx);
    assert!(played.asked().is_empty(), "a press asked for it twice");
    played.renewed(Ok(Release::Placed));
    cx.run_until_parked();
    assert_eq!(played.asked(), ["start anew /a"]);
    let starting = Link::Down(Down::Starting(Some(Ok(()))));
    assert_eq!(link(&session, cx), starting);
    assert!(!starting.given_up());
    played.started("/a");
    cx.run_until_parked();
    let has_yet_to_answer = Link::Down(Down::ComingUp(Some(Ok(()))));
    assert_eq!(link(&session, cx), has_yet_to_answer);
    assert!(!has_yet_to_answer.given_up());
    heads.send(9);
    cx.run_until_parked();
    assert_eq!(link(&session, cx), Link::Connected);
}

#[gpui_kit::test]
fn a_node_that_never_answers_is_said_starting_and_one_press_ends_it_for_the_newest(
    cx: &mut TestAppContext,
) {
    let (played, nodes) = launched_with(holds_home(false), cx);
    played.started("/a");
    cx.run_until_parked();
    let (session, _heads) = unanswered_on(ADDRESS, home(), cx);
    let hangs = Link::Down(Down::ComingUp(None));
    assert_eq!(link(&session, cx), hangs);
    assert!(!running(&nodes, "/a", cx), "nothing of it ever answered");
    assert_eq!(played.doors.lock().unwrap().len(), 0, "its door was asked");
    assert_eq!(hangs.lost(), None, "a node that starts is not lost");
    played.asked();

    press(&session, cx);
    assert_eq!(played.asked(), ["renew /a"]);
    played.renewed(Ok(Release::Held));
    cx.run_until_parked();
    assert_eq!(played.asked(), ["stop /a"], "a start may leave it there");
    let starting = Link::Down(Down::Starting(Some(Ok(()))));
    assert_eq!(link(&session, cx), starting);
    played.ended(NodeEnd::Asked);
    played.stopped("/a");
    cx.run_until_parked();
    assert_eq!(played.asked(), ["start /a"]);
    assert_eq!(link(&session, cx), starting);
    comes_up(played, "/a", cx);
    assert!(running(&nodes, "/a", cx));
    assert_eq!(played.door_said(None), format!("{ADDRESS} false"));

    played.ended(refuses_its_network());
    cx.run_until_parked();
    let served_since = Link::Down(failed(None));
    assert_eq!(link(&session, cx), served_since, "not as it was started");
}

#[gpui_kit::test]
fn a_node_that_answers_while_its_newest_ducktape_is_fetched_is_left_to_run(
    cx: &mut TestAppContext,
) {
    let (played, nodes) = launched_with(holds_home(false), cx);
    played.started("/a");
    cx.run_until_parked();
    let (session, _heads) = unanswered_on(ADDRESS, home(), cx);
    played.asked();
    press(&session, cx);
    assert_eq!(played.asked(), ["renew /a"]);
    played.served();
    cx.run_until_parked();
    assert!(running(&nodes, "/a", cx));
    let given_up = played.renewals.lock().unwrap()[0].0.is_canceled();
    assert!(given_up, "the download goes on");
    assert!(played.asked().is_empty(), "it was ended or started");
}

#[gpui_kit::test]
fn a_node_its_keeper_runs_again_is_running_only_once_that_one_answers(cx: &mut TestAppContext) {
    let serves = || Kept {
        answers: Some(ADDRESS.to_owned()),
        ..holds_home(false)
    };
    let (played, nodes) = launched_with(holds_home(false), cx);
    comes_up(played, "/a", cx);
    let reads = |kept: Kept, cx: &mut TestAppContext| {
        nodes.update(cx, |nodes, cx| nodes.look(cx));
        cx.run_until_parked();
        played.found(Ok(vec![kept]));
        cx.run_until_parked();
        running(&nodes, "/a", cx)
    };
    assert!(reads(serves(), cx));
    assert!(
        played.serving.lock().unwrap().is_empty(),
        "asked for nothing"
    );
    assert!(!reads(holds_home(false), cx), "it starts again");
    assert!(!reads(holds_home(false), cx));
    assert_eq!(played.serving.lock().unwrap().len(), 1, "asked twice");
    played.served();
    cx.run_until_parked();
    assert!(running(&nodes, "/a", cx));
}

#[gpui_kit::test]
fn a_node_its_person_stopped_starts_by_the_press_on_the_ducktape_it_has(cx: &mut TestAppContext) {
    let (played, _nodes) = launched_with(holds_home(true), cx);
    let (session, heads) = unanswered_on(ADDRESS, home(), cx);
    assert_eq!(link(&session, cx), Link::Down(Down::Stopped));
    played.asked();
    press(&session, cx);
    assert_eq!(played.asked(), ["start /a"]);
    let starting = Link::Down(Down::Starting(None));
    assert_eq!(link(&session, cx), starting);
    played.started("/a");
    cx.run_until_parked();
    heads.send(9);
    cx.run_until_parked();
    assert_eq!(link(&session, cx), Link::Connected);
}

#[gpui_kit::test]
fn a_node_something_else_brought_back_is_shown_running_and_watched_and_never_started(
    cx: &mut TestAppContext,
) {
    let brought_back = || Kept {
        answers: Some(ADDRESS.to_owned()),
        ..holds_home(true)
    };
    let (played, nodes) = launched_with(brought_back(), cx);
    assert_eq!(played.asked(), ["watch /a", "give"]);
    played.served();
    cx.run_until_parked();
    assert!(running(&nodes, "/a", cx));
    played.ended(NodeEnd::Asked);
    cx.run_until_parked();
    assert_eq!(run_of(&nodes, "/a", cx), Some(NodeRun::Stopped));

    let (session, heads) = unanswered_on(ADDRESS, home(), cx);
    assert_eq!(link(&session, cx), Link::Down(Down::Stopped));
    heads.send(9);
    cx.run_until_parked();
    played.found(Ok(vec![brought_back()]));
    cx.run_until_parked();
    played.served();
    cx.run_until_parked();
    assert!(running(&nodes, "/a", cx));
    assert_eq!(played.asked(), ["watch /a"]);
}

#[gpui_kit::test]
fn a_network_no_node_of_this_computer_holds_is_away_as_before_and_its_press_moves_no_node(
    cx: &mut TestAppContext,
) {
    let (played, _nodes) = launched_with_a_node_that_refuses(cx);
    let founded_again = ("home-net".to_owned(), 8);
    for (origin, network) in [(SOMEWHERE_ELSE, home()), (ADDRESS, founded_again)] {
        let (session, heads) = unanswered_on(origin, network, cx);
        assert_eq!(
            link(&session, cx),
            Link::Away(Silence::Unexplained),
            "{origin}"
        );
        heads.cut();
        cx.run_until_parked();
        let away = link(&session, cx);
        assert!(matches!(away, Link::Disconnected(_)), "{away:?}");
        press(&session, cx);
        assert!(played.asked().is_empty(), "{origin}");
        assert_eq!(
            link(&session, cx),
            Link::Away(Silence::Unexplained),
            "{origin}"
        );
    }
}

#[gpui_kit::test]
fn a_node_whose_newest_ducktape_is_not_fetched_starts_on_its_own_and_says_why_if_it_fails_again(
    cx: &mut TestAppContext,
) {
    let (played, nodes) = launched_with_a_node_that_refuses(cx);
    let down = |cx: &mut TestAppContext| {
        nodes.read_with(cx, |nodes, _| {
            nodes.shown().down.get(Path::new("/a")).cloned()
        })
    };
    assert_eq!(down(cx), Some(failed(None)));
    nodes.update(cx, |nodes, cx| nodes.bring_back("/a".into(), cx));
    cx.run_until_parked();
    assert_eq!(played.asked(), ["renew /a"]);
    played.renewed(Err(Phrase::as_is(UNFETCHED)));
    cx.run_until_parked();
    assert_eq!(played.asked(), ["start /a"]);
    let unfetched = || Some(Err(Phrase::as_is(UNFETCHED)));
    played.started("/a");
    cx.run_until_parked();
    assert_eq!(down(cx), Some(Down::ComingUp(unfetched())));
    played.ended(refuses_its_network());
    cx.run_until_parked();
    assert_eq!(down(cx), Some(failed(unfetched())));
}

#[gpui_kit::test]
fn a_node_removed_while_its_newest_ducktape_is_fetched_waits_for_no_download(
    cx: &mut TestAppContext,
) {
    let (played, nodes) = launched_with_a_node_that_refuses(cx);
    nodes.update(cx, |nodes, cx| nodes.bring_back("/a".into(), cx));
    cx.run_until_parked();
    assert_eq!(played.asked(), ["renew /a"]);
    let (done, mut removed) = oneshot::channel();
    let workspace = PathBuf::from("/a");
    nodes.update(cx, |nodes, cx| {
        nodes.remove(Removal::End { workspace, done }, cx)
    });
    cx.run_until_parked();
    assert_eq!(played.asked(), ["stop /a"]);
    let let_go = played.renewals.lock().unwrap()[0].0.is_canceled();
    assert!(let_go, "the download goes on");
    played.stopped("/a");
    cx.run_until_parked();
    assert_eq!(removed.try_recv(), Ok(Some(Ok(()))));
}

const OWN: &str = "/home/person/.ducktape";

fn apart(stands: Stands) -> Looked {
    vec![Ok(Apart {
        workspace: PathBuf::from(OWN),
        network: home(),
        at: "0.0.0.0:8545".parse().unwrap(),
        stands,
    })]
}

fn refused_apart() -> Looked {
    apart(Stands::Down {
        said: Some(Phrase::as_is(REFUSES)),
        log: Some(PathBuf::from("/a/service.log")),
    })
}

fn down_apart(untaken: Option<&'static str>) -> Down {
    Down::Apart(Outside {
        said: Some(Phrase::as_is(REFUSES)),
        log: Some(PathBuf::from("/a/service.log")),
        untaken: untaken.map(Phrase::as_is),
    })
}

fn launched_beside(read: Looked, cx: &mut TestAppContext) -> (&'static Played, Entity<LocalNodes>) {
    let (played, nodes) = launched(cx);
    cx.update(|cx| LocalNodes::keep(nodes.clone(), cx));
    played.found(Ok(Vec::new()));
    played.looked(read);
    cx.run_until_parked();
    assert_eq!(played.asked(), ["give"]);
    (played, nodes)
}

fn here(nodes: &Entity<LocalNodes>, cx: &mut TestAppContext) -> NodeHere {
    nodes.read_with(cx, |nodes, _| nodes.here(SOMEWHERE_ELSE, &home()))
}

#[gpui_kit::test]
fn no_node_of_a_network_is_here_only_once_the_apps_and_every_other_are_read(
    cx: &mut TestAppContext,
) {
    let (played, nodes) = launched(cx);
    assert_eq!(here(&nodes, cx), NodeHere::Unread(None));
    played.found(Ok(Vec::new()));
    cx.run_until_parked();
    assert_eq!(here(&nodes, cx), NodeHere::Unread(None));
    played.looked(Vec::new());
    cx.run_until_parked();
    assert_eq!(here(&nodes, cx), NodeHere::None);
}

#[gpui_kit::test]
fn a_node_that_does_not_read_is_never_taken_for_none(cx: &mut TestAppContext) {
    let unread = || Phrase::as_is("the folder does not open");
    let says_why = NodeHere::Unread(Some(unread()));
    let (played, nodes) = launched(cx);
    played.found(Err(unread()));
    played.looked(Vec::new());
    cx.run_until_parked();
    assert_eq!(here(&nodes, cx), says_why);

    let (played, nodes) = launched(cx);
    let unnamed = Kept {
        network: Err(unread()),
        ..kept("/a", true)
    };
    played.found(Ok(vec![unnamed]));
    played.looked(Vec::new());
    cx.run_until_parked();
    assert_eq!(here(&nodes, cx), says_why);

    let (_, nodes) = launched_beside(vec![Err(unread())], cx);
    assert_eq!(here(&nodes, cx), says_why);
}

#[gpui_kit::test]
fn a_network_may_be_forgotten_only_once_the_app_is_known_to_keep_no_node_of_it(
    cx: &mut TestAppContext,
) {
    let (network, founded) = home();
    let reached = KnownState::reached(vec![crate::backend::RecentEndpoint {
        url: SOMEWHERE_ELSE.to_owned(),
        network,
        founded,
        ..Default::default()
    }]);
    let home_net = known_networks(&reached.networks).remove(0);
    let may_forget = |nodes: &Entity<LocalNodes>, cx: &mut TestAppContext| {
        nodes.read_with(cx, |nodes, _| nodes.shown().may_forget(&home_net))
    };
    let (played, nodes) = launched(cx);
    assert!(!may_forget(&nodes, cx), "no workspace was read yet");
    played.found(Ok(vec![holds_home(true)]));
    cx.run_until_parked();
    assert!(!may_forget(&nodes, cx), "its stopped node is on no list");

    let (_, nodes) = launched_beside(refused_apart(), cx);
    assert!(may_forget(&nodes, cx), "the app keeps no such node");
    nodes.update(cx, |nodes, cx| nodes.bring_back(OWN.into(), cx));
    cx.run_until_parked();
    assert!(!may_forget(&nodes, cx), "the node becomes the app's");
}

#[gpui_kit::test]
fn the_node_a_network_was_just_founded_on_is_here_before_its_network_is_read(
    cx: &mut TestAppContext,
) {
    let (played, nodes) = launched(cx);
    played.found(Ok(vec![kept("/a", false)]));
    played.looked(Vec::new());
    cx.run_until_parked();
    comes_up(played, "/a", cx);
    let reached_at = |origin: &str, cx: &mut TestAppContext| {
        nodes.read_with(cx, |nodes, _| nodes.here(origin, &home()))
    };
    let answers = NodeHere::At(ADDRESS.to_owned());
    assert_eq!(reached_at(ADDRESS, cx), answers);
    assert_eq!(reached_at("http://localhost:8545", cx), answers);
    assert_eq!(reached_at(SOMEWHERE_ELSE, cx), NodeHere::None);
}

#[gpui_kit::test]
fn the_node_here_answers_at_its_address_while_it_runs_whoever_started_it(cx: &mut TestAppContext) {
    let answers = NodeHere::At(ADDRESS.to_owned());
    let (played, nodes) = launched_with(holds_home(false), cx);
    assert_eq!(here(&nodes, cx), NodeHere::Down);
    played.started("/a");
    cx.run_until_parked();
    assert_eq!(here(&nodes, cx), NodeHere::Down, "it has not answered yet");
    played.served();
    cx.run_until_parked();
    assert_eq!(here(&nodes, cx), answers);

    let (played, nodes) = launched_beside(apart(Stands::Runs), cx);
    assert_eq!(here(&nodes, cx), answers);
    let mut looks = |read: Looked| {
        nodes.update(cx, |nodes, cx| nodes.look_apart(cx));
        cx.run_until_parked();
        played.looked(read);
        cx.run_until_parked();
        here(&nodes, cx)
    };
    assert_eq!(looks(apart(Stands::Starts)), NodeHere::Down);
    assert_eq!(looks(apart(Stands::Runs)), answers);
    assert_eq!(looks(refused_apart()), NodeHere::Down);
    assert_eq!(looks(Vec::new()), NodeHere::None);
}

#[gpui_kit::test]
fn a_node_the_app_does_not_run_is_said_down_and_one_press_makes_it_the_apps_and_opens_the_network(
    cx: &mut TestAppContext,
) {
    let (played, nodes) = launched_beside(refused_apart(), cx);
    let (session, heads) = unanswered_on(ADDRESS, home(), cx);
    assert_eq!(link(&session, cx), Link::Down(down_apart(None)));
    assert!(link(&session, cx).given_up());
    assert!(played.asked().is_empty(), "it was touched before the press");

    press(&session, cx);
    assert_eq!(played.asked(), [format!("take over {OWN}")]);
    played.fetched(42);
    cx.run_until_parked();
    assert_eq!(link(&session, cx), Link::Down(Down::Renewing(42)));
    played.renewed(Err(Phrase::as_is(UNFETCHED)));
    cx.run_until_parked();
    assert_eq!(link(&session, cx), Link::Down(down_apart(Some(UNFETCHED))));
    nodes.update(cx, |nodes, cx| nodes.reread(cx));
    cx.run_until_parked();
    played.looked(refused_apart());
    played.found(Ok(Vec::new()));
    cx.run_until_parked();
    assert_eq!(link(&session, cx), Link::Down(down_apart(Some(UNFETCHED))));
    let mut asked = played.asked().into_iter();
    assert!(
        !asked.any(|asked| asked.starts_with("start")),
        "started as it was"
    );

    press(&session, cx);
    assert_eq!(played.asked(), [format!("take over {OWN}")]);
    played.renewed(Ok(Release::Placed));
    cx.run_until_parked();
    assert_eq!(played.asked(), [format!("start anew {OWN}")]);
    let starting = Link::Down(Down::Starting(Some(Ok(()))));
    assert_eq!(link(&session, cx), starting);
    let taken = Kept {
        network: Ok(Some(home())),
        ..kept(OWN, false)
    };
    played.found(Ok(vec![taken]));
    comes_up(played, OWN, cx);
    heads.send(9);
    cx.run_until_parked();
    assert_eq!(link(&session, cx), Link::Connected);
    played.looked(Vec::new());
    cx.run_until_parked();
    assert!(running(&nodes, OWN, cx), "a look let go of the app's node");
    let shown = nodes.read_with(cx, |nodes, _| nodes.shown());
    let (workspace, _) = &shown.of_network[&home()];
    assert_eq!(workspace, Path::new(OWN));
}

#[gpui_kit::test]
fn a_node_the_app_does_not_run_is_followed_as_it_comes_up_and_goes_down_and_never_started(
    cx: &mut TestAppContext,
) {
    let (played, nodes) = launched_beside(apart(Stands::Runs), cx);
    let (session, heads) = unanswered_on(ADDRESS, home(), cx);
    assert_eq!(link(&session, cx), Link::Away(Silence::Unexplained));
    played.looked(refused_apart());
    cx.run_until_parked();
    assert_eq!(link(&session, cx), Link::Down(down_apart(None)));
    nodes.update(cx, |nodes, cx| nodes.look_apart(cx));
    cx.run_until_parked();
    played.looked(apart(Stands::Starts));
    cx.run_until_parked();
    assert_eq!(link(&session, cx), Link::Down(down_apart(None)));
    heads.send(9);
    cx.run_until_parked();
    assert_eq!(link(&session, cx), Link::Connected);
    played.looked(apart(Stands::Runs));
    cx.run_until_parked();
    let shown = nodes.read_with(cx, |nodes, _| nodes.shown());
    assert!(shown.of_network.is_empty(), "{shown:?}");
    assert!(played.asked().iter().all(|asked| !asked.contains(OWN)));
}

#[gpui_kit::test]
fn a_node_the_app_does_not_run_is_the_networks_only_at_the_address_it_answers_at(
    cx: &mut TestAppContext,
) {
    let (played, nodes) = launched_beside(refused_apart(), cx);
    let shown = nodes.read_with(cx, |nodes, _| nodes.shown());
    assert!(shown.of_network.contains_key(&home()));
    let founded_again = ("home-net".to_owned(), 8);
    let another_port = "http://127.0.0.1:8546";
    let others = [
        (another_port, home()),
        (SOMEWHERE_ELSE, home()),
        (ADDRESS, founded_again),
    ];
    for (origin, network) in others {
        let (session, _heads) = unanswered_on(origin, network, cx);
        assert_eq!(
            link(&session, cx),
            Link::Away(Silence::Unexplained),
            "{origin}"
        );
        press(&session, cx);
        assert!(played.asked().is_empty(), "{origin}");
    }
}

struct Unopened;

impl ways::Opener for Unopened {
    fn open(&self) -> ways::Opened {
        Box::pin(async { Err(std::io::Error::other("no stream opens")) })
    }

    fn links(&self, _: bool) -> ways::Links {
        Box::pin(std::future::pending())
    }
}

#[gpui_kit::test]
fn a_node_down_after_a_run_on_another_port_is_the_networks_by_the_port_that_run_had(
    cx: &mut TestAppContext,
) {
    const NODE: [u8; 32] = [0x28; 32];
    let known_by = "http://127.0.0.1:8547";
    ways::hold(
        known_by,
        std::sync::Arc::new(Unopened),
        ways::At::Node(NODE),
    );
    let (_, nodes) = launched_beside(refused_apart(), cx);
    let down =
        |cx: &mut TestAppContext| nodes.read_with(cx, |nodes, _| nodes.down(known_by, &home()));
    assert_eq!(down(cx), None);
    ways::answers_at(NODE, ADDRESS.to_owned());
    assert_eq!(down(cx), Some(down_apart(None)));
    ways::let_go(known_by);
}

#[gpui_kit::test]
fn nodes_that_do_not_read_are_shown_as_why_and_keep_neither_the_apps_nor_another_from_it(
    cx: &mut TestAppContext,
) {
    let (played, nodes) = launched(cx);
    let why = Phrase::as_is("/Library/LaunchAgents: denied");
    let mut read = refused_apart();
    read.push(Err(why.clone()));
    played.looked(read);
    played.found(Ok(vec![kept("/a", false)]));
    cx.run_until_parked();
    assert_eq!(played.asked(), ["start /a", "give"]);
    let shown = nodes.read_with(cx, |nodes, _| nodes.shown());
    assert_eq!(shown.unlisted, Some(why));
    assert_eq!(shown.down[Path::new(OWN)], down_apart(None));
}

fn saved_home() {
    crate::backend::note_endpoint(
        crate::backend::RecentEndpoint {
            url: ADDRESS.to_owned(),
            network: "home-net".to_owned(),
            founded: 7,
            genesis: Some([0; 32]),
            signed_in: true,
        },
        None,
    );
}

#[gpui_kit::test]
fn a_saved_network_whose_node_comes_up_says_so_until_that_node_first_answers(
    cx: &mut TestAppContext,
) {
    cx.executor().allow_parking();
    saved_home();
    let (played, _nodes) = launched_with(holds_home(false), cx);
    let (answers, first) = oneshot::channel();
    let first = std::cell::RefCell::new(Some(first));
    let held: StatusSource = std::rc::Rc::new(move || {
        let first = first.borrow_mut().take().expect("it was asked twice");
        Box::pin(async move { Ok(first.await.unwrap()) })
    });
    let session = cx.update(session);
    let (fed, _heads) = heads();
    session.update(cx, |session, cx| {
        session.heads_through(fed);
        session.connect_through(ADDRESS.to_owned(), held, cx)
    });
    cx.run_until_parked();
    let unheard = link(&session, cx);
    assert_eq!(unheard, Link::Unheard, "it may have run all along");
    played.started("/a");
    cx.run_until_parked();
    assert_eq!(link(&session, cx), Link::Down(Down::ComingUp(None)));
    played.served();
    let status = crate::backend::NodeStatus {
        network: "home-net".to_owned(),
        time: 7,
        ..status(9)
    };
    assert!(answers.send(status).is_ok(), "nobody waits for its answer");
    cx.run_until_parked();
    assert_eq!(link(&session, cx), Link::Connected);
}

#[gpui_kit::test]
fn a_saved_network_whose_node_is_down_says_so_while_its_address_only_hangs(
    cx: &mut TestAppContext,
) {
    cx.executor().allow_parking();
    saved_home();
    let (played, _nodes) = launched_beside(apart(Stands::Runs), cx);
    let session = cx.update(session);
    let never: StatusSource = std::rc::Rc::new(|| Box::pin(std::future::pending()));
    session.update(cx, |session, cx| {
        session.connect_through(ADDRESS.to_owned(), never, cx)
    });
    cx.run_until_parked();
    assert_eq!(link(&session, cx), Link::Unheard);
    played.looked(refused_apart());
    cx.run_until_parked();
    assert_eq!(link(&session, cx), Link::Down(down_apart(None)));
    press(&session, cx);
    assert_eq!(played.asked(), [format!("take over {OWN}")]);
}
