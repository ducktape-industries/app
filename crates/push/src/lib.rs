//! This device enrolled for pushes with every network it is on (`enroll`), and what a person reads of it
//! (`notices`): what this device lets through at all, and for each network whether its notices come. The
//! cards on its own lock screen move by the same enrollment (`cards`). It looks again whenever that can
//! have changed: the list, the account or the device's address moved, the app came back in front, the
//! route of the network in hand moved, or a person opened the page that says it. What a person types on
//! a notice is sent from here too (`answer`), with no window open, and so is a press on a widget (`press`).
//! What opens a notice said sealed is kept here beside what it enrolled (`LentIn`), and so is what stands
//! unread, on a device that shows it with the app closed (`Registrar::stand`).
//!
//! A device no push reaches keeps the same rows where something on it reads its networks with the app closed, as a Mac's
//! widgets do (`Device::reads_unwoken`). Nothing here asks the person for this device's key: where it stands behind a
//! question (Touch ID on a Mac), a network waits for the answer another read of it was given.
#[macro_use(phrase, say)]
extern crate ducktape_locale as _;

mod cards;
mod enroll;
mod notices;
#[cfg(test)]
mod tests;

pub use cards::{Cards, Last, Shown, Up, lower, raise};
pub use notices::{Kind, Notices, Off, Refusal};
pub use push_role::{Address, RelayAt};
pub use wake::{Change, Items, Woken};

use ducktape_host::contract::{Lending, Lent};
use ducktape_host::locale::{Languages, Phrase, Tongue, Words};
use ducktape_host::render::Worn;
use ducktape_host::runtime::notify::{UNASKED, center, wall};
use ducktape_host::runtime::{self, Backgrounded, Network, StandingAnswer};
use ducktape_host::session::{
    KnownNetwork, Prefs, Shared, names_beside_notices, networks_of, on_runtime,
};
use enroll::{Enrolled, Failed, Rows, Settled, Want};
use gpui_kit::{App, AppContext as _, Context, Entity, Global, Subscription, Task};
use noded_client::hex::hex_decode;
use notifications_role::Sealed;
use push_role::{Query, ROLE};
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use view_wire::methods::{SealedNotice, UnsealedNotice};
use wake::{OneByOne, Own, Store, Talk, To};

pub type Kept = Arc<dyn Items>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Allowed {
    Yes,
    No,
    /// Nobody asked the person yet.
    Unasked,
}

/// The device a shell runs on, as the registrar needs it.
pub trait Device: Send + Sync {
    fn kind(&self) -> Kind;
    /// Where a provider reaches this device through `relay`; none while it has no such address.
    fn address(&self, relay: RelayAt) -> rt::Fut<'static, Option<Address>>;
    /// Whether the person lets this device show notices.
    fn allowed(&self) -> Allowed;
    /// Wakes once per move of either.
    fn moved(&self) -> async_channel::Receiver<()>;
    /// What the device's own push handler, or its widgets, read too.
    fn items(&self) -> Option<Kept>;
    /// Whether its networks are read here with no push to say so: each then keeps a reader key of this device.
    fn reads_unwoken(&self) -> bool;
    /// Whether something of this device shows what is unread with the app closed.
    fn shows_unread(&self) -> bool {
        false
    }
    /// Whether a notice nobody said wears its network's logo here.
    fn shows_logos(&self) -> bool {
        false
    }
    fn cards(&self) -> Option<&dyn Cards> {
        None
    }
    /// Shows `woken` in the OS's list where its first words stand, without a sound.
    fn show(&self, woken: Woken);
    /// What takes the person to where they allow notices; none where this device has no such way.
    fn allow(&self) -> Option<Box<dyn Fn()>>;
}

pub async fn answer(items: &dyn Items, id: &str, typed: &str) -> Result<(), Phrase> {
    let kept = wake::item_of(items, id).await;
    let (network, change) = kept.ok_or(enroll::UNKNOWN)?;
    let (program, op) = wake::answer(&network, change, typed).await?;
    let sent = enroll::send(&network, &program, op).await;
    sent.map_err(Failed::said)
}

/// Sends the `op` (hex) of one press on what this device shows with the app closed, to the program of `chain` that showed
/// it, as the account it is enrolled with there.
pub async fn press(items: &dyn Items, chain: &str, program: &str, op: &str) -> Result<(), Phrase> {
    let networks = wake::enrolled(items).await?;
    let network = networks.into_iter().find(|kept| kept.chain == chain);
    let network = network.ok_or(enroll::UNKNOWN)?;
    let op = hex_decode(op).map_err(|error| phrase!(what_this_press_sends_could, error))?;
    let sent = enroll::send(&network, program, op).await;
    sent.map_err(Failed::said)
}

fn highlight(prefs: &Prefs) -> Own {
    let look = prefs.drawn_look();
    let [light, dark] = [false, true].map(|dark| {
        let highlight = look.palette(dark).highlight;
        let [red, green, blue, _] = highlight.map(|part| (part * 255.).round() as u8);
        u32::from_be_bytes([0, red, green, blue])
    });
    Own { light, dark }
}

/// The conversations of `chain` with something unread, among every notice up to the first of these.
fn unread_talks(chain: &str) -> Option<(u64, Vec<Talk>)> {
    let (through, talks) = center().lock().unread_talks(chain)?;
    let talks = talks.into_iter().map(|talk| Talk {
        place: format!("{}/{}", talk.program, talk.conversation),
        change: talk.change,
        at: talk.at,
    });
    Some((through, talks.collect()))
}

const TURN: &str = "push-items.turn";

/// This device's secrets, where its push handler reads the same store. A change holds a turn against
/// every other tab and window of the app.
pub struct Secrets;

impl Items for Secrets {
    fn get<'a>(&'a self, name: &'a str) -> rt::Fut<'a, Result<Option<Vec<u8>>, Phrase>> {
        Box::pin(async move {
            let read = ducktape_host::secrets::read(name).await;
            read.map_err(|refused| refused.sentence())
        })
    }

    fn change<'a>(
        &'a self,
        name: &'a str,
        change: wake::Change<'a>,
    ) -> rt::Fut<'a, Result<(), Phrase>> {
        Box::pin(async move {
            let os = ducktape_host::contract::os();
            let turn = os.disk().hold(&os.dirs().config.join(TURN)).await;
            let _turn = turn.map_err(unturned)?;
            let Some(next) = change(self.get(name).await?)? else {
                return Ok(());
            };
            let kept = ducktape_host::secrets::keep(name, Some(next)).await;
            kept.map_err(|refused| refused.sentence())
        })
    }
}

/// What the views lend this device, with what its push handler, or its widgets, read.
pub struct LentIn(pub Kept);

impl LentIn {
    /// For a device on which nothing words a notice with the app closed: it opens the app's own while the app runs,
    /// and is gone with it.
    pub fn while_it_runs() -> LentIn {
        LentIn(Arc::new(OneByOne::new(InHand::default())))
    }
}

impl Lending for LentIn {
    fn lend(&self, lent: Lent) -> rt::Fut<'static, Result<(), Phrase>> {
        let items = self.0.clone();
        Box::pin(async move {
            wake::lend(&*items, &lent.chain, lent.account, &lent.group, lent.reader).await
        })
    }

    fn open(&self, chain: String, said: SealedNotice) -> rt::Fut<'static, Option<UnsealedNotice>> {
        let items = self.0.clone();
        Box::pin(async move {
            let to = To {
                chain: &chain,
                network: &mls_keys::network(&chain),
                account: said.account,
            };
            let sealed = Sealed {
                form: said.form,
                message: said.message,
            };
            let opened = wake::unsealed(&*items, to, &sealed, said.by, &said.item).await?;
            Some(UnsealedNotice {
                by: opened.by,
                text: opened.text,
            })
        })
    }
}

#[derive(Default)]
struct InHand(Mutex<BTreeMap<String, Vec<u8>>>);

impl InHand {
    fn held(&self) -> MutexGuard<'_, BTreeMap<String, Vec<u8>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Store for InHand {
    fn get(&self, name: &str) -> Result<Option<Vec<u8>>, Phrase> {
        Ok(self.held().get(name).cloned())
    }

    fn set(&self, name: &str, value: &[u8]) -> Result<(), Phrase> {
        self.held().insert(name.to_owned(), value.to_vec());
        Ok(())
    }
}

fn unturned(error: std::io::Error) -> Phrase {
    phrase!(
        this_device_could_not_take,
        why = noded_client::words::why(&error)
    )
}

/// A listed node as it answered: the chain it serves, and who this device is there.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Reached {
    chain: String,
    account: Option<u64>,
    key: String,
    keyring: String,
}

/// How often what a look stands on moved: the device or the account, or a person asked, and the list.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Moves {
    device: u64,
    list: u64,
}

/// One network this device asks something of, and how its last look ended.
struct Held {
    want: Want,
    notices: Notices,
    /// The moves its newest look came after.
    after: Moves,
    /// Its route was chosen, changed or taken back since that look began.
    rerouted: bool,
}

impl Held {
    /// Whether something moved since its newest look began.
    fn is_due(&self, want: &Want, moved: Moves) -> bool {
        let device_moved = self.after.device < moved.device;
        let list_moved = self.after.list < moved.list && self.notices != Notices::On;
        &self.want != want || device_moved || list_moved || self.rerouted
    }
}

/// A node in the shells' list: who this device is there once it said, and the asking under way.
#[derive(Default)]
struct Node {
    reached: Option<Reached>,
    after: Moves,
    asking: Option<Task<()>>,
    /// What this device said when it was asked for its key there and refused.
    unkept: Option<Phrase>,
}

impl Node {
    fn missed(&self) -> bool {
        self.reached.is_none() && self.asking.is_none()
    }

    /// It named no account here, and this device has been found on `account` there since.
    fn is_behind(&self, account: Option<u64>) -> bool {
        let named_none = (self.reached.as_ref()).is_some_and(|reached| reached.account.is_none());
        named_none && account.is_some() && self.asking.is_none()
    }
}

/// A network in the shells' list: its node in use, its chain once one of its nodes said it, and the account
/// this device was last found on there, whichever window found it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Listed {
    url: String,
    chain: Option<String>,
    account: Option<u64>,
}

type Inputs = (Vec<Listed>, Option<u64>);

/// The route of the network in hand as it last answered, heard from `node` while the app is in front.
struct Followed {
    node: String,
    /// The program its push role names.
    program: String,
    route: Option<Vec<u8>>,
    hearing: Option<Task<()>>,
}

type Answering = Rc<dyn Fn(&Network, &str) -> Option<StandingAnswer>>;

pub struct Registrar {
    shared: Shared,
    device: Arc<dyn Device>,
    rows: Option<Rows>,
    /// What this device's store said when it last refused the rows.
    unread: Option<Phrase>,
    moved: Moves,
    inputs: Option<Inputs>,
    held: BTreeMap<String, Held>,
    /// The look under way at each network, so one that does not answer holds up no other. It ends by itself
    /// where nothing is asked of the network any more, and its answer then goes unread.
    looks: BTreeMap<String, Task<()>>,
    nodes: BTreeMap<String, Node>,
    followed: Option<Followed>,
    answering: Answering,
    has_offered: bool,
    reading: Task<()>,
    speaking: Task<()>,
    drawn_in: Own,
    /// What the networks wore the last time the device kept their logos, none before then or on refusal.
    wearing: Task<Option<BTreeMap<String, Worn>>>,
    standing: Task<()>,
    _moving: Task<()>,
    _hearing: Option<Task<()>>,
    _observing: Vec<Subscription>,
}

/// The registrar of a desk whose OS asks the person whether the app's notices show, for the page that says it: a
/// browser's and a Mac's. Linux asks nobody.
pub struct Registered(pub Entity<Registrar>);

impl Global for Registered {}

impl Registered {
    pub fn of(cx: &App) -> Option<Entity<Registrar>> {
        cx.try_global::<Self>()
            .map(|registered| registered.0.clone())
    }

    pub fn take(cx: &mut App) -> Option<Entity<Registrar>> {
        cx.has_global::<Self>()
            .then(|| cx.remove_global::<Self>().0)
    }
}

/// What this device does not let through, for the page that says whether notices come.
pub struct Refused {
    pub title: Words,
    pub body: Words,
    /// What the person presses here to let them; none where nothing here would.
    pub press: Option<Press>,
}

/// One network's own line on that page.
pub struct Said {
    pub network: String,
    pub notices: Notices,
}

/// The words of a press, and what it does.
pub type Press = (Words, Box<dyn Fn()>);

impl Registrar {
    pub fn start(shared: Shared, device: Arc<dyn Device>, cx: &mut App) -> Entity<Self> {
        let registrar = cx.new(|cx: &mut Context<Self>| {
            let moved = device.moved();
            let moving = cx.spawn(async move |this, cx| {
                while moved.recv().await.is_ok() {
                    if this.update(cx, |this, cx| this.look_again(cx)).is_err() {
                        return;
                    }
                }
            });
            let observing = vec![
                cx.observe(&shared.session, |this: &mut Self, _, cx| {
                    this.sync(cx);
                    this.follow(cx);
                }),
                cx.observe(&shared.chain, |this: &mut Self, _, cx| this.follow(cx)),
                cx.observe(&shared.known, |this: &mut Self, _, cx| {
                    this.speak(cx);
                    this.wear(cx);
                    this.sync(cx);
                }),
                cx.observe(&shared.account, |this: &mut Self, _, cx| this.sync(cx)),
                cx.observe(&shared.prefs, |this: &mut Self, prefs, cx| {
                    let drawn_in = highlight(prefs.read(cx).get());
                    if std::mem::replace(&mut this.drawn_in, drawn_in) != drawn_in {
                        this.speak(cx);
                    }
                }),
                cx.observe_global::<Backgrounded>(|this: &mut Self, cx| {
                    if !cx.global::<Backgrounded>().0 {
                        this.look_again(cx);
                    }
                    this.follow(cx);
                }),
                cx.observe_global::<Languages>(|this: &mut Self, cx| this.speak(cx)),
            ];
            let hearing = (device.shows_unread()).then(|| {
                let mut heard = center().lock().heard();
                cx.spawn(async move |this, cx| {
                    while heard.changed().await.is_ok() {
                        if this.update(cx, |this, cx| this.stand(cx)).is_err() {
                            return;
                        }
                    }
                })
            });
            Self {
                drawn_in: highlight(shared.prefs.read(cx).get()),
                shared,
                rows: device.items().map(Rows::new),
                unread: None,
                device,
                moved: Moves::default(),
                inputs: None,
                held: BTreeMap::new(),
                looks: BTreeMap::new(),
                nodes: BTreeMap::new(),
                followed: None,
                answering: Rc::new(|network, program| {
                    runtime::standing_answer(network, program, &abi::encode(&Query::Routed))
                }),
                has_offered: false,
                reading: Task::ready(()),
                speaking: Task::ready(()),
                wearing: Task::ready(None),
                standing: Task::ready(()),
                _moving: moving,
                _hearing: hearing,
                _observing: observing,
            }
        });
        registrar.update(cx, |this, cx| {
            this.speak(cx);
            this.wear(cx);
            this.sync(cx);
            this.follow(cx);
        });
        registrar
    }

    /// Keeps the language the app speaks now and what it calls its networks, for the pushes this device's
    /// handler says while it is closed: one after another, so what stands last is what is kept.
    fn speak(&mut self, cx: &mut Context<Self>) {
        let Some(rows) = self.rows.clone() else {
            return;
        };
        let tongue = Tongue::of(cx);
        let names = names_beside_notices(&self.shared.known.read(cx).get().networks);
        let drawn_in = self.device.shows_unread().then_some(self.drawn_in);
        let before = std::mem::replace(&mut self.speaking, Task::ready(()));
        self.speaking = cx.spawn(async move |_, _| {
            before.await;
            if let Err(error) = on_runtime(rows.speak(tongue, names, drawn_in)).await {
                let error = error.english();
                tracing::warn!(target: "ducktape::push", %error, "pushes and widgets are not as the app is yet");
            }
        });
    }

    /// Keeps the logo each network wears in the app, for its notices that nobody said, each time one moved. One after
    /// another, as `speak`.
    fn wear(&mut self, cx: &mut Context<Self>) {
        let Some(rows) = self.rows.clone().filter(|_| self.device.shows_logos()) else {
            return;
        };
        let known = self.shared.known.read(cx).get();
        let networks = networks_of(known, self.shared.session.read(cx).get());
        let worn = (networks.into_iter())
            .filter_map(|network| Some((network.chain()?, network.mark)))
            .collect();
        let before = std::mem::replace(&mut self.wearing, Task::ready(None));
        self.wearing = cx.spawn(async move |_, _| {
            let kept = before.await;
            if kept.as_ref() == Some(&worn) {
                return kept;
            }
            let changed = rows.wear(worn, kept.unwrap_or_default());
            match on_runtime(changed).await {
                Ok(worn) => Some(worn),
                Err(error) => {
                    let error = error.english();
                    tracing::warn!(target: "ducktape::push", %error, "notices do not have the logos the app shows yet");
                    None
                }
            }
        });
    }

    /// Keeps what stands unread on each network this device keeps a row of, for what shows it while the app is closed:
    /// as the app is told of it, and as the rows are read, since a network may be kept after its last notice. One after
    /// another, as `speak`.
    fn stand(&mut self, cx: &mut Context<Self>) {
        let Some(rows) = self.rows.clone().filter(|_| self.device.shows_unread()) else {
            return;
        };
        let before = std::mem::replace(&mut self.standing, Task::ready(()));
        self.standing = cx.spawn(async move |_, _| {
            before.await;
            if let Err(error) = on_runtime(rows.stand(unread_talks)).await {
                let error = error.english();
                tracing::warn!(target: "ducktape::push", %error, "what is unread is not kept for this device to show");
            }
        });
    }

    /// Looks at every network again: a person opened the page that says whether notices come.
    pub fn look_again(&mut self, cx: &mut Context<Self>) {
        self.moved.device += 1;
        self.sync(cx);
        self.look(cx);
        cx.notify();
    }

    pub fn allow(&mut self, cx: &mut Context<Self>) {
        match self.device.allow() {
            Some(allow) => allow(),
            None => self.look_again(cx),
        }
    }

    fn offer_notices(&mut self, cx: &App) {
        let center = self.shared.notifications.read(cx).center();
        if self.device.allowed() != Allowed::Unasked {
            return center.lock().withdraw_host(UNASKED);
        }
        let has_an_account = self.inputs.as_ref().is_some_and(|(listed, here)| {
            here.is_some() || listed.iter().any(|node| node.account.is_some())
        });
        let is_due = has_an_account & !self.has_offered;
        if !is_due {
            return;
        }
        self.has_offered = true;
        match self.device.kind() {
            Kind::Phone | Kind::Mac => {
                if let Some(ask) = self.device.allow() {
                    ask();
                }
            }
            Kind::Browser => {
                let [title, body] = notices::offered();
                let mut center = center.lock();
                center.post_host_unless_it_stands(title, body, UNASKED, wall());
            }
        }
    }

    /// What this device lets through of no network's, and that it did not keep what notices need: each said once,
    /// whichever network it stopped.
    pub fn refused(&self, tongue: Tongue) -> Vec<Refused> {
        let kind = self.device.kind();
        let refusal = match self.device.allowed() {
            Allowed::Yes => None,
            Allowed::No => Some(Refusal::Off),
            Allowed::Unasked => Some(Refusal::Unasked),
        };
        let alerts = refusal.map(|refusal| {
            let [title, body, press] = refusal.says(kind, tongue);
            Refused {
                title,
                body,
                press: self.device.allow().map(|allow| (press, allow)),
            }
        });
        let unkept = self.unkept().zip(kind.kept_nothing(tongue));
        let unkept = unkept.map(|(said, title)| Refused {
            title,
            body: Notices::Unkept(said.clone()).says(tongue),
            press: None,
        });
        alerts.into_iter().chain(unkept).collect()
    }

    /// What this device's own store or key said when it last refused.
    fn unkept(&self) -> Option<&Phrase> {
        let looks = self.held.values().find_map(|held| match &held.notices {
            Notices::Unkept(said) => Some(said),
            _ => None,
        });
        let keys = self.nodes.values().find_map(|node| node.unkept.as_ref());
        self.unread.as_ref().or(looks).or(keys)
    }

    /// What `network` has of its own to say; none where this device refuses and nothing of the network's is in the way.
    pub fn own(&self, network: &KnownNetwork) -> Option<Notices> {
        if !self.device.kind().takes_pushes() {
            return None;
        }
        let notices = self.notices(network);
        let of_the_network = !matches!(notices, Notices::Unkept(_));
        let said = self.device.allowed() == Allowed::Yes || notices.stands_alone();
        (of_the_network && said).then_some(notices)
    }

    /// Every network this device knows that has its own to say, in the order the shells list them.
    pub fn said(&self, cx: &App) -> Vec<Said> {
        let known = self.shared.known.read(cx).get();
        let session = self.shared.session.read(cx).get();
        let networks = networks_of(known, session);
        let said = networks.iter().filter_map(|network| {
            Some(Said {
                network: network.label(),
                notices: self.own(network)?,
            })
        });
        said.collect()
    }

    fn notices(&self, network: &KnownNetwork) -> Notices {
        let chain = self.chain_of(network);
        if let Some(held) = chain.and_then(|chain| self.held.get(&chain)) {
            return held.notices.clone();
        }
        if let Some(said) = &self.unread {
            return Notices::Unkept(said.clone());
        }
        let Some(node) = self.nodes.get(&network.node_in_use().url) else {
            return Notices::Setting;
        };
        match &node.reached {
            Some(reached) if reached.account.is_none() => Notices::Off(Off::NoAccount),
            None if node.missed() => match &node.unkept {
                Some(said) => Notices::Unkept(said.clone()),
                None => Notices::Waiting,
            },
            _ => Notices::Setting,
        }
    }

    /// Which of `chain`'s `nodes` a tapped notice of it switches to: one that answered this run as
    /// that chain first, then one not tried yet, then one that missed; the first among each.
    pub fn likeliest_to_answer(&self, chain: &str, nodes: Vec<String>) -> Option<String> {
        nodes.into_iter().min_by_key(|url| {
            let node = self.nodes.get(url);
            let reached = node.and_then(|node| node.reached.as_ref());
            let answered = reached.is_some_and(|reached| reached.chain == chain);
            (!answered, node.is_some_and(Node::missed))
        })
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn missed_for_test(&mut self, url: &str) {
        self.reading = Task::ready(());
        let missed = Node {
            after: self.moved,
            ..Node::default()
        };
        self.nodes.insert(url.into(), missed);
    }

    fn chain_of(&self, network: &KnownNetwork) -> Option<String> {
        let reached = network
            .nodes
            .iter()
            .find_map(|node| self.nodes.get(&node.url)?.reached.as_ref());
        reached
            .map(|reached| reached.chain.clone())
            .or_else(|| network.chain())
    }

    /// Takes in the list, and who this device is on the network in hand once its account was read; looks
    /// where either moved.
    fn sync(&mut self, cx: &mut Context<Self>) {
        let session = self.shared.session.read(cx).get().clone();
        let account = self.shared.account.read(cx);
        let found = account.get().account.as_ref();
        let here = found.map(|found| found.as_ref().map(|(number, _)| *number));
        let known = self.shared.known.read(cx).get().clone();
        let mut listed: Vec<Listed> = networks_of(&known, &session)
            .iter()
            .map(|network| {
                let url = network.node_in_use().url.clone();
                Listed {
                    account: known.account_at(&url),
                    chain: network.chain(),
                    url,
                }
            })
            .collect();
        let mut moved = false;
        let unlisted = listed.iter().all(|node| node.url != session.connected_rpc);
        if unlisted && !session.chain.is_empty() {
            let in_hand = Listed {
                url: session.connected_rpc.clone(),
                chain: Some(session.chain.clone()),
                account: here.flatten(),
            };
            listed.insert(0, in_hand);
        }
        if let Some(here) = here.filter(|_| !session.chain.is_empty()) {
            let reached = Some(Reached {
                chain: session.chain.clone(),
                account: here,
                key: account.get().signer_key().to_owned(),
                keyring: account.keyring().to_owned(),
            });
            let node = self.nodes.entry(session.connected_rpc.clone()).or_default();
            node.asking = None;
            node.unkept = None;
            moved = node.reached != reached;
            node.reached = reached;
        }
        self.nodes
            .retain(|url, _| listed.iter().any(|node| &node.url == url));
        let inputs = Some((listed, here.flatten()));
        if self.inputs != inputs {
            self.moved.list += 1;
            self.inputs = inputs;
            moved = true;
        }
        self.offer_notices(cx);
        if moved {
            self.look(cx);
        }
    }

    /// Hears the route of the network in hand while the app is in front, so one chosen while a person
    /// has the app open is not missed until they come back to it. Every other network's route is read
    /// as the app comes in front: a connection is kept to the network in hand alone.
    fn follow(&mut self, cx: &mut Context<Self>) {
        let behind = cx
            .try_global::<Backgrounded>()
            .is_some_and(|behind| behind.0);
        let session = self.shared.session.read(cx).get();
        let chain = self.shared.chain.read(cx);
        let roles = chain.node.as_ref().map(|node| &node.roles);
        let program = roles.and_then(|roles| roles.bound(ROLE).ok());
        let Some(program) = program.filter(|_| session.connected) else {
            self.followed = None;
            return;
        };
        let node = &session.connected_rpc;
        let same = |followed: &Followed| &followed.node == node && &followed.program == program;
        if !self.followed.as_ref().is_some_and(same) {
            self.followed = Some(Followed {
                node: node.clone(),
                program: program.clone(),
                route: None,
                hearing: None,
            });
        }
        let Some(followed) = &mut self.followed else {
            return;
        };
        if behind {
            followed.hearing = None;
        } else if followed.hearing.is_none() {
            let answers = (self.answering)(&self.shared.net.network, program);
            followed.hearing = answers.map(|mut answers| {
                cx.spawn(async move |this, cx| {
                    while let Some(route) = answers.next().await {
                        if this.update(cx, |this, cx| this.routed(route, cx)).is_err() {
                            return;
                        }
                    }
                })
            });
        }
    }

    /// The network in hand answered `route`; none where it moved and is still to be read.
    fn routed(&mut self, route: Option<Vec<u8>>, cx: &mut Context<Self>) {
        let Some(followed) = &mut self.followed else {
            return;
        };
        let stands = route.is_some() && followed.route == route;
        followed.route = route;
        let chain = &self.shared.session.read(cx).get().chain;
        if let Some(held) = self.held.get_mut(chain).filter(|_| !stands) {
            held.rerouted = true;
            self.look(cx);
        }
    }

    /// Starts every look and every asking that is due, over the rows this device keeps now, once nothing
    /// lent here to an account it is no longer opens anything.
    fn look(&mut self, cx: &mut Context<Self>) {
        let Some(rows) = self.rows.clone() else {
            return;
        };
        let here = (self.inputs.as_ref()).map(|(listed, _)| Here::of(listed, &self.nodes));
        self.reading = cx.spawn(async move |this, cx| {
            let read = on_runtime(async move {
                if let Some(here) = here
                    && let Err(error) = rows.take_back(here).await
                {
                    let error = error.english();
                    tracing::warn!(target: "ducktape::push", %error, "what was lent to an account this device is no longer is still kept here");
                }
                rows.all().await
            })
            .await;
            this.update(cx, |this, cx| this.read(read, cx)).ok();
        });
    }

    /// The rows as this device's store answered them.
    fn read(&mut self, read: Result<Vec<wake::Network>, Phrase>, cx: &mut Context<Self>) {
        let unread = match read {
            Ok(kept) => {
                self.stand(cx);
                self.start_due(&kept, cx);
                None
            }
            Err(error) => {
                let said = error.english();
                tracing::warn!(target: "ducktape::push", error = %said, "this device's push enrollments were not read");
                self.wanted(&[], cx);
                Some(error)
            }
        };
        if self.unread != unread {
            self.unread = unread;
            cx.notify();
        }
    }

    fn start_due(&mut self, kept: &[wake::Network], cx: &mut Context<Self>) {
        let Some((listed, _)) = self.inputs.clone() else {
            return;
        };
        for want in self.wanted(kept, cx) {
            if self.is_due(&want) {
                self.settle(want, cx);
            }
        }
        for url in unheard(&listed, &self.nodes, self.moved) {
            self.reach(url, cx);
        }
    }

    /// What each network should keep of this device now. What was said of any other goes, so a person reads
    /// what they would had the app just started.
    fn wanted(&mut self, kept: &[wake::Network], cx: &mut Context<Self>) -> Vec<Want> {
        let Some((listed, _)) = &self.inputs else {
            return Vec::new();
        };
        let wants = wants(listed, &self.nodes, kept);
        let said = self.held.len();
        self.held
            .retain(|chain, _| wants.iter().any(|want| &want.chain == chain));
        if self.held.len() != said {
            cx.notify();
        }
        wants
    }

    /// Whether `want` is looked at now: a look under way there ends first, and what moved since is then due.
    fn is_due(&self, want: &Want) -> bool {
        let held = self.held.get(&want.chain);
        let moved = held.is_none_or(|held| held.is_due(want, self.moved));
        moved && !self.looks.contains_key(&want.chain)
    }

    fn settle(&mut self, want: Want, cx: &mut Context<Self>) {
        let Some(rows) = self.rows.clone() else {
            return;
        };
        let served = self.nodes.iter().find(|(_, node)| {
            let reached = node.reached.as_ref();
            reached.is_some_and(|reached| {
                (reached.chain == want.chain) & (reached.account == Some(want.account))
            })
        });
        let node = served.map(|(url, _)| url.clone());
        let (device, tongue) = (self.device.clone(), Tongue::of(cx));
        let asked = want.clone();
        let look = cx.spawn(async move |this, cx| {
            let settling = enroll::settle(&*device, &rows, &asked, node, tongue);
            let settled = on_runtime(settling).await;
            this.update(cx, |this, cx| this.settled(&asked.chain, settled, cx))
                .ok();
        });
        self.looks.insert(want.chain.clone(), look);
        let held = self.held.entry(want.chain.clone()).or_insert_with(|| Held {
            want: want.clone(),
            notices: Notices::Setting,
            after: self.moved,
            rerouted: false,
        });
        held.want = want;
        held.after = self.moved;
        held.rerouted = false;
    }

    fn settled(&mut self, chain: &str, settled: Settled<Enrolled>, cx: &mut Context<Self>) {
        let notices = match settled {
            Ok(Enrolled::On) => Notices::On,
            Ok(Enrolled::Off(off)) => Notices::Off(off),
            Err(Failed::Stopped(error)) => {
                let said = error.english();
                tracing::warn!(target: "ducktape::push", chain, error = %said, "not enrolled for pushes");
                Notices::Off(Off::Refused(error))
            }
            Err(Failed::Missed(error)) => {
                let error = error.english();
                tracing::info!(target: "ducktape::push", chain, %error, "a push enrollment not settled yet");
                Notices::Waiting
            }
            Err(Failed::Device(error)) => {
                let said = error.english();
                tracing::warn!(target: "ducktape::push", chain, error = %said, "this device refused what a push enrollment needs");
                Notices::Unkept(error)
            }
        };
        self.looks.remove(chain);
        if let Some(held) = self.held.get_mut(chain) {
            held.notices = notices;
        }
        cx.notify();
        self.look(cx);
    }

    fn reach(&mut self, url: String, cx: &mut Context<Self>) {
        let asked = url.clone();
        let asking = cx.spawn(async move |this, cx| {
            let heard = on_runtime(enroll::reach(asked.clone())).await;
            this.update(cx, |this, cx| this.heard(&asked, heard, cx))
                .ok();
        });
        let node = self.nodes.entry(url).or_default();
        node.after = self.moved;
        node.asking = Some(asking);
    }

    fn heard(&mut self, url: &str, heard: Settled<Reached>, cx: &mut Context<Self>) {
        let (reached, unkept) = match heard {
            Ok(reached) => (Some(reached), None),
            Err(Failed::Device(error)) => {
                let said = error.english();
                tracing::warn!(target: "ducktape::push", url, error = %said, "this device did not say its key there");
                (None, Some(error))
            }
            Err(error) => {
                tracing::debug!(target: "ducktape::push", url, ?error, "a listed node not reached");
                (None, None)
            }
        };
        if let Some(node) = self.nodes.get_mut(url) {
            node.reached = reached;
            node.unkept = unkept;
            node.asking = None;
        }
        cx.notify();
        self.look(cx);
    }
}

/// Who this device is on the networks in its list, as far as their nodes said.
struct Here {
    /// Every listed chain, with this device's account there once a node said one.
    accounts: BTreeMap<String, Option<u64>>,
    /// A listed node has not said its chain, so a network not among these may still be that node's.
    open: bool,
}

impl Here {
    fn of(listed: &[Listed], nodes: &BTreeMap<String, Node>) -> Self {
        let mut here = Here {
            accounts: BTreeMap::new(),
            open: false,
        };
        for node in listed {
            let heard = nodes.get(&node.url).and_then(|node| node.reached.as_ref());
            let Some(chain) = heard.map(|heard| &heard.chain).or(node.chain.as_ref()) else {
                here.open = true;
                continue;
            };
            let account = here.accounts.entry(chain.clone()).or_default();
            *account = account.or(heard.and_then(|heard| heard.account));
        }
        here
    }

    fn has_left(&self, chain: &str) -> bool {
        !self.open && !self.accounts.contains_key(chain)
    }

    /// Not where a node says it has no account there: its enrollment stands until another takes its place.
    fn is_no_longer(&self, chain: &str, account: u64) -> bool {
        match self.accounts.get(chain) {
            Some(now) => now.is_some_and(|now| now != account),
            None => self.has_left(chain),
        }
    }
}

/// What each network should keep of this device: an enrollment for every listed network it has an
/// account on, and none for one that left the list.
fn wants(listed: &[Listed], nodes: &BTreeMap<String, Node>, kept: &[wake::Network]) -> Vec<Want> {
    let mut wants: Vec<Want> = Vec::new();
    let here = Here::of(listed, nodes);
    for node in listed {
        let heard = nodes.get(&node.url).and_then(|node| node.reached.as_ref());
        let Some((heard, account)) = heard.and_then(|heard| Some((heard, heard.account?))) else {
            continue;
        };
        let asked = wants.iter().any(|want| want.chain == heard.chain);
        if !asked && !heard.key.is_empty() {
            wants.push(Want {
                chain: heard.chain.clone(),
                account,
                key: heard.key.clone(),
                keyring: heard.keyring.clone(),
                leaves: false,
            });
        }
    }
    let left = kept.iter().filter(|row| here.has_left(&row.chain));
    wants.extend(left.map(|row| Want {
        chain: row.chain.clone(),
        account: row.account,
        key: row.key.clone(),
        keyring: row.keyring.clone(),
        leaves: true,
    }));
    wants
}

/// The listed nodes to ask who this device is: those not asked yet, and once something moved, those that
/// missed before it and those that knew no account of a device that has one there now.
fn unheard(listed: &[Listed], nodes: &BTreeMap<String, Node>, moved: Moves) -> Vec<String> {
    let due = |listed: &&Listed| {
        nodes.get(&listed.url).is_none_or(|node| {
            (node.missed() || node.is_behind(listed.account)) && node.after != moved
        })
    };
    let urls: BTreeSet<&String> = listed.iter().filter(due).map(|node| &node.url).collect();
    urls.into_iter().cloned().collect()
}

ducktape_locale::sentences!();
