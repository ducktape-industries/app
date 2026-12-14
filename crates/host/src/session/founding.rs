//! Founding a network from this app, drawn from the founding its node runs and shows, and the model
//! accounts a node holds: where the node runs, its install, the setup channel watched, and each thing
//! the founding waits on answered.

use std::future::Future;
use std::sync::Arc;

use super::{
    Account, Identified, Link, Screen, Session, SessionState, Slice, on_runtime, spawn_on_runtime,
};
use crate::backend::founding::{Seat, founder_key, held_founder_key};
use crate::backend::rpc_client;
use crate::contract::{Fetched, Started};
use abi::founding::Reply;
pub use abi::founding::{Choice, Input, InputKind};
use ducktape_founding::opening::{Arrival, Lookup, Opening};
use ducktape_founding::sign_in::preflight::{self, Outcome, Preparation};
pub use ducktape_founding::sign_in::preflight::{LoginId, LoginRow, TeamModel};
use ducktape_founding::sign_in::{self, Keyed};
use ducktape_founding::{self as founding, Consent, ModelAccount, Next, Said};
pub use ducktape_founding::{PROVIDERS, Provider, Way, provider_named};
use gpui_kit::{Context, Entity, EventEmitter, Subscription, Task};
use node_seal::SetupCode;
use noded_client::Signer;
pub use noded_client::wire::Waiting;
use noded_client::wire::Watching;
use serde::{Deserialize, Serialize};
use view_wire::methods::ModelPlan;

pub const HARNESS: &str = "harness";
const RECORD: &str = "ducktape founding";
const INSTALL: [(&str, &str); 3] = [
    ("A folder for the node", "One of its own, for this network"),
    (
        "Download ducktape",
        "The latest release, checked against its published sha256",
    ),
    (
        "Run it in the background",
        "Ducktape keeps it running and starts it again if it stops",
    ),
];
const DOWNLOAD_STEP: usize = 1;
const RUN_STEP: usize = 2;

pub use abi::founding::{Progress, Step};
pub use ducktape_founding::flow::{Attached, Course, Founded, Stage};
pub use noded_client::wire::Setup as Heard;

pub fn courses(state: &FoundingState) -> Vec<Course> {
    state
        .stage
        .courses(state.node.is_some(), !state.error.is_empty())
}

/// What the founding and models screens draw.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FoundingState {
    pub stage: Stage,
    pub place: NodeAt,
    pub busy: bool,
    pub error: String,
    pub accounts: Vec<ModelAccount>,
    pub adding: Option<Adding>,
    pub login: Option<Login>,
    pub models: Vec<Offered>,
    pub logins: Vec<LoginRow>,
    pub network: String,
    pub asking: bool,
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

/// A model a provider lists.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offered {
    pub provider: String,
    pub id: String,
    pub name: String,
}

/// A browser sign-in begun: its id, the page to sign in at, and the account it makes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Login {
    pub id: String,
    pub url: String,
    pub provider: String,
    pub name: String,
}

/// Where the add-account sheet stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Adding {
    /// The providers, to pick one.
    Providers,
    /// One provider's ways, the picked one's form open beneath them.
    Ways {
        provider: &'static Provider,
        way: Option<Way>,
    },
}

pub fn providers_matching(typed: &str) -> Vec<&'static Provider> {
    matching(&PROVIDERS, typed)
}

fn matching<'a>(providers: &'a [Provider], typed: &str) -> Vec<&'a Provider> {
    let typed = typed.trim().to_lowercase();
    let holds = |provider: &&Provider| {
        let named = [provider.name, provider.company];
        named
            .iter()
            .any(|word| word.to_lowercase().contains(&typed))
    };
    providers.iter().filter(holds).collect()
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

pub struct Founding {
    state: FoundingState,
    screen: Entity<Slice<Screen>>,
    session: Entity<Session>,
    account: Entity<Account>,
    record: Option<Record>,
    code: Option<SetupCode>,
    founder: Option<Founder>,
    opening: Option<Opening>,
    preparation: Preparation,
    remote: Option<(String, String)>,
    reach: super::Reach,
    write_record: fn(Option<Record>) -> rt::Fut<'static, Result<(), String>>,
    keeping: Option<Task<()>>,
    watching: Option<Task<()>>,
    call: Option<Task<()>>,
    fetching: Option<Task<()>>,
    catching: Option<Task<()>>,
    listing: Option<Task<()>>,
    finding: Option<Task<()>>,
    _account: Subscription,
    _session: Subscription,
}

impl EventEmitter<Identified> for Founding {}

impl Founding {
    pub fn new(
        screen: Entity<Slice<Screen>>,
        session: Entity<Session>,
        account: Entity<Account>,
        reach: super::Reach,
        cx: &mut Context<Self>,
    ) -> Self {
        let observing = cx.observe(&account, |this, _, cx| this.arrival(cx));
        let hearing = cx.observe(&session, |this, _, cx| this.arrival(cx));
        Self {
            state: FoundingState::default(),
            screen,
            session,
            account,
            record: None,
            code: None,
            founder: None,
            opening: None,
            preparation: Preparation::Empty,
            remote: None,
            reach,
            write_record: |record| Box::pin(keep(record)),
            keeping: None,
            watching: None,
            call: None,
            fetching: None,
            catching: None,
            listing: None,
            finding: None,
            _account: observing,
            _session: hearing,
        }
    }

    pub fn get(&self) -> &FoundingState {
        &self.state
    }

    fn edit(&mut self, edit: impl FnOnce(&mut FoundingState), cx: &mut Context<Self>) -> bool {
        super::slice::edit_compared(&mut self.state, edit, cx)
    }

    fn show(&self, screen: Screen, cx: &mut Context<Self>) {
        self.screen.update(cx, |current, cx| {
            current.set(screen, cx);
        });
    }

    fn fail(&mut self, error: impl Into<String>, cx: &mut Context<Self>) {
        let error = error.into();
        self.edit(
            |state| {
                state.busy = false;
                state.error = error;
                if let Stage::Installing(steps) = &mut state.stage {
                    let running = steps.iter_mut();
                    let running = running.filter(|step| step.progress == Progress::Running);
                    running.for_each(|step| step.progress = Progress::Failed);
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

    pub fn open(&mut self, cx: &mut Context<Self>) {
        self.call = Some(spawn_on_runtime(cx, kept(), Self::opened));
    }

    fn opened(&mut self, kept: Result<Option<Record>, String>, cx: &mut Context<Self>) {
        self.call = None;
        self.show(Screen::Founding, cx);
        match kept {
            Ok(Some(record)) => {
                self.record = Some(record.clone());
                self.resume(record, cx);
            }
            Ok(None) => self.stage(first_stage(), cx),
            Err(error) => {
                self.stage(first_stage(), cx);
                self.fail(error, cx);
            }
        }
    }

    pub fn take(&mut self, course: Course, cx: &mut Context<Self>) {
        if !courses(&self.state).contains(&course) {
            return;
        }
        match course {
            Course::Back => self.back(cx),
            Course::TryAgain => self.try_again(cx),
            Course::RetryStep | Course::StartOver => self.restart(cx),
            Course::Remove | Course::Forget => self.remove_node(course, cx),
            Course::AddModel => self.add_account(cx),
            Course::OpenDesk => self.open_desk(cx),
        }
    }

    pub fn back(&mut self, cx: &mut Context<Self>) {
        if !courses(&self.state).contains(&Course::Back) {
            return;
        }
        self.keeping = None;
        self.watching = None;
        self.call = None;
        self.fetching = None;
        self.catching = None;
        self.finding = None;
        self.edit(
            |state| {
                state.login = None;
                state.adding = None;
            },
            cx,
        );
        match &self.state.stage {
            Stage::Installing(_) => {
                self.preparation.edit();
                self.stage(Stage::Details, cx);
            }
            Stage::Details | Stage::Address => self.begin_again(cx),
            Stage::Closed | Stage::Where | Stage::Attached(_) | Stage::Opening(_) => self.leave(cx),
        }
    }

    fn try_again(&mut self, cx: &mut Context<Self>) {
        match &self.state.stage {
            Stage::Installing(_) => self.install(cx),
            Stage::Attached(_) => self.watch_again(cx),
            Stage::Opening(_) => self.open_again(cx),
            Stage::Closed | Stage::Where | Stage::Details | Stage::Address => {}
        }
    }

    fn remove_node(&mut self, course: Course, cx: &mut Context<Self>) {
        self.keeping = None;
        self.watching = None;
        self.fetching = None;
        self.catching = None;
        self.finding = None;
        let workspace = self.state.node.clone();
        let chain = self.record.as_ref().and_then(chain_of);
        self.begin(cx);
        let write = self.write_record;
        let removing = async move {
            if course == Course::Remove {
                let computer = crate::contract::os()
                    .computer()
                    .ok_or("This app cannot remove a local node.")?;
                removed_here(computer, workspace, chain).await?;
            }
            write(None).await
        };
        self.call = Some(spawn_on_runtime(cx, removing, Self::removed));
    }

    fn removed(&mut self, removed: Result<(), String>, cx: &mut Context<Self>) {
        self.call = None;
        if let Err(error) = removed {
            return self.fail(error, cx);
        }
        self.record = None;
        self.preparation = Preparation::Empty;
        self.code = None;
        self.founder = None;
        self.remote = None;
        self.opening = None;
        self.edit(|state| *state = FoundingState::default(), cx);
        self.begin_again(cx);
    }

    fn found_workspace(
        &mut self,
        found: Result<Option<std::path::PathBuf>, String>,
        cx: &mut Context<Self>,
    ) {
        self.finding = None;
        match found {
            Ok(node) => {
                self.edit(|state| state.node = node, cx);
            }
            Err(error) => self.fail(error, cx),
        }
    }

    fn begin_again(&mut self, cx: &mut Context<Self>) {
        match crate::contract::os().local_node() {
            Some(_) => self.stage(Stage::Where, cx),
            None => self.leave(cx),
        }
    }

    fn leave(&mut self, cx: &mut Context<Self>) {
        self.catching = None;
        self.preparation = Preparation::Empty;
        self.remote = None;
        self.founder = None;
        self.opening = None;
        self.code = None;
        self.edit(|state| *state = FoundingState::default(), cx);
        self.show(Screen::Connect, cx);
    }

    pub fn pick_place(&mut self, place: NodeAt, cx: &mut Context<Self>) {
        self.edit(|state| state.place = place, cx);
    }

    pub fn place(&mut self, cx: &mut Context<Self>) {
        match self.state.place {
            NodeAt::Here => {
                self.remote = None;
                self.stage(Stage::Details, cx);
            }
            NodeAt::Elsewhere => self.stage(Stage::Address, cx),
        }
    }

    pub fn elsewhere(&mut self, endpoint: String, code: String, cx: &mut Context<Self>) {
        let Some(origin) = noded_client::endpoint::endpoint_origin(&endpoint) else {
            return self.fail(noded_client::endpoint::ENDPOINT_REFUSAL, cx);
        };
        if let Err(error) = founding::code(&code) {
            return self.fail(error, cx);
        }
        self.remote = Some((origin, code));
        self.stage(Stage::Details, cx);
    }

    pub fn confirm(
        &mut self,
        network: String,
        name: String,
        model: TeamModel,
        cx: &mut Context<Self>,
    ) {
        if self.state.busy {
            return;
        }
        let attached = self
            .waiting()
            .is_some_and(|waiting| matches!(waiting, Waiting::Details { .. }));
        let accepts = attached || matches!(self.state.stage, Stage::Details);
        if !accepts {
            return;
        }
        if let Err(error) = self.preparation.confirm(&network, &name, model) {
            return self.fail(error, cx);
        }
        self.edit(
            |state| {
                state.network = network.trim().into();
            },
            cx,
        );
        if attached {
            self.act(cx);
            return;
        }
        match self.remote.take() {
            Some((endpoint, code)) => self.attach(endpoint, code, cx),
            None => self.install(cx),
        }
    }

    fn install(&mut self, cx: &mut Context<Self>) {
        let Some(local) = crate::contract::os().local_node() else {
            return self.stage(Stage::Address, cx);
        };
        if self.state.busy {
            return;
        }
        self.stage(Stage::Installing(install_steps(0)), cx);
        self.begin(cx);
        if let Some(workspace) = self.state.node.clone() {
            return self.chose(Ok(workspace), cx);
        }
        self.call = Some(spawn_on_runtime(
            cx,
            local.workspace(),
            move |this, workspace, cx| this.chose(workspace, cx),
        ));
    }

    fn chose(&mut self, workspace: Result<std::path::PathBuf, String>, cx: &mut Context<Self>) {
        self.call = None;
        let workspace = match workspace {
            Ok(workspace) => workspace,
            Err(error) => return self.fail(error, cx),
        };
        let chosen = workspace.clone();
        self.edit(|state| state.node = Some(chosen), cx);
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
        let Some(nodes) = super::LocalNodes::of(cx) else {
            return self.fail("This app keeps no nodes on this computer.", cx);
        };
        let current = nodes.update(cx, |nodes, cx| nodes.current(fetching, cx));
        self.call = Some(cx.spawn(async move |this, cx| {
            let gone = || Err("The app stopped keeping this node.".to_owned());
            let fetched = current.await.unwrap_or_else(|_| gone());
            let _ = this.update(cx, |this, cx| this.fetched(workspace, fetched, cx));
        }));
    }

    fn downloaded(&mut self, percent: u8, cx: &mut Context<Self>) {
        self.edit(
            |state| {
                let Stage::Installing(steps) = &mut state.stage else {
                    return;
                };
                if let Some(step) = steps.get_mut(DOWNLOAD_STEP) {
                    step.caption = format!("{percent}%");
                }
            },
            cx,
        );
    }

    fn installed_to(&mut self, reached: usize, cx: &mut Context<Self>) {
        self.edit(
            |state| {
                if let Stage::Installing(steps) = &mut state.stage {
                    reach(steps, reached);
                }
            },
            cx,
        );
    }

    fn fetched(
        &mut self,
        workspace: std::path::PathBuf,
        fetched: Result<(), String>,
        cx: &mut Context<Self>,
    ) {
        self.call = None;
        self.fetching = None;
        if let Err(error) = fetched {
            return self.fail(error, cx);
        }
        let Some(nodes) = super::LocalNodes::of(cx) else {
            return self.fail("This app keeps no nodes on this computer.", cx);
        };
        self.installed_to(RUN_STEP, cx);
        let running = nodes.update(cx, |nodes, cx| nodes.run(workspace, cx));
        self.call = Some(cx.spawn(async move |this, cx| {
            let gone = || Err("The app stopped keeping this node.".to_owned());
            let started = running.await.unwrap_or_else(|_| gone());
            let _ = this.update(cx, |this, cx| this.installed(started, cx));
        }));
    }

    fn installed(&mut self, installed: Result<Started, String>, cx: &mut Context<Self>) {
        self.call = None;
        let installed = match installed {
            Ok(installed) => installed,
            Err(error) => return self.fail(error, cx),
        };
        let Some(code) = installed.setup_code else {
            let founded = "The node installed for this founding holds a network already.";
            return self.fail(founded, cx);
        };
        self.installed_to(INSTALL.len(), cx);
        self.attach_at(installed.address, code, self.state.node.clone(), cx);
    }

    pub fn attach(&mut self, endpoint: String, code: String, cx: &mut Context<Self>) {
        self.attach_at(endpoint, code, None, cx);
    }

    fn attach_at(
        &mut self,
        endpoint: String,
        code: String,
        workspace: Option<std::path::PathBuf>,
        cx: &mut Context<Self>,
    ) {
        self.show(Screen::Founding, cx);
        let Some(origin) = noded_client::endpoint::endpoint_origin(&endpoint) else {
            return self.fail(noded_client::endpoint::ENDPOINT_REFUSAL, cx);
        };
        if let Err(error) = founding::code(&code) {
            return self.fail(error, cx);
        }
        let same_founding = self.record.as_ref().is_some_and(|record| {
            let same_node = record.endpoint == origin;
            same_node & (record.code == code)
        });
        let (consent, keyring) = match (&self.record, same_founding) {
            (Some(record), true) => (record.consent.clone(), record.keyring.clone()),
            _ => (None, None),
        };
        let record = Record {
            endpoint: origin,
            code,
            consent,
            workspace,
            keyring,
        };
        self.resume(record, cx);
    }

    fn resume(&mut self, record: Record, cx: &mut Context<Self>) {
        let code = match founding::code(&record.code) {
            Ok(code) => code,
            Err(error) => return self.fail(error, cx),
        };
        self.code = Some(code);
        self.founder = None;
        self.finding = None;
        self.edit(|state| state.node = record.workspace.clone(), cx);
        let kept_already = self.record.as_ref() == Some(&record);
        let lookup = kept_already.then(|| record.chain_to_locate()).flatten();
        if let (Some(chain), Some(computer)) = (lookup, crate::contract::os().computer()) {
            let finding = computer.workspace(&chain);
            self.finding = Some(spawn_on_runtime(cx, finding, Self::found_workspace));
        }
        let attached = Attached {
            endpoint: record.endpoint.clone(),
            network: record.consent.as_ref().map(|(network, _)| network.clone()),
            heard: None,
            chosen: Vec::new(),
            stopped: None,
            refused: None,
        };
        self.stage(Stage::Attached(attached), cx);
        match kept_already {
            true => self.go_on(record, false, cx),
            false => self.keep(record, false, cx),
        }
    }

    fn keep(&mut self, record: Record, tell: bool, cx: &mut Context<Self>) {
        let keeping = (self.write_record)(Some(record.clone()));
        self.keeping = Some(spawn_on_runtime(cx, keeping, move |this, kept, cx| {
            this.saved(record, tell, kept, cx)
        }));
    }

    fn saved(
        &mut self,
        record: Record,
        tell: bool,
        kept: Result<(), String>,
        cx: &mut Context<Self>,
    ) {
        self.keeping = None;
        match kept {
            Ok(()) => self.go_on(record, tell, cx),
            Err(error) => self.fail(error, cx),
        }
    }

    fn go_on(&mut self, record: Record, tell: bool, cx: &mut Context<Self>) {
        self.record = Some(record.clone());
        let Some((network, founded)) = record.consent else {
            return self.watch(first_watch(), cx);
        };
        let named = network.clone();
        self.edit(
            |state| {
                if let Stage::Attached(attached) = &mut state.stage {
                    attached.network = Some(named);
                }
            },
            cx,
        );
        match tell {
            true => self.make_key(network, founded, None, Keying::Found, cx),
            false => self.watch(first_watch(), cx),
        }
    }

    fn forget(&mut self, cx: &mut Context<Self>) {
        if self.record.take().is_none() {
            return;
        }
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
        let (Some(code), Stage::Attached(attached)) = (self.code.clone(), &self.state.stage) else {
            return;
        };
        let client = rpc_client(&attached.endpoint);
        let asked = async move { founding::watch(&client, &code, watching).await };
        self.watching = Some(spawn_on_runtime(cx, asked, |this, heard, cx| {
            this.watching = None;
            match heard {
                Ok(heard) => this.heard(heard, cx),
                Err(error) => this.stop(error, cx),
            }
        }));
    }

    fn stop(&mut self, error: String, cx: &mut Context<Self>) {
        self.edit(
            |state| {
                if let Stage::Attached(attached) = &mut state.stage {
                    attached.stopped = Some(error);
                }
            },
            cx,
        );
    }

    fn refuse(&mut self, why: String, cx: &mut Context<Self>) {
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
            let Some(code) = self.code.clone() else {
                return;
            };
            return self.attach_at(
                attached.endpoint.clone(),
                code.to_string(),
                self.state.node.clone(),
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
        if !attached.accept(setup) {
            return self.follow(cx);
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
        match founding::next(&heard.waiting, consent).press(self.preparation.press()) {
            Next::Begin { node } => match self.preparation.begin(node) {
                Ok(Some(said)) => self.tell(said, cx),
                Ok(None) => self.follow(cx),
                Err(why) => self.fail(why, cx),
            },
            Next::Key { .. } => {
                self.preparation = Preparation::Empty;
                self.edit(|state| state.logins.clear(), cx);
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
            | Next::Stopped { .. } => self.follow(cx),
        }
    }

    fn sign(&mut self, shown: Vec<u8>, cx: &mut Context<Self>) {
        let Some(founder) = &self.founder else {
            return;
        };
        let signer = founder.signer.clone();
        let saying = async move { founding::signed(signer.as_ref(), &shown).await };
        self.call = Some(cx.spawn(async move |this, cx| {
            let said = on_runtime(saying).await;
            let _ = this.update(cx, |this, cx| {
                this.call = None;
                match said {
                    Ok(said) => this.tell(said, cx),
                    Err(error) => this.stop(error, cx),
                }
            });
        }));
    }

    fn tell(&mut self, said: Said, cx: &mut Context<Self>) {
        let (Some(code), Stage::Attached(attached)) = (self.code.clone(), &self.state.stage) else {
            return;
        };
        let client = rpc_client(&attached.endpoint);
        self.begin(cx);
        self.watching = None;
        let telling = async move { founding::tell(&client, &code, said).await };
        self.call = Some(spawn_on_runtime(cx, telling, Self::told));
    }

    fn told(&mut self, answer: Result<founding::Heard, String>, cx: &mut Context<Self>) {
        self.call = None;
        self.edit(|state| state.busy = false, cx);
        match answer {
            Ok(heard) => self.heard(heard, cx),
            Err(error) => self.fail(error, cx),
        }
    }

    pub fn answer_text(&mut self, text: String, cx: &mut Context<Self>) {
        let text = text.trim().to_owned();
        if text.is_empty() {
            return self.fail("Write an answer first.", cx);
        }
        self.tell(Said::Reply(Reply::Text(text)), cx);
    }

    pub fn toggle(&mut self, id: String, cx: &mut Context<Self>) {
        self.edit(
            |state| {
                let Stage::Attached(attached) = &mut state.stage else {
                    return;
                };
                let many = attached.heard.as_ref().is_some_and(|heard| {
                    matches!(&heard.waiting, Waiting::Input(input)
                        if matches!(input.kind, InputKind::Choose { many: true, .. }))
                });
                let held = attached.chosen.iter().position(|chosen| *chosen == id);
                match (many, held) {
                    (true, Some(at)) => {
                        attached.chosen.remove(at);
                    }
                    (true, None) => attached.chosen.push(id),
                    (false, _) => attached.chosen = vec![id],
                }
            },
            cx,
        );
    }

    pub fn answer_chosen(&mut self, cx: &mut Context<Self>) {
        let Stage::Attached(attached) = &self.state.stage else {
            return;
        };
        let chosen = attached.chosen.clone();
        self.tell(Said::Reply(Reply::Chosen(chosen)), cx);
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
        let consent = Some((network, founded));
        let record = Record {
            consent,
            keyring: None,
            ..record
        };
        self.keep(record, true, cx);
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
        key: Result<(String, Arc<dyn Signer>), String>,
        cx: &mut Context<Self>,
    ) {
        self.call = None;
        let (keyring, signer) = match key {
            Ok(key) => key,
            Err(error) => return self.fail(error, cx),
        };
        self.edit(|state| state.busy = false, cx);
        let key = signer.public_key().to_vec();
        let consent = Consent {
            network,
            founded,
            key: key.clone(),
        };
        self.founder = Some(Founder { consent, signer });
        match keying {
            Keying::Found => self.keep_keyring(keyring, key, cx),
            Keying::ForAct => self.act(cx),
            Keying::ForDone => self.done(cx),
        }
    }

    fn keep_keyring(&mut self, keyring: String, key: Vec<u8>, cx: &mut Context<Self>) {
        let Some(record) = self.record.clone() else {
            return;
        };
        let record = Record {
            keyring: Some(keyring),
            ..record
        };
        self.record = Some(record.clone());
        let keeping = (self.write_record)(Some(record));
        self.keeping = Some(spawn_on_runtime(cx, keeping, move |this, kept, cx| {
            this.keeping = None;
            match kept {
                Ok(()) => this.tell(Said::Keyed(key), cx),
                Err(error) => this.fail(error, cx),
            }
        }));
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
                self.edit(|state| state.node = None, cx);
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
        };
        self.code = None;
        self.opening = None;
        self.stage(Stage::Opening(opening), cx);
        self.open_again(cx);
    }

    pub fn open_again(&mut self, cx: &mut Context<Self>) {
        let Stage::Opening(opening) = &self.state.stage else {
            return;
        };
        let origin = opening.endpoint.clone();
        let source = (self.reach.status)(&origin);
        self.opening_reason(None, cx);
        self.begin(cx);
        self.call = Some(spawn_on_runtime(cx, source(), move |this, result, cx| {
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
                Err(error) => this.fail(error.to_string(), cx),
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
        self.show(Screen::Connect, cx);
        cx.notify();
        target.update(cx, |there, cx| {
            there.state = state;
            there.record = record;
            there.founder = founder;
            there.opening = opening;
            there.look_up(cx);
        });
    }

    fn look_up(&mut self, cx: &mut Context<Self>) {
        self.show(Screen::Founding, cx);
        self.edit(|state| state.busy = false, cx);
        self.account.update(cx, |account, cx| {
            account.ask_key(cx);
            if matches!(account.get().key, crate::backend::KeySeat::Failed(_)) {
                account.open_device_key(cx);
            }
            account.resolve_unanswered(cx);
        });
        self.arrival(cx);
    }

    fn opening_reason(&mut self, why: Option<String>, cx: &mut Context<Self>) {
        self.edit(
            |state| {
                if let Stage::Opening(opening) = &mut state.stage {
                    opening.stopped = why;
                    opening.missing = false;
                }
            },
            cx,
        );
    }

    fn arrival(&mut self, cx: &mut Context<Self>) {
        let (Stage::Opening(_), Some(opening)) = (&self.state.stage, &self.opening) else {
            return;
        };
        let reaching = self.state.busy || !self.state.error.is_empty();
        if reaching {
            return;
        }
        let session = self.session.read(cx).get();
        if let Some(why) = unreached(session) {
            return self.opening_reason(Some(why), cx);
        }
        let account = self.account.read(cx);
        let state = account.get();
        let failure = match &state.key {
            crate::backend::KeySeat::Failed(why) => Some(why.as_str()),
            crate::backend::KeySeat::Closed
            | crate::backend::KeySeat::Locked
            | crate::backend::KeySeat::Password => {
                Some("The founder’s key is not open on this device.")
            }
            _ => account.lookup_error(),
        };
        let lookup = Lookup {
            chain: account.seat().chain(),
            signer: state.signer_key(),
            account: state.account.as_ref().map(Option::is_some),
            failure,
        };
        let connected = session.connected.then_some(session.chain.as_str());
        match opening.arrival(connected, lookup) {
            Arrival::Desk => {
                self.opening = None;
                self.founder = None;
                self.forget(cx);
                self.edit(|state| state.node = None, cx);
                self.stage(Stage::Closed, cx);
                self.account.update(cx, |account, cx| account.arrived(cx));
            }
            Arrival::NoAccount => {
                self.edit(|state| {
                    if let Stage::Opening(opening) = &mut state.stage {
                        opening.missing = true;
                        opening.stopped = Some("This network has no account for the founder’s key. Forget this founding to start over.".into());
                    }
                }, cx);
            }
            Arrival::Stopped(why) => self.opening_reason(Some(why), cx),
            Arrival::Waiting => self.opening_reason(None, cx),
        }
    }

    fn sealing_for(&self) -> Option<(Vec<u8>, String)> {
        let Stage::Attached(attached) = &self.state.stage else {
            return None;
        };
        let heard = attached.heard.as_ref()?;
        let node = founding::sealing_for(&heard.waiting)?;
        Some((node.to_vec(), attached.endpoint.clone()))
    }

    pub fn remove_login(&mut self, login: &LoginId, cx: &mut Context<Self>) {
        if let Some(rows) = self.preparation.remove(login) {
            self.edit(|state| state.logins = rows, cx);
        }
    }

    pub fn add_account(&mut self, cx: &mut Context<Self>) {
        self.adding_at(Some(Adding::Providers), cx);
    }

    pub fn pick_provider(&mut self, provider: &'static Provider, cx: &mut Context<Self>) {
        let ways = Adding::Ways {
            provider,
            way: None,
        };
        let opened = self.adding_at(Some(ways), cx);
        if !opened {
            return;
        }
        if let [only] = provider.ways {
            self.pick_way(*only, cx);
        }
    }

    pub fn pick_way(&mut self, way: Way, cx: &mut Context<Self>) {
        let Some(Adding::Ways { provider, .. }) = self.state.adding else {
            return;
        };
        let picked = Adding::Ways {
            provider,
            way: Some(way),
        };
        let opened = self.adding_at(Some(picked), cx);
        if !opened {
            return;
        }
        if let Way::Plan(plan) = way {
            self.begin_login(provider, plan, cx);
        }
    }

    pub fn back_to_providers(&mut self, cx: &mut Context<Self>) {
        self.adding_at(Some(Adding::Providers), cx);
    }

    pub fn cancel_adding(&mut self, cx: &mut Context<Self>) {
        self.adding_at(None, cx);
    }

    pub fn changing(&self) -> bool {
        self.call.is_some()
    }

    fn adding_at(&mut self, adding: Option<Adding>, cx: &mut Context<Self>) -> bool {
        if self.changing() {
            return false;
        }
        self.catching = None;
        self.edit(
            |state| {
                state.adding = adding;
                state.login = None;
                state.error.clear();
            },
            cx,
        );
        true
    }

    fn begin_login(
        &mut self,
        provider: &'static Provider,
        plan: ModelPlan,
        cx: &mut Context<Self>,
    ) {
        let name = free_name(provider, &self.state);
        let begun = match sign_in::begin(plan) {
            Ok(begun) => begun,
            Err(failed) => return self.fail(founding::said(failed), cx),
        };
        cx.open_url(&begun.url);
        let login = Login {
            id: begun.login,
            url: begun.url.clone(),
            provider: provider.id.to_owned(),
            name,
        };
        self.edit(
            |state| {
                state.busy = false;
                state.error.clear();
                state.login = Some(login);
            },
            cx,
        );
        let url = begun.url;
        let back = async move { founding::came_back(&url).await };
        self.catching = Some(spawn_on_runtime(cx, back, |this, pasted, cx| {
            this.catching = None;
            if let Some(pasted) = pasted {
                this.finish_login(pasted, cx);
            }
        }));
    }

    pub fn finish_login(&mut self, pasted: String, cx: &mut Context<Self>) {
        let Some(login) = self.state.login.clone() else {
            return;
        };
        let pasted = pasted.trim().to_owned();
        if pasted.is_empty() {
            return self.fail("Paste the code, or the address the browser ended on.", cx);
        }
        let Login {
            id, provider, name, ..
        } = login;
        if self.preflighting() {
            let login = LoginId {
                provider,
                name: name.clone(),
            };
            let checking = async move { preflight::finish(&id, &pasted, name).await };
            return self.check(login, checking, cx);
        }
        let Some(owner) = self.owner(cx) else {
            return self.fail("Your account is not made yet.", cx);
        };
        let (client, network) = self.reached(cx);
        let to = (provider, name);
        let job = async move {
            let seat = Seat::new(client, &network)?;
            founding::signed_in(&seat.node(), owner, &id, &pasted, to).await
        };
        self.changed(job, cx);
    }

    pub fn add_key(&mut self, name: String, key: String, cx: &mut Context<Self>) {
        let Some(Adding::Ways {
            provider,
            way: Some(Way::Key(wire)),
        }) = self.state.adding
        else {
            return;
        };
        let name = name.trim().to_owned();
        if name.is_empty() {
            return self.fail("Name the model first.", cx);
        }
        let key = key.trim().to_owned();
        if key.is_empty() {
            return self.fail("Paste the API key.", cx);
        }
        let keyed = Keyed {
            wire,
            base: wire.base().to_owned(),
            key,
        };
        if self.preflighting() {
            let login = LoginId {
                provider: provider.id.to_owned(),
                name: name.clone(),
            };
            return self.check(login, preflight::key(keyed, name), cx);
        }
        let Some(owner) = self.owner(cx) else {
            return self.fail("Your account is not made yet.", cx);
        };
        let (client, network) = self.reached(cx);
        let to = (provider.id.to_owned(), name);
        let job = async move {
            let seat = Seat::new(client, &network)?;
            founding::keyed(&seat.node(), owner, keyed, to).await
        };
        self.changed(job, cx);
    }

    fn preflighting(&self) -> bool {
        matches!(self.state.stage, Stage::Details | Stage::Attached(_))
    }

    fn check(
        &mut self,
        login: LoginId,
        checking: impl Future<Output = Result<Outcome, String>> + 'static,
        cx: &mut Context<Self>,
    ) {
        if self.call.is_some() {
            return;
        }
        self.catching = None;
        let target = self.waiting().cloned();
        self.begin(cx);
        self.call = Some(spawn_on_runtime(cx, checking, move |this, result, cx| {
            this.call = None;
            this.edit(
                |state| {
                    state.busy = false;
                    state.login = None;
                    state.adding = None;
                },
                cx,
            );
            if this.waiting() != target.as_ref() {
                return;
            }
            match target {
                None | Some(Waiting::Details { .. }) => {
                    match this.preparation.checked(login, result) {
                        Ok(rows) => {
                            this.edit(|state| state.logins = rows, cx);
                        }
                        Err(why) => this.fail(why, cx),
                    }
                }
                Some(waiting) => {
                    let checked = match result.and_then(Outcome::ready) {
                        Ok(checked) => checked,
                        Err(why) => return this.fail(why, cx),
                    };
                    let Some((node, _)) = this.sealing_for() else {
                        return;
                    };
                    let account = match checked.seal(&node) {
                        Ok(account) => account,
                        Err(why) => return this.fail(why, cx),
                    };
                    let said = match waiting {
                        Waiting::Stopped { .. } => Said::AddModel(account),
                        _ => Said::Reply(Reply::ModelAccount(account)),
                    };
                    this.tell(said, cx);
                }
            }
        }));
    }

    pub fn remove(&mut self, provider: String, name: String, cx: &mut Context<Self>) {
        let (client, network) = self.reached(cx);
        let job = async move {
            let seat = Seat::new(client, &network)?;
            founding::remove_model(&seat.node(), &provider, &name).await
        };
        self.changed(job, cx);
    }

    pub fn open_models(&mut self, cx: &mut Context<Self>) {
        self.edit(
            |state| {
                state.login = None;
                state.adding = None;
                state.error.clear();
            },
            cx,
        );
        self.show(Screen::Models, cx);
        self.list_models(cx);
    }

    pub fn leave_models(&mut self, cx: &mut Context<Self>) {
        self.call = None;
        self.listing = None;
        self.catching = None;
        self.edit(
            |state| {
                state.busy = false;
                state.asking = false;
                state.login = None;
                state.adding = None;
                state.error.clear();
            },
            cx,
        );
        self.account.update(cx, |account, cx| account.show_desk(cx));
    }

    fn list_models(&mut self, cx: &mut Context<Self>) {
        let (client, network) = self.reached(cx);
        self.edit(|state| state.asking = true, cx);
        self.listing = Some(cx.spawn(async move |this, cx| {
            let listing = async {
                use futures::StreamExt as _;
                let seat = Seat::new(client.clone(), &network)?;
                let unheard = |error: noded_client::Error| error.to_string();
                let model_wrote = client.changed_keys(model::PROGRAM).await.map_err(unheard)?;
                let model_wrote = model_wrote.map(|wrote| wrote.map(drop).map_err(unheard));
                let seen = |accounts: Vec<ModelAccount>| {
                    let shown = |state: &mut FoundingState| {
                        state.busy = false;
                        state.accounts = accounts;
                    };
                    let _ = this.update(cx, |this, cx| this.edit(shown, cx));
                };
                let pool = founding::ready_providers(&seat.node(), model_wrote, seen).await?;
                harness_lists(&client, &network, pool).await
            };
            let listed = on_runtime(listing).await;
            let _ = this.update(cx, |this, cx| this.listed(listed, cx));
        }));
    }

    fn listed(&mut self, listed: Result<Vec<Offered>, String>, cx: &mut Context<Self>) {
        self.listing = None;
        self.edit(|state| state.asking = false, cx);
        match listed {
            Ok(models) => self.edit(
                |state| {
                    state.busy = false;
                    state.models = models;
                },
                cx,
            ),
            Err(error) => {
                self.fail(error, cx);
                false
            }
        };
    }

    fn reached(&self, cx: &Context<Self>) -> (noded_client::Client, crate::backend::NetworkSeat) {
        let account = self.account.read(cx);
        (account.client(), account.seat().clone())
    }

    fn owner(&self, cx: &Context<Self>) -> Option<u64> {
        match self.account.read(cx).get().account {
            Some(Some((number, _))) => Some(number),
            _ => None,
        }
    }

    fn changed(
        &mut self,
        job: impl Future<Output = Result<(), String>> + 'static,
        cx: &mut Context<Self>,
    ) {
        self.begin(cx);
        self.call = Some(spawn_on_runtime(cx, job, Self::change_done));
    }

    fn change_done(&mut self, done: Result<(), String>, cx: &mut Context<Self>) {
        self.call = None;
        self.catching = None;
        let added = done.is_ok();
        self.edit(
            |state| {
                state.login = None;
                if added {
                    state.adding = None;
                }
            },
            cx,
        );
        match done {
            Ok(()) => self.list_models(cx),
            Err(error) => self.fail(error, cx),
        }
    }
}

fn chain_of(record: &Record) -> Option<ducktape_teardown::Chain> {
    let (name, founded) = record.consent.clone()?;
    Some(ducktape_teardown::Chain { name, founded })
}

impl Record {
    fn chain_to_locate(&self) -> Option<ducktape_teardown::Chain> {
        if self.workspace.is_some() {
            return None;
        }
        chain_of(self)
    }
}

async fn removed_here(
    computer: &dyn ducktape_teardown::Computer,
    workspace: Option<std::path::PathBuf>,
    chain: Option<ducktape_teardown::Chain>,
) -> Result<(), String> {
    if let Some(workspace) = workspace {
        computer.stop_node(workspace.clone()).await?;
        let deleting = ducktape_teardown::What::Workspace(workspace);
        gone(computer.remove(deleting).await?)?;
    }
    let places = match &chain {
        Some(chain) => computer.places(chain).await?,
        None => Vec::new(),
    };
    for place in places {
        gone(computer.remove(place.what).await?)?;
    }
    Ok(())
}

fn gone(ended: ducktape_teardown::Ended) -> Result<(), String> {
    match ended {
        ducktape_teardown::Ended::Done | ducktape_teardown::Ended::Gone => Ok(()),
        ducktape_teardown::Ended::Refused(why) => Err(why),
    }
}

async fn kept() -> Result<Option<Record>, String> {
    let read = rt::task::blocking(|| match crate::contract::os().secrets() {
        Some(store) => store.get(RECORD),
        None => Ok(None),
    })
    .await;
    let read =
        read.map_err(|_| "reading the founding this device keeps did not finish".to_owned())?;
    let Some(bytes) = read.map_err(|refused| refused.sentence())? else {
        return Ok(None);
    };
    let record = serde_json::from_slice(&bytes).map_err(|error| error.to_string())?;
    Ok(Some(record))
}

async fn keep(record: Option<Record>) -> Result<(), String> {
    let bytes = match &record {
        Some(record) => Some(serde_json::to_vec(record).map_err(|error| error.to_string())?),
        None => None,
    };
    let kept = rt::task::blocking(move || match crate::contract::os().secrets() {
        Some(store) => store.set(RECORD, bytes.as_deref()),
        None => Ok(()),
    })
    .await;
    let kept = kept.map_err(|_| "keeping the founding on this device did not finish".to_owned())?;
    kept.map_err(|refused| refused.sentence())
}

async fn harness_lists(
    client: &crate::backend::RpcClient,
    network: &crate::backend::NetworkSeat,
    pool: Vec<(String, u64)>,
) -> Result<Vec<Offered>, String> {
    use futures::StreamExt as _;
    let providers: Vec<String> = pool.into_iter().map(|(provider, _)| provider).collect();
    let unheard = |error: noded_client::Error| error.to_string();
    let mut wrote = client.changed_keys(HARNESS).await.map_err(unheard)?;
    let (_, mut offered) = offered_by(client, network, &providers, true).await?;
    loop {
        let unlisted = offered.is_empty();
        let listing = !providers.is_empty();
        if !(unlisted & listing) {
            return Ok(offered);
        }
        let Some(change) = wrote.next().await else {
            return Err(
                "The node stopped telling harness's writes before any model was listed.".to_owned(),
            );
        };
        change.map_err(unheard)?;
        offered = offered_by(client, network, &providers, false).await?.1;
    }
}

async fn offered_by(
    client: &crate::backend::RpcClient,
    network: &crate::backend::NetworkSeat,
    providers: &[String],
    ask: bool,
) -> Result<(u64, Vec<Offered>), String> {
    let seat = Seat::new(client.clone(), network)?;
    let (mut offered, mut failed, mut at) = (Vec::new(), None, 0);
    for provider in providers {
        let listed = match ask {
            true => founding::models(&seat.node(), provider).await,
            false => founding::listed(&seat.node(), provider).await,
        };
        let listed = match listed {
            Ok((height, listed)) => {
                at = at.max(height);
                listed
            }
            Err(error) => {
                failed.get_or_insert(error);
                continue;
            }
        };
        let each = listed.into_iter().map(|(id, name)| Offered {
            provider: provider.clone(),
            id,
            name,
        });
        offered.extend(each);
    }
    match (offered.is_empty(), failed) {
        (true, Some(error)) => Err(error),
        _ => Ok((at, offered)),
    }
}

pub fn newest(models: &[Offered]) -> Vec<usize> {
    let mut held: Vec<(&str, &str, Vec<u64>, usize)> = Vec::new();
    for (nth, model) in models.iter().enumerate() {
        let (family, version) = versioned(&model.name);
        let kin = held
            .iter_mut()
            .find(|(provider, kin, ..)| *provider == model.provider.as_str() && *kin == family);
        match kin {
            Some(kin) if version > kin.2 => {
                kin.2 = version;
                kin.3 = nth;
            }
            Some(_) => {}
            None => held.push((&model.provider, family, version, nth)),
        }
    }
    held.into_iter().map(|(.., nth)| nth).collect()
}

fn versioned(name: &str) -> (&str, Vec<u64>) {
    let Some((family, last)) = name.trim().rsplit_once(' ') else {
        return (name, Vec::new());
    };
    let version: Option<Vec<u64>> = last.split('.').map(|part| part.parse().ok()).collect();
    match version {
        Some(version) => (family, version),
        None => (name, Vec::new()),
    }
}

pub fn model_name(models: &[Offered], nth: usize) -> &str {
    let Some(model) = models.get(nth) else {
        return "";
    };
    let first = |name: &str| name.split_once(' ').map(|(word, _)| word.len());
    let word = first(&model.name).map(|len| &model.name[..len]);
    let theirs = models
        .iter()
        .filter(|other| other.provider == model.provider);
    let shared = word.filter(|word| {
        let mut theirs = theirs.clone();
        theirs.all(|other| other.name.split_once(' ').map(|(head, _)| head) == Some(*word))
    });
    match shared {
        Some(word) => model.name[word.len()..].trim_start(),
        None => &model.name,
    }
}

fn free_name(provider: &Provider, state: &FoundingState) -> String {
    let base = provider.name.to_lowercase();
    let held = |name: &str| {
        let saved = state.accounts.iter().any(|account| account.name == name);
        saved || state.logins.iter().any(|row| row.login.name == name)
    };
    let numbered = |nth: usize| match nth {
        1 => base.clone(),
        nth => format!("{base}-{nth}"),
    };
    (1..)
        .map(numbered)
        .find(|name| !held(name))
        .unwrap_or_else(|| base.clone())
}

fn unreached(session: &SessionState) -> Option<String> {
    let given_up = !session.connected & !session.connecting;
    match &session.link {
        Link::Disconnected(why) => Some(format!("Your node can't be reached: {why}.")),
        Link::Reconnecting => {
            Some("Your node stopped answering. ducktape keeps reaching for it.".to_owned())
        }
        Link::Connected if given_up & !session.error.is_empty() => Some(session.error.clone()),
        Link::Connected => None,
    }
}

fn first_stage() -> Stage {
    match crate::contract::os().local_node() {
        Some(_) => Stage::Where,
        None => Stage::Address,
    }
}

fn first_watch() -> Watching {
    Watching {
        founding: 0,
        seen: 0,
    }
}

fn install_steps(reached: usize) -> Vec<Step> {
    let steps = INSTALL.iter().map(|(title, caption)| Step {
        title: (*title).to_owned(),
        caption: (*caption).to_owned(),
        progress: Progress::Waiting,
    });
    let mut steps: Vec<Step> = steps.collect();
    reach(&mut steps, reached);
    steps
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
