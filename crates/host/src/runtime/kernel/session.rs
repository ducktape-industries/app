//! `session.*`: a room's session (`abi::session`) for a view. The host mirrors the state track from
//! the named leader's signed keyframes and ticks, asks for a keyframe again once the mirror is lost,
//! and sends each input on the view's input track, signed by the seated key under a kept seq.
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use abi::session::{
    Event, Input, PRECONF_NAMESPACE, STATE_TRACK, Sent, Session as Room, Signed, Update, Write,
    input_statement, input_track, state_root,
};
use abi::view_sign::VIEW_SIGN;
use sessions_contract::{Query, Reply};
use sha2::{Digest as _, Sha256};
use tokio::sync::{mpsc, oneshot};
use wire::methods::{
    Queued, SessionEntry, SessionEvent, SessionInput, SessionItem, SessionSend, SessionWrite,
};

use super::live::{ready, stamp_room};
use super::node::{Follow, Items, Node, connected, spawn_reply, spawn_subscription};
use super::*;
use crate::backend::live::{Ask, Data, Heard, Mode, Object, Outbox, Pushed, Session, Start, Track};
use crate::disk;

#[cfg(test)]
mod tests;

pub(in crate::runtime) struct Controller {
    room: String,
    sends: mpsc::UnboundedSender<Sending>,
    activated: bool,
}

struct Sending {
    body: Vec<u8>,
    answer: oneshot::Sender<Answer>,
}

fn no_session(room: &str) -> wire::Error {
    wire::Error::new(
        refusal::NO_SESSION,
        format!("the sessions role holds no session for room {room}"),
    )
}

pub(super) fn watch(view: &mut View, id: u64, payload: &[u8], props: &Option<Vec<u8>>) {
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
    let session = props
        .as_deref()
        .and_then(|props| wire::decode::<methods::Session>(props).ok());
    let Some((account, signer)) =
        session.and_then(|session| Some((session.account?, session.signer)))
    else {
        return view.refuse(
            id,
            refusal::SESSION_LOCKED,
            "a session needs the seated key's account",
        );
    };
    let chain = view.connection.chain.clone();
    let seqs = super::super::store::session_seqs(view, &signer, account);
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
    let Some(live) = ready(view, id) else {
        return;
    };
    let Some(node) = connected(view, id) else {
        return;
    };
    let (sends, sent) = mpsc::unbounded_channel();
    view.tracks.sessions.push(Controller {
        room: room.clone(),
        sends,
        activated: false,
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
        seqs,
    };
    spawn_subscription(view, id, Follow::Host, move |items| {
        watching.run(sent, items)
    });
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
    seqs: (PathBuf, Vec<PathBuf>),
}

type StateKeys = BTreeMap<Vec<u8>, Vec<u8>>;

#[derive(Default)]
struct Mirror {
    open: Option<(u64, StateKeys)>,
    open_signed_by: Vec<u8>,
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

impl Mirror {
    fn missed(&mut self, reason: &str, from: &(u64, Vec<u8>)) -> Missed {
        let refetch = self.open.is_none() && !self.awaiting;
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
        let signer = match &update {
            Update::Keyframe(signed) => signed.key.clone(),
            Update::Preconf(signed) => signed.key.clone(),
        };
        let from = (group, signer);
        if self.lost.as_ref() == Some(&from) {
            return Ok(None);
        }
        self.lost = None;
        match update {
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
                let same_leader = self.open_signed_by == from.1;
                let same_state = self.open.as_ref().is_some_and(|(tick, held)| {
                    keyframe.tick >= *tick && rooted(held) == keyframe.root
                });
                let continues_the_told_state = same_leader && same_state;
                self.open_signed_by = from.1;
                if continues_the_told_state {
                    self.open = Some((keyframe.tick, state));
                    return Ok(None);
                }
                let entries = state
                    .iter()
                    .map(|(key, value)| SessionEntry {
                        key: key.clone(),
                        value: value.clone(),
                    })
                    .collect();
                self.open = Some((keyframe.tick, state));
                Ok(Some(SessionItem::Reset {
                    tick: keyframe.tick,
                    state: entries,
                    at_micros,
                }))
            }
            Update::Preconf(signed) => {
                if !signed_by(&signed, leader) {
                    return Err(self.missed("a tick not signed by the session's leader", &from));
                }
                let preconf = signed.body;
                let Some((tick, state)) = &self.open else {
                    return Err(self.missed("a tick before its keyframe", &from));
                };
                if preconf.session != *room || preconf.tick < *tick {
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
                    self.open = None;
                    return Err(self.missed("a tick whose writes do not leave its root", &from));
                }
                self.open_signed_by = from.1;
                self.open = Some((preconf.tick, after));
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

impl Watching {
    async fn leader(&self) -> Result<Option<Vec<u8>>, wire::Error> {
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
            abi::encode(&Query::Session(self.room.clone())),
        )
        .await?;
        match abi::decode::<Reply>(&answer) {
            Ok(Reply::Session(Some(row))) => Ok(Some(row.leader.unwrap_or_default())),
            Ok(Reply::Session(None)) => Ok(None),
            _ => Err(host_fault(
                "the sessions role answered a session with something else",
            )),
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
        let mut mirror = Mirror::default();
        let mut opened = false;
        let mut next = None;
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
                heard = subscription.heard.recv() => match heard {
                    Some(Heard::Subscribed { .. }) => {
                        let again =
                            std::mem::replace(&mut opened, true) && mirror.open.take().is_some();
                        match again {
                            true => SessionItem::Reopening,
                            false => continue,
                        }
                    }
                    Some(Heard::Closed(refusal)) => return items.last(refusal),
                    Some(_) => continue,
                    None => match self.open(self.subscribe()).await {
                        Ok(request) => {
                            subscription = request;
                            mirror = Mirror::default();
                            SessionItem::Reopening
                        }
                        Err(refusal) => return items.last(refusal),
                    },
                },
                Some(data) = subscription.data.recv() => {
                    let Data::Object { group, body, .. } = data else {
                        continue;
                    };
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
                Some(sending) = sends.recv() => {
                    let sent = self.sent(&mut next, sending.body, &outbox).await;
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
        let update = abi::decode::<Update>(body).map_err(|fault| Missed {
            reason: fault.sentence,
            refetch: false,
        })?;
        let signer = match &update {
            Update::Keyframe(signed) => signed.key.clone(),
            Update::Preconf(signed) => signed.key.clone(),
        };
        if signer != *leader
            && let Ok(Some(named)) = self.leader().await
        {
            *leader = named;
        }
        mirror.take(&self.room, leader, group, update, at_micros)
    }

    async fn sent(
        &self,
        next: &mut Option<u64>,
        body: Vec<u8>,
        outbox: &Arc<Outbox>,
    ) -> Result<Queued, wire::Error> {
        let seq = match *next {
            Some(seq) => seq,
            None => kept(self.seqs.clone(), self.room.room.clone(), None).await?,
        };
        kept(self.seqs.clone(), self.room.room.clone(), Some(seq + 1)).await?;
        *next = Some(seq + 1);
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
            group: seq,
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

async fn kept(
    (path, carried): (PathBuf, Vec<PathBuf>),
    room: String,
    store: Option<u64>,
) -> Result<u64, wire::Error> {
    let (tell, told) = oneshot::channel();
    let name = path.to_string_lossy().into_owned();
    in_turn(&name, move || async move {
        let answered = match store {
            None => stored(&path, &carried, &room).await,
            Some(next) => store_seq(&path, &carried, room, next).await,
        };
        let _ = tell.send(answered);
    });
    told.await
        .map_err(|_| host_fault("the session's seq job died"))?
        .map_err(host_fault)
}

async fn stored(path: &Path, carried: &[PathBuf], room: &str) -> std::io::Result<u64> {
    let seqs = match disk::latest(path).await? {
        Some(bytes) => decoded(&bytes)?,
        None => highest(carried).await,
    };
    Ok(seqs.get(room).copied().unwrap_or(0))
}

async fn store_seq(
    path: &Path,
    carried: &[PathBuf],
    room: String,
    next: u64,
) -> std::io::Result<u64> {
    let first = highest(carried).await;
    let landing = disk::change_private(path, move |kept| {
        let mut seqs = kept.map_or_else(|| Ok(first.clone()), decoded)?;
        let seq = seqs.entry(room.clone()).or_insert(next);
        *seq = (*seq).max(next);
        Ok(Some(abi::encode(&seqs)))
    });
    landing.await.map(|_| next)
}

fn decoded(bytes: &[u8]) -> std::io::Result<BTreeMap<String, u64>> {
    abi::decode(bytes).map_err(|fault| std::io::Error::other(fault.sentence))
}

async fn highest(carried: &[PathBuf]) -> BTreeMap<String, u64> {
    let mut seqs = BTreeMap::new();
    for path in carried {
        let kept = disk::latest(path).await.ok().flatten();
        let kept = kept.and_then(|bytes| decoded(&bytes).ok());
        for (room, seq) in kept.into_iter().flatten() {
            let held = seqs.entry(room).or_insert(seq);
            *held = (*held).max(seq);
        }
    }
    seqs
}
