//! `live.*`: a view's tracks through the connected node, off consensus, on
//! the one live session of the connection (`backend::live`):
//!
//! - `live.publish` `LivePublish` — a subscription that is the track: items
//!   `Publishing::Waiting` while the room's program has not granted it, then
//!   `Publishing::Subscribers(n)`; an object the node dropped is an `Err`
//!   item that does not end it; the node's refusal ends it. A view
//!   publishes a track once: a second `live.publish` of it is refused
//!   `duplicate_track`.
//! - `live.send` `LiveSend` — one object onto a track this view publishes.
//!   Answered only when the view publishes no such track
//!   (`live_not_published`) or it does not decode: a 60 Hz sender pays no
//!   reply per frame. An object over its mode's cap (`too_large`) is
//!   refused on the track's `live.publish` instead, as the node's own
//!   refusals of an object are. Objects wait in the publication's one
//!   queue (`backend::live::Outbox`) until the node took the publication
//!   and its path takes them; at the queue's capacity a stream group is
//!   abandoned whole (`Publishing::Cut`, once) and a datagram track drops
//!   its oldest.
//! - `live.subscribe` `LiveSubscribe` — items `LiveItem`: `Waiting` while
//!   the room's program has not granted it, then `Opened`, the group the
//!   node holds (with `latest`), then each object and each group's end. A
//!   datagram-mode track keeps only its newest unread object while the
//!   view is behind (drop-oldest, counted `live.dropped_behind`); a
//!   stream-mode one holds its group back over QUIC, and over the
//!   websocket cuts the group for the reader that is behind (`GroupEnd {
//!   complete: false }`), never an object.
//! - `live.tracks` `<room>` — items `Watching`: `Waiting` while the room's
//!   program has not granted watching it, then an `Announce` per track up
//!   now and per one that comes or goes.
//!
//! The host stamps every room `<chain>/<program>/<room>`: the session's chain
//! id and the view's own program, so a view names only its program's rooms.
//! A lost session (the node restarting, the path breaking) is opened again
//! and each request with it: a publication is published again, a
//! subscription subscribes again from the group the node holds and its view
//! hears a fresh `Opened`, a room's list says every track it had up went
//! down and announces again what is up. A connect inside the network does
//! the same on the new connection (`reconnected`): the list's tracks up
//! ride on its `LiveFollow`, so the downs are said before it opens again.
//! The wait before a dial is the client's alone (`backend::live::Client`
//! holds off on the node's `GoAway`, until the node is gone and answers
//! again): a request asks again at once and blocks in the dial.
//!
//! Tick wake: nothing new. An item a live task writes is an answer in
//! [`Replies`] like any other: `Replies::item` fires the seat's `changed`
//! watch and the seat turns at once (`seat/entity.rs`), one tick per draw,
//! so an object that arrives wakes its view at once.
use std::sync::Arc;

use super::super::roster::Reached;
use super::node::{Follow, Items, connected, spawn_subscription};
use super::*;
use crate::backend::live::{
    Ask, Data, Heard, Mode, Object, Outbox, Priority, Pushed, Session, Start, Track,
};
use tokio::sync::{mpsc, watch};
use wire::methods::{
    LiveAnnounce, LiveItem, LiveMode, LivePublish, LiveSend, LiveStart, LiveSubscribe, LiveTrack,
    Publishing, Watching,
};

#[derive(Default)]
pub(in crate::runtime) struct Tracks {
    publications: Vec<Publication>,
    pub(super) sessions: Vec<super::session::Controller>,
}

struct Publication {
    id: u64,
    track: LiveTrack,
    mode: LiveMode,
    outbox: Arc<Outbox>,
}

impl Drop for Publication {
    fn drop(&mut self) {
        self.outbox.close();
    }
}

pub(super) enum LiveFollow {
    Publish(LivePublish),
    Subscribe(LiveTrack),
    Tracks { room: String, up: Up },
}

type Up = Arc<Mutex<Vec<LiveAnnounce>>>;

fn downs(up: &Up) -> Vec<Answer> {
    std::mem::take(&mut *lock(up))
        .into_iter()
        .map(|gone| {
            Ok(methods::encode(&Watching::Announce(LiveAnnounce {
                up: false,
                ..gone
            })))
        })
        .collect()
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl Tracks {
    pub(in crate::runtime) fn cancel(&mut self, id: u64) {
        self.publications.retain(|publication| publication.id != id);
    }

    fn retire(&mut self) {
        self.publications
            .retain(|publication| !publication.outbox.is_closed());
    }

    fn publication(&self, track: &LiveTrack) -> Option<&Publication> {
        self.publications
            .iter()
            .find(|publication| publication.track == *track)
    }
}

pub(in crate::runtime) fn quit() -> impl Future<Output = ()> {
    close(&super::super::networks())
}

fn close(networks: &[Arc<crate::runtime::Network>]) -> impl Future<Output = ()> + use<> {
    let held: Vec<_> = networks
        .iter()
        .filter_map(|network| network.connection.lock().expect("views rpc").live.take())
        .collect();
    let closed = rt::task::spawn(async move {
        futures::future::join_all(held.iter().map(|session| session.quit())).await;
    });
    async move {
        let _ = closed.await;
    }
}

pub(super) fn stamp_room(chain: &str, program: &str, room: &str) -> Result<String, String> {
    let namespace = format!("{chain}/{program}/{room}");
    let room_holds = !room.is_empty() && room.chars().all(|c| plain(&c));
    if !room_holds || namespace.len() > live_wire::MAX_NAMESPACE {
        return Err(format!(
            "a room is 1 to {} bytes of plain text",
            live_wire::MAX_NAMESPACE
        ));
    }
    Ok(namespace)
}

fn stamp(chain: &str, program: &str, track: &LiveTrack) -> Result<Track, String> {
    track.check().map_err(str::to_owned)?;
    let namespace = stamp_room(chain, program, &track.room)?;
    Ok(Track {
        namespace,
        name: track.name.clone(),
    })
}

fn stamped_room(view: &mut View, id: u64, room: &str) -> Option<String> {
    match stamp_room(&view.connection.chain, view.program, room) {
        Ok(namespace) => Some(namespace),
        Err(why) => {
            view.refuse(id, refusal::MALFORMED_REQUEST, why);
            None
        }
    }
}

fn stamped(view: &mut View, id: u64, track: &LiveTrack) -> Option<Track> {
    match stamp(&view.connection.chain, view.program, track) {
        Ok(track) => Some(track),
        Err(why) => {
            view.refuse(id, refusal::MALFORMED_REQUEST, why);
            None
        }
    }
}

pub(super) fn ready(view: &mut View, id: u64) -> Option<Arc<dyn Session>> {
    connected(view, id)?;
    let session = view.connection.live.clone();
    if session.is_none() {
        view.refuse(id, refusal::NOT_CONNECTED, "not connected to a node");
    }
    session
}

fn mode_of(mode: LiveMode) -> Mode {
    match mode {
        LiveMode::Stream => Mode::Stream,
        LiveMode::Datagram => Mode::Datagram,
    }
}

fn live_mode(mode: Mode) -> LiveMode {
    match mode {
        Mode::Stream | Mode::Other(_) => LiveMode::Stream,
        Mode::Datagram => LiveMode::Datagram,
    }
}

pub(super) fn publish(view: &mut View, id: u64, payload: &[u8]) {
    let ask = match methods::decode::<LivePublish>(payload) {
        Ok(ask) => ask,
        Err(error) => return view.refuse(id, refusal::MALFORMED_REQUEST, error),
    };
    let Some(session) = ready(view, id) else {
        return;
    };
    open_publication(view, id, session, ask);
}

pub(super) const LEND_ENDED: &str = "the room's lend ended";

pub(super) type Lender = (String, watch::Receiver<()>);

type Stamped = (Track, Option<watch::Receiver<()>>);

#[cfg(all(feature = "call", not(feature = "browser")))]
fn lender_of(chain: &str, program: &str, track: &LiveTrack) -> Option<Result<Lender, String>> {
    super::voice_room::lender_of(chain, program, track)
}

#[cfg(not(all(feature = "call", not(feature = "browser"))))]
fn lender_of(_chain: &str, _program: &str, _track: &LiveTrack) -> Option<Result<Lender, String>> {
    None
}

fn stamped_publication(view: &mut View, id: u64, track: &LiveTrack) -> Option<Stamped> {
    let chain = &view.connection.chain;
    let stamped = match lender_of(chain, view.program, track) {
        Some(lent) => {
            lent.and_then(|(lender, gone)| Ok((stamp(chain, &lender, track)?, Some(gone))))
        }
        None => stamp(chain, view.program, track).map(|track| (track, None)),
    };
    match stamped {
        Ok(stamped) => Some(stamped),
        Err(why) => {
            view.refuse(id, refusal::MALFORMED_REQUEST, why);
            None
        }
    }
}

fn open_publication(view: &mut View, id: u64, session: Arc<dyn Session>, ask: LivePublish) {
    let Some((track, lend)) = stamped_publication(view, id, &ask.track) else {
        return;
    };
    view.tracks.retire();
    if view.tracks.publication(&ask.track).is_some() {
        return view.refuse(
            id,
            refusal::DUPLICATE_TRACK,
            "this view publishes this track already",
        );
    }
    let objects = Outbox::new(mode_of(ask.mode));
    view.tracks.publications.push(Publication {
        id,
        track: ask.track.clone(),
        mode: ask.mode,
        outbox: objects.clone(),
    });
    let open = Ask::Publish {
        track,
        mode: mode_of(ask.mode),
        priority: ask.priority,
        objects: objects.clone(),
    };
    let key = view.perf_key();
    spawn_subscription(
        view,
        id,
        Follow::Live(LiveFollow::Publish(ask)),
        move |items| async move {
            publishing(session, open, items, key, lend).await;
            objects.close();
        },
    );
}

async fn lent_until_gone(lend: &mut Option<watch::Receiver<()>>) {
    match lend {
        Some(gone) => while gone.changed().await.is_ok() {},
        None => std::future::pending().await,
    }
}

async fn publishing(
    session: Arc<dyn Session>,
    open: Ask,
    mut items: Items,
    key: crate::perf::Key,
    mut lend: Option<watch::Receiver<()>>,
) {
    let lend_ended = || wire::Error::new(refusal::NOT_GRANTED, LEND_ENDED);
    loop {
        let opened = tokio::select! {
            biased;
            () = lent_until_gone(&mut lend) => return items.last(lend_ended()),
            opened = session.open(open.clone()) => opened,
        };
        let mut request = match opened {
            Ok(request) => request,
            Err(refusal) => return items.last(refusal),
        };
        loop {
            let heard = tokio::select! {
                biased;
                () = lent_until_gone(&mut lend) => return items.last(lend_ended()),
                heard = request.heard.recv() => heard,
            };
            let Some(heard) = heard else {
                break;
            };
            let item = match heard {
                Heard::Published => {
                    crate::perf::count(key, "live.tracks", 1);
                    continue;
                }
                Heard::Subscribers(count) => Ok(methods::encode(&Publishing::Subscribers(count))),
                Heard::Dropped(code) => Err(wire::Error::new(
                    code.as_str(),
                    "the node dropped an object of this track",
                )),
                Heard::Waiting => Ok(methods::encode(&Publishing::Waiting)),
                Heard::Closed(refusal) => return items.last(refusal),
                Heard::Subscribed { .. } | Heard::Announce { .. } => continue,
            };
            if !items.send(item).await {
                return;
            }
        }
    }
}

pub(super) fn send(view: &mut View, id: u64, payload: &[u8]) {
    let send = match methods::decode::<LiveSend>(payload) {
        Ok(send) => send,
        Err(error) => return view.refuse(id, refusal::MALFORMED_REQUEST, error),
    };
    let Some(publication) = view.tracks.publication(&send.track) else {
        return view.refuse(
            id,
            refusal::LIVE_NOT_PUBLISHED,
            "this view publishes no such track",
        );
    };
    let cap = match publication.mode {
        LiveMode::Stream => live_wire::MAX_STREAM_OBJECT,
        LiveMode::Datagram => live_wire::MAX_DATAGRAM_OBJECT,
    };
    let publication_id = publication.id;
    if send.body.len() > cap {
        let refused = wire::Error::new(
            refusal::TOO_LARGE,
            format!("an object of this track is at most {cap} bytes"),
        );
        view.replies.item(publication_id, Err(refused), false);
        return;
    }
    let object = Object {
        group: send.group,
        object: send.object,
        body: send.body,
        end: send.end,
    };
    match publication.outbox.push(object) {
        Pushed::Queued { .. } | Pushed::Replaced => {
            crate::perf::count(view.perf_key(), "live.objects_out", 1)
        }
        Pushed::Cut(group) => {
            let cut = methods::encode(&Publishing::Cut { group });
            view.replies.item(publication_id, Ok(cut), false);
        }
        Pushed::Dropped => {}
        Pushed::Closed => {
            view.tracks.cancel(publication_id);
            view.refuse(
                id,
                refusal::LIVE_NOT_PUBLISHED,
                "this view's publication of the track ended",
            );
        }
    }
}

pub(super) fn subscribe(view: &mut View, id: u64, payload: &[u8]) {
    let ask = match methods::decode::<LiveSubscribe>(payload) {
        Ok(ask) => ask,
        Err(error) => return view.refuse(id, refusal::MALFORMED_REQUEST, error),
    };
    let Some(session) = ready(view, id) else {
        return;
    };
    let from = match ask.from {
        LiveStart::Latest => Start::Latest,
        LiveStart::Next => Start::Next,
    };
    open_subscription(view, id, session, ask.track, from);
}

fn open_subscription(
    view: &mut View,
    id: u64,
    session: Arc<dyn Session>,
    track: LiveTrack,
    from: Start,
) {
    let Some(stamped) = stamped(view, id, &track) else {
        return;
    };
    let key = view.perf_key();
    spawn_subscription(
        view,
        id,
        Follow::Live(LiveFollow::Subscribe(track)),
        move |items| subscribing(session, stamped, from, items, key),
    );
}

async fn subscribing(
    session: Arc<dyn Session>,
    track: Track,
    mut from: Start,
    mut items: Items,
    key: crate::perf::Key,
) {
    loop {
        let open = Ask::Subscribe {
            track: track.clone(),
            from,
        };
        let mut request = match session.open(open).await {
            Ok(request) => request,
            Err(refusal) => return items.last(refusal),
        };
        loop {
            let item = tokio::select! {
                biased;
                heard = request.heard.recv() => match heard {
                    Some(Heard::Subscribed { by, mode, latest }) => {
                        LiveItem::Opened { by, mode: live_mode(mode), latest }
                    }
                    Some(Heard::Waiting) => LiveItem::Waiting,
                    Some(Heard::Closed(refusal)) => return items.last(refusal),
                    Some(
                        Heard::Published
                        | Heard::Subscribers(_)
                        | Heard::Announce { .. }
                        | Heard::Dropped(_),
                    ) => continue,
                    None => break,
                },
                Some(data) = request.data.recv() => live_item(data),
                data = request.latest.take() => {
                    let dropped = request.latest.dropped();
                    if dropped > 0 {
                        crate::perf::count(key, "live.dropped_behind", dropped);
                    }
                    live_item(data)
                }
            };
            if matches!(item, LiveItem::Object { .. }) {
                crate::perf::count(key, "live.objects_in", 1);
            }
            if !items.send(Ok(methods::encode(&item))).await {
                return;
            }
        }
        from = Start::Latest;
    }
}

fn live_item(data: Data) -> LiveItem {
    match data {
        Data::Object {
            group,
            object,
            body,
        } => LiveItem::Object {
            group,
            object,
            body,
        },
        Data::GroupEnd { group, complete } => LiveItem::GroupEnd { group, complete },
    }
}

pub(super) fn tracks(view: &mut View, id: u64, payload: &[u8]) {
    let room = match methods::decode::<String>(payload) {
        Ok(room) => room,
        Err(error) => return view.refuse(id, refusal::MALFORMED_REQUEST, error),
    };
    let Some(session) = ready(view, id) else {
        return;
    };
    open_watch(view, id, session, room, Up::default());
}

fn open_watch(view: &mut View, id: u64, session: Arc<dyn Session>, room: String, up: Up) {
    let Some(namespace) = stamped_room(view, id, &room) else {
        return;
    };
    let kept = up.clone();
    spawn_subscription(
        view,
        id,
        Follow::Live(LiveFollow::Tracks { room, up }),
        move |items| watching(session, namespace, kept, items),
    );
}

async fn watching(session: Arc<dyn Session>, namespace: String, up: Up, mut items: Items) {
    loop {
        let open = Ask::Watch {
            namespace: namespace.clone(),
        };
        let mut heard = match session.open(open).await {
            Ok(request) => request,
            Err(refusal) => return items.last(refusal),
        };
        while let Some(heard) = heard.heard.recv().await {
            let announce = match heard {
                Heard::Announce {
                    track,
                    by,
                    mode,
                    up,
                } => LiveAnnounce {
                    name: track.name,
                    by,
                    mode: live_mode(mode),
                    up,
                },
                Heard::Waiting => {
                    if !items.send(Ok(methods::encode(&Watching::Waiting))).await {
                        return;
                    }
                    continue;
                }
                Heard::Closed(refusal) => return items.last(refusal),
                Heard::Published
                | Heard::Subscribers(_)
                | Heard::Subscribed { .. }
                | Heard::Dropped(_) => continue,
            };
            {
                let mut up = lock(&up);
                up.retain(|held| held.name != announce.name);
                if announce.up {
                    up.push(announce.clone());
                }
            }
            if !items
                .send(Ok(methods::encode(&Watching::Announce(announce))))
                .await
            {
                return;
            }
        }
        for down in downs(&up) {
            if !items.send(down).await {
                return;
            }
        }
    }
}

pub(super) fn reopen(view: &mut View, id: u64, follows: LiveFollow) {
    let Some(session) = view.connection.live.clone() else {
        return view.refuse(id, refusal::NOT_CONNECTED, "not connected to a node");
    };
    match follows {
        LiveFollow::Publish(ask) => {
            view.tracks.cancel(id);
            open_publication(view, id, session, ask);
        }
        LiveFollow::Subscribe(track) => open_subscription(view, id, session, track, Start::Latest),
        LiveFollow::Tracks { room, up } => {
            for down in downs(&up) {
                view.replies.item(id, down, false);
            }
            open_watch(view, id, session, room, up);
        }
    }
}

const CONSUMED_BACKLOG: usize = 64;

/// The live session a piece the host runs for a view reaches
/// (`render/call.rs`: a publishing camera or microphone piece, a remote
/// piece), stamped `<chain>/<program>/<room>` and granted by the room's
/// program exactly as the view's own `live.*` requests are, on its seat's
/// network's connection as it is now: a reconnect moves the connection, and each
/// track opens again on the new session as a view's request does
/// (`reopen`). Nothing of it reaches [`Replies`]: a piece hears its
/// track through its own channel and reads its objects on its own
/// thread.
#[derive(Clone)]
pub struct HostLive {
    program: &'static str,
    on: super::super::roster::On,
    fixed: Option<(Arc<dyn Session>, String, watch::Receiver<Reached>)>,
}

/// What a host-run track hears: the piece's `MediaState.track`
/// ([`TrackState`]); `Ended` is the node's refusal or the ending, and the
/// track opens again by itself, once what ended it may read otherwise ([`again`]).
pub type TrackHeard = wire::TrackState;

/// A track the host publishes for a piece: objects go in, what the node
/// says of it comes out, until dropped.
pub struct HostPublication {
    outbox: Arc<Outbox>,
    heard: mpsc::UnboundedReceiver<TrackHeard>,
    task: rt::task::Task,
}

impl HostPublication {
    #[cfg_attr(not(feature = "call"), allow(dead_code))]
    pub(crate) fn push(&self, object: Object) -> Pushed {
        self.outbox.push(object)
    }

    /// Where the track's objects go, for an encoder that hands them in itself.
    #[cfg_attr(not(feature = "call"), allow(dead_code))]
    pub(crate) fn objects(&self) -> Arc<Outbox> {
        self.outbox.clone()
    }

    /// The next thing heard of the track, if any came.
    pub fn heard(&mut self) -> Option<TrackHeard> {
        self.heard.try_recv().ok()
    }

    #[cfg_attr(any(not(feature = "call"), feature = "browser"), allow(dead_code))]
    pub(crate) async fn next_heard(&mut self) -> Option<TrackHeard> {
        self.heard.recv().await
    }
}

impl Drop for HostPublication {
    fn drop(&mut self) {
        self.task.abort();
        self.outbox.close();
    }
}

/// A track the host plays for a piece: its objects and what the node says
/// of it, in one stream, until dropped.
#[cfg_attr(not(feature = "call"), allow(dead_code))]
pub struct HostSubscription {
    items: mpsc::Receiver<Subscribed>,
    task: rt::task::Task,
    rejoin: mpsc::UnboundedSender<()>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Subscribed {
    Heard(TrackHeard),
    Data(Data),
}

impl HostSubscription {
    #[cfg_attr(not(feature = "call"), allow(dead_code))]
    pub(crate) async fn recv(&mut self) -> Option<Subscribed> {
        self.items.recv().await
    }

    #[cfg_attr(any(not(feature = "call"), feature = "browser"), allow(dead_code))]
    pub(crate) fn rejoin(&self) {
        let _ = self.rejoin.send(());
    }

    /// What ends the subscription from another thread than the one that
    /// reads it: aborted, the reader's `recv` answers `None`.
    pub fn stopper(&self) -> rt::task::Stopper {
        self.task.stopper()
    }
}

impl Drop for HostSubscription {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl HostLive {
    /// The tracks of `program`'s pieces, on `network`'s connection.
    pub fn new(program: &'static str, network: &Arc<crate::runtime::Network>) -> Self {
        Self {
            program,
            on: super::super::roster::On::of(network),
            fixed: None,
        }
    }

    #[cfg(test)]
    fn on(
        session: Arc<dyn Session>,
        chain: &str,
        program: &'static str,
        reached: watch::Receiver<Reached>,
    ) -> Self {
        Self {
            program,
            on: super::super::roster::On::none(),
            fixed: Some((session, chain.to_owned(), reached)),
        }
    }

    fn current(&self) -> Option<(Arc<dyn Session>, String)> {
        if let Some((session, chain, _)) = &self.fixed {
            return Some((session.clone(), chain.clone()));
        }
        let network = self.on.get()?;
        let connection = network.connection.lock().expect("views rpc");
        let session = connection.live.clone()?;
        Some((session, connection.chain.clone()))
    }

    /// What the network reaches as it moves; none once the network is gone.
    fn reached(&self) -> Option<watch::Receiver<Reached>> {
        match &self.fixed {
            Some((_, _, reached)) => Some(reached.clone()),
            None => Some(self.on.get()?.reached.subscribe()),
        }
    }

    /// Publishes `track` in `mode` at `priority` for as long as the
    /// publication is held.
    pub fn publish(&self, track: &LiveTrack, mode: Mode, priority: Priority) -> HostPublication {
        let outbox = Outbox::new(mode);
        let (tell, heard) = mpsc::unbounded_channel();
        let live = self.clone();
        let track = track.clone();
        let objects = outbox.clone();
        let task = rt::task::spawn(async move {
            live.publishing(track, mode, priority, objects, tell).await;
        });
        HostPublication {
            outbox,
            heard,
            task,
        }
    }

    async fn publishing(
        self,
        track: LiveTrack,
        mode: Mode,
        priority: Priority,
        objects: Arc<Outbox>,
        tell: mpsc::UnboundedSender<TrackHeard>,
    ) {
        let ended = |code: &str| TrackHeard::Ended {
            code: code.to_owned(),
        };
        let Some(mut reached) = self.reached() else {
            return drop(tell.send(ended(refusal::NOT_CONNECTED)));
        };
        loop {
            let at = *reached.borrow_and_update();
            let Some((session, chain)) = self.current() else {
                let _ = tell.send(ended(refusal::NOT_CONNECTED));
                match reconnected(&mut reached, at).await {
                    true => continue,
                    false => return,
                }
            };
            let stamped = match stamp(&chain, self.program, &track) {
                Ok(stamped) => stamped,
                Err(_) => return drop(tell.send(ended(refusal::MALFORMED_REQUEST))),
            };
            let open = Ask::Publish {
                track: stamped,
                mode,
                priority,
                objects: objects.clone(),
            };
            let mut released = session.released();
            let refusal = match session.open(open).await {
                Ok(mut request) => loop {
                    let item = match request.heard.recv().await {
                        None => break session_went(),
                        Some(Heard::Closed(refusal)) => break refusal,
                        Some(Heard::Published) => TrackHeard::Up { subscribers: 0 },
                        Some(Heard::Subscribers(count)) => TrackHeard::Up { subscribers: count },
                        Some(Heard::Waiting) => TrackHeard::Waiting,
                        Some(
                            Heard::Dropped(_) | Heard::Subscribed { .. } | Heard::Announce { .. },
                        ) => continue,
                    };
                    if tell.send(item).is_err() {
                        return;
                    }
                },
                Err(refusal) if refusal.code == refusal::DUPLICATE_TRACK => {
                    match freed(&mut released, &mut reached, at).await {
                        true => continue,
                        false => return,
                    }
                }
                Err(refusal) => refusal,
            };
            if tell.send(ended(&refusal.code)).is_err() {
                return;
            }
            if !again(&mut reached, at, &refusal.code).await {
                return;
            }
        }
    }

    /// Subscribes to `track` `from` the group the node holds or the next
    /// one, for as long as the subscription is held: ended by the node
    /// (the publisher gone, the track unknown), it waits for the node to
    /// announce the track again and subscribes once more, from where it
    /// first asked.
    pub fn subscribe(&self, track: &LiveTrack, from: Start) -> HostSubscription {
        let (give, items) = mpsc::channel(CONSUMED_BACKLOG);
        let (rejoin, rejoined) = mpsc::unbounded_channel();
        let live = self.clone();
        let track = track.clone();
        let task = rt::task::spawn(async move {
            live.subscribing(track, from, give, rejoined).await;
        });
        HostSubscription {
            items,
            task,
            rejoin,
        }
    }

    async fn subscribing(
        self,
        track: LiveTrack,
        from: Start,
        give: mpsc::Sender<Subscribed>,
        mut rejoined: mpsc::UnboundedReceiver<()>,
    ) {
        let ended = |code: &str| {
            Subscribed::Heard(TrackHeard::Ended {
                code: code.to_owned(),
            })
        };
        let tell = |heard: TrackHeard| Subscribed::Heard(heard);
        let Some(mut reached) = self.reached() else {
            return drop(give.send(ended(refusal::NOT_CONNECTED)).await);
        };
        loop {
            let at = *reached.borrow_and_update();
            let Some((session, chain)) = self.current() else {
                if give.send(ended(refusal::NOT_CONNECTED)).await.is_err() {
                    return;
                }
                match reconnected(&mut reached, at).await {
                    true => continue,
                    false => return,
                }
            };
            let stamped = match stamp(&chain, self.program, &track) {
                Ok(stamped) => stamped,
                Err(_) => return drop(give.send(ended(refusal::MALFORMED_REQUEST)).await),
            };
            let open = Ask::Subscribe {
                track: stamped.clone(),
                from,
            };
            let refused = match session.open(open).await {
                Ok(mut request) => {
                    request.latest.queue(CONSUMED_BACKLOG);
                    while rejoined.try_recv().is_ok() {}
                    loop {
                        let item = tokio::select! {
                            biased;
                            Some(()) = rejoined.recv() => break None,
                            heard = request.heard.recv() => match heard {
                                Some(Heard::Subscribed { .. }) => tell(TrackHeard::Up { subscribers: 0 }),
                                Some(Heard::Waiting) => tell(TrackHeard::Waiting),
                                Some(Heard::Closed(refusal)) => break Some(refusal),
                                Some(_) => continue,
                                None => break Some(session_went()),
                            },
                            Some(data) = request.data.recv() => Subscribed::Data(data),
                            data = request.latest.take() => Subscribed::Data(data),
                        };
                        if give.send(item).await.is_err() {
                            return;
                        }
                    }
                }
                Err(refusal) => Some(refusal),
            };
            let Some(refusal) = refused else {
                continue;
            };
            if give.send(ended(&refusal.code)).await.is_err() {
                return;
            }
            let up_again = match refusal.code.as_str() {
                refusal::PUBLISHER_GONE | refusal::TRACK_ENDED | refusal::UNKNOWN_TRACK => {
                    announced(&session, &stamped).await
                }
                _ => false,
            };
            let goes_on = up_again || again(&mut reached, at, &refusal.code).await;
            if !goes_on {
                return;
            }
        }
    }
}

#[cfg_attr(any(not(feature = "call"), feature = "browser"), allow(dead_code))]
pub(crate) struct HostTracks {
    told: mpsc::UnboundedReceiver<LiveAnnounce>,
    task: rt::task::Task,
}

#[cfg_attr(any(not(feature = "call"), feature = "browser"), allow(dead_code))]
impl HostTracks {
    pub(crate) async fn recv(&mut self) -> Option<LiveAnnounce> {
        self.told.recv().await
    }
}

impl Drop for HostTracks {
    fn drop(&mut self) {
        self.task.abort();
    }
}

#[cfg_attr(any(not(feature = "call"), feature = "browser"), allow(dead_code))]
impl HostLive {
    pub(super) fn of(program: &'static str, on: &super::super::roster::On) -> Self {
        Self {
            program,
            on: on.clone(),
            fixed: None,
        }
    }

    pub(crate) fn tracks(&self, room: &str) -> HostTracks {
        let (tell, told) = mpsc::unbounded_channel();
        let live = self.clone();
        let room = room.to_owned();
        let task = rt::task::spawn(async move {
            live.watching(room, tell).await;
        });
        HostTracks { told, task }
    }

    async fn watching(self, room: String, tell: mpsc::UnboundedSender<LiveAnnounce>) {
        let mut up: Vec<LiveAnnounce> = Vec::new();
        let Some(mut reached) = self.reached() else {
            return;
        };
        loop {
            let at = *reached.borrow_and_update();
            let mut ended = None;
            if let Some((session, chain)) = self.current() {
                let Ok(namespace) = stamp_room(&chain, self.program, &room) else {
                    return;
                };
                ended = Some(match session.open(Ask::Watch { namespace }).await {
                    Err(refusal) => refusal,
                    Ok(mut request) => loop {
                        let announce = match request.heard.recv().await {
                            None => break session_went(),
                            Some(Heard::Closed(refusal)) => break refusal,
                            Some(Heard::Announce {
                                track,
                                by,
                                mode,
                                up,
                            }) => LiveAnnounce {
                                name: track.name,
                                by,
                                mode: live_mode(mode),
                                up,
                            },
                            Some(_) => continue,
                        };
                        up.retain(|held| held.name != announce.name);
                        if announce.up {
                            up.push(announce.clone());
                        }
                        if tell.send(announce).is_err() {
                            return;
                        }
                    },
                });
            }
            for mut down in up.drain(..) {
                down.up = false;
                if tell.send(down).is_err() {
                    return;
                }
            }
            let goes_on = match ended {
                Some(refusal) => again(&mut reached, at, &refusal.code).await,
                None => reconnected(&mut reached, at).await,
            };
            if !goes_on {
                return;
            }
        }
    }
}

fn session_went() -> wire::Error {
    wire::Error::new(refusal::NOT_CONNECTED, "the session went")
}

/// Resolves once a request that ended with `code`, asked when the network was `at`, may be
/// answered otherwise; `false` where it never will be. A session that went is dialed again at
/// once; a node of another wire waits for another connection; a grant, a track another account
/// holds and a node that did not answer read otherwise from a new block on.
async fn again(reached: &mut watch::Receiver<Reached>, at: Reached, code: &str) -> bool {
    match code {
        refusal::NOT_CONNECTED => true,
        refusal::MALFORMED_REQUEST | refusal::TOO_LARGE => false,
        refusal::NODE_FAILED => reconnected(reached, at).await,
        _ => reached.changed().await.is_ok(),
    }
}

/// Resolves once a track this app holds elsewhere may be asked for again: one ended here, or the
/// network is on another connection than `at`'s; `false` once it is gone.
async fn freed(
    released: &mut watch::Receiver<()>,
    reached: &mut watch::Receiver<Reached>,
    at: Reached,
) -> bool {
    tokio::select! {
        Ok(()) = released.changed() => true,
        there = reconnected(reached, at) => there,
    }
}

/// Resolves once the network is on another connection than `at`'s; `false` once it is gone.
async fn reconnected(reached: &mut watch::Receiver<Reached>, at: Reached) -> bool {
    reached.wait_for(|now| now.rev != at.rev).await.is_ok()
}

/// Resolves once the node says `track` is up, `false` where its room's list ended first.
async fn announced(session: &Arc<dyn Session>, track: &Track) -> bool {
    let open = Ask::Watch {
        namespace: track.namespace.clone(),
    };
    let Ok(mut request) = session.open(open).await else {
        return false;
    };
    while let Some(heard) = request.heard.recv().await {
        match heard {
            Heard::Announce {
                track: announced,
                up: true,
                ..
            } if announced.name == track.name => return true,
            Heard::Closed(_) => return false,
            _ => {}
        }
    }
    false
}

#[cfg(test)]
mod tests;
