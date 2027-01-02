//! A follow of a program, on the node's one session, carries its changes and its standing queries
//! (`program.watch`), and a view hears every request it has on one feed through one joint, so what a
//! follow says of one block lands in one redraw. A node stands so many queries on a follow, and a feed
//! has as many follows as its queries take.
use super::*;
use noded_client::Heard;
use noded_client::wire::{Outcome, Pushed, Tip, Watch, Writes};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// Whether a feed hears its program's keys, or carries standing queries alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(in crate::runtime) enum Hears {
    Every,
    NoKey,
}

impl Hears {
    fn writes(self) -> Writes {
        match self {
            Hears::Every => Writes::Every,
            Hears::NoKey => Writes::Under(Vec::new()),
        }
    }
}

#[derive(Clone, Default)]
pub(super) struct Delivery {
    pub(super) change: Option<Answer>,
    answers: BTreeMap<u32, (u64, Watched)>,
}

#[derive(Clone)]
enum Watched {
    Answered(Vec<u8>),
    Moved,
    Refused(wire::Error),
    Ended(wire::Error),
}

impl Watched {
    fn item(self) -> (Answer, bool) {
        match self {
            Watched::Answered(bytes) => (Ok(wire::encode(&methods::Pushed(Some(bytes)))), false),
            Watched::Moved => (Ok(wire::encode(&methods::Pushed(None))), false),
            Watched::Refused(refusal) => (Err(refusal), false),
            Watched::Ended(refusal) => (Err(refusal), true),
        }
    }
}

pub(super) fn delivered(pending: Option<Delivery>, item: Delivery) -> Delivery {
    let Some(mut pending) = pending else {
        return item;
    };
    pending.change = match (pending.change.take(), item.change) {
        (Some(before), Some(change)) => Some(coalesced(Some(before), change)),
        (before, change) => before.or(change),
    };
    for (id, answer) in item.answers {
        if !matches!(pending.answers.get(&id), Some((_, Watched::Ended(_)))) {
            pending.answers.insert(id, answer);
        }
    }
    pending
}

#[derive(Default)]
pub(super) struct Standings {
    table: Mutex<Table>,
    moved: tokio::sync::Notify,
}

#[derive(Default)]
struct Table {
    ids: u32,
    told: u64,
    held: BTreeMap<u32, Standing>,
}

struct Standing {
    body: Vec<u8>,
    key: Vec<u8>,
    signer: Arc<dyn noded_client::Signer>,
    network: String,
    holders: usize,
    last: Option<(u64, Watched)>,
    retried: bool,
}

impl Table {
    fn told(&mut self, id: u32, watched: Watched) -> Option<(u64, Watched)> {
        let standing = self.held.get_mut(&id)?;
        if standing.ended() {
            return None;
        }
        standing.retried = false;
        let same = match (&standing.last, &watched) {
            (Some((_, Watched::Answered(before))), Watched::Answered(now)) => before == now,
            (Some((_, Watched::Refused(before))), Watched::Refused(now)) => before == now,
            _ => false,
        };
        if same {
            return None;
        }
        self.told += 1;
        let told = (self.told, watched);
        standing.last = Some(told.clone());
        Some(told)
    }
}

impl Standing {
    fn ended(&self) -> bool {
        matches!(self.last, Some((_, Watched::Ended(_))))
    }
}

impl Standings {
    fn hold(self: &Arc<Self>, body: &[u8], node: &Node) -> Held {
        let signer = node.signer();
        let key = signer.public_key();
        let mut table = lock(&self.table);
        let found = table.held.iter_mut().find(|(_, standing)| {
            standing.key == key && standing.body == body && !standing.ended()
        });
        if let Some((id, standing)) = found {
            standing.holders += 1;
            return Held {
                standings: self.clone(),
                id: *id,
            };
        }
        table.ids = table.ids.wrapping_add(1);
        let id = table.ids;
        let standing = Standing {
            body: body.to_vec(),
            key,
            signer,
            network: node.network.clone(),
            holders: 1,
            last: None,
            retried: false,
        };
        table.held.insert(id, standing);
        drop(table);
        self.moved.notify_one();
        Held {
            standings: self.clone(),
            id,
        }
    }

    #[cfg(test)]
    pub(super) fn held(&self) -> usize {
        lock(&self.table).held.len()
    }

    fn last(&self, id: u32) -> Option<(u64, Watched)> {
        let table = lock(&self.table);
        table
            .held
            .get(&id)
            .and_then(|standing| standing.last.clone())
    }
}

struct Held {
    standings: Arc<Standings>,
    id: u32,
}

impl Held {
    /// What it last heard, where that came after `told`.
    fn newer(&self, told: u64) -> Option<(u64, Watched)> {
        let last = self.standings.last(self.id);
        last.filter(|(seq, _)| *seq > told)
    }
}

impl Clone for Held {
    fn clone(&self) -> Self {
        if let Some(standing) = lock(&self.standings.table).held.get_mut(&self.id) {
            standing.holders += 1;
        }
        Held {
            standings: self.standings.clone(),
            id: self.id,
        }
    }
}

#[derive(Default)]
pub(in crate::runtime) struct Carried {
    held: Vec<Held>,
    joints: Vec<Arc<Joint>>,
}

pub(in crate::runtime) fn carried(view: &View) -> Carried {
    let mut carried = Carried::default();
    for joint in view.joints.values().filter_map(std::sync::Weak::upgrade) {
        for member in lock(&joint.joined.members).iter() {
            if let Kind::Watch {
                held: Some(held), ..
            } = &member.kind
            {
                carried.held.push(held.clone());
            }
        }
        carried.joints.push(joint);
    }
    carried
}

impl Drop for Held {
    fn drop(&mut self) {
        let mut table = lock(&self.standings.table);
        let Some(standing) = table.held.get_mut(&self.id) else {
            return;
        };
        standing.holders -= 1;
        if standing.holders == 0 {
            table.held.remove(&self.id);
            drop(table);
            self.standings.moved.notify_one();
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub(super) async fn socket(
    client: RpcClient,
    program: String,
    hears: Hears,
    followers: Followers<Delivery>,
    standings: Arc<Standings>,
) {
    let pushing = Pushing {
        client: &client,
        program: &program,
        hears,
        followers: &followers,
        standings: &standings,
    };
    let _dying = Dying::new(&followers, |refusal: wire::Error| pushing.end(refusal));
    pushing.run().await
}

/// The follows one feed's questions stand on.
#[derive(Default)]
struct Follows {
    each: Vec<OneFollow>,
    heard: futures::stream::SelectAll<rt::BoxStream<'static, Told>>,
}

struct OneFollow {
    watching: noded_client::Watching,
    /// What the node was asked on it, each with the tip its frame was signed over.
    sent: BTreeMap<u32, Tip>,
}

/// What one of the follows heard, by its place among them, or nothing once its socket closed.
type Told = (usize, Option<noded_client::Result<Heard>>);

type Opened = (
    noded_client::Watching,
    rt::BoxStream<'static, noded_client::Result<Heard>>,
);

impl Follows {
    fn add(&mut self, (watching, hears): Opened) {
        use futures::StreamExt as _;
        let nth = self.each.len();
        let heard = hears.map(move |heard| (nth, Some(heard)));
        let closed = futures::stream::iter([(nth, None)]);
        self.heard.push(Box::pin(heard.chain(closed)));
        self.each.push(OneFollow {
            watching,
            sent: BTreeMap::new(),
        });
    }

    fn sent(&self, id: u32) -> bool {
        self.each.iter().any(|follow| follow.sent.contains_key(&id))
    }

    fn forget(&mut self, id: u32) -> Option<Tip> {
        (self.each.iter_mut()).find_map(|follow| follow.sent.remove(&id))
    }

    /// Lets go of what nobody holds any more, which makes room on the follow it stood on.
    fn drop_all_but(&mut self, held: &BTreeMap<u32, Standing>) -> bool {
        self.each.iter_mut().all(|OneFollow { watching, sent }| {
            let gone: Vec<u32> = (sent.keys().copied())
                .filter(|id| !held.contains_key(id))
                .collect();
            gone.into_iter().all(|id| {
                sent.remove(&id);
                watching.send(Watch::Drop { id })
            })
        })
    }
}

struct Pushing<'a> {
    client: &'a RpcClient,
    program: &'a str,
    hears: Hears,
    followers: &'a Followers<Delivery>,
    standings: &'a Standings,
}

impl Pushing<'_> {
    async fn run(&self) {
        loop {
            let (lost, unopened) = match self.opened().await {
                Ok(lost) => (lost, None),
                Err(error) if error.refused_by_the_node() => {
                    tracing::debug!(target: "ducktape::app", %error, program = self.program,
                        "changes stream not opened");
                    return self.end(refused(error));
                }
                Err(error) => (error.to_string(), Some(refused(error))),
            };
            if lock(self.followers).turns(true) {
                tracing::warn!(target: "ducktape::app", program = self.program, reason = lost,
                    "changes stream lost: it opens again once the node answers");
            }
            self.until_answered(unopened).await;
        }
    }

    async fn until_answered(&self, unopened: Option<wire::Error>) {
        use futures::StreamExt as _;
        let opened = unopened.is_none();
        let mut unreached = unopened;
        let mut misses = std::pin::pin!(self.client.misses_until_answered(opened));
        loop {
            if let Some(refusal) = &unreached {
                self.tell_the_unanswered(refusal);
            }
            tokio::select! {
                missed = misses.next() => match missed {
                    Some(error) => unreached = Some(refused(error)),
                    None => return,
                },
                () = self.standings.moved.notified() => {}
            }
        }
    }

    fn tell_the_unanswered(&self, refusal: &wire::Error) {
        let unanswered: Vec<u32> = {
            let table = lock(&self.standings.table);
            let held = table.held.iter();
            held.filter(|(_, standing)| standing.last.is_none())
                .map(|(id, _)| *id)
                .collect()
        };
        let refused = unanswered
            .into_iter()
            .map(|id| (id, Watched::Refused(refusal.clone())));
        self.deliver(None, refused);
    }

    /// Follows until that is lost, and says why, or why the node did not take the follow. One turned down for the block
    /// its pass was signed over is asked for once more, under the pass of the next.
    async fn opened(&self) -> noded_client::Result<String> {
        match self.followed().await {
            Err(noded_client::Error::Refused(refusal)) if refusal.reason == abi::reason::ANCHOR => {
                self.followed().await
            }
            followed => followed,
        }
    }

    async fn followed(&self) -> noded_client::Result<String> {
        let writes = self.hears.writes();
        match self.client.watch(self.program, writes).await {
            Ok(first) => self.watched(first).await,
            Err(noded_client::Error::Failed { status: 404, .. }) => {
                let changes = self.client.changed_keys(self.program).await?;
                self.reopened();
                Ok(self.unwatched(changes).await)
            }
            Err(error) => Err(error),
        }
    }

    /// The node tells of each change from here on: what was missed until now is read again.
    fn reopened(&self) {
        if lock(self.followers).turns(false) {
            tracing::info!(target: "ducktape::app", program = self.program, "changes stream open again");
            let reread = Delivery {
                change: Some(Ok(reread())),
                ..Delivery::default()
            };
            lock(self.followers).send(reread);
        }
        let client = self.client.clone();
        drop(rt::task::spawn(
            async move { client.learn_block_time().await },
        ));
    }

    /// The questions go out right behind the follow, before the node has said that it took it. The first follow alone
    /// hears what this feed does of the program's keys; a further one is for the questions the others have no room for.
    async fn watched(&self, first: Opened) -> noded_client::Result<String> {
        use futures::StreamExt as _;
        let mut follows = Follows::default();
        follows.add(first);
        let mut parked = BTreeSet::new();
        let mut heads = None;
        let mut stands = false;
        loop {
            let open = match self.asked(&mut follows, &mut parked).await {
                Ok(open) => open,
                Err(error) if !stands => return Err(error),
                Err(error) => return Ok(error.to_string()),
            };
            if stands && !open {
                return Ok("the socket closed".to_owned());
            }
            if !parked.is_empty() {
                heads.get_or_insert_with(|| heads_feed(self.client));
            }
            let (nth, heard) = tokio::select! {
                Some(told) = follows.heard.next() => told,
                () = self.standings.moved.notified() => continue,
                () = next_head(heads.as_ref()), if !parked.is_empty() => {
                    parked.clear();
                    continue;
                }
            };
            match heard {
                Some(Ok(Heard::Stands)) if nth == 0 => {
                    stands = true;
                    self.reopened();
                }
                Some(Ok(Heard::Stands)) => {}
                Some(Ok(Heard::Pushed(pushed))) => {
                    self.heard(pushed, &mut follows, &mut parked).await
                }
                Some(Err(error)) if !stands => return Err(error),
                Some(Err(error)) => return Ok(error.to_string()),
                None => return Ok("the socket closed".to_owned()),
            }
        }
    }

    /// A node stands only so many questions on one follow.
    async fn with_room<'f>(
        &self,
        follows: &'f mut Follows,
    ) -> noded_client::Result<&'f mut OneFollow> {
        let has_room =
            |follow: &OneFollow| follow.sent.len() < noded_client::wire::MOST_LISTED as usize;
        let nth = match follows.each.iter().position(has_room) {
            Some(nth) => nth,
            None => {
                let writes = Hears::NoKey.writes();
                follows.add(self.client.watch(self.program, writes).await?);
                follows.each.len() - 1
            }
        };
        Ok(&mut follows.each[nth])
    }

    async fn asked(
        &self,
        follows: &mut Follows,
        parked: &mut BTreeSet<u32>,
    ) -> noded_client::Result<bool> {
        let asks: Vec<_> = {
            let table = lock(&self.standings.table);
            parked.retain(|id| table.held.contains_key(id));
            if !follows.drop_all_but(&table.held) {
                return Ok(false);
            }
            let held = table.held.iter();
            held.filter(|(id, standing)| {
                !follows.sent(**id) && !parked.contains(*id) && !standing.ended()
            })
            .map(|(id, standing)| {
                let signer = standing.signer.clone();
                (*id, standing.body.clone(), signer, standing.network.clone())
            })
            .collect()
        };
        for (id, body, signer, network) in asks {
            let asked = self
                .client
                .ask_frame(&*signer, network.as_bytes(), self.program, body)
                .await;
            let frame = match asked {
                Ok(frame) => frame,
                Err(noded_client::Asked::Unsigned(refused)) => {
                    let locked = crate::backend::unsigned(refused);
                    parked.insert(id);
                    self.deliver(None, [(id, Watched::Refused(locked))]);
                    continue;
                }
                Err(noded_client::Asked::Node(error)) => {
                    parked.insert(id);
                    self.deliver(None, [(id, Watched::Refused(refused(error)))]);
                    continue;
                }
            };
            let follow = self.with_room(follows).await?;
            follow.sent.insert(id, frame.body.anchor);
            let frame = frame.encode();
            if !follow.watching.send(Watch::Ask { id, frame }) {
                return Ok(false);
            }
        }
        Ok(true)
    }

    async fn heard(&self, pushed: Pushed, follows: &mut Follows, parked: &mut BTreeSet<u32>) {
        match pushed {
            Pushed::Answer {
                id,
                outcome: Outcome::Refused(refusal),
                ..
            } => {
                let signed_over = follows.forget(id);
                if refusal.reason == abi::reason::ANCHOR {
                    if !self.may_ask_again(id) {
                        parked.insert(id);
                    }
                    if let Some(refused) = signed_over {
                        let _ = self.client.anchor_after(refused).await;
                    }
                    return;
                }
                self.deliver(None, [(id, Watched::Ended(self.refused(id, refusal)))]);
            }
            Pushed::Answer { id, outcome, .. } => {
                self.deliver(None, [(id, self.watched_of(id, outcome))])
            }
            Pushed::Seed { .. } | Pushed::Seeded { .. } => {}
            Pushed::Block {
                height,
                writes,
                answers,
                ..
            }
            | Pushed::Flushed {
                height,
                writes,
                answers,
            } => {
                let change = (!writes.is_empty()).then(|| {
                    let keys = writes.into_iter().map(|(key, _)| key).collect();
                    Ok(wire::encode(&Some(methods::Change { height, keys })))
                });
                let answers = answers
                    .into_iter()
                    .map(|(id, outcome)| (id, self.watched_of(id, outcome)))
                    .collect::<Vec<_>>();
                self.deliver(change, answers);
            }
        }
    }

    fn watched_of(&self, id: u32, outcome: Outcome) -> Watched {
        match outcome {
            Outcome::Answered(bytes) => Watched::Answered(bytes),
            Outcome::Moved => Watched::Moved,
            Outcome::Refused(refusal) => Watched::Refused(self.refused(id, refusal)),
        }
    }

    fn refused(&self, id: u32, refusal: abi::Refusal) -> wire::Error {
        let table = lock(&self.standings.table);
        let key = table.held.get(&id).map(|standing| standing.key.clone());
        drop(table);
        refused(match key {
            Some(key) => self.client.refused(&key, refusal),
            None => noded_client::Error::Refused(refusal),
        })
    }

    fn may_ask_again(&self, id: u32) -> bool {
        let mut table = lock(&self.standings.table);
        let Some(standing) = table.held.get_mut(&id) else {
            return false;
        };
        !std::mem::replace(&mut standing.retried, true)
    }

    fn deliver(&self, change: Option<Answer>, outcomes: impl IntoIterator<Item = (u32, Watched)>) {
        let answers: BTreeMap<u32, (u64, Watched)> = {
            let mut table = lock(&self.standings.table);
            outcomes
                .into_iter()
                .filter_map(|(id, watched)| Some((id, table.told(id, watched)?)))
                .collect()
        };
        let anything = change.is_some() || !answers.is_empty();
        if anything {
            lock(self.followers).send(Delivery { change, answers });
        }
    }

    async fn unwatched(
        &self,
        mut changes: impl futures::Stream<Item = noded_client::Result<noded::Change>> + Unpin,
    ) -> String {
        use futures::StreamExt as _;
        loop {
            self.unsupported();
            let change = tokio::select! {
                change = changes.next() => change,
                () = self.standings.moved.notified() => continue,
            };
            let Some(Ok(change)) = change else {
                return "the socket closed".to_owned();
            };
            let keys = change.writes.into_iter().map(|(key, _)| key).collect();
            let change = methods::Change {
                height: change.height,
                keys,
            };
            let delivery = Delivery {
                change: Some(Ok(wire::encode(&Some(change)))),
                ..Delivery::default()
            };
            lock(self.followers).send(delivery);
        }
    }

    fn unsupported(&self) {
        let ids: Vec<u32> = lock(&self.standings.table).held.keys().copied().collect();
        let refusal = wire::Error::new(
            abi::reason::UNSUPPORTED,
            "this node pushes no query's answers: it has no /v1/watch",
        );
        let ended = ids
            .into_iter()
            .map(|id| (id, Watched::Ended(refusal.clone())));
        self.deliver(None, ended);
    }

    fn end(&self, refusal: wire::Error) {
        let answers = {
            let mut table = lock(&self.standings.table);
            let ids: Vec<u32> = table.held.keys().copied().collect();
            ids.into_iter()
                .filter_map(|id| Some((id, table.told(id, Watched::Ended(refusal.clone()))?)))
                .collect()
        };
        let mut fanout = lock(self.followers);
        fanout.ended = true;
        fanout.send(Delivery {
            change: Some(Err(refusal)),
            answers,
        });
    }
}

/// A question that could not be put, its anchor refused or its frame unsigned, is put again once the node has a new
/// block: from the heads, since a follow is told of a block only where it has something to say of it.
async fn next_head(heads: Option<&Heads>) {
    match heads {
        Some((_, slot)) => drop(slot.take().await),
        None => std::future::pending().await,
    }
}

/// What one query answers on a network, for the app itself: heard as it stands, then again each time
/// it moves. Nothing where the answer moved unsent, to be asked.
pub struct StandingAnswer {
    heard: tokio::sync::watch::Receiver<Option<Vec<u8>>>,
    follower: rt::task::Task,
}

impl StandingAnswer {
    /// The newest answer not heard yet; none once the node ended them.
    pub async fn next(&mut self) -> Option<Option<Vec<u8>>> {
        self.heard.changed().await.ok()?;
        Some(self.heard.borrow_and_update().clone())
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn played() -> (tokio::sync::watch::Sender<Option<Vec<u8>>>, Self) {
        let (tell, heard) = tokio::sync::watch::channel(None);
        let follower = rt::task::spawn(std::future::pending());
        (tell, Self { heard, follower })
    }

    pub(in crate::runtime::kernel) fn of(node: &Node, program: &str, query: &[u8]) -> Self {
        let held = standings_of(&node.client, program, Hears::NoKey).hold(query, node);
        let (feed, slot) = changes_feed(&node.client, program, Hears::NoKey);
        let (tell, heard) = tokio::sync::watch::channel(None);
        let follower = rt::task::spawn(async move {
            let _feed = feed;
            let mut told = 0;
            let mut ended = false;
            while !ended {
                if let Some((seq, watched)) = held.newer(told) {
                    told = seq;
                    match watched {
                        Watched::Answered(answer) => tell.send_replace(Some(answer)),
                        Watched::Moved => tell.send_replace(None),
                        Watched::Refused(_) => None,
                        Watched::Ended(_) => return,
                    };
                }
                ended = matches!(slot.take().await.change, Some(Err(_)));
            }
        });
        Self { heard, follower }
    }
}

impl Drop for StandingAnswer {
    fn drop(&mut self) {
        self.follower.abort();
    }
}

/// What `program` answers `query` on `network`; none while the app is on no node of it.
pub fn standing_answer(
    network: &crate::runtime::Network,
    program: &str,
    query: &[u8],
) -> Option<StandingAnswer> {
    let connection = network.connection.lock().expect("views rpc").clone();
    Some(StandingAnswer::of(&node_on(&connection)?, program, query))
}

pub(in crate::runtime) struct Joint {
    joined: Arc<Joined>,
    task: rt::task::Task,
}

impl Drop for Joint {
    fn drop(&mut self) {
        self.task.abort();
    }
}

#[derive(Default)]
struct Joined {
    members: Mutex<Vec<Member>>,
    poked: tokio::sync::Notify,
}

struct Member {
    key: u64,
    id: u64,
    claim: Claim,
    kind: Kind,
    _ended: tokio::sync::oneshot::Sender<()>,
}

enum Kind {
    Changes {
        reread: bool,
    },
    Watch {
        body: Vec<u8>,
        held: Option<Held>,
        told: u64,
    },
}

impl Member {
    fn awaits_its_first_word(&self) -> bool {
        matches!(self.kind, Kind::Watch { .. }) && !self.claim.has_said()
    }
}

struct Membership {
    joint: Arc<Joint>,
    key: u64,
}

impl Drop for Membership {
    fn drop(&mut self) {
        lock(&self.joint.joined.members).retain(|member| member.key != self.key);
    }
}

/// The feed a view's standing query rides: the one it already has of the program's keys, else one that hears none.
pub(super) fn ridden(view: &View, endpoint: &str, program: &str) -> Hears {
    let place = (endpoint.to_owned(), program.to_owned(), Hears::Every);
    match view.joints.get(&place) {
        Some(joint) if joint.strong_count() > 0 => Hears::Every,
        _ => Hears::NoKey,
    }
}

pub(super) fn join(
    view: &mut View,
    (id, before): (u64, Option<Claim>),
    node: Node,
    program: String,
    call: Option<methods::Call>,
) {
    static KEYS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let key = KEYS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let (ended, gone) = tokio::sync::oneshot::channel();
    let goes_on = before.is_some();
    let claim = before.as_ref().map(Claim::goes_on).unwrap_or_default();
    let (hears, kind, follows) = match call {
        None => (
            Hears::Every,
            Kind::Changes { reread: goes_on },
            Follow::Changes(program.clone()),
        ),
        Some(call) => {
            let hears = ridden(view, node.client.endpoint(), &program);
            let standings = standings_of(&node.client, &program, hears);
            let kind = Kind::Watch {
                body: call.body.clone(),
                held: (!goes_on).then(|| standings.hold(&call.body, &node)),
                told: 0,
            };
            (hears, kind, Follow::Watch(call))
        }
    };
    let member = Member {
        key,
        id,
        claim: claim.clone(),
        kind,
        _ended: ended,
    };
    let place = (node.client.endpoint().to_owned(), program.clone(), hears);
    let joint = match view.joints.get(&place).and_then(std::sync::Weak::upgrade) {
        Some(joint) => {
            lock(&joint.joined.members).push(member);
            joint.joined.poked.notify_one();
            joint
        }
        None => {
            view.joints.retain(|_, joint| joint.strong_count() > 0);
            let wanted = Wanted::of(view, goes_on);
            let joint = Arc::new(Joint::open(view, node, (program, hears), wanted, member));
            view.joints.insert(place, Arc::downgrade(&joint));
            joint
        }
    };
    let membership = Membership { joint, key };
    start(view, id, Some(follows), claim, async move {
        let _membership = membership;
        let _ = gone.await;
    });
}

impl Joint {
    fn open(
        view: &View,
        node: Node,
        (program, hears): (String, Hears),
        wanted: Wanted,
        first: Member,
    ) -> Self {
        let joined = Arc::new(Joined {
            members: Mutex::new(vec![first]),
            poked: tokio::sync::Notify::new(),
        });
        joined.poked.notify_one();
        let feed = wanted
            .begins()
            .then(|| changes_feed(&node.client, &program, hears));
        let running = Running {
            joined: joined.clone(),
            replies: view.replies.clone(),
            node,
            program,
            hears,
            wanted,
            feed,
        };
        Joint {
            joined,
            task: rt::task::spawn(running.run()),
        }
    }
}

struct Running {
    joined: Arc<Joined>,
    replies: Arc<Replies>,
    node: Node,
    program: String,
    hears: Hears,
    wanted: Wanted,
    feed: Option<Changes>,
}

impl Running {
    async fn run(mut self) {
        let mut drained = self.replies.drains();
        let mut after_an_end = false;
        loop {
            if self.feed.is_none() {
                let missed = self.waits_until_it_begins().await;
                after_an_end &= !missed;
                let idle = lock(&self.joined.members).is_empty();
                if idle {
                    self.joined.poked.notified().await;
                    continue;
                }
            }
            let delivery = match &self.feed {
                None => {
                    self.holds();
                    let feed = changes_feed(&self.node.client, &self.program, self.hears);
                    self.feed = Some(feed);
                    if !std::mem::take(&mut after_an_end) {
                        self.joined.back();
                    }
                    Delivery::default()
                }
                Some((feed, slot)) => tokio::select! {
                    delivery = slot.take() => delivery,
                    () = self.joined.poked.notified() => {
                        self.holds();
                        Delivery::default()
                    }
                    () = self.wanted.end(&feed.is_lost, || self.joined.awaits_a_first_word()) => {
                        self.feed = None;
                        continue;
                    }
                },
            };
            let ended = matches!(delivery.change, Some(Err(_)));
            drained.borrow_and_update();
            let told = self.joined.tell(&self.replies, delivery, |_| true);
            if ended {
                self.feed = None;
                after_an_end = true;
                continue;
            }
            if told && !self.is_taken(&mut drained).await {
                return;
            }
        }
    }

    async fn waits_until_it_begins(&mut self) -> bool {
        let mut waited = false;
        while !self.begins() {
            waited = true;
            if self.wanted.rests() {
                self.joined.lets_go_of_answers();
            }
            tokio::select! {
                () = self.wanted.moves() => {}
                () = self.joined.poked.notified() => {}
            }
        }
        waited
    }

    fn begins(&self) -> bool {
        let is_awaited = self.wanted.may_begin() && self.joined.awaits_a_first_word();
        self.wanted.begins() || is_awaited
    }

    fn holds(&self) {
        let standings = standings_of(&self.node.client, &self.program, self.hears);
        self.joined.hold(&standings, &self.node);
    }

    async fn is_taken(&mut self, drained: &mut tokio::sync::watch::Receiver<()>) -> bool {
        while let Some((feed, slot)) = &self.feed {
            tokio::select! {
                drawn = drained.changed() => return drawn.is_ok(),
                () = self.wanted.end(&feed.is_lost, || self.joined.awaits_a_first_word()) => {
                    self.feed = None;
                    return true;
                }
                () = self.joined.poked.notified() => self.holds(),
                () = slot.filled.notified() => {}
            }
            let waits = |member: &Member| !member.claim.has_said();
            self.joined.tell(&self.replies, Delivery::default(), waits);
        }
        true
    }
}

impl Joined {
    fn awaits_a_first_word(&self) -> bool {
        lock(&self.members)
            .iter()
            .any(Member::awaits_its_first_word)
    }

    fn lets_go_of_answers(&self) {
        for member in lock(&self.members).iter_mut() {
            if let Kind::Watch { held, .. } = &mut member.kind {
                *held = None;
            }
        }
    }

    fn hold(&self, standings: &Arc<Standings>, node: &Node) {
        for member in lock(&self.members).iter_mut() {
            if let Kind::Watch { body, held, told } = &mut member.kind {
                held.get_or_insert_with(|| {
                    *told = 0;
                    standings.hold(body, node)
                });
            }
        }
    }

    fn back(&self) {
        for member in lock(&self.members).iter_mut() {
            if let Kind::Changes { reread } = &mut member.kind {
                *reread = true;
            }
        }
    }

    /// Tells each member `to` holds for what `delivery` has for it; whether anyone was told.
    fn tell(&self, replies: &Replies, delivery: Delivery, to: impl Fn(&Member) -> bool) -> bool {
        let mut members = lock(&self.members);
        let mut items = Vec::new();
        let each = members.iter_mut().enumerate();
        for (at, member) in each.filter(|(_, member)| to(member)) {
            let item = match &mut member.kind {
                Kind::Changes { reread } => match std::mem::take(reread) {
                    true => Some((Ok(super::reread()), false)),
                    false => delivery.change.clone().map(|change| {
                        let done = change.is_err();
                        (change, done)
                    }),
                },
                Kind::Watch { held: None, .. } => None,
                Kind::Watch {
                    held: Some(held),
                    told,
                    ..
                } => {
                    let heard = match delivery.answers.get(&held.id) {
                        Some(answer) => Some(answer.clone()),
                        None => held.standings.last(held.id),
                    };
                    heard.filter(|(seq, _)| *seq > *told).map(|(seq, watched)| {
                        *told = seq;
                        watched.item()
                    })
                }
            };
            if let Some((answer, done)) = item {
                items.push((at, answer, done));
            }
        }
        let ends: Vec<(usize, bool)> = items.iter().map(|(at, _, done)| (*at, *done)).collect();
        let told = replies.items(
            items
                .into_iter()
                .map(|(at, answer, done)| (&members[at].claim, members[at].id, answer, done)),
        );
        let gone: Vec<usize> = ends
            .into_iter()
            .zip(&told)
            .filter(|((_, done), told)| *done || !**told)
            .map(|((at, _), _)| at)
            .collect();
        let mut at = 0;
        members.retain(|_| {
            let kept = !gone.contains(&at);
            at += 1;
            kept
        });
        told.contains(&true)
    }
}

#[cfg(test)]
mod tests;
