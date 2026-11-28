//! Founding a network from this app and the model accounts its node holds: the setup code's
//! channel to an unfounded node, the founding, the halo code placed and the routes set once the
//! founder's account is made, and the accounts the model program keeps for that node.

use std::collections::BTreeSet;
use std::future::Future;

use super::{Account, AccountStep, Link, Screen, Session, SessionState, Slice, spawn_on_runtime};
use crate::backend::founding::{self, ModelAccount};
use crate::backend::onboarding::Onboarding;
use crate::backend::sign_in::{self, Keyed, Wire};
use crate::contract::{Installed, LocalNode};
use gpui_kit::{App, Context, Entity, Subscription, Task};
use noded_client::wire::{Found, Offered as Offering, SetupAnswer, SetupAsk};
use serde_json::Value;
use view_wire::methods::{ModelPlan, ModelTo};

pub const OFFERED: [(&str, &str); 2] = [("anthropic", "Claude"), ("openai", "ChatGPT")];
pub const HARNESS: &str = "harness";
const COMPUTE: &str = "compute";
const MODEL: &str = "model";
const WORKSPACE: &str = "workspace";
const ACCOUNT_STEP: usize = 1;
const VOTE_STEP: usize = 2;
const COMPUTE_STEP: usize = 3;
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
    pub more: Option<Value>,
    pub kind: ModelKind,
    pub api: Api,
    pub login: Option<Login>,
    pub catalog: Option<Vec<Offering>>,
    pub picked: Vec<String>,
    pub shown: Option<String>,
    pub start: Start,
    pub models: Vec<Offered>,
    pub asking: bool,
    pub model: Option<usize>,
    pub local: bool,
    pub onboarding: Option<Result<Onboarding, String>>,
    pub tab: Tab,
    pub place: NodeAt,
    pub install: Vec<Step>,
    pub founded_here: bool,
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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Models,
    Accounts,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offered {
    pub provider: String,
    pub id: String,
    pub name: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Start {
    #[default]
    Team,
    Barebones,
}

impl FoundingState {
    pub fn offered(&self) -> &[Offering] {
        self.catalog.as_deref().unwrap_or_default()
    }

    pub fn needed_by(&self, program: &str) -> Option<&str> {
        let running = self.running();
        let needing = self.offered().iter().find(|offered| {
            offered.id != program
                && running.contains(offered.id.as_str())
                && offered.needs.iter().any(|need| need == program)
        });
        needing.map(|offered| offered.title.as_str())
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

/// Which way a model is added.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ModelKind {
    /// A Claude plan, signed in to in the browser.
    #[default]
    ClaudePlan,
    /// A ChatGPT plan, signed in to in the browser.
    ChatGptPlan,
    /// An Anthropic API key.
    ApiKey,
    /// A server of this person's that speaks Anthropic's Messages API.
    Local,
}

/// Whose wire an API key or a local server speaks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Api {
    /// Anthropic's Messages, served as `anthropic`.
    #[default]
    Anthropic,
    /// OpenAI's Responses, served as `openai`.
    OpenAi,
}

impl Api {
    fn service(self) -> &'static str {
        match self {
            Api::Anthropic => "anthropic",
            Api::OpenAi => "openai",
        }
    }

    fn wire(self) -> Wire {
        match self {
            Api::Anthropic => Wire::Anthropic,
            Api::OpenAi => Wire::OpenAi,
        }
    }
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
    /// compute's halo code placed on the founder's node, and its runs offered there.
    Compute,
    /// model's halo code placed on the founder's node.
    Model,
    /// The nth offered provider routed over the harness wire.
    Route(usize),
}

/// What the founded network sets up after the founder's account.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Setup {
    computes: bool,
    models: bool,
    routes: usize,
}

impl Work {
    fn step(self, setup: Setup) -> usize {
        let placed = COMPUTE_STEP + usize::from(setup.computes);
        match self {
            Work::Account => ACCOUNT_STEP,
            Work::Vote => VOTE_STEP,
            Work::Compute => COMPUTE_STEP,
            Work::Model => placed,
            Work::Route(_) => placed + usize::from(setup.models),
        }
    }

    fn next(self, setup: Setup) -> Option<Work> {
        let routing = (setup.routes > 0).then_some(Work::Route(0));
        let modeling = match setup.models {
            true => Some(Work::Model),
            false => routing,
        };
        match self {
            Work::Account => Some(Work::Vote),
            Work::Vote if setup.computes => Some(Work::Compute),
            Work::Vote | Work::Compute => modeling,
            Work::Model => routing,
            Work::Route(nth) if nth + 1 < setup.routes => Some(Work::Route(nth + 1)),
            Work::Route(_) => None,
        }
    }
}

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
                },
                cx,
            );
        }
        match *self.screen.read(cx).get() {
            Screen::Programs => self.show(Screen::Found, cx),
            Screen::Found => {
                self.code = None;
                self.show(node_screen(), cx)
            }
            Screen::Setup | Screen::Installing => {
                self.code = None;
                self.edit(|state| state.install.clear(), cx);
                self.show(before_setup(), cx)
            }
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
                state.founded_here = false;
            },
            cx,
        );
        self.show(Screen::Installing, cx);
        self.call = Some(spawn_on_runtime(
            cx,
            local.fetch(),
            move |this, fetched, cx| this.fetched(local, fetched, cx),
        ));
    }

    fn fetched(
        &mut self,
        local: &'static dyn LocalNode,
        fetched: Result<std::path::PathBuf, String>,
        cx: &mut Context<Self>,
    ) {
        self.call = None;
        let binary = match fetched {
            Ok(binary) => binary,
            Err(error) => return self.fail(error, cx),
        };
        self.edit(|state| state.install = install_steps(STARTING_STEP), cx);
        self.call = Some(spawn_on_runtime(cx, local.install(binary), Self::installed));
    }

    pub fn set_aside(&mut self, cx: &mut Context<Self>) {
        let Some(local) = crate::contract::os().local_node() else {
            return;
        };
        if self.state.busy {
            return;
        }
        self.begin(cx);
        self.call = Some(spawn_on_runtime(
            cx,
            local.set_aside(),
            Self::set_aside_done,
        ));
    }

    fn set_aside_done(
        &mut self,
        set_aside: Result<std::path::PathBuf, String>,
        cx: &mut Context<Self>,
    ) {
        self.call = None;
        if let Err(error) = set_aside {
            return self.fail(error, cx);
        }
        self.edit(|state| state.busy = false, cx);
        self.install(cx);
    }

    fn installed(&mut self, installed: Result<Installed, String>, cx: &mut Context<Self>) {
        self.call = None;
        let installed = match installed {
            Ok(installed) => installed,
            Err(error) => return self.fail(error, cx),
        };
        let Some(code) = installed.setup_code else {
            self.edit(|state| state.founded_here = true, cx);
            let founded = "The node on this computer has a network already. Set it aside to start a new one, or connect to it instead.";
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
        let work = async move { founding::set_up(&asked, &code, &SetupAsk::Facts).await };
        self.call = Some(spawn_on_runtime(cx, work, move |this, answer, cx| {
            this.facts(origin, answer, cx)
        }));
    }

    fn facts(
        &mut self,
        origin: String,
        answer: Result<SetupAnswer, String>,
        cx: &mut Context<Self>,
    ) {
        self.call = None;
        match answer {
            Ok(SetupAnswer::Facts { node, halo }) => {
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
            Ok(SetupAnswer::Founded { .. }) => {
                self.fail("This node is founded already. Connect to it instead.", cx)
            }
            Ok(SetupAnswer::Refused(why)) => self.fail(why, cx),
            Ok(
                SetupAnswer::Joined { .. } | SetupAnswer::Catalog(_) | SetupAnswer::Onboarding(_),
            ) => self.fail("The node answered something other than its facts.", cx),
            Err(error) => self.fail(error, cx),
        }
    }

    fn load_catalog(&mut self, cx: &mut Context<Self>) {
        let Some(code) = self.code.clone() else {
            return;
        };
        let endpoint = self.state.endpoint.clone();
        let work = async move {
            let catalog = founding::set_up(&endpoint, &code, &SetupAsk::Catalog).await?;
            let onboarding = founding::onboarding(&endpoint, &code).await;
            Ok::<_, String>((catalog, onboarding))
        };
        self.cataloging = Some(spawn_on_runtime(cx, work, |this, answer, cx| {
            this.catalogued(answer, cx)
        }));
    }

    fn catalogued(
        &mut self,
        answer: Result<(SetupAnswer, Result<Onboarding, String>), String>,
        cx: &mut Context<Self>,
    ) {
        self.cataloging = None;
        match answer {
            Ok((SetupAnswer::Catalog(catalog), onboarding)) => {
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
            Ok((SetupAnswer::Refused(why), _)) => self.fail(why, cx),
            Ok(_) => self.fail("The node answered something other than its catalog.", cx),
            Err(error) => self.fail(error, cx),
        }
    }

    pub fn show_program(&mut self, program: &str, cx: &mut Context<Self>) {
        self.edit(|state| state.shown = Some(program.to_owned()), cx);
    }

    pub fn toggle_program(&mut self, program: &str, cx: &mut Context<Self>) {
        let required =
            (self.state.offered().iter()).any(|offered| offered.id == program && offered.required);
        if required || self.state.needed_by(program).is_some() {
            return;
        }
        self.edit(
            |state| match state.picked.iter().position(|id| id == program) {
                Some(nth) => {
                    state.picked.remove(nth);
                }
                None => state.picked.push(program.to_owned()),
            },
            cx,
        );
    }

    pub fn sign_in(&mut self, kind: ModelKind, cx: &mut Context<Self>) {
        let base = match kind {
            ModelKind::ClaudePlan => "claude",
            ModelKind::ChatGptPlan => "chatgpt",
            ModelKind::ApiKey | ModelKind::Local => {
                return self.pick_kind(kind, cx);
            }
        };
        let held = |name: &str| {
            self.state
                .accounts
                .iter()
                .any(|account| account.name == name)
        };
        let free = (1..)
            .map(|nth| match nth {
                1 => base.to_owned(),
                nth => format!("{base}-{nth}"),
            })
            .find(|name| !held(name))
            .unwrap_or_else(|| base.to_owned());
        self.pick_kind(kind, cx);
        self.begin_login(free, cx);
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
        self.show(Screen::Programs, cx);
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
        let (endpoint, named, at) = (self.state.endpoint.clone(), network.clone(), halo.clone());
        let picked = self.state.picked.clone();
        let work = async move {
            let founder = founding::founder_key(&named, time).await?;
            let found = Found {
                network: named,
                time,
                founder: founder.public_key().to_vec(),
                halo: at,
                picked,
            };
            founding::set_up(&endpoint, &code, &SetupAsk::Found(found)).await
        };
        self.found_call = Some(spawn_on_runtime(cx, work, move |this, answer, cx| {
            this.founded(network, halo, answer, cx)
        }));
    }

    fn founded(
        &mut self,
        network: String,
        halo: String,
        answer: Result<SetupAnswer, String>,
        cx: &mut Context<Self>,
    ) {
        self.found_call = None;
        match answer {
            Ok(SetupAnswer::Founded {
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
                ];
                if self.state.runs(COMPUTE) {
                    steps.push(step(
                        "Compute",
                        "This computer runs the work agents and checks send".to_owned(),
                        Progress::Waiting,
                    ));
                }
                if self.state.runs(MODEL) {
                    steps.push(step(
                        "Models",
                        "This node holds the model accounts you add".to_owned(),
                        Progress::Waiting,
                    ));
                }
                if self.state.runs(HARNESS) {
                    let routed = OFFERED.map(|(_, title)| title).join(" and ");
                    steps.push(step(
                        "Agent routes",
                        format!("{routed} over the harness wire"),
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
                    },
                    cx,
                );
                let endpoint = self.state.endpoint.clone();
                self.session
                    .update(cx, |session, cx| session.connect(endpoint, cx));
            }
            Ok(
                SetupAnswer::Facts { .. }
                | SetupAnswer::Joined { .. }
                | SetupAnswer::Catalog(_)
                | SetupAnswer::Onboarding(_),
            ) => self.fail("The node did not found the network.", cx),
            Ok(SetupAnswer::Refused(why)) => self.fail(why, cx),
            Err(error) => self.fail(error, cx),
        }
    }

    pub fn finish_setting_up(&mut self, cx: &mut Context<Self>) {
        if !self.state.runs(HARNESS) {
            return self.account.update(cx, |account, cx| account.show_desk(cx));
        }
        self.show(Screen::Start, cx);
        self.list(None, cx);
        self.list_models(None, cx);
    }

    pub fn pick_tab(&mut self, tab: Tab, cx: &mut Context<Self>) {
        self.edit(|state| state.tab = tab, cx);
    }

    fn list_models(&mut self, providers: Option<Vec<String>>, cx: &mut Context<Self>) {
        let (client, network) = {
            let account = self.account.read(cx);
            (account.client(), account.network().to_owned())
        };
        let job = async move {
            use futures::StreamExt as _;
            let routes = founding::routes(&client, &network).await?;
            let providers = providers.unwrap_or_else(|| {
                routes
                    .iter()
                    .map(|(provider, _)| provider.clone())
                    .collect()
            });
            let services: Vec<u64> = (providers.iter())
                .map(|provider| {
                    let route = routes.iter().find(|(routed, _)| routed == provider);
                    route.map_or(0, |(_, services)| *services)
                })
                .collect();
            let unheard = |error: noded_client::Error| error.to_string();
            let wrote = client.changed_keys(HARNESS).await.map_err(unheard)?;
            let heads = client.heads_kept(None).await.map_err(unheard)?;
            let mut heard = futures::stream::select(
                wrote.map(|change| change.map(|_| Heard::Wrote)),
                heads.map(|head| head.map(|head| Heard::Head(head.height))),
            );
            let (at, mut offered) = offered_by(&client, &network, &providers, true).await?;
            let asking = Asking::after(at, &services);
            while offered.is_empty() && !providers.is_empty() {
                let Some(next) = heard.next().await else {
                    return Err(
                        "The node stopped telling new blocks before any model was listed."
                            .to_owned(),
                    );
                };
                match asking.heard(next.map_err(unheard)?) {
                    Next::Wait => {}
                    Next::Read => {
                        offered = offered_by(&client, &network, &providers, false).await?.1
                    }
                    Next::Last => {
                        offered = offered_by(&client, &network, &providers, false).await?.1;
                        break;
                    }
                }
            }
            Ok::<_, String>(offered)
        };
        self.edit(|state| state.asking = true, cx);
        self.listing = Some(spawn_on_runtime(cx, job, |this, listed, cx| {
            this.listing = None;
            this.edit(|state| state.asking = false, cx);
            match listed {
                Ok(models) => {
                    this.edit(
                        |state| {
                            state.busy = false;
                            state.model = (!models.is_empty()).then_some(0);
                            state.models = models;
                        },
                        cx,
                    );
                }
                Err(error) => this.fail(error, cx),
            }
        }));
    }

    pub fn pick_start(&mut self, start: Start, cx: &mut Context<Self>) {
        self.edit(|state| state.start = start, cx);
    }

    pub fn pick_model(&mut self, nth: usize, cx: &mut Context<Self>) {
        self.edit(|state| state.model = Some(nth), cx);
    }

    pub fn toggle_local(&mut self, cx: &mut Context<Self>) {
        self.edit(|state| state.local = !state.local, cx);
    }

    pub fn start(
        &mut self,
        folder: String,
        open: impl FnOnce(String, &mut App) + 'static,
        cx: &mut Context<Self>,
    ) {
        let state = &self.state;
        let picked = state.model.and_then(|nth| state.models.get(nth));
        let team = match (state.start, picked) {
            (Start::Team, Some(model)) => Some((model.provider.clone(), model.id.clone())),
            _ => None,
        };
        let (folder, local) = (folder.trim().to_owned(), state.local);
        let Some((provider, model)) = team else {
            self.listing = None;
            self.edit(|state| state.asking = false, cx);
            self.account.update(cx, |account, cx| account.show_desk(cx));
            return;
        };
        let one_name = !folder.contains(['/', '\\']) && !["", ".", ".."].contains(&folder.as_str());
        if local && !one_name {
            return self.fail(
                "Name the folder the agents work in: one name, with no slashes.",
                cx,
            );
        }
        let unplaced = local & !self.state.runs(WORKSPACE);
        if unplaced {
            return self.fail(
                "This network was founded without Workspace, so its agents can't work on this computer.",
                cx,
            );
        }
        let founder = match self.account.read(cx).get().account {
            Some(Some((number, _))) => number,
            _ => return self.fail("Your account is not made yet.", cx),
        };
        let (client, network) = {
            let account = self.account.read(cx);
            (account.client(), account.network().to_owned())
        };
        let halo = self.state.halo_key.clone();
        let onboarding = match self.state.onboarding.clone() {
            Some(Ok(onboarding)) => onboarding,
            Some(Err(why)) => return self.fail(why, cx),
            None => return self.fail("The node gave nothing to start the team with.", cx),
        };
        let job = async move {
            let team = founding::team_accounts(&client, &network, founder, &onboarding).await?;
            let chief = team.first().ok_or("the team has no members")?;
            if local {
                let agents: Vec<u64> = team.iter().map(|member| member.account).collect();
                founding::place(&client, &network, &halo, WORKSPACE, Some(folder)).await?;
                founding::allow(&client, &network, &halo, &agents).await?;
            }
            let put = |blobs: Vec<(String, Vec<u8>)>| {
                crate::runtime::put_bytes(client.clone(), network.clone(), blobs)
            };
            let model = (provider.as_str(), model.as_str());
            let workspace = local.then_some(halo.as_slice());
            let wanted = founding::team_files(&onboarding, &team, model, workspace);
            founding::configure_team(&client, &network, founder, &team, &wanted, put).await?;
            founding::greet(&client, &network, founder, chief, &onboarding.room).await
        };
        self.begin(cx);
        self.call = Some(spawn_on_runtime(
            cx,
            job,
            move |this, set_up: Result<String, String>, cx| {
                this.call = None;
                match set_up {
                    Ok(room) => {
                        this.listing = None;
                        this.edit(
                            |state| {
                                state.busy = false;
                                state.asking = false;
                            },
                            cx,
                        );
                        this.account.update(cx, |account, cx| account.show_desk(cx));
                        open(room, cx);
                    }
                    Err(error) => this.fail(error, cx),
                }
            },
        ));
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
        self.show(Screen::Founding, cx);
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
        let read = self.state.read.clone();
        let setup = self.setup();
        let installing = installs_halo(work, &self.state)
            .then(|| crate::contract::os().local_node())
            .flatten()
            .map(|local| local.halo(founder));
        let provider = match work {
            Work::Account => return,
            Work::Vote | Work::Compute | Work::Model => None,
            Work::Route(nth) => match OFFERED.get(nth) {
                Some((provider, _)) => Some(*provider),
                None => return,
            },
        };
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
            match (work, provider) {
                (Work::Vote, _) => founding::vote(&client, &network, founder, &node).await,
                (Work::Compute, _) => {
                    if let Some(installing) = installing {
                        installing.await?;
                    }
                    founding::place(&client, &network, &halo, COMPUTE, None).await?;
                    founding::offer_compute(&client, &network, &halo, &read).await
                }
                (Work::Model, _) => founding::place(&client, &network, &halo, MODEL, None).await,
                (Work::Route(_), Some(provider)) => {
                    founding::route(&client, &network, provider).await
                }
                _ => Ok(()),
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
        if let Some(next) = next {
            self.work(next, cx);
        }
    }

    fn setup(&self) -> Setup {
        let routes = match self.state.runs(HARNESS) {
            true => OFFERED.len(),
            false => 0,
        };
        Setup {
            computes: self.state.runs(COMPUTE),
            models: self.state.runs(MODEL),
            routes,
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
                state.error.clear();
            },
            cx,
        );
        self.show(Screen::Models, cx);
        self.list(None, cx);
        self.list_models(None, cx);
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
                state.error.clear();
            },
            cx,
        );
        self.account.update(cx, |account, cx| account.show_desk(cx));
    }

    pub fn more_models(&mut self, cx: &mut Context<Self>) {
        let after = self.state.more.clone();
        if after.is_some() {
            self.list(after, cx);
        }
    }

    fn reached(&self, cx: &Context<Self>) -> (noded_client::Client, String) {
        let account = self.account.read(cx);
        (account.client(), account.network().to_owned())
    }

    fn list(&mut self, after: Option<Value>, cx: &mut Context<Self>) {
        self.begin(cx);
        let (client, network) = self.reached(cx);
        let first = after.is_none();
        let job = async move { founding::model_accounts(&client, &network, after).await };
        self.call = Some(spawn_on_runtime(cx, job, move |this, listed, cx| {
            this.call = None;
            match listed {
                Ok((accounts, next)) => {
                    this.edit(
                        |state| {
                            state.busy = false;
                            if first {
                                state.accounts.clear();
                            }
                            state.accounts.extend(accounts);
                            state.more = next;
                        },
                        cx,
                    );
                }
                Err(error) => this.fail(error, cx),
            }
        }));
    }

    fn changed(
        &mut self,
        job: impl Future<Output = Result<(), String>> + 'static,
        cx: &mut Context<Self>,
    ) {
        self.begin(cx);
        self.call = Some(spawn_on_runtime(cx, job, |this, done, cx| {
            this.call = None;
            this.catching = None;
            this.edit(|state| state.login = None, cx);
            match done {
                Ok(()) => {
                    this.list(None, cx);
                    this.list_models(None, cx);
                }
                Err(error) => this.fail(error, cx),
            }
        }));
    }

    pub fn pick_kind(&mut self, kind: ModelKind, cx: &mut Context<Self>) {
        self.catching = None;
        self.edit(
            |state| {
                state.kind = kind;
                state.login = None;
                state.error.clear();
            },
            cx,
        );
    }

    pub fn begin_login(&mut self, name: String, cx: &mut Context<Self>) {
        let (plan, provider) = match self.state.kind {
            ModelKind::ClaudePlan => (ModelPlan::Claude, "anthropic"),
            ModelKind::ChatGptPlan => (ModelPlan::ChatGpt, "openai"),
            ModelKind::ApiKey | ModelKind::Local => return,
        };
        let name = name.trim();
        if name.is_empty() {
            return self.fail("Name the model first.", cx);
        }
        let begun = match sign_in::begin(plan) {
            Ok(begun) => begun,
            Err(failed) => return self.fail(founding::said(failed), cx),
        };
        cx.open_url(&begun.url);
        let login = Login {
            id: begun.login,
            url: begun.url.clone(),
            provider: provider.to_owned(),
            name: name.to_owned(),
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
        let (client, network) = self.reached(cx);
        let Login {
            id, provider, name, ..
        } = login;
        let to = ModelTo { provider, name };
        let job = async move { founding::signed_in(&client, &network, &id, &pasted, to).await };
        self.changed(job, cx);
    }

    pub fn pick_api(&mut self, api: Api, cx: &mut Context<Self>) {
        self.edit(
            |state| {
                state.api = api;
                state.error.clear();
            },
            cx,
        );
    }

    pub fn add_key(&mut self, name: String, base: String, key: String, cx: &mut Context<Self>) {
        let name = name.trim().to_owned();
        if name.is_empty() {
            return self.fail("Name the model first.", cx);
        }
        let api = self.state.api;
        let base = match (self.state.kind, base.trim()) {
            (ModelKind::Local, "") => return self.fail("Say where the server answers.", cx),
            (ModelKind::Local, base) => base.trim_end_matches('/').to_owned(),
            _ => api.wire().base().to_owned(),
        };
        let key = key.trim().to_owned();
        let keyless = key.is_empty();
        let needs_key = self.state.kind == ModelKind::ApiKey;
        if keyless & needs_key {
            return self.fail("Paste the API key.", cx);
        }
        let (client, network) = self.reached(cx);
        let keyed = Keyed {
            wire: api.wire(),
            base,
            key,
        };
        let to = ModelTo {
            provider: api.service().to_owned(),
            name,
        };
        let job = async move { founding::keyed(&client, &network, keyed, to).await };
        self.changed(job, cx);
    }

    pub fn remove(&mut self, provider: String, name: String, cx: &mut Context<Self>) {
        let (client, network) = self.reached(cx);
        let job = async move { founding::remove_model(&client, &network, &provider, &name).await };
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
    fn after(at: u64, services: &[u64]) -> Self {
        let longest = services.iter().copied().max().unwrap_or_default();
        let wait = egress_contract::DEFAULT_WAIT.saturating_mul(longest);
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

async fn offered_by(
    client: &crate::backend::RpcClient,
    network: &str,
    providers: &[String],
    ask: bool,
) -> Result<(u64, Vec<Offered>), String> {
    let (mut offered, mut failed, mut at) = (Vec::new(), None, 0);
    for provider in providers {
        let listed = match ask {
            true => founding::models(client, network, provider).await,
            false => founding::listed(client, network, provider).await,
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

fn installs_halo(work: Work, state: &FoundingState) -> bool {
    work == Work::Compute && state.place == NodeAt::Here
}

fn install_steps(reached: usize) -> Vec<Step> {
    let progress = |nth: usize| match nth.cmp(&reached) {
        std::cmp::Ordering::Less => Progress::Done,
        std::cmp::Ordering::Equal => Progress::Running,
        std::cmp::Ordering::Greater => Progress::Waiting,
    };
    let steps = INSTALL.iter().enumerate();
    let steps =
        steps.map(|(nth, (title, caption))| step(title, (*caption).to_owned(), progress(nth)));
    steps.collect()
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

fn step(title: &str, caption: String, progress: Progress) -> Step {
    Step {
        title: title.to_owned(),
        caption,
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
    fn compute_installs_the_halo_where_the_app_installed_the_node_whatever_the_team_start_toggle() {
        use super::{FoundingState, NodeAt, installs_halo};
        let here = FoundingState {
            place: NodeAt::Here,
            local: false,
            ..FoundingState::default()
        };
        assert!(installs_halo(Work::Compute, &here));
        assert!(!installs_halo(Work::Model, &here));
        let elsewhere = FoundingState {
            place: NodeAt::Elsewhere,
            local: true,
            ..FoundingState::default()
        };
        assert!(!installs_halo(Work::Compute, &elsewhere));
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
    fn asking_reads_on_each_harness_write_and_ends_once_every_service_could_expire() {
        use super::{Asking, Heard, Next};
        let wait = egress_contract::DEFAULT_WAIT;
        let asking = Asking::after(100, &[1, 2]);
        assert_eq!(asking.heard(Heard::Wrote), Next::Read);
        assert_eq!(asking.heard(Heard::Head(100 + 2 * wait - 1)), Next::Wait);
        assert_eq!(asking.heard(Heard::Head(100 + 2 * wait)), Next::Last);
        let unrouted = Asking::after(100, &[]);
        assert_eq!(unrouted.heard(Heard::Head(100)), Next::Last);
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
            founding.show(Screen::Programs, cx);
            founding.begin(cx);
            founding.found_call = Some(gpui_kit::Task::ready(()));
            founding.back(cx);
        });
        assert_eq!(
            screen.read_with(cx, |screen, _| *screen.get()),
            Screen::Found
        );
        founding.update(cx, |founding, cx| founding.back(cx));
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
        assert_eq!(
            screen.read_with(cx, |screen, _| *screen.get()),
            Screen::Programs
        );
    }

    fn walked(setup: Setup) -> Vec<Work> {
        std::iter::successors(Some(Work::Account), |work| work.next(setup)).collect()
    }

    fn agents(routes: usize) -> Setup {
        Setup {
            computes: false,
            models: true,
            routes,
        }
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
    fn a_network_left_without_agents_places_and_routes_nothing() {
        let setup = Setup {
            computes: false,
            models: false,
            routes: 0,
        };
        assert_eq!(walked(setup), [Work::Account, Work::Vote]);
    }

    #[test]
    fn compute_is_placed_after_the_vote_and_the_steps_after_it_move_down_one() {
        let setup = Setup {
            computes: true,
            ..agents(1)
        };
        let expected = [
            Work::Account,
            Work::Vote,
            Work::Compute,
            Work::Model,
            Work::Route(0),
        ];
        assert_eq!(walked(setup), expected);
        assert_eq!(Work::Model.step(setup), 4);
        assert_eq!(Work::Model.step(agents(1)), 3);
        assert_eq!(Work::Route(0).step(setup), 5);
        let alone = Setup {
            computes: true,
            models: false,
            routes: 0,
        };
        assert_eq!(walked(alone), [Work::Account, Work::Vote, Work::Compute]);
    }

    #[test]
    fn the_set_up_places_model_then_routes_each_offered_provider() {
        let expected = [
            Work::Account,
            Work::Vote,
            Work::Model,
            Work::Route(0),
            Work::Route(1),
        ];
        assert_eq!(walked(agents(2)), expected);
    }

    #[test]
    fn routes_follow_the_vote_where_no_model_is_placed() {
        let setup = Setup {
            models: false,
            ..agents(1)
        };
        assert_eq!(walked(setup), [Work::Account, Work::Vote, Work::Route(0)]);
        assert_eq!(Work::Route(0).step(setup), 3);
    }

    #[test]
    fn an_api_key_is_for_its_providers_wire_at_its_base() {
        use super::Api;
        assert_eq!(Api::OpenAi.service(), "openai");
        assert_eq!(Api::Anthropic.service(), "anthropic");
        assert_eq!(Api::OpenAi.wire().base(), "https://api.openai.com/v1");
    }
}
