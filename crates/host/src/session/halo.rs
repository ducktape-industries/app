//! This computer's halo on one network: the one its own node runs in itself, else the run the shell keeps for the app, as
//! its steps tell it; and whether its network has it as this person's, for whom the app says yes as it asks: a halo asks
//! its owner on chain, and only the app knows that this one is the halo it started for them. What may run here and what
//! its owner allows is the network's own page to say and to change (README, "Whose halo runs here").

use ducktape_locale::Phrase;
use noded_client::programs::Unanswered;

use futures::StreamExt as _;
use futures::channel::mpsc;
use gpui_kit::{Context, Entity, Subscription, Task};
use noded_client::Listing;
use noded_client::hex::{hex_decode, hex_encode};
use serde_json::{Value, json};
use view_wire::methods::HaloDoor;

use super::{Account, Endings, Known, LocalNodes, NodeHere, Session, Standing, spawn_on_runtime};
use crate::backend::programs::Seat;
use crate::backend::{NetworkPlace, NetworkSeat, RpcClient, address_client};
use crate::contract::{HaloAsked, HaloEnd, HaloServing, HaloStop, HaloTold, Halos, LetsIn};

const HALO: &str = "halo";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Run {
    #[default]
    Off,
    /// Switched on where no account of its person's can own it yet: it starts by itself once one can.
    Waits(WaitsFor),
    Starting,
    Listed,
    Stopped(HaloStop),
}

/// What its person does before a halo that waits has an account to ask.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WaitsFor {
    /// No key is open here.
    SignIn,
    /// The key that is open holds no account on the network.
    Account,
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

/// Why the halo program did not say whose the halo is, or did not take the yes to it.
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
                tracing::warn!(target: "ducktape::app", reason = "halo_unreached", error = %why.english(), "no node answered for the halo program");
                Self::Unreached
            }
            said => Self::Said(said.said()),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HaloState {
    pub by_node: Option<NodeHalo>,
    pub run: Run,
    /// The halo that runs says it holds no link to its network.
    pub away: bool,
    pub key: Option<String>,
    /// Where the one that runs answers plain HTTP on this computer.
    pub address: Option<String>,
    /// Its network has it as this person's, or why that is not known.
    pub mine: Option<Result<(), Refused>>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Next {
    Nothing,
    Listen(String),
    Relaunch,
    Claim,
    Consider,
    Stop(HaloStop),
}

impl HaloState {
    pub fn told(&mut self, told: HaloTold) -> Next {
        match told {
            HaloTold::Serving(HaloServing { key, http }) => {
                self.run = Run::Starting;
                self.key = Some(key);
                self.address = Some(http.clone());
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
        self.address = None;
        match end {
            HaloEnd::Asked => {
                self.mine = None;
                self.run = Run::Off;
                Next::Consider
            }
            HaloEnd::EndpointLost => {
                self.run = Run::Starting;
                Next::Relaunch
            }
            HaloEnd::Stopped(stop) => {
                self.mine = None;
                let next = match stop {
                    HaloStop::TakenOut => {
                        self.key = None;
                        Next::Consider
                    }
                    _ => Next::Nothing,
                };
                self.run = Run::Stopped(stop);
                next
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
                Next::Claim
            }
            _ => Next::Nothing,
        }
    }

    pub fn of_the_node(&mut self, node: OfNode) -> Next {
        let stood = (self.by_node.as_ref(), &self.key, &self.address);
        if stood == (Some(&node.stands), &node.key, &node.address) {
            return Next::Nothing;
        }
        *self = Self {
            by_node: Some(node.stands),
            key: node.key,
            address: node.address,
            ..Self::default()
        };
        match self.is_listed() {
            true => Next::Claim,
            false => Next::Nothing,
        }
    }

    /// What a view of its network is told of it while it runs, whoever runs it.
    pub fn door(&self) -> Option<HaloDoor> {
        let address = self.address.clone()?;
        let key = self.key.as_ref();
        Some(HaloDoor {
            address: Some(address),
            halo: key.and_then(|key| hex_decode(key).ok()),
            ends_with_app: Some(self.by_node.is_none()),
        })
    }

    fn is_listed(&self) -> bool {
        let is_the_nodes = self.by_node == Some(NodeHalo::Runs) && self.key.is_some();
        self.run == Run::Listed || is_the_nodes
    }

    pub fn started(&mut self) {
        self.run = Run::Starting;
        self.mine = None;
    }

    pub fn starts(&self, on: bool) -> bool {
        on && matches!(self.run, Run::Off | Run::Waits(_))
    }
}

/// Whose halo of the network in hand runs on this computer: its own node's goes before one of the app's.
enum RunBy {
    /// Not known while this computer's nodes are being read.
    Unread,
    /// The app's, once its person switches it on.
    App,
    /// Its own node's.
    Node(OfNode),
}

/// The halo this computer's own node runs in itself: how it stands, and while it runs its key, which an older node does
/// not name, and where it answers.
pub struct OfNode {
    stands: NodeHalo,
    key: Option<String>,
    address: Option<String>,
}

impl From<NodeHalo> for RunBy {
    fn from(stands: NodeHalo) -> Self {
        Self::Node(OfNode {
            stands,
            key: None,
            address: None,
        })
    }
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
    claiming: Option<Task<()>>,
    /// No node answered the last claim: it claims again once the network is reached.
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

type Claimed = Result<(), Refused>;

/// How it asks its node: the halo program's writes, and that the halo be its person's; and this computer's own node: its
/// halo.
#[derive(Clone, Copy)]
struct Ways {
    writes: fn(&RpcClient, &str) -> crate::runtime::Writes,
    claim: fn(Result<Seat, Phrase>, String, u64) -> rt::Fut<'static, Claimed>,
    halo_of_node: fn(String) -> rt::Fut<'static, HaloOfNode>,
}

impl Default for Ways {
    fn default() -> Self {
        Self {
            writes: crate::runtime::writes,
            claim: |seat, key, me| Box::pin(async move { claimed(&seat?, &key, me).await }),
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
            claiming: None,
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
        self.pressed(cx);
    }

    pub fn start_again(&mut self, cx: &mut Context<Self>) {
        let Run::Stopped(_) = self.state.run else {
            return;
        };
        self.edit(|state| state.run = Run::Off, cx);
        self.pressed(cx);
    }

    pub fn ask_node_again(&mut self, cx: &mut Context<Self>) {
        self.node_asked = None;
        let is_unread = matches!(self.state.by_node, Some(NodeHalo::Unread(_)));
        match self.nodes.clone().filter(|_| is_unread) {
            Some(nodes) => nodes.update(cx, |nodes, cx| nodes.reread(cx)),
            None => self.consider(cx),
        }
    }

    fn consider(&mut self, cx: &mut Context<Self>) {
        self.follow(false, cx);
    }

    fn pressed(&mut self, cx: &mut Context<Self>) {
        self.follow(true, cx);
    }

    fn follow(&mut self, its_person_asks: bool, cx: &mut Context<Self>) {
        let Some(halos) = self.halos else {
            return;
        };
        self.claims_again_if_due(cx);
        let on = self.on(cx);
        match self.run_by(halos, on, cx) {
            RunBy::Unread => return,
            RunBy::Node(node) => return self.follow_node(node, cx),
            RunBy::App => {}
        }
        if self.state.by_node.is_some() {
            self.edit(|state| *state = HaloState::default(), cx);
        }
        if self.state.starts(on) {
            self.start_or_wait(its_person_asks, cx);
            return;
        }
        if on {
            return;
        }
        match &self.state.run {
            Run::Off => {}
            Run::Waits(_) | Run::Stopped(_) => {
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
                NodeHalo::Down.into()
            }
            NodeHere::Unread(Some(why)) => NodeHalo::Unread(why).into(),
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
                    at: address.clone(),
                    said: None,
                    _asking: spawn_on_runtime(cx, asking, Self::node_said),
                });
                None
            }
        };
        match said {
            None => NodeHalo::Asked.into(),
            Some(Ok(Listing::Listed(key))) => RunBy::Node(OfNode {
                stands: NodeHalo::Runs,
                key: key.map(|key| hex_encode(&key)),
                address: Some(address),
            }),
            Some(Ok(Listing::Unlisted {
                runs_none: true, ..
            })) => RunBy::App,
            Some(Ok(Listing::Unlisted { why, .. })) => NodeHalo::Unlisted(why).into(),
            Some(Err(why)) => NodeHalo::Unsaid(why).into(),
        }
    }

    fn node_said(&mut self, said: HaloOfNode, cx: &mut Context<Self>) {
        if let Some(node) = &mut self.node_asked {
            node.said = Some(said);
        }
        self.consider(cx);
    }

    fn follow_node(&mut self, node: OfNode, cx: &mut Context<Self>) {
        let mut next = Next::Nothing;
        self.edit(|state| next = state.of_the_node(node), cx);
        self.go(next, cx);
    }

    fn start_or_wait(&mut self, its_person_asks: bool, cx: &mut Context<Self>) {
        if let Some(asked) = self.asked_now(its_person_asks, cx) {
            return self.start(asked, cx);
        }
        let run = match self.account.read(cx).get().standing() {
            Standing::SignedOut => Run::Waits(WaitsFor::SignIn),
            Standing::NoAccount => Run::Waits(WaitsFor::Account),
            Standing::Checking | Standing::Account(..) | Standing::ReadsOnly => Run::Off,
        };
        self.edit(|state| state.run = run, cx);
    }

    fn start(&mut self, asked: HaloAsked, cx: &mut Context<Self>) {
        let Some(halos) = self.halos else {
            return;
        };
        let account = self.account.read(cx);
        let lets_in = let_in_by(account.client(), account.seat(), asked.owner);
        halos.start(asked.clone(), lets_in, self.told.clone());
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
            Next::Relaunch => self.start_or_wait(false, cx),
            Next::Claim => self.claim(cx),
            Next::Consider => self.consider(cx),
            Next::Stop(stop) => {
                if let (Some(halos), Some(asked)) = (self.halos, &self.asked) {
                    halos.stop(asked, HaloEnd::Stopped(stop));
                }
            }
        }
    }

    /// Has the halo be its person's, now and at the next write of the halo program: one that asked an earlier account
    /// asks this one by a write of its own.
    pub fn claim(&mut self, cx: &mut Context<Self>) {
        self.hear_writes(cx);
        let Some((seat, key, me)) = self.seated(cx) else {
            return;
        };
        let job = (self.ways.claim)(seat, key, me);
        self.claiming = Some(spawn_on_runtime(cx, job, Self::landed));
    }

    fn hear_writes(&mut self, cx: &mut Context<Self>) {
        let client = self.account.read(cx).client();
        if self.hears_from(client.endpoint()) {
            return;
        }
        let mut writes = (self.ways.writes)(&client, HALO);
        let heard = cx.spawn(async move |this, cx| {
            while writes.next().await.is_some() {
                if this.update(cx, Self::claim).is_err() {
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

    fn claims_again_if_due(&mut self, cx: &mut Context<Self>) {
        let listed = self.state.is_listed();
        let node_moved =
            self.hears.is_some() && !self.hears_from(self.account.read(cx).client().endpoint());
        let never_claimed = self.state.mine.is_none() & self.claiming.is_none();
        if listed & (node_moved | never_claimed) {
            self.claim(cx);
        }
    }

    fn landed(&mut self, mine: Claimed, cx: &mut Context<Self>) {
        self.claiming = None;
        if !self.state.is_listed() {
            return;
        }
        let unreached = matches!(mine, Err(Refused::Unreached));
        self.again = unreached.then(|| self.claims_when_reached(cx));
        self.edit(|state| state.mine = Some(mine), cx);
    }

    fn claims_when_reached(&self, cx: &mut Context<Self>) -> Task<()> {
        let reached = self.session.read(cx).network().when_reached();
        cx.spawn(async move |this, cx| {
            if reached.await {
                let _ = this.update(cx, Self::claim);
            }
        })
    }

    /// What a halo of the app's is started with; none while nothing says whose it is or how it joins, and none for a
    /// network being taken off this computer, which would list it again.
    fn asked_now(&self, its_person_asks: bool, cx: &Context<Self>) -> Option<HaloAsked> {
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
            its_person_asks,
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
const KEYS_GONE: &str = "this device's keys are gone";

/// Each waits until the device's keys are open.
#[cfg(feature = "reach")]
fn let_in_by(client: RpcClient, seat: &NetworkSeat, owner: u64) -> LetsIn {
    use crate::backend::{by_link, reach};
    let (vouching, holding) = (seat.clone(), seat.clone());
    LetsIn {
        vouch: std::sync::Arc::new(move |node, halo| {
            let seat = vouching.clone();
            Box::pin(async move {
                let signer = seat.signer_once_seated().await.ok_or(KEYS_GONE)?;
                let vouched = reach::vouched_for(&signer, &node, &halo);
                (vouched.await).map_err(|refused| refused.0.english().to_string())
            })
        }),
        holds: std::sync::Arc::new(move |halo| {
            let (client, seat) = (client.clone(), holding.clone());
            Box::pin(rt::task::entered(async move {
                seat.signer_once_seated().await.ok_or(KEYS_GONE)?;
                let held = by_link::holds_a_halo(&client, &seat, owner, halo);
                (held.await).map_err(|refused| refused.english().to_string())
            }))
        }),
    }
}

#[cfg(not(feature = "reach"))]
fn let_in_by(_: RpcClient, _: &NetworkSeat, _: u64) -> LetsIn {
    let none = || "this build lets no halo in".to_owned();
    LetsIn {
        vouch: std::sync::Arc::new(move |_, _| Box::pin(std::future::ready(Err(none())))),
        holds: std::sync::Arc::new(move |_| Box::pin(std::future::ready(Err(none())))),
    }
}

async fn asked(seat: &Seat, query: Value) -> Result<Value, Refused> {
    Ok(seat.node().host.ask(HALO, query).await?)
}

async fn sent(seat: &Seat, op: Value) -> Result<(), Refused> {
    seat.node().host.send(HALO, op).await?;
    Ok(())
}

async fn claimed(seat: &Seat, key: &str, me: u64) -> Claimed {
    let listed = asked(seat, json!({"node": {"key": key}})).await?;
    let why = match claim_of(&listed["node"], me) {
        Claim::Owned => return Ok(()),
        Claim::Asked => return sent(seat, json!({"claim": {"node": key}})).await,
        Claim::Other => phrase!(another_account_has_it),
        Claim::Unlisted => phrase!(it_is_not_listed_now),
    };
    Err(Refused::Said(why))
}

#[derive(Debug, PartialEq, Eq)]
enum Claim {
    Owned,
    Asked,
    Other,
    Unlisted,
}

fn claim_of(node: &Value, me: u64) -> Claim {
    if node.is_null() {
        return Claim::Unlisted;
    }
    if node["owner"].as_u64() == Some(me) {
        return Claim::Owned;
    }
    match node["asks"].as_u64() == Some(me) {
        true => Claim::Asked,
        false => Claim::Other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::KeySeat;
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
        static CLAIMED: RefCell<VecDeque<Claimed>> =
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
            claim: |_, _, _| {
                let claimed = CLAIMED.with(|claimed| claimed.borrow_mut().pop_front());
                let claimed = claimed.expect("a claim nothing asked for");
                Box::pin(std::future::ready(claimed))
            },
            halo_of_node: |address| {
                let (answer, said) = oneshot::channel();
                ASKED.with(|asked| asked.borrow_mut().push((address, answer)));
                Box::pin(async move { said.await.expect("the node was never heard") })
            },
        }
    }

    fn answers(claimed: impl IntoIterator<Item = Claimed>) {
        CLAIMED.with(|kept| kept.borrow_mut().extend(claimed));
    }

    fn written(feed: usize) {
        WRITES.with(|kept| kept.borrow()[feed].try_send(()).expect("it hears the node"));
    }

    fn somebody_elses() -> Claimed {
        Err(Refused::Said(Phrase::as_is("Another account has it.")))
    }

    fn listed(cx: &mut TestAppContext) -> (Entity<Halo>, Entity<Account>) {
        WRITES.with(|kept| kept.borrow_mut().clear());
        CLAIMED.with(|kept| kept.borrow_mut().clear());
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

    fn mine(halo: &Entity<Halo>, cx: &TestAppContext) -> Option<Claimed> {
        halo.read_with(cx, |halo, _| halo.get().mine.clone())
    }

    #[gpui_kit::test]
    fn a_halo_that_asks_later_is_claimed_at_the_write_by_which_it_asks(cx: &mut TestAppContext) {
        let (halo, _) = listed(cx);
        answers([somebody_elses()]);
        halo.update(cx, Halo::claim);
        cx.run_until_parked();
        assert_eq!(mine(&halo, cx), Some(somebody_elses()));
        answers([Ok(())]);
        written(0);
        cx.run_until_parked();
        assert_eq!(mine(&halo, cx), Some(Ok(())));
    }

    #[gpui_kit::test]
    fn what_a_claim_came_to_is_kept_only_while_the_halo_is_listed(cx: &mut TestAppContext) {
        let ends = [HaloEnd::Stopped(HaloStop::TakenOut), HaloEnd::Asked];
        for end in ends {
            let (halo, _) = listed(cx);
            answers([somebody_elses()]);
            halo.update(cx, Halo::claim);
            assert!(CLAIMED.with(|claimed| claimed.borrow().is_empty()));
            halo.update(cx, |halo, cx| halo.heard(HaloTold::Ended(end.clone()), cx));
            cx.run_until_parked();
            assert_eq!(mine(&halo, cx), None, "{end:?}");
        }
    }

    #[gpui_kit::test]
    fn a_claim_no_node_answered_goes_by_itself_once_the_network_is_reached(
        cx: &mut TestAppContext,
    ) {
        let (halo, _) = listed(cx);
        let network = halo.read_with(cx, |halo, cx| halo.session.read(cx).network().clone());
        answers([Err(Refused::Unreached)]);
        halo.update(cx, Halo::claim);
        cx.run_until_parked();
        assert_eq!(mine(&halo, cx), Some(Err(Refused::Unreached)));
        answers([Err(Refused::Unreached)]);
        network.head_reached(7);
        cx.run_until_parked();
        answers([Ok(())]);
        network.head_reached(8);
        cx.run_until_parked();
        assert_eq!(mine(&halo, cx), Some(Ok(())));
        network.head_reached(9);
        cx.run_until_parked();
    }

    #[gpui_kit::test]
    fn a_halo_is_claimed_again_of_the_node_the_app_moved_to(cx: &mut TestAppContext) {
        let (halo, account) = listed(cx);
        answers([Ok(())]);
        halo.update(cx, Halo::claim);
        cx.run_until_parked();
        answers([somebody_elses()]);
        account.update(cx, |account, _| {
            account.seed_network("http://127.0.0.1:2", "halo-net", "ed25519:7")
        });
        halo.update(cx, Halo::claims_again_if_due);
        cx.run_until_parked();
        assert_eq!(mine(&halo, cx), Some(somebody_elses()));
        answers([Ok(())]);
        written(1);
        cx.run_until_parked();
        assert_eq!(mine(&halo, cx), Some(Ok(())), "it hears that node");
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
        fn starts(&self) -> Vec<HaloAsked> {
            std::mem::take(&mut *self.started.lock().unwrap())
        }

        fn joined_by(&self) -> Vec<String> {
            self.starts().into_iter().map(|asked| asked.join).collect()
        }

        fn pressed_for(&self) -> Vec<bool> {
            let started = self.starts().into_iter();
            started.map(|asked| asked.its_person_asks).collect()
        }
    }

    impl Halos for Ran {
        fn start(&self, asked: HaloAsked, _: LetsIn, _: mpsc::UnboundedSender<HaloTold>) {
            self.started.lock().unwrap().push(asked);
        }

        fn joined(&self, _: &str, _: u64) -> bool {
            self.joined.load(Ordering::Relaxed)
        }

        fn stop(&self, _: &HaloAsked, end: HaloEnd) {
            self.stopped.lock().unwrap().push(end);
        }

        fn leave(&self, _: &HaloAsked, _: &mpsc::UnboundedSender<HaloTold>) {}

        fn log(&self) -> Result<std::sync::Arc<dyn crate::contract::HaloLog>, Phrase> {
            Err(Phrase::as_is("no log here"))
        }
    }

    fn home() -> (String, u64) {
        ("halo-net".to_owned(), 7)
    }

    /// This device has been on the network, so what its person switches there is kept.
    fn knows_home() {
        let node = crate::backend::RecentEndpoint {
            url: "https://home.example".to_owned(),
            network: home().0,
            founded: home().1,
            genesis: Some(GENESIS),
            signed_in: true,
        };
        crate::backend::note_endpoint(node, None);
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

    fn door(halo: &Entity<Halo>, cx: &TestAppContext) -> Option<HaloDoor> {
        halo.read_with(cx, |halo, _| halo.get().door())
    }

    fn door_at(address: &str) -> HaloDoor {
        HaloDoor {
            address: Some(address.to_owned()),
            halo: Some(vec![0x0c, 0x6f]),
            ends_with_app: Some(false),
        }
    }

    fn stands(halo: &Entity<Halo>, cx: &TestAppContext) -> Option<NodeHalo> {
        halo.read_with(cx, |halo, _| halo.get().by_node.clone())
    }

    #[gpui_kit::test]
    fn the_halo_this_computers_own_node_runs_is_shown_and_claimed_in_place_of_a_second_one(
        cx: &mut TestAppContext,
    ) {
        let (ran, nodes, halo) = beside(Some(NodeRun::Starting), cx);
        assert_eq!(stands(&halo, cx), Some(NodeHalo::Down));
        runs(&nodes, up(), cx);
        assert_eq!(stands(&halo, cx), Some(NodeHalo::Asked));
        answers([Ok(())]);
        node_says(named(), cx);
        assert_eq!(stands(&halo, cx), Some(NodeHalo::Runs));
        let key = halo.read_with(cx, |halo, _| halo.get().key.clone());
        assert_eq!(key.as_deref(), Some("0c6f"));
        assert_eq!(mine(&halo, cx), Some(Ok(())));
        assert_eq!(door(&halo, cx), Some(door_at(NODE)));
        runs(&nodes, NodeRun::Stopped, cx);
        assert_eq!(stands(&halo, cx), Some(NodeHalo::Down));
        assert_eq!(door(&halo, cx), None);
        assert_eq!(mine(&halo, cx), None);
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
    fn a_halo_switched_on_where_no_account_can_own_it_waits_and_starts_as_one_can(
        cx: &mut TestAppContext,
    ) {
        knows_home();
        let (halo, account) = listed(cx);
        let open = || KeySeat::Open("ab".into());
        let has = |key: KeySeat, mine: Option<Option<(u64, String)>>, cx: &mut TestAppContext| {
            let state = super::super::AccountState {
                key,
                account: mine,
                ..Default::default()
            };
            account.update(cx, |account, cx| account.seed(state, None, None, cx));
            cx.run_until_parked();
        };
        let switched = |on: bool, cx: &mut TestAppContext| {
            halo.update(cx, |halo, cx| halo.set_on(on, cx));
            cx.run_until_parked();
        };
        let run = |cx: &TestAppContext| halo.read_with(cx, |halo, _| halo.get().run.clone());
        let ran: &'static Ran = Box::leak(Box::default());
        has(open(), None, cx);
        reaches_home(&halo, ran, cx);
        assert_eq!(run(cx), Run::Off, "whose it is is being read");
        has(KeySeat::Locked, None, cx);
        assert_eq!(run(cx), Run::Waits(WaitsFor::SignIn));
        has(open(), Some(None), cx);
        assert_eq!(run(cx), Run::Waits(WaitsFor::Account));
        switched(false, cx);
        assert_eq!(run(cx), Run::Off);
        switched(true, cx);
        assert_eq!(run(cx), Run::Waits(WaitsFor::Account));
        assert!(ran.starts().is_empty());
        has(open(), Some(Some((7, "eddy".to_owned()))), cx);
        assert_eq!(run(cx), Run::Starting);
        assert_eq!(ran.starts().len(), 1);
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

    fn is_taken_out(halo: &Entity<Halo>, cx: &mut TestAppContext) {
        halo.update(cx, |halo, cx| {
            halo.state.run = Run::Listed;
            halo.state.key = Some("0c6f".to_owned());
            let taken_out = HaloEnd::Stopped(HaloStop::TakenOut);
            halo.heard(HaloTold::Ended(taken_out), cx);
        });
        cx.run_until_parked();
    }

    #[gpui_kit::test]
    fn a_computer_taken_off_the_list_comes_back_by_its_persons_press_and_by_nothing_else(
        cx: &mut TestAppContext,
    ) {
        knows_home();
        let (ran, _, halo) = beside(None, cx);
        assert_eq!(ran.pressed_for(), [false], "the app opened");
        is_taken_out(&halo, cx);
        halo.update(cx, Halo::consider);
        halo.read_with(cx, |halo, _| {
            let shown = (&halo.get().run, &halo.get().key);
            assert_eq!(shown, (&Run::Stopped(HaloStop::TakenOut), &None));
        });
        assert!(ran.pressed_for().is_empty(), "nobody asked");
        halo.update(cx, Halo::start_again);
        cx.run_until_parked();
        assert_eq!(ran.pressed_for(), [true]);
        is_taken_out(&halo, cx);
        halo.update(cx, |halo, cx| halo.set_on(false, cx));
        cx.run_until_parked();
        assert!(ran.pressed_for().is_empty(), "it was switched off");
        halo.update(cx, |halo, cx| halo.set_on(true, cx));
        cx.run_until_parked();
        assert_eq!(ran.pressed_for(), [true]);
        let lost = HaloTold::Ended(HaloEnd::EndpointLost);
        halo.update(cx, |halo, cx| halo.heard(lost, cx));
        assert_eq!(ran.pressed_for(), [false], "the app starts it over");
    }

    #[gpui_kit::test]
    fn a_halo_of_the_apps_that_was_taken_off_gives_way_to_the_nodes(cx: &mut TestAppContext) {
        let (ran, nodes, halo) = beside(Some(NodeRun::Stopped), cx);
        ran.joined.store(true, Ordering::Relaxed);
        runs(&nodes, up(), cx);
        assert_eq!(stands(&halo, cx), None);
        ran.joined.store(false, Ordering::Relaxed);
        is_taken_out(&halo, cx);
        assert_eq!(stands(&halo, cx), Some(NodeHalo::Asked));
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
            hears: Ok(None),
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
        answers([Ok(())]);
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
            assert_eq!((&halo.get().key, &halo.get().mine), (&None, &None));
        });
        assert!(ran.joined_by().is_empty(), "the app ran one beside it");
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
        let apps = HaloDoor {
            ends_with_app: Some(true),
            ..door_at("http://127.0.0.1:4000")
        };
        assert_eq!(state.door(), Some(apps));
        assert_eq!(state.listed(), Next::Claim);
        assert_eq!(state.run, Run::Listed);
        assert_eq!(state.listed(), Next::Nothing);
        assert_eq!(
            state.told(HaloTold::Ended(HaloEnd::EndpointLost)),
            Next::Relaunch
        );
        assert_eq!(state.run, Run::Starting);
        assert_eq!(state.door(), None, "it serves nowhere until it is up again");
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
        assert_eq!(state.listed(), Next::Claim);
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
        assert_eq!(claim_of(&Value::Null, 21), Claim::Unlisted);
    }

    #[test]
    fn a_node_that_did_not_answer_leaves_its_words_to_the_log() {
        let cut = Unanswered::Unreached(Phrase::as_is("tcp connect error"));
        assert_eq!(Refused::from(cut), Refused::Unreached);
        let refusal = Unanswered::Refused(abi::Refusal::new("not_owner", "not the owner"));
        let said = Refused::Said(refusal.clone().said());
        assert_eq!(Refused::from(refusal), said);
    }
}
