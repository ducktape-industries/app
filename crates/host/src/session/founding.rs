//! Founding a network from this app, drawn from the founding its node runs and shows: where the node
//! runs, its install, the setup channel watched, each thing the founding waits on answered, and, where
//! the node is another computer's, the founder's recovery words, kept here until the account holds them.

use ducktape_locale::{Both, Phrase, Tongue, phrase};
use std::sync::Arc;

use super::account::Secret;
use super::{
    Account, AccountEvent, GivenUp, Identified, Link, Screen, Session, SessionState, Slice,
    Teardown, TeardownEvent, on_runtime, spawn_on_runtime,
};
use crate::backend::address_client;
use crate::backend::founding::{founder_key, held_founder_key};
use crate::contract::{Fetched, Release, Started};
use crate::teardown::{Found, Over};
use ducktape_founding::opening::{Arrival, Lookup, Opening};
use ducktape_founding::{self as founding, Consent, Next, Said};
use gpui_kit::{Context, Entity, EventEmitter, Subscription, Task};
use node_seal::channel::Asking;
use noded_client::Signer;
pub use noded_client::wire::Waiting;
use noded_client::wire::Watching;
pub use noded_client::wire::setup::{Choice, Input, InputKind};
use noded_client::wire::setup::{Named, Reply};
use serde::{Deserialize, Serialize};

const RECORD: &str = "ducktape founding";
const INSTALL: [Both<&str>; 2] = [
    Both::new("Downloading ducktape", "ducktape를 내려받는 중"),
    Both::new(
        "Starting the node on this computer",
        "이 컴퓨터에서 노드를 켜는 중",
    ),
];
const NOT_YET: [Both<&str>; 2] = [
    Both::new(
        "ducktape isn’t downloaded yet",
        "ducktape를 아직 내려받지 못했습니다",
    ),
    Both::new(
        "The node on this computer isn’t running yet",
        "이 컴퓨터의 노드가 아직 켜지지 않았습니다",
    ),
];
const DOWNLOAD_STEP: usize = 0;
const RUN_STEP: usize = 1;

pub use ducktape_founding::flow::{Attached, Choosing, Course, Founded, Stage};
pub use ducktape_founding::{Unnamed, named};
pub use noded_client::wire::Setup as Heard;
pub use noded_client::wire::setup::{Part, Progress, Step};

/// The ways on and out. A node kept here that says no network may be this founding's, so its removal
/// is offered too: that sheet names the folder and asks.
pub fn courses(state: &FoundingState) -> Vec<Course> {
    let here = matches!(state.node, Found::Here(_));
    let mut courses = state.stage.courses(here, !state.error.is_empty());
    let may_be_here = matches!(state.node, Found::Unsaid(_));
    if may_be_here & (state.stage != Stage::Names) {
        courses.push(Course::Remove);
    }
    courses
}

/// What the founding and models screens draw.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FoundingState {
    pub stage: Stage,
    pub place: NodeAt,
    pub here: bool,
    pub busy: bool,
    pub error: Phrase,
    pub network: String,
    pub asking: bool,
    pub node: Found,
    pub words: WordsStand,
}

/// Where the recovery words of a founder whose node is another computer's stand.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WordsStand {
    #[default]
    Unmade,
    ToWrite,
    Written,
    PutOff,
}

/// A founding that is over, its desk opening: what its founder is owed a word on goes by where the node runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Arrived {
    pub network: String,
    pub node: Option<std::path::PathBuf>,
}

/// Where a new network's node runs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NodeAt {
    /// This computer: the app installs the node as a service.
    #[default]
    Here,
    /// Another computer's node, reached by the address and code it printed.
    Elsewhere,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Entry<'a> {
    New,
    GoOn(Option<&'a str>),
}

/// What this device keeps of a founding until it is done, so a founding left is taken up again.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Record {
    endpoint: String,
    code: String,
    consent: Option<(String, u64)>,
    #[serde(default)]
    workspace: Option<std::path::PathBuf>,
    #[serde(default)]
    keyring: Option<String>,
    #[serde(default)]
    words: Option<Words>,
}

/// The founder's recovery words, from their making until the account holds them; put off, there are none.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Words {
    phrase: Held,
    written: bool,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
struct Held(Secret);

impl std::fmt::Debug for Held {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Held")
    }
}

impl From<String> for Held {
    fn from(phrase: String) -> Self {
        Self(phrase.into())
    }
}

impl From<Held> for String {
    fn from(held: Held) -> Self {
        held.0.as_str().to_owned()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Keying {
    Found,
    ForAct,
    ForDone,
}

/// The founder's consent and the key it made.
struct Founder {
    consent: Consent,
    signer: Arc<dyn Signer>,
}

struct Catch {
    url: String,
    _catching: crate::browser::Catching,
    _landed: Task<()>,
}

pub struct Founding {
    state: FoundingState,
    screen: Entity<Slice<Screen>>,
    session: Entity<Session>,
    account: Entity<Account>,
    record: Option<Record>,
    asking: Option<Asking>,
    founder: Option<Founder>,
    opening: Option<Opening>,
    named: Option<Named>,
    names_sent: bool,
    reach: super::Reach,
    write_record: fn(Option<Record>) -> rt::Fut<'static, Result<(), Phrase>>,
    keeping: Option<Task<()>>,
    watching: Option<Task<()>>,
    call: Option<Task<()>>,
    fetching: Option<Task<()>>,
    catching: Option<Catch>,
    finding: Option<Task<()>>,
    teardown: Entity<Teardown>,
    giving_up: bool,
    _account: [Subscription; 2],
    _session: Subscription,
    _teardown: Subscription,
}

impl EventEmitter<Identified> for Founding {}

impl EventEmitter<Arrived> for Founding {}

impl Founding {
    pub fn new(
        screen: Entity<Slice<Screen>>,
        session: Entity<Session>,
        account: Entity<Account>,
        teardown: Entity<Teardown>,
        reach: super::Reach,
        cx: &mut Context<Self>,
    ) -> Self {
        let observing = cx.observe(&account, |this, account, cx| {
            let shown = this.state.words == WordsStand::ToWrite;
            let taken = shown & account.read(cx).phrase().is_none();
            if taken {
                this.words_moved(cx);
            }
            this.arrival(cx)
        });
        let written = cx.subscribe(&account, |this, _, event: &AccountEvent, cx| {
            if matches!(event, AccountEvent::WordsWritten) {
                this.words_written(cx);
            }
        });
        let hearing = cx.observe(&session, |this, _, cx| this.arrival(cx));
        let ending = cx.subscribe(&teardown, |this, _, event, cx| {
            this.teardown_said(*event, cx)
        });
        Self {
            state: FoundingState::default(),
            screen,
            session,
            account,
            record: None,
            asking: None,
            founder: None,
            opening: None,
            named: None,
            names_sent: false,
            reach,
            write_record: |record| Box::pin(keep(record)),
            keeping: None,
            watching: None,
            call: None,
            fetching: None,
            catching: None,
            finding: None,
            teardown,
            giving_up: false,
            _account: [observing, written],
            _session: hearing,
            _teardown: ending,
        }
    }

    pub fn get(&self) -> &FoundingState {
        &self.state
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn seed(&mut self, state: FoundingState, cx: &mut Context<Self>) {
        self.edit(|current| *current = state, cx);
    }

    fn edit(&mut self, edit: impl FnOnce(&mut FoundingState), cx: &mut Context<Self>) -> bool {
        super::slice::edit_compared(&mut self.state, edit, cx)
    }

    fn show(&self, screen: Screen, cx: &mut Context<Self>) {
        self.screen.update(cx, |current, cx| {
            current.set(screen, cx);
        });
    }

    fn fail(&mut self, error: impl Into<Phrase>, cx: &mut Context<Self>) {
        let error = error.into();
        self.edit(
            |state| {
                state.busy = false;
                state.error = error;
                if let Stage::Installing(steps) = &mut state.stage {
                    steps.change(|tongue, steps| {
                        for (step, not_yet) in steps.iter_mut().zip(NOT_YET) {
                            if step.progress == Progress::Running {
                                step.progress = Progress::Failed;
                                step.caption = not_yet.said(tongue).into();
                            }
                        }
                    });
                }
            },
            cx,
        );
    }

    fn begin(&mut self, cx: &mut Context<Self>) {
        self.edit(
            |state| {
                state.busy = true;
                state.error.clear();
            },
            cx,
        );
    }

    fn stage(&mut self, stage: Stage, cx: &mut Context<Self>) {
        self.edit(
            |state| {
                state.stage = stage;
                state.busy = false;
                state.error.clear();
            },
            cx,
        );
    }

    pub fn clear_error(&mut self, cx: &mut Context<Self>) {
        self.edit(|state| state.error.clear(), cx);
    }

    pub fn entry(&self) -> Entry<'_> {
        match &self.record {
            None => Entry::New,
            Some(record) => {
                let consent = record.consent.as_ref();
                Entry::GoOn(consent.map(|(network, _)| network.as_str()))
            }
        }
    }

    pub fn recall(&mut self, cx: &mut Context<Self>) {
        if self.state.stage == Stage::Closed {
            self.call = Some(spawn_on_runtime(cx, kept(), Self::recalled));
        }
    }

    fn recalled(&mut self, kept: Result<Option<Record>, Phrase>, cx: &mut Context<Self>) {
        self.call = None;
        let record = match kept {
            Ok(record) => record,
            Err(error) => {
                tracing::info!(target: "ducktape::app", error = %error.of(Tongue::English), "the founding this device keeps was not read");
                return;
            }
        };
        let stale = self.state.stage == Stage::Closed && self.record != record;
        if stale {
            self.record = record;
            cx.notify();
        }
    }

    pub fn open(&mut self, cx: &mut Context<Self>) {
        if self.state.stage != Stage::Closed {
            return self.show(Screen::Founding, cx);
        }
        self.call = Some(spawn_on_runtime(cx, kept(), Self::opened));
    }

    fn opened(&mut self, kept: Result<Option<Record>, Phrase>, cx: &mut Context<Self>) {
        self.call = None;
        self.show(Screen::Founding, cx);
        let record = match kept {
            Ok(record) => record,
            Err(error) => {
                self.ask_names(first_place(), cx);
                return self.fail(error, cx);
            }
        };
        self.record = record.clone();
        match record {
            Some(record) => self.resume(record, cx),
            None => self.ask_names(first_place(), cx),
        }
    }

    fn ask_names(&mut self, place: NodeAt, cx: &mut Context<Self>) {
        self.stage(Stage::Names, cx);
        self.edit(
            |state| {
                state.place = place;
                state.here = crate::contract::os().local_node().is_some();
            },
            cx,
        );
    }

    pub fn take(&mut self, course: Course, cx: &mut Context<Self>) {
        if !courses(&self.state).contains(&course) {
            return;
        }
        match course {
            Course::Back => self.leave(cx),
            Course::Leave => self.step_out(cx),
            Course::TryAgain => self.try_again(cx),
            Course::RetryStep | Course::StartOver => self.restart(cx),
            Course::Remove | Course::Forget => self.remove_node(course, cx),
            Course::OpenDesk => self.open_desk(cx),
            Course::WithoutWords => self.words_later(cx),
        }
    }

    fn halt(&mut self) {
        self.keeping = None;
        self.watching = None;
        self.call = None;
        self.fetching = None;
        self.catching = None;
        self.finding = None;
    }

    fn step_out(&mut self, cx: &mut Context<Self>) {
        self.halt();
        if !matches!(self.state.stage, Stage::Installing(_)) {
            return self.leave(cx);
        }
        self.stage(Stage::Names, cx);
        self.show(Screen::Connect, cx);
    }

    fn try_again(&mut self, cx: &mut Context<Self>) {
        match &self.state.stage {
            Stage::Installing(_) => self.install(cx),
            Stage::Attached(_) => self.watch_again(cx),
            Stage::Opening(_) => self.bring_back(cx),
            Stage::Closed | Stage::Names => {}
        }
    }

    fn remove_node(&mut self, course: Course, cx: &mut Context<Self>) {
        self.halt();
        self.begin(cx);
        let removes = course == Course::Remove;
        let founded = self.record.as_ref().filter(|_| removes);
        let founded = founded.and_then(|record| Some((chain_of(record)?, record.clone())));
        if let Some((chain, record)) = founded {
            return self.give_up(chain, record, cx);
        }
        let workspace = self.state.node.here();
        let write = self.write_record;
        let removing = async move {
            if removes {
                let computer = crate::contract::os().computer().ok_or_else(|| {
                    phrase(
                        "This app cannot remove a local node.",
                        "이 앱은 이 컴퓨터의 노드를 제거할 수 없습니다.",
                    )
                })?;
                let taken_off = async {
                    let Some(workspace) = workspace else {
                        return Ok(());
                    };
                    let (tells, _) = futures::channel::mpsc::unbounded();
                    let gone = computer.take_off(workspace, Over::Anything, tells).await;
                    gone.map(|_| ())
                };
                taken_off.await.map_err(|_| {
                    phrase(
                        "This computer could not delete the node's folder.",
                        "이 컴퓨터에서 노드의 폴더를 지우지 못했습니다.",
                    )
                })?;
            }
            write(None).await
        };
        self.call = Some(spawn_on_runtime(cx, removing, Self::removed));
    }

    fn give_up(&mut self, chain: crate::teardown::Chain, record: Record, cx: &mut Context<Self>) {
        self.giving_up = true;
        let founding = GivenUp {
            workspace: self.state.node.here(),
            endpoint: record.endpoint,
            keyring: record.keyring,
            signer: self.founder.as_ref().map(|founder| founder.signer.clone()),
        };
        self.teardown
            .update(cx, |teardown, cx| teardown.give_up(chain, founding, cx));
    }

    fn teardown_said(&mut self, event: TeardownEvent, cx: &mut Context<Self>) {
        if !std::mem::take(&mut self.giving_up) {
            return;
        }
        match event {
            TeardownEvent::Over => {
                self.forget(cx);
                self.removed(Ok(()), cx);
            }
            TeardownEvent::Left => {
                self.edit(|state| state.busy = false, cx);
                self.try_again(cx);
            }
        }
    }

    fn removed(&mut self, removed: Result<(), Phrase>, cx: &mut Context<Self>) {
        self.call = None;
        if let Err(error) = removed {
            return self.fail(error, cx);
        }
        self.record = None;
        self.closed(cx);
        self.ask_names(first_place(), cx);
    }

    fn found_workspace(&mut self, found: Result<Found, Phrase>, cx: &mut Context<Self>) {
        self.finding = None;
        match found {
            Ok(node) => {
                self.edit(|state| state.node = node, cx);
            }
            Err(error) => self.fail(error, cx),
        }
    }

    fn leave(&mut self, cx: &mut Context<Self>) {
        self.catching = None;
        self.closed(cx);
        self.show(Screen::Connect, cx);
    }

    fn closed(&mut self, cx: &mut Context<Self>) {
        self.named = None;
        self.founder = None;
        self.opening = None;
        self.asking = None;
        self.edit(|state| *state = FoundingState::default(), cx);
        self.account
            .update(cx, |account, cx| account.put_words_away(cx));
    }

    pub fn pick_place(&mut self, place: NodeAt, cx: &mut Context<Self>) {
        self.edit(
            |state| {
                state.place = place;
                state.error.clear();
            },
            cx,
        );
    }

    pub fn confirm(
        &mut self,
        [network, name, endpoint, code]: [String; 4],
        cx: &mut Context<Self>,
    ) {
        if self.state.busy {
            return;
        }
        let attached = self
            .waiting()
            .is_some_and(|waiting| matches!(waiting, Waiting::Details { .. }));
        let accepts = attached || self.state.stage == Stage::Names;
        if !accepts {
            return;
        }
        let named = match founding::named(&network, &name) {
            Ok(named) => named,
            Err(error) => return self.fail(error.said(), cx),
        };
        let elsewhere = !attached && self.state.place == NodeAt::Elsewhere;
        let reached = elsewhere.then(|| node_at(&endpoint, &code)).transpose();
        if let Err(error) = reached {
            return self.fail(error, cx);
        }
        let network = named.network.clone();
        self.named = Some(named);
        self.names_sent = false;
        self.edit(|state| state.network = network, cx);
        if attached {
            self.act(cx);
            return;
        }
        match elsewhere {
            true => self.attach_at(endpoint, code, None, cx),
            false => self.install(cx),
        }
    }

    fn install(&mut self, cx: &mut Context<Self>) {
        let Some(local) = crate::contract::os().local_node() else {
            return self.ask_names(NodeAt::Elsewhere, cx);
        };
        if self.state.busy {
            return;
        }
        self.stage(Stage::Installing(install_steps(0)), cx);
        self.begin(cx);
        if let Some(workspace) = self.state.node.here() {
            return self.chose(Ok(workspace), cx);
        }
        self.call = Some(spawn_on_runtime(
            cx,
            local.workspace(),
            move |this, workspace, cx| this.chose(workspace, cx),
        ));
    }

    fn chose(&mut self, workspace: Result<std::path::PathBuf, Phrase>, cx: &mut Context<Self>) {
        self.call = None;
        let workspace = match workspace {
            Ok(workspace) => workspace,
            Err(error) => return self.fail(error, cx),
        };
        let chosen = workspace.clone();
        self.edit(|state| state.node = Found::Here(chosen), cx);
        self.installed_to(DOWNLOAD_STEP, cx);
        let (told, mut heard) = futures::channel::mpsc::unbounded();
        let fetching: Fetched = Arc::new(move |percent| {
            let _ = told.unbounded_send(percent);
        });
        self.fetching = Some(cx.spawn(async move |this, cx| {
            use futures::StreamExt as _;
            while let Some(percent) = heard.next().await {
                let _ = this.update(cx, |this, cx| this.downloaded(percent, cx));
            }
        }));
        let Some(local) = crate::contract::os().local_node() else {
            return self.ask_names(NodeAt::Elsewhere, cx);
        };
        let key = crate::contract::os().would_keep_a_key();
        let given = workspace.clone();
        let fetch = async move {
            key.await.map_err(|refused| refused.sentence())?;
            local.fetch(given, fetching).await
        };
        self.call = Some(spawn_on_runtime(cx, fetch, move |this, fetched, cx| {
            this.fetched(workspace, fetched, cx)
        }));
    }

    fn downloaded(&mut self, percent: u8, cx: &mut Context<Self>) {
        self.edit(
            |state| {
                let Stage::Installing(steps) = &mut state.stage else {
                    return;
                };
                steps.change(|_, steps| {
                    if let Some(step) = steps.get_mut(DOWNLOAD_STEP) {
                        step.caption = format!("{percent}%");
                    }
                });
            },
            cx,
        );
    }

    fn installed_to(&mut self, reached: usize, cx: &mut Context<Self>) {
        self.edit(
            |state| {
                if let Stage::Installing(steps) = &mut state.stage {
                    steps.change(|_, steps| reach(steps, reached));
                }
            },
            cx,
        );
    }

    fn fetched(
        &mut self,
        workspace: std::path::PathBuf,
        fetched: Result<Release, Phrase>,
        cx: &mut Context<Self>,
    ) {
        self.call = None;
        self.fetching = None;
        let release = match fetched {
            Ok(release) => release,
            Err(error) => return self.fail(error, cx),
        };
        let Some(nodes) = super::LocalNodes::of(cx) else {
            return self.fail(no_nodes(), cx);
        };
        self.installed_to(RUN_STEP, cx);
        let running = nodes.update(cx, |nodes, cx| nodes.run(workspace, release, cx));
        self.call = Some(cx.spawn(async move |this, cx| {
            let gone = || Err(let_go());
            let started = running.await.unwrap_or_else(|_| gone());
            let _ = this.update(cx, |this, cx| this.installed(started, cx));
        }));
    }

    fn installed(&mut self, installed: Result<Started, Phrase>, cx: &mut Context<Self>) {
        self.call = None;
        let installed = match installed {
            Ok(installed) => installed,
            Err(error) => return self.fail(error, cx),
        };
        let Some(code) = installed.setup_code else {
            let founded = phrase(
                "The node installed for this founding holds a network already.",
                "새 네트워크를 만들려고 설치한 노드에 이미 네트워크가 있습니다.",
            );
            return self.fail(founded, cx);
        };
        self.installed_to(INSTALL.len(), cx);
        self.attach_at(installed.address, code, self.state.node.here(), cx);
    }

    /// Founds on the node a setup link names, or goes on there: the link says nothing of how far the founding
    /// went, so what this device keeps of it is read before anything is written.
    pub fn attach(&mut self, endpoint: String, code: String, cx: &mut Context<Self>) {
        self.halt();
        self.named = None;
        self.show(Screen::Founding, cx);
        self.call = Some(spawn_on_runtime(cx, kept(), |this, kept, cx| {
            this.linked(endpoint, code, kept, cx)
        }));
    }

    fn linked(
        &mut self,
        endpoint: String,
        code: String,
        kept: Result<Option<Record>, Phrase>,
        cx: &mut Context<Self>,
    ) {
        self.call = None;
        match kept {
            Ok(record) => {
                self.record = record;
                self.attach_at(endpoint, code, None, cx);
            }
            Err(error) => {
                self.ask_names(NodeAt::Elsewhere, cx);
                self.fail(error, cx);
            }
        }
    }

    fn attach_at(
        &mut self,
        endpoint: String,
        code: String,
        workspace: Option<std::path::PathBuf>,
        cx: &mut Context<Self>,
    ) {
        self.show(Screen::Founding, cx);
        let origin = match node_at(&endpoint, &code) {
            Ok(origin) => origin,
            Err(error) => {
                self.ask_names(NodeAt::Elsewhere, cx);
                return self.fail(error, cx);
            }
        };
        let same_founding = self.record.as_ref().is_some_and(|record| {
            let same_node = record.endpoint == origin;
            same_node & (record.code == code)
        });
        let held = self.record.clone().filter(|_| same_founding);
        let record = match held {
            Some(held) => Record { workspace, ..held },
            None => Record {
                endpoint: origin,
                code,
                consent: None,
                workspace,
                keyring: None,
                words: None,
            },
        };
        self.resume(record, cx);
    }

    fn resume(&mut self, record: Record, cx: &mut Context<Self>) {
        let asking = match founding::asking(&record.code) {
            Ok(asking) => asking,
            Err(error) => {
                self.ask_names(first_place(), cx);
                return self.fail(error, cx);
            }
        };
        self.asking = Some(asking);
        self.founder = None;
        self.finding = None;
        let node = record.workspace.clone().map(Found::Here);
        self.edit(|state| state.node = node.unwrap_or_default(), cx);
        let kept_already = self.record.as_ref() == Some(&record);
        let lookup = kept_already.then(|| record.chain_to_locate()).flatten();
        if let (Some(chain), Some(computer)) = (lookup, crate::contract::os().computer()) {
            let finding = computer.workspace(&chain);
            self.finding = Some(spawn_on_runtime(cx, finding, Self::found_workspace));
        }
        let attached = Attached {
            endpoint: record.endpoint.clone(),
            network: record.consent.as_ref().map(|(network, _)| network.clone()),
            ..Attached::default()
        };
        self.stage(Stage::Attached(attached), cx);
        match kept_already {
            true => self.go_on(record, cx),
            false => self.take_on(record, cx),
        }
    }

    fn take_on(&mut self, record: Record, cx: &mut Context<Self>) {
        let keeping = (self.write_record)(Some(record.clone()));
        self.keeping = Some(spawn_on_runtime(cx, keeping, move |this, kept, cx| {
            this.taken_on(record, kept, cx)
        }));
    }

    fn taken_on(&mut self, record: Record, kept: Result<(), Phrase>, cx: &mut Context<Self>) {
        self.keeping = None;
        match kept {
            Ok(()) => self.go_on(record, cx),
            Err(error) => self.fail(error, cx),
        }
    }

    fn go_on(&mut self, record: Record, cx: &mut Context<Self>) {
        self.record = Some(record);
        self.words_moved(cx);
        self.watch(first_watch(), cx);
    }

    fn keep(
        &mut self,
        then: impl FnOnce(&mut Self, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        let written = self.record.clone();
        let keeping = (self.write_record)(written.clone());
        self.keeping = Some(spawn_on_runtime(cx, keeping, move |this, kept, cx| {
            this.keeping = None;
            if let Err(error) = kept {
                return this.fail(error, cx);
            }
            if this.record.is_none() {
                return;
            }
            if this.record != written {
                return this.keep(then, cx);
            }
            this.words_moved(cx);
            then(this, cx)
        }));
    }

    fn forget(&mut self, cx: &mut Context<Self>) {
        if self.record.take().is_none() {
            return;
        }
        self.words_moved(cx);
        let forgetting = (self.write_record)(None);
        cx.spawn(async move |this, cx| {
            let forgotten = on_runtime(forgetting).await;
            if let Err(error) = forgotten {
                let _ = this.update(cx, |this, cx| this.fail(error, cx));
            }
        })
        .detach();
    }

    fn watch(&mut self, watching: Watching, cx: &mut Context<Self>) {
        let (Some(asking), Stage::Attached(attached)) = (self.asking.clone(), &self.state.stage)
        else {
            return;
        };
        let client = address_client(&attached.endpoint);
        let languages = crate::locale::languages(cx);
        let asked = async move { founding::watch(&client, &asking, &languages, watching).await };
        self.watching = Some(spawn_on_runtime(cx, asked, |this, heard, cx| {
            this.watching = None;
            match heard {
                Ok(heard) => this.heard(heard, cx),
                Err(error) => this.stop(error, cx),
            }
        }));
    }

    fn stop(&mut self, error: Phrase, cx: &mut Context<Self>) {
        self.edit(
            |state| {
                if let Stage::Attached(attached) = &mut state.stage {
                    attached.stopped = Some(error);
                }
            },
            cx,
        );
    }

    fn refuse(&mut self, why: Phrase, cx: &mut Context<Self>) {
        self.edit(
            |state| {
                if let Stage::Attached(attached) = &mut state.stage {
                    attached.refused = Some(why);
                }
            },
            cx,
        );
    }

    pub fn watch_again(&mut self, cx: &mut Context<Self>) {
        let Stage::Attached(attached) = &self.state.stage else {
            return;
        };
        let unsaved = self
            .record
            .as_ref()
            .is_none_or(|record| record.endpoint != attached.endpoint);
        if unsaved {
            let Some(asking) = &self.asking else {
                return;
            };
            return self.attach_at(
                attached.endpoint.clone(),
                asking.code().to_string(),
                self.state.node.here(),
                cx,
            );
        }
        self.edit(
            |state| {
                state.error.clear();
                state.busy = false;
                if let Stage::Attached(attached) = &mut state.stage {
                    attached.stopped = None;
                    attached.heard = None;
                    attached.refused = None;
                }
            },
            cx,
        );
        self.watch(first_watch(), cx);
    }

    fn heard(&mut self, heard: founding::Heard, cx: &mut Context<Self>) {
        let Stage::Attached(attached) = &mut self.state.stage else {
            return;
        };
        let founding::Heard::State(setup) = heard else {
            return self.done(cx);
        };
        let pressed = attached.sent_at().is_some();
        if !attached.accept(setup) {
            return self.follow(cx);
        }
        self.catch_page(cx);
        if pressed {
            self.open_page(cx);
        }
        self.state.error.clear();
        cx.notify();
        self.act(cx);
    }

    fn follow(&mut self, cx: &mut Context<Self>) {
        let Stage::Attached(attached) = &self.state.stage else {
            return;
        };
        if let Some(watching) = attached.watching() {
            self.watch(watching, cx);
        }
    }

    fn waiting(&self) -> Option<&Waiting> {
        self.state.stage.waiting()
    }

    fn waits_on_founder(&self) -> bool {
        matches!(self.waiting(), Some(Waiting::Sign { .. } | Waiting::Done))
    }

    fn take_up(&mut self, after: Keying, cx: &mut Context<Self>) -> bool {
        let Some(record) = &self.record else {
            return false;
        };
        let Some((network, founded)) = record.consent.clone() else {
            return false;
        };
        let keyring = record.keyring.clone();
        self.make_key(network, founded, keyring, after, cx);
        true
    }

    fn act(&mut self, cx: &mut Context<Self>) {
        let needs_key = self.founder.is_none() && self.waits_on_founder();
        let taking_up = needs_key && self.take_up(Keying::ForAct, cx);
        if taking_up {
            return;
        }
        let Stage::Attached(attached) = &self.state.stage else {
            return;
        };
        let Some(heard) = &attached.heard else {
            return;
        };
        let consent = self.founder.as_ref().map(|founder| &founder.consent);
        let press = match &self.named {
            Some(named) => founding::Press::Found(&named.network),
            None => founding::Press::None,
        };
        match founding::next(&heard.waiting, consent).press(press) {
            Next::Begin => match (self.named.clone(), self.names_sent) {
                (Some(named), false) => {
                    self.names_sent = true;
                    self.tell(Said::Name(named), cx)
                }
                (_, _) => {
                    self.named = None;
                    self.follow(cx)
                }
            },
            Next::Key { .. } => {
                self.named = None;
                self.found(cx);
            }
            Next::Restart => self.tell(Said::Restart, cx),
            Next::OpenDesk => self.tell(Said::OpenDesk, cx),
            Next::Sign(shown) => self.sign(shown.to_vec(), cx),
            Next::Refuse(why) => {
                self.refuse(why, cx);
                self.follow(cx);
            }
            Next::Done => self.done(cx),
            Next::Wait
            | Next::Ask(_)
            | Next::Confirm { .. }
            | Next::Failed(_)
            | Next::Stopped(_) => self.follow(cx),
        }
    }

    fn sign(&mut self, shown: Vec<u8>, cx: &mut Context<Self>) {
        let (Some(founder), Some(at)) = (&self.founder, self.shown()) else {
            return;
        };
        let signer = founder.signer.clone();
        let saying = async move { founding::signed(signer.as_ref(), &shown).await };
        self.call = Some(cx.spawn(async move |this, cx| {
            let said = on_runtime(saying).await;
            let _ = this.update(cx, |this, cx| {
                this.call = None;
                match said {
                    Ok(said) => this.tell_at(at, said, cx),
                    Err(error) => this.stop(error, cx),
                }
            });
        }));
    }

    fn shown(&self) -> Option<Watching> {
        let Stage::Attached(attached) = &self.state.stage else {
            return None;
        };
        attached.watching()
    }

    fn tell(&mut self, said: Said, cx: &mut Context<Self>) {
        match self.shown() {
            Some(at) => self.tell_at(at, said, cx),
            None => self.watch(first_watch(), cx),
        }
    }

    fn tell_at(&mut self, at: Watching, said: Said, cx: &mut Context<Self>) {
        let (Some(asking), Stage::Attached(attached)) = (self.asking.clone(), &self.state.stage)
        else {
            return;
        };
        let client = address_client(&attached.endpoint);
        self.begin(cx);
        self.watching = None;
        let languages = crate::locale::languages(cx);
        let telling = async move { founding::tell(&client, &asking, &languages, at, said).await };
        self.call = Some(spawn_on_runtime(cx, telling, Self::told));
    }

    fn told(&mut self, answer: Result<founding::Heard, Phrase>, cx: &mut Context<Self>) {
        self.call = None;
        self.edit(|state| state.busy = false, cx);
        match answer {
            Ok(heard) => self.heard(heard, cx),
            Err(error) => {
                self.unsent(cx);
                self.fail(error, cx);
            }
        }
    }

    fn unsent(&mut self, cx: &mut Context<Self>) {
        let unsent = |state: &mut FoundingState| {
            let Stage::Attached(attached) = &mut state.stage else {
                return;
            };
            for choosing in &mut attached.choosing {
                choosing.sent = None;
            }
        };
        self.edit(unsent, cx);
    }

    pub fn answer_text(&mut self, text: String, cx: &mut Context<Self>) {
        let text = text.trim().to_owned();
        if text.is_empty() {
            return self.fail(phrase("Write an answer first.", "먼저 답을 적으세요."), cx);
        }
        self.tell(Said::Reply(Reply::Text(text)), cx);
    }

    pub fn toggle(&mut self, id: String, cx: &mut Context<Self>) {
        let busy = self.state.busy;
        let Stage::Attached(attached) = &mut self.state.stage else {
            return;
        };
        let asked = attached.heard.as_ref().map(|heard| &heard.waiting);
        let Some(Waiting::Input(_)) = asked else {
            return;
        };
        let mut asked = attached.choosing.iter_mut().rev();
        let Some(choosing) = asked.find(|asked| asked.offers(&id)) else {
            return;
        };
        if choosing.at_once() {
            let kept = busy | (choosing.opened() == Some(id.as_str()));
            if kept {
                return;
            }
            choosing.sent = Some(id.clone());
            cx.notify();
            return self.tell(Said::Reply(Reply::Chosen(vec![id])), cx);
        }
        let many = matches!(choosing.input.kind, InputKind::Choose { many: true, .. });
        let held = choosing.chosen.iter().position(|chosen| *chosen == id);
        match (many, held) {
            (true, Some(at)) => {
                choosing.chosen.remove(at);
            }
            (true, None) => choosing.chosen.push(id),
            (false, _) => choosing.chosen = vec![id],
        }
        cx.notify();
    }

    pub fn answer_chosen(&mut self, cx: &mut Context<Self>) {
        let Stage::Attached(attached) = &self.state.stage else {
            return;
        };
        let Some(choosing) = attached.choosing.last() else {
            return;
        };
        let chosen = choosing.chosen.clone();
        self.tell(Said::Reply(Reply::Chosen(chosen)), cx);
    }

    pub fn choose_again(&mut self, cx: &mut Context<Self>) {
        self.tell(Said::Reply(Reply::Chosen(Vec::new())), cx);
    }

    fn page(&self) -> Option<(&str, &str)> {
        let Some(Waiting::Input(input)) = self.waiting() else {
            return None;
        };
        match &input.kind {
            InputKind::Open { url, back } => Some((url, back)),
            _ => None,
        }
    }

    pub fn open_page(&mut self, cx: &mut Context<Self>) {
        let Some((url, _)) = self.page() else {
            return;
        };
        let url = url.to_owned();
        crate::contract::open_web_page(&url, cx);
    }

    fn catch_page(&mut self, cx: &mut Context<Self>) {
        let Some((url, back)) = self.page() else {
            self.catching = None;
            return;
        };
        if self.catching.as_ref().is_some_and(|held| held.url == url) {
            return;
        }
        let url = url.to_owned();
        let caught = match back.is_empty() {
            true => None,
            false => crate::browser::catch(back, Tongue::of(cx)).ok(),
        };
        let pasted = caught.is_none();
        self.catching = caught.map(|(catching, returned)| Catch {
            url,
            _catching: catching,
            _landed: spawn_on_runtime(cx, returned, Self::landed),
        });
        self.paste(pasted, cx);
    }

    fn landed(&mut self, returned: Result<String, Phrase>, cx: &mut Context<Self>) {
        self.catching = None;
        match returned {
            Ok(address) => {
                cx.activate(true);
                self.tell(Said::Reply(Reply::Text(address)), cx);
            }
            Err(error) => {
                self.paste(true, cx);
                self.fail(error, cx);
            }
        }
    }

    fn paste(&mut self, pasted: bool, cx: &mut Context<Self>) {
        let pasting = |state: &mut FoundingState| {
            if let Stage::Attached(attached) = &mut state.stage {
                attached.pasted = pasted;
            }
        };
        self.edit(pasting, cx);
    }

    pub fn found(&mut self, cx: &mut Context<Self>) {
        let Stage::Attached(attached) = &self.state.stage else {
            return;
        };
        let Some(Waiting::Key { network, founded }) =
            attached.heard.as_ref().map(|heard| &heard.waiting)
        else {
            return;
        };
        let (network, founded) = (network.clone(), *founded);
        let Some(record) = self.record.clone() else {
            return;
        };
        self.watching = None;
        self.begin(cx);
        self.record = Some(Record {
            consent: Some((network.clone(), founded)),
            keyring: None,
            ..record
        });
        let making = move |this: &mut Self, cx: &mut Context<Self>| {
            let named = network.clone();
            this.edit(
                |state| {
                    if let Stage::Attached(attached) = &mut state.stage {
                        attached.network = Some(named);
                    }
                },
                cx,
            );
            this.make_key(network, founded, None, Keying::Found, cx)
        };
        self.keep(making, cx);
    }

    fn make_key(
        &mut self,
        network: String,
        founded: u64,
        keyring: Option<String>,
        keying: Keying,
        cx: &mut Context<Self>,
    ) {
        self.begin(cx);
        let named = network.clone();
        let asking = async move {
            match keying {
                Keying::Found => founder_key(&named, founded).await,
                Keying::ForAct | Keying::ForDone => {
                    held_founder_key(keyring, &named, founded).await
                }
            }
        };
        self.call = Some(spawn_on_runtime(cx, asking, move |this, key, cx| {
            this.keyed(network, founded, keying, key, cx)
        }));
    }

    fn keyed(
        &mut self,
        network: String,
        founded: u64,
        keying: Keying,
        key: Result<(String, Arc<dyn Signer>), Phrase>,
        cx: &mut Context<Self>,
    ) {
        self.call = None;
        let (keyring, signer) = match key {
            Ok(key) => key,
            Err(error) => return self.fail(error, cx),
        };
        self.edit(|state| state.busy = false, cx);
        let consent = Consent {
            network,
            founded,
            key: signer.public_key(),
        };
        let keyed = founding::keyed(signer.as_ref());
        self.founder = Some(Founder { consent, signer });
        match keying {
            Keying::Found => self.keep_keyring(keyring, keyed, cx),
            Keying::ForAct => self.act(cx),
            Keying::ForDone => self.done(cx),
        }
    }

    fn keep_keyring(&mut self, keyring: String, keyed: Said, cx: &mut Context<Self>) {
        let Some(record) = self.record.clone() else {
            return;
        };
        let here = record.workspace.is_some() | self.state.node.here().is_some();
        let words = record.words.clone();
        self.record = Some(Record {
            keyring: Some(keyring),
            words: words.or_else(|| new_words().filter(|_| !here)),
            ..record
        });
        self.keep(move |this, cx| this.tell(keyed, cx), cx);
    }

    fn words(&self) -> Option<&Words> {
        self.record.as_ref()?.words.as_ref()
    }

    fn words_stand(&self) -> WordsStand {
        let keyed = |record: &Record| record.keyring.is_some();
        match self.words() {
            Some(words) if words.written => WordsStand::Written,
            Some(_) => WordsStand::ToWrite,
            None if self.record.as_ref().is_some_and(keyed) => WordsStand::PutOff,
            None => WordsStand::Unmade,
        }
    }

    fn words_moved(&mut self, cx: &mut Context<Self>) {
        let stand = self.words_stand();
        let shown = self
            .words()
            .filter(|_| stand == WordsStand::ToWrite)
            .map(|words| words.phrase.0.clone());
        self.edit(|state| state.words = stand, cx);
        self.account.update(cx, |account, cx| match shown {
            Some(phrase) => account.words_shown(phrase, cx),
            None => account.put_words_away(cx),
        });
    }

    fn words_written(&mut self, cx: &mut Context<Self>) {
        let Some(words) = self.words().cloned() else {
            return;
        };
        let written = Words {
            written: true,
            ..words
        };
        self.answer_words(Some(written), cx);
    }

    pub fn words_later(&mut self, cx: &mut Context<Self>) {
        self.clear_error(cx);
        self.answer_words(None, cx);
    }

    fn answer_words(&mut self, words: Option<Words>, cx: &mut Context<Self>) {
        let Some(record) = &mut self.record else {
            return;
        };
        record.words = words;
        self.words_moved(cx);
        if self.keeping.is_none() {
            self.keep(Self::arrival, cx);
        }
    }

    fn add_words(&mut self, phrase: Secret, cx: &mut Context<Self>) {
        let adding = self.account.read(cx).adding_words(phrase);
        self.begin(cx);
        self.call = Some(spawn_on_runtime(cx, adding, |this, added, cx| {
            this.call = None;
            match added {
                Ok(()) => this.words_added(cx),
                Err(error) => this.words_refused(error, cx),
            }
        }));
    }

    fn words_added(&mut self, cx: &mut Context<Self>) {
        if let Some(record) = &mut self.record {
            record.words = None;
        }
        self.edit(|state| state.busy = false, cx);
        self.account
            .update(cx, |account, cx| account.words_added(cx));
        self.arrival(cx);
    }

    fn words_refused(&mut self, why: Phrase, cx: &mut Context<Self>) {
        let refused = |state: &mut FoundingState| {
            if let Stage::Opening(opening) = &mut state.stage {
                opening.words_refused = true;
            }
        };
        self.edit(refused, cx);
        self.fail(why, cx);
    }

    pub fn restart(&mut self, cx: &mut Context<Self>) {
        self.recover(founding::Press::Retry, cx);
    }

    pub fn open_desk(&mut self, cx: &mut Context<Self>) {
        self.recover(founding::Press::OpenDesk, cx);
    }

    fn recover(&mut self, press: founding::Press<'_>, cx: &mut Context<Self>) {
        let Some(waiting) = self.waiting() else {
            return;
        };
        match founding::next(waiting, None).press(press) {
            Next::OpenDesk => self.tell(Said::OpenDesk, cx),
            Next::Restart => self.tell(Said::Restart, cx),
            _ => {}
        }
    }

    fn done(&mut self, cx: &mut Context<Self>) {
        self.watching = None;
        let taking_up = self.founder.is_none() && self.take_up(Keying::ForDone, cx);
        if taking_up {
            return;
        }
        let Stage::Attached(attached) = &self.state.stage else {
            return;
        };
        let consent = self.founder.as_ref().map(|founder| &founder.consent);
        let network = match founding::over(consent) {
            Ok(consent) => consent.network.clone(),
            Err(why) => {
                self.forget(cx);
                self.edit(|state| state.node = Found::Nowhere, cx);
                return self.fail(why, cx);
            }
        };
        let steps = attached
            .heard
            .as_ref()
            .map(|heard| heard.progress.clone())
            .unwrap_or_default();
        let opening = Founded {
            network,
            endpoint: attached.endpoint.clone(),
            steps,
            stopped: None,
            missing: false,
            words_refused: false,
        };
        self.asking = None;
        self.opening = None;
        self.stage(Stage::Opening(opening), cx);
        self.open_again(cx);
    }

    fn bring_back(&mut self, cx: &mut Context<Self>) {
        let its_node_is_down = matches!(self.session.read(cx).get().link, Link::Down(_));
        match its_node_is_down {
            true => (self.session).update(cx, |session, cx| session.poll_now(cx)),
            false => self.open_again(cx),
        }
    }

    pub fn open_again(&mut self, cx: &mut Context<Self>) {
        let Stage::Opening(opening) = &self.state.stage else {
            return;
        };
        let origin = opening.endpoint.clone();
        let source = (self.reach.status)(&origin);
        let founded = (self.reach.address)(&origin);
        self.opening_reason(None, cx);
        self.begin(cx);
        self.call = Some(spawn_on_runtime(cx, founded(), move |this, result, cx| {
            this.call = None;
            match result {
                Ok(status) => this.identified(
                    Identified {
                        origin,
                        source,
                        status,
                    },
                    cx,
                ),
                Err(error) => this.fail(error.said(), cx),
            }
        }));
    }

    fn identified(&mut self, node: Identified, cx: &mut Context<Self>) {
        let Some(founder) = &self.founder else { return };
        let status = &node.status;
        let chain = crate::runtime::chain_of(status);
        let opened = Opening::identify(
            &founder.consent,
            &status.network,
            status.time,
            chain,
            self.opening.as_ref(),
        );
        match opened {
            Ok(opening) => {
                self.opening = Some(opening);
                cx.emit(node);
            }
            Err(why) => self.fail(why, cx),
        }
    }

    pub fn open_on(&mut self, target: &Entity<Self>, cx: &mut Context<Self>) {
        if !matches!(self.state.stage, Stage::Opening(_)) {
            return;
        }
        if target.entity_id() == cx.entity_id() {
            return self.look_up(cx);
        }
        let state = std::mem::take(&mut self.state);
        let record = self.record.take();
        let founder = self.founder.take();
        let opening = self.opening.take();
        self.closed(cx);
        self.show(Screen::Connect, cx);
        cx.notify();
        target.update(cx, |there, cx| {
            there.state = state;
            there.record = record;
            there.founder = founder;
            there.opening = opening;
            there.words_moved(cx);
            there.look_up(cx);
        });
    }

    fn look_up(&mut self, cx: &mut Context<Self>) {
        self.show(Screen::Founding, cx);
        self.edit(|state| state.busy = false, cx);
        self.account.update(cx, |account, cx| {
            account.attend(cx);
            if matches!(account.get().key, crate::backend::KeySeat::Failed(_)) {
                account.open_device_key(cx);
            }
            account.resolve_unanswered(cx);
        });
        self.arrival(cx);
    }

    fn opening_reason(&mut self, why: Option<Phrase>, cx: &mut Context<Self>) {
        self.edit(
            |state| {
                if let Stage::Opening(opening) = &mut state.stage {
                    opening.stopped = why;
                    opening.missing = false;
                    opening.words_refused = false;
                }
            },
            cx,
        );
    }

    fn arrival(&mut self, cx: &mut Context<Self>) {
        let (Stage::Opening(_), Some(opening)) = (&self.state.stage, &self.opening) else {
            return;
        };
        let reaching = self.state.busy || self.keeping.is_some() || !self.state.error.is_empty();
        if reaching {
            return;
        }
        let session = self.session.read(cx).get();
        if let Some(why) = unreached(session) {
            return self.opening_reason(Some(why), cx);
        }
        let account = self.account.read(cx);
        let state = account.get();
        let signers = account.signers();
        let failure = match &state.key {
            crate::backend::KeySeat::Failed(why) => Some(why.said()),
            crate::backend::KeySeat::Closed
            | crate::backend::KeySeat::Locked
            | crate::backend::KeySeat::Password => Some(phrase(
                "The founder’s key is not open on this device.",
                "창립자 키가 이 기기에서 열려 있지 않습니다.",
            )),
            _ => account.lookup_error().cloned(),
        };
        let lookup = Lookup {
            chain: account.seat().chain(),
            signers: &signers,
            account: state.account.as_ref().map(Option::is_some),
            failure: failure.as_ref(),
        };
        let connected = session.connected.then_some(session.chain.as_str());
        match opening.arrival(connected, lookup) {
            Arrival::Desk => self.arrive(cx),
            Arrival::NoAccount => {
                self.edit(|state| {
                    if let Stage::Opening(opening) = &mut state.stage {
                        opening.missing = true;
                        opening.stopped = Some(phrase(
                            "This network has no account for the founder’s key. Forget this founding to start over.",
                            "이 네트워크에 창립자 키의 계정이 없습니다. 처음부터 다시 하려면 이 기록을 지우세요.",
                        ));
                    }
                }, cx);
            }
            Arrival::Stopped(why) => self.opening_reason(Some(why), cx),
            Arrival::Waiting => self.opening_reason(None, cx),
        }
    }

    fn arrive(&mut self, cx: &mut Context<Self>) {
        if let Some(words) = self.words().cloned() {
            self.opening_reason(None, cx);
            if words.written {
                self.add_words(words.phrase.0, cx);
            }
            return;
        }
        let Stage::Opening(founded) = &self.state.stage else {
            return;
        };
        let arrived = Arrived {
            network: founded.network.clone(),
            node: self.state.node.here(),
        };
        self.forget(cx);
        self.closed(cx);
        cx.emit(arrived);
        self.account.update(cx, |account, cx| account.arrived(cx));
    }
}

#[cfg(feature = "recovery")]
fn new_words() -> Option<Words> {
    Some(Words {
        phrase: crate::backend::recovery::new_recovery_phrase().into(),
        written: false,
    })
}

#[cfg(not(feature = "recovery"))]
fn new_words() -> Option<Words> {
    None
}

fn chain_of(record: &Record) -> Option<crate::teardown::Chain> {
    let (name, founded) = record.consent.clone()?;
    Some(crate::teardown::Chain {
        name,
        founded,
        genesis: None,
    })
}

impl Record {
    fn chain_to_locate(&self) -> Option<crate::teardown::Chain> {
        if self.workspace.is_some() {
            return None;
        }
        chain_of(self)
    }
}

async fn kept() -> Result<Option<Record>, Phrase> {
    let Some(store) = crate::contract::os().secrets() else {
        return Ok(None);
    };
    let read = store.get(RECORD).await;
    let Some(bytes) = read.map_err(|refused| refused.sentence())? else {
        return Ok(None);
    };
    let record = serde_json::from_slice(&bytes).map_err(|error| {
        phrase(
            format!("The founding this device keeps does not read: {error}"),
            format!("이 기기에 남은 네트워크 만들기 기록을 읽지 못했습니다: {error}"),
        )
    })?;
    Ok(Some(record))
}

async fn keep(record: Option<Record>) -> Result<(), Phrase> {
    let bytes = match &record {
        Some(record) => Some(serde_json::to_vec(record).map_err(|error| {
            phrase(
                format!("This founding could not be kept on this device: {error}"),
                format!("네트워크 만들기 기록을 이 기기에 남기지 못했습니다: {error}"),
            )
        })?),
        None => None,
    };
    let Some(store) = crate::contract::os().secrets() else {
        return Ok(());
    };
    let kept = store.set(RECORD, bytes).await;
    kept.map_err(|refused| refused.sentence())
}

fn no_nodes() -> Phrase {
    phrase(
        "This app keeps no nodes on this computer.",
        "이 앱은 이 컴퓨터에서 노드를 돌리지 않습니다.",
    )
}

fn let_go() -> Phrase {
    phrase(
        "The app stopped keeping this node.",
        "앱이 더 이상 이 노드를 돌보지 않습니다.",
    )
}

fn unreached(session: &SessionState) -> Option<Phrase> {
    let given_up = !session.connected & !session.connecting;
    if let Some(why) = session.link.lost() {
        return Some(phrase(
            format!("Your node can't be reached: {}.", why.of(Tongue::English)),
            format!("노드에 연결할 수 없습니다: {}.", why.of(Tongue::Korean)),
        ));
    }
    match &session.link {
        Link::Offline | Link::Disconnected(_) | Link::Reconnecting | Link::Down(_) => Some(phrase(
            "Your node stopped answering. ducktape keeps reaching for it.",
            "노드의 응답이 멈췄습니다. ducktape이 계속 연결을 시도합니다.",
        )),
        Link::Connected if given_up & !session.error.is_empty() => Some(session.error.clone()),
        Link::Connected => None,
    }
}

fn first_place() -> NodeAt {
    match crate::contract::os().local_node() {
        Some(_) => NodeAt::Here,
        None => NodeAt::Elsewhere,
    }
}

fn node_at(endpoint: &str, code: &str) -> Result<String, Phrase> {
    let origin = noded_client::endpoint::endpoint_origin(endpoint)
        .ok_or(noded_client::endpoint::ENDPOINT_REFUSAL)?;
    founding::asking(code)?;
    Ok(origin)
}

fn first_watch() -> Watching {
    Watching {
        founding: 0,
        seen: 0,
    }
}

fn install_steps(reached: usize) -> Both<Vec<Step>> {
    Both::each(|tongue| {
        let steps = INSTALL.iter().map(|title| Step {
            title: title.said(tongue).into(),
            caption: String::new(),
            progress: Progress::Waiting,
            about: String::new(),
            parts: Vec::new(),
        });
        let mut steps: Vec<Step> = steps.collect();
        reach(&mut steps, reached);
        steps
    })
}

fn reach(steps: &mut [Step], reached: usize) {
    for (nth, step) in steps.iter_mut().enumerate() {
        step.progress = match nth.cmp(&reached) {
            std::cmp::Ordering::Less => Progress::Done,
            std::cmp::Ordering::Equal => Progress::Running,
            std::cmp::Ordering::Greater => Progress::Waiting,
        };
    }
}

#[cfg(test)]
#[path = "founding_tests.rs"]
mod tests;
