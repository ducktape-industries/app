//! The node in hand: reached, followed through its heads, switched, left. `Session`
//! holds what the shell draws of it and owns the work that moves it, each a task dropped with
//! the attempt it belongs to; it writes `Chain` from each head and each status answered.

use super::silence::{LastReply, Responder};
use super::{
    Account, AccountEvent, AccountState, Brings, Chain, ComingIn, Down, Known, KnownState,
    LocalNodes, Screen, Silence, Slice, Wearer, on_runtime, spawn_on_runtime,
};
#[cfg(feature = "reach")]
use crate::backend::reach::Reaching;
use crate::backend::{self, LeadBy, NetworkPlace};
use crate::runtime::{Roster, SaysAway, notify};
use ducktape_locale::{Phrase, Tongue, Words};
#[cfg(feature = "reach")]
use ducktape_reach::{Nowhere, Unmet};
use futures::future::LocalBoxFuture;
use futures::stream::LocalBoxStream;
use futures::{FutureExt as _, StreamExt as _};
use gpui_kit::{Context, Entity, EventEmitter, Task};
#[cfg(feature = "reach")]
use node_seal::reach::Pass;
use noded_client::endpoint::{address_now, host_of};
use noded_client::identity::{Ended, WaysThere};
use std::cell::Cell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::Arc;
use view_wire::methods::NetworkWords;

#[cfg(feature = "reach")]
mod by_link;

/// The session's compared value.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SessionState {
    /// A node answered and is polled; true through a switch in flight.
    pub connected: bool,
    /// A connect attempt is out.
    pub connecting: bool,
    /// The node that attempt reaches for: the address it was started
    /// with, whatever is typed since. Empty when none is out.
    pub reaching: String,
    pub link: Link,
    /// The node the views are on.
    pub connected_rpc: String,
    pub verify_everything: bool,
    pub join_verify: bool,
    pub network: String,
    pub founded: u64,
    /// The network's genesis block, once its node answered one.
    pub genesis: Option<[u8; 32]>,
    /// The chain id `duck://` links carry, `<network>#<salt>`
    /// (`runtime::chain_named`).
    pub chain: String,
    /// The node address being typed or tried.
    pub endpoint: String,
    /// The typed address refused before it was tried ([`noded_client::endpoint::ENDPOINT_REFUSAL`]).
    pub endpoint_error: Phrase,
    /// The network shares its name with another this device knows: its keys
    /// are its own, and the sign-in screen says so.
    pub other_chain: bool,
    /// The last connect attempt's failure, drawn under the address field;
    /// cleared by the next keystroke or try. shell/windows.rs also parks a
    /// pop-out that would not open here, so it is only seen on that screen.
    pub error: Phrase,
    /// Why this device has not reached the node it reaches for from anywhere: each coordinator's
    /// failed step (`backend::reach::unreached`); empty while that is under way or done.
    pub unreached: Phrase,
    pub direct: Option<Direct>,
}

/// How far this device's own link to the node in hand has come (`backend::reach::Reaching`), as a
/// person can act on it: which end keeps it shut.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Direct {
    Opening,
    Open,
    /// The node was asked to meet this device, and a network between them let nothing through.
    Barred,
    /// This device got out, and the node is nowhere to be found: it is asleep, off or offline.
    Absent,
    /// Nothing that would introduce the node answered.
    Unlisted,
    /// This device was offline as it was looked for, so nothing was found out of the node.
    Offline,
    /// What else keeps it shut.
    Failed(Phrase),
}

#[cfg(feature = "reach")]
impl Direct {
    pub(super) fn of(reaching: &Reaching, network: &Phrase, url: &str) -> Self {
        let steps: &[(String, Unmet)] = match reaching {
            Reaching::Seeking | Reaching::Named | Reaching::Carried => return Self::Opening,
            Reaching::Linked => return Self::Open,
            Reaching::Offline => return Self::Offline,
            Reaching::Nowhere(Nowhere::Away) => return Self::Absent,
            Reaching::Nowhere(Nowhere::Unasked) => return Self::Unlisted,
            Reaching::Nowhere(_) | Reaching::Unstarted(_) => &[],
            Reaching::Unmet(steps) => steps.as_slice(),
        };
        let came_to = |step: Unmet| steps.iter().any(|(_, unmet)| *unmet == step);
        let asks_leave = crate::contract::os().facts().local_network_page.is_some();
        let inside = came_to(Unmet::Undialed { inside: true });
        let own_words = came_to(Unmet::Declined) || (inside && asks_leave);
        if own_words {
            return Self::Failed(backend::reach::unreached(reaching, network, url));
        }
        let met = inside || came_to(Unmet::Undialed { inside: false });
        let is_unanswered =
            !steps.is_empty() && steps.iter().all(|(_, step)| *step == Unmet::Unreached);
        match (met, came_to(Unmet::Unlinked)) {
            (true, _) => Self::Barred,
            (false, true) => Self::Absent,
            (false, false) if is_unanswered => Self::Unlisted,
            (false, false) => Self::Failed(backend::reach::unreached(reaching, network, url)),
        }
    }
}

/// How the node in hand answers, as the shell says it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Link {
    /// It answers, or no node is in hand.
    #[default]
    Connected,
    /// Its network was taken up as this device last knew it, and it has yet to answer for the first time.
    Unheard,
    /// It does not answer, and the app reaches for it again by itself: what is known of why.
    Away(Silence),
    /// It refuses this app, or nothing reaches for it until Retry: why.
    Disconnected(Phrase),
    /// This device finds no way into a network opened by its link, and seeks none until Retry: why, as a person reads it.
    Unled(Phrase),
    /// This computer runs it, and it is down: how.
    Down(Down),
}

const OFFLINE: Phrase = crate::sentences::this_device_is_offline;

const STOPPED: Phrase = crate::sentences::it_stopped_answering;

const VIEWS_START_OVER_AFTER_SECONDS: i64 = 60;

const NOT_RUNNING: Phrase = crate::sentences::it_isnt_running;

impl Link {
    pub fn after(error: &noded_client::Error) -> Self {
        match error {
            noded_client::Error::Offline(_) => Self::Away(Silence::Offline),
            error if error.refused_by_the_node() => Self::Disconnected(error.said()),
            _ => Self::Away(Silence::Unexplained),
        }
    }

    /// Why the connection is lost; a node that went away as a restart does is not.
    pub fn lost(&self) -> Option<Phrase> {
        match self {
            Self::Away(Silence::Offline) => Some(OFFLINE),
            Self::Connected | Self::Unheard | Self::Away(_) => None,
            Self::Disconnected(why) | Self::Unled(why) => Some(why.clone()),
            Self::Down(down) => down.waits_for_a_press().then_some(NOT_RUNNING),
        }
    }

    /// Nothing reaches for the node until a person asks for it.
    pub fn given_up(&self) -> bool {
        match self {
            Self::Disconnected(_) | Self::Unled(_) => true,
            Self::Down(down) => down.waits_for_a_press(),
            Self::Connected | Self::Unheard | Self::Away(_) => false,
        }
    }

    /// It was asked and does not answer.
    pub fn is_away(&self) -> bool {
        match self {
            Self::Away(_) | Self::Disconnected(_) | Self::Unled(_) | Self::Down(_) => true,
            Self::Connected | Self::Unheard => false,
        }
    }

    pub fn press(&self, t: Tongue) -> Option<Words> {
        match self {
            Self::Down(down) => down.press().map(|label| label.said(t)),
            _ => Some(say!(t, try_again)),
        }
    }

    /// That `network` cannot be reached, then what comes next.
    pub fn away(&self, network: &str, t: Tongue) -> (Words, Words) {
        match self {
            Self::Down(down) => down.says(network, t),
            Self::Away(silence) => silence.says(network, t),
            Self::Connected | Self::Unheard => Silence::Unexplained.says(network, t),
            Self::Disconnected(_) => (
                say!(t, cant_connect_to_network_right, network),
                say!(t, its_node_refused_connection),
            ),
            Self::Unled(why) => (say!(t, cant_connect_to_network_right, network), why.said(t)),
        }
    }

    /// What is known of why it does not answer, while it is reached for again.
    pub fn silence(&self) -> Option<&Silence> {
        match self {
            Self::Away(silence) => Some(silence),
            Self::Connected
            | Self::Unheard
            | Self::Disconnected(_)
            | Self::Unled(_)
            | Self::Down(_) => None,
        }
    }

    /// What becomes of what a person writes while the node refuses the app.
    pub fn stays_here(t: Tongue) -> Words {
        say!(t, what_you_write_stays_here)
    }
}

fn not_kept() -> Phrase {
    phrase!(could_not_save_verification_setting)
}

/// What a person opens a network with here, as the field that takes it says: its name, what one looks like, where a
/// person has it from, and what it answers to nothing and to what is none.
pub struct OpenedBy {
    pub asked: Phrase,
    pub example: Phrase,
    pub hint: Phrase,
    pub missing: Phrase,
    pub unread: Phrase,
}

pub const OPENED_BY: OpenedBy = match backend::READS_ACCESS {
    true => OpenedBy {
        asked: crate::sentences::network_link_or_address,
        example: crate::sentences::home_net_5f3a9c21,
        hint: crate::sentences::someone_on_network_can_tell,
        missing: crate::sentences::paste_networks_link_here_or,
        unread: crate::sentences::this_is_no_network_link,
    },
    false => OpenedBy {
        asked: crate::sentences::node_address,
        example: crate::sentences::node_example_com,
        hint: crate::sentences::domain_or_host_and_port,
        missing: crate::sentences::type_nodes_address_first,
        unread: noded_client::endpoint::ENDPOINT_REFUSAL,
    },
};

impl SessionState {
    /// What went wrong at the account step: with what was asked there last, else that nothing leads to a network this
    /// device is outside of.
    pub fn told_at_the_account_step(&self, account: &AccountState) -> Phrase {
        let is_outside = account.coming_in != ComingIn::Done;
        let unled = self.link.lost().filter(|_| is_outside);
        match account.error.is_empty() {
            true => unled.unwrap_or_default(),
            false => account.error.clone(),
        }
    }

    /// The state at launch: the last node `known` names in the address
    /// field, else nothing.
    pub fn booted(known: &KnownState) -> Self {
        let endpoint = (known.recent().first())
            .map(|entry| addressed(&entry.url))
            .unwrap_or_default();
        Self {
            join_verify: known.verifies(&endpoint),
            endpoint,
            ..Self::default()
        }
    }

    /// The node in hand is one of `network`'s.
    pub fn is_on(&self, network: &NetworkPlace) -> bool {
        let in_hand = NetworkPlace {
            network: self.network.clone(),
            founded: self.founded,
            genesis: self.genesis,
        };
        let one_is_in_hand = !self.connected_rpc.is_empty();
        one_is_in_hand && in_hand.is(network)
    }

    /// The node in hand is the one at `origin`, and it answers.
    pub fn answers_at(&self, origin: &str) -> bool {
        let answering = matches!(self.link, Link::Connected);
        origin == self.connected_rpc && !self.connecting && answering
    }

    /// The attempt out is for the node in hand, which has not answered yet or no longer does.
    pub fn asks_the_one_in_hand(&self) -> bool {
        self.connected && self.reaching == self.connected_rpc
    }

    /// The attempt out is for another node than the one in hand.
    pub fn reaches_elsewhere(&self) -> bool {
        self.connecting && !self.asks_the_one_in_hand()
    }

    /// How its views hear that the node in hand is away; none while it answers or has yet to.
    fn says_it_is_away(&self) -> Option<SaysAway> {
        if !self.link.is_away() {
            return None;
        }
        let (link, network) = (self.link.clone(), self.network.clone());
        Some(Arc::new(move |t| link.away(&network, t)))
    }
}

/// `url` as the address field holds it: nothing for a node this device holds no address for.
fn addressed(url: &str) -> String {
    match backend::has_address(url) {
        true => url.to_owned(),
        false => String::new(),
    }
}

/// What a person typed to reach a node by: its address, or access info, which names the node itself
/// and is held at this origin.
pub enum Typed {
    Address(String),
    Node(String),
}

impl Typed {
    /// The origin typed, and how its first status is asked.
    pub fn asked(self, reach: &Reach) -> (String, StatusSource) {
        match self {
            Self::Address(origin) => {
                let source = reach.named(&origin);
                (origin, source)
            }
            Self::Node(origin) => {
                let source = (reach.status)(&origin);
                (origin, source)
            }
        }
    }
}

/// What other entities do for the session (`Windows`, `Rail`, `Toast`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SessionEvent {
    /// The network in hand was let go: every desk's panes, the badges and the active program go.
    LeftNetwork,
    /// A node is reached for: what an earlier reach failed with is over.
    Reaching,
    /// The node at `origin` answered: the console comes forward.
    Connected { origin: String },
    /// The node at `origin` was reached for and not reached, and why: nothing moved.
    NotReached { origin: String, said: Phrase },
    /// Something else asked of the network in hand failed, and why.
    Failed(Phrase),
}

/// The node at `origin` serves `chain`, another chain than this session's network is bound to:
/// nothing moved here, and the shell takes it to that chain's network. `answered` is what the
/// node said, or none where the chain is known from the last time it was reached.
#[derive(Clone)]
pub struct Elsewhere {
    pub origin: String,
    pub chain: String,
    pub answered: Option<(StatusSource, backend::NodeStatus)>,
}

/// The node at `origin` is of `chain`. `answered` is what it said, or none where the network is known by its card alone.
#[derive(Clone)]
pub struct Identified {
    pub origin: String,
    pub source: StatusSource,
    pub chain: String,
    pub answered: Option<backend::NodeStatus>,
}

impl Identified {
    pub fn by(origin: String, source: StatusSource, status: backend::NodeStatus) -> Self {
        Self {
            origin,
            source,
            chain: crate::runtime::chain_of(&status),
            answered: Some(status),
        }
    }
}

/// Where a status comes from: the node's `/v1/status`, or a test's answer.
/// A `Decode` error is a node that answered in a shape this app does not
/// read (its sentence names the contract the node speaks), not a node away.
pub type StatusSource =
    Rc<dyn Fn() -> LocalBoxFuture<'static, Result<backend::NodeStatus, noded_client::Error>>>;

/// Where heads come from: the node's own, or a test's feed. An error is the node lost
/// while the source reaches for it again; its end, lost until an event starts it again.
pub type HeadsSource =
    Rc<dyn Fn() -> LocalBoxStream<'static, Result<noded_client::wire::Head, noded_client::Error>>>;

/// Where a node's access info comes from: its `/v1/access`, or a test's answer. Asked with the
/// sequence last heard, it answers once the node holds a newer one.
pub type AccessSource =
    Rc<dyn Fn(Option<u64>) -> LocalBoxFuture<'static, Result<String, noded_client::Error>>>;

/// What a node says of its network (`/v1/card`): none where it says nothing of it, or did not answer.
pub type CardAnswer = LocalBoxFuture<'static, Option<backend::Card>>;

/// How any device gets to the network, as its computers say: none where they did not answer.
pub type WaysAnswer = LocalBoxFuture<'static, Option<WaysThere>>;
pub type EndedAnswer = LocalBoxFuture<'static, Option<Option<Ended>>>;
pub type EndedSource = Rc<dyn Fn(&backend::RpcClient, &backend::NetworkSeat) -> EndedAnswer>;
pub type WaysSource = Rc<dyn Fn(&backend::RpcClient, &backend::NetworkSeat) -> WaysAnswer>;

/// Where the computer of a node says it is: none where it did not.
#[cfg(feature = "reach")]
pub type WhereaboutsAnswer = LocalBoxFuture<'static, Option<noded_client::wire::Whereabouts>>;

/// What came of having an account hold the key this device links by.
#[cfg(feature = "reach")]
pub type LetInAnswer = LocalBoxFuture<'static, Result<(), Phrase>>;
#[cfg(feature = "reach")]
pub type LetsIn = Rc<dyn Fn(&backend::RpcClient, &backend::NetworkSeat, u64, &str) -> LetInAnswer>;

/// What a node says of its door once its router answered: none where it has none.
pub type DoorAnswer =
    LocalBoxFuture<'static, Result<Option<noded_client::wire::HaloDoor>, noded_client::Error>>;

/// The client a network's account, runtime and halo ask the node at an origin through.
pub type ClientSource = Rc<dyn Fn(&backend::NetworkSeat, &str) -> backend::RpcClient>;

/// How a session reaches a node: the status asks, the heads, the access info, the card, the door and
/// the client of the node this device follows at each origin, the status of whatever node answers at
/// an address itself, the word that this device's own links may have ended, which has the way to each
/// node looked for anew, whether an introducer finds the network by its link, where the node's
/// computer says it is, and what has an account hold the key this device links by.
#[derive(Clone)]
pub struct Reach {
    pub status: Rc<dyn Fn(&str) -> StatusSource>,
    pub address: Rc<dyn Fn(&str) -> StatusSource>,
    pub heads: Rc<dyn Fn(&str) -> HeadsSource>,
    pub access: Rc<dyn Fn(&str) -> AccessSource>,
    pub card: Rc<dyn Fn(&str) -> CardAnswer>,
    pub door: Rc<dyn Fn(&str) -> DoorAnswer>,
    pub client: ClientSource,
    pub links_may_have_ended: Rc<dyn Fn()>,
    pub ways: WaysSource,
    pub ended: EndedSource,
    #[cfg(feature = "reach")]
    pub whereabouts: Rc<dyn Fn(&backend::RpcClient) -> WhereaboutsAnswer>,
    #[cfg(feature = "reach")]
    pub lets_in: LetsIn,
}

/// What every Net hands its Session from `Common`: the nodes this device knows and how it reaches
/// them.
#[derive(Clone)]
pub struct Nodes {
    pub known: Entity<Known>,
    pub reach: Reach,
    pub keys: backend::KeySeats,
}

impl Reach {
    /// The node's own `/v1/status` and heads.
    pub fn nodes() -> Self {
        let client = |seat: &backend::NetworkSeat, origin: &str| seat.client(origin);
        Self {
            status: Rc::new(Session::status_source),
            address: Rc::new(Session::address_source),
            heads: Rc::new(Session::heads_source),
            access: Rc::new(Session::access_source),
            card: Rc::new(Session::card_answer),
            door: Rc::new(Session::door_answer),
            client: Rc::new(client),
            links_may_have_ended: Rc::new(|| {
                #[cfg(feature = "reach")]
                backend::reach::links_may_have_ended();
            }),
            ways: Rc::new(Session::ways_answer),
            ended: Rc::new(Session::ended_answer),
            #[cfg(feature = "reach")]
            whereabouts: Rc::new(Session::whereabouts_answer),
            #[cfg(feature = "reach")]
            lets_in: Rc::new(Session::let_in_answer),
        }
    }

    /// The status of the node a person named by its address: the one this device follows there, or,
    /// where that one is away as it is first asked, whatever node answers at the address.
    pub fn named(&self, origin: &str) -> StatusSource {
        let followed = (self.status)(origin);
        let address = Cell::new(Some((self.address)(origin)));
        Rc::new(move || {
            let followed = followed();
            let address = address.take();
            async move {
                match (followed.await, address) {
                    (Err(noded_client::Error::Unreachable(_)), Some(address)) => address().await,
                    (answer, _) => answer,
                }
            }
            .boxed_local()
        })
    }
}

/// The attempt to reach a node, from [`Session::connect_through`] or [`Session::identify`] until
/// [`Session::let_go`], the one place it ends: `SessionState::unreached` is its reach's words. One
/// that waits outlives a request that got no answer, and asks once more when its way opens.
struct Tried {
    origin: String,
    source: StatusSource,
    identifies: bool,
    /// What the address field held once it began.
    typed: String,
    waits: bool,
    way: Way,
    heard: Option<Task<()>>,
}

/// The reach's link to the node of an attempt.
#[derive(Clone, Copy, PartialEq, Eq)]
#[cfg_attr(
    not(feature = "reach"),
    expect(dead_code, reason = "only a reach opens a way")
)]
enum Way {
    Shut,
    /// Open, and the request had it.
    Open,
    /// It opened while the request was out, which may have gone without it.
    OpenedMeanwhile,
}

impl Tried {
    /// Its way opening once its request got no answer asks once more.
    fn goes_on(&self) -> bool {
        self.waits && self.heard.is_some()
    }
}

/// The words `key` signs now, one for each of `nodes` by its URL and node key.
#[cfg(feature = "reach")]
struct Vouching {
    key: String,
    nodes: Vec<(String, [u8; 32])>,
    _signs: Task<()>,
}

/// A key that reads. The account is the one it held as it began to: a refusal comes when it comes and doesn't say when
/// its read was asked, so it counts as one from then, whatever account the app has learned of since.
struct Reader {
    account: Option<u64>,
    is_refused: bool,
}

impl Reader {
    fn of(account: Option<u64>) -> Self {
        Self {
            account,
            is_refused: false,
        }
    }
}

/// The last membership answer named one member. Its name belongs to that key alone.
struct OnlyMember {
    key: Vec<u8>,
    name: Option<String>,
    asking: Option<Task<()>>,
}

pub struct Session {
    state: SessionState,
    known: Entity<Known>,
    chain: Entity<Chain>,
    account: Entity<Account>,
    screen: Entity<Slice<Screen>>,
    network: std::sync::Arc<crate::runtime::Network>,
    roster: Roster,
    source: Option<StatusSource>,
    reach: Reach,
    keys: backend::KeySeats,
    connect: Option<Task<()>>,
    follow: Option<Task<()>>,
    access: Option<Task<()>>,
    #[cfg(feature = "reach")]
    vouching: Option<Vouching>,
    #[cfg(feature = "reach")]
    letting_in: Option<by_link::LettingIn>,
    /// How any device gets to the network in hand, as it is asked.
    asks_ways: Option<Task<()>>,
    asks_its_end: Option<Task<()>>,
    only_member: Option<OnlyMember>,
    /// Where the node in hand is was asked over the link that stands.
    #[cfg(feature = "reach")]
    asks_where: Option<Task<()>>,
    /// The access info of the node in hand, as it last said it.
    #[cfg(feature = "reach")]
    pass: Option<Pass>,
    #[cfg(feature = "reach")]
    direct: Option<Task<()>>,
    #[cfg(feature = "reach")]
    door: Option<Task<()>>,
    card: Option<Task<()>>,
    asking: Option<Task<()>>,
    heard: Vec<Task<()>>,
    /// Goes with the session: a client of the network may outlive it, on any thread.
    _refusals: Task<()>,
    /// Each key that read since the views last started over.
    readers: BTreeMap<Vec<u8>, Reader>,
    /// The node the views read next, until it is settled who reads ([`Session::hands_over`]).
    to_hand: Option<(backend::RpcClient, backend::NetworkSeat)>,
    client: Option<backend::RpcClient>,
    armed: Option<abi::Roles>,
    watch: fn(&backend::RpcClient, &str) -> crate::runtime::Writes,
    confirming: bool,
    hands_runtime: bool,
    join_choice: Option<(String, bool)>,
    attempt_choice: Option<bool>,
    tried: Option<Tried>,
    mark_before_the_status: Option<(u64, Option<[u8; 32]>)>,
    words_before_the_status: Option<(u64, NetworkWords)>,
    silent_since: Option<i64>,
}

impl EventEmitter<SessionEvent> for Session {}
impl EventEmitter<Identified> for Session {}
impl EventEmitter<Elsewhere> for Session {}

fn timed() -> Option<crate::perf::Timer> {
    crate::perf::time(crate::perf::Key::Shell, "reducer.connect")
}

impl Session {
    pub fn new(
        chain: Entity<Chain>,
        account: Entity<Account>,
        screen: Entity<Slice<Screen>>,
        network: std::sync::Arc<crate::runtime::Network>,
        roster: Roster,
        nodes: Nodes,
        cx: &mut Context<Self>,
    ) -> Self {
        let Nodes { known, reach, keys } = nodes;
        cx.subscribe(&account, |this, _, event: &AccountEvent, cx| match event {
            AccountEvent::Deleted => this.disconnect(cx),
            AccountEvent::Pictured { chain, picture } => this.known.update(cx, |known, cx| {
                known.face(chain, &this.network, *picture, cx)
            }),
            _ => {}
        })
        .detach();
        cx.observe(&account, |this, _, cx| {
            this.hands_over(cx);
            this.hears_as_its_reader(None, cx);
            this.vouch(cx);
        })
        .detach();
        let told = keys.refusals();
        let refusals = cx.spawn(async move |this, cx| {
            while let Ok(refused) = told.recv().await {
                let heard = this.update(cx, |this, cx| this.hears_as_its_reader(Some(refused), cx));
                if heard.is_err() {
                    return;
                }
            }
        });
        if let Some(nodes) = LocalNodes::of(cx) {
            cx.observe(&nodes, |this, _, cx| this.own_node_moved(cx))
                .detach();
        }
        Self {
            state: SessionState::booted(known.read(cx).get()),
            known,
            chain,
            account,
            screen,
            network,
            roster,
            source: None,
            reach,
            keys,
            connect: None,
            follow: None,
            access: None,
            #[cfg(feature = "reach")]
            vouching: None,
            #[cfg(feature = "reach")]
            letting_in: None,
            asks_ways: None,
            asks_its_end: None,
            only_member: None,
            #[cfg(feature = "reach")]
            asks_where: None,
            #[cfg(feature = "reach")]
            pass: None,
            #[cfg(feature = "reach")]
            direct: None,
            #[cfg(feature = "reach")]
            door: None,
            card: None,
            asking: None,
            heard: Vec::new(),
            _refusals: refusals,
            readers: BTreeMap::new(),
            to_hand: None,
            client: None,
            armed: None,
            watch: crate::runtime::writes,
            confirming: false,
            hands_runtime: true,
            join_choice: None,
            attempt_choice: None,
            tried: None,
            mark_before_the_status: None,
            words_before_the_status: None,
            silent_since: None,
        }
    }

    #[cfg(test)]
    pub(crate) fn watching_with(
        &mut self,
        client: backend::RpcClient,
        watch: fn(&backend::RpcClient, &str) -> crate::runtime::Writes,
    ) {
        self.client = Some(client);
        self.watch = watch;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn apart_from_runtime(&mut self) {
        self.hands_runtime = false;
    }

    #[cfg(test)]
    pub(crate) fn on_its_runtime(&mut self) {
        self.hands_runtime = true;
    }

    /// The network this session connects, bound to one chain.
    pub fn network(&self) -> &std::sync::Arc<crate::runtime::Network> {
        &self.network
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn heads_through(&mut self, heads: HeadsSource) {
        self.reach.heads = Rc::new(move |_: &str| heads.clone());
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn status_through(&mut self, status: StatusSource) {
        self.reach.status = Rc::new(move |_: &str| status.clone());
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn door_through(&mut self, door: impl Fn() -> DoorAnswer + 'static) {
        self.reach.door = Rc::new(move |_: &str| door());
    }

    #[cfg(all(test, feature = "reach"))]
    pub(super) fn links_looked_for_through(&mut self, links_may_have_ended: impl Fn() + 'static) {
        self.reach.links_may_have_ended = Rc::new(links_may_have_ended);
    }

    #[cfg(all(test, feature = "reach"))]
    pub(super) fn ways_through(&mut self, ways: impl Fn() -> WaysAnswer + 'static) {
        let says = move |_: &backend::RpcClient, _: &backend::NetworkSeat| ways();
        self.reach.ways = Rc::new(says);
    }

    #[cfg(all(test, feature = "reach"))]
    pub(super) fn whereabouts_through(
        &mut self,
        whereabouts: impl Fn(&backend::RpcClient) -> WhereaboutsAnswer + 'static,
    ) {
        self.reach.whereabouts = Rc::new(whereabouts);
    }

    #[cfg(all(test, feature = "reach"))]
    pub(super) fn let_in_through(&mut self, lets_in: impl Fn() -> LetInAnswer + 'static) {
        let asks =
            move |_: &backend::RpcClient, _: &backend::NetworkSeat, _: u64, _: &str| lets_in();
        self.reach.lets_in = Rc::new(asks);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn card_through(&mut self, card: impl Fn() -> CardAnswer + 'static) {
        self.reach.card = Rc::new(move |_: &str| card());
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn client_through(
        &mut self,
        client: impl Fn(&backend::NetworkSeat, &str) -> backend::RpcClient + 'static,
    ) {
        self.reach.client = Rc::new(client);
    }

    pub(super) fn hand_runtime(
        &mut self,
        client: &backend::RpcClient,
        seat: &backend::NetworkSeat,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.hands_runtime {
            return true;
        }
        if let Err(other) = self.network.bind(seat.chain()) {
            let origin = client.endpoint();
            let said = phrase!(
                origin_is_node_of_reached,
                origin,
                reached = other.reached,
                bound = other.bound
            );
            self.disconnect(cx);
            self.connect_failed(origin, said, cx);
            return false;
        }
        self.to_hand = Some((client.clone(), seat.clone()));
        self.hands_over(cx);
        true
    }

    /// The views read the node they are to be handed once it is settled who reads. While this device's own key is on
    /// its way they ask nothing: a node that answers its own alone would refuse whoever stands in for that key, and all
    /// of it would be asked again.
    fn hands_over(&mut self, cx: &mut Context<Self>) {
        if self.account.read(cx).key_is_on_its_way() {
            return;
        }
        let Some((client, seat)) = self.to_hand.take() else {
            return;
        };
        let verified = self.state.verify_everything;
        if self.network.connected(&client, &seat, verified).is_err() {
            return;
        }
        self.client = Some(client);
        self.armed = None;
        self.heard.clear();
        self.reads_now(&seat, cx);
        let node = self.chain.read(cx).node.as_ref();
        let roles = node.map(|node| node.roles.clone());
        if let Some(roles) = roles {
            self.follow_roles(&roles, cx);
        }
    }

    fn elsewhere(
        &mut self,
        origin: &str,
        chain: &str,
        answered: Option<(StatusSource, backend::NodeStatus)>,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.network.chain().is_none_or(|bound| bound == chain) {
            return false;
        }
        self.request_over(cx);
        cx.emit(Elsewhere {
            origin: origin.to_owned(),
            chain: chain.to_owned(),
            answered,
        });
        true
    }

    fn follow_roles(&mut self, roles: &abi::Roles, cx: &mut Context<Self>) {
        let Some(client) = self.client.clone() else {
            return;
        };
        client.heard_roles(roles);
        if self.armed.as_ref() == Some(roles) {
            return;
        }
        self.only_member = None;
        self.armed = Some(roles.clone());
        self.hear_writes(&client, roles, cx);
    }

    fn hear_writes(
        &mut self,
        client: &backend::RpcClient,
        roles: &abi::Roles,
        cx: &mut Context<Self>,
    ) {
        let watch = self.watch;
        let writes = |role| roles.bound(role).ok().map(|program| watch(client, program));
        let (programs, identity) = (writes(abi::role::PROGRAMS), writes(abi::role::IDENTITY));
        let programs = programs.map(|heard| {
            let moved = |this: &mut Self, cx: &mut Context<Self>| {
                this.network.deployments_checked();
                this.ask_status(cx);
                this.account
                    .update(cx, |account, cx| account.programs_moved(cx));
            };
            Self::hear(heard, cx, moved, |_, _| {})
        });
        let identity = identity.map(|heard| {
            let asks_whose_the_key_is = |this: &mut Self, cx: &mut Context<Self>| {
                this.ask_computer_name(cx);
                this.account.update(cx, |account, cx| account.resolve(cx))
            };
            let refused = |this: &mut Self, cx: &mut Context<Self>| {
                this.account.update(cx, |account, cx| {
                    account.resolve(cx);
                    account.refused_as_it_reads(cx);
                })
            };
            Self::hear(heard, cx, asks_whose_the_key_is, refused)
        });
        let who_comes_in = writes(abi::role::VALIDATORS).map(|heard| {
            let says_anew = |this: &mut Self, cx: &mut Context<Self>| {
                this.hear_card(cx);
                this.asks_the_ways_there(cx);
                this.asks_whether_it_ended(cx);
            };
            Self::hear(heard, cx, says_anew, |_, _| {})
        });
        let found_through = writes(abi::role::HALO)
            .map(|heard| Self::hear(heard, cx, Self::asks_the_ways_there, |_, _| {}));
        let heard = programs.into_iter().chain(identity).chain(who_comes_in);
        let heard = heard.chain(found_through);
        self.heard = heard.collect();
        self.asks_the_ways_there(cx);
        self.asks_whether_it_ended(cx);
    }

    fn asks_whether_it_ended(&mut self, cx: &mut Context<Self>) {
        let Some(client) = &self.client else {
            return;
        };
        let seat = self.keys.of(&self.state.chain, &self.state.network);
        let asked = (self.reach.ended)(client, &seat);
        let chain = seat.chain().to_owned();
        self.asks_its_end = Some(spawn_on_runtime(cx, asked, move |this, ended, cx| {
            let Some(ended) = ended else {
                return;
            };
            let is_news = (this.known).update(cx, |known, cx| known.note_ended(&chain, ended, cx));
            if is_news {
                this.says_how_it_is_away(cx);
                cx.notify();
            }
        }));
    }

    /// Asks the computers of the network in hand how any device gets there. From when an introducer finds it by its link,
    /// the account of this device lets it in by that link.
    pub(super) fn asks_the_ways_there(&mut self, cx: &mut Context<Self>) {
        let Some(client) = &self.client else {
            return;
        };
        let seat = self.keys.of(&self.state.chain, &self.state.network);
        let asked = (self.reach.ways)(client, &seat);
        let chain = seat.chain().to_owned();
        self.asks_ways = Some(spawn_on_runtime(cx, asked, move |this, ways, cx| {
            let Some(ways) = ways else {
                return;
            };
            (this.known).update(cx, |known, cx| known.note_ways_there(&chain, &ways, cx));
            this.vouch(cx);
            this.membership(ways.alone, cx);
        }));
    }

    fn membership(&mut self, alone: Option<Vec<u8>>, cx: &mut Context<Self>) {
        let was = self.only_member.as_ref().map(|member| &member.key);
        if was != alone.as_ref() {
            self.only_member = alone.map(|key| OnlyMember {
                key,
                name: None,
                asking: None,
            });
        }
        self.ask_computer_name(cx);
    }

    #[cfg(test)]
    pub(super) fn only_member_is(&mut self, key: Vec<u8>, name: Option<&str>) {
        let name = name.map(str::to_owned);
        self.only_member = Some(OnlyMember {
            key,
            name,
            asking: None,
        });
    }

    fn ask_computer_name(&mut self, cx: &mut Context<Self>) {
        let (Some(member), Some(client)) = (&mut self.only_member, self.client.clone()) else {
            return;
        };
        let seat = self.keys.of(&self.state.chain, &self.state.network);
        let key = member.key.clone();
        let ask = async move {
            let (network, signer) = (seat.network(), seat.query_signer());
            noded_client::identity::computer_name(&client, network, &*signer, key).await
        };
        member.asking = Some(spawn_on_runtime(cx, ask, |this, answer, _| {
            if let (Some(member), Ok(name)) = (&mut this.only_member, answer) {
                member.name = name;
            }
        }));
    }

    /// The key that reads and the account it holds, taken down as it begins to read.
    fn reads_now(
        &mut self,
        seat: &backend::NetworkSeat,
        cx: &gpui_kit::App,
    ) -> (Vec<u8>, Option<u64>) {
        let key = seat.query_signer().public_key();
        let account = self.account.read(cx).get().number();
        self.readers
            .entry(key.clone())
            .or_insert(Reader::of(account));
        (key, account)
    }

    /// Has everything asked again, as at a first connect, once the node refused who read before: another key, or this
    /// one while it held another account or none. `refused`: whom a node refused just now, which the account hears where
    /// it is who reads still.
    fn hears_as_its_reader(
        &mut self,
        refused: Option<backend::RefusedReader>,
        cx: &mut Context<Self>,
    ) {
        let Some((client, seat)) = self.network.reached_client() else {
            return;
        };
        let (key, account) = self.reads_now(&seat, cx);
        let refused = refused.filter(|refused| refused.chain == seat.chain());
        if refused.as_ref().is_some_and(|refused| refused.key == key) {
            (self.account).update(cx, |account, cx| account.refused_as_it_reads(cx));
        }
        if let Some(reader) = refused.and_then(|refused| self.readers.get_mut(&refused.key)) {
            reader.is_refused = true;
        }
        let another_was_refused = self
            .readers
            .iter()
            .any(|(reader, began)| began.is_refused && (reader, began.account) != (&key, account));
        if !another_was_refused {
            return;
        }
        self.readers = BTreeMap::from([(key, Reader::of(account))]);
        self.network.another_reads();
        self.hand_runtime(&client, &seat, cx);
    }

    /// Follows a program's writes: `heard` at each, and `refused` once the node answers this reader no more, as when the
    /// last write it could have heard took its key off the account.
    fn hear(
        mut writes: crate::runtime::Writes,
        cx: &mut Context<Self>,
        heard: fn(&mut Self, &mut Context<Self>),
        refused: fn(&mut Self, &mut Context<Self>),
    ) -> Task<()> {
        cx.spawn(async move |this, cx| {
            while writes.next().await.is_some() {
                if this.update(cx, heard).is_err() {
                    return;
                }
            }
            tracing::warn!(
                target: "ducktape::app",
                reason = "writes_unheard",
                "the node refused a changes socket the session follows"
            );
            let _ = this.update(cx, refused);
        })
    }

    /// The node to reach at launch: `DUCKTAPE_RPC`, else the last one
    /// reached, else none.
    pub fn boot_target() -> Option<String> {
        Self::rpc_named_at_launch().or_else(|| {
            backend::recent_endpoints()
                .first()
                .map(|entry| entry.url.clone())
        })
    }

    pub fn rpc_named_at_launch() -> Option<String> {
        std::env::var("DUCKTAPE_RPC").ok()
    }

    pub fn get(&self) -> &SessionState {
        &self.state
    }

    fn edit(&mut self, edit: impl FnOnce(&mut SessionState), cx: &mut Context<Self>) -> bool {
        let link = self.state.link.clone();
        let is_edited = super::slice::edit_compared(&mut self.state, edit, cx);
        if self.state.link != link {
            self.says_how_it_is_away(cx);
        }
        is_edited
    }

    fn says_how_it_is_away(&self, cx: &gpui_kit::App) {
        let network = self.state.network.clone();
        let ended = self.known.read(cx).get().end_in(&self.state);
        let says = match ended {
            Some(end) => {
                let says: SaysAway = Arc::new(move |t| end.away(&network, t));
                Some(says)
            }
            None => self.state.says_it_is_away(),
        };
        self.network.says_it_is_away(says);
    }

    /// The node's `/v1/status`, as the poll asks for it.
    pub fn status_source(origin: &str) -> StatusSource {
        let client = backend::rpc_client(origin);
        Rc::new(move || {
            let client = client.clone();
            async move { client.status().await }.boxed_local()
        })
    }

    fn address_source(origin: &str) -> StatusSource {
        let origin = origin.to_owned();
        Rc::new(move || {
            let origin = origin.clone();
            async move { backend::address_client(&origin).status().await }.boxed_local()
        })
    }

    fn access_source(origin: &str) -> AccessSource {
        let client = backend::rpc_client(origin);
        Rc::new(move |after| {
            let client = client.clone();
            async move { client.access(after).await }.boxed_local()
        })
    }

    #[cfg(feature = "known-by")]
    fn card_answer(origin: &str) -> CardAnswer {
        let client = backend::rpc_client(origin);
        async move { client.card().await.ok() }.boxed_local()
    }

    #[cfg(not(feature = "known-by"))]
    fn card_answer(_: &str) -> CardAnswer {
        std::future::ready(None).boxed_local()
    }

    fn ways_answer(client: &backend::RpcClient, seat: &backend::NetworkSeat) -> WaysAnswer {
        let (client, seat) = (client.clone(), seat.clone());
        async move {
            let (network, signer) = (seat.network(), seat.query_signer());
            let ways = noded_client::identity::ways_there(&client, network, &*signer);
            ways.await.ok()
        }
        .boxed_local()
    }

    fn ended_answer(client: &backend::RpcClient, seat: &backend::NetworkSeat) -> EndedAnswer {
        let (client, seat) = (client.clone(), seat.clone());
        async move {
            let (network, signer) = (seat.network(), seat.query_signer());
            let ended = noded_client::identity::ended(&client, network, &*signer);
            ended.await.ok()
        }
        .boxed_local()
    }

    #[cfg(feature = "reach")]
    fn whereabouts_answer(client: &backend::RpcClient) -> WhereaboutsAnswer {
        let client = client.clone();
        async move { backend::by_link::where_it_is(&client).await }.boxed_local()
    }

    #[cfg(feature = "reach")]
    fn let_in_answer(
        client: &backend::RpcClient,
        seat: &backend::NetworkSeat,
        account: u64,
        name: &str,
    ) -> LetInAnswer {
        let (client, seat, name) = (client.clone(), seat.clone(), name.to_owned());
        async move { backend::by_link::lets_in(&client, &seat, account, &name).await }.boxed_local()
    }

    fn door_answer(origin: &str) -> DoorAnswer {
        let client = backend::rpc_client(origin);
        async move { client.halo_door(true).await }.boxed_local()
    }

    fn heads_source(origin: &str) -> HeadsSource {
        let client = backend::rpc_client(origin);
        Rc::new(move || {
            let client = client.clone();
            let (mut tell, heard) = futures::channel::mpsc::channel(0);
            let pump = async move {
                use futures::SinkExt as _;
                loop {
                    let block_time = client.learn_block_time();
                    let (heads, ()) = futures::future::join(client.heads_kept(), block_time).await;
                    let mut opened = false;
                    let lost = match heads {
                        Ok(mut heads) => {
                            opened = true;
                            while let Some(Ok(head)) = heads.next().await {
                                if tell.send(Ok(head)).await.is_err() {
                                    return;
                                }
                            }
                            noded_client::Error::Transport(phrase!(heads_socket_closed))
                        }
                        Err(error) => error,
                    };
                    let refused = lost.refused_by_the_node();
                    let unheard = tell.send(Err(lost)).await.is_err();
                    let ends = unheard || refused;
                    if ends {
                        return;
                    }
                    let mut tries = std::pin::pin!(client.tries_until_answered(opened));
                    loop {
                        match tries.next().await {
                            Some(Ok(())) => break,
                            Some(Err(missed)) => {
                                let refused = missed.refused_by_the_node();
                                let unheard = tell.send(Err(missed)).await.is_err();
                                let ends = unheard || refused;
                                if ends {
                                    return;
                                }
                            }
                            None => return,
                        }
                    }
                }
            };
            let pumped = pump.into_stream().filter_map(|()| std::future::ready(None));
            futures::stream::select(heard, pumped).boxed_local()
        })
    }

    pub fn set_join_verification(&mut self, verified: bool, cx: &mut Context<Self>) {
        if let Some(origin) = noded_client::endpoint::endpoint_origin(&self.state.endpoint) {
            self.join_choice = Some((origin, verified));
            self.edit(|state| state.join_verify = verified, cx);
        }
    }

    pub fn set_verification(&mut self, verified: bool, cx: &mut Context<Self>) {
        if !self.state.connected {
            return;
        }
        if self.state.verify_everything == verified {
            return;
        }
        let chain = self.state.chain.clone();
        let origin = self.state.connected_rpc.clone();
        let kept = (self.known.clone())
            .update(cx, |known, cx| known.verify(&chain, &origin, verified, cx));
        if !kept {
            cx.emit(SessionEvent::Failed(not_kept()));
            return;
        }
        match &mut self.join_choice {
            Some((node, choice)) if node == &origin => *choice = verified,
            _ => {}
        }
        self.edit(
            |state| {
                state.verify_everything = verified;
                if noded_client::endpoint::endpoint_origin(&state.endpoint).as_ref()
                    == Some(&origin)
                {
                    state.join_verify = verified;
                }
            },
            cx,
        );
        if self.is_outside(cx) {
            return;
        }
        let seat = self.keys.of(&chain, &self.state.network);
        let client = (self.reach.client)(&seat, &origin);
        self.hand_runtime(&client, &seat, cx);
    }

    /// Whether no account let this device into the network in hand yet, whose node answers it only what coming in takes.
    pub(super) fn is_outside(&self, cx: &gpui_kit::App) -> bool {
        self.account.read(cx).get().coming_in != ComingIn::Done
    }

    /// Whether its node is what a person's Try again reads the programs from: one that is down is started for it, and one
    /// this device is outside of is sought.
    pub fn reads_from_its_node(&self, cx: &gpui_kit::App) -> bool {
        let is_down = matches!(self.state.link, Link::Down(_));
        !(is_down || self.is_outside(cx))
    }

    fn verifies_as_chosen(&mut self, origin: &str, kept: bool, cx: &mut Context<Self>) -> bool {
        if !kept {
            self.edit(
                |state| {
                    state.connecting = false;
                    state.reaching.clear();
                },
                cx,
            );
            self.connect_failed(origin, not_kept(), cx);
            return false;
        }
        let verified = self.known.read(cx).get().verifies(origin);
        self.edit(
            |state| {
                state.verify_everything = verified;
                if noded_client::endpoint::endpoint_origin(&state.endpoint).as_deref()
                    == Some(origin)
                {
                    state.join_verify = verified;
                }
            },
            cx,
        );
        true
    }

    /// The address as typed. A new address makes the last failure's
    /// sentence stale: it named a node this attempt is not about.
    pub fn set_endpoint(&mut self, text: String, cx: &mut Context<Self>) {
        let _timed = timed();
        let origin = noded_client::endpoint::endpoint_origin(&text);
        let previous = noded_client::endpoint::endpoint_origin(&self.state.endpoint);
        let changed = match (&origin, &previous) {
            (Some(next), Some(previous)) => next != previous,
            _ => text != self.state.endpoint,
        };
        let tried = (self.tried.as_ref())
            .is_some_and(|tried| tried.typed == text || origin.as_ref() == Some(&tried.origin));
        if !tried {
            self.let_go(cx);
        }
        let verify = if changed {
            self.join_choice = None;
            (origin.as_ref()).is_some_and(|origin| self.known.read(cx).get().verifies(origin))
        } else {
            self.state.join_verify
        };
        self.edit(
            |state| {
                state.join_verify = verify;
                state.endpoint = text;
                state.endpoint_error.clear();
                state.error.clear();
            },
            cx,
        );
    }

    /// Connect, with the address typed: reached when it is an address.
    pub fn submit(&mut self, cx: &mut Context<Self>) {
        let _timed = timed();
        if let Some(typed) = self.typed(cx) {
            let (origin, source) = typed.asked(&self.reach);
            self.connect_through(origin, source, cx);
        }
    }

    /// The node the typed text names: an address, or one of the network that a name, a link or access info a
    /// person brought opens, which this device keeps and reaches the node by from anywhere.
    pub fn typed(&mut self, cx: &mut Context<Self>) -> Option<Typed> {
        let refusal = match self.state.endpoint.trim().is_empty() {
            true => OPENED_BY.missing,
            false => OPENED_BY.unread,
        };
        let typed = match self.opened(cx) {
            Some(opened) => opened.map(Typed::Node),
            None => noded_client::endpoint::endpoint_origin(&self.state.endpoint)
                .map(Typed::Address)
                .ok_or(refusal),
        };
        match typed {
            Ok(typed) => Some(typed),
            Err(refusal) => {
                self.edit(
                    |state| {
                        state.error.clear();
                        state.endpoint_error = refusal;
                    },
                    cx,
                );
                None
            }
        }
    }

    #[cfg(feature = "reach")]
    fn opened(&mut self, cx: &mut Context<Self>) -> Option<Result<String, Phrase>> {
        let brought = backend::written(&self.state.endpoint)?;
        let origin = brought.and_then(backend::Brought::opened);
        self.known.update(cx, |known, cx| known.reread(cx));
        Some(origin)
    }

    #[cfg(not(feature = "reach"))]
    fn opened(&mut self, _: &mut Context<Self>) -> Option<Result<String, Phrase>> {
        None
    }

    /// Reaches the node at `origin`: its first status answers, and the
    /// network it serves becomes the one in hand.
    pub fn connect(&mut self, origin: String, cx: &mut Context<Self>) {
        let source = (self.reach.status)(&origin);
        self.connect_through(origin, source, cx);
    }

    /// As `connect`, with the status coming from `source` (the node's, or a
    /// test's).
    pub fn connect_through(
        &mut self,
        origin: String,
        source: StatusSource,
        cx: &mut Context<Self>,
    ) {
        let _timed = timed();
        if let Some(elapsed) = crate::perf::startup_elapsed() {
            tracing::info!(target: "ducktape::perf", since_start_ms = elapsed.as_secs_f64() * 1000.0, "join_start");
        }
        self.aim(&origin, &source, false, cx);
        #[cfg(feature = "reach")]
        if self.goes_by_its_link(&origin, cx) {
            return;
        }
        let known = self.known.read(cx).get();
        let saved = known.node(&origin);
        let goes_to_one_that_is_over = (saved.as_ref())
            .and_then(|saved| saved.genesis)
            .is_some_and(|genesis| Some(genesis) != self.state.genesis && known.is_over(&genesis));
        let opens_as_known = !self.state.connected || goes_to_one_that_is_over;
        if let Some(saved) = saved.filter(|_| opens_as_known) {
            self.presume(&origin, saved, cx);
        }
        if !self.state.connecting {
            return self.let_go(cx);
        }
        let work = source();
        self.connect = Some(spawn_on_runtime(cx, work, move |this, answer, cx| {
            this.connect_answered(origin, source, answer, cx)
        }));
    }

    pub fn identify(&mut self, origin: String, source: StatusSource, cx: &mut Context<Self>) {
        self.aim(&origin, &source, true, cx);
        #[cfg(feature = "reach")]
        if self.goes_by_its_link(&origin, cx) {
            return;
        }
        let work = source();
        self.connect = Some(spawn_on_runtime(cx, work, move |this, answer, cx| {
            this.identified(origin, source, answer, cx)
        }));
    }

    /// The attempt once more, now that its way is open.
    fn again(&mut self, cx: &mut Context<Self>) {
        let Some(tried) = self.tried.take() else {
            return;
        };
        match tried.identifies {
            true => self.identify(tried.origin, tried.source, cx),
            false => self.connect_through(tried.origin, tried.source, cx),
        }
        self.waits_for_its_way(tried.waits, cx);
    }

    /// Whether the attempt goes on past a request that got no answer. One made with no network in
    /// hand does; the screen a person made another one on says so while it is up, and that it does
    /// not as it closes.
    pub fn waits_for_its_way(&mut self, waits: bool, cx: &mut Context<Self>) {
        let over = !waits & !self.state.connecting;
        if over {
            return self.let_go(cx);
        }
        if let Some(tried) = &mut self.tried {
            tried.waits = waits;
        }
    }

    fn let_go(&mut self, cx: &mut Context<Self>) {
        self.tried = None;
        self.edit(|state| state.unreached.clear(), cx);
    }

    fn identified(
        &mut self,
        origin: String,
        source: StatusSource,
        answer: Result<backend::NodeStatus, noded_client::Error>,
        cx: &mut Context<Self>,
    ) {
        self.request_over(cx);
        match answer {
            Ok(status) => {
                self.let_go(cx);
                cx.emit(Identified::by(origin, source, status))
            }
            Err(error) => self.unanswered(origin, error, cx),
        }
    }

    pub fn connect_answered_by(
        &mut self,
        origin: String,
        source: StatusSource,
        status: backend::NodeStatus,
        cx: &mut Context<Self>,
    ) {
        self.aim(&origin, &source, false, cx);
        self.connect_answered(origin, source, Ok(status), cx);
    }

    /// The request out is over, whatever it found; the attempt it was of ends at [`Session::let_go`].
    fn request_over(&mut self, cx: &mut Context<Self>) {
        self.connect = None;
        self.edit(
            |state| {
                state.connecting = false;
                state.reaching.clear();
                if state.connected {
                    state.endpoint = addressed(&state.connected_rpc);
                }
            },
            cx,
        );
    }

    fn aim(
        &mut self,
        origin: &str,
        source: &StatusSource,
        identifies: bool,
        cx: &mut Context<Self>,
    ) {
        self.attempt_choice = self
            .join_choice
            .as_ref()
            .filter(|(node, _)| node == origin)
            .map(|(_, verified)| *verified);
        let asks_the_one_in_hand = !identifies & self.confirms(origin);
        if !asks_the_one_in_hand {
            self.follow_unconfirmed(cx);
        }
        self.let_go(cx);
        self.edit(
            |state| {
                let pasted = backend::opens_as_written(&state.endpoint);
                if backend::has_address(origin) | !pasted {
                    state.endpoint = addressed(origin);
                }
                state.endpoint_error.clear();
                state.error.clear();
                state.connecting = true;
                state.reaching = origin.to_owned();
            },
            cx,
        );
        self.tried = Some(Tried {
            origin: origin.to_owned(),
            source: source.clone(),
            identifies,
            typed: self.state.endpoint.clone(),
            waits: !self.state.connected,
            way: Way::Shut,
            heard: None,
        });
        cx.emit(SessionEvent::Reaching);
        self.hear_reach(origin, cx);
    }

    #[cfg(feature = "reach")]
    fn hear_reach(&mut self, origin: &str, cx: &mut Context<Self>) {
        backend::reach::renew(origin);
        let Some(mut reaching) = backend::reach::reaching(origin) else {
            return;
        };
        let now = reaching.borrow_and_update().clone();
        let heard = cx.spawn(async move |this, cx| {
            while reaching.changed().await.is_ok() {
                let now = reaching.borrow_and_update().clone();
                if this
                    .update(cx, |this, cx| this.reach_moved(&now, cx))
                    .is_err()
                {
                    return;
                }
            }
        });
        let unreached = backend::reach::unreached(&now, &self.network_at(origin, cx), origin);
        self.edit(|state| state.unreached = unreached, cx);
        if let Some(tried) = &mut self.tried {
            tried.heard = Some(heard);
            if now == Reaching::Linked {
                tried.way = Way::Open;
            }
        }
    }

    #[cfg(not(feature = "reach"))]
    fn hear_reach(&mut self, _: &str, _: &mut Context<Self>) {}

    #[cfg(feature = "reach")]
    fn reach_moved(&mut self, now: &Reaching, cx: &mut Context<Self>) {
        let Some(tried) = &mut self.tried else {
            return;
        };
        tried.way = match *now == Reaching::Linked {
            true => Way::OpenedMeanwhile,
            false => Way::Shut,
        };
        let origin = tried.origin.clone();
        let unreached = backend::reach::unreached(now, &self.network_at(&origin, cx), &origin);
        self.edit(|state| state.unreached = unreached, cx);
        if backend::by_link::told(&origin).is_some() {
            return self.looked_up(&origin, now, cx);
        }
        if !self.state.connecting {
            self.take_up(cx);
        }
    }

    /// The attempt asked once more where its way opened since it last was, and nothing said; false
    /// where it did not, or the attempt does not wait.
    fn take_up(&mut self, cx: &mut Context<Self>) -> bool {
        let opened = (self.tried.as_ref())
            .is_some_and(|tried| tried.goes_on() && tried.way == Way::OpenedMeanwhile);
        if opened {
            self.again(cx);
        }
        opened
    }

    /// The reach of the attempt out, moved to `now` as the device's own would move it.
    #[cfg(all(feature = "reach", any(test, feature = "test-support")))]
    pub fn reach_moves(&mut self, now: &Reaching, cx: &mut Context<Self>) {
        if let Some(tried) = &mut self.tried {
            tried.heard = Some(Task::ready(()));
        }
        self.reach_moved(now, cx);
    }

    fn presume(&mut self, origin: &str, saved: backend::RecentEndpoint, cx: &mut Context<Self>) {
        let Some(genesis) = saved.genesis else {
            return;
        };
        let chain = crate::runtime::chain_named(&saved.network, &genesis);
        if self.elsewhere(origin, &chain, None, cx) {
            return;
        }
        let keyring = backend::keyring_of(saved.network.clone(), saved.founded, genesis);
        let Some(Ok(keyring)) = keyring.now_or_never() else {
            return;
        };
        let in_hand = self.takes_in_hand(origin, &saved, keyring, ComingIn::Done, cx);
        let Some((client, seat)) = in_hand else {
            return;
        };
        self.account
            .update(cx, |account, cx| account.open_device_key(cx));
        if !self.hand_runtime(&client, &seat, cx) {
            return;
        }
        cx.emit(SessionEvent::Connected {
            origin: origin.to_owned(),
        });
        self.account.update(cx, |account, cx| {
            if saved.signed_in {
                account.presume(cx);
            }
            account.resolve(cx);
        });
        self.confirming = true;
        self.edit(|state| state.link = Link::Unheard, cx);
        self.own_node_moved(cx);
        self.look_at_its_node(cx);
    }

    /// The network of the node `saved` at `origin` in hand as this device knows it, that node asked nothing yet: the
    /// client it is asked through, and its seat.
    fn takes_in_hand(
        &mut self,
        origin: &str,
        saved: &backend::RecentEndpoint,
        keyring: String,
        coming_in: ComingIn,
        cx: &mut Context<Self>,
    ) -> Option<(backend::RpcClient, backend::NetworkSeat)> {
        let genesis = saved.genesis?;
        let chain = crate::runtime::chain_named(&saved.network, &genesis);
        let network = saved.network.clone();
        let seat = self.keys.of(&chain, &network);
        let client = (self.reach.client)(&seat, origin);
        if let Some(kept_ms) = self.known.read(cx).get().block_time_at(origin) {
            client.presume_block_time(kept_ms);
        }
        let kept = self.attempt_choice.is_none_or(|verified| {
            (self.known.clone()).update(cx, |known, cx| known.verify(&chain, origin, verified, cx))
        });
        if !self.verifies_as_chosen(origin, kept, cx) {
            return None;
        }
        let other_chain = self.known.read(cx).get().shares_its_name(&chain);
        let taken = seat.clone();
        self.account.update(cx, |account, cx| {
            account.take_up(keyring, client.clone(), taken, coming_in, cx)
        });
        self.edit(
            |state| {
                state.connected_rpc = origin.to_owned();
                state.direct = None;
                if !backend::has_address(origin) {
                    state.endpoint.clear();
                }
                state.network = network.clone();
                state.founded = saved.founded;
                state.genesis = saved.genesis;
                state.chain = chain.clone();
                state.other_chain = other_chain;
                state.connected = true;
                state.link = Link::Connected;
            },
            cx,
        );
        Some((client, seat))
    }

    /// Whether an answer from `origin` is the first of the network in hand, taken up as this device
    /// last knew it.
    fn confirms(&self, origin: &str) -> bool {
        self.confirming & (self.state.connected_rpc == origin)
    }

    /// Follows the network in hand whose own first request is still out, as an attempt elsewhere
    /// takes that request's place.
    fn follow_unconfirmed(&mut self, cx: &mut Context<Self>) {
        let waits = self.confirming & self.follow.is_none();
        if let Some(tried) = self.tried.take_if(|_| waits) {
            self.source = Some(tried.source);
            self.start_follow(true, cx);
        }
    }

    fn unconfirmed(
        &mut self,
        source: StatusSource,
        error: noded_client::Error,
        cx: &mut Context<Self>,
    ) {
        self.let_go(cx);
        tracing::debug!(target: "ducktape::app", %error, "status not answered");
        self.lost(Link::after(&error), cx);
        if self.follow.is_none() {
            self.source = Some(source);
            self.start_follow(false, cx);
        }
    }

    fn confirmed(
        &mut self,
        origin: String,
        source: StatusSource,
        status: &backend::NodeStatus,
        cx: &mut Context<Self>,
    ) {
        self.confirming = false;
        let reached = backend::RecentEndpoint {
            url: origin,
            network: status.network.clone(),
            founded: status.time,
            genesis: Some(status.genesis),
            signed_in: false,
        };
        (self.known.clone()).update(cx, |known, cx| known.note(reached, None, cx));
        self.answers(cx);
        self.apply_status(status, cx);
        self.follow_roles(&status.roles, cx);
        if self.follow.is_none() {
            self.source = Some(source);
            self.start_follow(false, cx);
        }
    }

    fn connect_answered(
        &mut self,
        origin: String,
        source: StatusSource,
        answer: Result<backend::NodeStatus, noded_client::Error>,
        cx: &mut Context<Self>,
    ) {
        let _timed = timed();
        self.reached_for(cx);
        let confirms = self.confirms(&origin);
        match answer {
            Ok(status) => {
                self.let_go(cx);
                self.reached(origin, source, status, cx)
            }
            Err(noded_client::Error::Decode(refusal)) if confirms => {
                self.unreadable(origin, refusal.sentence, cx)
            }
            Err(error) if confirms => self.unconfirmed(source, error, cx),
            Err(error) => self.unanswered(origin, error, cx),
        }
    }

    fn reached(
        &mut self,
        origin: String,
        source: StatusSource,
        status: backend::NodeStatus,
        cx: &mut Context<Self>,
    ) {
        #[cfg(feature = "reach")]
        if let Some(why) = backend::by_link::is_another(&origin, &status.genesis) {
            if self.confirms(&origin) {
                self.disconnect(cx);
            }
            return self.connect_failed(&origin, why, cx);
        }
        #[cfg(feature = "reach")]
        self.known.update(cx, |known, cx| {
            known.answered(&origin, &status.identity, cx)
        });
        crate::perf::mark("connected");
        let as_presumed =
            (Some(status.genesis) == self.state.genesis) & (status.network == self.state.network);
        match (self.confirms(&origin), as_presumed) {
            (true, true) => return self.confirmed(origin, source, &status, cx),
            (true, false) => self.disconnect(cx),
            (false, _) => {}
        }
        let chain = crate::runtime::chain_of(&status);
        let answered = Some((source.clone(), status.clone()));
        if self.elsewhere(&origin, &chain, answered, cx) {
            return;
        }
        let keyring = backend::keyring_of(status.network.clone(), status.time, status.genesis);
        let knows_its_computers =
            (self.known.read(cx).get()).knows_the_computers_of(&status.genesis);
        let card = match knows_its_computers {
            true => std::future::ready(None).boxed_local(),
            false => (self.reach.card)(&origin),
        };
        let both = futures::future::join(keyring, card);
        let at = origin.clone();
        let bound = move |this: &mut Self, (keyring, card), cx: &mut Context<Self>| {
            this.keyring_bound(origin, source, status, (keyring, card), cx)
        };
        self.goes_on_with(&at, both, bound, cx);
    }

    /// Goes on `with` what `work` answers: at once where it does, else as the attempt for the node at `origin` still.
    fn goes_on_with<T: 'static>(
        &mut self,
        origin: &str,
        work: impl Future<Output = T> + 'static,
        with: impl FnOnce(&mut Self, T, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        let mut work = Box::pin(on_runtime(work));
        if let Some(answer) = work.as_mut().now_or_never() {
            return with(self, answer, cx);
        }
        self.edit(
            |state| {
                state.connecting = true;
                state.reaching = origin.to_owned();
            },
            cx,
        );
        self.connect = Some(spawn_on_runtime(cx, work, move |this, answer, cx| {
            this.reached_for(cx);
            with(this, answer, cx)
        }));
    }

    fn reached_for(&mut self, cx: &mut Context<Self>) {
        self.connect = None;
        self.edit(
            |state| {
                state.connecting = false;
                state.reaching.clear();
            },
            cx,
        );
    }

    fn keyring_bound(
        &mut self,
        origin: String,
        source: StatusSource,
        status: backend::NodeStatus,
        (keyring, card): (Result<String, Phrase>, Option<backend::Card>),
        cx: &mut Context<Self>,
    ) {
        let keyring = match keyring {
            Ok(keyring) => keyring,
            Err(error) => return self.connect_failed(&origin, error, cx),
        };
        let chain = crate::runtime::chain_of(&status);
        let network = status.network.clone();
        let seat = self.keys.of(&chain, &network);
        let client = (self.reach.client)(&seat, &origin);
        let reached = backend::RecentEndpoint {
            url: origin.clone(),
            network: network.clone(),
            founded: status.time,
            genesis: Some(status.genesis),
            signed_in: false,
        };
        let chosen = self.attempt_choice;
        let kept = (self.known.clone()).update(cx, |known, cx| known.note(reached, chosen, cx));
        if !self.verifies_as_chosen(&origin, kept, cx) {
            return;
        }
        if let Some(card) = card {
            let genesis = &status.genesis;
            (self.known.clone()).update(cx, |known, cx| known.hears(genesis, &card, cx));
        }
        self.attempt_choice = None;
        let known = self.known.read(cx).get();
        let signed_in = known.node(&origin).is_some_and(|node| node.signed_in);
        let other_chain = known.shares_its_name(&chain);
        let taken = seat.clone();
        let starts_afresh = self.account.update(cx, |account, cx| {
            account.take_up(keyring, client.clone(), taken, ComingIn::Done, cx)
        });
        self.confirming = false;
        self.edit(
            |state| {
                state.connected_rpc = origin.clone();
                state.direct = None;
                if !backend::has_address(&origin) {
                    state.endpoint.clear();
                }
                state.network = network.clone();
                state.founded = status.time;
                state.genesis = Some(status.genesis);
                state.chain = chain.clone();
                state.other_chain = other_chain;
                state.connected = true;
                state.link = Link::Connected;
            },
            cx,
        );
        self.apply_status(&status, cx);
        self.starts_views_over_after_a_long_silence();
        self.account
            .update(cx, |account, cx| account.open_device_key(cx));
        if !self.hand_runtime(&client, &seat, cx) {
            return;
        }
        cx.emit(SessionEvent::Connected { origin });
        let lands_on_its_desk = signed_in && starts_afresh;
        self.account.update(cx, |account, cx| {
            if lands_on_its_desk {
                account.presume(cx);
            }
            account.resolve(cx);
        });
        self.source = Some(source);
        self.start_follow(false, cx);
    }

    fn unreadable(&mut self, origin: String, sentence: String, cx: &mut Context<Self>) {
        self.disconnect(cx);
        let who = self.who(&origin, cx);
        let unread = phrase!(who_answered_in_way_this, who, sentence);
        self.connect_failed(&origin, unread, cx);
    }

    /// The request of the attempt for the node at `origin` ended with no status: asked once more
    /// where the way opened meanwhile, else said, and the attempt over unless it waits.
    fn unanswered(&mut self, origin: String, error: noded_client::Error, cx: &mut Context<Self>) {
        let silent = error.unanswered();
        if silent && self.take_up(cx) {
            return;
        }
        let said = match silent & !backend::has_address(&origin) {
            true => self.missed(&origin, &error, cx),
            false => backend::connect_error(&self.who(&origin, cx), &error),
        };
        let goes_on = silent && self.tried.as_ref().is_some_and(Tried::goes_on);
        if !goes_on {
            self.let_go(cx);
        }
        self.connect_failed(&origin, said, cx);
    }

    /// Why the node at `origin`, which has no address, did not answer: what its reach says, `error`
    /// where its link is open, or that nothing has come while it is still under way.
    fn missed(&self, origin: &str, error: &noded_client::Error, cx: &gpui_kit::App) -> Phrase {
        if !self.state.unreached.is_empty() {
            return self.state.unreached.clone();
        }
        let who = self.who(origin, cx);
        let device = crate::contract::os().facts().device_noun;
        let linked = (self.tried.as_ref()).is_some_and(|tried| tried.way != Way::Shut);
        if linked {
            return phrase!(this_device_is_linked_to, device, who, why = error.why());
        }
        match self.tried.as_ref().is_some_and(Tried::goes_on) {
            true => phrase!(who_has_not_answered_and_is_tried_on, who, device),
            false => phrase!(who_has_not_answered_yet, who),
        }
    }

    #[cfg(feature = "reach")]
    fn network_at(&self, origin: &str, cx: &gpui_kit::App) -> Phrase {
        self.known.read(cx).get().network_at(origin)
    }

    fn who(&self, origin: &str, cx: &gpui_kit::App) -> Phrase {
        if !backend::has_address(origin) {
            return self.known.read(cx).get().named(origin);
        }
        let address = address_now(origin);
        let host = host_of(&address);
        Phrase::as_is(
            (self.known.read(cx).get().node(origin))
                .filter(|entry| !entry.network.is_empty())
                .map_or_else(
                    || host.to_owned(),
                    |entry| format!("{} ({host})", entry.network),
                ),
        )
    }

    fn connect_failed(&mut self, origin: &str, error: Phrase, cx: &mut Context<Self>) {
        let said = error.clone();
        self.edit(
            |state| match state.connected {
                true => state.endpoint = addressed(&state.connected_rpc),
                false => state.error = error,
            },
            cx,
        );
        cx.emit(SessionEvent::NotReached {
            origin: origin.to_owned(),
            said,
        });
    }

    /// The poll's answer: a status, or none.
    pub fn status_answered(
        &mut self,
        answer: Result<backend::NodeStatus, noded_client::Error>,
        cx: &mut Context<Self>,
    ) {
        let _timed = timed();
        match answer {
            Ok(status) if self.confirming => {
                let origin = self.state.connected_rpc.clone();
                let tried = self.tried.as_ref();
                let asked_twice =
                    tried.is_some_and(|tried| !tried.identifies & (tried.origin == origin));
                if asked_twice {
                    self.reached_for(cx);
                    self.let_go(cx);
                }
                if let Some(source) = self.source.clone() {
                    self.reached(origin, source, status, cx);
                }
            }
            Ok(status) => {
                self.answers(cx);
                let moved =
                    i64::try_from(status.height).unwrap_or(-1) != self.chain.read(cx).height;
                self.apply_status(&status, cx);
                self.follow_roles(&status.roles, cx);
                let hands_the_moved_head = moved && self.hands_runtime;
                if hands_the_moved_head {
                    self.network.head_reached(status.height);
                }
                if moved {
                    self.account
                        .update(cx, |account, cx| account.resolve_unanswered(cx));
                }
            }
            Err(noded_client::Error::Decode(refusal)) => {
                let origin = self.state.connected_rpc.clone();
                self.unreadable(origin, refusal.sentence, cx);
            }
            Err(error) => {
                tracing::debug!(target: "ducktape::app", %error, "status not answered");
                self.lost(Link::after(&error), cx);
            }
        }
    }

    fn apply_status(&mut self, status: &backend::NodeStatus, cx: &mut Context<Self>) {
        let height = i64::try_from(status.height).unwrap_or(-1);
        let now = notify::wall();
        self.known.update(cx, |known, cx| {
            known.note_block_time(&status.genesis, status.block_time_ms, cx);
            let answers_now = None;
            known.note_answered(&status.genesis, answers_now, cx);
        });
        let status = status.clone();
        let next = Chain {
            height,
            node: Some(status),
            heard: now,
        };
        self.chain.update(cx, |chain, cx| chain.set(next, cx));
        if let Some((connection, picture)) = self.mark_before_the_status.take() {
            self.network_mark(connection, picture, cx);
        }
        if let Some((connection, words)) = self.words_before_the_status.take() {
            self.network_words(connection, words, cx);
        }
    }

    fn start_follow(&mut self, ask_first: bool, cx: &mut Context<Self>) {
        if self.source.is_none() {
            return;
        }
        if ask_first {
            self.ask_status(cx);
        }
        let heads = (self.reach.heads)(&self.state.connected_rpc);
        self.follow = Some(cx.spawn(async move |this, cx| {
            on_runtime(async move {
                let mut heard = heads();
                while let Some(item) = heard.next().await {
                    let told = this.update(cx, |this, cx| match item {
                        Ok(head) => this.head_heard(head, cx),
                        Err(error) => this.heads_lost(error, cx),
                    });
                    if told.is_err() {
                        return;
                    }
                }
                let _ = this.update(cx, |this, cx| this.heads_ended(cx));
            })
            .await
        }));
        self.hear_card(cx);
        self.follow_access(cx);
        self.follow_direct(cx);
    }

    /// The network's card as its node has it now: the introducers it lists may have changed, and who runs it.
    fn hear_card(&mut self, cx: &mut Context<Self>) {
        let Some(genesis) = self.state.genesis else {
            return;
        };
        let card = (self.reach.card)(&self.state.connected_rpc);
        self.card = Some(spawn_on_runtime(cx, card, move |this, card, cx| {
            this.card = None;
            if let Some(card) = card {
                this.known
                    .update(cx, |known, cx| known.hears(&genesis, &card, cx));
                this.vouch(cx);
            }
        }));
    }

    /// What brings another device of this account's person here: the link that has it show its code at once, where one
    /// leads into the network, else an address that opens on it too. Never the access info, since the computers turn
    /// down a device that no account holds and no invite vouches for.
    pub fn brings_a_device(&self) -> Option<Brings> {
        let url = &self.state.connected_rpc;
        let brings = |by| move |opens| Brings { opens, by };
        let link = backend::link_of_a_device(url).map(brings(LeadBy::Link));
        let address = || backend::address_of_a_device(&backend::networks(), url);
        link.or_else(|| address().map(brings(LeadBy::Address)))
    }

    pub fn joined_by(&self) -> Option<String> {
        let url = &self.state.connected_rpc;
        let is_told = self.state.direct != Some(Direct::Opening);
        let is_an_address = !url.is_empty() && backend::has_address(url);
        let by_address = (is_told && is_an_address).then(|| address_now(url));
        self.access_reached().or(by_address)
    }

    #[cfg(not(feature = "reach"))]
    fn access_reached(&self) -> Option<String> {
        None
    }

    #[cfg(feature = "reach")]
    fn access_reached(&self) -> Option<String> {
        if self.state.direct != Some(Direct::Open) {
            return None;
        }
        let link = backend::link_of_a_device(&self.state.connected_rpc);
        link.or_else(|| Some(self.access_known()?.write()))
    }

    /// The access info that this device reached the node in hand by, else what that node says of itself.
    #[cfg(feature = "reach")]
    fn access_known(&self) -> Option<Pass> {
        let held = || {
            let mut held = backend::held_access().into_iter();
            let reached = held.find(|held| held.url == self.state.connected_rpc)?;
            Some(reached.pass)
        };
        held().or_else(|| self.pass.clone())
    }

    #[cfg(not(feature = "reach"))]
    fn follow_direct(&mut self, _: &mut Context<Self>) {}

    #[cfg(feature = "reach")]
    fn follow_direct(&mut self, cx: &mut Context<Self>) {
        let url = self.state.connected_rpc.clone();
        let Some(mut reaching) = backend::reach::reaching(&url) else {
            self.direct = None;
            self.edit(|state| state.direct = None, cx);
            return;
        };
        let now = reaching.borrow_and_update().clone();
        self.direct_moved(&now, cx);
        self.direct = Some(cx.spawn(async move |this, cx| {
            while reaching.changed().await.is_ok() {
                let now = reaching.borrow_and_update().clone();
                let told = this.update(cx, |this, cx| this.direct_moved(&now, cx));
                if told.is_err() {
                    return;
                }
            }
            let _ = this.update(cx, |this, cx| {
                let next = backend::reach::reaching(&url);
                let ended = next.is_some_and(|next| next.same_channel(&reaching));
                if !ended {
                    this.follow_direct(cx);
                }
            });
        }));
    }

    #[cfg(feature = "reach")]
    pub(super) fn direct_moved(&mut self, now: &Reaching, cx: &mut Context<Self>) {
        if *now == Reaching::Linked {
            self.is_linked();
        }
        if self.is_outside(cx) {
            return self.outside_moved(now, cx);
        }
        if *now == Reaching::Named {
            return self.turned_out(cx);
        }
        let network = self.network_at(&self.state.connected_rpc, cx);
        let direct = Some(Direct::of(now, &network, &self.state.connected_rpc));
        let moved = self.edit(|state| state.direct = direct, cx);
        let is_explained_by_it =
            matches!(&self.state.link, Link::Away(known) if *known != Silence::Offline);
        if is_explained_by_it {
            let link = self.explained(Link::Away(Silence::Unexplained), cx);
            self.edit(|state| state.link = link, cx);
        }
        if moved {
            self.hear_door(cx);
        }
        let has_come_to_an_end = moved && *now != Reaching::Seeking;
        if has_come_to_an_end {
            self.asks_where = None;
            self.vouch(cx);
        }
    }

    #[cfg(not(feature = "reach"))]
    pub fn hear_door(&mut self, _: &mut Context<Self>) {}

    #[cfg(feature = "reach")]
    pub fn hear_door(&mut self, cx: &mut Context<Self>) {
        if self.state.direct != Some(Direct::Open) {
            return;
        }
        let url = self.state.connected_rpc.clone();
        let answer = (self.reach.door)(&url);
        self.door = Some(spawn_on_runtime(cx, answer, move |this, answer, cx| {
            this.door = None;
            if let Ok(door) = answer {
                backend::note_door(&url, door.as_ref(), notify::wall());
                this.known.update(cx, |known, cx| known.reread(cx));
            }
        }));
    }

    #[cfg(not(feature = "reach"))]
    fn follow_access(&mut self, _: &mut Context<Self>) {}

    #[cfg(feature = "reach")]
    fn follow_access(&mut self, cx: &mut Context<Self>) {
        let access = (self.reach.access)(&self.state.connected_rpc);
        self.access = Some(cx.spawn(async move |this, cx| {
            let mut after = None;
            loop {
                let heard = on_runtime(access(after)).await;
                let pass = heard.ok().and_then(|text| Pass::read(&text).ok());
                let Some(pass) = pass else {
                    let _ = this.update(cx, |this, _| this.access = None);
                    return;
                };
                let is_anew = after.replace(pass.signed.access.sequence).is_some();
                let told = this.update(cx, |this, cx| {
                    this.access_heard(pass, cx);
                    if is_anew {
                        this.hear_card(cx);
                    }
                });
                if told.is_err() {
                    return;
                }
            }
        }));
    }

    #[cfg(feature = "reach")]
    fn access_heard(&mut self, pass: Pass, cx: &mut Context<Self>) {
        self.pass = Some(pass.clone());
        cx.notify();
        if backend::note_access(&self.state.connected_rpc, pass) {
            self.known.update(cx, |known, cx| known.reread(cx));
            self.follow_direct(cx);
        }
        self.vouch(cx);
    }

    #[cfg(not(feature = "reach"))]
    fn vouch(&mut self, _: &mut Context<Self>) {}

    #[cfg(feature = "reach")]
    fn vouch(&mut self, cx: &mut Context<Self>) {
        let seat = self.keys.of(&self.state.chain, &self.state.network);
        let backend::KeySeat::Open(key) = seat.key_seat() else {
            return;
        };
        self.asks_where_it_is(&seat, &key, cx);
        if self.asks_to_be_let_in(&seat, &key, cx) {
            return;
        }
        let nodes = (self.known.read(cx).get()).unvouched(seat.chain(), &key);
        let is_under_way =
            (self.vouching.as_ref()).is_some_and(|out| out.key == key && out.nodes == nodes);
        if is_under_way {
            return;
        }
        self.vouching = None;
        if nodes.is_empty() {
            return;
        }
        let asked = nodes.clone();
        let signs = cx.spawn(async move |this, cx| {
            let signed = async move {
                let signer = seat.seated_signer().ok()?;
                let halo = backend::reach::key()?;
                let mut words = Vec::new();
                for (url, node) in asked {
                    words.push((url, backend::reach::vouched(&signer, &node).await?));
                }
                Some((words, halo))
            };
            let signed = on_runtime(signed).await;
            let _ = this.update(cx, |this, cx| {
                this.vouching = None;
                let (words, halo) = signed.unwrap_or_default();
                for (url, word) in words {
                    backend::note_proof(&url, word, halo);
                }
                this.known.update(cx, |known, cx| known.reread(cx));
            });
        });
        self.vouching = Some(Vouching {
            key,
            nodes,
            _signs: signs,
        });
    }

    fn head_heard(&mut self, head: noded_client::wire::Head, cx: &mut Context<Self>) {
        let was_lost = self.answers(cx);
        let height = i64::try_from(head.height).unwrap_or(-1);
        let now = notify::wall();
        let moved = self.chain.update(cx, |chain, cx| {
            let moved = height != chain.height;
            let node = chain.node.clone().map(|node| backend::NodeStatus {
                height: head.height,
                tip: head.id,
                ..node
            });
            let next = Chain {
                height,
                node,
                heard: now,
            };
            chain.set(next, cx);
            moved
        });
        let hands_the_moved_head = moved && self.hands_runtime;
        if hands_the_moved_head {
            self.network.head_reached(head.height);
        }
        if moved {
            self.account
                .update(cx, |account, cx| account.resolve_unanswered(cx));
        }
        let asks = was_lost || self.confirming;
        if asks {
            self.ask_status(cx);
        }
        let follows_access_again = was_lost && self.access.is_none();
        if follows_access_again {
            self.follow_access(cx);
        }
    }

    fn heads_lost(&mut self, error: noded_client::Error, cx: &mut Context<Self>) {
        tracing::debug!(target: "ducktape::app", %error, "heads not heard");
        self.lost(Link::after(&error), cx);
    }

    fn heads_ended(&mut self, cx: &mut Context<Self>) {
        let why = self.state.link.lost().unwrap_or(STOPPED);
        self.lost(Link::Disconnected(why), cx);
    }

    fn lost(&mut self, link: Link, cx: &mut Context<Self>) {
        self.falls_silent(cx);
        let in_hand = self.state.connected;
        if in_hand {
            let link = self.own_node(cx).map_or(link, Link::Down);
            let was_offline = self.state.link == Link::Away(Silence::Offline);
            let is_back_online = was_offline && link == Link::Away(Silence::Unexplained);
            let link = match self.explained(link, cx) {
                Link::Away(Silence::Unexplained) if self.was_asked_since_it_fell_silent() => {
                    Link::Away(self.asked_again_in_vain(cx))
                }
                link => link,
            };
            self.edit(|state| state.link = link, cx);
            if is_back_online {
                (self.reach.links_may_have_ended)();
            }
            self.look_at_its_node(cx);
        }
    }

    fn was_asked_since_it_fell_silent(&self) -> bool {
        match &self.state.link {
            Link::Unheard => true,
            Link::Away(silence) => *silence != Silence::Offline,
            Link::Connected | Link::Disconnected(_) | Link::Unled(_) | Link::Down(_) => false,
        }
    }

    fn asked_again_in_vain(&self, cx: &gpui_kit::App) -> Silence {
        let last = self.last_reply(Responder::Network, cx);
        last.map_or(Silence::Unexplained, Silence::Unanswered)
    }

    /// `link` with why the node is silent, as this device's own way to it tells that.
    fn explained(&self, link: Link, cx: &gpui_kit::App) -> Link {
        match link {
            Link::Away(Silence::Unexplained) => {
                Link::Away(self.silence(self.state.direct.as_ref(), cx))
            }
            link => link,
        }
    }

    /// Why the node is silent, as this device's `direct` way to it tells that: what it came to last stands while it is
    /// tried again.
    fn silence(&self, direct: Option<&Direct>, cx: &gpui_kit::App) -> Silence {
        let known = self
            .state
            .link
            .silence()
            .filter(|known| **known != Silence::Offline);
        match direct {
            Some(Direct::Absent) => Silence::Absent {
                answered: self.last_reply(Responder::Computer(None), cx),
            },
            Some(Direct::Barred) => Silence::Barred,
            Some(Direct::Unlisted) => Silence::Unlisted,
            Some(Direct::Opening) => known.cloned().unwrap_or_default(),
            Some(Direct::Open | Direct::Offline | Direct::Failed(_)) | None => known
                .filter(|known| matches!(known, Silence::Unanswered(_)))
                .cloned()
                .unwrap_or_default(),
        }
    }

    fn last_reply(&self, by_another: Responder, cx: &gpui_kit::App) -> Option<LastReply> {
        let at = self.last_answered(cx)?;
        let status = self.chain.read(cx).node.as_ref();
        let answered = |member: &&OnlyMember| status.is_some_and(|it| it.identity == member.key);
        let only = self.only_member.as_ref().filter(answered);
        let by = only.map_or(by_another, |member| {
            Responder::Computer(member.name.clone())
        });
        Some(LastReply { at, by })
    }

    /// The wall second the node in hand last answered this device: in this run of the app, else as the one before left it.
    fn last_answered(&self, cx: &gpui_kit::App) -> Option<i64> {
        let heard = Some(self.chain.read(cx).heard).filter(|heard| *heard > 0);
        heard.or_else(|| self.known.read(cx).get().answered(&self.state.genesis?))
    }

    /// The node was heard, which overrules what was known of it: whether it had been lost.
    fn answers(&mut self, cx: &mut Context<Self>) -> bool {
        let was_lost = self.state.link.is_away();
        self.edit(|state| state.link = Link::Connected, cx);
        if was_lost {
            self.look_at_its_node(cx);
        }
        if self.starts_views_over_after_a_long_silence() {
            self.network.deployments_checked();
            self.account.update(cx, |account, cx| account.resolve(cx));
        }
        was_lost
    }

    fn falls_silent(&mut self, cx: &mut Context<Self>) {
        let last_heard = self.chain.read(cx).heard;
        let was_heard = self.state.connected && last_heard > 0;
        if was_heard {
            self.silent_since.get_or_insert(last_heard);
            self.keeps_when_it_answered(cx);
        }
    }

    /// Kept on the device for a run of the app that may not hear the node: as the node falls silent, and as the app goes.
    pub fn keeps_when_it_answered(&self, cx: &mut Context<Self>) {
        let heard = self.chain.read(cx).heard;
        let Some(genesis) = self.state.genesis.filter(|_| heard > 0) else {
            return;
        };
        (self.known).update(cx, |known, cx| {
            known.note_answered(&genesis, Some(heard), cx)
        });
    }

    fn starts_views_over_after_a_long_silence(&mut self) -> bool {
        let Some(since) = self.silent_since.take() else {
            return false;
        };
        let now = notify::wall();
        let was_long = now - since >= VIEWS_START_OVER_AFTER_SECONDS;
        let starts_over = was_long && self.hands_runtime;
        if starts_over {
            self.network.views_start_over();
        }
        starts_over
    }

    /// A node something else keeps tells nobody that it came up or went down, so it is read as its answers come or stop.
    fn look_at_its_node(&self, cx: &mut Context<Self>) {
        let is_here = noded_client::endpoint::is_on_this_computer(&self.state.connected_rpc);
        if !is_here {
            return;
        }
        if let Some(nodes) = LocalNodes::of(cx) {
            nodes.update(cx, |nodes, cx| nodes.look(cx));
        }
    }

    fn network_in_hand(&self) -> (String, u64) {
        (self.state.network.clone(), self.state.founded)
    }

    fn own_node(&self, cx: &gpui_kit::App) -> Option<Down> {
        let nodes = LocalNodes::of(cx)?;
        (nodes.read(cx)).down(&self.state.connected_rpc, &self.network_in_hand())
    }

    /// How this computer's node is says why the network does not answer. One not heard yet may have run all along while
    /// the app starts it, so that start says nothing of it.
    fn own_node_moved(&mut self, cx: &mut Context<Self>) {
        let own_node = self.own_node(cx);
        let is_told = match &self.state.link {
            Link::Connected => false,
            Link::Unheard => !matches!(own_node, Some(Down::Starting(_))),
            Link::Away(_) | Link::Disconnected(_) | Link::Unled(_) | Link::Down(_) => true,
        };
        if !(self.state.connected && is_told) {
            return;
        }
        let was_down = matches!(self.state.link, Link::Down(_));
        match own_node {
            Some(down) => {
                self.edit(|state| state.link = Link::Down(down), cx);
            }
            None if was_down => self.start_follow(true, cx),
            None => {}
        }
    }

    /// That this device is offline stands until an ask says otherwise.
    fn reach_again(&mut self, cx: &mut Context<Self>) {
        #[cfg(feature = "reach")]
        {
            self.letting_in = None;
            backend::reach::renew(&self.state.connected_rpc);
        }
        if self.state.link != Link::Away(Silence::Offline) {
            let link = self.explained(Link::Away(Silence::Unexplained), cx);
            self.edit(|state| state.link = link, cx);
        }
        self.start_follow(true, cx);
    }

    fn bring_back_its_node(&self, cx: &mut Context<Self>) {
        let Some(nodes) = LocalNodes::of(cx) else {
            return;
        };
        let network = self.network_in_hand();
        nodes.update(cx, |nodes, cx| {
            nodes.bring_back_at(&self.state.connected_rpc, &network, cx)
        });
    }

    pub(super) fn ask_status(&mut self, cx: &mut Context<Self>) {
        let Some(source) = self.source.clone() else {
            return;
        };
        if self.asking.is_some() {
            return;
        }
        self.asking = Some(spawn_on_runtime(cx, source(), |this, answer, cx| {
            this.asking = None;
            this.status_read(answer, cx);
        }));
    }

    fn newest(&self, status: backend::NodeStatus, cx: &mut Context<Self>) -> backend::NodeStatus {
        let chain = self.chain.read(cx);
        let headed = chain
            .node
            .as_ref()
            .filter(|node| node.height > status.height);
        match headed {
            Some(node) => backend::NodeStatus {
                height: node.height,
                tip: node.tip,
                ..status
            },
            None => status,
        }
    }

    fn status_read(
        &mut self,
        answer: Result<backend::NodeStatus, noded_client::Error>,
        cx: &mut Context<Self>,
    ) {
        match answer {
            Ok(status) if self.confirming => self.status_answered(Ok(status), cx),
            Ok(status) => {
                let status = self.newest(status, cx);
                self.apply_status(&status, cx);
                self.follow_roles(&status.roles, cx);
            }
            Err(noded_client::Error::Decode(refusal)) => {
                let origin = self.state.connected_rpc.clone();
                self.unreadable(origin, refusal.sentence, cx);
            }
            Err(error) => {
                tracing::debug!(target: "ducktape::app", %error, "status not answered");
            }
        }
    }

    /// The app's phase moved (`Signal::Lifecycle`): in the background the
    /// status poll stops (the node is not asked while nothing is shown);
    /// coming to the front asks at once and polls on. The connections kept to
    /// ask over are let go both times: none is pinged from behind, and one
    /// made there may have ended while the OS held the app still.
    pub fn lifecycle(&mut self, phase: gpui_kit::AppLifecyclePhase, cx: &mut Context<Self>) {
        use gpui_kit::AppLifecyclePhase::{Background, Foreground};
        let resumes = self.state.connected && self.follow.is_none();
        match phase {
            Background => {
                self.falls_silent(cx);
                self.follow = None;
                self.access = None;
                self.card = None;
                self.asking = None;
                self.heard.clear();
                self.connects_anew();
            }
            Foreground if resumes => {
                self.connects_anew();
                (self.reach.links_may_have_ended)();
                self.start_follow(true, cx);
                if let (Some(roles), Some(client)) = (self.armed.clone(), self.client.clone()) {
                    client.heard_roles(&roles);
                    self.hear_writes(&client, &roles, cx);
                }
                if self.hands_runtime {
                    self.network.deployments_checked();
                    self.account.update(cx, |account, cx| account.resolve(cx));
                }
            }
            _ => {}
        }
    }

    pub fn computer_woke(&self) {
        if let Some(client) = &self.client {
            client.way_lost();
        }
        self.network.live_way_lost();
        (self.reach.links_may_have_ended)();
    }

    /// Lets go of the connections kept to ask the node over (`Client::connects_anew`).
    fn connects_anew(&self) {
        if let Some(client) = &self.client {
            client.connects_anew();
        }
    }

    pub fn poll_now(&mut self, cx: &mut Context<Self>) {
        let _timed = timed();
        if !self.state.connected {
            return;
        }
        #[cfg(feature = "reach")]
        if self.is_outside(cx) {
            return self.tries_again_from_outside(cx);
        }
        match self.state.link {
            Link::Down(_) => self.bring_back_its_node(cx),
            Link::Connected | Link::Unheard => self.start_follow(true, cx),
            Link::Away(_) | Link::Disconnected(_) | Link::Unled(_) => self.reach_again(cx),
        }
    }

    /// Off every network: the Connect screen, nothing of the last network
    /// kept.
    pub fn disconnect(&mut self, cx: &mut Context<Self>) {
        let _timed = timed();
        self.keeps_when_it_answered(cx);
        self.connect = None;
        self.asks_its_node_nothing();
        self.silent_since = None;
        self.let_go(cx);
        self.confirming = false;
        let one_is_in_hand = self.state.connected;
        self.edit(
            |state| {
                state.connected = false;
                state.connecting = false;
                state.reaching.clear();
                state.link = Link::Connected;
                state.connected_rpc.clear();
                state.network.clear();
                state.founded = 0;
                state.genesis = None;
                state.chain.clear();
                state.other_chain = false;
                state.direct = None;
            },
            cx,
        );
        self.account
            .update(cx, |account, cx| account.leave_network(cx));
        self.chain.update(cx, |chain, cx| {
            let gone = Chain {
                node: None,
                ..chain.clone()
            };
            chain.set(gone, cx);
        });
        self.screen
            .update(cx, |screen, cx| screen.set(Screen::Connect, cx));
        self.takes_its_views_off();
        if one_is_in_hand {
            cx.emit(SessionEvent::LeftNetwork);
        }
    }

    /// Whatever is asked of the node in hand, or waited for from it, is over.
    fn asks_its_node_nothing(&mut self) {
        self.follow = None;
        self.access = None;
        self.card = None;
        self.asks_ways = None;
        self.asks_its_end = None;
        self.only_member = None;
        #[cfg(feature = "reach")]
        {
            self.vouching = None;
            self.letting_in = None;
            self.asks_where = None;
            self.pass = None;
            self.direct = None;
            self.door = None;
        }
        self.asking = None;
        self.source = None;
    }

    /// The views are on no node from here on.
    fn takes_its_views_off(&mut self) {
        if self.hands_runtime {
            self.network.disconnected();
        }
        self.heard.clear();
        self.readers.clear();
        self.to_hand = None;
        self.client = None;
        self.armed = None;
        self.roster.clear();
    }

    /// Another node from the switcher: reached first, and only once it
    /// answers does the console leave the network in hand (`connect_failed`
    /// leaves everything as it was). False when it is the node in hand already.
    pub fn switch(&mut self, origin: String, cx: &mut Context<Self>) -> bool {
        if origin == self.state.connected_rpc && !self.state.connecting {
            return false;
        }
        self.connect(origin, cx);
        true
    }

    /// As `switch`, to what a person typed ([`Session::typed`]): while the node in hand does not
    /// answer there, another one may.
    pub fn switch_typed(&mut self, typed: Typed, cx: &mut Context<Self>) -> bool {
        let (origin, source) = typed.asked(&self.reach);
        if self.state.answers_at(&origin) {
            return false;
        }
        self.connect_through(origin, source, cx);
        true
    }

    /// A node taken off this device, and the attempt to reach it over: its answer does not bring it back.
    pub fn forget(&mut self, url: &str, cx: &mut Context<Self>) {
        let _timed = timed();
        self.reach_no_more(url, cx);
        (self.known.clone()).update(cx, |known, cx| known.forget(url, cx));
    }

    fn reach_no_more(&mut self, url: &str, cx: &mut Context<Self>) {
        let in_hand = self.state.connected_rpc == url;
        let asked = self.state.reaching == url;
        let tried = self.tried.as_ref().is_some_and(|it| it.origin == url);
        let reached_for = (asked | tried) & !in_hand;
        if reached_for {
            self.request_over(cx);
            self.let_go(cx);
        }
    }

    /// Off `network` when it is the one in hand, and any attempt to reach one of its `nodes` over; whether it was in hand.
    pub fn leave_network(
        &mut self,
        network: &NetworkPlace,
        nodes: &[String],
        cx: &mut Context<Self>,
    ) -> bool {
        let at_a_node_of_it = nodes.contains(&self.state.connected_rpc);
        let on_it = at_a_node_of_it | self.state.is_on(network);
        if on_it {
            self.disconnect(cx);
        }
        for node in nodes {
            self.reach_no_more(node, cx);
        }
        on_it
    }

    /// The network `node` is of taken off this device with every node of it, left first when it is the one in hand.
    pub fn forget_network(&mut self, node: &str, cx: &mut Context<Self>) {
        let known = self.known.clone();
        let networks = super::known_networks(&known.read(cx).get().networks);
        let Some(network) = networks.into_iter().find(|network| network.holds(node)) else {
            return;
        };
        let nodes = network.urls();
        self.leave_network(&network.place(), &nodes, cx);
        known.update(cx, |known, cx| known.forget_all(&nodes, cx));
    }

    /// A failure said under the address field (a window that would not
    /// open, `shell/windows.rs`).
    pub fn note_error(&mut self, error: Phrase, cx: &mut Context<Self>) {
        self.edit(|state| state.error = error, cx);
    }

    /// The chain, account and screen the session writes, for a test to read.
    #[cfg(any(test, feature = "test-support"))]
    pub fn parts(&self) -> (Entity<Chain>, Entity<Account>, Entity<Slice<Screen>>) {
        (
            self.chain.clone(),
            self.account.clone(),
            self.screen.clone(),
        )
    }

    pub(super) fn network_mark(
        &mut self,
        connection: u64,
        picture: Option<[u8; 32]>,
        cx: &mut Context<Self>,
    ) {
        if !self.network.still_connected(connection) {
            return;
        }
        let Some(node) = &self.chain.read(cx).node else {
            self.mark_before_the_status = Some((connection, picture));
            return;
        };
        let genesis = node.genesis;
        self.known.update(cx, |known, cx| {
            known.wears(Wearer::Network(genesis), &self.network, picture, cx)
        });
    }

    pub(super) fn network_words(
        &mut self,
        connection: u64,
        words: NetworkWords,
        cx: &mut Context<Self>,
    ) {
        if !self.network.still_connected(connection) {
            return;
        }
        let Some(node) = &self.chain.read(cx).node else {
            self.words_before_the_status = Some((connection, words));
            return;
        };
        let genesis = node.genesis;
        (self.known).update(cx, |known, cx| known.says(&genesis, words, cx));
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn known(&self) -> Entity<Known> {
        self.known.clone()
    }

    /// `--live`: a node already reached at `origin`, whose `status` is in
    /// hand: what `connect_answered` leaves, less the network taken up on
    /// this device (no keyring, no recent-nodes entry; the runtime's
    /// roster is the caller's), and the poll started.
    #[cfg(debug_assertions)]
    pub fn live(
        &mut self,
        origin: String,
        status: &backend::NodeStatus,
        chain: String,
        cx: &mut Context<Self>,
    ) {
        let verified = self.known.read(cx).get().verifies(&origin);
        self.edit(
            |state| {
                state.endpoint = origin.clone();
                state.verify_everything = verified;
                state.join_verify = verified;
                state.connected_rpc = origin.clone();
                state.network = status.network.clone();
                state.founded = status.time;
                state.genesis = Some(status.genesis);
                state.chain = chain.clone();
                state.connected = true;
            },
            cx,
        );
        self.apply_status(status, cx);
        self.source = Some((self.reach.status)(&origin));
        self.start_follow(false, cx);
    }

    /// The state a test starts from.
    #[cfg(any(test, feature = "test-support"))]
    pub fn seed(&mut self, state: SessionState, cx: &mut Context<Self>) {
        self.edit(|current| *current = state, cx);
    }

    /// A test's session on a node already reached, polling `source`: what
    /// `connect_answered` leaves, without the network taken up on this
    /// device (its keyring, its recent-nodes entry, the runtime's roster).
    #[cfg(any(test, feature = "test-support"))]
    pub fn seed_connected(
        &mut self,
        state: SessionState,
        source: StatusSource,
        cx: &mut Context<Self>,
    ) {
        self.seed(state, cx);
        self.source = Some(source);
        self.start_follow(false, cx);
    }
}

#[cfg(test)]
mod verification_tests {
    use super::*;
    use gpui_kit::TestAppContext;

    #[gpui_kit::test]
    fn join_verification_stays_with_its_attempt_and_only_changes_its_saved_node(
        cx: &mut TestAppContext,
    ) {
        let session = cx.update(super::super::tests::session);
        let chain = &crate::runtime::chain_named("verification-attempt-test", &[1; 32]);
        let origin = "http://127.0.0.1:1";
        let other = "http://127.0.0.1:2";
        let (source, _) = super::super::tests::source(|_| {
            Err(noded_client::Error::Unreachable(noded_client::words::own(
                "test status",
            )))
        });
        session.update(cx, |session, cx| {
            session.set_endpoint(origin.into(), cx);
            assert!(!session.get().join_verify);
            session.set_join_verification(true, cx);
            session.set_endpoint(format!("{origin}/"), cx);
            assert!(session.get().join_verify);
            session.connect_through(origin.into(), source, cx);
            session.set_endpoint(other.into(), cx);
            session.set_join_verification(false, cx);
            assert_eq!(session.attempt_choice, Some(true));
            let reached = backend::RecentEndpoint {
                url: origin.into(),
                network: "verification-attempt-test".into(),
                genesis: Some([1; 32]),
                ..Default::default()
            };
            let chosen = session.attempt_choice;
            let kept =
                (session.known.clone()).update(cx, |known, cx| known.note(reached, chosen, cx));
            assert!(session.verifies_as_chosen(origin, kept, cx));
            session.connect = None;
            assert!(session.get().verify_everything);
            assert!(!session.get().join_verify);
            assert!(backend::load_verification(chain, origin));
            assert!(!backend::load_verification(chain, other));
            session.edit(
                |state| {
                    state.connecting = false;
                    state.reaching.clear();
                    state.connected = true;
                    state.connected_rpc = origin.into();
                    state.chain = chain.to_owned();
                },
                cx,
            );
            session.set_verification(false, cx);
            assert!(!backend::load_verification(chain, origin));
            assert!(!session.get().verify_everything);
        });
    }
}

#[cfg(test)]
mod mark_tests {
    use super::*;
    use crate::render::{KeptPicture, Worn};
    use gpui_kit::TestAppContext;

    #[gpui_kit::test]
    fn the_picture_a_network_names_for_the_account_held_there_is_its_face(cx: &mut TestAppContext) {
        const NODE: &str = "http://127.0.0.1:1";
        cx.executor().allow_parking();
        let genesis = [6; 32];
        let node = backend::RecentEndpoint {
            url: NODE.into(),
            network: "home".into(),
            genesis: Some(genesis),
            ..backend::RecentEndpoint::default()
        };
        backend::note_endpoint(node, None);
        let holder = backend::Holder {
            key: "ab".into(),
            name: "ada".into(),
        };
        backend::note_account(NODE, Some((18, holder)));
        let session = cx.update(super::super::tests::session);
        let (_, account, _) = session.read_with(cx, |session, _| session.parts());
        let face = |cx: &mut TestAppContext| {
            session.read_with(cx, |session, cx| {
                let on_it = SessionState {
                    genesis: Some(genesis),
                    ..SessionState::default()
                };
                session.known.read(cx).get().face_in(&on_it, 18)
            })
        };
        let says = |picture, cx: &mut TestAppContext| {
            let chain = crate::runtime::chain_named("home", &genesis);
            let named = AccountEvent::Pictured { chain, picture };
            account.update(cx, |_, cx| cx.emit(named));
        };
        assert_eq!(face(cx), Worn::Unread, "nobody has said yet");
        says(None, cx);
        assert_eq!(face(cx), Worn::Nothing);
        says(Some([7; 32]), cx);
        assert_eq!(
            face(cx),
            Worn::Nothing,
            "no node is there to read it off yet"
        );
    }

    #[gpui_kit::test]
    fn a_logo_named_before_the_nodes_status_is_taken_with_it(cx: &mut TestAppContext) {
        let session = cx.update(super::super::tests::session);
        let status = super::super::tests::status(7);
        let logo = KeptPicture::of_shade(1);
        let worn = |session: &Session, cx: &gpui_kit::App| {
            let known = session.known.read(cx).get();
            known.worn_by(Wearer::Network(status.genesis))
        };
        session.update(cx, |session, cx| {
            let connection = session.network.on_a_node();
            let mut known = super::super::KnownState::default();
            (known.pictures).insert(Wearer::Network(status.genesis), logo.clone());
            (session.known).update(cx, |it, cx| it.seed(known, cx));
            session.network_mark(connection, None, cx);
            assert_eq!(worn(session, cx), Worn::Picture(logo.clone()));
            session.apply_status(&status, cx);
            assert_eq!(worn(session, cx), Worn::Nothing);
        });
    }

    #[gpui_kit::test]
    fn the_app_says_a_networks_words_once_its_node_is_known_and_its_own_again_without_them(
        cx: &mut TestAppContext,
    ) {
        use view_wire::methods::{NetworkLine, NetworkSaid, NumbersWritten};

        let session = cx.update(super::super::tests::session);
        let status = super::super::tests::status(7);
        let english = phrase!(it_stopped_answering).english();
        let line = NetworkLine {
            of: "ducktape-host".into(),
            name: "it_stopped_answering".into(),
            english: english.to_string(),
            line: "keine Antwort mehr".into(),
        };
        let words = NetworkWords {
            languages: vec![("de".into(), Some("Deutsch".into()))],
            said: Some(NetworkSaid {
                language: "de".into(),
                numbers: NumbersWritten {
                    plurals: String::new(),
                    between: ".".into(),
                    zero: "0".into(),
                    last: 3,
                    others: 3,
                    least: 1,
                },
                lines: vec![line],
            }),
        };
        cx.update(|cx| crate::locale::choose(Some("de"), cx));
        let said = |cx: &gpui_kit::App| say!(crate::locale::Tongue::of(cx), it_stopped_answering);
        session.update(cx, |session, cx| {
            let connection = session.network.on_a_node();
            (session.known).update(cx, |known, cx| {
                let mut of = super::super::KnownState::default();
                of.networks.push(backend::NetworkRecord {
                    genesis: Some(status.genesis),
                    ..backend::NetworkRecord::default()
                });
                known.seed(of, cx);
            });
            session.network_words(connection, words, cx);
            assert_eq!(said(cx), english);
            session.apply_status(&status, cx);
            assert_eq!(said(cx), "keine Antwort mehr");
            session.network_words(connection, NetworkWords::default(), cx);
            assert_eq!(said(cx), english);
        });
    }
}
