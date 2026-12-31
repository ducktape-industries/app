//! The app-wide state every shell draws from, as entities the shell's
//! layers observe, each written by its own methods and by nothing else:
//! app-wide, `Known` (the networks this device knows, their rail order and the pictures worn there) and
//! `Endings` (those being taken off this computer);
//! per network (`Net`), `Session` (its node), `Chain`, `Account` (this device's key and
//! the account it holds), `Screen` (which launcher step, or the desk),
//! `Rail` (the programs the network lists), `Notifications`, `Offers` (what
//! its views offer Search), `Toast`, `Prefs` and `Seats` (every placed view
//! pane's seat). A shell adds its
//! own (the desktop: its windows, each one's desk, overlays, spotlight)
//! and drives the desktop-only sign-in steps through `Account`'s
//! callbacks (`src/shell/sign_in.rs`).

mod account;
mod chain;
mod down;
mod ended;
mod endings;
mod first_step;
mod founding;
mod halo;
mod known;
mod leads_in;
mod local_nodes;
mod networks;
mod node;
mod notifications;
mod offers;
mod prefs;
mod rail;
mod screen;
mod seats;
mod silence;
mod slice;
pub mod slot_feed;
mod teardown;
pub(crate) mod telling;
mod toast;
mod trails;
mod wakes;

pub use account::{
    Account, AccountEvent, AccountState, Approving, ComingIn, KeysKept, Linking, READ_ONLY, Secret,
    Standing, Unanswered, Uninvited, Visit, link_ended,
};
pub use chain::Chain;
pub use down::{Down, Failure, Outside, Renewal};
pub use ended::{End, Left, Over};
pub use endings::Endings;
pub use first_step::FirstStep;
pub use founding::{
    Arrived, Attached, Choice, Choosing, Course, Entry, Founded, Founding, FoundingState, Heard,
    Input, InputKind, NodeAt, Part, Progress, Stage, Step, Unnamed, Waiting, code_kept_for,
    courses, named,
};
pub use halo::{
    Halo, HaloState, NodeHalo, Refused as HaloRefused, Run as HaloRun, WaitsFor as HaloWaitsFor,
};
pub use known::{Known, KnownState, Wearer};
pub use leads_in::{Adding, Brings};
pub use local_nodes::{
    KeySettled, LocalNodes, LocalNodesShown, NodeHere, NodeRun, Why as StopWhy,
    forgotten as node_forgotten, removed as node_removed,
};
pub use networks::{
    ForgetAsk, KnownNetwork, NetworkAction, Surface, chain_of_node, keeps_networks, known_networks,
    names_beside_notices, networks_of, node_of_chain, nodes_of_chain, switcher_tail,
};
pub use node::{
    AccessSource, CardAnswer, Direct, DoorAnswer, Elsewhere, HeadsSource, Identified, Link, Nodes,
    OPENED_BY, OpenedBy, Reach, Session, SessionEvent, SessionState, StatusSource, Typed,
};
pub use notifications::{Notifications, permission};
pub use offers::Offers;
pub use prefs::{
    DYNAMIC_TYPE_BODY, Prefs, TEXT_SIZE_REFUSED, TextSize, VIEW_MEMORY_REFUSED, stacked,
    text_scale, text_size_typed, view_bytes_typed, view_mib, window_zoom, windows_are_zoomed,
};
pub use rail::{CardNames, Opening, Rail};
pub use screen::{AccountStep, Screen};
pub use seats::{Place, Seats, SeatsEvent};
pub use silence::Silence;
pub use slice::{Derived, Observed, Reads, Slice, on_runtime, read_once, spawn_on_runtime};
pub use teardown::{GivenUp, Phase, TakingBack, Teardown, TeardownEvent, TeardownState};
pub use toast::{SHOWN_FOR, Toast};
pub use trails::Trails;
pub use wakes::Wakes;
#[cfg(test)]
mod node_tests;
#[cfg(test)]
mod shared_tests;

use crate::runtime::Network;
use crate::runtime::devices::Allowed;
use crate::runtime::notify::CenterHandle;
use futures::channel::mpsc;
use gpui_kit::{App, AppContext as _, AsyncApp, Entity};
use std::collections::BTreeMap;
use std::sync::Arc;

/// What every window draws from, whichever network it shows: the toast,
/// the prefs, the networks this device knows, the notification centre,
/// the rails' wakes, the nodes on this computer, the networks being taken off
/// it and the views allowed the camera or microphone.
#[derive(Clone)]
pub struct Common {
    pub toast: Entity<Toast>,
    pub prefs: Entity<Slice<Prefs>>,
    pub known: Entity<Known>,
    pub wakes: Entity<Wakes>,
    pub center: CenterHandle,
    pub reach: Reach,
    pub local_nodes: Entity<LocalNodes>,
    pub endings: Entity<Endings>,
    pub keys: crate::backend::KeySeats,
    pub allowed: Entity<Slice<Vec<Allowed>>>,
    pub last_time: Entity<crate::crash::LastTime>,
}

fn allowed(cx: &mut App) -> Entity<Slice<Vec<Allowed>>> {
    let grants = crate::runtime::devices::grants();
    let mut moved = grants.moved();
    let allowed = cx.new(|_| Slice::new(grants.listed()));
    let follows = allowed.downgrade();
    cx.spawn(async move |cx: &mut AsyncApp| {
        while moved.changed().await.is_ok() {
            let told = follows.update(cx, |allowed, cx| allowed.set(grants.listed(), cx));
            if told.is_err() {
                return;
            }
        }
    })
    .detach();
    allowed
}

impl Common {
    pub fn new(center: CenterHandle, changes: mpsc::UnboundedReceiver<()>, cx: &mut App) -> Self {
        let prefs = cx.new(|cx| {
            Slice::new(Prefs {
                system_text_size: TextSize::of_scale(cx.text_scale_factor()),
                system_contrast: cx.accessibility_preferences().increase_contrast,
                ..Prefs::load()
            })
        });
        prefs::follow_system(&prefs, cx);
        let text_size = prefs.read(cx).get().drawn_text_size();
        cx.set_global(text_size);
        let look = prefs.read(cx).get().drawn_look();
        crate::theme::choose(look, cx);
        let language = prefs.read(cx).get().language.clone();
        crate::locale::choose(language.as_deref(), cx);
        crate::runtime::slot::publish_choices(&prefs.read(cx).get().choices);
        let toast = cx.new(Toast::new);
        let known = cx.new(Known::load);
        let names = |known: &Known| names_beside_notices(&known.get().networks);
        center.lock().calls(names(known.read(cx)));
        {
            let (prefs, center) = (prefs.clone(), center.clone());
            cx.observe(&known, move |known, cx| {
                center.lock().calls(names(known.read(cx)));
                prefs.update(cx, |prefs, cx| prefs.reload_notify(cx))
            })
            .detach();
        }
        let wakes = cx.new(|cx| Wakes::new(changes, cx));
        let local_nodes = {
            let prefs = prefs.clone();
            cx.new(|cx| LocalNodes::new(prefs, cx))
        };
        LocalNodes::keep(local_nodes.clone(), cx);
        telling::follow_nodes(&local_nodes, center.clone(), cx);
        Self {
            toast,
            prefs,
            known,
            wakes,
            center,
            reach: Reach::nodes(),
            local_nodes,
            endings: cx.new(|_| Endings::default()),
            keys: crate::backend::KeySeats::default(),
            allowed: allowed(cx),
            last_time: cx.new(|_| Default::default()),
        }
    }
}

/// One network's entities: its runtime `Network`, bound to one chain, the
/// node it is connected to (`Session`), its chain, account, screen, rail,
/// notifications, seats and what its panes' items sit within (`Trails`).
#[derive(Clone)]
pub struct Net {
    pub network: Arc<Network>,
    pub session: Entity<Session>,
    pub chain: Entity<Chain>,
    pub account: Entity<Account>,
    pub screen: Entity<Slice<Screen>>,
    pub rail: Entity<Rail>,
    pub notifications: Entity<Notifications>,
    pub offers: Entity<Offers>,
    pub seats: Entity<Seats>,
    pub trails: Entity<Trails>,
    pub founding: Entity<Founding>,
    pub teardown: Entity<Teardown>,
    pub halo: Entity<Halo>,
}

impl PartialEq for Net {
    fn eq(&self, other: &Self) -> bool {
        self.session == other.session
    }
}

impl Net {
    pub fn new(common: &Common, network: Arc<Network>, cx: &mut App) -> Self {
        let roster = network.roster().clone();
        let chain = cx.new(|_| Chain::default());
        let screen = cx.new(|_| Slice::new(Screen::Connect));
        let account = {
            let (screen, prefs, known) =
                (screen.clone(), common.prefs.clone(), common.known.clone());
            let keys = common.keys.clone();
            cx.new(|cx| {
                let mut account = Account::new(screen, prefs, known, keys);
                account.ask_passkeys(cx);
                account
            })
        };
        let session = {
            let (chain, account, screen) = (chain.clone(), account.clone(), screen.clone());
            let (network, roster) = (network.clone(), roster.clone());
            let nodes = Nodes {
                known: common.known.clone(),
                reach: common.reach.clone(),
                keys: common.keys.clone(),
            };
            cx.new(|cx| Session::new(chain, account, screen, network, roster, nodes, cx))
        };
        let teardown = {
            let (account, session) = (account.clone(), session.clone());
            cx.new(|cx| Teardown::new(account, &session, cx))
        };
        (common.endings).update(cx, |endings, cx| endings.follow(&teardown, cx));
        let founding = {
            let (screen, session, account) = (screen.clone(), session.clone(), account.clone());
            let (teardown, reach) = (teardown.clone(), common.reach.clone());
            cx.new(|cx| Founding::new(screen, session, account, teardown, reach, cx))
        };
        let halo = {
            let (session, account) = (session.clone(), account.clone());
            let (known, endings) = (common.known.clone(), common.endings.clone());
            cx.new(|cx| Halo::new(session, account, known, endings, cx))
        };
        teardown.update(cx, |teardown, cx| teardown.follow(&halo, cx));
        let wake = common.wakes.update(cx, |wakes, _| wakes.wake());
        let rail = cx.new(|cx| Rail::new(network.clone(), roster, wake, &session, cx));
        let notifications = cx.new(|_| Notifications::new(common.center.clone(), network.clone()));
        notifications.update(cx, |notifications, cx| notifications.follow(&session, cx));
        let offers = cx.new(|cx| Offers::new(&session, network.clone(), cx));
        common
            .toast
            .update(cx, |toast, cx| toast.follow(&session, &account, cx));
        telling::follow_account(&account, common.center.clone(), common.toast.clone(), cx);
        {
            let (nodes, center) = (&common.local_nodes, common.center.clone());
            telling::follow_founding(&founding, &account, nodes, center.clone(), cx);
            telling::follow_members(&chain, &account, nodes, center, cx);
        }
        let trails = cx.new(|_| Trails::default());
        let seats = {
            let network = network.clone();
            let feeds = (&rail, &notifications, &trails);
            let prefs = &common.prefs;
            cx.new(|cx| {
                Seats::new(
                    (&session, &common.known),
                    (&account, &screen),
                    &halo,
                    feeds,
                    prefs,
                    network,
                    cx,
                )
            })
        };
        Self {
            network,
            session,
            chain,
            account,
            screen,
            rail,
            notifications,
            offers,
            seats,
            trails,
            founding,
            teardown,
            halo,
        }
    }

    /// The app is on this network no more: its seats are placed nowhere and its node is let go, so nothing
    /// of it runs on, whatever still holds it.
    pub fn leave(&self, cx: &mut App) {
        self.seats
            .update(cx, |seats, cx| seats.place(BTreeMap::new(), cx));
        self.session
            .update(cx, |session, cx| session.disconnect(cx));
    }
}

/// What one window draws from: the app-wide entities (`Common`) and its
/// network's (`Net`), each under the name it had while the app held one
/// network.
#[derive(Clone)]
pub struct Shared {
    pub session: Entity<Session>,
    pub chain: Entity<Chain>,
    pub account: Entity<Account>,
    pub screen: Entity<Slice<Screen>>,
    pub rail: Entity<Rail>,
    pub notifications: Entity<Notifications>,
    pub toast: Entity<Toast>,
    pub prefs: Entity<Slice<Prefs>>,
    pub known: Entity<Known>,
    pub seats: Entity<Seats>,
    pub common: Common,
    pub net: Net,
}

impl Shared {
    pub fn of(common: &Common, net: &Net) -> Self {
        Self {
            session: net.session.clone(),
            chain: net.chain.clone(),
            account: net.account.clone(),
            screen: net.screen.clone(),
            rail: net.rail.clone(),
            notifications: net.notifications.clone(),
            toast: common.toast.clone(),
            prefs: common.prefs.clone(),
            known: common.known.clone(),
            seats: net.seats.clone(),
            common: common.clone(),
            net: net.clone(),
        }
    }

    pub fn new(
        network: Arc<Network>,
        center: CenterHandle,
        changes: mpsc::UnboundedReceiver<()>,
        cx: &mut App,
    ) -> Self {
        let common = Common::new(center, changes, cx);
        let net = Net::new(&common, network, cx);
        Self::of(&common, &net)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn for_test(roster: crate::runtime::Roster, center: CenterHandle, cx: &mut App) -> Self {
        Self::for_test_on(Network::for_test(roster), center, cx)
    }

    /// On a device past its intro. Nobody is told of that here: whoever begins to follow the prefs while a
    /// change of them is on its way hears neither that one nor the next.
    #[cfg(any(test, feature = "test-support"))]
    pub fn for_test_on(network: Arc<Network>, center: CenterHandle, cx: &mut App) -> Self {
        let mut common = Common::new(center, mpsc::unbounded().1, cx);
        common.reach = tests::still();
        let prefs = Prefs {
            intro_waits: false,
            ..common.prefs.read(cx).get().clone()
        };
        (common.prefs).update(cx, |held, _| *held = Slice::new(prefs));
        let net = Net::new(&common, network, cx);
        Self::of(&common, &net)
    }
}

/// The entities on stores of the test's own, for the entities' own tests
/// and a shell's.
#[cfg(any(test, feature = "test-support"))]
pub mod tests {
    use super::*;

    /// A session over its own chain, account and screen, on a notification
    /// centre of its own.
    pub fn session(cx: &mut App) -> Entity<Session> {
        session_of(crate::backend::KeySeats::default(), cx)
    }

    #[cfg(test)]
    pub(crate) async fn a_query_answered(node: &tokio::net::TcpListener, reply: &identity::Reply) {
        a_query_answered_by(node, |_| abi::encode(reply)).await
    }

    /// One query of whoever asks `node`, answered by what `says` makes of the bytes that asked it.
    #[cfg(test)]
    pub(crate) async fn a_query_answered_by(
        node: &tokio::net::TcpListener,
        says: impl Fn(&[u8]) -> Vec<u8>,
    ) {
        use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
        let (mut stream, _) = node.accept().await.unwrap();
        let mut head = Vec::new();
        while !head.ends_with(b"\r\n\r\n") {
            head.push(stream.read_u8().await.unwrap());
        }
        let head = String::from_utf8(head).unwrap().to_lowercase();
        let length = head.split("content-length: ").nth(1).unwrap();
        let length = length.split("\r\n").next().unwrap().parse().unwrap();
        let mut asked = vec![0; length];
        stream.read_exact(&mut asked).await.unwrap();
        let reply = abi::encode(&says(&asked));
        let head = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            reply.len()
        );
        let answer = [head.as_bytes(), &reply].concat();
        stream.write_all(&answer).await.unwrap();
    }

    pub fn session_of(keys: crate::backend::KeySeats, cx: &mut App) -> Entity<Session> {
        let chain = cx.new(|_| Chain::default());
        let screen = cx.new(|_| Slice::new(Screen::Connect));
        let prefs = cx.new(|_| Slice::new(Prefs::load()));
        let known = cx.new(Known::load);
        let account = {
            let (screen, known, keys) = (screen.clone(), known.clone(), keys.clone());
            cx.new(|_| Account::new(screen, prefs, known, keys))
        };
        cx.new(|cx| {
            let network = Network::new();
            let roster = network.roster().clone();
            let nodes = Nodes {
                known,
                reach: still(),
                keys,
            };
            let mut session = Session::new(chain, account, screen, network, roster, nodes, cx);
            session.apart_from_runtime();
            session
        })
    }

    fn asked(key: Vec<u8>) -> (noded_client::join::Asker, noded_client::join::Asking) {
        let scheme = abi::Scheme::Ed25519;
        let asker = noded_client::join::Asker::new(noded_client::join::NewKey {
            network: b"testkit".to_vec(),
            scheme,
            key: key.clone(),
        });
        let asking = noded_client::join::Asking {
            request: 5,
            key,
            scheme,
            hello: asker.hello(),
            answered: 0,
            takes: 8,
        };
        (asker, asking)
    }

    pub fn join_request(key: Vec<u8>) -> noded_client::join::Request {
        let (asker, asking) = asked(key);
        let code = asker.code(5).expect("a place a code names");
        noded_client::join::Request { code, asking }
    }

    pub fn joining() -> noded_client::join::Joining {
        let asked_at = noded_client::join::Asked {
            request: 5,
            place: 5,
        };
        let (asker, _) = asked(vec![7; 32]);
        noded_client::join::Joining::of(asker, asked_at).expect("a place a code names")
    }

    /// Counts `entity`'s notifies while the subscription lives.
    pub fn notifies<T: 'static>(
        entity: &Entity<T>,
        cx: &mut gpui_kit::TestAppContext,
    ) -> (std::rc::Rc<std::cell::Cell<usize>>, gpui_kit::Subscription) {
        let seen = std::rc::Rc::new(std::cell::Cell::new(0));
        let count = seen.clone();
        let observing = cx.update(|cx| cx.observe(entity, move |_, _| count.set(count.get() + 1)));
        (seen, observing)
    }

    /// A status source answering `answer(n)` to its `n`th ask, counting them.
    pub fn source(
        answer: impl Fn(usize) -> Result<crate::backend::NodeStatus, noded_client::Error> + 'static,
    ) -> (StatusSource, std::rc::Rc<std::cell::Cell<usize>>) {
        use futures::FutureExt as _;
        let asked = std::rc::Rc::new(std::cell::Cell::new(0));
        let count = asked.clone();
        let source: StatusSource = std::rc::Rc::new(move || {
            let n = count.get();
            count.set(n + 1);
            std::future::ready(answer(n)).boxed_local()
        });
        (source, asked)
    }

    /// Nodes that never answer, so every Net a test does not hand a source of its own waits: no
    /// test reaches a socket.
    pub(crate) fn still() -> Reach {
        use futures::FutureExt as _;
        let status = |_: &str| -> StatusSource {
            std::rc::Rc::new(|| futures::future::pending().boxed_local())
        };
        let access = |_: &str| -> AccessSource {
            std::rc::Rc::new(|_| futures::future::pending().boxed_local())
        };
        let client = |seat: &crate::backend::NetworkSeat, origin: &str| {
            seat.client(origin).unanswered(|_| ())
        };
        let ways = |_: &crate::backend::RpcClient, _: &crate::backend::NetworkSeat| {
            futures::future::pending().boxed_local()
        };
        let ended = |_: &crate::backend::RpcClient, _: &crate::backend::NetworkSeat| {
            futures::future::pending().boxed_local()
        };
        #[cfg(feature = "reach")]
        let whereabouts = |_: &crate::backend::RpcClient| futures::future::pending().boxed_local();
        #[cfg(feature = "reach")]
        let lets_in = |_: &crate::backend::RpcClient,
                       _: &crate::backend::NetworkSeat,
                       _: u64,
                       _: &str| { futures::future::pending().boxed_local() };
        Reach {
            status: std::rc::Rc::new(status),
            address: std::rc::Rc::new(status),
            heads: std::rc::Rc::new(|_: &str| quiet()),
            access: std::rc::Rc::new(access),
            card: std::rc::Rc::new(|_: &str| std::future::ready(None).boxed_local()),
            door: std::rc::Rc::new(|_: &str| futures::future::pending().boxed_local()),
            client: std::rc::Rc::new(client),
            links_may_have_ended: std::rc::Rc::new(|| ()),
            ways: std::rc::Rc::new(ways),
            ended: std::rc::Rc::new(ended),
            #[cfg(feature = "reach")]
            whereabouts: std::rc::Rc::new(whereabouts),
            #[cfg(feature = "reach")]
            lets_in: std::rc::Rc::new(lets_in),
        }
    }

    pub(crate) fn quiet() -> HeadsSource {
        use futures::StreamExt as _;
        std::rc::Rc::new(|| futures::stream::pending().boxed_local())
    }

    type Feed = futures::channel::mpsc::UnboundedSender<
        Result<noded_client::wire::Head, noded_client::Error>,
    >;

    /// A test's heads socket: each head it is told, and its end when cut.
    pub struct Heads {
        feed: std::rc::Rc<std::cell::RefCell<Option<Feed>>>,
        opens: std::rc::Rc<std::cell::Cell<usize>>,
    }

    impl Heads {
        pub fn send(&self, height: u64) {
            let head = noded_client::wire::Head {
                height,
                id: [0; 32],
                time: 0,
            };
            if let Some(feed) = self.feed.borrow().as_ref() {
                let _ = feed.unbounded_send(Ok(head));
            }
        }

        pub fn cut(&self) {
            self.feed.borrow_mut().take();
        }

        pub fn lose(&self) {
            self.fail(noded_client::Error::Transport(noded_client::words::own(
                "the socket closed",
            )));
        }

        pub fn fail(&self, error: noded_client::Error) {
            if let Some(feed) = self.feed.borrow().as_ref() {
                let _ = feed.unbounded_send(Err(error));
            }
        }

        pub fn opens(&self) -> usize {
            self.opens.get()
        }
    }

    pub fn heads() -> (HeadsSource, Heads) {
        use futures::StreamExt as _;
        let feed = std::rc::Rc::new(std::cell::RefCell::new(None));
        let opens = std::rc::Rc::new(std::cell::Cell::new(0));
        let (fed, opened) = (feed.clone(), opens.clone());
        let source: HeadsSource = std::rc::Rc::new(move || {
            let (tell, heard) = futures::channel::mpsc::unbounded();
            *fed.borrow_mut() = Some(tell);
            opened.set(opened.get() + 1);
            heard.boxed_local()
        });
        (source, Heads { feed, opens })
    }

    /// The node's answer at `height`, for the tests that feed the session
    /// one.
    pub fn status(height: u64) -> crate::backend::NodeStatus {
        crate::backend::NodeStatus {
            network: "testkit".into(),
            time: 0,
            block_time_ms: 1000,
            epoch_length: 0,
            height,
            tip: [0; 32],
            root: abi::Root([0; 32]),
            epoch: 0,
            identity: Vec::new(),
            contract: noded_client::wire::NODE_CONTRACT,
            genesis: [0; 32],
            roles: crate::backend::test_roles(),
        }
    }
}
