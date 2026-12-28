//! This computer's halo on one network: the one its own node runs in itself, else the run the shell keeps for the app, as
//! its steps tell it; and what its owner rules for it on chain, read again at each write of the halo program: this
//! owner's switches, another device's, a node reached again.

use ducktape_locale::{Phrase, Tongue, phrase};
use noded_client::programs::Unanswered;

use futures::StreamExt as _;
use futures::channel::mpsc;
use gpui_kit::{Context, Entity, Subscription, Task};
use noded_client::Listing;
use noded_client::hex::hex_encode;
use serde_json::{Value, json};

use super::{Account, Endings, Known, LocalNodes, NodeHere, Session, spawn_on_runtime};
use crate::backend::programs::Seat;
use crate::backend::{NetworkPlace, NetworkSeat, RpcClient, address_client};
use crate::contract::{HaloAsked, HaloEnd, HaloServing, HaloStop, HaloTold, Halos, Vouch};

const HALO: &str = "halo";
const SHELL: &str = "shell";
const PAGE: u64 = 100;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Run {
    #[default]
    Off,
    Starting,
    Listed,
    Stopped(HaloStop),
}

/// Where the halo this computer's own node runs in itself stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NodeHalo {
    /// The node does not run, and its halo with it.
    Down,
    /// The node was asked which halo it runs.
    Asked,
    /// It runs one, which its network lists.
    Runs,
    /// Its network lists none of its own now, and why, in the node's words.
    Unlisted(String),
    /// It did not say which it runs, and why.
    Unsaid(Phrase),
    /// This computer's nodes did not read, so one of the network's may be here, and why they did not.
    Unread(Phrase),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Slot {
    pub id: u64,
    pub by_owner: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hosted {
    pub program: String,
    pub slot: Option<Slot>,
}

/// Why the halo program did not say, or do, what was asked of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refused {
    /// No node answered: the log has the transport's own words.
    Unreached,
    /// The program's sentence, or this app's.
    Said(Phrase),
}

impl From<Phrase> for Refused {
    fn from(sentence: Phrase) -> Self {
        Self::Said(sentence)
    }
}

impl From<Unanswered> for Refused {
    fn from(unanswered: Unanswered) -> Self {
        match unanswered {
            Unanswered::Unreached(why) => {
                tracing::warn!(target: "ducktape::app", reason = "halo_unreached", error = %why.of(Tongue::English), "no node answered for the halo program");
                Self::Unreached
            }
            said => Self::Said(said.said()),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ruled {
    pub attached: bool,
    pub allowed: Vec<String>,
    pub programs: Vec<Hosted>,
    pub no_account: Option<String>,
}

impl Ruled {
    pub fn shell(&self) -> bool {
        self.allowed.iter().any(|grant| grant == SHELL)
    }

    /// Without the programs the network does not run: the chain takes a slot for one of them, lists it nowhere and no
    /// halo runs anything in it, so its switch would do nothing a person could see.
    fn installed(self, runs: impl Fn(&str) -> bool) -> Self {
        let programs = self.programs.into_iter();
        Self {
            programs: programs.filter(|it| runs(&it.program)).collect(),
            ..self
        }
    }

    fn allowed_with_shell(&self, on: bool) -> Vec<String> {
        let mut allowed: Vec<String> = (self.allowed.iter())
            .filter(|grant| *grant != SHELL)
            .cloned()
            .collect();
        if on {
            allowed.push(SHELL.to_owned());
        }
        allowed
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Switch {
    Attach(bool),
    Shell(bool),
    Program(String, bool),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HaloState {
    pub by_node: Option<NodeHalo>,
    pub run: Run,
    /// The halo that runs says it holds no link to its network.
    pub away: bool,
    pub key: Option<String>,
    pub ruled: Option<Result<Ruled, Refused>>,
    pub sending: bool,
    pub refused: Option<Refused>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Next {
    Nothing,
    Listen(String),
    Relaunch,
    Read,
    Consider,
    Stop(HaloStop),
}

impl HaloState {
    pub fn told(&mut self, told: HaloTold) -> Next {
        match told {
            HaloTold::Serving(HaloServing { key, http }) => {
                self.run = Run::Starting;
                self.key = Some(key);
                Next::Listen(http)
            }
            HaloTold::Reaches(reaches) => {
                self.away = !reaches;
                Next::Nothing
            }
            HaloTold::Ended(end) => {
                self.away = false;
                self.ended(end)
            }
        }
    }

    fn ended(&mut self, end: HaloEnd) -> Next {
        match end {
            HaloEnd::Asked => {
                self.ruled = None;
                self.run = Run::Off;
                Next::Consider
            }
            HaloEnd::EndpointLost => {
                self.run = Run::Starting;
                Next::Relaunch
            }
            HaloEnd::Stopped(stop) => {
                self.run = Run::Stopped(stop);
                self.ruled = None;
                Next::Nothing
            }
        }
    }

    pub fn unlisted(&mut self, why: String) -> Next {
        match self.run {
            Run::Starting => Next::Stop(HaloStop::Unlisted(why)),
            _ => Next::Nothing,
        }
    }

    pub fn listed(&mut self) -> Next {
        match self.run {
            Run::Starting => {
                self.run = Run::Listed;
                Next::Read
            }
            _ => Next::Nothing,
        }
    }

    pub fn of_the_node(&mut self, stands: NodeHalo, key: Option<String>) -> Next {
        let is_unmoved = self.by_node.as_ref() == Some(&stands) && self.key == key;
        if is_unmoved {
            return Next::Nothing;
        }
        *self = Self {
            by_node: Some(stands),
            key,
            ..Self::default()
        };
        match self.is_listed() {
            true => Next::Read,
            false => Next::Nothing,
        }
    }

    fn is_listed(&self) -> bool {
        let is_the_nodes = self.by_node == Some(NodeHalo::Runs) && self.key.is_some();
        self.run == Run::Listed || is_the_nodes
    }

    pub fn started(&mut self) {
        self.run = Run::Starting;
        self.ruled = None;
        self.refused = None;
    }

    pub fn switched(&mut self, sent: Result<(), Refused>) -> Next {
        match sent {
            Ok(()) => {
                self.refused = None;
                Next::Read
            }
            Err(why) => {
                self.sending = false;
                self.refused = Some(why);
                Next::Nothing
            }
        }
    }

    pub fn read(&mut self, ruled: Result<Ruled, Refused>, switching: bool) {
        self.ruled = Some(ruled);
        self.sending = switching;
    }

    /// As Settings shows it: of the programs the network allows halo code, those it runs, as `runs` says.
    pub fn shown(&self, runs: impl Fn(&str) -> bool) -> Self {
        let ruled = self.ruled.clone();
        Self {
            ruled: ruled.map(|ruled| ruled.map(|ruled| ruled.installed(runs))),
            ..self.clone()
        }
    }

    pub fn starts(&self, on: bool) -> bool {
        on && self.run == Run::Off
    }

    pub fn op_of(&self, switch: &Switch) -> Option<Value> {
        let key = self.key.as_ref()?;
        let Some(Ok(ruled)) = &self.ruled else {
            return None;
        };
        let op = match switch {
            Switch::Attach(on) => json!({"attach": {"node": key, "attached": on}}),
            Switch::Shell(on) => {
                json!({"allow": {"node": key, "grants": ruled.allowed_with_shell(*on)}})
            }
            Switch::Program(program, true) => {
                json!({"place_on": {"node": key, "program": program, "folder": null}})
            }
            Switch::Program(program, false) => {
                let hosted = ruled.programs.iter().find(|it| it.program == *program)?;
                json!({"unplace": {"id": hosted.slot?.id}})
            }
        };
        Some(op)
    }
}

/// Whose halo of the network in hand runs on this computer: its own node's goes before one of the app's.
enum RunBy {
    /// Not known while this computer's nodes are being read.
    Unread,
    /// The app's, once its person switches it on.
    App,
    /// Its own node's, which stands so, and its key.
    Node(NodeHalo, Option<String>),
}

type HaloOfNode = Result<Listing, Phrase>;

/// This computer's own node as last asked for its halo.
struct NodeAsked {
    at: String,
    said: Option<HaloOfNode>,
    _asking: Task<()>,
}

pub struct Halo {
    state: HaloState,
    halos: Option<&'static dyn Halos>,
    asked: Option<HaloAsked>,
    session: Entity<Session>,
    account: Entity<Account>,
    known: Entity<Known>,
    endings: Entity<Endings>,
    nodes: Option<Entity<LocalNodes>>,
    node_asked: Option<NodeAsked>,
    told: mpsc::UnboundedSender<HaloTold>,
    _hearing: Task<()>,
    listen: Option<Task<()>>,
    call: Option<Task<()>>,
    reading: Option<Task<()>>,
    /// No node answered the last read: it reads again once the network is reached.
    again: Option<Task<()>>,
    /// The node whose writes of the halo program it hears, until that node refuses the feed.
    hears: Option<(String, Task<()>)>,
    ways: Ways,
    _session: Subscription,
    _account: Subscription,
    _known: Subscription,
    _endings: Subscription,
    _nodes: Option<Subscription>,
}

type Read = rt::Fut<'static, Result<Ruled, Refused>>;

/// How it asks its node: the halo program's writes, and what its owner rules; and this computer's own node: its halo.
#[derive(Clone, Copy)]
struct Ways {
    writes: fn(&RpcClient, &str) -> crate::runtime::Writes,
    ruled: fn(Result<Seat, Phrase>, String, u64) -> Read,
    halo_of_node: fn(String) -> rt::Fut<'static, HaloOfNode>,
}

impl Default for Ways {
    fn default() -> Self {
        Self {
            writes: crate::runtime::writes,
            ruled: |seat, key, me| Box::pin(async move { ruled_of(&seat?, &key, me).await }),
            halo_of_node: |address| {
                Box::pin(async move {
                    let listed = address_client(address).listed().await;
                    listed.map_err(|error| error.said())
                })
            },
        }
    }
}

impl Halo {
    pub fn new(
        session: Entity<Session>,
        account: Entity<Account>,
        known: Entity<Known>,
        endings: Entity<Endings>,
        cx: &mut Context<Self>,
    ) -> Self {
        let on_session = cx.observe(&session, |this, _, cx| this.consider(cx));
        let on_account = cx.observe(&account, |this, _, cx| this.consider(cx));
        let on_known = cx.observe(&known, |this, _, cx| this.consider(cx));
        let on_endings = cx.observe(&endings, |this, _, cx| this.consider(cx));
        let nodes = LocalNodes::of(cx);
        let on_nodes =
            (nodes.as_ref()).map(|nodes| cx.observe(nodes, |this, _, cx| this.consider(cx)));
        let (told, mut hearing) = mpsc::unbounded();
        let hearing = cx.spawn(async move |this, cx| {
            while let Some(told) = hearing.next().await {
                let heard = this.update(cx, |this, cx| this.heard(told, cx));
                if heard.is_err() {
                    return;
                }
            }
        });
        Self {
            state: HaloState::default(),
            halos: crate::contract::os().halos(),
            asked: None,
            session,
            account,
            known,
            endings,
            nodes,
            node_asked: None,
            told,
            _hearing: hearing,
            listen: None,
            call: None,
            reading: None,
            again: None,
            hears: None,
            ways: Ways::default(),
            _session: on_session,
            _account: on_account,
            _known: on_known,
            _endings: on_endings,
            _nodes: on_nodes,
        }
    }

    pub fn get(&self) -> &HaloState {
        &self.state
    }

    pub fn here() -> bool {
        crate::contract::os().halos().is_some()
    }

    pub fn on(&self, cx: &Context<Self>) -> bool {
        let chain = &self.session.read(cx).get().chain;
        self.known.read(cx).get().halo_on(chain)
    }

    pub fn set_on(&mut self, on: bool, cx: &mut Context<Self>) {
        let chain = self.session.read(cx).get().chain.clone();
        self.known
            .update(cx, |known, cx| known.set_halo_on(&chain, on, cx));
    }

    pub fn start_again(&mut self, cx: &mut Context<Self>) {
        let Run::Stopped(_) = self.state.run else {
            return;
        };
        self.edit(|state| state.run = Run::Off, cx);
        self.consider(cx);
    }

    pub fn ask_node_again(&mut self, cx: &mut Context<Self>) {
        self.node_asked = None;
        let is_unread = matches!(self.state.by_node, Some(NodeHalo::Unread(_)));
        match self.nodes.clone().filter(|_| is_unread) {
            Some(nodes) => nodes.update(cx, |nodes, cx| nodes.reread(cx)),
            None => self.consider(cx),
        }
    }

    pub fn switch(&mut self, switch: Switch, cx: &mut Context<Self>) {
        if self.state.sending {
            return;
        }
        let Some(op) = self.state.op_of(&switch) else {
            return;
        };
        let Some((seat, ..)) = self.seated(cx) else {
            return;
        };
        self.edit(|state| state.sending = true, cx);
        let job = async move { sent(&seat?, op).await };
        self.call = Some(spawn_on_runtime(cx, job, Self::switched));
    }

    fn consider(&mut self, cx: &mut Context<Self>) {
        let Some(halos) = self.halos else {
            return;
        };
        self.reads_again_if_due(cx);
        let on = self.on(cx);
        match self.run_by(halos, on, cx) {
            RunBy::Unread => return,
            RunBy::Node(stands, key) => return self.follow_node(stands, key, cx),
            RunBy::App => {}
        }
        if self.state.by_node.is_some() {
            self.edit(|state| *state = HaloState::default(), cx);
        }
        if self.state.starts(on) {
            if let Some(asked) = self.asked_now(cx) {
                self.start(asked, cx);
            }
            return;
        }
        if on {
            return;
        }
        match &self.state.run {
            Run::Off => {}
            Run::Stopped(_) => {
                self.edit(|state| state.run = Run::Off, cx);
            }
            Run::Starting | Run::Listed => {
                if let Some(asked) = &self.asked {
                    halos.stop(asked, HaloEnd::Asked);
                }
            }
        }
    }

    fn run_by(&mut self, halos: &dyn Halos, on: bool, cx: &mut Context<Self>) -> RunBy {
        let session = self.session.read(cx).get();
        let network = (session.network.clone(), session.founded);
        let nodes = self.nodes.as_ref().map(|nodes| nodes.read(cx));
        let here = nodes.map_or(NodeHere::None, |nodes| {
            nodes.here(&session.connected_rpc, &network)
        });
        let app_runs_one = matches!(self.state.run, Run::Starting | Run::Listed);
        let is_the_apps =
            here == NodeHere::None || app_runs_one || (on && halos.joined(&network.0, network.1));
        if is_the_apps {
            self.node_asked = None;
            return RunBy::App;
        }
        match here {
            NodeHere::At(address) => self.asked_at(address, cx),
            NodeHere::Down => {
                self.node_asked = None;
                RunBy::Node(NodeHalo::Down, None)
            }
            NodeHere::Unread(Some(why)) => RunBy::Node(NodeHalo::Unread(why), None),
            NodeHere::Unread(None) | NodeHere::None => RunBy::Unread,
        }
    }

    fn asked_at(&mut self, address: String, cx: &mut Context<Self>) -> RunBy {
        let asked = self.node_asked.as_ref().filter(|node| node.at == address);
        let said = match asked {
            Some(node) => node.said.clone(),
            None => {
                let asking = (self.ways.halo_of_node)(address.clone());
                self.node_asked = Some(NodeAsked {
                    at: address,
                    said: None,
                    _asking: spawn_on_runtime(cx, asking, Self::node_said),
                });
                None
            }
        };
        match said {
            None => RunBy::Node(NodeHalo::Asked, None),
            Some(Ok(Listing::Listed(key))) => {
                RunBy::Node(NodeHalo::Runs, key.map(|key| hex_encode(&key)))
            }
            Some(Ok(Listing::Unlisted {
                runs_none: true, ..
            })) => RunBy::App,
            Some(Ok(Listing::Unlisted { why, .. })) => RunBy::Node(NodeHalo::Unlisted(why), None),
            Some(Err(why)) => RunBy::Node(NodeHalo::Unsaid(why), None),
        }
    }

    fn node_said(&mut self, said: HaloOfNode, cx: &mut Context<Self>) {
        if let Some(node) = &mut self.node_asked {
            node.said = Some(said);
        }
        self.consider(cx);
    }

    fn follow_node(&mut self, stands: NodeHalo, key: Option<String>, cx: &mut Context<Self>) {
        let mut next = Next::Nothing;
        self.edit(|state| next = state.of_the_node(stands, key), cx);
        self.go(next, cx);
    }

    fn start(&mut self, asked: HaloAsked, cx: &mut Context<Self>) {
        let Some(halos) = self.halos else {
            return;
        };
        let vouch = vouched_by(self.account.read(cx).seat().clone());
        halos.start(asked.clone(), vouch, self.told.clone());
        self.asked = Some(asked);
        self.listen = None;
        self.edit(HaloState::started, cx);
    }

    fn heard(&mut self, told: HaloTold, cx: &mut Context<Self>) {
        let mut next = Next::Nothing;
        self.edit(|state| next = state.told(told), cx);
        self.go(next, cx);
    }

    fn heard_listed(&mut self, listed: Result<Listing, String>, cx: &mut Context<Self>) {
        self.listen = None;
        let mut next = Next::Nothing;
        self.edit(
            |state| {
                next = match listed {
                    Ok(Listing::Listed(_)) => state.listed(),
                    Ok(Listing::Unlisted { why, .. }) | Err(why) => state.unlisted(why),
                }
            },
            cx,
        );
        self.go(next, cx);
    }

    fn go(&mut self, next: Next, cx: &mut Context<Self>) {
        match next {
            Next::Nothing => {}
            Next::Listen(http) => {
                let job = async move { (RpcClient::new(http).listed().await).map_err(said) };
                self.listen = Some(spawn_on_runtime(cx, job, Self::heard_listed));
            }
            Next::Relaunch => match self.asked_now(cx) {
                Some(asked) => self.start(asked, cx),
                None => {
                    self.edit(|state| state.run = Run::Off, cx);
                }
            },
            Next::Read => self.read(cx),
            Next::Consider => self.consider(cx),
            Next::Stop(stop) => {
                if let (Some(halos), Some(asked)) = (self.halos, &self.asked) {
                    halos.stop(asked, HaloEnd::Stopped(stop));
                }
            }
        }
    }

    /// Reads what its owner rules now, and hears the next write of it.
    pub fn read(&mut self, cx: &mut Context<Self>) {
        self.hear_writes(cx);
        let Some((seat, key, me)) = self.seated(cx) else {
            return;
        };
        let job = (self.ways.ruled)(seat, key, me);
        self.reading = Some(spawn_on_runtime(cx, job, Self::landed));
    }

    fn hear_writes(&mut self, cx: &mut Context<Self>) {
        let client = self.account.read(cx).client();
        if self.hears_from(client.endpoint()) {
            return;
        }
        let mut writes = (self.ways.writes)(&client, HALO);
        let heard = cx.spawn(async move |this, cx| {
            while writes.next().await.is_some() {
                if this.update(cx, Self::read).is_err() {
                    return;
                }
            }
            let _ = this.update(cx, |this, _| this.hears = None);
        });
        self.hears = Some((client.endpoint().to_owned(), heard));
    }

    fn hears_from(&self, endpoint: &str) -> bool {
        (self.hears.as_ref()).is_some_and(|(node, _)| node == endpoint)
    }

    fn reads_again_if_due(&mut self, cx: &mut Context<Self>) {
        let listed = self.state.is_listed();
        let node_moved =
            self.hears.is_some() && !self.hears_from(self.account.read(cx).client().endpoint());
        let never_read = self.state.ruled.is_none() & self.reading.is_none();
        if listed & (node_moved | never_read) {
            self.read(cx);
        }
    }

    fn landed(&mut self, ruled: Result<Ruled, Refused>, cx: &mut Context<Self>) {
        self.reading = None;
        let unreached = matches!(ruled, Err(Refused::Unreached));
        self.again = unreached.then(|| self.reads_when_reached(cx));
        let switching = self.call.is_some();
        self.edit(|state| state.read(ruled, switching), cx);
    }

    fn reads_when_reached(&self, cx: &mut Context<Self>) -> Task<()> {
        let reached = self.session.read(cx).network().when_reached();
        cx.spawn(async move |this, cx| {
            if reached.await {
                let _ = this.update(cx, Self::read);
            }
        })
    }

    fn switched(&mut self, sent: Result<(), Refused>, cx: &mut Context<Self>) {
        self.call = None;
        let mut next = Next::Nothing;
        self.edit(|state| next = state.switched(sent), cx);
        self.go(next, cx);
    }

    /// What a halo of the app's is started with; none while nothing says whose it is or how it joins, and none for a
    /// network being taken off this computer, which would list it again.
    fn asked_now(&self, cx: &Context<Self>) -> Option<HaloAsked> {
        let owner = self.me(cx)?;
        let join = self.session.read(cx).joined_by()?;
        let session = self.session.read(cx).get();
        let network = NetworkPlace {
            network: session.network.clone(),
            founded: session.founded,
            genesis: session.genesis,
        };
        let stays = !self.endings.read(cx).takes_off(&network, cx);
        let named = !session.network.is_empty();
        (named & stays).then(|| HaloAsked {
            network: session.network.clone(),
            founded: session.founded,
            join,
            owner,
        })
    }

    fn me(&self, cx: &Context<Self>) -> Option<u64> {
        match self.account.read(cx).get().account {
            Some(Some((number, _))) => Some(number),
            _ => None,
        }
    }

    fn seated(&self, cx: &Context<Self>) -> Option<(Result<Seat, Phrase>, String, u64)> {
        let key = self.state.key.clone()?;
        let me = self.me(cx)?;
        let account = self.account.read(cx);
        let seat = Seat::new(account.client(), account.seat());
        Some((seat, key, me))
    }

    fn edit(&mut self, edit: impl FnOnce(&mut HaloState), cx: &mut Context<Self>) -> bool {
        super::slice::edit_compared(&mut self.state, edit, cx)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn seed(&mut self, state: HaloState, cx: &mut Context<Self>) {
        self.state = state;
        cx.notify();
    }
}

impl Drop for Halo {
    fn drop(&mut self) {
        let Some(halos) = self.halos else {
            return;
        };
        if let Some(asked) = &self.asked {
            halos.leave(asked, &self.told);
        }
    }
}

fn said(error: impl std::fmt::Display) -> String {
    error.to_string()
}

#[cfg(feature = "reach")]
fn vouched_by(seat: NetworkSeat) -> Vouch {
    std::sync::Arc::new(move |node, halo| {
        let seat = seat.clone();
        Box::pin(async move {
            let signer = seat.signer_once_seated().await;
            let signer = signer.ok_or("this device's keys are gone")?;
            let vouched = crate::backend::reach::vouched_for(&signer, &node, &halo);
            (vouched.await).map_err(|refused| refused.0.of(Tongue::English).to_string())
        })
    })
}

#[cfg(not(feature = "reach"))]
fn vouched_by(_: NetworkSeat) -> Vouch {
    std::sync::Arc::new(|_, _| {
        let none = "this build vouches for no halo".to_owned();
        Box::pin(std::future::ready(Err(none)))
    })
}

async fn asked(seat: &Seat, query: Value) -> Result<Value, Refused> {
    Ok(seat.node().host.ask(HALO, query).await?)
}

async fn sent(seat: &Seat, op: Value) -> Result<(), Refused> {
    seat.node().host.send(HALO, op).await?;
    Ok(())
}

async fn ruled_of(seat: &Seat, key: &str, me: u64) -> Result<Ruled, Refused> {
    let listed = asked(seat, json!({"node": {"key": key}})).await?;
    match claim_of(&listed["node"], me) {
        Claim::Owned => {}
        Claim::Asked => sent(seat, json!({"claim": {"node": key}})).await?,
        Claim::Other => {
            return Err(Refused::Said(phrase(
                "The chain lists this halo for another account.",
                "체인에는 이 halo가 다른 계정의 것으로 올라 있습니다.",
            )));
        }
    }
    let hosting = asked(seat, json!({"hosting": {"key": key}})).await?;
    let mut placements = Vec::new();
    let mut after = Value::Null;
    loop {
        let page = json!({"placements": {"node": key, "after": after, "limit": PAGE}});
        let reply = asked(seat, page).await?;
        let read = &reply["placements"];
        placements.extend(read["placements"].as_array().cloned().unwrap_or_default());
        after = read["next"].clone();
        if after.is_null() {
            break;
        }
    }
    let mut granted = Vec::new();
    let mut after = Value::Null;
    loop {
        let reply = asked(seat, json!({"grants_of": {"after": after, "limit": PAGE}})).await?;
        let read = &reply["grants_of"];
        granted.extend(read["grants"].as_array().cloned().unwrap_or_default());
        after = read["next"].clone();
        if after.is_null() {
            break;
        }
    }
    let writes = asked(seat, json!({"writes": {"key": key}})).await;
    Ok(Ruled {
        no_account: writes.ok().and_then(|reply| no_account(&reply["writes"])),
        ..ruled_from(&hosting["hosting"], &placements, &granted, me)
    })
}

fn no_account(writes: &Value) -> Option<String> {
    writes["why"].as_str().map(str::to_owned)
}

#[derive(Debug, PartialEq, Eq)]
enum Claim {
    Owned,
    Asked,
    Other,
}

fn claim_of(node: &Value, me: u64) -> Claim {
    if node["owner"].as_u64() == Some(me) {
        return Claim::Owned;
    }
    match node["asks"].as_u64() == Some(me) {
        true => Claim::Asked,
        false => Claim::Other,
    }
}

fn words(listed: &Value) -> Vec<String> {
    let listed = listed.as_array().cloned().unwrap_or_default();
    (listed.iter())
        .filter_map(|word| word.as_str().map(str::to_owned))
        .collect()
}

fn ruled_from(hosting: &Value, placements: &[Value], granted: &[Value], me: u64) -> Ruled {
    let slot_of = |program: &str| {
        let placed = placements.iter().find(|it| it["program"] == program)?;
        Some(Slot {
            id: placed["id"].as_u64()?,
            by_owner: placed["by"].as_u64() == Some(me),
        })
    };
    let programs = (granted.iter())
        .filter_map(|row| row["program"].as_str())
        .map(|program| Hosted {
            program: program.to_owned(),
            slot: slot_of(program),
        })
        .collect();
    Ruled {
        attached: hosting["chain_places"].as_bool().unwrap_or(false),
        allowed: words(&hosting["allowed"]),
        programs,
        no_account: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::Network;
    use crate::session::{Net, NodeRun, SessionState, Shared, Teardown};
    use crate::teardown::{
        AccountKeys, Chain, Counted, Ended, OnChain, Place, Plan, Standing, Untold, Walk, What,
        Workspace,
    };
    use futures::channel::oneshot;
    use gpui_kit::{AppContext as _, TestAppContext};
    use std::cell::RefCell;
    use std::collections::VecDeque;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, Ordering};

    thread_local! {
        static WRITES: RefCell<Vec<tokio::sync::mpsc::Sender<()>>> =
            const { RefCell::new(Vec::new()) };
        static RULED: RefCell<VecDeque<Result<Ruled, Refused>>> =
            const { RefCell::new(VecDeque::new()) };
        static ASKED: RefCell<Vec<(String, oneshot::Sender<HaloOfNode>)>> =
            const { RefCell::new(Vec::new()) };
    }

    fn played() -> Ways {
        Ways {
            writes: |_, program| {
                assert_eq!(program, HALO);
                let (tell, writes) = crate::runtime::Writes::idle();
                WRITES.with(|kept| kept.borrow_mut().push(tell));
                writes
            },
            ruled: |_, _, _| {
                let ruled = RULED.with(|ruled| ruled.borrow_mut().pop_front());
                Box::pin(std::future::ready(ruled.expect("a read nothing asked for")))
            },
            halo_of_node: |address| {
                let (answer, said) = oneshot::channel();
                ASKED.with(|asked| asked.borrow_mut().push((address, answer)));
                Box::pin(async move { said.await.expect("the node was never heard") })
            },
        }
    }

    fn answers(ruled: impl IntoIterator<Item = Result<Ruled, Refused>>) {
        RULED.with(|kept| kept.borrow_mut().extend(ruled));
    }

    fn written(feed: usize) {
        WRITES.with(|kept| kept.borrow()[feed].try_send(()).expect("it hears the node"));
    }

    fn attached(attached: bool) -> Ruled {
        Ruled {
            attached,
            ..Ruled::default()
        }
    }

    fn listed(cx: &mut TestAppContext) -> (Entity<Halo>, Entity<Account>) {
        WRITES.with(|kept| kept.borrow_mut().clear());
        RULED.with(|kept| kept.borrow_mut().clear());
        cx.update(|cx| {
            let session = super::super::tests::session(cx);
            let (_, account, _) = session.read(cx).parts();
            let me = super::super::AccountState {
                account: Some(Some((7, "eddy".to_owned()))),
                ..Default::default()
            };
            account.update(cx, |account, cx| {
                account.seed_network("http://127.0.0.1:1", "halo-net", "ed25519:7");
                account.seed(me, None, None, cx);
            });
            let known = cx.new(Known::load);
            let halo = cx.new(|cx| {
                let endings = cx.new(|_| Endings::default());
                let mut halo = Halo::new(session, account.clone(), known, endings, cx);
                halo.ways = played();
                halo.state.run = Run::Listed;
                halo.state.key = Some("0c6f".to_owned());
                halo
            });
            (halo, account)
        })
    }

    fn ruled(halo: &Entity<Halo>, cx: &TestAppContext) -> Option<Result<Ruled, Refused>> {
        halo.read_with(cx, |halo, _| halo.get().ruled.clone())
    }

    #[gpui_kit::test]
    fn rules_that_could_not_be_read_are_read_at_the_next_write_of_them(cx: &mut TestAppContext) {
        let (halo, _) = listed(cx);
        answers([Err(Refused::Unreached)]);
        halo.update(cx, Halo::read);
        cx.run_until_parked();
        assert_eq!(ruled(&halo, cx), Some(Err(Refused::Unreached)));
        answers([Ok(attached(true))]);
        written(0);
        cx.run_until_parked();
        assert_eq!(ruled(&halo, cx), Some(Ok(attached(true))));
        answers([Ok(attached(false))]);
        written(0);
        cx.run_until_parked();
        assert_eq!(
            ruled(&halo, cx),
            Some(Ok(attached(false))),
            "another device's"
        );
    }

    #[gpui_kit::test]
    fn rules_no_node_answered_for_come_by_themselves_once_the_network_is_reached(
        cx: &mut TestAppContext,
    ) {
        let (halo, _) = listed(cx);
        let network = halo.read_with(cx, |halo, cx| halo.session.read(cx).network().clone());
        answers([Err(Refused::Unreached)]);
        halo.update(cx, Halo::read);
        cx.run_until_parked();
        assert_eq!(ruled(&halo, cx), Some(Err(Refused::Unreached)));
        answers([Err(Refused::Unreached)]);
        network.head_reached(7);
        cx.run_until_parked();
        answers([Ok(attached(true))]);
        network.head_reached(8);
        cx.run_until_parked();
        assert_eq!(ruled(&halo, cx), Some(Ok(attached(true))));
        network.head_reached(9);
        cx.run_until_parked();
    }

    #[gpui_kit::test]
    fn rules_are_read_again_off_the_node_the_app_moved_to(cx: &mut TestAppContext) {
        let (halo, account) = listed(cx);
        answers([Ok(attached(true))]);
        halo.update(cx, Halo::read);
        cx.run_until_parked();
        answers([Ok(attached(false))]);
        account.update(cx, |account, _| {
            account.seed_network("http://127.0.0.1:2", "halo-net", "ed25519:7")
        });
        halo.update(cx, Halo::reads_again_if_due);
        cx.run_until_parked();
        assert_eq!(ruled(&halo, cx), Some(Ok(attached(false))));
        answers([Ok(attached(true))]);
        written(1);
        cx.run_until_parked();
        assert_eq!(
            ruled(&halo, cx),
            Some(Ok(attached(true))),
            "it hears that node"
        );
    }

    #[gpui_kit::test]
    fn a_write_heard_while_a_switch_is_on_its_way_leaves_the_switch_on_its_way(
        cx: &mut TestAppContext,
    ) {
        let (halo, _) = listed(cx);
        answers([Ok(attached(false))]);
        halo.update(cx, Halo::read);
        cx.run_until_parked();
        halo.update(cx, |halo, _| {
            halo.state.sending = true;
            halo.call = Some(Task::ready(()));
        });
        answers([Ok(attached(true))]);
        written(0);
        cx.run_until_parked();
        assert_eq!(ruled(&halo, cx), Some(Ok(attached(true))));
        let sending = halo.read_with(cx, |halo, _| halo.get().sending);
        assert!(
            sending,
            "its own write ended the switch before it was answered"
        );
        answers([Ok(attached(true))]);
        halo.update(cx, |halo, cx| halo.switched(Ok(()), cx));
        cx.run_until_parked();
        assert!(!halo.read_with(cx, |halo, _| halo.get().sending));
    }

    const NODE: &str = "http://127.0.0.1:8545";
    const GENESIS: [u8; 32] = [1; 32];

    /// This computer's halos as the shell runs them, with what the host asked of them.
    #[derive(Default)]
    struct Ran {
        started: Mutex<Vec<HaloAsked>>,
        stopped: Mutex<Vec<HaloEnd>>,
        joined: AtomicBool,
    }

    impl Ran {
        fn joined_by(&self) -> Vec<String> {
            let started = std::mem::take(&mut *self.started.lock().unwrap());
            started.into_iter().map(|asked| asked.join).collect()
        }
    }

    impl Halos for Ran {
        fn start(&self, asked: HaloAsked, _: Vouch, _: mpsc::UnboundedSender<HaloTold>) {
            self.started.lock().unwrap().push(asked);
        }

        fn joined(&self, _: &str, _: u64) -> bool {
            self.joined.load(Ordering::Relaxed)
        }

        fn stop(&self, _: &HaloAsked, end: HaloEnd) {
            self.stopped.lock().unwrap().push(end);
        }

        fn leave(&self, _: &HaloAsked, _: &mpsc::UnboundedSender<HaloTold>) {}

        fn serving(&self, _: &str, _: u64) -> Option<HaloServing> {
            None
        }

        fn log(&self) -> Result<std::sync::Arc<dyn crate::contract::HaloLog>, Phrase> {
            Err(Phrase::as_is("no log here"))
        }
    }

    fn home() -> (String, u64) {
        ("halo-net".to_owned(), 7)
    }

    fn beside(
        seeded: Option<NodeRun>,
        cx: &mut TestAppContext,
    ) -> (&'static Ran, Entity<LocalNodes>, Entity<Halo>) {
        ASKED.with(|asked| asked.borrow_mut().clear());
        let ran: &'static Ran = Box::leak(Box::default());
        let nodes = cx.update(|cx| {
            let prefs = cx.new(|_| super::super::Slice::new(super::super::Prefs::load()));
            let nodes = cx.new(|cx| LocalNodes::new(prefs, cx));
            LocalNodes::keep(nodes.clone(), cx);
            nodes
        });
        if let Some(run) = seeded {
            runs(&nodes, run, cx);
        }
        let (halo, _) = listed(cx);
        reaches_home(&halo, ran, cx);
        (ran, nodes, halo)
    }

    fn reaches_home(halo: &Entity<Halo>, ran: &'static Ran, cx: &mut TestAppContext) {
        halo.update(cx, |halo, cx| {
            halo.halos = Some(ran);
            halo.state = HaloState::default();
            halo.session.update(cx, |session, cx| {
                let on_it = SessionState {
                    connected: true,
                    connected_rpc: "https://home.example".to_owned(),
                    network: home().0,
                    founded: home().1,
                    chain: crate::runtime::chain_named(&home().0, &GENESIS),
                    ..session.get().clone()
                };
                session.seed(on_it, cx);
            });
        });
        cx.run_until_parked();
    }

    fn runs(nodes: &Entity<LocalNodes>, run: NodeRun, cx: &mut TestAppContext) {
        nodes.update(cx, |nodes, cx| nodes.seed("/node".into(), home(), run, cx));
        cx.run_until_parked();
    }

    fn up() -> NodeRun {
        NodeRun::Running {
            address: NODE.to_owned(),
            refused: None,
        }
    }

    fn node_says(said: HaloOfNode, cx: &mut TestAppContext) {
        let (address, answer) = ASKED.with(|asked| asked.borrow_mut().remove(0));
        assert_eq!(address, NODE);
        answer.send(said).expect("the halo waits for its node");
        cx.run_until_parked();
    }

    fn named() -> HaloOfNode {
        Ok(Listing::Listed(Some(vec![0x0c, 0x6f])))
    }

    fn unlisted(why: &str, runs_none: bool) -> HaloOfNode {
        Ok(Listing::Unlisted {
            why: why.to_owned(),
            runs_none,
        })
    }

    fn stands(halo: &Entity<Halo>, cx: &TestAppContext) -> Option<NodeHalo> {
        halo.read_with(cx, |halo, _| halo.get().by_node.clone())
    }

    #[gpui_kit::test]
    fn the_halo_this_computers_own_node_runs_is_shown_and_ruled_in_place_of_a_second_one(
        cx: &mut TestAppContext,
    ) {
        let (ran, nodes, halo) = beside(Some(NodeRun::Starting), cx);
        assert_eq!(stands(&halo, cx), Some(NodeHalo::Down));
        runs(&nodes, up(), cx);
        assert_eq!(stands(&halo, cx), Some(NodeHalo::Asked));
        answers([Ok(attached(true))]);
        node_says(named(), cx);
        assert_eq!(stands(&halo, cx), Some(NodeHalo::Runs));
        let key = halo.read_with(cx, |halo, _| halo.get().key.clone());
        assert_eq!(key.as_deref(), Some("0c6f"));
        assert_eq!(ruled(&halo, cx), Some(Ok(attached(true))));
        runs(&nodes, NodeRun::Stopped, cx);
        assert_eq!(stands(&halo, cx), Some(NodeHalo::Down));
        assert_eq!(ruled(&halo, cx), None);
        assert!(ran.joined_by().is_empty(), "the app ran one beside it");
        let asked = ASKED.with(|asked| asked.borrow().len());
        runs(&nodes, up(), cx);
        let again = ASKED.with(|asked| asked.borrow().len());
        assert_eq!((asked, again), (0, 1), "a node back up is asked anew");
    }

    #[gpui_kit::test]
    fn the_app_runs_its_own_where_no_node_is_here_and_beside_a_node_that_runs_none(
        cx: &mut TestAppContext,
    ) {
        let by_address = ["https://home.example".to_owned()];
        let (ran, _, halo) = beside(None, cx);
        assert_eq!(ran.joined_by(), by_address);
        assert_eq!(stands(&halo, cx), None);
        let (ran, _, halo) = beside(Some(up()), cx);
        assert!(ran.joined_by().is_empty(), "before the node said");
        node_says(unlisted("own_halo = false", true), cx);
        assert_eq!(ran.joined_by(), by_address);
        assert_eq!(stands(&halo, cx), None);
        halo.read_with(cx, |halo, _| assert_eq!(halo.get().run, Run::Starting));
    }

    #[gpui_kit::test]
    fn a_halo_of_the_apps_that_joined_already_runs_on_beside_a_node_until_it_is_switched_off(
        cx: &mut TestAppContext,
    ) {
        let off = crate::backend::NetworkRecord {
            network: home().0,
            genesis: Some(GENESIS),
            halo_off: true,
            ..Default::default()
        };
        let (ran, nodes, halo) = beside(Some(NodeRun::Stopped), cx);
        assert_eq!(stands(&halo, cx), Some(NodeHalo::Down));
        ran.joined.store(true, Ordering::Relaxed);
        runs(&nodes, up(), cx);
        assert_eq!(stands(&halo, cx), None);
        assert_eq!(ran.joined_by().len(), 1);
        assert!(ASKED.with(|asked| asked.borrow().is_empty()));
        halo.update(cx, |halo, cx| {
            halo.known.update(cx, |known, cx| {
                let known_off = super::super::KnownState {
                    networks: vec![off],
                    ..known.get().clone()
                };
                known.seed(known_off, cx);
            });
        });
        cx.run_until_parked();
        assert_eq!(*ran.stopped.lock().unwrap(), [HaloEnd::Asked]);
        halo.update(cx, |halo, cx| {
            halo.heard(HaloTold::Ended(HaloEnd::Asked), cx)
        });
        assert_eq!(stands(&halo, cx), Some(NodeHalo::Asked));
        assert!(ran.joined_by().is_empty());
    }

    /// Two networks the app holds, the one behind being home, and this computer's halos as it runs them.
    struct Two {
        ran: &'static Ran,
        front: Shared,
        behind: Net,
    }

    fn two_networks(node: Option<NodeRun>, cx: &mut TestAppContext) -> Two {
        let ran: &'static Ran = Box::leak(Box::default());
        let (front, behind) = cx.update(|cx| {
            let front = Shared::for_test(Default::default(), Default::default(), cx);
            let behind = Net::new(&front.common, Network::new(), cx);
            (front, behind)
        });
        if let Some(run) = node {
            runs(&front.common.local_nodes, run, cx);
        }
        behind.account.update(cx, |account, cx| {
            let me = super::super::AccountState {
                account: Some(Some((7, "eddy".to_owned()))),
                ..Default::default()
            };
            account.seed_network("http://127.0.0.1:1", "halo-net", "ed25519:7");
            account.seed(me, None, None, cx);
        });
        behind.halo.update(cx, |halo, _| halo.ways = played());
        reaches_home(&behind.halo, ran, cx);
        Two { ran, front, behind }
    }

    fn leaves_home() -> Chain {
        Chain {
            name: home().0,
            founded: home().1,
            genesis: None,
        }
    }

    fn plan(chain: OnChain, node: Option<Workspace>, places: Vec<Place>) -> Plan {
        Plan {
            network: leaves_home(),
            chain,
            account: AccountKeys::Unneeded,
            node,
            places,
            untold: Untold::default(),
        }
    }

    fn confirmed(teardown: &Entity<Teardown>, plan: Plan, cx: &mut TestAppContext) {
        let mut walk = Walk::new(plan);
        walk.confirm();
        teardown.update(cx, |teardown, cx| teardown.seed(leaves_home(), walk, cx));
        cx.run_until_parked();
    }

    fn walks(teardown: &Entity<Teardown>, edit: impl FnOnce(&mut Walk), cx: &mut TestAppContext) {
        teardown.update(cx, |teardown, cx| {
            let mut walk = teardown.get().walk().expect("a walk").clone();
            edit(&mut walk);
            teardown.seed(leaves_home(), walk, cx);
        });
        cx.run_until_parked();
    }

    fn starts(walk: &mut Walk, at: usize) {
        assert!(walk.started(at).is_some(), "{at} is not next: {walk:?}");
    }

    fn no_halo_takes_the_place_of_a_node_taken_off_from(
        window: impl FnOnce(&Two) -> Entity<Teardown>,
        cx: &mut TestAppContext,
    ) {
        let two = two_networks(Some(NodeRun::Stopped), cx);
        let teardown = window(&two);
        let node = Workspace {
            path: "/node".into(),
            bytes: 1,
            stays: false,
        };
        let plan = plan(OnChain::Unstarted, Some(node), Vec::new());
        confirmed(&teardown, plan, cx);
        walks(&teardown, |walk| starts(walk, 0), cx);
        (two.front.common.local_nodes).update(cx, |nodes, cx| nodes.unseed("/node".as_ref(), cx));
        cx.run_until_parked();
        assert!(two.ran.joined_by().is_empty(), "listed again as it leaves");
        teardown.update(cx, Teardown::close);
        cx.run_until_parked();
        let started = two.ran.joined_by().len();
        assert_eq!(started, 1, "a network that stayed after all");
    }

    #[gpui_kit::test]
    fn a_node_taken_off_from_its_networks_window_leaves_no_halo_of_the_apps_in_its_place(
        cx: &mut TestAppContext,
    ) {
        no_halo_takes_the_place_of_a_node_taken_off_from(|two| two.behind.teardown.clone(), cx);
    }

    #[gpui_kit::test]
    fn a_node_taken_off_from_another_networks_window_leaves_no_halo_of_the_apps_in_its_place(
        cx: &mut TestAppContext,
    ) {
        no_halo_takes_the_place_of_a_node_taken_off_from(|two| two.front.net.teardown.clone(), cx);
    }

    #[gpui_kit::test]
    fn a_halo_of_the_apps_answers_as_its_network_is_left_and_does_not_start_again_once_deleted(
        cx: &mut TestAppContext,
    ) {
        let two = two_networks(None, cx);
        assert_eq!(two.ran.joined_by().len(), 1);
        let counted = OnChain::Read(Standing {
            counted: Counted::In,
            links: Ok(Vec::new()),
        });
        let its_workspace = Place {
            what: What::Halo("/halos/halo-net-7".into()),
            present: true,
            bytes: 1,
        };
        let teardown = two.front.net.teardown.clone();
        confirmed(&teardown, plan(counted, None, vec![its_workspace]), cx);
        walks(&teardown, |walk| starts(walk, 0), cx);
        let stopped = two.ran.stopped.lock().unwrap().clone();
        assert!(stopped.is_empty(), "the network is asked by its key");
        let left = |walk: &mut Walk| {
            walk.took(0, Ended::Done);
            starts(walk, 1);
        };
        walks(&teardown, left, cx);
        for end in [HaloEnd::Asked, HaloEnd::EndpointLost] {
            let told = HaloTold::Ended(end);
            (two.behind.halo).update(cx, |halo, cx| halo.heard(told, cx));
            cx.run_until_parked();
            assert!(two.ran.joined_by().is_empty(), "listed again as it leaves");
        }
    }

    #[gpui_kit::test]
    fn a_node_that_does_not_say_which_halo_it_runs_says_why_and_is_asked_again_by_a_press(
        cx: &mut TestAppContext,
    ) {
        let (ran, _, halo) = beside(Some(up()), cx);
        node_says(Err(Phrase::as_is("connection refused")), cx);
        let why = NodeHalo::Unsaid(Phrase::as_is("connection refused"));
        assert_eq!(stands(&halo, cx), Some(why));
        halo.update(cx, Halo::ask_node_again);
        assert_eq!(stands(&halo, cx), Some(NodeHalo::Asked));
        answers([Ok(attached(false))]);
        cx.run_until_parked();
        node_says(named(), cx);
        assert_eq!(stands(&halo, cx), Some(NodeHalo::Runs));
        assert!(ran.joined_by().is_empty());
    }

    #[gpui_kit::test]
    fn a_halo_of_the_nodes_that_is_not_listed_or_not_named_is_still_the_one_that_runs_here(
        cx: &mut TestAppContext,
    ) {
        let (ran, _, halo) = beside(Some(up()), cx);
        node_says(unlisted("another process holds it", false), cx);
        let why = NodeHalo::Unlisted("another process holds it".to_owned());
        assert_eq!(stands(&halo, cx), Some(why));
        halo.update(cx, Halo::ask_node_again);
        node_says(Ok(Listing::Listed(None)), cx);
        assert_eq!(stands(&halo, cx), Some(NodeHalo::Runs));
        halo.read_with(cx, |halo, _| {
            assert_eq!((&halo.get().key, &halo.get().ruled), (&None, &None));
        });
        assert!(ran.joined_by().is_empty(), "the app ran one beside it");
    }

    fn listed_with(ruled: Ruled) -> HaloState {
        HaloState {
            by_node: None,
            run: Run::Listed,
            away: false,
            key: Some("0c6f".to_owned()),
            ruled: Some(Ok(ruled)),
            sending: false,
            refused: None,
        }
    }

    fn serving() -> HaloTold {
        HaloTold::Serving(HaloServing {
            key: "0c6f".to_owned(),
            http: "http://127.0.0.1:4000".to_owned(),
        })
    }

    #[test]
    fn a_lost_endpoint_relaunches_and_every_other_end_stops_or_turns_off() {
        let mut state = HaloState::default();
        state.started();
        let listen = Next::Listen("http://127.0.0.1:4000".to_owned());
        assert_eq!(state.told(serving()), listen);
        assert_eq!(state.run, Run::Starting);
        assert_eq!(state.key.as_deref(), Some("0c6f"));
        assert_eq!(state.listed(), Next::Read);
        assert_eq!(state.run, Run::Listed);
        assert_eq!(state.listed(), Next::Nothing);
        assert_eq!(
            state.told(HaloTold::Ended(HaloEnd::EndpointLost)),
            Next::Relaunch
        );
        assert_eq!(state.run, Run::Starting);
        let failed = HaloStop::Failed("no owner".to_owned());
        let told = HaloTold::Ended(HaloEnd::Stopped(failed.clone()));
        assert_eq!(state.told(told), Next::Nothing);
        assert_eq!(state.run, Run::Stopped(failed));
        assert_eq!(state.listed(), Next::Nothing);
        let asked = HaloTold::Ended(HaloEnd::Asked);
        assert_eq!(state.told(asked), Next::Consider);
        assert_eq!(state.run, Run::Off);
    }

    #[test]
    fn a_halo_away_from_its_network_runs_on_until_it_reaches_it_or_ends() {
        let mut state = HaloState::default();
        state.started();
        state.told(serving());
        let away = HaloTold::Reaches(false);
        assert_eq!(state.told(away.clone()), Next::Nothing);
        assert_eq!((&state.run, state.away), (&Run::Starting, true));
        assert_eq!(state.told(HaloTold::Reaches(true)), Next::Nothing);
        assert_eq!(state.listed(), Next::Read);
        assert_eq!((&state.run, state.away), (&Run::Listed, false));
        assert_eq!(state.told(away.clone()), Next::Nothing);
        assert_eq!((&state.run, state.away), (&Run::Listed, true));
        for end in [
            HaloEnd::Asked,
            HaloEnd::EndpointLost,
            HaloEnd::Stopped(HaloStop::Ended),
        ] {
            state.told(away.clone());
            state.told(HaloTold::Ended(end));
            assert!(!state.away, "a halo that ended is away from nothing");
        }
    }

    #[test]
    fn a_halo_that_never_lists_is_stopped_and_then_says_why() {
        let mut state = HaloState::default();
        state.started();
        let listen = Next::Listen("http://127.0.0.1:4000".to_owned());
        assert_eq!(state.told(serving()), listen);
        let unlisted = HaloStop::Unlisted("503: not listed".to_owned());
        let stop = Next::Stop(unlisted.clone());
        assert_eq!(state.unlisted("503: not listed".to_owned()), stop);
        assert_eq!(state.run, Run::Starting);
        let ended = HaloTold::Ended(HaloEnd::Stopped(unlisted.clone()));
        assert_eq!(state.told(ended), Next::Nothing);
        assert_eq!(state.run, Run::Stopped(unlisted));
        state.run = Run::Listed;
        assert_eq!(state.unlisted("late".to_owned()), Next::Nothing);
    }

    #[test]
    fn it_starts_only_switched_on_from_off() {
        let mut state = HaloState::default();
        assert!(state.starts(true));
        assert!(!state.starts(false));
        state.run = Run::Stopped(HaloStop::Ended);
        assert!(!state.starts(true));
        state.run = Run::Listed;
        assert!(!state.starts(true));
    }

    #[test]
    fn a_node_is_claimed_only_when_its_register_asks_this_account() {
        assert_eq!(
            claim_of(&json!({"owner": 21, "asks": null}), 21),
            Claim::Owned
        );
        assert_eq!(
            claim_of(&json!({"owner": null, "asks": 21}), 21),
            Claim::Asked
        );
        assert_eq!(
            claim_of(&json!({"owner": 148, "asks": 21}), 21),
            Claim::Asked
        );
        assert_eq!(
            claim_of(&json!({"owner": 148, "asks": null}), 21),
            Claim::Other
        );
    }

    #[test]
    fn each_program_with_a_grants_row_is_a_row_marked_by_who_placed_its_slot() {
        let hosting = json!({"chain_places": true, "allowed": ["process", "shell"]});
        let placements = [
            json!({"id": 4, "program": "compute", "by": 21}),
            json!({"id": 9, "program": "model", "by": 17}),
        ];
        let row =
            |program| json!({"program": program, "grants": {"grants": ["submit"], "targets": []}});
        let granted = [row("compute"), row("model"), row("rank")];
        let ruled = ruled_from(&hosting, &placements, &granted, 21);
        assert!(ruled.attached);
        assert!(ruled.shell());
        let slot = |id, by_owner| Some(Slot { id, by_owner });
        let rows: Vec<(&str, Option<Slot>)> = (ruled.programs.iter())
            .map(|it| (it.program.as_str(), it.slot))
            .collect();
        assert_eq!(
            rows,
            vec![
                ("compute", slot(4, true)),
                ("model", slot(9, false)),
                ("rank", None)
            ]
        );
    }

    #[test]
    fn a_node_that_got_no_account_says_why_and_one_that_writes_says_nothing() {
        let why = "this key only reads as account 15";
        let without = json!({"account": null, "why": why});
        assert_eq!(no_account(&without).as_deref(), Some(why));
        assert_eq!(no_account(&json!({"account": 40, "why": null})), None);
        assert_eq!(no_account(&Value::Null), None);
    }

    #[test]
    fn each_switch_sends_the_owners_op_over_what_the_chain_last_answered() {
        let ruled = Ruled {
            attached: false,
            allowed: vec!["process".to_owned(), "shell".to_owned()],
            programs: vec![Hosted {
                program: "compute".to_owned(),
                slot: Some(Slot {
                    id: 4,
                    by_owner: true,
                }),
            }],
            no_account: None,
        };
        let state = listed_with(ruled);
        let attach = state.op_of(&Switch::Attach(true));
        assert_eq!(
            attach,
            Some(json!({"attach": {"node": "0c6f", "attached": true}}))
        );
        let shell = state.op_of(&Switch::Shell(false));
        assert_eq!(
            shell,
            Some(json!({"allow": {"node": "0c6f", "grants": ["process"]}}))
        );
        let place = state.op_of(&Switch::Program("rank".to_owned(), true));
        let placed = json!({"place_on": {"node": "0c6f", "program": "rank", "folder": null}});
        assert_eq!(place, Some(placed));
        let unplace = state.op_of(&Switch::Program("compute".to_owned(), false));
        assert_eq!(unplace, Some(json!({"unplace": {"id": 4}})));
        assert_eq!(
            state.op_of(&Switch::Program("rank".to_owned(), false)),
            None
        );
        assert_eq!(HaloState::default().op_of(&Switch::Attach(true)), None);
    }

    #[test]
    fn a_node_that_did_not_answer_leaves_its_words_to_the_log() {
        let cut = Unanswered::Unreached(Phrase::as_is("tcp connect error"));
        assert_eq!(Refused::from(cut), Refused::Unreached);
        let refusal = Unanswered::Refused(abi::Refusal::new("not_owner", "not the owner"));
        let said = Refused::Said(refusal.clone().said());
        assert_eq!(Refused::from(refusal), said);
    }

    #[test]
    fn a_refused_switch_keeps_what_the_chain_last_answered_and_says_why() {
        let ruled = Ruled {
            attached: true,
            ..Ruled::default()
        };
        let mut state = listed_with(ruled.clone());
        state.sending = true;
        let not_the_owner = Refused::Said(Phrase::as_is("not the owner"));
        let refused = state.switched(Err(not_the_owner.clone()));
        assert_eq!(refused, Next::Nothing);
        assert!(!state.sending);
        assert_eq!(state.ruled, Some(Ok(ruled)));
        assert_eq!(state.refused, Some(not_the_owner));
        state.sending = true;
        assert_eq!(state.switched(Ok(())), Next::Read);
        assert!(state.sending, "until what it changed is read");
        state.read(Ok(Ruled::default()), false);
        assert!(!state.sending);
        assert_eq!(state.ruled, Some(Ok(Ruled::default())));
        assert_eq!(state.refused, None);
    }
}
