//! The node-backed methods and how a view request becomes a task ([`NodeTask`], answering through its [`Claim`]):
//! a read asks the node once and a transport failure is its answer, a write waits in its network's outbox until a
//! block carries it ([`outbox`]), once its own program has said what it takes away ([`asking`]): refused where the
//! node cannot be reached for that program's word the first time, since nobody could be told what they sign. A
//! subscription is one long task writing items.
use super::super::unseal::{ToSeal, Unsealing};
use super::super::{lock, picker};
use super::*;
use crate::backend::blobs::Fetch;
use crate::backend::views::{Components, Outline};
use ducktape_locale::Phrase;
use noded_client::wire as noded;
use view_wire::methods::Method as _;

pub mod artifact;
mod catalog;
mod door;
mod interface;
mod lane;
mod link;
mod tells;
pub(super) use door::door;
pub(super) use lane::{follow as follow_lane, lane_call, own_lane};
pub(super) use link::link_read;
pub(super) use tells::told;
mod outbox;
pub(super) use outbox::leave as leave_farewell;
pub(in crate::runtime) use outbox::{
    Farewell, WriteQueue, clear_kept, farewells, farewells_under_way, say_kept,
};
mod standing;
use standing::Hears;
pub(in crate::runtime) use standing::{Carried, carried};
pub use standing::{StandingAnswer, standing_answer};
mod asking;
mod bulk;
mod guarding;
use asking::{Admitted, Asker};
pub(super) use asking::{allow, keep_device, sign_for_program, spawn_submit, spawn_submit_on};
pub(super) use bulk::{spawn_bulk, spawn_each};
pub(super) use guarding::{follow_guard, make_guard};

pub type Answered = rt::Fut<'static, Answer>;
/// One node-backed method: the node to ask and the request's payload in,
/// the answer out. Not a [`methods::Call`], which is `program.query`'s and
/// `op.submit`'s envelope.
type NodeMethod = fn(Node, Vec<u8>) -> Answered;

pub(in crate::runtime) type Joints =
    HashMap<(String, String, standing::Hears), std::sync::Weak<standing::Joint>>;

/// The node a view's request goes to, and the network its frames name.
#[derive(Clone)]
pub(super) struct Node {
    pub(super) client: RpcClient,
    pub(super) network: String,
    pub(super) seat: Option<backend::NetworkSeat>,
    pub(super) on: super::super::roster::On,
    /// What opens the blobs the asking view named so (`blob.unseal`); nothing for a node no view asks.
    pub(super) unsealing: Unsealing,
}

impl Node {
    /// The roster the request reads: its network's.
    pub(super) fn roster(&self) -> super::super::Roster {
        self.on.roster()
    }

    /// What signs its queries: the key seated for its network, else the device's reader.
    pub(super) fn signer(&self) -> std::sync::Arc<dyn noded_client::Signer> {
        match &self.seat {
            Some(seat) => seat.query_signer(),
            None => crate::contract::os().reader(),
        }
    }

    /// Its network's seat, whose key signs its frames; none before a node of it was connected.
    pub(super) fn seat(&self) -> Result<backend::NetworkSeat, wire::Error> {
        self.seat.clone().ok_or_else(locked)
    }

    fn guest(&self) -> Option<super::super::roster::Guest> {
        self.on.get().and_then(|network| network.guest())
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
    spawn_method(view, id, payload, asked, stage, None);
}

pub(super) fn held(view: &mut View, id: u64, payload: &[u8]) {
    if wire::decode_asked::<()>(payload).is_err() {
        view.refuse(id, refusal::MALFORMED_REQUEST, "`op.held` takes no payload");
        return;
    }
    let Some(node) = connected(view, id) else {
        return;
    };
    let asks = match outbox::network_that_sends_its_writes(&node) {
        Ok(network) => network.outbox.asks().downgrade(),
        Err(unowned) => return view.reply(id, Err(unowned)),
    };
    let seat = outbox::seat_that_signs_its_writes(&node);
    let asker = outbox::Asker::on(&node, view.program);
    spawn_host_subscription(view, id, move |items| {
        outbox::hear(seat, asks, asker, items)
    });
}

/// `op.out`: whether nothing is left to ask the person about a write of the view's own, answered once that is so, or
/// `false` once the write ended before it. The app's own word, so a reconnect leaves it waiting.
pub(super) fn out(view: &mut View, id: u64, payload: &[u8]) {
    let write = match wire::decode_asked::<u64>(payload) {
        Ok(write) => write,
        Err(error) => return view.refuse(id, refusal::MALFORMED_REQUEST, error),
    };
    let told = (view.tasks.iter()).find_map(|(asked, task)| match &task.follows {
        Some(Follow::Write(told)) if *asked == write => Some(told.clone()),
        _ => None,
    });
    let Some(mut told) = told else {
        return view.reply(id, Ok(wire::encode(&false)));
    };
    spawn_host_subscription(view, id, move |items| async move {
        let is_out = told.wait_for(|is_out| *is_out).await.is_ok();
        items.end(Ok(wire::encode(&is_out)));
    });
}

/// `stage` names the call in the perf registry (`host_call.<kind>`): its
/// latency from here to the reply, the person's yes included where it waits for one (`asking`).
fn spawn_method(
    view: &mut View,
    id: u64,
    payload: &[u8],
    method: impl FnOnce(Node, Vec<u8>, Claim) -> Answered + rt::MaybeSend + 'static,
    stage: &'static str,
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
            reads_here: false,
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

    pub(in crate::runtime) fn end(&self, last: Answer) {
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
/// `host.cards`): a reconnect leaves it running ([`Follow::Host`]).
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
            reads_here: false,
        },
    ));
}

#[cfg(test)]
pub(in crate::runtime) fn asked_for_test(view: &mut View, id: u64) -> impl FnOnce(Answer) + use<> {
    let says = asked_at_length_for_test(view, id);
    move |answer| says(answer, true)
}

/// A request that says how far it is before its answer, which is `done`.
#[cfg(test)]
pub(in crate::runtime) fn asked_at_length_for_test(
    view: &mut View,
    id: u64,
) -> impl Fn(Answer, bool) + use<> {
    hold_for_test(view, id, std::future::pending());
    let claim = view.tasks[view.tasks.len() - 1].1.claim.clone();
    let replies = view.replies.clone();
    move |said, done| {
        replies.answer(&claim, id, said, done);
    }
}

/// A read of what this device keeps, answered as the test says.
#[cfg(test)]
pub(in crate::runtime) fn read_here_for_test(
    view: &mut View,
    id: u64,
) -> impl FnOnce(Answer) + use<> {
    let answers = asked_for_test(view, id);
    view.tasks.last_mut().expect("held above").1.reads_here = true;
    answers
}

#[cfg(test)]
pub(in crate::runtime) fn writes_for_test(view: &mut View, id: u64) {
    hold_for_test(view, id, std::future::pending());
    let task = view.tasks.last_mut().expect("held above");
    task.1.follows = Some(Follow::Write(tokio::sync::watch::channel(true).1));
}

/// A follow of a program's changes, each item as the test says it.
#[cfg(test)]
pub(in crate::runtime) fn follows_for_test(view: &mut View, id: u64) -> impl Fn(Answer) + use<> {
    hold_for_test(view, id, std::future::pending());
    let task = view.tasks.last_mut().expect("held above");
    task.1.follows = Some(Follow::Changes("followed".into()));
    let claim = task.1.claim.clone();
    let replies = view.replies.clone();
    move |item| {
        replies.answer(&claim, id, item, false);
    }
}

pub(in crate::runtime) fn spawn_host_subscription<Body, Fut>(view: &mut View, id: u64, body: Body)
where
    Body: FnOnce(Items) -> Fut + rt::MaybeSend + 'static,
    Fut: std::future::Future<Output = ()> + rt::MaybeSend + 'static,
{
    spawn_subscription(view, id, Follow::Host, body);
}

/// A turn at what one view has at a time (`store.turn`, `key.mls_turn`). One that `is_behind` another view's may come
/// only once that view's pane closes, so a closed pane does not stay for it.
pub(in crate::runtime) fn spawn_turn<Body, Fut>(
    view: &mut View,
    id: u64,
    is_behind: bool,
    body: Body,
) where
    Body: FnOnce(Items) -> Fut + rt::MaybeSend + 'static,
    Fut: std::future::Future<Output = ()> + rt::MaybeSend + 'static,
{
    let follows = match is_behind {
        true => Follow::Host,
        false => Follow::Turn,
    };
    spawn_subscription(view, id, follows, body);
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

/// [`spawn_reply`] of a read of what this device keeps, which is answered soon whatever the network does
/// ([`reads_here`]).
pub(in crate::runtime) fn spawn_read_here(
    view: &mut View,
    id: u64,
    read: impl std::future::Future<Output = Answer> + rt::MaybeSend + 'static,
) {
    spawn_reply(view, id, read);
    let (_, task) = view.tasks.last_mut().expect("the read just started");
    task.reads_here = true;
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
    let Some(node) = node_on(&view.connection) else {
        view.refuse(id, refusal::NOT_CONNECTED, "not connected to a computer");
        return None;
    };
    Some(Node {
        unsealing: view.unsealing.clone(),
        ..node
    })
}

pub(super) fn node_of(chain: &str) -> Option<Node> {
    let network = super::super::roster::of_chain(chain)?;
    let connection = network.connection.lock();
    node_on(&connection.unwrap_or_else(|poisoned| poisoned.into_inner()))
}

/// The node `connection` names, if it names one.
pub(super) fn node_on(connection: &super::super::Connection) -> Option<Node> {
    match (&connection.client, &connection.network) {
        (Some(client), network) if !network.is_empty() => Some(Node {
            client: client.clone(),
            network: network.clone(),
            seat: connection.seat.clone(),
            on: connection.on.clone(),
            unsealing: Unsealing::default(),
        }),
        _ => None,
    }
}

pub(in crate::runtime) fn reconnected(view: &mut View, connection: &super::super::Connection) {
    view.joints.clear();
    for (id, mut task) in std::mem::take(&mut view.tasks) {
        let goes_on = matches!(
            task.follows,
            Some(Follow::Host | Follow::Write(_) | Follow::Turn)
        );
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
        let before = task.claim.clone();
        // dropped, it aborts: the old connection's socket goes with it
        drop(task);
        match (follows, node_on(connection)) {
            (Some(Follow::Changes(program)), Some(node)) => {
                standing::join(view, (id, Some(before)), node, program, None)
            }
            (Some(Follow::Heads), Some(node)) => follow(view, (id, Some(before)), node),
            (Some(Follow::Watch(call)), Some(node)) => standing::join(
                view,
                (id, Some(before)),
                node,
                call.target.clone(),
                Some(call),
            ),
            (Some(Follow::Live(follows)), Some(_)) => super::live::reopen(view, id, follows),
            (Some(Follow::Session(follows)), Some(node)) => {
                super::session::reopen(view, id, node, follows)
            }
            (Some(Follow::Lane(ask)), Some(node)) => lane::open(view, id, node, ask),
            _ => view.refuse(id, refusal::STALE_CONNECTION, "network connection changed"),
        }
    }
}

/// `program.changes <program>`: one item per block that wrote to the program,
/// carrying the keys it wrote.
pub(super) fn changes(view: &mut View, id: u64, payload: &[u8]) {
    let program = wire::decode_asked::<String>(payload)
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
    let program = view.program_named(&program);
    let Some(node) = connected(view, id) else {
        return;
    };
    follow_changes(view, id, node, program);
}

enum Heard {
    Back,
    /// Its app is behind another, or its follow is lost at rest: it lets go of the feed.
    Away,
    /// The feed's next item for the view.
    Item(Answer),
}

fn follow_changes(view: &mut View, id: u64, node: Node, program: String) {
    standing::join(view, (id, None), node, program, None);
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
    standing::join(view, (id, None), node, call.target.clone(), Some(call));
}

fn follow(view: &mut View, (id, before): (u64, Option<Claim>), node: Node) {
    let replies = view.replies.clone();
    let mut wanted = Wanted::of(view, before.is_some());
    // joined before the socket can send anything, where it may join now
    let mut joined = wanted.begins().then(|| heads_feed(&node.client));
    let claim = before.as_ref().map(Claim::goes_on).unwrap_or_default();
    let held = claim.clone();
    start(view, id, Some(Follow::Heads), claim, async move {
        let mut drained = replies.drains();
        loop {
            let heard = match &joined {
                None => {
                    while !wanted.begins() {
                        wanted.moves().await;
                    }
                    Heard::Back
                }
                Some((feed, slot)) => tokio::select! {
                    item = slot.take() => Heard::Item(item),
                    () = wanted.end(&feed.is_lost, || false) => Heard::Away,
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
            let Some((feed, _)) = &joined else {
                continue;
            };
            let told = tokio::select! {
                told = replies.subscription_item(&mut drained, &held, id, item) => told,
                () = wanted.end(&feed.is_lost, || false) => {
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
    wire::encode(&None::<methods::Change>)
}

/// When a view's node subscriptions begin (opened, on a phone first shown) and end (behind another app, or lost at rest).
struct Wanted {
    front: tokio::sync::watch::Receiver<bool>,
    was_shown: Option<tokio::sync::watch::Receiver<bool>>,
    stays_current: Option<tokio::sync::watch::Receiver<bool>>,
    begins_again: bool,
}

impl Wanted {
    fn of(view: &View, begins_again: bool) -> Self {
        let is_seen = !view.runs_alone();
        let waits = crate::contract::os().facts().feeds_wait_to_be_shown && is_seen;
        Self {
            front: view.in_front.clone(),
            was_shown: waits.then(|| view.was_shown.subscribe()),
            stays_current: is_seen.then(|| view.stays_current.subscribe()),
            begins_again,
        }
    }

    fn may_begin(&self) -> bool {
        let shown = self.was_shown.as_ref().is_none_or(|was| *was.borrow());
        shown && *self.front.borrow()
    }

    fn rests(&self) -> bool {
        self.stays_current.as_ref().is_some_and(|is| !*is.borrow())
    }

    fn begins(&self) -> bool {
        self.may_begin() && !(self.begins_again && self.rests())
    }

    async fn moves(&mut self) {
        let Self {
            front,
            was_shown,
            stays_current,
            ..
        } = self;
        tokio::select! {
            () = moved(Some(front)) => {}
            () = moved(was_shown.as_mut()) => {}
            () = moved(stays_current.as_mut()) => {}
        }
    }

    async fn end(
        &mut self,
        is_lost: &tokio::sync::watch::Receiver<bool>,
        is_awaited: impl Fn() -> bool,
    ) {
        let mut is_lost = is_lost.clone();
        loop {
            let is_behind = !*self.front.borrow();
            let is_lost_at_rest = *is_lost.borrow() && self.rests() && !is_awaited();
            let ends = is_behind || is_lost_at_rest;
            if ends {
                self.begins_again = true;
                return;
            }
            let Self {
                front,
                stays_current,
                ..
            } = self;
            tokio::select! {
                () = moved(Some(front)) => {}
                () = moved(Some(&mut is_lost)) => {}
                () = moved(stays_current.as_mut()) => {}
            }
        }
    }
}

async fn moved(watched: Option<&mut tokio::sync::watch::Receiver<bool>>) {
    let moved = match watched {
        Some(watched) => watched.changed().await.is_ok(),
        None => false,
    };
    if !moved {
        std::future::pending::<()>().await;
    }
}

struct Feed<T> {
    followers: Followers<T>,
    socket: rt::task::Task,
    is_lost: tokio::sync::watch::Receiver<bool>,
}

type Followers<T> = std::sync::Arc<Mutex<Fanout<T>>>;

struct Fanout<T> {
    slots: Vec<std::sync::Weak<Slot<T>>>,
    newest: Option<T>,
    ended: bool,
    is_lost: tokio::sync::watch::Sender<bool>,
}

impl<T> Fanout<T> {
    fn to(slots: Vec<std::sync::Weak<Slot<T>>>) -> Self {
        Self {
            slots,
            newest: None,
            ended: false,
            is_lost: tokio::sync::watch::channel(false).0,
        }
    }

    fn turns(&self, is_lost: bool) -> bool {
        self.is_lost
            .send_if_modified(|was| std::mem::replace(was, is_lost) != is_lost)
    }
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

pub fn writes(client: &RpcClient, program: &str) -> Writes {
    let (tell, heard) = tokio::sync::mpsc::channel(1);
    let (feed, slot) = changes_feed(client, program, Hears::Every);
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

/// A program at a node, and what is heard of it.
type Of = (String, String, Hears);

/// The follows of programs that go on, for whoever follows the same to join. One in `changes` asks what `standings` holds
/// for the same, so it is opened, and both are let go of, under the lock of `changes`.
#[derive(Default)]
struct Followed {
    changes: Mutex<Feeds<Of, standing::Delivery>>,
    standings: Mutex<HashMap<Of, std::sync::Weak<standing::Standings>>>,
}

fn followed() -> &'static Followed {
    static FOLLOWED: OnceLock<Followed> = OnceLock::new();
    FOLLOWED.get_or_init(Followed::default)
}

/// Whoever follows a program of the node at `endpoint` from now on asks the node themselves. A node refuses a follow for
/// who asked it, whenever it comes to it, and that ends it for all who joined. A view that goes on is to be connected
/// again after this ([`reconnected`]): what it asks later would not be on the follow it has.
pub(in crate::runtime) fn joins_no_follow_from_before(endpoint: &str) {
    let mut changes = lock(&followed().changes);
    lock(&followed().standings).retain(|(at, ..), _| at != endpoint);
    changes.retain(|(at, ..), _| at != endpoint);
}

fn changes_feed(client: &RpcClient, program: &str, hears: Hears) -> Changes {
    let key = (client.endpoint().to_owned(), program.to_owned(), hears);
    let open = |followers| {
        let standings = standings_of(client, program, hears);
        let (client, program) = (client.clone(), program.to_owned());
        rt::task::spawn(standing::socket(
            client, program, hears, followers, standings,
        ))
    };
    joined(&followed().changes, key, standing::delivered, open)
}

fn standings_of(
    client: &RpcClient,
    program: &str,
    hears: Hears,
) -> std::sync::Arc<standing::Standings> {
    let mut kept = lock(&followed().standings);
    let key = (client.endpoint().to_owned(), program.to_owned(), hears);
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
    let fanout = Fanout::to(vec![follower]);
    let is_lost = fanout.is_lost.subscribe();
    let followers: Followers<T> = std::sync::Arc::new(Mutex::new(fanout));
    let socket = open(followers.clone());
    let feed = std::sync::Arc::new(Feed {
        followers,
        socket,
        is_lost,
    });
    feeds.insert(key, std::sync::Arc::downgrade(&feed));
    (feed, slot)
}

pub(super) fn heads(view: &mut View, id: u64, payload: &[u8]) {
    if wire::decode_asked::<()>(payload).is_err() {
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
    follow(view, (id, None), node);
}

fn end<T: Clone>(followers: &Followers<T>, item: T) {
    let mut fanout = followers
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    fanout.ended = true;
    fanout.send(item);
}

fn tell_newest(followers: &Followers<Answer>, head: noded::Head) {
    let item = Ok(wire::encode(&methods::Head {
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
    let turns = |is_lost| {
        let fanout = followers
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        fanout.turns(is_lost)
    };
    loop {
        let asked = futures::future::join(client.heads_kept(), client.learn_block_time());
        let (heads, ()) = asked.await;
        let mut opened = false;
        let lost = match heads {
            Ok(mut heads) => {
                turns(false);
                opened = true;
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
        if turns(true) {
            tracing::warn!(target: "ducktape::app", reason = lost,
                "heads stream lost: it opens again once the node answers");
        }
        let misses = client.misses_until_answered(opened);
        misses.for_each(|_| std::future::ready(())).await;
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
    /// It reads what this device keeps, and waits for no network ([`spawn_read_here`]).
    reads_here: bool,
}

/// Whether a read of what this device keeps is still to be answered.
pub(in crate::runtime) fn reads_here(tasks: &[(u64, NodeTask)]) -> bool {
    waited_for(tasks).any(|(_, task)| task.reads_here)
}

pub(in crate::runtime) fn any_unanswered(tasks: &[(u64, NodeTask)]) -> bool {
    (tasks.iter()).any(|(_, task)| task.follows.is_none() && !task.claim.is_answered())
}

/// Whether the view waits for something it goes on from: an answer or how a write ended, whose last word that is, however
/// much is said on the way there (`op.put`), and what a watch stands at or its turn, which the first word says. A feed of
/// news alone owes it none.
pub(in crate::runtime) fn any_awaited(tasks: &[(u64, NodeTask)]) -> bool {
    awaited(tasks).next().is_some()
}

/// The requests [`any_awaited`] is of.
pub(in crate::runtime) fn awaited(tasks: &[(u64, NodeTask)]) -> impl Iterator<Item = u64> {
    waited_for(tasks).map(|(id, _)| *id)
}

pub(in crate::runtime) fn awaited_beside_writes(
    tasks: &[(u64, NodeTask)],
) -> impl Iterator<Item = u64> {
    let is_write = |task: &NodeTask| matches!(task.follows, Some(Follow::Write(_)));
    (waited_for(tasks).filter(move |(_, task)| !is_write(task))).map(|(id, _)| *id)
}

fn waited_for(tasks: &[(u64, NodeTask)]) -> impl Iterator<Item = &(u64, NodeTask)> {
    let waits_for_it = |task: &NodeTask| {
        let is_awaited = match task.follows {
            None | Some(Follow::Write(_)) => !task.claim.is_answered(),
            Some(Follow::Watch(_) | Follow::Turn) => !task.claim.has_said(),
            Some(Follow::Changes(_) | Follow::Heads | Follow::Live(_)) => false,
            Some(Follow::Session(_) | Follow::Lane(_) | Follow::Host) => false,
        };
        is_awaited && !task.task.is_finished()
    };
    (tasks.iter()).filter(move |(_, task)| waits_for_it(task))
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
    /// `session.watch` of a room.
    Session(super::session::Followed),
    /// `lane.follow` of one node's stream.
    Lane(methods::LaneFollow),
    /// The app's own feed: it goes on as it is.
    Host,
    /// A write its network's outbox holds: it goes on, through the new node. Told once nothing is left to ask the
    /// person about it, and never where it ends before that ([`out`]).
    Write(tokio::sync::watch::Receiver<bool>),
    /// A turn at what one view has at a time, had by no other as it was asked for: its first item says that it came.
    Turn,
}

impl Drop for NodeTask {
    fn drop(&mut self) {
        self.task.abort();
    }
}

fn call_of(ask: &[u8]) -> Result<methods::Call, wire::Error> {
    named(wire::decode_asked(ask).map_err(malformed)?)
}

fn named(call: methods::Call) -> Result<methods::Call, wire::Error> {
    let target = call.target.trim();
    match program::is_id(target) {
        true => Ok(methods::Call {
            target: target.to_owned(),
            body: call.body,
        }),
        false => Err(malformed("request names no target")),
    }
}

/// `call` to the program its target names for `view` ([`View::program_named`]).
fn led(view: &View, call: methods::Call) -> methods::Call {
    methods::Call {
        target: view.program_named(&call.target),
        body: call.body,
    }
}

/// The envelope of `program.query`, `program.watch` or `op.submit` from
/// `view`, to the program its target names for that view; `None` with the
/// request refused `malformed_request` when it names no program. Any
/// program may be named: whether a view may read or write it is that
/// program's to decide, never the view's manifest's.
pub(super) fn enveloped(view: &mut View, id: u64, payload: &[u8]) -> Option<methods::Call> {
    let call = call_of(payload);
    addressed(view, id, call)
}

/// [`enveloped`] of a call that came inside another request.
pub(super) fn enclosed(view: &mut View, id: u64, call: methods::Call) -> Option<methods::Call> {
    let call = named(call);
    addressed(view, id, call)
}

fn addressed(
    view: &mut View,
    id: u64,
    call: Result<methods::Call, wire::Error>,
) -> Option<methods::Call> {
    match call {
        Ok(call) => Some(led(view, call)),
        Err(refusal) => {
            view.reply(id, Err(refusal));
            None
        }
    }
}

pub(super) fn query(node: Node, ask: Vec<u8>) -> Answered {
    Box::pin(async move {
        let call = call_of(&ask)?;
        let capabilities = node.client.known_capabilities().await.map_err(refused)?;
        backend::signed_query(
            &node.client,
            capabilities.read_layer(),
            &*node.signer(),
            &node.network,
            &call.target,
            call.body,
        )
        .await
    })
}

pub(super) fn spawn_on(
    view: &mut View,
    id: u64,
    stage: &'static str,
    then: impl FnOnce(Node) -> Answered + rt::MaybeSend + 'static,
) {
    let on = move |node: Node, _: Vec<u8>, _: Claim| -> Answered { then(node) };
    spawn_method(view, id, &[], on, stage, None);
}

pub(super) async fn land_unasked(node: &Node, role: &str, op: Vec<u8>) -> Result<(), wire::Error> {
    let target = node.client.bound(role).await.map_err(refused)?;
    let sent = send_landed(node.client.clone(), node.seat()?, target, op).await?;
    match sent {
        Sent::Landed { outcome, .. } => match outcome {
            abi::Outcome::Applied { .. } => Ok(()),
            abi::Outcome::Rejected(refusal) => {
                Err(wire::Error::new(refusal.reason, refusal.sentence))
            }
        },
        Sent::Refused { refusal, .. } => Err(refusal),
        Sent::InDoubt { .. } => Err(wire::Error::new(
            refusal::NODE_FAILED,
            "the op may be with the node, and nothing here can tell how it ended",
        )),
    }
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

/// The write itself: whatever the person was asked, they said yes to.
async fn submit(node: Node, program: &'static str, ask: &[u8], signer: asking::Signer) -> Answer {
    let call = call_of(ask)?;
    let (call, spends) = match node.guest() {
        Some(_) => (call, false),
        None => invited(&node, call).await,
    };
    let client = node.client.clone();
    let held = outbox::hold(node, program, call, signer).await;
    let applied = matches!(
        held.as_deref().map(wire::decode::<methods::Submitted>),
        Ok(Ok(methods::Submitted::Applied { .. }))
    );
    let spent = spends && applied;
    if spent {
        crate::backend::identity::invite_spent(&client);
    }
    held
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
    /// The frame may be with a node, and nothing here can tell how it ended.
    InDoubt { frame: [u8; 32], until: u64 },
}

pub async fn send_landed(
    client: RpcClient,
    seat: backend::NetworkSeat,
    target: String,
    payload: Vec<u8>,
) -> Result<Sent, wire::Error> {
    let signer = seat.seated_signer().map_err(backend::unsigned)?;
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
            let (id, until) = (frame.body.id(), frame.body.until());
            Ok(match located.tx.receipt {
                Some(receipt) => Sent::Landed {
                    frame: id,
                    height: located.height,
                    outcome: receipt.outcome,
                },
                None => Sent::InDoubt { frame: id, until },
            })
        }
        Landed::Unknown { frame } => Ok(Sent::InDoubt {
            frame: frame.body.id(),
            until: frame.body.until(),
        }),
        Landed::Refused { frame, refusal } => Ok(Sent::Refused {
            frame: frame.body.id(),
            until: frame.body.until(),
            refusal: wire::Error::new(refusal.reason, refusal.sentence),
        }),
        Landed::Unsigned(refused) => Err(backend::unsigned(refused)),
    }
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
    Sealed(ToSeal),
}

impl Blob {
    /// The bytes of its body, as `op.put`'s `Sent` counts them.
    fn len(&self) -> u64 {
        match &self.body {
            Body::Bytes(bytes) => bytes.len() as u64,
            Body::Picked { len, .. } => *len,
            Body::Sealed(segment) => segment.len(),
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
            Body::Sealed(segment) => {
                let segment = segment.clone();
                let left = async move {
                    let sealed = segment.sealed().await;
                    sealed.map(|mut sealed| sealed.split_off(body_skipped as usize))
                };
                Box::pin(header.chain(futures::stream::once(left)))
            }
        }
    }
}

/// `op.put`'s blobs, checked at the ask: no blob, a kind the node does
/// not take, or a slice of no file the view holds (or past its end) is
/// `malformed_request`.
fn blobs_of(view: &View, put: methods::PutBlobs) -> Result<Vec<Blob>, wire::Error> {
    if put.blobs.is_empty() {
        return Err(malformed("`op.put` names no blob"));
    }
    let picked = |file| {
        let held = view.picker.picked(file);
        held.ok_or_else(|| malformed(format!("file {file} is not one the view holds")))
    };
    let blob = |methods::NewBlob { kind, body }| {
        if !blob::is_kind(&kind) {
            return Err(malformed(
                "a blob's kind is one word, without spaces or NUL",
            ));
        }
        let body = match body {
            methods::BlobBody::Bytes(bytes) => Body::Bytes(bytes),
            methods::BlobBody::Picked { file, offset, len } => {
                let picked = picked(file)?;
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
            methods::BlobBody::Sealed { file, index, key } => {
                let segment = ToSeal::of(picked(file)?, index, key);
                let none = || malformed(format!("file {file} has no segment {index}"));
                Body::Sealed(segment.ok_or_else(none)?)
            }
            methods::BlobBody::Offered { .. } => {
                return Err(malformed(
                    "the node offers it, and the view holds no bytes of it",
                ));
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
/// `stale_connection`, as any request on the old node. What the node offers
/// it puts itself ([`catalog::put_offered`]), and only `Held` is told. The press
/// that sent it waits for it ([`Press::uploads`]).
///
/// [`Press::uploads`]: crate::runtime::view::Press::uploads
pub(super) fn spawn_put(view: &mut View, id: u64, payload: &[u8]) {
    let stage = "host_call.op.put";
    let asked = match wire::decode_asked::<methods::PutBlobs>(payload) {
        Ok(asked) => asked,
        Err(error) => return view.refuse(id, refusal::MALFORMED_REQUEST, error),
    };
    let press = view.activation.clone();
    let uploads = move || {
        press
            .as_ref()
            .and_then(crate::runtime::view::Press::uploads)
    };
    match catalog::offered_in(&asked) {
        Ok(Some(offered)) => {
            let uploading = uploads();
            let putting = move |node, _, _| -> Answered {
                Box::pin(async move {
                    let _uploading = uploading;
                    catalog::put_offered(node, offered).await
                })
            };
            return spawn_method(view, id, &[], putting, stage, None);
        }
        Ok(None) => {}
        Err(refusal) => return view.reply(id, Err(refusal)),
    }
    let blobs = match blobs_of(view, asked) {
        Ok(blobs) => blobs,
        Err(refusal) => return view.reply(id, Err(refusal)),
    };
    let replies = view.replies.clone();
    let uploading = uploads();
    let putting = move |node, _, held: Claim| -> Answered {
        let sent = move |bytes| {
            let item = wire::encode(&methods::Putting::Sent(bytes));
            replies.answer(&held, id, Ok(item), false);
        };
        Box::pin(async move {
            let _uploading = uploading;
            put(node, blobs, sent).await
        })
    };
    spawn_method(view, id, &[], putting, stage, None);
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
    spawn_method(view, id, &[], save, "host_call.file.save", None);
}

#[cfg(feature = "ui")]
pub(in crate::runtime) fn spawn_keep(
    view: &mut View,
    id: u64,
    save: methods::SaveFile,
    files: &'static dyn crate::contract::Files,
) {
    let keep = move |node, _, _| -> Answered { Box::pin(kept(node, save, files)) };
    spawn_method(view, id, &[], keep, "host_call.file.save", None);
}

#[cfg(feature = "ui")]
pub(in crate::runtime) fn spawn_preview(
    view: &mut View,
    id: u64,
    ask: methods::PreviewFiles,
    files: &'static dyn crate::contract::Files,
) {
    let show = move |node: Node, _, _| -> Answered { Box::pin(previewed(node, ask, files)) };
    spawn_method(view, id, &[], show, "host_call.file.preview", None);
}

#[cfg(feature = "ui")]
pub(in crate::runtime) fn spawn_shrink(view: &mut View, id: u64, ask: methods::ShrinkPicture) {
    let read = move |node: Node, _, _| -> Answered { Box::pin(picture_shrunk(node, ask)) };
    spawn_method(view, id, &[], read, "host_call.file.shrink", None);
}

#[cfg(feature = "ui")]
async fn picture_shrunk(node: Node, ask: methods::ShrinkPicture) -> Answer {
    let methods::ShrinkPicture {
        blobs,
        columns,
        rows,
    } = ask;
    let bytes = whole_of(&node, blobs).await?;
    let shrunk = rt::task::blocking(move || crate::render::shrunk(&bytes, columns, rows)).await;
    let shrunk = shrunk.map_err(|error| host_fault(error.to_string()))?;
    (shrunk.map(|cells| methods::encode(&cells)))
        .map_err(|why| wire::Error::new(refusal::MALFORMED_REQUEST, why))
}

#[cfg(feature = "ui")]
fn unread(error: &Fetch) -> wire::Error {
    let said = match error {
        Fetch::Unreachable(why) => backend::unreached(why.english()).message,
        other => other.to_string(),
    };
    wire::Error::new(refusal::NODE_FAILED, said)
}

#[cfg(feature = "ui")]
async fn whole_of(node: &Node, blobs: Vec<[u8; 32]>) -> Result<Vec<u8>, wire::Error> {
    let ids: Vec<_> = blobs.into_iter().map(abi::BlobId::Sha256).collect();
    let mut loaded = std::collections::BTreeMap::new();
    let landed = |id, read| {
        loaded.insert(id, read);
    };
    (node.unsealing.read_each(&node.client, &ids, landed)).await;
    let mut bytes = Vec::new();
    for id in &ids {
        match loaded.get(id) {
            Some(Ok(body)) => bytes.extend_from_slice(body),
            Some(Err(error)) => return Err(unread(error)),
            None => return Err(host_fault("a picture's blob was not answered")),
        }
    }
    Ok(bytes)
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
    spawn_method(view, id, &[], copy, stage, None);
}

#[cfg(feature = "ui")]
async fn picture_copied(
    node: Node,
    blobs: Vec<[u8; 32]>,
    fetched: tokio::sync::oneshot::Sender<Vec<u8>>,
    copied: tokio::sync::oneshot::Receiver<Answer>,
) -> Answer {
    let bytes = whole_of(&node, blobs).await?;
    let closed = || host_fault("the view's window closed before the picture was copied");
    fetched.send(bytes).map_err(|_| closed())?;
    copied.await.map_err(|_| closed())?
}

#[cfg(feature = "av")]
pub(super) fn spawn_sound(view: &mut View, id: u64, sound: methods::SaveFile) {
    let play = move |node: Node, _, _| -> Answered { Box::pin(sounded(node, sound)) };
    spawn_method(view, id, &[], play, "host_call.sound.play", None);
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
    let landed = |id, read: Result<_, Fetch>| {
        loaded.insert(id, read.map(std::sync::Arc::new));
    };
    (node.unsealing.read_each(&node.client, &ids, landed)).await;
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
                        Some(Err(error)) => Err(unread(error)),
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
    let failed = crate::runtime::picker::Failed::default();
    let parts = blob_bodies(node, blobs, failed.clone());
    crate::runtime::picker::keep(files, &name, parts, failed).await
}

#[cfg(feature = "ui")]
fn blob_bodies(
    node: Node,
    blobs: Vec<[u8; 32]>,
    failed: crate::runtime::picker::Failed,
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
    let id = abi::BlobId::Sha256(digest);
    let Some(body) = held_or_refused(node.unsealing.read(&node.client, &id).await)? else {
        let hex = noded_client::hex::hex_encode(&digest);
        let missing = format!("the node holds no blob sha256:{hex}");
        return Err(wire::Error::new(refusal::NODE_FAILED, missing));
    };
    Ok(body.to_vec())
}

/// `file.save`'s task: the file the person chose (none: cancelled, `false`),
/// and each blob of `save` read from the node in order into it
/// (`picker::write`). A blob the node does not hold is refused
/// `node_failed`.
#[cfg(feature = "ui")]
async fn saved(
    node: Node,
    save: methods::SaveFile,
    chosen: impl std::future::Future<Output = Result<Option<std::path::PathBuf>, wire::Error>>,
) -> Answer {
    let Some(path) = chosen.await? else {
        return Ok(wire::encode(&false));
    };
    let failed = crate::runtime::picker::Failed::default();
    let parts = blob_bodies(node, save.blobs, failed.clone());
    crate::runtime::picker::write(path, &save.name, parts, failed).await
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
/// bundle. By then each is in this device's store, where that keeps such a
/// blob, so a view reads what it put with no word to the node. Its network's
/// outbox hears the digests first, to end the bundle's custody of each once a
/// write naming it applies ([`outbox`]).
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
    let mut blocks = node.client.heads_kept().await.map_err(refused)?;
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
    keep(&blobs, &ids).await;
    if let Some(network) = node.on.get() {
        network.outbox.uploaded(ids.clone());
    }
    Ok(wire::encode(&methods::Putting::Held(ids)))
}

async fn keep(blobs: &[Blob], ids: &[[u8; 32]]) {
    use futures::StreamExt as _;
    for (blob, digest) in blobs.iter().zip(ids) {
        let framed = blob.framed_from(0);
        let framed = framed.map(|part| part.map_err(|refusal| Fetch::Unreadable(refusal.message)));
        let kept = backend::blobs::keep_put(&abi::BlobId::Sha256(*digest), framed).await;
        if let Err(error) = kept {
            tracing::warn!(
                target: "ducktape::app",
                reason = "blob_unkept",
                %error,
                "a blob put from here was not kept; it is read back from the node"
            );
        }
    }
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

fn stalled(held: u64, cut: Option<Phrase>) -> wire::Error {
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
    blocks: &mut (impl futures::Stream<Item = noded_client::Result<noded::Head>> + Unpin),
    id: [u8; 32],
    until: u64,
    heard: &mut Option<u64>,
) -> wire::Error {
    use futures::StreamExt as _;
    let ask = noded::TxAsk {
        tx: noded::TxRef::Hash(id),
        most: 0,
    };
    while let Some(head) = blocks.next().await {
        let height = match head {
            Ok(head) => head.height,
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

/// The bundle the block that carries frame `id` put, read off `blocks` (the
/// node's heads): the program's refusal where it rejected the put, and
/// `anchor` once a block at `until` (the last that may carry the frame)
/// came without it.
async fn landed(
    node: &Node,
    blocks: &mut (impl futures::Stream<Item = noded_client::Result<noded::Head>> + Unpin),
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
    blocks: &mut (impl futures::Stream<Item = noded_client::Result<noded::Head>> + Unpin),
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
    let mut heights = heard.chain(blocks.map(|head| head.map(|head| head.height)));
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
    let id: String = wire::decode_asked(ask).map_err(malformed)?;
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

/// `blob.manifest`: any blob, as `blob.get` reads any blob, by its size and the view it carries: the one in its
/// `ducktape.view` section, or the blob itself for a view-only entry. A blob is a view by its manifest section, read or
/// not: one this host cannot read is a view with no manifest, never a program that draws nothing. A program's code is
/// not fetched to say it ([`outlined`]), and the bytes stay on the host. `None` is the node's word that it holds no such
/// blob.
pub(super) fn blob_manifest(node: Node, ask: Vec<u8>) -> Answered {
    Box::pin(async move {
        let id = blob_id(&ask)?;
        let outline = held_or_refused(outlined(&node, &id).await)?;
        Ok(wire::encode(&outline.map(|outline| {
            let view = outline.view.map(|view| methods::CarriedView {
                size: view.size,
                manifest: view.manifest,
            });
            methods::Manifested {
                size: outline.size,
                view,
            }
        })))
    })
}

pub(super) fn blob_section(node: Node, ask: Vec<u8>) -> Answered {
    Box::pin(async move {
        let asked: methods::SectionAsk = wire::decode_asked(&ask).map_err(malformed)?;
        let id = blob_named(&asked.id)?;
        let section = held_or_refused(section_of(&node, &id, &asked.name).await)?;
        Ok(wire::encode(&section.map(|section| methods::Sectioned {
            section: section.map(|section| section.to_vec()),
        })))
    })
}

async fn outlined(node: &Node, code: &abi::BlobId) -> Result<Outline, Fetch> {
    let apart = match in_parts(node, code).await {
        Some(components) => components.outline(code).await?,
        None => None,
    };
    if let Some(outline) = apart {
        return Ok(outline);
    }
    let (code, _) = backend::blobs::kept_bytes(&node.client, code).await?;
    Ok(Outline::of(&code))
}

pub(super) async fn section_of(
    node: &Node,
    code: &abi::BlobId,
    name: &str,
) -> Result<Option<backend::blobs::Blob>, Fetch> {
    let apart = match in_parts(node, code).await {
        Some(components) => components.section(code, name).await?,
        None => None,
    };
    if let Some(section) = apart {
        return Ok(section);
    }
    let (code, _) = backend::blobs::kept_bytes(&node.client, code).await?;
    Ok(code.part(|code| backend::views::section(code, name)))
}

/// The commit `code` says it was built from, as the network's own node holds it.
#[cfg(feature = "ui")]
pub(in crate::runtime) async fn built_from(
    connection: &super::super::Connection,
    code: &abi::BlobId,
) -> Option<String> {
    use abi::section::source::{SECTION, Source};
    let node = node_on(connection)?;
    let section = rt::task::entered(section_of(&node, code, SECTION)).await;
    let source: Source = abi::decode(&section.ok()??).ok()?;
    Some(source.commit)
}

/// What reads `code` a part at a time, so a few bytes of a program do not bring its megabytes; none where this device
/// holds it whole already, or the section index cannot be read.
async fn in_parts(node: &Node, code: &abi::BlobId) -> Option<std::sync::Arc<Components>> {
    let components = node.on.get()?.components()?;
    if backend::blobs::is_kept(code).await {
        return None;
    }
    let signer = node.signer();
    let indexed = components.indexed(code, &node.network, &*signer);
    indexed.await.ok().map(|()| components.clone())
}

fn held_or_refused<T>(read: Result<T, Fetch>) -> Result<Option<T>, wire::Error> {
    match read {
        Ok(read) => Ok(Some(read)),
        Err(Fetch::NotHeld) => Ok(None),
        Err(Fetch::Unreachable(why)) => Err(backend::unreached(why.english())),
        Err(error) => Err(host_fault(error)),
    }
}

pub(super) fn blob_get(node: Node, ask: Vec<u8>) -> Answered {
    Box::pin(async move {
        let id = blob_id(&ask)?;
        let body = held_or_refused(node.unsealing.read(&node.client, &id).await)?;
        Ok(wire::encode(&body.map(|body| body.to_vec())))
    })
}

pub(super) fn unseal(view: &mut View, id: u64, payload: &[u8]) {
    match wire::decode_asked::<methods::Unseal>(payload) {
        Ok(file) => {
            view.unsealing.takes(file);
            view.done(id);
        }
        Err(error) => view.refuse(id, refusal::MALFORMED_REQUEST, error),
    }
}

pub(super) fn status(node: Node, ask: Vec<u8>) -> Answered {
    Box::pin(async move {
        if wire::decode_asked::<()>(&ask).is_err() {
            return Err(malformed("chain.status takes no payload"));
        }
        let status = node.client.status().await.map_err(refused)?;
        Ok(wire::encode(&methods::NodeStatus {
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

fn makes_no_invite(reads_access: bool) -> &'static str {
    match reads_access {
        true => "This device holds no access info for this computer to put in an invite.",
        false => {
            "A browser can't make an invite. Add the Ducktape app to your account with \u{201c}Add a device\u{2026}\u{201d}, and make the invite there."
        }
    }
}

pub(super) fn device_invite(node: Node, _: Vec<u8>) -> Answered {
    Box::pin(async move {
        let Some((key, text)) = crate::backend::device_invite(&node.client).await else {
            let said = makes_no_invite(crate::backend::READS_ACCESS);
            return Err(wire::Error::new(refusal::INVITE_UNSUPPORTED, said));
        };
        Ok(wire::encode(&methods::DeviceInvite { key, text }))
    })
}

pub(super) fn spawn_invite(view: &mut View, id: u64, payload: &[u8]) {
    if !view.take_activation() {
        return view.refuse(
            id,
            refusal::NEEDS_GESTURE,
            "Signing an invite needs a press",
        );
    }
    let asker = Asker::of(view);
    spawn_method(
        view,
        id,
        payload,
        move |node, ask, _| invite(node, ask, asker),
        "host_call.invite.create",
        None,
    );
}

fn invitation(
    node: Node,
    ask: &[u8],
    asker: Asker,
) -> Result<crate::contract::MintInvite, wire::Error> {
    let days = wire::decode_asked::<methods::CreateInvite>(ask)
        .map_err(malformed)?
        .ttl_days;
    if days == 0 {
        return Err(malformed("ttl_days must be a positive integer"));
    }
    let network = node.network;
    Ok(crate::contract::MintInvite {
        client: node.client,
        network: network.clone(),
        confirm: Box::new(move |validator| {
            Box::pin(async move {
                let words =
                    crate::runtime::consent::inviting(asker.program, &network, &validator, days);
                asker.show(words).await?;
                Ok(days)
            })
        }),
    })
}

fn invite(node: Node, ask: Vec<u8>, asker: Asker) -> Answered {
    Box::pin(async move {
        let ask = invitation(node, &ask, asker)?;
        let Some(minted) = crate::contract::os().mint_invite(ask) else {
            return Err(wire::Error::new(
                refusal::INVITE_UNSUPPORTED,
                "Only the computer running this copy can make its invites.",
            ));
        };
        Ok(wire::encode(&minted.await?))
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
        Ok(wire::encode(&methods::BlockList {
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
        Ok(wire::encode(&block.map(block_of)))
    })
}

pub(super) fn tx(node: Node, ask: Vec<u8>) -> Answered {
    Box::pin(async move {
        let ask: methods::TxAsk = wire::decode_asked(&ask).map_err(malformed)?;
        let tx = match ask.tx {
            methods::TxRef::At { height, position } => noded::TxRef::At { height, position },
            methods::TxRef::Hash(hash) => noded::TxRef::Hash(hash),
        };
        let ask = noded::TxAsk { tx, most: ask.most };
        let located = node.client.tx(&ask).await.map_err(refused)?;
        Ok(wire::encode(&located.map(|located| methods::Located {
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
        Ok(wire::encode(&methods::FactsPage {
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
        Ok(wire::encode(&methods::TxPage {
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
