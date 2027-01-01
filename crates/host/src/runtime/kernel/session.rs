//! `session.*`: a room's session (`abi::session`) for a view. The host mirrors the state track from
//! the named leader's signed keyframes and ticks, asks for a keyframe again once the mirror is lost,
//! and sends each input on the view's input track, signed by the seated key and numbered by the ticks
//! it heard, for the room's own code to judge. A named leader is on air only once it has started the
//! room, so a watch waits for its state track, holding the input track up meanwhile, until the role
//! says that nobody will put the room on air ([`Watching::over`]). A connect opens a watch again on the
//! new node, its view hearing `Reopening` ([`reopen`]).
use std::collections::BTreeMap;
use std::sync::Arc;

use abi::session::{
    Event, Failure, Input, PRECONF_NAMESPACE, STATE_TRACK, Sent, Session as Room, Signed, Update,
    Write, input_statement, input_track, state_root,
};
use abi::view_sign::VIEW_SIGN;
use futures::FutureExt as _;
use futures::future::Fuse;
use live_wire::MAX_GROUP_BYTES;
use sessions_role::{Query, Reply};
use sha2::{Digest as _, Sha256};
use tokio::sync::{mpsc, oneshot};
use wire::methods::{
    Queued, SessionEntry, SessionEvent, SessionInput, SessionItem, SessionSend, SessionWrite,
};

use super::live::{ready, stamp_room};
use super::node::{
    Follow, Items, Node, StandingAnswer, connected, spawn_reply, spawn_subscription,
};
use super::*;
use crate::backend::live::{
    Ask, Data, Heard, Mode, Next, Object, Outbox, Pushed, Session, Start, Track,
};

#[cfg(test)]
mod tests;

pub(in crate::runtime) struct Controller {
    room: String,
    sends: mpsc::UnboundedSender<Sending>,
    activated: bool,
}

/// What a watch follows, for a connect to open it again.
#[derive(Clone)]
pub(super) struct Followed {
    room: String,
    account: u64,
}

struct Sending {
    body: Vec<u8>,
    answer: oneshot::Sender<Answer>,
}

fn said(refusal: wire::Error, failure: &Failure) -> wire::Error {
    let Failure { reason, detail, .. } = failure;
    wire::Error::new(
        refusal.code,
        format!("no node can run this room ({reason}): {detail}"),
    )
}

fn has_no_publisher(closed: &wire::Error) -> bool {
    matches!(
        closed.code.as_str(),
        refusal::PUBLISHER_GONE | refusal::TRACK_ENDED | refusal::UNKNOWN_TRACK
    )
}

fn no_session(room: &str) -> wire::Error {
    wire::Error::new(
        refusal::NO_SESSION,
        format!("the sessions role holds no session for room {room}"),
    )
}

pub(super) fn watch(view: &mut View, id: u64, payload: &[u8], props: &Option<Props>) {
    let room = match wire::decode_asked::<String>(payload) {
        Ok(room) => room,
        Err(error) => return view.refuse(id, refusal::MALFORMED_REQUEST, error),
    };
    view.tracks
        .sessions
        .retain(|controller| !controller.sends.is_closed());
    let watched = view
        .tracks
        .sessions
        .iter()
        .any(|controller| controller.room == room);
    if watched {
        return view.refuse(
            id,
            refusal::DUPLICATE_TRACK,
            "this view already watches the room's session",
        );
    }
    let Some(account) = seated_account(props) else {
        return view.refuse(
            id,
            refusal::SESSION_LOCKED,
            "a session needs the seated key's account",
        );
    };
    let followed = Followed { room, account };
    let Some(live) = ready(view, id) else {
        return;
    };
    let Some(node) = connected(view, id) else {
        return;
    };
    open(view, id, node, live, followed, false);
}

pub(super) fn reopen(view: &mut View, id: u64, node: Node, followed: Followed) {
    let Some(live) = view.connection.live.clone() else {
        return view.refuse(id, refusal::NOT_CONNECTED, "not connected to a computer");
    };
    let mut activated = false;
    view.tracks.sessions.retain(|controller| {
        let this = controller.room == followed.room;
        activated |= this & controller.activated;
        !this
    });
    let reopening = Ok(wire::encode(&SessionItem::Reopening));
    view.replies.item(id, reopening, false);
    open(view, id, node, live, followed, activated);
}

fn open(
    view: &mut View,
    id: u64,
    node: Node,
    live: Arc<dyn Session>,
    followed: Followed,
    activated: bool,
) {
    let follows = Follow::Session(followed.clone());
    let Followed { room, account } = followed;
    let chain = view.connection.chain.clone();
    let (state, input) = match (
        stamp_room(&chain, view.program, &room),
        stamp_room(&chain, view.program, &room),
    ) {
        (Ok(state), Ok(input)) => (
            Track {
                namespace: state,
                name: STATE_TRACK.into(),
            },
            Track {
                namespace: input,
                name: input_track(account),
            },
        ),
        (Err(why), _) | (_, Err(why)) => return view.refuse(id, refusal::MALFORMED_REQUEST, why),
    };
    let (sends, sent) = mpsc::unbounded_channel();
    view.tracks.sessions.push(Controller {
        room: room.clone(),
        sends,
        activated,
    });
    let watching = Watching {
        room: Room {
            program: view.program.to_owned(),
            room,
        },
        node,
        live,
        state,
        input,
    };
    spawn_subscription(view, id, follows, move |items| watching.run(sent, items));
}

pub(super) fn send(view: &mut View, id: u64, payload: &[u8]) {
    let ask = match wire::decode_asked::<SessionSend>(payload) {
        Ok(ask) => ask,
        Err(error) => return view.refuse(id, refusal::MALFORMED_REQUEST, error),
    };
    let found = view
        .tracks
        .sessions
        .iter()
        .position(|controller| controller.room == ask.room && !controller.sends.is_closed());
    let Some(found) = found else {
        return view.refuse(
            id,
            refusal::LIVE_NOT_PUBLISHED,
            "this view watches no session of that room",
        );
    };
    if !view.tracks.sessions[found].activated {
        if !view.take_activation() {
            return view.refuse(
                id,
                refusal::NEEDS_GESTURE,
                "a session's first `session.send` needs a press or key",
            );
        }
        view.tracks.sessions[found].activated = true;
    }
    let (answer, answered) = oneshot::channel();
    let sending = Sending {
        body: ask.body,
        answer,
    };
    if view.tracks.sessions[found].sends.send(sending).is_err() {
        return view.refuse(
            id,
            refusal::LIVE_NOT_PUBLISHED,
            "this view's session of that room ended",
        );
    }
    spawn_reply(view, id, async move {
        answered
            .await
            .unwrap_or_else(|_| Err(host_fault("the session's watch ended before it sent")))
    });
}

struct Watching {
    room: Room,
    node: Node,
    live: Arc<dyn Session>,
    state: Track,
    input: Track,
}

/// The last tick heard, the leader who signed it, and the number the next input takes: past that tick,
/// and past the input before it.
#[derive(Default)]
struct Numbers {
    leader: Vec<u8>,
    tick: u64,
    next: u64,
}

impl Numbers {
    fn heard(&mut self, leader: Vec<u8>, tick: u64) {
        let goes_on = self.leader == leader && tick >= self.tick;
        if !goes_on {
            self.next = 0;
        }
        self.leader = leader;
        self.tick = tick;
        self.next = self.next.max(tick.saturating_add(1));
    }

    fn take(&mut self) -> u64 {
        let seq = self.next;
        self.next = seq.saturating_add(1);
        seq
    }
}

type StateKeys = BTreeMap<Vec<u8>, Vec<u8>>;

/// The pieces of updates longer than a relay object, by group: a track's groups come mixed, and only
/// one group's objects come in order. All together stay within a group's size, the oldest group let go
/// first, since a newer one opens with the whole state.
#[derive(Default)]
struct Pieces {
    groups: BTreeMap<u64, Vec<u8>>,
    let_go: Option<u64>,
}

impl Pieces {
    fn whole(&mut self, group: u64, update: Update) -> Result<Option<Update>, String> {
        let of_a_group_let_go = self.let_go.is_some_and(|newest| group <= newest);
        if of_a_group_let_go {
            return Ok(None);
        }
        let mut held = self.groups.remove(&group).unwrap_or_default();
        let Update::Part { last, bytes } = update else {
            return Ok(Some(update));
        };
        held.extend(bytes);
        if held.len() > MAX_GROUP_BYTES {
            return Err("an update in pieces is longer than a group".into());
        }
        if !last {
            self.groups.insert(group, held);
            self.fit();
            return Ok(None);
        }
        match abi::decode::<Update>(&held) {
            Ok(Update::Part { .. }) => Err("an update's pieces hold a piece".into()),
            Ok(update) => Ok(Some(update)),
            Err(fault) => Err(fault.sentence),
        }
    }

    fn fit(&mut self) {
        let mut bytes: usize = self.groups.values().map(Vec::len).sum();
        while bytes > MAX_GROUP_BYTES {
            let Some((oldest, held)) = self.groups.pop_first() else {
                return;
            };
            bytes -= held.len();
            self.let_go = self.let_go.max(Some(oldest));
        }
    }

    fn ended(&mut self, group: u64) {
        self.groups.remove(&group);
    }
}

fn signer_of(update: &Update) -> Vec<u8> {
    match update {
        Update::Keyframe(signed) => signed.key.clone(),
        Update::Preconf(signed) => signed.key.clone(),
        Update::Part { .. } => Vec::new(),
    }
}

/// The room's state as its leader's keyframes and ticks leave it. A lost state leaves its numbers, which
/// the next keyframe goes on from; an input waits for a state.
#[derive(Default)]
struct Mirror {
    pieces: Pieces,
    state: Option<StateKeys>,
    numbers: Numbers,
    awaiting: bool,
    lost: Option<(u64, Vec<u8>)>,
}

#[derive(Debug)]
struct Missed {
    reason: String,
    refetch: bool,
}

fn sha256(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

fn rooted(state: &BTreeMap<Vec<u8>, Vec<u8>>) -> abi::Root {
    state_root(state.iter(), &mut sha256)
}

fn signed_by<T: borsh::BorshSerialize>(signed: &Signed<T>, leader: &[u8]) -> bool {
    signed.key == leader
        && ed25519_verified(
            &signed.key,
            PRECONF_NAMESPACE,
            &abi::encode(&signed.body),
            &signed.signature,
        )
}

fn ed25519_verified(key: &[u8], namespace: &[u8], message: &[u8], signature: &[u8]) -> bool {
    let Ok(key) = <[u8; 32]>::try_from(key) else {
        return false;
    };
    let (Ok(key), Ok(signature)) = (
        ed25519_dalek::VerifyingKey::from_bytes(&key),
        ed25519_dalek::Signature::from_slice(signature),
    ) else {
        return false;
    };
    key.verify_strict(&union_unique(namespace, message), &signature)
        .is_ok()
}

fn union_unique(namespace: &[u8], message: &[u8]) -> Vec<u8> {
    let mut framed = Vec::with_capacity(5 + namespace.len() + message.len());
    let mut length = namespace.len();
    loop {
        let low = (length & 0x7f) as u8;
        length >>= 7;
        if length == 0 {
            framed.push(low);
            break;
        }
        framed.push(low | 0x80);
    }
    framed.extend_from_slice(namespace);
    framed.extend_from_slice(message);
    framed
}

fn event_of(input: Input) -> SessionInput {
    let event = match input.event {
        Event::Joined => SessionEvent::Joined,
        Event::Sent(sent) => SessionEvent::Sent {
            seq: sent.seq,
            key: sent.key,
            body: sent.body,
        },
        Event::Left => SessionEvent::Left,
    };
    SessionInput {
        account: input.account,
        event,
    }
}

fn write_of((key, value): Write) -> SessionWrite {
    SessionWrite { key, value }
}

fn entry_of((key, value): (&Vec<u8>, &Vec<u8>)) -> SessionEntry {
    SessionEntry {
        key: key.clone(),
        value: value.clone(),
    }
}

impl Mirror {
    fn stands(&mut self, leader: Vec<u8>, tick: u64, state: StateKeys) {
        self.numbers.heard(leader, tick);
        self.state = Some(state);
    }

    fn subscribed_again(&mut self) {
        *self = Mirror {
            numbers: std::mem::take(&mut self.numbers),
            ..Mirror::default()
        };
    }

    fn missed(&mut self, reason: &str, from: &(u64, Vec<u8>)) -> Missed {
        let refetch = self.state.is_none() && !self.awaiting;
        self.awaiting |= refetch;
        if refetch {
            self.lost = Some(from.clone());
        }
        Missed {
            reason: reason.into(),
            refetch,
        }
    }

    fn take(
        &mut self,
        room: &Room,
        leader: &[u8],
        group: u64,
        update: Update,
        at_micros: u64,
    ) -> Result<Option<SessionItem>, Missed> {
        let from = (group, signer_of(&update));
        if self.lost.as_ref() == Some(&from) {
            return Ok(None);
        }
        self.lost = None;
        match update {
            Update::Part { .. } => Ok(None),
            Update::Keyframe(signed) => {
                self.awaiting = false;
                if !signed_by(&signed, leader) {
                    return Err(self.missed("a keyframe not signed by the session's leader", &from));
                }
                let keyframe = signed.body;
                if keyframe.session != *room {
                    return Err(self.missed("a keyframe of another session", &from));
                }
                let state: BTreeMap<Vec<u8>, Vec<u8>> = keyframe.state.into_iter().collect();
                if rooted(&state) != keyframe.root {
                    return Err(self.missed("a keyframe whose state does not have its root", &from));
                }
                let same_leader = self.numbers.leader == from.1;
                let same_state =
                    (self.state.as_ref()).is_some_and(|held| rooted(held) == keyframe.root);
                let no_earlier = keyframe.tick >= self.numbers.tick;
                let continues_the_told_state = same_leader && same_state && no_earlier;
                let told = (!continues_the_told_state).then(|| SessionItem::Reset {
                    tick: keyframe.tick,
                    state: state.iter().map(entry_of).collect(),
                    at_micros,
                });
                self.stands(from.1, keyframe.tick, state);
                Ok(told)
            }
            Update::Preconf(signed) => {
                if !signed_by(&signed, leader) {
                    return Err(self.missed("a tick not signed by the session's leader", &from));
                }
                let preconf = signed.body;
                let Some(state) = &self.state else {
                    return Err(self.missed("a tick before its keyframe", &from));
                };
                if preconf.session != *room || preconf.tick < self.numbers.tick {
                    return Err(
                        self.missed("a tick of another session, or one before the state", &from)
                    );
                }
                let mut after = state.clone();
                for (key, value) in &preconf.writes {
                    match value {
                        Some(value) => after.insert(key.clone(), value.clone()),
                        None => after.remove(key),
                    };
                }
                if rooted(&after) != preconf.root {
                    self.state = None;
                    return Err(self.missed("a tick whose writes do not leave its root", &from));
                }
                self.stands(from.1, preconf.tick, after);
                Ok(Some(SessionItem::Tick {
                    tick: preconf.tick,
                    inputs: preconf.inputs.into_iter().map(event_of).collect(),
                    writes: preconf.writes.into_iter().map(write_of).collect(),
                    at_micros,
                }))
            }
        }
    }
}

fn reply_in(answer: &[u8]) -> Result<Reply, wire::Error> {
    abi::decode(answer).map_err(|fault| host_fault(fault.sentence))
}

impl Watching {
    async fn asked(&self, query: &Query) -> Result<Reply, wire::Error> {
        let target = self
            .node
            .client
            .bound(abi::role::SESSIONS)
            .await
            .map_err(refused)?;
        let answer = backend::signed_query(
            &self.node.client,
            backend::Layer::Confirmed,
            &*self.node.signer(),
            &self.node.network,
            &target,
            abi::encode(query),
        )
        .await?;
        reply_in(&answer)
    }

    async fn leader(&self) -> Result<Option<Vec<u8>>, wire::Error> {
        match self.asked(&Query::Session(self.room.clone())).await? {
            Reply::Session(row) => Ok(row
                .filter(|row| !row.ended)
                .map(|row| row.leader.unwrap_or_default())),
            _ => Err(host_fault(
                "the sessions role answered a session with something else",
            )),
        }
    }

    /// Why nobody will put on air a room whose state track `closed`, once the role says so: a leader's
    /// node tells it only after the track is gone.
    async fn over(&self, closed: wire::Error) -> wire::Error {
        let role = match self.node.client.bound(abi::role::SESSIONS).await {
            Ok(role) => role,
            Err(error) => return refused(error),
        };
        let asks = [
            Query::Session(self.room.clone()),
            Query::Failure(self.room.clone()),
        ];
        let [mut session, mut failure] =
            (asks.each_ref()).map(|ask| StandingAnswer::of(&self.node, &role, &abi::encode(ask)));
        loop {
            let (answer, ask) = tokio::select! {
                answer = session.next() => (answer, &asks[0]),
                answer = failure.next() => (answer, &asks[1]),
            };
            let reply = match answer {
                Some(Some(answer)) => reply_in(&answer),
                Some(None) => self.asked(ask).await,
                None => return closed,
            };
            match reply {
                Ok(Reply::Session(row)) if row.as_ref().is_none_or(|row| row.ended) => {
                    return no_session(&self.room.room);
                }
                Ok(Reply::Failure(Some(why))) => return said(closed, &why),
                Ok(_) => {}
                Err(refusal) => return refusal,
            }
        }
    }

    async fn open(&self, ask: Ask) -> Result<crate::backend::live::Request, wire::Error> {
        self.live.open(ask).await
    }

    fn publish(&self, outbox: &Arc<Outbox>) -> Ask {
        Ask::Publish {
            track: self.input.clone(),
            mode: Mode::Stream,
            priority: 0,
            objects: outbox.clone(),
        }
    }

    fn subscribe(&self) -> Ask {
        Ask::Subscribe {
            track: self.state.clone(),
            from: Start::Latest,
        }
    }

    fn announces(&self) -> Ask {
        Ask::Watch {
            namespace: self.state.namespace.clone(),
        }
    }

    async fn run(self, mut sends: mpsc::UnboundedReceiver<Sending>, mut items: Items) {
        let mut leader = match self.leader().await {
            Ok(Some(leader)) => leader,
            Ok(None) => return items.last(no_session(&self.room.room)),
            Err(refusal) => return items.last(refusal),
        };
        let outbox = Outbox::new(Mode::Stream);
        let mut publication = match self.open(self.publish(&outbox)).await {
            Ok(request) => request,
            Err(refusal) => return items.last(refusal),
        };
        let mut subscription = match self.open(self.subscribe()).await {
            Ok(request) => request,
            Err(refusal) => return items.last(refusal),
        };
        let mut over = std::pin::pin!(Fuse::terminated());
        let mut mirror = Mirror::default();
        let mut opened = false;
        let mut group = 0;
        loop {
            let item = tokio::select! {
                biased;
                heard = publication.heard.recv() => match heard {
                    Some(Heard::Closed(refusal)) => return items.last(refusal),
                    Some(_) => continue,
                    None => match self.open(self.publish(&outbox)).await {
                        Ok(request) => {
                            publication = request;
                            continue;
                        }
                        Err(refusal) => return items.last(refusal),
                    },
                },
                refusal = over.as_mut() => return items.last(refusal),
                next = subscription.next() => match next {
                    Some(Next::Heard(Heard::Subscribed { .. })) => {
                        over.set(Fuse::terminated());
                        mirror.pieces = Pieces::default();
                        let again =
                            std::mem::replace(&mut opened, true) && mirror.state.take().is_some();
                        match again {
                            true => SessionItem::Reopening,
                            false => continue,
                        }
                    }
                    Some(Next::Heard(Heard::Closed(closed))) => {
                        if !has_no_publisher(&closed) {
                            return items.last(closed);
                        }
                        over.set(self.over(closed).fuse());
                        subscription = match self.open(self.announces()).await {
                            Ok(request) => request,
                            Err(refusal) => return items.last(refusal),
                        };
                        let was_told = mirror.state.is_some();
                        mirror.subscribed_again();
                        match was_told {
                            true => SessionItem::Reopening,
                            false => continue,
                        }
                    }
                    Some(Next::Heard(Heard::Announce { track, up: true, .. })) if track.name == self.state.name => {
                        subscription = match self.open(self.subscribe()).await {
                            Ok(request) => request,
                            Err(refusal) => return items.last(refusal),
                        };
                        continue;
                    }
                    Some(Next::Heard(_)) => continue,
                    Some(Next::Data(Data::GroupEnd { group, .. })) => {
                        mirror.pieces.ended(group);
                        continue;
                    }
                    Some(Next::Data(Data::Object { group, body, .. })) => {
                        let at_micros = crate::runtime::host_clock_micros(rt::time::Instant::now());
                        match self.taken(&mut mirror, &mut leader, group, &body, at_micros).await {
                            Ok(Some(item)) => item,
                            Ok(None) => continue,
                            Err(missed) => {
                                if missed.refetch {
                                    drop(subscription);
                                    subscription = match self.open(self.subscribe()).await {
                                        Ok(request) => request,
                                        Err(refusal) => return items.last(refusal),
                                    };
                                }
                                SessionItem::Rejected {
                                    reason: missed.reason,
                                }
                            }
                        }
                    }
                    None => match self.open(self.subscribe()).await {
                        Ok(request) => {
                            subscription = request;
                            mirror.subscribed_again();
                            SessionItem::Reopening
                        }
                        Err(refusal) => return items.last(refusal),
                    },
                },
                Some(sending) = sends.recv(), if mirror.state.is_some() => {
                    let seq = mirror.numbers.take();
                    let sent = self.sent(seq, group, sending.body, &outbox).await;
                    group += 1;
                    let rejected = sent.as_ref().err().map(|refusal| SessionItem::Rejected {
                        reason: refusal.to_string(),
                    });
                    let _ = sending.answer.send(sent.map(|queued| wire::encode(&queued)));
                    match rejected {
                        Some(item) => item,
                        None => continue,
                    }
                }
            };
            if !items.send(Ok(wire::encode(&item))).await {
                outbox.close();
                return;
            }
        }
    }

    async fn taken(
        &self,
        mirror: &mut Mirror,
        leader: &mut Vec<u8>,
        group: u64,
        body: &[u8],
        at_micros: u64,
    ) -> Result<Option<SessionItem>, Missed> {
        let unread = |reason| Missed {
            reason,
            refetch: false,
        };
        let update = abi::decode::<Update>(body).map_err(|fault| unread(fault.sentence))?;
        let Some(update) = mirror.pieces.whole(group, update).map_err(unread)? else {
            return Ok(None);
        };
        if signer_of(&update) != *leader
            && let Ok(Some(named)) = self.leader().await
        {
            *leader = named;
        }
        mirror.take(&self.room, leader, group, update, at_micros)
    }

    async fn sent(
        &self,
        seq: u64,
        group: u64,
        body: Vec<u8>,
        outbox: &Arc<Outbox>,
    ) -> Result<Queued, wire::Error> {
        let seat = self.node.seat()?;
        let key = seat.seated_key().await.map_err(backend::unsigned)?;
        let scheme = seat.seated_scheme().map_err(backend::unsigned)?;
        let statement = input_statement(&self.room, seq, &body);
        let proof = (seat.seats())
            .seated_sign(&key, VIEW_SIGN.as_bytes(), &statement)
            .await
            .map_err(backend::unsigned)?;
        let sent = Sent {
            seq,
            body,
            scheme,
            key: key.clone(),
            proof,
        };
        let object = Object {
            group,
            object: 0,
            body: abi::encode(&sent),
            end: true,
        };
        match outbox.push(object) {
            Pushed::Queued { .. } | Pushed::Replaced => Ok(Queued { key, seq }),
            Pushed::Cut(_) | Pushed::Dropped | Pushed::Closed => Err(wire::Error::new(
                refusal::LIVE_NOT_PUBLISHED,
                "the session's input track took no more",
            )),
        }
    }
}
