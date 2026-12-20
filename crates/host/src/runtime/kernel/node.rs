//! The node-backed methods and how a view request becomes a task ([`NodeTask`], answering through its [`Claim`]):
//! a read asks the node once and a transport failure is its answer, a write waits in its network's outbox until a
//! block carries it ([`outbox`]), and a subscription is one long task writing items.
use super::super::{consent, picker};
use super::*;
use noded_client::wire as noded;
use view_wire::methods::Method as _;

pub mod artifact;
mod catalog;
mod lane;
mod link;
mod model_seal;
mod processing;
mod storage;
mod traffic;
pub(super) use catalog::{catalog, catalog_put};
pub(super) use lane::{lane_call, own_lane};
pub(super) use link::link_read;
pub(super) use model_seal::model_seal;
pub(super) use processing::slow_blocks;
pub(super) use storage::storage;
pub(super) use traffic::traffic;
mod outbox;
pub(in crate::runtime) use outbox::WriteQueue;
mod standing;
pub(in crate::runtime) use standing::{Carried, carried};
mod bulk;
pub(super) use bulk::spawn_bulk;

pub type Answered = rt::Fut<'static, Answer>;
/// One node-backed method: the node to ask and the request's payload in,
/// the answer out. Not a [`methods::Call`], which is `program.query`'s and
/// `op.submit`'s envelope.
type NodeMethod = fn(Node, Vec<u8>) -> Answered;

pub(in crate::runtime) type Joints = HashMap<(String, String), std::sync::Weak<standing::Joint>>;

/// The node a view's request goes to, and the network its frames name.
#[derive(Clone)]
pub(super) struct Node {
    pub(super) client: RpcClient,
    pub(super) network: String,
    pub(super) seat: Option<backend::NetworkSeat>,
    pub(super) on: super::super::roster::On,
}

impl Node {
    /// The roster the request reads: its network's.
    pub(super) fn roster(&self) -> super::super::Roster {
        self.on.roster()
    }

    /// What signs its queries: a recipient's reader key, else the key seated
    /// for its network or the device's reader.
    pub(super) fn signer(&self) -> std::sync::Arc<dyn noded_client::Signer> {
        match (self.on.reader(), &self.seat) {
            (Some(reader), _) => reader,
            (None, Some(seat)) => seat.query_signer(),
            (None, None) => crate::contract::os().reader(),
        }
    }

    /// Its network's seat, whose key signs its frames; none before a node of it was connected.
    pub(super) fn seat(&self) -> Result<backend::NetworkSeat, wire::Error> {
        self.seat.clone().ok_or_else(locked)
    }
}

fn locked() -> wire::Error {
    wire::Error::new(
        refusal::SESSION_LOCKED,
        "this device's key is locked; unlock it first",
    )
}

/// A refusal the transport produced, not the node's own word.
pub(super) fn transport_failed(refusal: &wire::Error) -> bool {
    matches!(
        refusal.code.as_str(),
        refusal::RPC_CLIENT | refusal::NODE_FAILED
    )
}

/// Runs `method` on the connected node as a task, asking once: a transport
/// failure is the answer, and the view decides whether to ask again.
pub(super) fn spawn_asked(
    view: &mut View,
    id: u64,
    payload: &[u8],
    method: NodeMethod,
    stage: &'static str,
) {
    let asked = move |node, ask, _| method(node, ask);
    spawn_method(view, id, payload, asked, stage, None, None);
}

pub(super) fn spawn_submit(view: &mut View, id: u64, payload: &[u8]) {
    let write = submit(view.program);
    let stage = "host_call.op.submit";
    spawn_method(view, id, payload, write, stage, None, Some(Follow::Write));
}

pub(super) fn held(view: &mut View, id: u64, payload: &[u8]) {
    if !payload.is_empty() {
        view.refuse(id, refusal::MALFORMED_REQUEST, "`op.held` takes no payload");
        return;
    }
    let Some(node) = connected(view, id) else {
        return;
    };
    let Some(asks) = node
        .on
        .get()
        .map(|network| network.outbox.asks().downgrade())
    else {
        view.refuse(id, refusal::NOT_CONNECTED, outbox::UNOWNED);
        return;
    };
    let program = view.program;
    spawn_host_subscription(view, id, move |items| {
        outbox::hear(node.seat, asks, program, items)
    });
}

/// `op.submit` of an op the person confirms first (`consent::needed`):
/// only the person's activation opens the dialog, taken here at the press
/// as `link.open` takes it (a view resubmitting after Cancel, or asking on
/// a clock, gets `needs_gesture` and no second card); refused
/// `session_locked` at once with no key to sign it (no dialog that cannot
/// lead to a signature); else its task asks the person ([`Asking`]) and
/// runs it as [`spawn_asked`] once they approve, refused
/// `consent_refused` otherwise.
pub(super) fn spawn_consented(
    view: &mut View,
    id: u64,
    payload: &[u8],
    call: methods::Call,
    words: consent::Words,
) {
    if !may_ask(view, id) {
        return;
    }
    let asking = Asking {
        waiting: consent::waiting(),
        program: view.program,
        instance: view.instance,
        words,
        call: Some(call),
        sealing: None,
    };
    let write = submit(view.program);
    spawn_method(
        view,
        id,
        payload,
        write,
        "host_call.op.submit",
        Some(asking),
        Some(Follow::Write),
    );
}

pub(super) fn spawn_model_seal(view: &mut View, id: u64, payload: &[u8]) {
    let (to, asks_consent) = match methods::OpModelSeal::decode_request(payload) {
        Ok(methods::ModelSealAsk::Begin { .. }) => {
            return spawn_asked(view, id, payload, model_seal, "host_call.op.model_seal");
        }
        Ok(methods::ModelSealAsk::Finish { to, .. }) => (to, true),
        Ok(methods::ModelSealAsk::Key { to, .. }) => (to, false),
        Err(error) => return view.refuse(id, refusal::MALFORMED_REQUEST, error.to_string()),
    };
    if let Err(why) = runs_on_the_network(view, &to.program) {
        return view.refuse(id, refusal::MALFORMED_REQUEST, why);
    }
    if !asks_consent {
        return spawn_asked(view, id, payload, model_seal, "host_call.op.model_seal");
    }
    if !may_ask(view, id) {
        return;
    }
    let asking = Asking {
        waiting: consent::waiting(),
        program: view.program,
        instance: view.instance,
        words: consent::sealing(view.program, &to.node, &to.program),
        call: None,
        sealing: Some(to.node),
    };
    spawn_method(
        view,
        id,
        payload,
        |node, ask, _| model_seal(node, ask),
        "host_call.op.model_seal",
        Some(asking),
        None,
    );
}

fn runs_on_the_network(view: &View, program: &str) -> Result<(), String> {
    let runs = matches!(view.connection.on.roster().code(program), Some((_, false)));
    match runs {
        true => Ok(()),
        false => Err(format!(
            "\"{program}\" is no program this network runs, so no node opens an account sealed for it"
        )),
    }
}

pub(super) fn allow(view: &mut View, id: u64, payload: &[u8], own: Option<u64>) {
    let target = match methods::decode::<String>(payload) {
        Ok(target) => target.trim().to_owned(),
        Err(error) => return view.refuse(id, refusal::MALFORMED_REQUEST, error),
    };
    if target.is_empty() {
        return view.refuse(
            id,
            refusal::MALFORMED_REQUEST,
            "`op.allow` names no program",
        );
    }
    let roles = view.connection.on.roster().roles();
    let words = match consent::allowing(view.program, roles.as_ref(), &target, own) {
        Ok(Some(words)) if !view.allowed.holds(&target) => words,
        Ok(_) => return view.reply(id, Ok(Vec::new())),
        Err(why) => return view.refuse(id, refusal::MALFORMED_REQUEST, why),
    };
    if !may_ask(view, id) {
        return;
    }
    let asking = Asking {
        waiting: consent::waiting(),
        program: view.program,
        instance: view.instance,
        words,
        call: None,
        sealing: None,
    };
    let allowed = view.allowed.clone();
    let given = move |_: Node, _: Vec<u8>, _: Claim| -> Answered {
        Box::pin(async move {
            allowed.give(target);
            Ok(Vec::new())
        })
    };
    let stage = "host_call.op.allow";
    spawn_method(view, id, payload, given, stage, Some(asking), None);
}

fn may_ask(view: &mut View, id: u64) -> bool {
    if !view.take_activation() {
        view.refuse(
            id,
            refusal::NEEDS_GESTURE,
            "this op asks the person and needs a press or key",
        );
        return false;
    }
    if !(view.connection.seat.as_ref()).is_some_and(backend::NetworkSeat::seated) {
        view.refuse(
            id,
            refusal::SESSION_LOCKED,
            "this device's key is locked; unlock it first",
        );
        return false;
    }
    connected(view, id).is_some()
}

/// A consented op's ask, made by its task: the card goes up only once its
/// words are whole, and goes with the task (aborted with its view, the ask
/// is never queued or is withdrawn).
struct Asking {
    /// the queue the request came in on (`consent::queue_in`)
    waiting: &'static consent::Queue,
    program: &'static str,
    instance: u64,
    words: consent::Words,
    call: Option<methods::Call>,
    sealing: Option<Vec<u8>>,
}

impl Asking {
    /// The person's yes: the op described into the words where they show
    /// the target's own description (its size when the target's describe
    /// program reads nothing or fails), the ask queued and
    /// the shell woken, and its answer. `consent_refused` for anything but
    /// Approve, and while another ask of this view waits.
    async fn yes(self, node: &Node) -> Result<(), wire::Error> {
        let Asking {
            waiting,
            program,
            instance,
            mut words,
            call,
            sealing,
        } = self;
        if let Some(removal) = words.removal.clone()
            && let Some(call) = &call
        {
            let keys = held_keys(node, &call.target, removal.account).await;
            words.removing(&keys, &node.signer().public_key());
        }
        if let Some(key) = sealing {
            words.held_by(halo_owner(node, &key).await?);
        }
        if words.described
            && let Some(call) = call
        {
            let len = call.body.len();
            let described = super::describe::described(node, &call.target, call.body)
                .await
                .ok()
                .flatten();
            words.describe(described.as_ref(), len);
        }
        let refused = |message: &str| wire::Error::new(refusal::CONSENT_REFUSED, message);
        let Some(mut told) = consent::queue_in(waiting, program, instance, words) else {
            return Err(refused(
                "another confirmation for this view is still waiting",
            ));
        };
        consent::moved();
        match told.answer().await {
            Some(true) => Ok(()),
            _ => Err(refused("the person did not confirm")),
        }
    }
}

async fn halo_owner(node: &Node, key: &[u8]) -> Result<Option<u64>, wire::Error> {
    let asked = abi::encode(&halo_contract::Query::Node { key: key.to_vec() });
    let answer = node
        .client
        .role_query(
            noded::Layer::Confirmed,
            &*node.signer(),
            node.network.as_bytes(),
            abi::role::HALO,
            asked,
        )
        .await
        .map_err(|asked| wire::Error::new(refusal::RPC_CLIENT, asked.to_string()))?;
    match abi::decode::<halo_contract::Reply>(&answer) {
        Ok(halo_contract::Reply::Node(Some(listed))) => Ok(listed.owner),
        Ok(halo_contract::Reply::Node(None)) => Err(wire::Error::new(
            refusal::MALFORMED_REQUEST,
            "no halo node has the key this sign-in would be sealed for",
        )),
        _ => Err(wire::Error::new(
            refusal::NODE_FAILED,
            "halo did not answer its Node query with a node",
        )),
    }
}

async fn held_keys(node: &Node, target: &str, account: u64) -> Vec<identity::Key> {
    let ask = abi::encode(&identity::Query::Get { number: account });
    let answer = backend::signed_query(
        &node.client,
        backend::Layer::Confirmed,
        &*node.signer(),
        &node.network,
        target,
        ask,
    )
    .await;
    match answer
        .ok()
        .and_then(|bytes| abi::decode::<identity::Reply>(&bytes).ok())
    {
        Some(identity::Reply::Account(Some(account))) => account.keys().to_vec(),
        _ => Vec::new(),
    }
}

/// `stage` names the call in the perf registry (`host_call.<kind>`): its
/// latency from here to the reply. `asking`, when given, is the person's yes the task asks for before it asks the
/// node at all ([`Asking::yes`]).
#[allow(clippy::too_many_arguments, reason = "one spawn, every node method")]
fn spawn_method(
    view: &mut View,
    id: u64,
    payload: &[u8],
    method: impl FnOnce(Node, Vec<u8>, Claim) -> Answered + rt::MaybeSend + 'static,
    stage: &'static str,
    asking: Option<Asking>,
    follows: Option<Follow>,
) {
    let ask = payload.to_vec();
    let Some(node) = connected(view, id) else {
        return;
    };
    let slot = view.replies.admit();
    let replies = view.replies.clone();
    let claim = Claim::default();
    let held = claim.clone();
    let key = view.perf_key();
    // not a `perf::Timer`: its drop would record a call cancelled by the
    // view, which never got a reply
    let asked = crate::perf::on().then(rt::time::Instant::now);
    run(view, id, slot, follows, claim, async move {
        if let Some(asking) = asking
            && let Err(refused) = asking.yes(&node).await
        {
            replies.answer(&held, id, Err(refused), true);
            return;
        }
        let result = method(node, ask, held.clone()).await;
        if let Some(asked) = asked {
            crate::perf::record(key, stage, asked.elapsed().as_micros() as u64);
        }
        replies.answer(&held, id, result, true);
    });
}

/// Every task starts here: an in-flight slot ([`Replies::admit`]), then
/// [`run`]. The task answers request `id` through `claim`
/// ([`Replies::answer`]).
fn start(
    view: &mut View,
    id: u64,
    follows: Option<Follow>,
    claim: Claim,
    task: impl std::future::Future<Output = ()> + rt::MaybeSend + 'static,
) {
    let slot = view.replies.admit();
    run(view, id, slot, follows, claim, task);
}

/// `task` on [`handle`] holding its `slot`, its [`NodeTask`] kept in
/// `view.tasks` (finished ones pruned) so it is aborted with the view.
fn run(
    view: &mut View,
    id: u64,
    slot: InFlight,
    follows: Option<Follow>,
    claim: Claim,
    task: impl std::future::Future<Output = ()> + rt::MaybeSend + 'static,
) {
    let task = rt::task::spawn(async move {
        let _slot = slot;
        task.await;
    });
    view.tasks
        .retain(|(_, pending)| !pending.task.is_finished());
    view.tasks.push((
        id,
        NodeTask {
            task,
            follows,
            claim,
        },
    ));
}

/// One SUBSCRIPTION's writing end, handed to the loop that feeds it: every
/// item goes through the same park as a node socket's, so a source that
/// outruns the redraw waits for the redraw that takes its item.
pub(in crate::runtime) struct Items {
    replies: std::sync::Arc<Replies>,
    drained: tokio::sync::watch::Receiver<()>,
    claim: Claim,
    id: u64,
}

impl Items {
    /// One more item. `false` when the view is gone or the subscription
    /// was taken from this task (a reconnect opened it again): it should
    /// end — the caller returns, and everything it holds is dropped.
    pub(in crate::runtime) async fn send(&mut self, result: Answer) -> bool {
        self.replies
            .subscription_item(&mut self.drained, &self.claim, self.id, result)
            .await
    }

    /// The refusal that ends the subscription.
    pub(super) fn last(&self, refusal: wire::Error) {
        self.end(Err(refusal));
    }

    pub(super) fn end(&self, last: Answer) {
        self.replies.answer(&self.claim, self.id, last, true);
    }
}

pub(super) fn spawn_subscription<Body, Fut>(view: &mut View, id: u64, follows: Follow, body: Body)
where
    Body: FnOnce(Items) -> Fut + rt::MaybeSend + 'static,
    Fut: std::future::Future<Output = ()> + rt::MaybeSend + 'static,
{
    let replies = view.replies.clone();
    let claim = Claim::default();
    let items = Items {
        drained: replies.drains(),
        replies,
        claim: claim.clone(),
        id,
    };
    start(view, id, Some(follows), claim, body(items));
}

/// A subscription fed by the app itself, not the node (`store.changes`,
/// `host.screen`): a reconnect leaves it running ([`Follow::Host`]).
#[cfg(test)]
pub(in crate::runtime) fn hold_for_test(
    view: &mut View,
    id: u64,
    task: impl std::future::Future<Output = ()> + rt::MaybeSend + 'static,
) {
    view.tasks.push((
        id,
        NodeTask {
            task: rt::task::spawn(task),
            follows: None,
            claim: Claim::default(),
        },
    ));
}

pub(in crate::runtime) fn spawn_host_subscription<Body, Fut>(view: &mut View, id: u64, body: Body)
where
    Body: FnOnce(Items) -> Fut + rt::MaybeSend + 'static,
    Fut: std::future::Future<Output = ()> + rt::MaybeSend + 'static,
{
    spawn_subscription(view, id, Follow::Host, body);
}

/// Runs `future` on the kernel runtime and delivers its result as the one
/// reply to request `id`; counted in flight, aborted with the view. For a
/// host method that waits on something other than the node (`notify.post`
/// waits on its banner, `store.*` on its file).
pub(in crate::runtime) fn spawn_reply(
    view: &mut View,
    id: u64,
    future: impl std::future::Future<Output = Answer> + rt::MaybeSend + 'static,
) {
    let replies = view.replies.clone();
    let claim = Claim::default();
    let held = claim.clone();
    start(view, id, None, claim, async move {
        replies.answer(&held, id, future.await, true);
    })
}

/// The node to ask, the one the view's own connection names, or `None`
/// with the request REFUSED: `stale_connection` for a view from before the
/// app's last (re)connect, `not_connected` without a node.
pub(super) fn connected(view: &mut View, id: u64) -> Option<Node> {
    if view.connection.stale() {
        view.refuse(
            id,
            refusal::STALE_CONNECTION,
            "view belongs to a previous network connection",
        );
        return None;
    }
    let reader = view
        .recipient
        .as_ref()
        .and_then(|recipient| recipient.reader.clone());
    let node = node_on(&view.connection).map(|node| Node {
        on: node.on.clone().reading_as(reader),
        ..node
    });
    if node.is_none() {
        view.refuse(id, refusal::NOT_CONNECTED, "not connected to a node");
    }
    node
}

/// The node `connection` names, if it names one.
fn node_on(connection: &super::super::Connection) -> Option<Node> {
    match (&connection.client, &connection.network) {
        (Some(client), network) if !network.is_empty() => Some(Node {
            client: client.clone(),
            network: network.clone(),
            seat: connection.seat.clone(),
            on: connection.on.clone(),
        }),
        _ => None,
    }
}

pub(in crate::runtime) fn reconnected(view: &mut View, connection: &super::super::Connection) {
    view.joints.clear();
    for (id, mut task) in std::mem::take(&mut view.tasks) {
        let goes_on = matches!(task.follows, Some(Follow::Host | Follow::Write));
        if goes_on {
            view.tasks.push((id, task));
            continue;
        }
        // taken from the task before anything is answered for it: a
        // request its task already ended (a subscription the old node
        // ended, a reply not yet pruned) stays ended, and whatever the
        // aborting task still sends is dropped
        if !view.replies.take(&task.claim) {
            continue;
        }
        let follows = task.follows.take();
        // dropped, it aborts: the old connection's socket goes with it
        drop(task);
        match (follows, node_on(connection)) {
            (Some(Follow::Changes(program)), Some(node)) => {
                view.replies
                    .item(id, Ok(methods::encode(&None::<methods::Change>)), false);
                follow_changes(view, id, node, program);
            }
            (Some(Follow::Heads), Some(node)) => follow_heads(view, id, node),
            (Some(Follow::Watch(call)), Some(node)) => follow_watch(view, id, node, call),
            (Some(Follow::Live(follows)), Some(_)) => super::live::reopen(view, id, follows),
            _ => view.refuse(id, refusal::STALE_CONNECTION, "network connection changed"),
        }
    }
    if let Some(node) = node_on(connection) {
        outbox::reached(&node);
    }
}

/// `program.changes <program>`: one item per block that wrote to the program,
/// carrying the keys it wrote.
pub(super) fn changes(view: &mut View, id: u64, payload: &[u8]) {
    let program = methods::decode::<String>(payload)
        .unwrap_or_default()
        .trim()
        .to_owned();
    if program.is_empty() {
        view.refuse(
            id,
            refusal::MALFORMED_REQUEST,
            "`program.changes` names no program",
        );
        return;
    }
    let Some(node) = connected(view, id) else {
        return;
    };
    follow_changes(view, id, node, program);
}

enum Heard {
    Back,
    /// It is no longer wanted: it lets go of the feed, and the last
    /// follower gone, the socket closes.
    Away,
    /// The feed's next item for the view.
    Item(Answer),
}

fn follow_changes(view: &mut View, id: u64, node: Node, program: String) {
    standing::join(view, id, node, program, None);
}

pub(super) fn watch(view: &mut View, id: u64, payload: &[u8]) {
    let Some(call) = enveloped(view, id, payload) else {
        return;
    };
    let Some(node) = connected(view, id) else {
        return;
    };
    follow_watch(view, id, node, call);
}

fn follow_watch(view: &mut View, id: u64, node: Node, call: methods::Call) {
    standing::join(view, id, node, call.target.clone(), Some(call));
}

fn follow(view: &mut View, id: u64, node: Node) {
    let replies = view.replies.clone();
    let mut wanted = Wanted::of(view);
    // joined before the socket can send anything, where it may join now
    let mut joined = wanted.now().then(|| heads_feed(&node.client));
    let claim = Claim::default();
    let held = claim.clone();
    start(view, id, Some(Follow::Heads), claim, async move {
        let mut drained = replies.drains();
        loop {
            let heard = match &joined {
                None => {
                    wanted.until(true).await;
                    Heard::Back
                }
                Some((_, slot)) => tokio::select! {
                    item = slot.take() => Heard::Item(item),
                    () = wanted.until(false) => Heard::Away,
                },
            };
            let item = match heard {
                Heard::Away => {
                    joined = None;
                    continue;
                }
                Heard::Back => {
                    joined = Some(heads_feed(&node.client));
                    continue;
                }
                // a node that did not take the socket ends the subscription with why
                Heard::Item(Err(refused)) => {
                    replies.answer(&held, id, Err(refused), true);
                    return;
                }
                Heard::Item(item) => item,
            };
            // a view that stops taking items (its app behind another)
            // holds no socket while it does not
            let told = tokio::select! {
                told = replies.subscription_item(&mut drained, &held, id, item) => told,
                () = wanted.until(false) => {
                    joined = None;
                    continue;
                }
            };
            if !told {
                return;
            }
        }
    });
}

/// `program.changes`' word to re-read everything (`None`).
fn reread() -> Vec<u8> {
    methods::encode(&None::<methods::Change>)
}

/// When a view's node subscription holds its socket ([`wanted`]), as
/// its app and its screen move. A phone behind another
/// app, or on a tab whose panes are seated but not shown, asks the node
/// nothing for them: its notices come by push. A desktop pane keeps its
/// feeds while it is presented, focused or not.
struct Wanted {
    front: tokio::sync::watch::Receiver<bool>,
    /// the view's screen, where it gates the feeds
    /// (`OsFacts::feeds_follow_screen`; never a notifier's)
    on_screen: Option<tokio::sync::watch::Receiver<bool>>,
    presented: Option<tokio::sync::watch::Receiver<bool>>,
}

impl Wanted {
    fn of(view: &View) -> Self {
        let gated = crate::contract::os().facts().feeds_follow_screen && view.notifier.is_none();
        Self {
            front: view.in_front.clone(),
            on_screen: gated.then(|| view.on_screen.subscribe()),
            presented: view.notifier.is_none().then(|| view.presented.subscribe()),
        }
    }

    fn now(&self) -> bool {
        let shown = self.on_screen.as_ref().map(|shown| *shown.borrow());
        let presented = self.presented.as_ref().map(|presented| *presented.borrow());
        wanted(*self.front.borrow(), shown, presented)
    }

    /// Once it is wanted (`true`), or once it no longer is.
    async fn until(&mut self, wanted: bool) {
        while self.now() != wanted {
            let Self {
                front,
                on_screen,
                presented,
            } = self;
            // a value whose sender is gone moves no more
            let front = async {
                if front.changed().await.is_err() {
                    std::future::pending::<()>().await;
                }
            };
            tokio::select! {
                () = front => {}
                () = moved(on_screen) => {}
                () = moved(presented) => {}
            }
        }
    }
}

async fn moved(watched: &mut Option<tokio::sync::watch::Receiver<bool>>) {
    let moved = match watched {
        Some(watched) => watched.changed().await.is_ok(),
        None => false,
    };
    if !moved {
        std::future::pending::<()>().await;
    }
}

/// Whether a view's node subscription is wanted now: while the app is in
/// front, where the view's screen gates it while that is on screen, and while it is presented.
fn wanted(in_front: bool, on_screen: Option<bool>, presented: Option<bool>) -> bool {
    in_front && on_screen.unwrap_or(true) && presented.unwrap_or(true)
}

struct Feed<T> {
    followers: Followers<T>,
    socket: rt::task::Task,
}

type Followers<T> = std::sync::Arc<Mutex<Fanout<T>>>;

struct Fanout<T> {
    slots: Vec<std::sync::Weak<Slot<T>>>,
    newest: Option<T>,
    ended: bool,
}

impl<T: Clone> Fanout<T> {
    fn send(&mut self, item: T) {
        self.slots.retain(|follower| match follower.upgrade() {
            Some(slot) => {
                slot.offer(item.clone());
                true
            }
            None => false,
        });
    }
}

type Merge<T> = fn(Option<T>, T) -> T;

struct Slot<T> {
    pending: Mutex<Option<T>>,
    filled: tokio::sync::Notify,
    merge: Merge<T>,
}

impl<T> Slot<T> {
    fn merging(merge: Merge<T>) -> Self {
        Slot {
            pending: Mutex::new(None),
            filled: tokio::sync::Notify::new(),
            merge,
        }
    }

    fn offer(&self, item: T) {
        let mut pending = self
            .pending
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *pending = Some((self.merge)(pending.take(), item));
        self.filled.notify_one();
    }

    async fn take(&self) -> T {
        loop {
            let pending = self
                .pending
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .take();
            if let Some(item) = pending {
                return item;
            }
            self.filled.notified().await;
        }
    }
}

/// What a slot holds once `item` comes to it holding `pending`: the item,
/// when the view took the last; a refusal, which ends the subscription,
/// whatever else is there; otherwise the word to re-read (`None`), for the
/// view to read what moved since it last took one.
fn coalesced(pending: Option<Answer>, item: Answer) -> Answer {
    match (pending, item) {
        (None, item) => item,
        (Some(Err(refused)), _) | (_, Err(refused)) => Err(refused),
        (Some(Ok(_)), Ok(_)) => Ok(reread()),
    }
}

fn newest(pending: Option<Answer>, item: Answer) -> Answer {
    match (pending, item) {
        (Some(Err(refused)), _) => Err(refused),
        (_, item) => item,
    }
}

impl<T> Drop for Feed<T> {
    fn drop(&mut self) {
        self.followers
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .ended = true;
        self.socket.abort();
    }
}

/// A feed socket task's hold on its followers: should the task die before it ended them (a
/// panic unwinding it), its drop ends them with why, so none waits on a feed nothing feeds.
struct Dying<T, F: FnOnce(wire::Error)> {
    followers: Followers<T>,
    end: Option<F>,
}

impl<T, F: FnOnce(wire::Error)> Dying<T, F> {
    fn new(followers: &Followers<T>, end: F) -> Self {
        Self {
            followers: followers.clone(),
            end: Some(end),
        }
    }
}

impl<T, F: FnOnce(wire::Error)> Drop for Dying<T, F> {
    fn drop(&mut self) {
        let ended = self
            .followers
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .ended;
        if let (false, Some(end)) = (ended, self.end.take()) {
            end(wire::Error::new(
                refusal::HOST_FAULT,
                "the feed's task died before it ended",
            ));
        }
    }
}

/// Each block that wrote to one program, heard without what it wrote.
pub struct Writes {
    heard: tokio::sync::mpsc::Receiver<()>,
    follower: rt::task::Task,
}

impl Writes {
    pub async fn next(&mut self) -> Option<()> {
        self.heard.recv().await
    }

    #[cfg(test)]
    pub(crate) fn idle() -> (tokio::sync::mpsc::Sender<()>, Self) {
        let (tell, heard) = tokio::sync::mpsc::channel(1);
        let follower = rt::task::spawn(std::future::pending());
        (tell, Self { heard, follower })
    }
}

impl Drop for Writes {
    fn drop(&mut self) {
        self.follower.abort();
    }
}

/// Each new head's height, from the one heads feed the kernel keeps per node.
pub struct Heights {
    heard: tokio::sync::watch::Receiver<u64>,
    follower: rt::task::Task,
}

impl Heights {
    pub async fn next(&mut self) -> Option<u64> {
        self.heard.changed().await.ok()?;
        Some(*self.heard.borrow_and_update())
    }
}

impl Drop for Heights {
    fn drop(&mut self) {
        self.follower.abort();
    }
}

pub fn heights(client: &RpcClient) -> Heights {
    let (tell, heard) = tokio::sync::watch::channel(0);
    let (feed, slot) = heads_feed(client);
    let follower = rt::task::spawn(async move {
        let _feed = feed;
        while let Ok(head) = slot.take().await {
            match methods::decode::<methods::Head>(&head) {
                Ok(head) => {
                    tell.send_replace(head.height);
                }
                Err(_) => return,
            }
        }
    });
    Heights { heard, follower }
}

pub fn writes(client: &RpcClient, program: &str) -> Writes {
    let (tell, heard) = tokio::sync::mpsc::channel(1);
    let (feed, slot) = changes_feed(client, program);
    let follower = rt::task::spawn(async move {
        let _feed = feed;
        loop {
            match slot.take().await.change {
                Some(Ok(_)) => {
                    let _ = tell.try_send(());
                }
                Some(Err(_)) => return,
                None => {}
            }
        }
    });
    Writes { heard, follower }
}

type Feeds<K, T> = HashMap<K, std::sync::Weak<Feed<T>>>;

type Changes = (
    std::sync::Arc<Feed<standing::Delivery>>,
    std::sync::Arc<Slot<standing::Delivery>>,
);

type Heads = (std::sync::Arc<Feed<Answer>>, std::sync::Arc<Slot<Answer>>);

fn changes_feed(client: &RpcClient, program: &str) -> Changes {
    type Kept = Feeds<(String, String), standing::Delivery>;
    static FEEDS: OnceLock<Mutex<Kept>> = OnceLock::new();
    let key = (client.endpoint().to_owned(), program.to_owned());
    let open = |followers| {
        let standings = standings_of(client, program);
        let socket = standing::socket(client.clone(), program.to_owned(), followers, standings);
        rt::task::spawn(socket)
    };
    joined(
        FEEDS.get_or_init(Mutex::default),
        key,
        standing::delivered,
        open,
    )
}

fn standings_of(client: &RpcClient, program: &str) -> std::sync::Arc<standing::Standings> {
    type Kept = HashMap<(String, String), std::sync::Weak<standing::Standings>>;
    static KEPT: OnceLock<Mutex<Kept>> = OnceLock::new();
    let mut kept = KEPT
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let key = (client.endpoint().to_owned(), program.to_owned());
    if let Some(standings) = kept.get(&key).and_then(std::sync::Weak::upgrade) {
        return standings;
    }
    kept.retain(|_, standings| standings.strong_count() > 0);
    let standings = std::sync::Arc::new(standing::Standings::default());
    kept.insert(key, std::sync::Arc::downgrade(&standings));
    standings
}

fn heads_feed(client: &RpcClient) -> Heads {
    static FEEDS: OnceLock<Mutex<Feeds<String, Answer>>> = OnceLock::new();
    let open = |followers| rt::task::spawn(heads_socket(client.clone(), followers));
    joined(
        FEEDS.get_or_init(Mutex::default),
        client.endpoint().to_owned(),
        newest,
        open,
    )
}

fn joined<K: std::hash::Hash + Eq, T: Clone>(
    feeds: &Mutex<Feeds<K, T>>,
    key: K,
    merge: Merge<T>,
    open: impl FnOnce(Followers<T>) -> rt::task::Task,
) -> (std::sync::Arc<Feed<T>>, std::sync::Arc<Slot<T>>) {
    let mut feeds = feeds
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let slot = std::sync::Arc::new(Slot::merging(merge));
    let follower = std::sync::Arc::downgrade(&slot);
    let running = feeds
        .get(&key)
        .and_then(std::sync::Weak::upgrade)
        .filter(|feed| !feed.socket.is_finished());
    if let Some(feed) = running {
        let mut fanout = feed
            .followers
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if !fanout.ended {
            if let Some(item) = fanout.newest.clone() {
                slot.offer(item);
            }
            fanout.slots.push(follower);
            drop(fanout);
            return (feed, slot);
        }
    }
    feeds.retain(|_, feed| feed.strong_count() > 0);
    let followers: Followers<T> = std::sync::Arc::new(Mutex::new(Fanout {
        slots: vec![follower],
        newest: None,
        ended: false,
    }));
    let socket = open(followers.clone());
    let feed = std::sync::Arc::new(Feed { followers, socket });
    feeds.insert(key, std::sync::Arc::downgrade(&feed));
    (feed, slot)
}

pub(super) fn heads(view: &mut View, id: u64, payload: &[u8]) {
    if !payload.is_empty() {
        view.refuse(
            id,
            refusal::MALFORMED_REQUEST,
            "`chain.heads` takes no payload",
        );
        return;
    }
    let Some(node) = connected(view, id) else {
        return;
    };
    follow_heads(view, id, node);
}

fn follow_heads(view: &mut View, id: u64, node: Node) {
    follow(view, id, node);
}

fn end<T: Clone>(followers: &Followers<T>, item: T) {
    let mut fanout = followers
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    fanout.ended = true;
    fanout.send(item);
}

fn tell_newest(followers: &Followers<Answer>, head: noded::Head) {
    let item = Ok(methods::encode(&methods::Head {
        height: head.height,
        time: head.time,
        id: head.id,
    }));
    let mut fanout = followers
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    fanout.newest = Some(item.clone());
    fanout.send(item);
}

async fn heads_socket(client: RpcClient, followers: Followers<Answer>) {
    use futures::StreamExt as _;
    let _dying = Dying::new(&followers, |refusal: wire::Error| {
        end(&followers, Err(refusal))
    });
    let mut block_time_ms = client.block_time();
    let mut away = false;
    loop {
        if block_time_ms.is_none() {
            block_time_ms = client
                .status()
                .await
                .ok()
                .map(|status| status.block_time_ms);
        }
        let lost = match client.heads_kept().await {
            Ok(mut heads) => {
                away = false;
                if block_time_ms.is_none() {
                    block_time_ms = client
                        .status()
                        .await
                        .ok()
                        .map(|status| status.block_time_ms);
                }
                while let Some(Ok(head)) = heads.next().await {
                    tell_newest(&followers, head);
                }
                "the socket closed".to_owned()
            }
            Err(error) if error.refused_by_the_node() => {
                tracing::debug!(target: "ducktape::app", %error, "heads stream not opened");
                end(&followers, Err(refused(error)));
                return;
            }
            Err(error) => error.to_string(),
        };
        if !std::mem::replace(&mut away, true) {
            tracing::warn!(target: "ducktape::app", reason = lost,
                "heads stream lost: it opens again once the node answers");
        }
        match client.answering(block_time_ms).await {
            Ok(answered) => block_time_ms = Some(answered),
            Err(error) => {
                end(&followers, Err(refused(error)));
                return;
            }
        }
    }
}

/// A running request or subscription; dropping it aborts the task, which is
/// how a cancel, a swap or a teardown stops a socket waiting on the node.
pub(in crate::runtime) struct NodeTask {
    task: rt::task::Task,
    /// What a node subscription follows, which [`reconnected`] opens again
    /// on a new connection; `None` for a request answered once.
    follows: Option<Follow>,
    /// The task's hold on its request, which a reconnect takes from it.
    claim: Claim,
}

/// A subscription, as a reconnect opens it again.
pub(super) enum Follow {
    /// `program.changes` of this program.
    Changes(String),
    Watch(methods::Call),
    /// `chain.heads`.
    Heads,
    /// A `live.*` request (`live.rs`).
    Live(super::live::LiveFollow),
    /// The app's own feed: it goes on as it is.
    Host,
    /// A write its network's outbox holds: it goes on, through the new node.
    Write,
}

impl Drop for NodeTask {
    fn drop(&mut self) {
        self.task.abort();
    }
}

fn call_of(ask: &[u8]) -> Result<methods::Call, wire::Error> {
    let call: methods::Call = methods::decode(ask).map_err(malformed)?;
    let target = call.target.trim();
    match program::is_id(target) {
        true => Ok(methods::Call {
            target: target.to_owned(),
            body: call.body,
        }),
        false => Err(malformed("request names no target")),
    }
}

/// The envelope of `program.query` or `op.submit` from `view`; `None`
/// with the request refused `malformed_request` when it names no
/// program. Any program may be named: whether a view may read or write
/// it is that program's to decide, never the view's manifest's. The task
/// decodes the envelope again: a string and the bytes, cheaper than
/// carrying it.
pub(super) fn enveloped(view: &mut View, id: u64, payload: &[u8]) -> Option<methods::Call> {
    match call_of(payload) {
        Ok(call) => Some(call),
        Err(refusal) => {
            view.reply(id, Err(refusal));
            None
        }
    }
}

pub(super) fn query(node: Node, ask: Vec<u8>) -> Answered {
    Box::pin(async move {
        let call = call_of(&ask)?;
        let layer = node.client.known_capabilities().await.read_layer();
        backend::signed_query(
            &node.client,
            layer,
            &*node.signer(),
            &node.network,
            &call.target,
            call.body,
        )
        .await
    })
}

/// What a host call reads the chain through: each read a query of a program, signed as the
/// view's own queries are.
pub(in crate::runtime) struct Reads(Node);

impl Reads {
    pub(in crate::runtime) async fn read(&self, target: &str, body: Vec<u8>) -> Answer {
        let ask = methods::encode(&methods::Call {
            target: target.to_owned(),
            body,
        });
        query(self.0.clone(), ask).await
    }
}

/// A host call that reads the chain, as many reads as it needs, then answers the view.
pub(in crate::runtime) fn spawn_reads(
    view: &mut View,
    id: u64,
    stage: &'static str,
    then: impl FnOnce(Reads) -> Answered + rt::MaybeSend + 'static,
) {
    let read = move |node: Node, _: Vec<u8>, _: Claim| -> Answered { then(Reads(node)) };
    spawn_method(view, id, &[], read, stage, None, None);
}

/// `call` as this device signs it: identity's `Create` or `AddKey` in its invited form while the
/// device holds a standing invite to the node (`backend::identity::invited_op`), and whether it
/// uses that invite up.
async fn invited(node: &Node, call: methods::Call) -> (methods::Call, bool) {
    let op = abi::decode::<identity::Op>(&call.body).ok();
    let binds = matches!(
        op,
        Some(identity::Op::Create { .. } | identity::Op::AddKey { .. })
    );
    let (Some(op), true, Ok(seat)) = (op, binds, node.seat()) else {
        return (call, false);
    };
    let to_identity = node.client.bound(abi::role::IDENTITY).await.ok();
    if to_identity.as_deref() != Some(call.target.as_str()) {
        return (call, false);
    }
    let (op, spends) = crate::backend::identity::invited_op(&node.client, &seat, op).await;
    let call = methods::Call {
        target: call.target,
        body: abi::encode(&op),
    };
    (call, spends)
}

fn submit(
    program: &'static str,
) -> impl FnOnce(Node, Vec<u8>, Claim) -> Answered + rt::MaybeSend + 'static {
    move |node: Node, ask: Vec<u8>, _: Claim| -> Answered {
        Box::pin(async move {
            let call = call_of(&ask)?;
            let guest = node.on.get().and_then(|network| network.guest());
            if let Some(guest) = guest {
                return guest_submitted(&node, &guest, call).await;
            }
            let (call, spends) = invited(&node, call).await;
            let client = node.client.clone();
            let asks = node.on.get().map(|network| network.outbox.asks());
            let held = match asks {
                Some(asks) => outbox::hold(asks, node, program, call).await,
                None => Err(outbox::unowned()),
            };
            let applied = matches!(
                held.as_deref().map(methods::decode::<methods::Submitted>),
                Ok(Ok(methods::Submitted::Applied { .. }))
            );
            let spent = spends && applied;
            if spent {
                crate::backend::identity::invite_spent(&client);
            }
            held
        })
    }
}

async fn guest_submitted(
    node: &Node,
    guest: &super::super::roster::Guest,
    call: methods::Call,
) -> Answer {
    let (sent, _) = guest_sent(&node.client, guest, &call.target, call.body).await?;
    Ok(methods::encode(&sent))
}

async fn guest_sent(
    client: &RpcClient,
    guest: &super::super::roster::Guest,
    target: &str,
    payload: Vec<u8>,
) -> Result<(methods::Submitted, usize), wire::Error> {
    let signed = guest_frame(client, guest, target, payload).await;
    let frame = signed.map_err(|refusal| match transport_failed(&refusal) {
        true => wire::Error::new(refusal::RPC_CLIENT, refusal.message),
        false => refusal,
    })?;
    let (id, until) = (frame.body.id(), frame.body.until());
    let submitted = match guest.home.preconfirm(frame.encode()).await {
        Ok(receipt) => {
            let ran = receipt.nested.len();
            let submitted = match receipt.outcome {
                abi::Outcome::Applied { .. } => methods::Submitted::InDoubt { frame: id, until },
                abi::Outcome::Rejected(refusal) => methods::Submitted::Refused {
                    frame: id,
                    until,
                    refusal: wire::Error::new(refusal.reason, refusal.sentence),
                },
            };
            (submitted, ran)
        }
        Err(
            error @ (noded_client::Error::Refused(_)
            | noded_client::Error::Unreachable(_)
            | noded_client::Error::Offline(_)),
        ) => {
            return Err(refused(error));
        }
        Err(
            noded_client::Error::Transport(_)
            | noded_client::Error::Failed { .. }
            | noded_client::Error::Decode(_),
        ) => (methods::Submitted::InDoubt { frame: id, until }, 0),
    };
    Ok(submitted)
}

/// What became of an op sent from outside a view and followed to its block.
#[derive(Debug)]
pub enum Sent {
    /// A block carried the frame: the program's outcome there.
    Landed {
        frame: [u8; 32],
        height: u64,
        outcome: abi::Outcome,
    },
    /// The node refused the frame.
    Refused {
        frame: [u8; 32],
        until: u64,
        refusal: wire::Error,
    },
    /// A linked network's node may hold the frame: it took it, or its answer went missing.
    InDoubt { frame: [u8; 32], until: u64 },
}

pub async fn send_landed(
    client: RpcClient,
    seat: backend::NetworkSeat,
    guest: Option<super::super::roster::Guest>,
    target: String,
    payload: Vec<u8>,
) -> Result<Sent, wire::Error> {
    if let Some(guest) = guest {
        return match guest_sent(&client, &guest, &target, payload).await?.0 {
            methods::Submitted::Refused {
                frame,
                until,
                refusal,
            } => Ok(Sent::Refused {
                frame,
                until,
                refusal,
            }),
            methods::Submitted::Applied { frame, until, .. }
            | methods::Submitted::InDoubt { frame, until } => Ok(Sent::InDoubt { frame, until }),
        };
    }
    let signer = seat.seated_signer()?;
    let landing = noded_client::landing::Landing::new(seat.network().as_bytes(), &target, payload);
    let landed = noded_client::landing::land(&client, &signer, landing)
        .await
        .map_err(refused)?;
    landed_as_sent(landed)
}

fn landed_as_sent(landed: noded_client::landing::Landed) -> Result<Sent, wire::Error> {
    use noded_client::landing::Landed;
    match landed {
        Landed::Carried { frame, located } => {
            let height = located.height;
            let Some(receipt) = located.tx.receipt else {
                let said =
                    format!("block {height} carried the frame, but its node keeps no receipt");
                return Err(wire::Error::new(refusal::NODE_FAILED, said));
            };
            Ok(Sent::Landed {
                frame: frame.body.id(),
                height,
                outcome: receipt.outcome,
            })
        }
        Landed::Refused { frame, refusal } => Ok(Sent::Refused {
            frame: frame.body.id(),
            until: frame.body.until(),
            refusal: wire::Error::new(refusal.reason, refusal.sentence),
        }),
        Landed::Unsigned(unsigned) => Err(wire::Error::new(refusal::SESSION_LOCKED, unsigned.0)),
    }
}

async fn guest_frame(
    client: &RpcClient,
    guest: &super::super::roster::Guest,
    target: &str,
    op: Vec<u8>,
) -> Result<noded::Frame, wire::Error> {
    let roles = client.status().await.map_err(refused)?.roles;
    let port = roles
        .iter()
        .find(|(_, program)| program.as_str() == target)
        .map(|(role, _)| role.to_owned())
        .ok_or_else(|| {
            let said =
                format!("{target} fills no role, so a linked network's packet can't reach it");
            wire::Error::new(abi::reason::UNAUTHORIZED, said)
        })?;
    let send = crosspond_contract::Op::Send {
        to: guest.link,
        port,
        op,
        deadline: None,
    };
    let crosspond = abi::role::CROSSPOND;
    let payload = abi::encode(&send);
    (guest.home_seat)
        .seated_role_frame(&guest.home, crosspond, payload)
        .await
}

/// One blob of an `op.put`, checked at the ask: its kind, and its bytes,
/// read where they are each time they are needed.
#[derive(Clone)]
pub(super) struct Blob {
    kind: String,
    body: Body,
}

#[derive(Clone)]
enum Body {
    Bytes(Vec<u8>),
    /// a slice of a file the view holds, within its size as held
    Picked {
        file: std::sync::Arc<dyn crate::contract::Picked>,
        offset: u64,
        len: u64,
    },
}

impl Blob {
    /// The bytes of its body, as `op.put`'s `Sent` counts them.
    fn len(&self) -> u64 {
        match &self.body {
            Body::Bytes(bytes) => bytes.len() as u64,
            Body::Picked { len, .. } => *len,
        }
    }

    fn framed_from(&self, skipped: u64) -> rt::BoxStream<'static, Result<Vec<u8>, wire::Error>> {
        use futures::StreamExt as _;
        let header = blob::header(&self.kind, self.len());
        let body_skipped = skipped.saturating_sub(header.len() as u64);
        let header_left = usize::try_from(skipped)
            .ok()
            .and_then(|at| header.get(at..))
            .unwrap_or_default()
            .to_vec();
        let header = futures::stream::once(std::future::ready(Ok(header_left)));
        match &self.body {
            Body::Bytes(bytes) => {
                let left = bytes[body_skipped as usize..].to_vec();
                let body = futures::stream::once(std::future::ready(Ok(left)));
                Box::pin(header.chain(body))
            }
            Body::Picked { file, offset, len } => {
                let body = file
                    .read(offset + body_skipped, len - body_skipped)
                    .map(|part| part.map_err(picker::fault));
                Box::pin(header.chain(body))
            }
        }
    }
}

/// `op.put`'s blobs, checked at the ask: no blob, a kind the node does
/// not take, or a slice of no file the view holds (or past its end) is
/// `malformed_request`.
fn blobs_of(view: &View, payload: &[u8]) -> Result<Vec<Blob>, wire::Error> {
    let put: methods::PutBlobs = methods::decode(payload).map_err(malformed)?;
    if put.blobs.is_empty() {
        return Err(malformed("`op.put` names no blob"));
    }
    let blob = |methods::NewBlob { kind, body }| {
        if !blob::is_kind(&kind) {
            return Err(malformed(
                "a blob's kind is one word, without spaces or NUL",
            ));
        }
        let body = match body {
            methods::BlobBody::Bytes(bytes) => Body::Bytes(bytes),
            methods::BlobBody::Picked { file, offset, len } => {
                let picked = view
                    .picker
                    .picked(file)
                    .ok_or_else(|| malformed(format!("file {file} is not one the view holds")))?;
                if offset.checked_add(len).is_none_or(|end| end > picked.len()) {
                    return Err(malformed(format!(
                        "{len} bytes from {offset} run past file {file}'s {} bytes",
                        picked.len()
                    )));
                }
                Body::Picked {
                    file: picked,
                    offset,
                    len,
                }
            }
        };
        Ok(Blob { kind, body })
    };
    put.blobs.into_iter().map(blob).collect()
}

/// `op.put`: its blobs checked here ([`blobs_of`]), then put by its task
/// ([`put`]), which goes with the view as every node task does. A
/// subscription: each `Sent` is an item as the upload takes the bytes (not
/// parked for the redraw, which would hold the upload up while no window
/// draws the view), then `Held` ends it. A reconnect refuses it
/// `stale_connection`, as any request on the old node.
pub(super) fn spawn_put(view: &mut View, id: u64, payload: &[u8]) {
    let blobs = match blobs_of(view, payload) {
        Ok(blobs) => blobs,
        Err(refusal) => return view.reply(id, Err(refusal)),
    };
    let replies = view.replies.clone();
    let putting = move |node, _, held: Claim| -> Answered {
        let sent = move |bytes| {
            let item = methods::encode(&methods::Putting::Sent(bytes));
            replies.answer(&held, id, Ok(item), false);
        };
        Box::pin(put(node, blobs, sent))
    };
    spawn_method(view, id, &[], putting, "host_call.op.put", None, None);
}

/// Whether the view's request `id` can reach the node now, refusing it
/// when not ([`connected`]): asked before a dialog opens for it.
#[cfg(feature = "ui")]
pub(in crate::runtime) fn reaches_node(view: &mut View, id: u64) -> bool {
    connected(view, id).is_some()
}

/// `file.save`: once `chosen` answers the file the person chose, its task
/// ([`saved`]) writes the blobs into it, as a node task that goes with the
/// view.
#[cfg(feature = "ui")]
pub(in crate::runtime) fn spawn_save(
    view: &mut View,
    id: u64,
    save: methods::SaveFile,
    chosen: impl std::future::Future<Output = Result<Option<std::path::PathBuf>, wire::Error>>
    + rt::MaybeSend
    + 'static,
) {
    let save = move |node, _, _| -> Answered { Box::pin(saved(node, save, chosen)) };
    spawn_method(view, id, &[], save, "host_call.file.save", None, None);
}

#[cfg(feature = "ui")]
pub(in crate::runtime) fn spawn_keep(
    view: &mut View,
    id: u64,
    save: methods::SaveFile,
    files: &'static dyn crate::contract::Files,
) {
    let keep = move |node, _, _| -> Answered { Box::pin(kept(node, save, files)) };
    spawn_method(view, id, &[], keep, "host_call.file.save", None, None);
}

#[cfg(feature = "ui")]
pub(in crate::runtime) fn spawn_preview(
    view: &mut View,
    id: u64,
    ask: methods::PreviewFiles,
    files: &'static dyn crate::contract::Files,
) {
    let show = move |node: Node, _, _| -> Answered { Box::pin(previewed(node, ask, files)) };
    spawn_method(view, id, &[], show, "host_call.file.preview", None, None);
}

#[cfg(feature = "ui")]
pub(in crate::runtime) fn spawn_picture_copy(
    view: &mut View,
    id: u64,
    blobs: Vec<[u8; 32]>,
    fetched: tokio::sync::oneshot::Sender<Vec<u8>>,
    copied: tokio::sync::oneshot::Receiver<Answer>,
) {
    let copy = move |node: Node, _, _| -> Answered {
        Box::pin(picture_copied(node, blobs, fetched, copied))
    };
    let stage = "host_call.clipboard.image";
    spawn_method(view, id, &[], copy, stage, None, None);
}

#[cfg(feature = "ui")]
async fn picture_copied(
    node: Node,
    blobs: Vec<[u8; 32]>,
    fetched: tokio::sync::oneshot::Sender<Vec<u8>>,
    copied: tokio::sync::oneshot::Receiver<Answer>,
) -> Answer {
    let ids: Vec<_> = blobs.into_iter().map(abi::BlobId::Sha256).collect();
    let mut loaded = std::collections::BTreeMap::new();
    crate::backend::blobs::kept_bytes_each(
        &node.client,
        &ids,
        |_| {},
        |id, result| {
            loaded.insert(id, result.map(|(body, _)| body));
        },
    )
    .await;
    let mut bytes = Vec::new();
    for id in &ids {
        match loaded.get(id) {
            Some(Ok(body)) => bytes.extend_from_slice(body),
            Some(Err(error)) => {
                return Err(wire::Error::new(refusal::NODE_FAILED, error.to_string()));
            }
            None => return Err(host_fault("a picture's blob was not answered")),
        }
    }
    drop(loaded);
    let closed = || host_fault("the view's window closed before the picture was copied");
    fetched.send(bytes).map_err(|_| closed())?;
    copied.await.map_err(|_| closed())?
}

#[cfg(feature = "av")]
pub(super) fn spawn_sound(view: &mut View, id: u64, sound: methods::SaveFile) {
    let play = move |node: Node, _, _| -> Answered { Box::pin(sounded(node, sound)) };
    spawn_method(view, id, &[], play, "host_call.sound.play", None, None);
}

#[cfg(feature = "av")]
async fn sounded(node: Node, sound: methods::SaveFile) -> Answer {
    use futures::SinkExt as _;
    let methods::SaveFile { name, blobs } = sound;
    let (mut fetched, chunks) = futures::channel::mpsc::channel(0);
    let fetching = async move {
        for digest in blobs {
            let body = blob_body(&node, digest).await?;
            if fetched.send(body).await.is_err() {
                break;
            }
        }
        Ok::<(), wire::Error>(())
    };
    let (fetch, played) = futures::join!(fetching, crate::render::av::sound(name, chunks));
    fetch?;
    played
}

#[cfg(feature = "ui")]
async fn previewed(
    node: Node,
    ask: methods::PreviewFiles,
    files: &'static dyn crate::contract::Files,
) -> Answer {
    let ids: std::collections::BTreeSet<_> = ask
        .files
        .iter()
        .flat_map(|file| file.blobs.iter().copied().map(abi::BlobId::Sha256))
        .collect();
    let ids: Vec<_> = ids.into_iter().collect();
    let mut loaded = std::collections::BTreeMap::new();
    crate::backend::blobs::kept_bytes_each(
        &node.client,
        &ids,
        |_| {},
        |id, result| {
            loaded.insert(id, result.map(|(body, _)| std::sync::Arc::new(body)));
        },
    )
    .await;
    let items = ask
        .files
        .into_iter()
        .map(|file| {
            let chunks = file
                .blobs
                .into_iter()
                .map(|digest| {
                    let id = abi::BlobId::Sha256(digest);
                    match loaded.get(&id) {
                        Some(Ok(body)) => Ok(body.clone()),
                        Some(Err(error)) => {
                            Err(wire::Error::new(refusal::NODE_FAILED, error.to_string()))
                        }
                        None => Err(host_fault("a preview blob was not answered")),
                    }
                })
                .collect::<Result<Vec<_>, _>>()?;
            let chunks = chunks.into_iter().map(|chunk| chunk.to_vec()).collect();
            let (name, chunks) = crate::render::viewer_item(file.name, chunks);
            let parts: crate::contract::Parts =
                Box::pin(futures::stream::iter(chunks.into_iter().map(Ok)));
            Ok((name, parts))
        })
        .collect::<Result<Vec<_>, wire::Error>>()?;
    crate::runtime::picker::preview(files, items, ask.selected).await
}

#[cfg(feature = "ui")]
async fn kept(
    node: Node,
    save: methods::SaveFile,
    files: &'static dyn crate::contract::Files,
) -> Answer {
    let methods::SaveFile { name, blobs } = save;
    let failed = std::sync::Arc::new(std::sync::Mutex::new(None));
    let parts = blob_bodies(node, blobs, failed.clone());
    crate::runtime::picker::keep(files, &name, parts, failed).await
}

#[cfg(feature = "ui")]
fn blob_bodies(
    node: Node,
    blobs: Vec<[u8; 32]>,
    failed: std::sync::Arc<std::sync::Mutex<Option<wire::Error>>>,
) -> crate::contract::Parts {
    let state = (node, blobs.into_iter(), failed);
    Box::pin(futures::stream::unfold(
        state,
        |(node, mut blobs, failed)| async move {
            let digest = blobs.next()?;
            match blob_body(&node, digest).await {
                Ok(body) => Some((Ok(body), (node, blobs, failed))),
                Err(refusal) => {
                    let message = refusal.message.clone();
                    *failed.lock().expect("a keep's refusal") = Some(refusal);
                    Some((Err(message), (node, Vec::new().into_iter(), failed)))
                }
            }
        },
    ))
}

#[cfg(feature = "ui")]
async fn blob_body(node: &Node, digest: [u8; 32]) -> Result<Vec<u8>, wire::Error> {
    let read = backend::blobs::kept_bytes(&node.client, &abi::BlobId::Sha256(digest)).await;
    let Some(body) = held_or_refused(read.map(|(body, _)| body))? else {
        let hex = noded_client::hex::hex_encode(&digest);
        let missing = format!("the node holds no blob sha256:{hex}");
        return Err(wire::Error::new(refusal::NODE_FAILED, missing));
    };
    Ok(body.to_vec())
}

/// `file.save`'s task: the file the person chose (none: cancelled, `false`),
/// and each blob of `save` read from the node in order and written on a
/// blocking thread to a new file beside it, which takes its place once
/// every one is written (`true`). A save that fails or goes with the view
/// leaves what was there as it was, and nothing beside it. A blob the node
/// does not hold is refused `node_failed`, a file that cannot be written
/// `host_fault`, naming it by its name alone.
#[cfg(feature = "ui")]
async fn saved(
    node: Node,
    save: methods::SaveFile,
    chosen: impl std::future::Future<Output = Result<Option<std::path::PathBuf>, wire::Error>>,
) -> Answer {
    let Some(path) = chosen.await? else {
        return Ok(methods::encode(&false));
    };
    let methods::SaveFile { name, blobs } = save;
    let named = move |error: std::io::Error| host_fault(format!("{name}: {error}"));
    let folder = path
        .parent()
        .filter(|folder| !folder.as_os_str().is_empty())
        .unwrap_or(std::path::Path::new("."))
        .to_path_buf();
    let mut file = rt::task::blocking(move || beside(&folder))
        .await
        .map_err(host_fault)?
        .map_err(named.clone())?;
    for digest in blobs {
        let body = blob_body(&node, digest).await?;
        file = rt::task::blocking(move || {
            use std::io::Write as _;
            file.write_all(&body).map(|()| file)
        })
        .await
        .map_err(host_fault)?
        .map_err(named.clone())?;
    }
    rt::task::blocking(move || file.persist(path))
        .await
        .map_err(host_fault)?
        .map_err(|persisting| named(persisting.error))?;
    Ok(methods::encode(&true))
}

/// A new file in `folder` for a save to write, made as `File::create`
/// makes one (the umask applied, not a temporary file's 0600), and removed
/// if it is dropped before it takes the chosen file's place.
#[cfg(feature = "ui")]
fn beside(folder: &std::path::Path) -> std::io::Result<tempfile::NamedTempFile> {
    tempfile::Builder::new()
        .prefix(".ducktape-save-")
        .make_in(folder, |path| {
            std::fs::File::options()
                .write(true)
                .create_new(true)
                .open(path)
        })
}

/// An event the host makes for the view on [`handle`], counted in flight
/// until `event` answers: delivered at the view's next redraw, or nothing
/// when it answers none.
#[cfg(feature = "ui")]
pub(in crate::runtime) fn spawn_event(
    view: &View,
    event: impl std::future::Future<Output = Option<wire::Event>> + rt::MaybeSend + 'static,
) {
    let slot = view.replies.admit();
    let replies = view.replies.clone();
    rt::task::spawn(async move {
        let _slot = slot;
        if let Some(event) = event.await {
            replies.event(event);
        }
    });
}

/// `op.put`'s task. A hash pass (each blob framed and hashed a part at a
/// time) makes the bundle's `Put`, which the seated key signs to the program
/// the node binds to the blobs role; a stream pass reads each blob again
/// into the node's blob upload after it, so no pass holds the bundle
/// whole. A file that changed between the passes no longer hashes to its
/// id, and the node's refusal of it is the answer. `sent` hears the bytes
/// of the blobs' bodies the upload has taken so far, each time it takes
/// one, the last once the upload is done. The answer, `Held` with each
/// blob's sha256 digest in order, waits for the network to hold the
/// bundle.
pub(super) async fn put(
    node: Node,
    blobs: Vec<Blob>,
    sent: impl Fn(u64) + Send + Sync + 'static,
) -> Answer {
    use futures::StreamExt as _;
    use sha2::Digest as _;
    let (mut ids, mut entries) = (Vec::with_capacity(blobs.len()), Vec::new());
    for blob in &blobs {
        let (mut hasher, mut framed) = (sha2::Sha256::new(), 0);
        let mut parts = blob.framed_from(0);
        while let Some(part) = parts.next().await {
            let part = part?;
            framed += part.len() as u64;
            hasher.update(&part);
        }
        let digest: [u8; 32] = hasher.finalize().into();
        ids.push(digest);
        entries.push(blob::contract::Entry {
            id: abi::BlobId::Sha256(digest),
            len: framed,
            kind: blob.kind.clone(),
        });
    }
    let roles = node.client.status().await.map_err(refused)?.roles;
    let target = roles
        .bound(abi::role::BLOBS)
        .map_err(|refusal| wire::Error::new(refusal.reason, refusal.sentence))?
        .clone();
    let framed_lens: Vec<u64> = entries.iter().map(|entry| entry.len).collect();
    let op = blob::contract::Op::Put { blobs: entries };
    let frame = (node.seat()?)
        .seated_frame(&node.client, &target, abi::encode(&op))
        .await?;
    // both followed from before the upload, so nothing between is missed
    let mut blocks = node.client.changes(noded::RECENT).await.map_err(refused)?;
    let mut bundles = node.client.changes(&target).await.map_err(refused)?;
    let total: u64 = blobs.iter().map(Blob::len).sum();
    let sent: SentBytes = std::sync::Arc::new(sent);
    let mut heard = None;
    {
        let encoded = frame.encode();
        let parts = std::pin::pin!(upload(&node, &encoded, &blobs, &framed_lens, &sent));
        let lapse = std::pin::pin!(lapsed(
            &node,
            &mut blocks,
            frame.body.id(),
            frame.body.until(),
            &mut heard
        ));
        match futures::future::select(parts, lapse).await {
            futures::future::Either::Left((uploaded, _)) => uploaded?,
            futures::future::Either::Right((lapsed, _)) => return Err(lapsed),
        }
    }
    sent(total);
    let bundle = landed(
        &node,
        &mut blocks,
        frame.body.id(),
        frame.body.until(),
        heard,
    )
    .await?;
    drop(blocks);
    bundle_held(&mut bundles, bundle).await?;
    Ok(methods::encode(&methods::Putting::Held(ids)))
}

type SentBytes = std::sync::Arc<dyn Fn(u64) + Send + Sync>;

async fn upload(
    node: &Node,
    frame: &[u8],
    blobs: &[Blob],
    framed_lens: &[u64],
    sent: &SentBytes,
) -> Result<(), wire::Error> {
    let mut held = 0;
    loop {
        let unread = std::sync::Arc::new(std::sync::Mutex::new(None));
        let part = from_held(blobs, framed_lens, held, &unread, sent);
        let (answered, cut) = match node.client.put_part(frame, held, part).await {
            Ok(answer) => (Ok(answer), None),
            Err(error) => {
                let unread_blob = unread.lock().expect("an unread blob").take();
                if let Some(refusal) = unread_blob {
                    return Err(refusal);
                }
                match error {
                    noded_client::Error::Transport(cut) => {
                        let nothing = futures::stream::empty::<std::io::Result<Vec<u8>>>();
                        (node.client.put_part(frame, held, nothing).await, Some(cut))
                    }
                    error => (Err(error), None),
                }
            }
        };
        let now = match answered {
            Ok(noded::PartPut::Submitted(_)) => return Ok(()),
            Ok(noded::PartPut::Held(now)) => now,
            Err(noded_client::Error::Refused(refusal))
                if refusal.reason == abi::reason::DUPLICATE =>
            {
                return Ok(());
            }
            Err(error) => return Err(refused(error)),
        };
        let node_moved_on = now != held;
        if !node_moved_on {
            return Err(stalled(held, cut));
        }
        sent(body_held(blobs, framed_lens, now));
        held = now;
    }
}

fn stalled(held: u64, cut: Option<String>) -> wire::Error {
    match cut {
        Some(cut) => refused(noded_client::Error::Transport(cut)),
        None => wire::Error::new(
            refusal::NODE_FAILED,
            format!("the node took no more of the upload past byte {held}"),
        ),
    }
}

fn from_held(
    blobs: &[Blob],
    framed_lens: &[u64],
    held: u64,
    unread: &std::sync::Arc<std::sync::Mutex<Option<wire::Error>>>,
    sent: &SentBytes,
) -> impl futures::Stream<Item = std::io::Result<Vec<u8>>> + rt::MaybeSend + 'static {
    use futures::StreamExt as _;
    let mut unsent = Vec::new();
    let (mut start, mut body_before) = (0, 0);
    for (blob, framed_len) in blobs.iter().zip(framed_lens) {
        let end = start + framed_len;
        let left_to_send = end > held;
        if left_to_send {
            unsent.push((blob.clone(), held.saturating_sub(start), body_before));
        }
        start = end;
        body_before += blob.len();
    }
    let (unread, sent) = (unread.clone(), sent.clone());
    futures::stream::iter(unsent).flat_map(move |(blob, skipped, body_before)| {
        if body_before > 0 {
            sent(body_before);
        }
        let unread = unread.clone();
        blob.framed_from(skipped).map(move |part| {
            part.map_err(|refusal| {
                let error = std::io::Error::other(refusal.message.clone());
                *unread.lock().expect("an unread blob") = Some(refusal);
                error
            })
        })
    })
}

fn body_held(blobs: &[Blob], framed_lens: &[u64], held: u64) -> u64 {
    let mut start = 0;
    let mut body = 0;
    for (blob, framed_len) in blobs.iter().zip(framed_lens) {
        let header = framed_len - blob.len();
        body += held.saturating_sub(start + header).min(blob.len());
        start += framed_len;
    }
    body
}

async fn bundle_held(
    bundles: &mut (impl futures::Stream<Item = noded_client::Result<noded::Change>> + Unpin),
    bundle: u64,
) -> Result<(), wire::Error> {
    use futures::StreamExt as _;
    let key = blob::contract::bundle_key(bundle);
    while let Some(change) = bundles.next().await {
        let held = change
            .map_err(refused)?
            .writes
            .into_iter()
            .any(|(written, value)| {
                written == key && blob::contract::held_since(value.as_deref()).is_some()
            });
        if held {
            return Ok(());
        }
    }
    Err(wire::Error::new(
        refusal::NODE_FAILED,
        format!(
            "the node stopped telling the blobs program's changes before bundle {bundle} was held"
        ),
    ))
}

async fn lapsed(
    node: &Node,
    blocks: &mut (impl futures::Stream<Item = noded_client::Result<noded::Change>> + Unpin),
    id: [u8; 32],
    until: u64,
    heard: &mut Option<u64>,
) -> wire::Error {
    use futures::StreamExt as _;
    let ask = noded::TxAsk {
        tx: noded::TxRef::Hash(id),
        most: 0,
    };
    while let Some(change) = blocks.next().await {
        let height = match change {
            Ok(change) => change.height,
            Err(error) => return refused(error),
        };
        *heard = Some(height);
        if height <= until {
            continue;
        }
        let carried = match node.client.tx(&ask).await {
            Ok(located) => located.is_some_and(|located| located.tx.receipt.is_some()),
            Err(error) => return refused(error),
        };
        if carried {
            return futures::future::pending().await;
        }
        return wire::Error::new(
            abi::reason::ANCHOR,
            format!(
                "the upload was still going past block {until}, the last its frame may land at: attach it again"
            ),
        );
    }
    wire::Error::new(
        refusal::NODE_FAILED,
        "the node stopped telling its blocks before the upload ended",
    )
}

/// The bundle the block that carries frame `id` put, read off `blocks` (a
/// change a block): the program's refusal where it rejected the put, and
/// `anchor` once a block at `until` (the last that may carry the frame)
/// came without it.
async fn landed(
    node: &Node,
    blocks: &mut (impl futures::Stream<Item = noded_client::Result<noded::Change>> + Unpin),
    id: [u8; 32],
    until: u64,
    heard: Option<u64>,
) -> Result<u64, wire::Error> {
    match landed_receipt(&node.client, blocks, id, until, heard).await? {
        (_, abi::Outcome::Applied { output }) => abi::decode(&output).map_err(|refusal| {
            wire::Error::new(view_wire::code::UNEXPECTED_REPLY, refusal.sentence)
        }),
        (_, abi::Outcome::Rejected(refusal)) => {
            Err(wire::Error::new(refusal.reason, refusal.sentence))
        }
    }
}

async fn landed_receipt(
    client: &RpcClient,
    blocks: &mut (impl futures::Stream<Item = noded_client::Result<noded::Change>> + Unpin),
    id: [u8; 32],
    until: u64,
    heard: Option<u64>,
) -> Result<(u64, abi::Outcome), wire::Error> {
    use futures::StreamExt as _;
    let ask = noded::TxAsk {
        tx: noded::TxRef::Hash(id),
        most: 0,
    };
    let heard = futures::stream::iter(heard.map(Ok::<u64, noded_client::Error>));
    let mut heights = heard.chain(blocks.map(|change| change.map(|change| change.height)));
    while let Some(height) = heights.next().await {
        let height = height.map_err(refused)?;
        let located = client.tx(&ask).await.map_err(refused)?;
        let carried = located.and_then(|located| {
            let receipt = located.tx.receipt?;
            Some((located.height, receipt.outcome))
        });
        if let Some(carried) = carried {
            return Ok(carried);
        }
        if height >= until {
            return Err(wire::Error::new(
                abi::reason::ANCHOR,
                format!(
                    "no block carried the put by block {until}, the last its frame may land at"
                ),
            ));
        }
    }
    Err(wire::Error::new(
        refusal::NODE_FAILED,
        "the node stopped telling its blocks before the put landed",
    ))
}

/// The blob id a `blob.*` ask spells, `sha256:<hex>` or `sha1:<hex>`.
fn blob_id(ask: &[u8]) -> Result<abi::BlobId, wire::Error> {
    let id: String = methods::decode(ask).map_err(malformed)?;
    blob_named(&id)
}

fn blob_named(id: &str) -> Result<abi::BlobId, wire::Error> {
    let (kind, hex) = id
        .split_once(':')
        .ok_or_else(|| malformed("id is `sha256:<hex>` or `sha1:<hex>`"))?;
    let digest = noded_client::hex::hex_decode(hex).map_err(malformed)?;
    Ok(match (kind, digest.len()) {
        ("sha256", 32) => abi::BlobId::Sha256(digest.try_into().expect("32 bytes")),
        ("sha1", 20) => abi::BlobId::Sha1(digest.try_into().expect("20 bytes")),
        _ => return Err(malformed("id is `sha256:<hex>` or `sha1:<hex>`")),
    })
}

/// `blob.manifest`: any blob, as `blob.get` reads any blob, through the
/// blob store (`blobs::kept_bytes`, kept under its id). The
/// view in its `ducktape.view` section or the blob itself for a view-only
/// entry, and
/// that view's manifest as `manifest_of` would read it. A blob is a view by
/// its manifest section, read or not: one this host cannot read is a view
/// with no manifest, never a program that draws nothing. The bytes stay on
/// the host. `None` is the node's word that it holds no such blob.
pub(super) fn blob_manifest(node: Node, ask: Vec<u8>) -> Answered {
    Box::pin(async move {
        use backend::views::{VIEW_SECTION, section};
        use view_wire::manifest::{MANIFEST_SECTION, read_manifest};
        let id = blob_id(&ask)?;
        let Some(bytes) = kept_blob(&node, &id).await? else {
            return Ok(methods::encode(&None::<methods::Manifested>));
        };
        let view = section(&bytes, VIEW_SECTION)
            // no section: the blob is a view itself, or carries none
            .or_else(|| section(&bytes, MANIFEST_SECTION).map(|_| &bytes[..]))
            .map(|view| methods::CarriedView {
                size: view.len() as u64,
                manifest: read_manifest(view),
            });
        Ok(methods::encode(&Some(methods::Manifested {
            size: bytes.len() as u64,
            view,
        })))
    })
}

pub(super) fn blob_section(node: Node, ask: Vec<u8>) -> Answered {
    Box::pin(async move {
        let asked: methods::SectionAsk = methods::decode(&ask).map_err(malformed)?;
        let id = blob_named(&asked.id)?;
        let Some(bytes) = kept_blob(&node, &id).await? else {
            return Ok(methods::encode(&None::<methods::Sectioned>));
        };
        let section = backend::views::section(&bytes, &asked.name).map(<[u8]>::to_vec);
        Ok(methods::encode(&Some(methods::Sectioned { section })))
    })
}

async fn kept_blob(
    node: &Node,
    id: &abi::BlobId,
) -> Result<Option<backend::blobs::Blob>, wire::Error> {
    let read = backend::blobs::kept_bytes(&node.client, id).await;
    held_or_refused(read.map(|(bytes, _)| bytes))
}

fn held_or_refused(
    read: Result<backend::blobs::Blob, backend::blobs::Fetch>,
) -> Result<Option<backend::blobs::Blob>, wire::Error> {
    use backend::blobs::Fetch;
    match read {
        Ok(bytes) => Ok(Some(bytes)),
        Err(Fetch::NotHeld) => Ok(None),
        Err(Fetch::Unreachable(reason)) => Err(wire::Error::new(refusal::RPC_CLIENT, reason)),
        Err(error) => Err(host_fault(error)),
    }
}

pub(super) fn blob_get(node: Node, ask: Vec<u8>) -> Answered {
    Box::pin(async move {
        let id = blob_id(&ask)?;
        let read = backend::blobs::kept_bytes(&node.client, &id).await;
        let body = held_or_refused(read.map(|(body, _)| body))?;
        Ok(methods::encode(&body.map(|body| body.to_vec())))
    })
}

pub(super) fn status(node: Node, ask: Vec<u8>) -> Answered {
    Box::pin(async move {
        if !ask.is_empty() {
            return Err(malformed("chain.status takes no payload"));
        }
        let status = node.client.status().await.map_err(refused)?;
        Ok(methods::encode(&methods::NodeStatus {
            chain_id: status.network,
            time: status.time,
            block_time_ms: status.block_time_ms,
            epoch_length: status.epoch_length,
            height: status.height,
            tip: status.tip,
            root: status.root.0,
            epoch: status.epoch,
            identity: status.identity,
            contract: status.contract,
        }))
    })
}

pub(super) fn network(node: Node, ask: Vec<u8>) -> Answered {
    Box::pin(async move {
        if !ask.is_empty() {
            return Err(malformed("chain.network takes no payload"));
        }
        let network = node.client.network().await.map_err(|error| match error {
            noded_client::Error::Failed { status: 404, .. } => wire::Error::new(
                refusal::UNKNOWN_REQUEST,
                "This node doesn't report its validators' votes. Update the node.",
            ),
            error => refused(error),
        })?;
        let members = network
            .members
            .into_iter()
            .map(|peer| methods::Peer {
                key: peer.key,
                signed: peer.signed,
            })
            .collect();
        Ok(methods::encode(&methods::NetworkStatus {
            height: network.height,
            members,
        }))
    })
}

pub(super) fn device_invite(node: Node, _: Vec<u8>) -> Answered {
    Box::pin(async move {
        let Some((key, text)) = crate::backend::device_invite(node.client.endpoint()) else {
            return Err(wire::Error::new(
                refusal::INVITE_UNSUPPORTED,
                "This device holds no access info for this node to put in an invite.",
            ));
        };
        Ok(methods::encode(&methods::DeviceInvite { key, text }))
    })
}

pub(super) fn invite(node: Node, ask: Vec<u8>) -> Answered {
    Box::pin(async move {
        let ttl = methods::decode::<methods::CreateInvite>(&ask)
            .map_err(malformed)?
            .ttl_days;
        if ttl == 0 {
            return Err(malformed("ttl_days must be a positive integer"));
        }
        let now_ms = rt::time::SystemTime::now()
            .duration_since(rt::time::UNIX_EPOCH)
            .map_err(host_fault)?
            .as_millis() as u64;
        let ask = crate::contract::MintInvite {
            client: node.client.clone(),
            ttl_days: ttl,
            now_ms,
        };
        let Some(minted) = crate::contract::os().mint_invite(ask) else {
            return Err(wire::Error::new(
                refusal::INVITE_UNSUPPORTED,
                "Only the machine running this node can mint its invites.",
            ));
        };
        minted.await
    })
}

fn block_of(block: noded::Finalized) -> methods::Block {
    methods::Block {
        height: block.height,
        id: block.id,
        parent: block.parent,
        time: block.time,
        epoch: block.epoch,
        proposer: block.proposer,
        txs: block.txs.into_iter().map(tx_of).collect(),
    }
}

fn tx_of(tx: noded::Tx) -> methods::Tx {
    methods::Tx {
        hash: tx.hash,
        signer: tx.signer,
        anchor: methods::Tip {
            height: tx.anchor.height,
            id: tx.anchor.id,
        },
        target: tx.target,
        size: tx.size,
        payload: tx.payload,
        receipt: tx.receipt.map(receipt_of),
    }
}

fn receipt_of(receipt: noded::Receipt) -> methods::Receipt {
    methods::Receipt {
        program: receipt.program,
        outcome: match receipt.outcome {
            abi::Outcome::Applied { output } => methods::Outcome::Applied { output },
            abi::Outcome::Rejected(refusal) => {
                methods::Outcome::Rejected(wire::Error::new(refusal.reason, refusal.sentence))
            }
        },
        events: receipt.events,
        nested: receipt.nested.into_iter().map(receipt_of).collect(),
    }
}

/// `chain.blocks`: a page of finalized blocks from the node's archive.
pub(super) fn blocks(node: Node, ask: Vec<u8>) -> Answered {
    Box::pin(async move {
        let methods::BlockPage {
            before,
            limit,
            most,
        } = methods::ChainBlocks::decode_request(&ask).map_err(malformed)?;
        let page = noded::Blocks {
            before,
            limit,
            most,
        };
        let page = node.client.blocks(&page).await.map_err(refused)?;
        Ok(methods::encode(&methods::BlockList {
            blocks: page.blocks.into_iter().map(block_of).collect(),
            listed_from: page.listed_from,
        }))
    })
}

/// `chain.block`: one finalized block by height or id, if the node has it.
pub(super) fn block(node: Node, ask: Vec<u8>) -> Answered {
    Box::pin(async move {
        let methods::BlockAsk { by, most } =
            methods::ChainBlock::decode_request(&ask).map_err(malformed)?;
        let by = match by {
            methods::BlockRef::Height(height) => noded::BlockRef::Height(height),
            methods::BlockRef::Id(id) => noded::BlockRef::Id(id),
        };
        let ask = noded::BlockAsk { by, most };
        let block = node.client.block(&ask).await.map_err(refused)?;
        Ok(methods::encode(&block.map(block_of)))
    })
}

pub(super) fn tx(node: Node, ask: Vec<u8>) -> Answered {
    Box::pin(async move {
        let ask: methods::TxAsk = methods::decode(&ask).map_err(malformed)?;
        let tx = match ask.tx {
            methods::TxRef::At { height, position } => noded::TxRef::At { height, position },
            methods::TxRef::Hash(hash) => noded::TxRef::Hash(hash),
        };
        let ask = noded::TxAsk { tx, most: ask.most };
        let located = node.client.tx(&ask).await.map_err(refused)?;
        Ok(methods::encode(&located.map(|located| methods::Located {
            height: located.height,
            position: located.position,
            time: located.time,
            tx: tx_of(located.tx),
        })))
    })
}

fn facts_of(facts: noded::Facts) -> methods::Facts {
    methods::Facts {
        height: facts.height,
        id: facts.id,
        parent: facts.parent,
        time: facts.time,
        epoch: facts.epoch,
        proposer: facts.proposer,
        txs: facts.txs,
    }
}

fn summary_of(summary: noded::TxSummary) -> methods::TxSummary {
    methods::TxSummary {
        height: summary.height,
        position: summary.position,
        time: summary.time,
        hash: summary.hash,
        signer: summary.signer,
        anchor: methods::Tip {
            height: summary.anchor.height,
            id: summary.anchor.id,
        },
        target: summary.target,
        size: summary.size,
        applied: summary.applied,
    }
}

pub(super) fn facts(node: Node, ask: Vec<u8>) -> Answered {
    Box::pin(async move {
        let methods::FactsAsk { before, limit } =
            methods::ChainFacts::decode_request(&ask).map_err(malformed)?;
        let ask = noded::FactsAsk { before, limit };
        let page = node.client.block_facts(&ask).await.map_err(refused)?;
        Ok(methods::encode(&methods::FactsPage {
            blocks: page.blocks.into_iter().map(facts_of).collect(),
            listed_from: page.listed_from,
        }))
    })
}

pub(super) fn txs(node: Node, ask: Vec<u8>) -> Answered {
    Box::pin(async move {
        let methods::TxRange {
            before,
            oldest,
            target,
            limit,
        } = methods::ChainTxs::decode_request(&ask).map_err(malformed)?;
        let range = noded::TxRange {
            before: before.map(|place| noded::TxPlace {
                height: place.height,
                position: place.position,
            }),
            oldest,
            target,
            limit,
        };
        let page = node.client.txs(&range).await.map_err(refused)?;
        Ok(methods::encode(&methods::TxPage {
            txs: page.txs.into_iter().map(summary_of).collect(),
            next: page.next.map(|place| methods::TxPlace {
                height: place.height,
                position: place.position,
            }),
        }))
    })
}

#[cfg(test)]
mod tests;
