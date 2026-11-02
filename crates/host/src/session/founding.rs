//! Founding a network from this app and keeping its node's model accounts: the setup code's
//! channel to an unfounded node, the founding, the services and routes set up once the founder's
//! account is made, and the accounts the node serves models with.

use std::future::Future;

use super::{Account, Link, Screen, Session, SessionState, Slice, spawn_on_runtime};
use crate::backend::founding::{self, Mine, Plan};
use gpui_kit::{App, Context, Entity, Subscription, Task};
use noded_client::wire::{
    AccountsAnswer, AccountsAsk, Found, Join, ListedAccount, SetupAnswer, SetupAsk,
};

pub const OFFERED: [(&str, &str); 2] = [("anthropic", "Claude"), ("openai", "ChatGPT")];
pub const HARNESS: &str = "harness";
pub const OPTIONAL: [(&str, &str, &str); 9] = [
    (HARNESS, "Agents", "runs agents and their turns"),
    (
        "ducktape-industries/model-adapter",
        "Models",
        "speaks each provider's wire",
    ),
    ("chat", "Chat", "rooms and threads"),
    ("files", "Files", "shared folders"),
    ("forge", "Forge", "git repositories and changes"),
    (
        "ducktape-industries/wake",
        "Wake",
        "wakes an account on an event",
    ),
    (
        "ducktape-industries/attribution",
        "Attribution",
        "who each thing relates to",
    ),
    (
        "ducktape-industries/activity",
        "Activity",
        "each account's frames",
    ),
    ("crosspond", "Crosspond", "links to other networks"),
];
pub const NEEDS: [(&str, &[&str]); 1] = [(
    HARNESS,
    &[
        "ducktape-industries/model-adapter",
        "chat",
        "files",
        "ducktape-industries/wake",
        "ducktape-industries/attribution",
    ],
)];
const ACCOUNT_STEP: usize = 1;
const SERVICES_STEP: usize = 2;
const ROUTES_STEP: usize = 3;

/// What the founding and models screens draw.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FoundingState {
    pub endpoint: String,
    pub node: Vec<u8>,
    pub seal: [u8; 32],
    pub halo: Vec<String>,
    pub halo_picked: Option<usize>,
    pub services: Vec<String>,
    pub network: String,
    pub busy: bool,
    pub error: String,
    pub steps: Vec<Step>,
    pub accounts: Vec<ListedAccount>,
    pub more: Option<String>,
    pub kind: ModelKind,
    pub api: Api,
    pub login: Option<Login>,
    pub left_out: Vec<String>,
    pub start: Start,
    pub models: Vec<Offered>,
    pub asking: bool,
    pub model: Option<usize>,
    pub local: bool,
    pub tab: Tab,
    pub mine: Option<Mine>,
    pub unkept: bool,
    pub shares: Vec<u64>,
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
    pub fn kept(&self, program: &str) -> bool {
        !self.left_out.iter().any(|left| left == program)
    }

    pub fn needed_by(&self, program: &str) -> Option<&'static str> {
        let needing = NEEDS
            .iter()
            .find(|(needer, needs)| self.kept(needer) && needs.contains(&program));
        needing.map(|(needer, _)| *needer)
    }

    pub fn signed_services(&self) -> Vec<String> {
        let signed = |service: &&str| {
            self.accounts
                .iter()
                .any(|account| account.service == *service)
        };
        OFFERED
            .iter()
            .map(|(service, _)| *service)
            .filter(signed)
            .map(str::to_owned)
            .collect()
    }
}

/// A login begun on the node: its id and the page to sign in at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Login {
    pub id: String,
    pub url: String,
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

    fn base(self) -> &'static str {
        match self {
            Api::Anthropic => "https://api.anthropic.com",
            Api::OpenAi => "https://api.openai.com/v1",
        }
    }

    fn credential(self, key: &str) -> (&'static str, String) {
        let keyless = key.is_empty();
        match self {
            Api::Anthropic => ("x-api-key", key.to_owned()),
            Api::OpenAi if keyless => ("authorization", String::new()),
            Api::OpenAi => ("authorization", format!("Bearer {key}")),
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
    /// The nth service registered and served by this node.
    Serve(usize),
    /// The nth provider routed to its service.
    Route(usize),
}

impl Work {
    fn step(self) -> usize {
        match self {
            Work::Account => ACCOUNT_STEP,
            Work::Serve(_) => SERVICES_STEP,
            Work::Route(_) => ROUTES_STEP,
        }
    }

    fn next(self, services: usize, routes: bool) -> Option<Work> {
        let more = |nth: usize| nth + 1 < services;
        match self {
            Work::Account if services == 0 => None,
            Work::Account => Some(Work::Serve(0)),
            Work::Serve(nth) if more(nth) => Some(Work::Serve(nth + 1)),
            Work::Serve(_) if routes => Some(Work::Route(0)),
            Work::Serve(_) => None,
            Work::Route(nth) if more(nth) => Some(Work::Route(nth + 1)),
            Work::Route(_) => None,
        }
    }
}

pub struct Founding {
    state: FoundingState,
    screen: Entity<Slice<Screen>>,
    session: Entity<Session>,
    account: Entity<Account>,
    code: Option<node_seal::SetupCode>,
    chosen: Option<(String, u64)>,
    serving: Vec<String>,
    pending: Option<Work>,
    call: Option<Task<()>>,
    found_call: Option<Task<()>>,
    waiting: Option<Task<()>>,
    catching: Option<Task<()>>,
    listing: Option<Task<()>>,
    naming: Option<(String, String)>,
    keep: Option<String>,
    keeping: Option<Task<()>>,
    sharing: Option<Task<()>>,
    _account: Subscription,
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
            serving: Vec::new(),
            pending: None,
            call: None,
            found_call: None,
            waiting: None,
            catching: None,
            listing: None,
            naming: None,
            keep: None,
            keeping: None,
            sharing: None,
            _account: observing,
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
        self.show(Screen::Setup, cx);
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
                self.show(Screen::Setup, cx)
            }
            _ => {
                self.code = None;
                self.show(Screen::Connect, cx)
            }
        }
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
            Ok(SetupAnswer::Facts { node, seal, halo }) => {
                self.edit(
                    |state| {
                        state.busy = false;
                        state.endpoint = origin;
                        state.node = node;
                        state.seal = seal;
                        state.halo_picked = (!halo.is_empty()).then_some(0);
                        state.halo = halo;
                    },
                    cx,
                );
                self.show(Screen::Found, cx);
                self.list(None, cx);
            }
            Ok(SetupAnswer::Founded { .. }) => {
                self.fail("This node is founded already. Connect to it instead.", cx)
            }
            Ok(SetupAnswer::Joined { .. }) => self.fail("This node serves a network already.", cx),
            Ok(SetupAnswer::Refused(why)) => self.fail(why, cx),
            Ok(SetupAnswer::Accounts(_)) => {
                self.fail("The node answered with its accounts, not its facts.", cx)
            }
            Err(error) => self.fail(error, cx),
        }
    }

    pub fn toggle_program(&mut self, program: &str, cx: &mut Context<Self>) {
        if self.state.needed_by(program).is_some() {
            return;
        }
        self.edit(
            |state| match state.left_out.iter().position(|left| left == program) {
                Some(nth) => {
                    state.left_out.remove(nth);
                }
                None => state.left_out.push(program.to_owned()),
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
            return self.show(Screen::Setup, cx);
        };
        let time = match &self.chosen {
            Some((chosen, time)) if *chosen == network => *time,
            _ => now_ms(),
        };
        self.chosen = Some((network.clone(), time));
        self.begin(cx);
        let (endpoint, named, at) = (self.state.endpoint.clone(), network.clone(), halo.clone());
        let services = self.state.signed_services();
        let left_out = self.state.left_out.clone();
        let work = async move {
            let founder = founding::founder_key(&named, time).await?;
            let found = Found {
                network: named,
                time,
                founder: founder.public_key().to_vec(),
                halo: at,
                services,
                left_out,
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
            Ok(SetupAnswer::Founded { node, seal }) => {
                self.code = None;
                self.chosen = None;
                self.pending = Some(Work::Account);
                self.serving = self.state.signed_services();
                self.naming = None;
                let served = self.serving.join(" and ");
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
                ];
                if !self.serving.is_empty() {
                    steps.push(step(
                        "Model services",
                        format!("{served} on this node"),
                        Progress::Waiting,
                    ));
                }
                if !self.serving.is_empty() && self.state.kept(HARNESS) {
                    steps.push(step(
                        "Agent routes",
                        format!("{served} through model-adapter"),
                        Progress::Waiting,
                    ));
                }
                self.edit(
                    |state| {
                        state.busy = false;
                        state.network = network;
                        state.node = node;
                        state.seal = seal;
                        state.steps = steps;
                    },
                    cx,
                );
                let endpoint = self.state.endpoint.clone();
                self.session
                    .update(cx, |session, cx| session.connect(endpoint, cx));
            }
            Ok(
                SetupAnswer::Facts { .. } | SetupAnswer::Accounts(_) | SetupAnswer::Joined { .. },
            ) => self.fail("The node did not found the network.", cx),
            Ok(SetupAnswer::Refused(why)) => self.fail(why, cx),
            Err(error) => self.fail(error, cx),
        }
    }

    pub fn finish_setting_up(&mut self, cx: &mut Context<Self>) {
        let agents = self.state.kept(HARNESS) && !self.serving.is_empty();
        if !agents {
            return self.account.update(cx, |account, cx| account.show_desk(cx));
        }
        self.show(Screen::Start, cx);
        self.begin(cx);
        self.list_models(Some(self.serving.clone()), cx);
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
        if local && folder.is_empty() {
            return self.fail("Name the folder the agents work in.", cx);
        }
        let manager = match self.account.read(cx).get().account {
            Some(Some((number, _))) => number,
            _ => return self.fail("Your account is not made yet.", cx),
        };
        let (client, network) = {
            let account = self.account.read(cx);
            (account.client(), account.network().to_owned())
        };
        let node = self.state.node.clone();
        let job = async move {
            let team = founding::team_accounts(&client, &network, manager).await?;
            if local {
                let agents = team.iter().map(|(_, account)| *account).collect();
                let ask = AccountsAsk::LocalTools {
                    dir: Some(folder),
                    manager,
                    agents,
                };
                let service = match founding::accounts(&client, &network, None, ask).await? {
                    AccountsAnswer::LocalTools {
                        service: Some(service),
                    } => service,
                    other => return Err(format!("the node answered {other:?}")),
                };
                founding::serve(&client, &network, &service, &node).await?;
            }
            let put = |blobs: Vec<(String, Vec<u8>)>| {
                crate::runtime::put_bytes(client.clone(), network.clone(), blobs)
            };
            let model = (provider.as_str(), model.as_str());
            founding::configure_team(&client, &network, manager, &team, model, local, put).await?;
            Ok(team)
        };
        self.begin(cx);
        self.call = Some(spawn_on_runtime(
            cx,
            job,
            move |this, set_up: Result<Vec<(String, u64)>, String>, cx| {
                this.call = None;
                match set_up {
                    Ok(team) => {
                        this.listing = None;
                        this.edit(
                            |state| {
                                state.busy = false;
                                state.asking = false;
                            },
                            cx,
                        );
                        this.account.update(cx, |account, cx| account.show_desk(cx));
                        if let Some((_, first)) = team.first() {
                            open(first.to_string(), cx);
                        }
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
        let awaiting_account = self.pending == Some(Work::Account);
        if !awaiting_account {
            return;
        }
        let made = {
            let account = account.read(cx);
            let on_this_network = account.network() == self.state.network;
            let number = match account.get().account {
                Some(Some((number, _))) => Some(number),
                _ => None,
            };
            number.filter(|_| on_this_network)
        };
        let Some(number) = made else {
            return;
        };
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
        self.pending = Work::Account.next(self.serving.len(), self.state.kept(HARNESS));
        if let Some(work) = self.pending {
            self.work(work, cx);
        }
    }

    fn work(&mut self, work: Work, cx: &mut Context<Self>) {
        let (client, network) = {
            let account = self.account.read(cx);
            (account.client(), account.network().to_owned())
        };
        let node = self.state.node.clone();
        let service = match work {
            Work::Account => return,
            Work::Serve(nth) | Work::Route(nth) => self.serving.get(nth).cloned(),
        };
        let Some(service) = service else {
            return;
        };
        self.edit(
            |state| {
                state.error.clear();
                if let Some(step) = state.steps.get_mut(work.step()) {
                    step.progress = Progress::Running;
                }
            },
            cx,
        );
        let job = async move {
            match work {
                Work::Serve(_) => founding::serve(&client, &network, &service, &node).await,
                Work::Route(_) => founding::route(&client, &network, &service).await,
                Work::Account => Ok(()),
            }
        };
        self.call = Some(spawn_on_runtime(cx, job, move |this, done, cx| {
            this.worked(work, done, cx)
        }));
    }

    fn worked(&mut self, work: Work, done: Result<(), String>, cx: &mut Context<Self>) {
        self.call = None;
        if let Err(error) = done {
            self.edit(
                |state| {
                    state.error = error;
                    if let Some(step) = state.steps.get_mut(work.step()) {
                        step.progress = Progress::Failed;
                    }
                },
                cx,
            );
            return;
        }
        let next = work.next(self.serving.len(), self.state.kept(HARNESS));
        let step_finished = next.is_none_or(|next| next.step() != work.step());
        self.pending = next;
        self.edit(
            |state| {
                let finished = state.steps.get_mut(work.step()).filter(|_| step_finished);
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
        let mine = founding::mine(self.account.read(cx).network());
        self.edit(
            |state| {
                state.login = None;
                state.error.clear();
                state.unkept = false;
                state.shares.clear();
                state.mine = mine;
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

    fn list(&mut self, after: Option<String>, cx: &mut Context<Self>) {
        let ask = AccountsAsk::List {
            after: after.clone(),
            limit: None,
        };
        self.ask_node(after, ask, cx);
    }

    fn ask_node(&mut self, after: Option<String>, ask: AccountsAsk, cx: &mut Context<Self>) {
        self.begin(cx);
        let job = self.accounts_ask(ask, cx);
        self.call = Some(spawn_on_runtime(cx, job, move |this, answer, cx| {
            this.answered(after, answer, cx)
        }));
    }

    fn accounts_ask(
        &self,
        ask: AccountsAsk,
        cx: &Context<Self>,
    ) -> impl Future<Output = Result<AccountsAnswer, String>> + 'static {
        let unfounded = self
            .code
            .clone()
            .map(|code| (self.state.endpoint.clone(), code));
        let (client, network) = {
            let account = self.account.read(cx);
            (account.client(), account.network().to_owned())
        };
        let mine = self.state.mine.as_ref().map(|mine| mine.url.clone());
        async move {
            let Some((endpoint, code)) = unfounded else {
                return founding::accounts(&client, &network, mine.as_deref(), ask).await;
            };
            match founding::set_up(&endpoint, &code, &SetupAsk::Accounts(ask)).await? {
                SetupAnswer::Accounts(answered) => Ok(answered),
                SetupAnswer::Refused(why) => Err(why),
                other => Err(format!("the node answered {other:?}")),
            }
        }
    }

    fn await_login(&mut self, login: String, url: String, cx: &mut Context<Self>) {
        let caught = self.accounts_ask(
            AccountsAsk::Caught {
                login: login.clone(),
            },
            cx,
        );
        self.waiting = Some(spawn_on_runtime(cx, caught, move |this, answer, cx| {
            this.waiting = None;
            this.catching = None;
            let current = this
                .state
                .login
                .as_ref()
                .is_some_and(|open| open.id == login);
            if !current {
                return;
            }
            match answer {
                Ok(_) => {
                    this.edit(|state| state.login = None, cx);
                    this.keep_served(cx);
                    this.list(None, cx);
                }
                Err(error) => {
                    this.edit(|state| state.login = None, cx);
                    this.fail(error, cx);
                }
            }
        }));
        let back = async move { founding::came_back(&url).await };
        self.catching = Some(spawn_on_runtime(cx, back, |this, pasted, cx| {
            this.catching = None;
            if let Some(pasted) = pasted {
                this.finish_login(pasted, cx);
            }
        }));
    }

    fn answered(
        &mut self,
        after: Option<String>,
        answer: Result<AccountsAnswer, String>,
        cx: &mut Context<Self>,
    ) {
        self.call = None;
        match answer {
            Ok(AccountsAnswer::Accounts {
                accounts,
                next,
                seal,
            }) => {
                self.edit(
                    |state| {
                        state.busy = false;
                        state.seal = seal;
                        if after.is_none() {
                            state.accounts.clear();
                        }
                        state.accounts.extend(accounts);
                        state.more = next;
                        state.unkept = false;
                    },
                    cx,
                );
                if after.is_none() {
                    self.load_shares(cx);
                }
            }
            Ok(AccountsAnswer::Begun { login, url }) => {
                cx.open_url(&url);
                self.await_login(login.clone(), url.clone(), cx);
                self.edit(
                    |state| {
                        state.busy = false;
                        state.login = Some(Login { id: login, url });
                    },
                    cx,
                );
            }
            Ok(answer @ (AccountsAnswer::Added { .. } | AccountsAnswer::Removed { .. })) => {
                self.waiting = None;
                self.catching = None;
                self.edit(|state| state.login = None, cx);
                if matches!(answer, AccountsAnswer::Added { .. }) {
                    self.keep_served(cx);
                }
                self.list(None, cx);
            }
            Ok(AccountsAnswer::LocalTools { .. }) => self.fail(
                "The node answered with its local tools, not its accounts.",
                cx,
            ),
            Err(error) => {
                let no_node_of_mine = self.code.is_none() && self.state.mine.is_none();
                self.edit(|state| state.unkept = no_node_of_mine, cx);
                self.fail(error, cx)
            }
        }
    }

    pub fn pick_kind(&mut self, kind: ModelKind, cx: &mut Context<Self>) {
        self.waiting = None;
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

    fn sealed(
        &mut self,
        secret: &str,
        cx: &mut Context<Self>,
    ) -> Option<noded_client::wire::Sealed> {
        let unread = self.state.seal == [0; 32];
        if unread {
            self.fail("The node's models have not loaded yet.", cx);
            return None;
        }
        match founding::sealed(self.state.seal, secret) {
            Ok(sealed) => Some(sealed),
            Err(error) => {
                self.fail(error, cx);
                None
            }
        }
    }

    pub fn begin_login(&mut self, name: String, cx: &mut Context<Self>) {
        let plan = match self.state.kind {
            ModelKind::ClaudePlan => Plan::Claude,
            ModelKind::ChatGptPlan => Plan::ChatGpt,
            ModelKind::ApiKey | ModelKind::Local => return,
        };
        let name = name.trim();
        if name.is_empty() {
            return self.fail("Name the model first.", cx);
        }
        let service = self.served_as(plan.service(), cx);
        self.keep = self.state.mine.as_ref().map(|_| service.clone());
        let facts = founding::login_facts(plan, name, &service);
        self.ask_node(None, AccountsAsk::BeginLogin { facts }, cx);
    }

    pub fn finish_login(&mut self, pasted: String, cx: &mut Context<Self>) {
        let Some(login) = self.state.login.clone() else {
            return;
        };
        let pasted = pasted.trim();
        if pasted.is_empty() {
            return self.fail("Paste the code, or the address the browser ended on.", cx);
        }
        let Some(pasted) = self.sealed(pasted, cx) else {
            return;
        };
        let ask = AccountsAsk::FinishLogin {
            login: login.id,
            pasted,
        };
        self.ask_node(None, ask, cx);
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
            _ => api.base().to_owned(),
        };
        let key = key.trim();
        let keyless = key.is_empty();
        let needs_key = self.state.kind == ModelKind::ApiKey;
        if keyless & needs_key {
            return self.fail("Paste the API key.", cx);
        }
        let (header, value) = api.credential(key);
        let Some(key) = self.sealed(&value, cx) else {
            return;
        };
        let service = self.served_as(api.service(), cx);
        self.keep = self.state.mine.as_ref().map(|_| service.clone());
        let ask = AccountsAsk::AddKey {
            name,
            service,
            base,
            header: header.to_owned(),
            key,
            headers: Vec::new(),
        };
        self.ask_node(None, ask, cx);
    }

    fn account_number(&self, cx: &Context<Self>) -> Option<u64> {
        match self.account.read(cx).get().account {
            Some(Some((number, _))) => Some(number),
            _ => None,
        }
    }

    fn served_as(&self, base: &str, cx: &Context<Self>) -> String {
        let labelled = self.state.mine.as_ref().and(self.account_number(cx));
        match labelled {
            Some(number) => founding::service_of(base, number),
            None => base.to_owned(),
        }
    }

    fn own_services(&self, cx: &Context<Self>) -> Vec<String> {
        let Some(number) = self.state.mine.as_ref().and(self.account_number(cx)) else {
            return Vec::new();
        };
        let label = format!(".{number}");
        let mut services: Vec<String> = self
            .state
            .accounts
            .iter()
            .map(|account| account.service.clone())
            .filter(|service| service.ends_with(&label))
            .collect();
        services.sort();
        services.dedup();
        services
    }

    pub fn connect_mine(&mut self, endpoint: String, code: String, cx: &mut Context<Self>) {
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
        let (operator, network) = {
            let account = self.account.read(cx);
            let operator = noded_client::hex::hex_decode(&account.get().signer_key);
            (operator.unwrap_or_default(), account.network().to_owned())
        };
        if operator.is_empty() {
            return self.fail("Sign in to this network first.", cx);
        }
        let source = self.session.read(cx).get().connected_rpc.clone();
        self.begin(cx);
        let ask = SetupAsk::Join(Join {
            node: source,
            operator,
        });
        let asked = origin.clone();
        let work = async move { founding::set_up(&asked, &code, &ask).await };
        self.call = Some(spawn_on_runtime(cx, work, move |this, answer, cx| {
            this.joined(network, origin, answer, cx)
        }));
    }

    fn joined(
        &mut self,
        network: String,
        url: String,
        answer: Result<SetupAnswer, String>,
        cx: &mut Context<Self>,
    ) {
        self.call = None;
        match answer {
            Ok(SetupAnswer::Joined { node, seal }) => {
                let mine = Mine { url, node };
                founding::note_mine(&network, &mine);
                self.edit(
                    |state| {
                        state.busy = false;
                        state.unkept = false;
                        state.seal = seal;
                        state.mine = Some(mine);
                    },
                    cx,
                );
                self.list(None, cx);
            }
            Ok(SetupAnswer::Refused(why)) => self.fail(why, cx),
            Ok(other) => self.fail(
                format!("The node answered {other:?}, not that it joined."),
                cx,
            ),
            Err(error) => self.fail(error, cx),
        }
    }

    fn keep_served(&mut self, cx: &mut Context<Self>) {
        let Some(service) = self.keep.take() else {
            return;
        };
        let Some(mine) = self.state.mine.clone() else {
            return;
        };
        let (client, network) = {
            let account = self.account.read(cx);
            (account.client(), account.network().to_owned())
        };
        let job = async move { founding::keep(&client, &network, &service, &mine.node).await };
        self.keeping = Some(spawn_on_runtime(cx, job, |this, kept, cx| {
            this.keeping = None;
            if let Err(error) = kept {
                this.fail(error, cx);
            }
        }));
    }

    fn load_shares(&mut self, cx: &mut Context<Self>) {
        let Some(service) = self.own_services(cx).into_iter().next() else {
            return;
        };
        let (client, network) = {
            let account = self.account.read(cx);
            (account.client(), account.network().to_owned())
        };
        let job = async move { founding::shares(&client, &network, &service).await };
        self.sharing = Some(spawn_on_runtime(cx, job, |this, shares, cx| {
            this.sharing = None;
            match shares {
                Ok(shares) => {
                    this.edit(|state| state.shares = shares, cx);
                }
                Err(error) => this.fail(error, cx),
            }
        }));
    }

    pub fn share(&mut self, typed: String, cx: &mut Context<Self>) {
        let mut accounts = Vec::new();
        let words = typed.split(|letter: char| letter == ',' || letter.is_whitespace());
        for word in words.filter(|word| !word.is_empty()) {
            match word.parse::<u64>() {
                Ok(number) => accounts.push(number),
                Err(_) => return self.fail(format!("{word} is not an account number."), cx),
            }
        }
        accounts.sort_unstable();
        accounts.dedup();
        let services = self.own_services(cx);
        if services.is_empty() {
            return self.fail("Add an account on your node first.", cx);
        }
        let (client, network) = {
            let account = self.account.read(cx);
            (account.client(), account.network().to_owned())
        };
        self.begin(cx);
        let shared = accounts.clone();
        let job = async move {
            for service in &services {
                founding::share(&client, &network, service, &shared).await?;
            }
            Ok::<(), String>(())
        };
        self.sharing = Some(spawn_on_runtime(cx, job, move |this, done, cx| {
            this.sharing = None;
            match done {
                Ok(()) => {
                    this.edit(
                        |state| {
                            state.busy = false;
                            state.shares = accounts;
                        },
                        cx,
                    );
                }
                Err(error) => this.fail(error, cx),
            }
        }));
    }

    pub fn remove(&mut self, name: String, cx: &mut Context<Self>) {
        self.ask_node(None, AccountsAsk::Remove { name }, cx);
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
        let wait = abi::role::egress::DEFAULT_WAIT.saturating_mul(longest);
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
    use super::{Link, SessionState, Work, unreached};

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
    fn asking_reads_on_each_harness_write_and_ends_once_every_service_could_expire() {
        use super::{Asking, Heard, Next};
        let wait = abi::role::egress::DEFAULT_WAIT;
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

    fn walked(services: usize) -> Vec<Work> {
        std::iter::successors(Some(Work::Account), |work| work.next(services, true)).collect()
    }

    #[test]
    fn a_network_left_without_agents_serves_and_routes_nothing() {
        let walked: Vec<Work> =
            std::iter::successors(Some(Work::Account), |work| work.next(2, false)).collect();
        assert_eq!(walked, [Work::Account, Work::Serve(0), Work::Serve(1)]);
    }

    #[test]
    fn the_set_up_serves_every_picked_service_then_routes_each() {
        let expected = [
            Work::Account,
            Work::Serve(0),
            Work::Serve(1),
            Work::Route(0),
            Work::Route(1),
        ];
        assert_eq!(walked(2), expected);
    }

    #[test]
    fn an_openai_key_rides_as_a_bearer_and_an_anthropic_key_as_itself() {
        use super::Api;
        assert_eq!(
            Api::OpenAi.credential("sk-1"),
            ("authorization", "Bearer sk-1".to_owned())
        );
        assert_eq!(Api::OpenAi.credential(""), ("authorization", String::new()));
        assert_eq!(
            Api::Anthropic.credential("sk-ant"),
            ("x-api-key", "sk-ant".to_owned())
        );
        assert_eq!(Api::OpenAi.base(), "https://api.openai.com/v1");
    }

    #[test]
    fn no_service_picked_ends_the_set_up_at_the_account() {
        assert_eq!(walked(0), [Work::Account]);
    }

    #[test]
    fn one_service_picked_is_served_then_routed() {
        assert_eq!(walked(1), [Work::Account, Work::Serve(0), Work::Route(0)]);
    }
}
