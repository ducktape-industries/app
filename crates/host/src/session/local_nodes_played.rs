//! LocalNodes driven against a played `LocalNode`: each call it makes is recorded and waits for
//! the test to answer it, so a release's fetch, stops, place and starts are seen in turn.
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use ducktape_locale::Phrase;
use futures::channel::oneshot;
use gpui_kit::{AppContext as _, Entity, TestAppContext};

use super::super::{Prefs, Slice};
use super::{LocalNodes, NodeRun, Why};
use crate::contract::{Fetched, Kept, LocalNode, NodeEnd, Release, Started};

const ADDRESS: &str = "http://127.0.0.1:8545";
const NEVER_ANSWERED: &str = "never answered";

type Answer<T> = oneshot::Sender<Result<T, Phrase>>;

#[derive(Default)]
struct Played {
    asked: Mutex<Vec<String>>,
    fetches: Mutex<Vec<Answer<Release>>>,
    workspaces: Mutex<Vec<Answer<Vec<Kept>>>>,
    places: Mutex<Vec<Answer<()>>>,
    starts: Mutex<BTreeMap<PathBuf, Answer<Started>>>,
    stops: Mutex<BTreeMap<PathBuf, Answer<()>>>,
    watches: Mutex<Vec<Answer<NodeEnd>>>,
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

    fn asked(&self) -> Vec<String> {
        std::mem::take(&mut *self.asked.lock().unwrap())
    }

    fn fetched(&self, release: Result<Release, Phrase>) {
        let answer = self.fetches.lock().unwrap().remove(0);
        let _ = answer.send(release);
    }

    fn found(&self, kept: Vec<Kept>) {
        let answer = self.workspaces.lock().unwrap().remove(0);
        let _ = answer.send(Ok(kept));
    }

    fn placed(&self, placed: Result<(), Phrase>) {
        let answer = self.places.lock().unwrap().remove(0);
        let _ = answer.send(placed);
    }

    fn started(&self, workspace: &str) {
        let answer = self.starts.lock().unwrap().remove(Path::new(workspace));
        let _ = answer.unwrap().send(Ok(started(workspace)));
    }

    fn stopped(&self, workspace: &str, stopped: Result<(), Phrase>) {
        let answer = self.stops.lock().unwrap().remove(Path::new(workspace));
        let _ = answer.unwrap().send(stopped);
    }
}

impl LocalNode for Played {
    fn workspace(&self) -> rt::Fut<'static, Result<PathBuf, Phrase>> {
        Box::pin(std::future::ready(Err(Phrase::as_is("no founding here"))))
    }

    fn workspaces(&self) -> rt::Fut<'static, Result<Vec<Kept>, Phrase>> {
        self.ask("workspaces".to_owned());
        let (answer, asked) = oneshot::channel();
        self.workspaces.lock().unwrap().push(answer);
        waiting(asked)
    }

    fn fetch(&self, _fetching: Fetched) -> rt::Fut<'static, Result<Release, Phrase>> {
        self.ask("fetch".to_owned());
        let (answer, asked) = oneshot::channel();
        self.fetches.lock().unwrap().push(answer);
        waiting(asked)
    }

    fn place(&self) -> rt::Fut<'static, Result<(), Phrase>> {
        self.ask("place".to_owned());
        let (answer, asked) = oneshot::channel();
        self.places.lock().unwrap().push(answer);
        waiting(asked)
    }

    fn start(&self, workspace: PathBuf) -> rt::Fut<'static, Result<Started, Phrase>> {
        self.ask(format!("start {}", workspace.display()));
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

    fn stop(&self, workspace: PathBuf) -> rt::Fut<'static, Result<(), Phrase>> {
        self.ask(format!("stop {}", workspace.display()));
        let (answer, asked) = oneshot::channel();
        self.stops.lock().unwrap().insert(workspace, answer);
        waiting(asked)
    }

    fn keep_stopped(
        &self,
        workspace: PathBuf,
        stopped: bool,
    ) -> rt::Fut<'static, Result<(), Phrase>> {
        self.ask(format!("keep {} {stopped}", workspace.display()));
        Box::pin(std::future::ready(Ok(())))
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
        network: None,
        stopped,
    }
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

#[gpui_kit::test]
fn at_launch_a_new_release_is_placed_once_each_node_stopped_then_each_starts_on_it(
    cx: &mut TestAppContext,
) {
    let (played, nodes) = launched(cx);
    assert_eq!(played.asked(), ["fetch"]);
    played.fetched(Ok(Release::Fetched));
    cx.run_until_parked();
    assert_eq!(played.asked(), ["workspaces"]);
    let found = vec![kept("/a", false), kept("/b", false), kept("/c", true)];
    played.found(found);
    cx.run_until_parked();
    assert_eq!(played.asked(), ["stop /a", "stop /b"]);
    played.stopped("/a", Ok(()));
    cx.run_until_parked();
    assert!(played.asked().is_empty());
    assert_eq!(run_of(&nodes, "/a", cx), Some(NodeRun::Updating));
    played.stopped("/b", Ok(()));
    cx.run_until_parked();
    assert_eq!(played.asked(), ["place"]);
    assert_eq!(run_of(&nodes, "/c", cx), Some(NodeRun::Stopped));
    played.placed(Ok(()));
    cx.run_until_parked();
    assert_eq!(played.asked(), ["start /a", "start /b"]);
    played.started("/a");
    cx.run_until_parked();
    assert_eq!(played.asked(), ["watch /a"]);
    let running = run_of(&nodes, "/a", cx);
    assert!(
        matches!(running, Some(NodeRun::Running { .. })),
        "{running:?}"
    );
}

#[gpui_kit::test]
fn a_placement_that_fails_after_the_stop_starts_the_node_again_and_tells_the_founding(
    cx: &mut TestAppContext,
) {
    let (played, nodes) = launched(cx);
    played.fetched(Ok(Release::Placed));
    cx.run_until_parked();
    played.found(vec![kept("/a", false)]);
    cx.run_until_parked();
    assert_eq!(played.asked(), ["fetch", "workspaces", "start /a"]);
    played.started("/a");
    cx.run_until_parked();
    assert_eq!(played.asked(), ["watch /a"]);
    let unheard: Fetched = Arc::new(|_| {});
    let mut founding = nodes.update(cx, |nodes, cx| nodes.current(unheard, cx));
    cx.run_until_parked();
    assert_eq!(played.asked(), ["fetch"]);
    played.fetched(Ok(Release::Fetched));
    cx.run_until_parked();
    assert_eq!(played.asked(), ["stop /a"]);
    let stopping = NodeRun::Stopping {
        address: Some(ADDRESS.to_owned()),
        why: Why::Update,
    };
    assert_eq!(run_of(&nodes, "/a", cx), Some(stopping));
    played.stopped("/a", Ok(()));
    cx.run_until_parked();
    assert_eq!(played.asked(), ["place"]);
    let said = Phrase::as_is("no room left on the disk");
    played.placed(Err(said.clone()));
    cx.run_until_parked();
    assert_eq!(played.asked(), ["start /a"]);
    assert_eq!(run_of(&nodes, "/a", cx), Some(NodeRun::Starting));
    assert_eq!(founding.try_recv().ok().flatten(), Some(Err(said)));
}

#[gpui_kit::test]
fn a_refused_stop_leaves_the_release_unplaced_and_the_stopped_node_starts_again(
    cx: &mut TestAppContext,
) {
    let (played, nodes) = launched(cx);
    played.fetched(Ok(Release::Fetched));
    cx.run_until_parked();
    played.found(vec![kept("/a", false), kept("/b", false)]);
    cx.run_until_parked();
    let asked = played.asked();
    assert_eq!(asked, ["fetch", "workspaces", "stop /a", "stop /b"]);
    played.stopped("/a", Ok(()));
    let said = Phrase::as_is("roll keeps this workspace");
    played.stopped("/b", Err(said.clone()));
    cx.run_until_parked();
    assert_eq!(played.asked(), ["start /a"]);
    let refused = NodeRun::Failed { said, log: None };
    assert_eq!(run_of(&nodes, "/b", cx), Some(refused));
}
