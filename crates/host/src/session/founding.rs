//! Founding a network from this app and the model accounts its node holds: the setup code's
//! channel to an unfounded node, the founding, the halo code placed once the founder's account is
//! made, and the accounts the model program keeps for that node.

use std::collections::BTreeSet;
use std::future::Future;
use std::sync::Arc;

use super::{
    Account, AccountStep, Link, Screen, Session, SessionState, Slice, on_runtime, spawn_on_runtime,
};
use crate::backend::founding::{Seat, founder_key};
use crate::backend::rpc_client;
use crate::contract::{Installed, LocalNode};
use ducktape_founding::sign_in::{self, Keyed, Wire};
use ducktape_founding::{self as founding, Facts, Founded, Member, ModelAccount, Onboarding};
use gpui_kit::{App, Context, Entity, Subscription, Task};
use noded_client::Signer;
use noded_client::wire::{Found, Offered as Offering};
use view_wire::methods::ModelPlan;

pub static PROVIDERS: [Provider; 2] = [
    Provider {
        id: "anthropic",
        name: "Claude",
        company: "Anthropic",
        ways: &[Way::Plan(ModelPlan::Claude), Way::Key(Wire::Anthropic)],
    },
    Provider {
        id: "openai",
        name: "ChatGPT",
        company: "OpenAI",
        ways: &[Way::Plan(ModelPlan::ChatGpt), Way::Key(Wire::OpenAi)],
    },
];
pub const HARNESS: &str = "harness";
const MODEL: &str = "model";
const CROSSPOND: &str = "crosspond";
const ACCOUNT_STEP: usize = 1;
const VOTE_STEP: usize = 2;
const CODES_STEP: usize = 3;
const MODEL_STEP: usize = 4;
const INSTALL: [(&str, &str); 3] = [
    (
        "Download ducktape",
        "The latest release, checked against its published sha256.",
    ),
    (
        "Start it in the background",
        "Starts again when you log in.",
    ),
    ("Wait for it to answer", "Then founding opens by itself."),
];
const STARTING_STEP: usize = 1;
const ANSWERING_STEP: usize = 2;
const FOUNDING_STEP: usize = 1;

/// What the founding and models screens draw.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FoundingState {
    pub endpoint: String,
    pub node: Vec<u8>,
    pub halo_key: Vec<u8>,
    pub read: Vec<String>,
    pub halo: Vec<String>,
    pub halo_picked: Option<usize>,
    pub network: String,
    pub busy: bool,
    pub error: String,
    pub steps: Vec<Step>,
    pub accounts: Vec<ModelAccount>,
    pub adding: Option<Adding>,
    pub login: Option<Login>,
    pub catalog: Option<Vec<Offering>>,
    pub picked: Vec<String>,
    pub models: Vec<Offered>,
    pub asking: bool,
    pub model: Option<usize>,
    pub onboarding: Option<Result<Onboarding, String>>,
    pub models_next: ModelsNext,
    pub place: NodeAt,
    pub install: Vec<Step>,
    pub found: Vec<Step>,
    pub team: Vec<Step>,
    pub node_workspace: Option<std::path::PathBuf>,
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

/// Where the models screen goes on: a new network's team, or back to the desk it was opened from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ModelsNext {
    #[default]
    Team,
    Desk,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offered {
    pub provider: String,
    pub id: String,
    pub name: String,
}

impl FoundingState {
    pub fn offered(&self) -> &[Offering] {
        self.catalog.as_deref().unwrap_or_default()
    }

    pub fn runs(&self, program: &str) -> bool {
        self.running().contains(program)
    }

    fn running(&self) -> BTreeSet<&str> {
        let picked = |offered: &&Offering| offered.required || self.picked.contains(&offered.id);
        let mut open: Vec<&str> = self
            .offered()
            .iter()
            .filter(picked)
            .map(|offered| offered.id.as_str())
            .collect();
        let mut running = BTreeSet::new();
        while let Some(id) = open.pop() {
            if !running.insert(id) {
                continue;
            }
            let needs = self.offered().iter().find(|offered| offered.id == id);
            open.extend(
                needs
                    .into_iter()
                    .flat_map(|offered| offered.needs.iter().map(String::as_str)),
            );
        }
        running
    }
}

/// A browser sign-in begun: its id, the page to sign in at, and the account it makes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Login {
    pub id: String,
    pub url: String,
    pub provider: String,
    pub name: String,
}

/// A provider whose accounts the node takes, and the ways one is added.
#[derive(Debug, PartialEq, Eq)]
pub struct Provider {
    pub id: &'static str,
    pub name: &'static str,
    pub company: &'static str,
    pub ways: &'static [Way],
}

/// A way an account is added.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    /// A plan, signed in to in the browser.
    Plan(ModelPlan),
    /// An API key, called at its wire's base.
    Key(Wire),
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

pub fn provider_named(id: &str) -> Option<&'static Provider> {
    PROVIDERS.iter().find(|provider| provider.id == id)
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

/// One setting-up step as the progress screen lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    pub title: String,
    pub caption: String,
    pub progress: Progress,
}

/// Where a setting-up step stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Progress {
    /// Not started.
    Waiting,
    /// Under way.
    Running,
    /// Done.
    Done,
    /// Stopped; the error says why.
    Failed,
}

/// What is left to set up on the founded network.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Work {
    /// The founder's account made.
    Account,
    Vote,
    Codes,
    /// model's halo code placed on the founder's node.
    Model,
    Link,
}

/// What the founded network sets up after the founder's account.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Setup {
    models: bool,
    links: bool,
}

impl Work {
    fn step(self, setup: Setup) -> usize {
        match self {
            Work::Account => ACCOUNT_STEP,
            Work::Vote => VOTE_STEP,
            Work::Codes => CODES_STEP,
            Work::Model => MODEL_STEP,
            Work::Link => CODES_STEP + 1 + usize::from(setup.models),
        }
    }

    fn next(self, setup: Setup) -> Option<Work> {
        match self {
            Work::Account => Some(Work::Vote),
            Work::Vote => Some(Work::Codes),
            Work::Codes if setup.models => Some(Work::Model),
            Work::Codes | Work::Model if setup.links => Some(Work::Link),
            Work::Codes | Work::Model | Work::Link => None,
        }
    }
}

/// A step of the team Start makes, in the order `FoundingState::team` lists them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Team {
    Accounts,
    Files,
    Rooms,
    Hello,
}

/// What a team step answers: the members it made, the step after it, or the room the team greets in.
enum Teamed {
    Members(Vec<Member>),
    Next(Team),
    Greeted(String),
}

/// What Start carries from one team step to the next.
struct Starting {
    founder: u64,
    onboarding: Onboarding,
    model: (String, String),
    members: Vec<Member>,
    open: OpenRoom,
}

type OpenRoom = Box<dyn FnOnce(String, &mut App)>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Seen {
    Nothing,
    NoAccount,
    Genesis,
}

pub struct Founding {
    state: FoundingState,
    screen: Entity<Slice<Screen>>,
    session: Entity<Session>,
    account: Entity<Account>,
    code: Option<node_seal::SetupCode>,
    chosen: Option<(String, u64)>,
    pending: Option<Work>,
    founder: Option<u64>,
    seen: Seen,
    call: Option<Task<()>>,
    found_call: Option<Task<()>>,
    cataloging: Option<Task<()>>,
    catching: Option<Task<()>>,
    listing: Option<Task<()>>,
    naming: Option<(String, String)>,
    _account: Subscription,
    _screen: Subscription,
    _session: Subscription,
}

impl Founding {
    pub fn new(
        screen: Entity<Slice<Screen>>,
        session: Entity<Session>,
        account: Entity<Account>,
        cx: &mut Context<Self>,
    ) -> Self {
        let observing = cx.observe(&account, |this, account, cx| {
            this.account_moved(&account, cx)
        });
        let showing = cx.observe(&screen, |this, screen, cx| this.screen_moved(&screen, cx));
        let hearing = cx.observe(&session, |this, session, cx| {
            this.session_moved(&session, cx)
        });
        Self {
            state: FoundingState::default(),
            screen,
            session,
            account,
            code: None,
            chosen: None,
            pending: None,
            founder: None,
            seen: Seen::Nothing,
            call: None,
            found_call: None,
            cataloging: None,
            catching: None,
            listing: None,
            naming: None,
            _account: observing,
            _screen: showing,
            _session: hearing,
        }
    }

    pub fn get(&self) -> &FoundingState {
        &self.state
    }

    pub fn found_in_flight(&self) -> bool {
        self.found_call.is_some()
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
                let running = state.install.iter_mut();
                let running = running.filter(|step| step.progress == Progress::Running);
                running.for_each(|step| step.progress = Progress::Failed);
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

    pub fn clear_error(&mut self, cx: &mut Context<Self>) {
        self.edit(|state| state.error.clear(), cx);
    }

    pub fn open(&mut self, cx: &mut Context<Self>) {
        self.call = None;
        self.found_call = None;
        self.code = None;
        self.edit(
            |state| {
                state.busy = false;
                state.error.clear();
            },
            cx,
        );
        self.show(node_screen(), cx);
    }

    pub fn back(&mut self, cx: &mut Context<Self>) {
        if !self.found_in_flight() {
            self.call = None;
            self.edit(
                |state| {
                    state.busy = false;
                    state.error.clear();
                    state.found.clear();
                },
                cx,
            );
        }
        match *self.screen.read(cx).get() {
            Screen::Found => {
                self.code = None;
                self.show(node_screen(), cx)
            }
            Screen::Setup | Screen::Installing => {
                self.code = None;
                self.edit(|state| state.install.clear(), cx);
                self.show(before_setup(), cx)
            }
            Screen::Start => self.show(Screen::Models, cx),
            _ => {
                self.code = None;
                self.show(Screen::Connect, cx)
            }
        }
    }

    pub fn pick_place(&mut self, place: NodeAt, cx: &mut Context<Self>) {
        self.edit(|state| state.place = place, cx);
    }

    pub fn place(&mut self, cx: &mut Context<Self>) {
        match self.state.place {
            NodeAt::Here => self.install(cx),
            NodeAt::Elsewhere => self.show(Screen::Setup, cx),
        }
    }

    fn install(&mut self, cx: &mut Context<Self>) {
        let Some(local) = crate::contract::os().local_node() else {
            return self.show(Screen::Setup, cx);
        };
        if self.state.busy {
            return;
        }
        self.begin(cx);
        self.edit(
            |state| {
                state.install = install_steps(0);
                state.node_workspace = None;
            },
            cx,
        );
        self.show(Screen::Installing, cx);
        self.call = Some(spawn_on_runtime(
            cx,
            local.workspace(),
            move |this, workspace, cx| this.chose(local, workspace, cx),
        ));
    }

    fn chose(
        &mut self,
        local: &'static dyn LocalNode,
        workspace: Result<std::path::PathBuf, String>,
        cx: &mut Context<Self>,
    ) {
        self.call = None;
        let workspace = match workspace {
            Ok(workspace) => workspace,
            Err(error) => return self.fail(error, cx),
        };
        self.edit(|state| state.node_workspace = Some(workspace.clone()), cx);
        self.call = Some(spawn_on_runtime(
            cx,
            local.fetch(workspace.clone()),
            move |this, fetched, cx| this.fetched(local, workspace, fetched, cx),
        ));
    }

    fn fetched(
        &mut self,
        local: &'static dyn LocalNode,
        workspace: std::path::PathBuf,
        fetched: Result<std::path::PathBuf, String>,
        cx: &mut Context<Self>,
    ) {
        self.call = None;
        let binary = match fetched {
            Ok(binary) => binary,
            Err(error) => return self.fail(error, cx),
        };
        self.edit(|state| state.install = install_steps(STARTING_STEP), cx);
        let installing = local.install(binary, workspace);
        self.call = Some(spawn_on_runtime(cx, installing, Self::installed));
    }

    fn installed(&mut self, installed: Result<Installed, String>, cx: &mut Context<Self>) {
        self.call = None;
        let installed = match installed {
            Ok(installed) => installed,
            Err(error) => return self.fail(error, cx),
        };
        let Some(code) = installed.setup_code else {
            let founded = "The node installed for this founding holds a network already.";
            return self.fail(founded, cx);
        };
        self.edit(
            |state| {
                state.busy = false;
                state.install = install_steps(ANSWERING_STEP);
            },
            cx,
        );
        self.ask(installed.address, code, cx);
    }

    pub fn ask(&mut self, endpoint: String, code: String, cx: &mut Context<Self>) {
        if self.state.busy {
            return;
        }
        let Some(origin) = noded_client::endpoint::endpoint_origin(&endpoint) else {
            return self.fail(noded_client::endpoint::ENDPOINT_REFUSAL, cx);
        };
        let code = match founding::code(&code) {
            Ok(code) => code,
            Err(error) => return self.fail(error, cx),
        };
        self.code = Some(code.clone());
        self.begin(cx);
        let asked = origin.clone();
        let work = async move { founding::facts(&rpc_client(&asked), &code).await };
        self.call = Some(spawn_on_runtime(cx, work, move |this, answer, cx| {
            this.facts(origin, answer, cx)
        }));
    }

    fn facts(&mut self, origin: String, answer: Result<Facts, String>, cx: &mut Context<Self>) {
        self.call = None;
        match answer {
            Ok(Facts { node, halo }) => {
                self.edit(
                    |state| {
                        state.busy = false;
                        state.endpoint = origin;
                        state.node = node;
                        state.halo_picked = (!halo.is_empty()).then_some(0);
                        state.halo = halo;
                        state.install.clear();
                    },
                    cx,
                );
                self.show(Screen::Found, cx);
                self.load_catalog(cx);
            }
            Err(error) => self.fail(error, cx),
        }
    }

    fn load_catalog(&mut self, cx: &mut Context<Self>) {
        let Some(code) = self.code.clone() else {
            return;
        };
        let endpoint = self.state.endpoint.clone();
        let work = async move {
            let setup = rpc_client(&endpoint);
            let catalog = founding::catalog(&setup, &code).await?;
            let onboarding = founding::onboarding(&setup, &code).await;
            Ok::<_, String>((catalog, onboarding))
        };
        self.cataloging = Some(spawn_on_runtime(cx, work, |this, answer, cx| {
            this.catalogued(answer, cx)
        }));
    }

    fn catalogued(
        &mut self,
        answer: Result<(Vec<Offering>, Result<Onboarding, String>), String>,
        cx: &mut Context<Self>,
    ) {
        self.cataloging = None;
        match answer {
            Ok((catalog, onboarding)) => {
                self.edit(
                    |state| {
                        let founded = catalog.iter().filter(|offered| offered.founded);
                        state.picked = founded.map(|offered| offered.id.clone()).collect();
                        state.catalog = Some(catalog);
                        state.onboarding = Some(onboarding);
                    },
                    cx,
                );
            }
            Err(error) => self.fail(error, cx),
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

    pub fn pick_halo(&mut self, picked: Option<usize>, cx: &mut Context<Self>) {
        self.edit(|state| state.halo_picked = picked, cx);
    }

    pub fn name(&mut self, network: String, other_halo: String, cx: &mut Context<Self>) {
        let network = network.trim().to_owned();
        if network.is_empty() {
            return self.fail("Name the network first.", cx);
        }
        if let Err(refused) = ducklink::network_label(&network) {
            return self.fail(refused.sentence, cx);
        }
        let halo = match self.state.halo_picked {
            Some(nth) => self.state.halo.get(nth).cloned().unwrap_or_default(),
            None => other_halo.trim().to_owned(),
        };
        if halo.is_empty() {
            return self.fail("Say where members reach this node.", cx);
        }
        self.naming = Some((network, halo));
        self.clear_error(cx);
        self.found(cx);
    }

    pub fn found(&mut self, cx: &mut Context<Self>) {
        if self.state.busy {
            return;
        }
        let Some((network, halo)) = self.naming.clone() else {
            return self.show(Screen::Found, cx);
        };
        let Some(code) = self.code.clone() else {
            return self.show(node_screen(), cx);
        };
        if self.state.catalog.is_none() {
            if self.cataloging.is_none() {
                self.load_catalog(cx);
            }
            return self.fail(
                "The node's apps aren't listed yet: found once they are.",
                cx,
            );
        }
        let time = match &self.chosen {
            Some((chosen, time)) if *chosen == network => *time,
            _ => now_ms(),
        };
        self.chosen = Some((network.clone(), time));
        self.begin(cx);
        let steps = found_steps(&network, &self.state.endpoint);
        self.edit(|state| state.found = steps, cx);
        let named = network.clone();
        let key = async move { founder_key(&named, time).await };
        self.found_call = Some(spawn_on_runtime(cx, key, move |this, key, cx| {
            this.keyed(code, (network, halo, time), key, cx)
        }));
    }

    fn keyed(
        &mut self,
        code: node_seal::SetupCode,
        (network, halo, time): (String, String, u64),
        key: Result<Arc<dyn Signer>, String>,
        cx: &mut Context<Self>,
    ) {
        let founder = match key {
            Ok(founder) => founder,
            Err(error) => {
                self.found_call = None;
                self.edit(
                    |state| {
                        state.busy = false;
                        fail_at(&mut state.found, 0, error);
                    },
                    cx,
                );
                return;
            }
        };
        self.edit(|state| reach(&mut state.found, FOUNDING_STEP), cx);
        let found = Found {
            network: network.clone(),
            time,
            founder: founder.public_key().to_vec(),
            halo: halo.clone(),
            picked: self.state.picked.clone(),
        };
        let endpoint = self.state.endpoint.clone();
        let work = async move { founding::found(&rpc_client(&endpoint), &code, found).await };
        self.found_call = Some(spawn_on_runtime(cx, work, move |this, answer, cx| {
            this.founded(network, halo, answer, cx)
        }));
    }

    fn founded(
        &mut self,
        network: String,
        halo: String,
        answer: Result<Founded, String>,
        cx: &mut Context<Self>,
    ) {
        self.found_call = None;
        match answer {
            Ok(Founded {
                node,
                halo: key,
                read,
            }) => {
                self.code = None;
                self.chosen = None;
                self.pending = Some(Work::Account);
                self.founder = None;
                self.seen = Seen::Nothing;
                self.naming = None;
                let mut steps = vec![
                    step(
                        "Network founded",
                        format!("Reached at {halo}"),
                        Progress::Done,
                    ),
                    step(
                        "Your account",
                        "Signed by this device".to_owned(),
                        Progress::Running,
                    ),
                    step(
                        "Your validator vote",
                        "This node's vote, held by your account".to_owned(),
                        Progress::Waiting,
                    ),
                    step(
                        "Program code",
                        "Held for each program a node of this network can run".to_owned(),
                        Progress::Waiting,
                    ),
                ];
                if self.state.runs(MODEL) {
                    steps.push(step(
                        "Models",
                        "This node holds the model accounts you add".to_owned(),
                        Progress::Waiting,
                    ));
                }
                if self.state.runs(CROSSPOND) {
                    steps.push(step(
                        "Links to other networks",
                        "This node carries the links you approve".to_owned(),
                        Progress::Waiting,
                    ));
                }
                self.edit(
                    |state| {
                        state.busy = false;
                        state.network = network;
                        state.node = node;
                        state.halo_key = key;
                        state.read = read;
                        state.steps = steps;
                        state.found.clear();
                    },
                    cx,
                );
                let endpoint = self.state.endpoint.clone();
                self.session
                    .update(cx, |session, cx| session.connect(endpoint, cx));
            }
            Err(error) => {
                self.edit(
                    |state| {
                        state.busy = false;
                        fail_at(&mut state.found, FOUNDING_STEP, error);
                    },
                    cx,
                );
            }
        }
    }

    pub fn finish_setting_up(&mut self, cx: &mut Context<Self>) {
        self.account.update(cx, |account, cx| account.show_desk(cx));
    }

    pub fn meet_team(&mut self, cx: &mut Context<Self>) {
        if self.state.model.is_none() {
            return self.fail("Pick the agents' model first.", cx);
        }
        self.clear_error(cx);
        self.show(Screen::Start, cx);
    }

    fn list_models(&mut self, cx: &mut Context<Self>) {
        let (client, network) = self.reached(cx);
        self.edit(|state| state.asking = true, cx);
        self.listing = Some(cx.spawn(async move |this, cx| {
            let listing = async {
                use futures::StreamExt as _;
                let seat = Seat::new(client.clone(), network.clone())?;
                let unheard = |error: noded_client::Error| error.to_string();
                let model_wrote = client.changed_keys(MODEL).await.map_err(unheard)?;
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
            Ok(models) => {
                self.edit(
                    |state| {
                        state.busy = false;
                        state.model = newest(&models).first().copied();
                        state.models = models;
                    },
                    cx,
                );
            }
            Err(error) => self.fail(error, cx),
        }
    }

    pub fn pick_model(&mut self, nth: usize, cx: &mut Context<Self>) {
        self.edit(|state| state.model = Some(nth), cx);
    }

    pub fn start(&mut self, open: impl FnOnce(String, &mut App) + 'static, cx: &mut Context<Self>) {
        let state = &self.state;
        let Some(picked) = state.model.and_then(|nth| state.models.get(nth)) else {
            return self.fail(
                "Connect a model account and pick the team's model first.",
                cx,
            );
        };
        let (provider, model) = (picked.provider.clone(), picked.id.clone());
        let founder = match self.account.read(cx).get().account {
            Some(Some((number, _))) => number,
            _ => return self.fail("Your account is not made yet.", cx),
        };
        let onboarding = match self.state.onboarding.clone() {
            Some(Ok(onboarding)) => onboarding,
            Some(Err(why)) => return self.fail(why, cx),
            None => return self.fail("The node gave nothing to start the team with.", cx),
        };
        let steps = team_steps(&onboarding.names(), &onboarding.rooms, &onboarding.room);
        let starting = Starting {
            founder,
            onboarding,
            model: (provider, model),
            members: Vec::new(),
            open: Box::new(open),
        };
        self.begin(cx);
        self.edit(|state| state.team = steps, cx);
        self.team(Team::Accounts, starting, cx);
    }

    fn team(&mut self, step: Team, starting: Starting, cx: &mut Context<Self>) {
        self.edit(|state| reach(&mut state.team, step as usize), cx);
        let (client, network) = {
            let account = self.account.read(cx);
            (account.client(), account.network().to_owned())
        };
        let (founder, onboarding) = (starting.founder, starting.onboarding.clone());
        let members = starting.members.clone();
        let wanted = match step {
            Team::Files => {
                let at = founding::Where {
                    network: &self.state.network,
                    node: &self.state.halo_key,
                    reached: &self.state.endpoint,
                    read: &self.state.read,
                };
                let model = (starting.model.0.as_str(), starting.model.1.as_str());
                founding::team_files(&onboarding, &members, model, &at)
            }
            Team::Accounts | Team::Rooms | Team::Hello => Vec::new(),
        };
        let job = async move {
            let seat = Seat::new(client, network)?;
            let node = seat.node();
            match step {
                Team::Accounts => founding::team_accounts(&node, founder, &onboarding)
                    .await
                    .map(Teamed::Members),
                Team::Files => founding::configure_team(&node, founder, &members, &wanted)
                    .await
                    .map(|()| Teamed::Next(Team::Rooms)),
                Team::Rooms => founding::open_rooms(&node, &onboarding.rooms)
                    .await
                    .map(|()| Teamed::Next(Team::Hello)),
                Team::Hello => {
                    let greeter = members
                        .first()
                        .ok_or_else(|| "the team has no members".to_owned())?;
                    founding::greet(&node, founder, greeter, &onboarding.room)
                        .await
                        .map(Teamed::Greeted)
                }
            }
        };
        self.call = Some(spawn_on_runtime(cx, job, move |this, teamed, cx| {
            this.teamed(step, starting, teamed, cx)
        }));
    }

    fn teamed(
        &mut self,
        step: Team,
        mut starting: Starting,
        teamed: Result<Teamed, String>,
        cx: &mut Context<Self>,
    ) {
        self.call = None;
        match teamed {
            Err(error) => {
                self.edit(
                    |state| {
                        state.busy = false;
                        fail_at(&mut state.team, step as usize, error);
                    },
                    cx,
                );
            }
            Ok(Teamed::Members(members)) => {
                starting.members = members;
                self.team(Team::Files, starting, cx);
            }
            Ok(Teamed::Next(next)) => self.team(next, starting, cx),
            Ok(Teamed::Greeted(room)) => {
                self.listing = None;
                self.edit(
                    |state| {
                        state.busy = false;
                        state.asking = false;
                        let every_step = state.team.len();
                        reach(&mut state.team, every_step);
                    },
                    cx,
                );
                self.account.update(cx, |account, cx| account.show_desk(cx));
                (starting.open)(room, cx);
                self.account.update(cx, |account, cx| account.welcome(cx));
            }
        }
    }

    fn session_moved(&mut self, session: &Entity<Session>, cx: &mut Context<Self>) {
        if self.pending != Some(Work::Account) {
            return;
        }
        let unreached = unreached(session.read(cx).get());
        self.edit(
            |state| {
                let Some(step) = state.steps.get_mut(ACCOUNT_STEP) else {
                    return;
                };
                match unreached {
                    Some(error) => {
                        step.progress = Progress::Failed;
                        state.error = error;
                    }
                    None if step.progress == Progress::Failed => {
                        step.progress = Progress::Running;
                        state.error.clear();
                    }
                    None => {}
                }
            },
            cx,
        );
    }

    fn account_moved(&mut self, account: &Entity<Account>, cx: &mut Context<Self>) {
        if self.pending != Some(Work::Account) {
            return;
        }
        let answer = {
            let account = account.read(cx);
            let on_this_network = account.network() == self.state.network;
            account.get().account.clone().filter(|_| on_this_network)
        };
        match (self.seen, answer) {
            (Seen::Nothing, Some(None)) => self.seen = Seen::NoAccount,
            (Seen::Nothing, Some(Some((number, _)))) => {
                self.seen = Seen::Genesis;
                self.founder = Some(number);
                self.show(
                    Screen::Account {
                        step: AccountStep::Name,
                    },
                    cx,
                );
            }
            (Seen::NoAccount, Some(Some((number, _)))) => self.account_done(number, cx),
            _ => {}
        }
    }

    fn screen_moved(&mut self, screen: &Entity<Slice<Screen>>, cx: &mut Context<Self>) {
        let renaming = self.pending == Some(Work::Account) && self.seen == Seen::Genesis;
        if !renaming || matches!(screen.read(cx).get(), Screen::Account { .. }) {
            return;
        }
        let held = {
            let account = self.account.read(cx);
            match (
                account.network() == self.state.network,
                &account.get().account,
            ) {
                (true, Some(Some((number, _)))) => Some(*number),
                _ => self.founder,
            }
        };
        if let Some(number) = held {
            self.account_done(number, cx);
        }
    }

    fn account_done(&mut self, number: u64, cx: &mut Context<Self>) {
        self.founder = Some(number);
        self.edit(
            |state| {
                if let Some(step) = state.steps.get_mut(ACCOUNT_STEP) {
                    step.caption = format!("Account {number}, signed by this device");
                    step.progress = Progress::Done;
                }
            },
            cx,
        );
        self.edit(|state| state.models_next = ModelsNext::Team, cx);
        match self.state.runs(HARNESS) {
            true => self.show(Screen::Models, cx),
            false => self.show(Screen::Founding, cx),
        }
        self.pending = Work::Account.next(self.setup());
        if let Some(work) = self.pending {
            self.work(work, cx);
        }
    }

    fn work(&mut self, work: Work, cx: &mut Context<Self>) {
        let Some(founder) = self.founder else {
            return;
        };
        let (client, network) = self.reached(cx);
        let node = self.state.node.clone();
        let halo = self.state.halo_key.clone();
        let setup = self.setup();
        if work == Work::Account {
            return;
        }
        self.edit(
            |state| {
                state.error.clear();
                if let Some(step) = state.steps.get_mut(work.step(setup)) {
                    step.progress = Progress::Running;
                }
            },
            cx,
        );
        let job = async move {
            let seat = Seat::new(client, network)?;
            let on = seat.node();
            match work {
                Work::Vote => founding::vote(&on, founder, &node).await,
                Work::Codes => founding::hold_codes(&on).await,
                Work::Model => founding::place(&on, &halo, MODEL, None).await,
                Work::Link => founding::place(&on, &halo, CROSSPOND, None).await,
                Work::Account => Ok(()),
            }
        };
        self.call = Some(spawn_on_runtime(cx, job, move |this, done, cx| {
            this.worked(work, done, cx)
        }));
    }

    fn worked(&mut self, work: Work, done: Result<(), String>, cx: &mut Context<Self>) {
        self.call = None;
        let setup = self.setup();
        if let Err(error) = done {
            self.edit(
                |state| {
                    state.error = error;
                    if let Some(step) = state.steps.get_mut(work.step(setup)) {
                        step.progress = Progress::Failed;
                    }
                },
                cx,
            );
            return;
        }
        let next = work.next(setup);
        let step_finished = next.is_none_or(|next| next.step(setup) != work.step(setup));
        self.pending = next;
        self.edit(
            |state| {
                let finished = state
                    .steps
                    .get_mut(work.step(setup))
                    .filter(|_| step_finished);
                if let Some(step) = finished {
                    step.progress = Progress::Done;
                }
            },
            cx,
        );
        match next {
            Some(next) => self.work(next, cx),
            None if self.state.runs(HARNESS) => self.list_models(cx),
            None => {}
        }
    }

    fn setup(&self) -> Setup {
        Setup {
            models: self.state.runs(MODEL),
            links: self.state.runs(CROSSPOND),
        }
    }

    pub fn set_up_done(&self) -> bool {
        let steps_done = self
            .state
            .steps
            .iter()
            .all(|step| step.progress == Progress::Done);
        self.pending.is_none() && steps_done
    }

    pub fn retry(&mut self, cx: &mut Context<Self>) {
        match self.pending {
            Some(Work::Account) => {
                let session = self.session.read(cx).get();
                let stopped = session.connected && matches!(session.link, Link::Disconnected(_));
                let unreached = !session.connected && !session.connecting;
                if stopped {
                    self.session.update(cx, |session, cx| session.poll_now(cx));
                } else if unreached {
                    let endpoint = self.state.endpoint.clone();
                    self.session
                        .update(cx, |session, cx| session.connect(endpoint, cx));
                }
            }
            Some(work) if self.call.is_none() => self.work(work, cx),
            _ => {}
        }
    }

    pub fn open_models(&mut self, cx: &mut Context<Self>) {
        self.edit(
            |state| {
                state.login = None;
                state.adding = None;
                state.error.clear();
                state.models_next = ModelsNext::Desk;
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

    fn reached(&self, cx: &Context<Self>) -> (noded_client::Client, String) {
        let account = self.account.read(cx);
        (account.client(), account.network().to_owned())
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

    fn begin_login(
        &mut self,
        provider: &'static Provider,
        plan: ModelPlan,
        cx: &mut Context<Self>,
    ) {
        let name = free_name(provider, &self.state.accounts);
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
        let Some(owner) = self.owner(cx) else {
            return self.fail("Your account is not made yet.", cx);
        };
        let (client, network) = self.reached(cx);
        let Login {
            id, provider, name, ..
        } = login;
        let to = (provider, name);
        let job = async move {
            let seat = Seat::new(client, network)?;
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
        let Some(owner) = self.owner(cx) else {
            return self.fail("Your account is not made yet.", cx);
        };
        let (client, network) = self.reached(cx);
        let keyed = Keyed {
            wire,
            base: wire.base().to_owned(),
            key,
        };
        let to = (provider.id.to_owned(), name);
        let job = async move {
            let seat = Seat::new(client, network)?;
            founding::keyed(&seat.node(), owner, keyed, to).await
        };
        self.changed(job, cx);
    }

    pub fn remove(&mut self, provider: String, name: String, cx: &mut Context<Self>) {
        let (client, network) = self.reached(cx);
        let job = async move {
            let seat = Seat::new(client, network)?;
            founding::remove_model(&seat.node(), &provider, &name).await
        };
        self.changed(job, cx);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Heard {
    Wrote,
    Head(u64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Next {
    Wait,
    Read,
    Last,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Asking {
    until: u64,
}

impl Asking {
    fn after(at: u64, ready: &[u64]) -> Self {
        let most = ready.iter().copied().max().unwrap_or_default();
        let wait = model::DEFAULT_WAIT.saturating_mul(most);
        Self {
            until: at.saturating_add(wait),
        }
    }

    fn heard(self, heard: Heard) -> Next {
        match heard {
            Heard::Wrote => Next::Read,
            Heard::Head(height) if height >= self.until => Next::Last,
            Heard::Head(_) => Next::Wait,
        }
    }
}

async fn harness_lists(
    client: &crate::backend::RpcClient,
    network: &str,
    pool: Vec<(String, u64)>,
) -> Result<Vec<Offered>, String> {
    use futures::StreamExt as _;
    let ready: Vec<u64> = pool.iter().map(|(_, ready)| *ready).collect();
    let providers: Vec<String> = pool.into_iter().map(|(provider, _)| provider).collect();
    let unheard = |error: noded_client::Error| error.to_string();
    let wrote = client.changed_keys(HARNESS).await.map_err(unheard)?;
    let heads = client.heads_kept(None).await.map_err(unheard)?;
    let mut heard = futures::stream::select(
        wrote.map(|change| change.map(|_| Heard::Wrote)),
        heads.map(|head| head.map(|head| Heard::Head(head.height))),
    );
    let (at, mut offered) = offered_by(client, network, &providers, true).await?;
    let asking = Asking::after(at, &ready);
    while offered.is_empty() && !providers.is_empty() {
        let Some(next) = heard.next().await else {
            return Err(
                "The node stopped telling new blocks before any model was listed.".to_owned(),
            );
        };
        match asking.heard(next.map_err(unheard)?) {
            Next::Wait => {}
            Next::Read => offered = offered_by(client, network, &providers, false).await?.1,
            Next::Last => {
                offered = offered_by(client, network, &providers, false).await?.1;
                break;
            }
        }
    }
    Ok(offered)
}

async fn offered_by(
    client: &crate::backend::RpcClient,
    network: &str,
    providers: &[String],
    ask: bool,
) -> Result<(u64, Vec<Offered>), String> {
    let seat = Seat::new(client.clone(), network.to_owned())?;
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

fn free_name(provider: &Provider, accounts: &[ModelAccount]) -> String {
    let base = provider.name.to_lowercase();
    let held = |name: &str| accounts.iter().any(|account| account.name == name);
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
    match &session.link {
        Link::Disconnected(why) => Some(format!("Your node can't be reached: {why}.")),
        Link::Reconnecting => {
            Some("Your node stopped answering. ducktape keeps reaching for it.".to_owned())
        }
        Link::Connected
            if !session.connected && !session.connecting && !session.error.is_empty() =>
        {
            Some(session.error.clone())
        }
        Link::Connected => None,
    }
}

fn install_steps(reached: usize) -> Vec<Step> {
    let steps = INSTALL.iter();
    let steps = steps.map(|(title, caption)| step(title, *caption, Progress::Waiting));
    let mut steps: Vec<Step> = steps.collect();
    reach(&mut steps, reached);
    steps
}

fn found_steps(network: &str, endpoint: &str) -> Vec<Step> {
    let mut steps = vec![
        step(
            "Founder key",
            format!("Made on this device for {network}"),
            Progress::Waiting,
        ),
        step(
            &format!("Founding {network}"),
            format!("The node at {endpoint} makes the genesis and starts the chain"),
            Progress::Waiting,
        ),
    ];
    reach(&mut steps, 0);
    steps
}

fn team_steps(names: &[&str], rooms: &[String], room: &str) -> Vec<Step> {
    let hello = match names.first() {
        Some(first) => format!("{first} says hello"),
        None => "Hello".to_owned(),
    };
    let rooms: Vec<String> = rooms.iter().map(|room| format!("#{room}")).collect();
    let mut steps = vec![
        step(
            "Team accounts",
            format!("{}, managed by your account", names.join(", ")),
            Progress::Waiting,
        ),
        step(
            "Prompts and tools",
            "Each member's prompt and where it listens, written to files".to_owned(),
            Progress::Waiting,
        ),
        step("Rooms", rooms.join(", "), Progress::Waiting),
        step(&hello, format!("In #{room}"), Progress::Waiting),
    ];
    reach(&mut steps, 0);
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

fn fail_at(steps: &mut [Step], nth: usize, reason: String) {
    if let Some(step) = steps.get_mut(nth) {
        step.progress = Progress::Failed;
        step.caption = reason;
    }
}

fn node_screen() -> Screen {
    match crate::contract::os().local_node() {
        Some(_) => Screen::Where,
        None => Screen::Setup,
    }
}

fn before_setup() -> Screen {
    match crate::contract::os().local_node() {
        Some(_) => Screen::Where,
        None => Screen::Connect,
    }
}

fn step(title: &str, caption: impl Into<String>, progress: Progress) -> Step {
    Step {
        title: title.to_owned(),
        caption: caption.into(),
        progress,
    }
}

fn now_ms() -> u64 {
    rt::time::SystemTime::now()
        .duration_since(rt::time::UNIX_EPOCH)
        .map(|since| since.as_millis() as u64)
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::{Link, SessionState, Setup, Work, unreached};

    #[test]
    fn setting_up_says_when_the_node_cannot_be_reached() {
        let answering = SessionState {
            connected: true,
            ..SessionState::default()
        };
        assert_eq!(unreached(&answering), None);
        let reaching = SessionState {
            connecting: true,
            ..SessionState::default()
        };
        assert_eq!(unreached(&reaching), None);
        let refused = SessionState {
            error: "127.0.0.1:8545 refused the connection".into(),
            ..SessionState::default()
        };
        assert_eq!(
            unreached(&refused).as_deref(),
            Some("127.0.0.1:8545 refused the connection")
        );
        let stopped = SessionState {
            connected: true,
            link: Link::Reconnecting,
            ..SessionState::default()
        };
        assert!(unreached(&stopped).is_some());
        let gone = SessionState {
            connected: true,
            link: Link::Disconnected("it stopped answering".into()),
            ..SessionState::default()
        };
        assert_eq!(
            unreached(&gone).as_deref(),
            Some("Your node can't be reached: it stopped answering.")
        );
    }

    #[test]
    fn installing_runs_each_step_in_turn() {
        let progress = |reached: usize| -> Vec<super::Progress> {
            let steps = super::install_steps(reached);
            steps.into_iter().map(|step| step.progress).collect()
        };
        use super::Progress::{Done, Running, Waiting};
        assert_eq!(progress(0), [Running, Waiting, Waiting]);
        assert_eq!(progress(super::STARTING_STEP), [Done, Running, Waiting]);
        assert_eq!(progress(super::ANSWERING_STEP), [Done, Done, Running]);
    }

    fn progress_of(steps: &[super::Step]) -> Vec<super::Progress> {
        steps.iter().map(|step| step.progress).collect()
    }

    #[test]
    fn founding_walks_the_key_then_the_node_and_a_refusal_names_its_reason_on_its_step() {
        use super::Progress::{Done, Failed, Running, Waiting};
        let progress = progress_of;
        let mut steps = super::found_steps("halving", "http://127.0.0.1:8545");
        assert_eq!(progress(&steps), [Running, Waiting]);
        assert_eq!(steps[1].title, "Founding halving");
        super::reach(&mut steps, super::FOUNDING_STEP);
        assert_eq!(progress(&steps), [Done, Running]);
        let refused = "This node is founded already. Connect to it instead.";
        super::fail_at(&mut steps, super::FOUNDING_STEP, refused.to_owned());
        assert_eq!(progress(&steps), [Done, Failed]);
        assert_eq!(steps[1].caption, refused);
    }

    #[test]
    fn the_team_lists_its_members_rooms_and_greeting_and_walks_each_step_in_turn() {
        use super::Progress::{Done, Failed, Running, Waiting};
        use super::Team;
        let progress = progress_of;
        let rooms = ["qa".to_owned()];
        let names = ["chief", "tech", "reviewer"];
        let mut steps = super::team_steps(&names, &rooms, "founders");
        assert_eq!(progress(&steps), [Running, Waiting, Waiting, Waiting]);
        let made = "chief, tech, reviewer, managed by your account";
        assert_eq!(steps[0].caption, made);
        assert_eq!(steps[2].caption, "#qa");
        assert_eq!(steps[3].title, "chief says hello");
        assert_eq!(steps[3].caption, "In #founders");
        super::reach(&mut steps, Team::Rooms as usize);
        assert_eq!(progress(&steps), [Done, Done, Running, Waiting]);
        let refused = "chat refused it";
        super::fail_at(&mut steps, Team::Rooms as usize, refused.to_owned());
        assert_eq!(progress(&steps), [Done, Done, Failed, Waiting]);
        assert_eq!(steps[2].caption, refused);
        let every_step = steps.len();
        super::reach(&mut steps, every_step);
        assert_eq!(progress(&steps), [Done, Done, Done, Done]);
    }

    #[test]
    fn install_reads_the_address_and_the_code_the_node_waits_under() {
        use crate::contract::Installed;
        let printed = "{\"address\":\"http://127.0.0.1:8545\",\"setup_code\":\"ABCD\"}\n";
        let installed = Installed::read(printed).unwrap();
        assert_eq!(installed.address, "http://127.0.0.1:8545");
        assert_eq!(installed.setup_code.as_deref(), Some("ABCD"));
        let founded = "{\"address\":\"http://127.0.0.1:8545\",\"setup_code\":null}";
        assert_eq!(Installed::read(founded).unwrap().setup_code, None);
        assert!(Installed::read("ducktape: refused").is_err());
    }

    #[test]
    fn asking_reads_on_each_harness_write_and_ends_once_every_ready_account_could_expire() {
        use super::{Asking, Heard, Next};
        let wait = model::DEFAULT_WAIT;
        let asking = Asking::after(100, &[1, 2]);
        assert_eq!(asking.heard(Heard::Wrote), Next::Read);
        assert_eq!(asking.heard(Heard::Head(100 + 2 * wait - 1)), Next::Wait);
        assert_eq!(asking.heard(Heard::Head(100 + 2 * wait)), Next::Last);
        let unserved = Asking::after(100, &[]);
        assert_eq!(unserved.heard(Heard::Head(100)), Next::Last);
    }

    #[gpui_kit::test]
    fn back_during_a_found_leaves_the_screen_and_keeps_waiting_for_the_node(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use super::{Founding, Screen};
        use gpui_kit::AppContext as _;
        let session = cx.update(super::super::tests::session);
        let (_, account, screen) = session.read_with(cx, |session, _| session.parts());
        let founding = cx.new(|cx| Founding::new(screen.clone(), session.clone(), account, cx));
        founding.update(cx, |founding, cx| {
            founding.show(Screen::Found, cx);
            founding.begin(cx);
            founding.found_call = Some(gpui_kit::Task::ready(()));
            founding.back(cx);
        });
        assert_eq!(
            screen.read_with(cx, |screen, _| *screen.get()),
            Screen::Setup
        );
        founding.read_with(cx, |founding, _| {
            assert!(founding.found_in_flight());
            assert!(founding.get().busy);
        });
        founding.update(cx, |founding, cx| founding.open(cx));
        founding.read_with(cx, |founding, _| {
            assert!(!founding.found_in_flight());
            assert!(!founding.get().busy);
        });
    }

    #[gpui_kit::test]
    fn a_refused_found_fails_the_founding_step_with_the_nodes_reason(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use super::Progress::{Done, Failed};
        use super::{Founding, Screen};
        use gpui_kit::AppContext as _;
        let session = cx.update(super::super::tests::session);
        let (_, account, screen) = session.read_with(cx, |session, _| session.parts());
        let founding = cx.new(|cx| Founding::new(screen, session.clone(), account, cx));
        let refused = "This node is founded already. Connect to it instead.";
        founding.update(cx, |founding, cx| {
            founding.show(Screen::Found, cx);
            founding.begin(cx);
            let steps = super::found_steps("halving", "http://127.0.0.1:8545");
            founding.edit(|state| state.found = steps, cx);
            founding.edit(
                |state| super::reach(&mut state.found, super::FOUNDING_STEP),
                cx,
            );
            let (network, halo) = ("halving".to_owned(), "127.0.0.1:4101".to_owned());
            founding.founded(network, halo, Err(refused.to_owned()), cx);
        });
        founding.read_with(cx, |founding, _| {
            let state = founding.get();
            assert!(!state.busy);
            assert_eq!(progress_of(&state.found), [Done, Failed]);
            assert_eq!(state.found[1].caption, refused);
            assert!(state.error.is_empty());
        });
    }

    #[gpui_kit::test]
    fn a_refused_team_step_fails_that_step_and_leaves_the_later_ones_waiting(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use super::Progress::{Done, Failed, Waiting};
        use super::{Founding, Starting, Team};
        use gpui_kit::AppContext as _;
        let session = cx.update(super::super::tests::session);
        let (_, account, screen) = session.read_with(cx, |session, _| session.parts());
        let founding = cx.new(|cx| Founding::new(screen, session.clone(), account, cx));
        let refused = "files refused the write";
        founding.update(cx, |founding, cx| {
            founding.begin(cx);
            let rooms = ["qa".to_owned()];
            let steps = super::team_steps(&["chief"], &rooms, "founders");
            founding.edit(|state| state.team = steps, cx);
            founding.edit(
                |state| super::reach(&mut state.team, Team::Files as usize),
                cx,
            );
            let starting = Starting {
                founder: 1,
                onboarding: ducktape_founding::Onboarding {
                    room: "founders".to_owned(),
                    rooms: rooms.to_vec(),
                    max_tokens: 1,
                    members: Vec::new(),
                    tools: Vec::new(),
                },
                model: ("anthropic".to_owned(), "a model".to_owned()),
                members: Vec::new(),
                open: Box::new(|_, _| {}),
            };
            founding.teamed(Team::Files, starting, Err(refused.to_owned()), cx);
        });
        founding.read_with(cx, |founding, _| {
            let state = founding.get();
            assert!(!state.busy);
            assert_eq!(progress_of(&state.team), [Done, Failed, Waiting, Waiting]);
            assert_eq!(state.team[1].caption, refused);
        });
    }

    #[gpui_kit::test]
    fn a_network_is_named_only_by_a_label(cx: &mut gpui_kit::TestAppContext) {
        use super::{Founding, Screen};
        use gpui_kit::AppContext as _;
        let session = cx.update(super::super::tests::session);
        let (_, account, screen) = session.read_with(cx, |session, _| session.parts());
        let founding = cx.new(|cx| Founding::new(screen.clone(), session.clone(), account, cx));
        let halo = "n0.example.org:9100";
        founding.update(cx, |founding, cx| {
            founding.show(Screen::Found, cx);
            founding.name("Dachshund".into(), halo.into(), cx);
        });
        founding.read_with(cx, |founding, _| {
            let error = &founding.get().error;
            assert!(error.contains("lowercase"), "{error}");
        });
        assert_eq!(
            screen.read_with(cx, |screen, _| *screen.get()),
            Screen::Found
        );
        founding.update(cx, |founding, cx| {
            founding.name("dachshund".into(), halo.into(), cx)
        });
        founding.read_with(cx, |founding, _| {
            let named = ("dachshund".to_owned(), halo.to_owned());
            assert_eq!(founding.naming, Some(named));
        });
    }

    fn walked(setup: Setup) -> Vec<Work> {
        std::iter::successors(Some(Work::Account), |work| work.next(setup)).collect()
    }

    struct AtAccount {
        founding: gpui_kit::Entity<super::Founding>,
        account: gpui_kit::Entity<super::Account>,
        screen: gpui_kit::Entity<super::Slice<super::Screen>>,
        node: String,
        key: String,
    }

    impl AtAccount {
        fn new(cx: &mut gpui_kit::TestAppContext) -> Self {
            use super::{Founding, Progress, Screen, step};
            use gpui_kit::AppContext as _;
            let session = cx.update(super::super::tests::session);
            let (_, account, screen) = session.read_with(cx, |session, _| session.parts());
            let founding =
                cx.new(|cx| Founding::new(screen.clone(), session.clone(), account.clone(), cx));
            let (node, key, network) = account.read_with(cx, |account, _| {
                let key = account.get().signer_key().to_owned();
                let node = account.client().endpoint().to_owned();
                (node, key, account.network().to_owned())
            });
            founding.update(cx, |founding, cx| {
                founding.state.network = network;
                founding.state.steps = vec![
                    step("Network founded", String::new(), Progress::Done),
                    step("Your account", String::new(), Progress::Running),
                ];
                founding.pending = Some(Work::Account);
                founding.show(Screen::Founding, cx);
            });
            Self {
                founding,
                account,
                screen,
                node,
                key,
            }
        }

        fn resolve(&self, held: Option<(u64, String)>, cx: &mut gpui_kit::TestAppContext) {
            let (node, key) = (&self.node, &self.key);
            self.account
                .update(cx, |account, cx| account.resolved(node, key, held, cx));
        }

        fn shown(&self, cx: &mut gpui_kit::TestAppContext) -> super::Screen {
            self.screen.read_with(cx, |screen, _| *screen.get())
        }

        fn progress(&self, cx: &mut gpui_kit::TestAppContext) -> (Option<Work>, bool) {
            self.founding.read_with(cx, |founding, _| {
                let done =
                    founding.get().steps[super::ACCOUNT_STEP].progress == super::Progress::Done;
                (founding.pending, done)
            })
        }
    }

    #[gpui_kit::test]
    fn the_founded_account_is_named_on_the_account_screen_before_the_vote(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use super::{AccountStep, Screen};
        let at = AtAccount::new(cx);
        at.resolve(Some((7, "founder".to_owned())), cx);
        let naming = Screen::Account {
            step: AccountStep::Name,
        };
        assert_eq!(at.shown(cx), naming);
        assert_eq!(at.progress(cx), (Some(Work::Account), false));
        at.account.update(cx, |account, cx| {
            account.account_created(Ok((7, "ada".to_owned())), cx)
        });
        assert_eq!(at.shown(cx), Screen::Founding);
        assert_eq!(at.progress(cx), (Some(Work::Vote), true));
    }

    #[gpui_kit::test]
    fn not_now_on_the_founded_accounts_name_screen_keeps_its_name_and_goes_on_to_the_vote(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let at = AtAccount::new(cx);
        at.resolve(Some((7, "founder".to_owned())), cx);
        at.account
            .update(cx, |account, cx| account.create_later(cx));
        assert_eq!(at.shown(cx), super::Screen::Founding);
        assert_eq!(at.progress(cx), (Some(Work::Vote), true));
    }

    #[gpui_kit::test]
    fn a_key_with_no_account_goes_on_once_the_account_screen_makes_one(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let at = AtAccount::new(cx);
        at.resolve(None, cx);
        assert_eq!(at.shown(cx), super::Screen::Founding);
        assert_eq!(at.progress(cx), (Some(Work::Account), false));
        at.account.update(cx, |account, cx| {
            account.account_created(Ok((8, "bo".to_owned())), cx)
        });
        assert_eq!(at.shown(cx), super::Screen::Founding);
        assert_eq!(at.progress(cx), (Some(Work::Vote), true));
    }

    #[test]
    fn the_set_up_places_model_then_the_link_guest_each_only_where_the_network_runs_it() {
        let both = Setup {
            models: true,
            links: true,
        };
        let all = [
            Work::Account,
            Work::Vote,
            Work::Codes,
            Work::Model,
            Work::Link,
        ];
        assert_eq!(walked(both), all);
        let steps = (Work::Codes.step(both), Work::Model.step(both));
        assert_eq!((steps, Work::Link.step(both)), ((3, 4), 5));
        let links = Setup {
            models: false,
            links: true,
        };
        let without_models = [Work::Account, Work::Vote, Work::Codes, Work::Link];
        assert_eq!(walked(links), without_models);
        assert_eq!(Work::Link.step(links), 4);
        let models = Setup {
            models: true,
            links: false,
        };
        let without_links = [Work::Account, Work::Vote, Work::Codes, Work::Model];
        assert_eq!(walked(models), without_links);
        let neither = Setup {
            models: false,
            links: false,
        };
        assert_eq!(walked(neither), [Work::Account, Work::Vote, Work::Codes]);
    }

    #[test]
    fn the_picker_leads_with_the_newest_of_each_family_by_the_version_its_name_ends_in() {
        let listed = |provider: &str, names: &[&str]| -> Vec<super::Offered> {
            let each = names.iter().map(|name| super::Offered {
                provider: provider.to_owned(),
                id: name.to_lowercase().replace(' ', "-"),
                name: (*name).to_owned(),
            });
            each.collect()
        };
        let mut models = listed(
            "anthropic",
            &[
                "Claude Fable 5",
                "Claude Fable 5.2",
                "Claude Haiku 4.5",
                "Claude Haiku 5.5",
                "Claude Opus 4.10",
                "Claude Opus 4.8",
                "Claude Opus Preview",
            ],
        );
        assert_eq!(super::newest(&models), [1, 3, 4, 6]);
        assert_eq!(super::model_name(&models, 4), "Opus 4.10");
        models.extend(listed("openai", &["GPT-5", "Luna 2"]));
        assert_eq!(super::newest(&models), [1, 3, 4, 6, 7, 8]);
        assert_eq!(super::model_name(&models, 7), "GPT-5");
        assert_eq!(super::model_name(&models, 8), "Luna 2");
        assert_eq!(super::model_name(&models, 1), "Fable 5.2");
    }

    #[gpui_kit::test]
    fn a_network_with_a_team_goes_from_the_founders_name_to_its_models_while_it_sets_up(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let at = AtAccount::new(cx);
        let harness = noded_client::wire::Offered {
            id: super::HARNESS.to_owned(),
            title: String::new(),
            summary: String::new(),
            roles: Vec::new(),
            view: false,
            founded: false,
            required: true,
            needs: Vec::new(),
            needed_by: Vec::new(),
            code: abi::BlobId::Sha256([0; 32]),
            code_len: 0,
            params: Vec::new(),
        };
        at.founding.update(cx, |founding, _| {
            founding.state.catalog = Some(vec![harness]);
            founding.state.models_next = super::ModelsNext::Desk;
        });
        at.resolve(Some((7, "founder".to_owned())), cx);
        at.account.update(cx, |account, cx| {
            account.account_created(Ok((7, "ada".to_owned())), cx)
        });
        assert_eq!(at.shown(cx), super::Screen::Models);
        assert_eq!(at.progress(cx), (Some(Work::Vote), true));
        let next = at
            .founding
            .read_with(cx, |founding, _| founding.get().models_next);
        assert_eq!(next, super::ModelsNext::Team);
    }

    #[test]
    fn each_providers_key_calls_the_base_the_model_program_knows_it_by() {
        let served_by = |base: &str| {
            let host = base.strip_prefix("https://")?.split('/').next()?;
            match host {
                "api.anthropic.com" => Some("anthropic"),
                "api.openai.com" | "chatgpt.com" => Some("openai"),
                _ => None,
            }
        };
        for provider in &super::PROVIDERS {
            let keys = provider.ways.iter().filter_map(|way| match way {
                super::Way::Key(wire) => Some(wire.base()),
                super::Way::Plan(_) => None,
            });
            for base in keys {
                assert_eq!(served_by(base), Some(provider.id), "{provider:?}");
            }
        }
    }

    #[test]
    fn a_search_keeps_the_providers_whose_name_or_company_holds_it() {
        let named = |typed: &str| -> Vec<&str> {
            let found = super::providers_matching(typed);
            found.iter().map(|provider| provider.name).collect()
        };
        let every: Vec<&str> = super::PROVIDERS
            .iter()
            .map(|provider| provider.name)
            .collect();
        assert_eq!(named(""), every);
        assert_eq!(named("  openai "), ["ChatGPT"]);
        assert_eq!(named("CLAU"), ["Claude"]);
        assert!(named("no such provider").is_empty());
    }

    static KEYS_ONLY: super::Provider = super::Provider {
        id: "anthropic",
        name: "Keys",
        company: "Keys only",
        ways: &[super::Way::Key(ducktape_founding::sign_in::Wire::Anthropic)],
    };

    fn at_models(cx: &mut gpui_kit::TestAppContext) -> gpui_kit::Entity<super::Founding> {
        use gpui_kit::AppContext as _;
        let session = cx.update(super::super::tests::session);
        let (_, account, screen) = session.read_with(cx, |session, _| session.parts());
        cx.new(|cx| super::Founding::new(screen, session.clone(), account, cx))
    }

    fn adding(
        founding: &gpui_kit::Entity<super::Founding>,
        cx: &mut gpui_kit::TestAppContext,
    ) -> Option<super::Adding> {
        founding.read_with(cx, |founding, _| founding.get().adding)
    }

    #[gpui_kit::test]
    fn the_sheet_goes_from_the_providers_to_one_providers_ways_and_back_and_cancel_closes_it(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use super::{Adding, Way};
        use ducktape_founding::sign_in::Wire;
        let founding = at_models(cx);
        founding.update(cx, |founding, cx| founding.add_account(cx));
        assert_eq!(adding(&founding, cx), Some(Adding::Providers));
        let claude = super::provider_named("anthropic").expect("Claude is offered");
        founding.update(cx, |founding, cx| founding.pick_provider(claude, cx));
        let ways = Adding::Ways {
            provider: claude,
            way: None,
        };
        assert_eq!(adding(&founding, cx), Some(ways));
        let key = Way::Key(Wire::Anthropic);
        founding.update(cx, |founding, cx| founding.pick_way(key, cx));
        let keyed = Adding::Ways {
            provider: claude,
            way: Some(key),
        };
        assert_eq!(adding(&founding, cx), Some(keyed));
        founding.update(cx, |founding, cx| founding.back_to_providers(cx));
        assert_eq!(adding(&founding, cx), Some(Adding::Providers));
        founding.update(cx, |founding, cx| founding.cancel_adding(cx));
        assert_eq!(adding(&founding, cx), None);
    }

    #[gpui_kit::test]
    fn while_an_add_is_pending_the_sheet_stays_on_the_way_it_began_from(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use super::{Adding, Way};
        use ducktape_founding::sign_in::Wire;
        use view_wire::methods::ModelPlan;
        let founding = at_models(cx);
        let claude = super::provider_named("anthropic").expect("Claude is offered");
        let chatgpt = super::provider_named("openai").expect("ChatGPT is offered");
        let key = Way::Key(Wire::Anthropic);
        founding.update(cx, |founding, cx| {
            founding.add_account(cx);
            founding.pick_provider(claude, cx);
            founding.pick_way(key, cx);
            founding.begin(cx);
            founding.call = Some(gpui_kit::Task::ready(()));
        });
        let began = Some(Adding::Ways {
            provider: claude,
            way: Some(key),
        });
        founding.update(cx, |founding, cx| {
            founding.back_to_providers(cx);
            founding.pick_provider(chatgpt, cx);
            founding.pick_way(Way::Plan(ModelPlan::Claude), cx);
            founding.cancel_adding(cx);
            founding.add_account(cx);
        });
        assert_eq!(adding(&founding, cx), began);
        founding.read_with(cx, |founding, _| {
            assert!(founding.get().login.is_none(), "a plan's login began");
            assert!(founding.get().busy, "the pending add stopped being busy");
        });
        founding.update(cx, |founding, cx| {
            founding.change_done(Err("refused".to_owned()), cx)
        });
        assert_eq!(adding(&founding, cx), began);
        founding.update(cx, |founding, cx| founding.back_to_providers(cx));
        assert_eq!(adding(&founding, cx), Some(Adding::Providers));
    }

    #[gpui_kit::test]
    fn a_provider_with_one_way_opens_that_ways_form_at_once(cx: &mut gpui_kit::TestAppContext) {
        use super::{Adding, Way};
        use ducktape_founding::sign_in::Wire;
        let founding = at_models(cx);
        founding.update(cx, |founding, cx| {
            founding.add_account(cx);
            founding.pick_provider(&KEYS_ONLY, cx);
        });
        let only = Adding::Ways {
            provider: &KEYS_ONLY,
            way: Some(Way::Key(Wire::Anthropic)),
        };
        assert_eq!(adding(&founding, cx), Some(only));
    }

    #[gpui_kit::test]
    fn a_key_needs_a_name_and_the_key_and_only_an_added_account_closes_the_sheet(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use super::Way;
        use ducktape_founding::sign_in::Wire;
        let founding = at_models(cx);
        let claude = super::provider_named("anthropic").expect("Claude is offered");
        founding.update(cx, |founding, cx| {
            founding.add_account(cx);
            founding.pick_provider(claude, cx);
            founding.pick_way(Way::Key(Wire::Anthropic), cx);
            founding.add_key(" ".to_owned(), "sk-ant".to_owned(), cx);
        });
        let said = |cx: &mut gpui_kit::TestAppContext| {
            founding.read_with(cx, |founding, _| founding.get().error.clone())
        };
        assert_eq!(said(cx), "Name the model first.");
        founding.update(cx, |founding, cx| {
            founding.add_key("team".to_owned(), String::new(), cx)
        });
        assert_eq!(said(cx), "Paste the API key.");
        founding.update(cx, |founding, cx| {
            founding.change_done(Err("refused".to_owned()), cx)
        });
        assert!(
            adding(&founding, cx).is_some(),
            "a refused add closed the sheet"
        );
        assert_eq!(said(cx), "refused");
        founding.update(cx, |founding, cx| founding.change_done(Ok(()), cx));
        assert_eq!(adding(&founding, cx), None);
    }
}
