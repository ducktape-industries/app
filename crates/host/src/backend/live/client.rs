//! The live client: one session with the connected node's relay, QUIC on its UDP port or the
//! `/v1/live` websocket (in a browser, which has no UDP, the websocket alone), over core's
//! `live-wire`, that every view's tracks and subscriptions ride, off consensus.

use super::*;
#[cfg(not(feature = "browser"))]
use futures::SinkExt as _;
use futures::StreamExt as _;
use live_wire::{
    Alias, Control, DatagramHeader, End, Ending, GroupHeader, Heard as Said, Hello, Proof,
    RequestId, WsFrame,
};
#[cfg(not(feature = "browser"))]
use live_wire::{IDLE, KEEP_ALIVE};
use std::collections::{HashMap, HashSet};
#[cfg(not(feature = "browser"))]
use std::net::SocketAddr;
use std::sync::Weak;
#[cfg(not(feature = "browser"))]
use std::sync::atomic::AtomicBool;
use std::time::Duration;
use tokio::sync::{oneshot, watch};
#[cfg(not(feature = "browser"))]
use tokio::task::JoinHandle;
#[cfg(not(feature = "browser"))]
use tokio_tungstenite::tungstenite::Message;

/// How long a QUIC dial waits for the node's answer before it gives the
/// UDP path up as silent, and how long a welcomed websocket waits for an
/// answered QUIC's handshake; the websocket runs beside it all along.
#[cfg(not(feature = "browser"))]
const QUIC_ANSWER: Duration = Duration::from_secs(2);

/// How long a quitting app waits for its session's close to leave, so the
/// node hears the quit at once and not at [`IDLE`]: well inside gpui's
/// 200 ms for every quit hook.
const QUIT_FLUSH: Duration = Duration::from_millis(100);

/// The server name of a QUIC dial: the wire's one name, which the pinned
/// verifier does not read.
#[cfg(not(feature = "browser"))]
const SERVER_NAME: &str = match std::str::from_utf8(live_wire::ALPN) {
    Ok(name) => name,
    Err(_) => panic!("the live ALPN is text"),
};

/// An ed25519 key's DER `SubjectPublicKeyInfo`, up to the key itself.
#[cfg(not(feature = "browser"))]
const ED25519_SPKI: [u8; 12] = [
    0x30, 0x2a, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x03, 0x21, 0x00,
];

/// The live client of one connection: at most one session at a time,
/// dialed when a request needs one.
#[derive(Clone)]
pub(crate) struct Client(Arc<Inner>);

struct Inner {
    dialed: Dialed,
    seat: NetworkSeat,
    carried_to: Option<[u8; 32]>,
    conn: tokio::sync::Mutex<Option<Arc<Conn>>>,
    /// The process that said `GoAway`, kept until the node answers again: a
    /// request that gives up while it waits leaves the wait to the next. A
    /// refused dial is the request's answer, and a session lost any other
    /// way is dialed again at once by the next request.
    leaving: Mutex<Option<Process>>,
    released: watch::Sender<()>,
}

impl Inner {
    /// A carried session's word may be the other network's node's, whose
    /// process this one cannot see go.
    fn followed(&self, rpc: &RpcClient) -> Option<Process> {
        match self.carried_to {
            Some(_) => None,
            None => Some(Process::follow(rpc)),
        }
    }
}

/// The node's process, followed by its heads heard from before a session's
/// hello, so they end with the process that reads the hello or before it. Ones
/// asked for after a `GoAway` could reach the process that took over, and never
/// end. They are let go with the last who holds it.
#[derive(Clone)]
struct Process(watch::Receiver<Follow>);

enum Follow {
    Opening,
    Open,
    Unopened(Error),
    Ended,
}

impl Process {
    fn follow(rpc: &RpcClient) -> Process {
        let (follow, process) = watch::channel(Follow::Opening);
        let rpc = rpc.clone();
        rt::task::spawn(async move {
            let opened = tokio::select! {
                () = follow.closed() => return,
                opened = rpc.heads_of_one_process() => opened,
            };
            let mut heads = match opened {
                Ok(heads) => heads,
                Err(error) => {
                    follow.send_replace(Follow::Unopened(unasked(error)));
                    return;
                }
            };
            follow.send_replace(Follow::Open);
            loop {
                tokio::select! {
                    () = follow.closed() => return,
                    head = heads.next() => match head {
                        Some(Ok(_)) => {}
                        Some(Err(_)) | None => break,
                    },
                }
            }
            follow.send_replace(Follow::Ended);
        });
        Process(process)
    }

    /// Resolves once the socket is open, or was and has ended.
    async fn opened(&self) -> Result<(), Error> {
        let mut follow = self.0.clone();
        let settled = follow
            .wait_for(|follow| !matches!(follow, Follow::Opening))
            .await;
        match settled.as_deref() {
            Ok(Follow::Unopened(refusal)) => Err(refusal.clone()),
            Ok(Follow::Opening | Follow::Open | Follow::Ended) | Err(_) => Ok(()),
        }
    }

    async fn gone(&self) {
        let mut follow = self.0.clone();
        let _ = follow
            .wait_for(|follow| matches!(follow, Follow::Ended))
            .await;
    }
}

/// Why a dial opened no session.
#[derive(Debug)]
enum Undialed {
    /// The node is going away and takes no session.
    GoingAway,
    /// Nothing answered as the node: whatever else is kept open to it goes the same way.
    Unreached(Error),
    Refused(Error),
}

impl From<Error> for Undialed {
    fn from(refusal: Error) -> Undialed {
        Undialed::Refused(refusal)
    }
}

impl Client {
    pub(crate) fn new(rpc: RpcClient, seat: NetworkSeat) -> Client {
        Client::carrying(Box::new(move || Some(rpc.clone())), seat, None)
    }

    pub(crate) fn carried(home: Dialed, seat: NetworkSeat, chain: [u8; 32]) -> Client {
        Client::carrying(home, seat, Some(chain))
    }

    fn carrying(dialed: Dialed, seat: NetworkSeat, carried_to: Option<[u8; 32]>) -> Client {
        Client(Arc::new(Inner {
            dialed,
            seat,
            carried_to,
            conn: tokio::sync::Mutex::new(None),
            leaving: Mutex::new(None),
            released: Default::default(),
        }))
    }

    fn taken_unless_it_dials(&self) -> Option<Arc<Conn>> {
        self.0.conn.try_lock().ok()?.take()
    }

    async fn conn(&self) -> Result<Arc<Conn>, Error> {
        let mut held = self.0.conn.lock().await;
        if let Some(conn) = held.as_ref().filter(|conn| !conn.closed()) {
            return Ok(conn.clone());
        }
        let Some(rpc) = (self.0.dialed)() else {
            return Err(unavailable("its network is connected to no node"));
        };
        let its_way_broke = held.take().is_some_and(|conn| conn.broke());
        if its_way_broke {
            rpc.way_lost();
        }
        loop {
            let leaving = lock(&self.0.leaving).clone();
            if let Some(process) = leaving {
                process.gone().await;
                let the_last_stream_opened = true;
                rpc.answering(the_last_stream_opened)
                    .await
                    .map_err(unasked)?;
                *lock(&self.0.leaving) = None;
            }
            let process = self.0.followed(&rpc);
            match dial(&rpc, Arc::downgrade(&self.0), process.clone()).await {
                Ok(conn) => {
                    *held = Some(conn.clone());
                    return Ok(conn);
                }
                Err(Undialed::GoingAway) if process.is_some() => {
                    *lock(&self.0.leaving) = process;
                }
                Err(Undialed::GoingAway) => return Err(unavailable("the node is going away")),
                Err(Undialed::Unreached(refusal)) => {
                    rpc.way_lost();
                    return Err(refusal);
                }
                Err(Undialed::Refused(refusal)) => return Err(refusal),
            }
        }
    }
}

impl Session for Client {
    fn open(&self, ask: Ask) -> rt::Fut<'static, Result<Request, Error>> {
        let client = self.clone();
        Box::pin(async move { client.conn().await?.open(ask) })
    }

    fn released(&self) -> watch::Receiver<()> {
        self.0.released.subscribe()
    }

    fn way_lost(&self) {
        if let Some(conn) = self.taken_unless_it_dials() {
            conn.close(Close::PathLost);
        }
    }

    /// Over QUIC the close is a CONNECTION_CLOSE the endpoint sends after
    /// this returns: the process waits up to [`QUIT_FLUSH`] for it to
    /// leave and for the session's tasks to end. A websocket's TCP closes
    /// with the process.
    fn quit(&self) -> rt::Fut<'static, ()> {
        let conn = self.taken_unless_it_dials();
        Box::pin(async move {
            let Some(conn) = conn else {
                return;
            };
            conn.close(Close::Quit);
            let tasks = std::mem::take(&mut *lock(&conn.tasks));
            let flushed = async {
                #[cfg(not(feature = "browser"))]
                if let Some(udp) = &conn.udp {
                    udp.wait_idle().await;
                }
                futures::future::join_all(tasks).await;
            };
            let _ = rt::time::timeout(QUIT_FLUSH, flushed).await;
        })
    }
}

impl Drop for Inner {
    fn drop(&mut self) {
        if let Some(conn) = self.conn.get_mut().take() {
            conn.close(Close::ConnectionChanged);
        }
    }
}

/// The path a session's bytes take.
enum Path {
    #[cfg(not(feature = "browser"))]
    Quic(quinn::Connection),
    /// The websocket's writer queues.
    Ws(WsOut),
}

/// What a websocket session's publications hand its writer, a frame at a time, each waiting
/// while the writer has not taken its last: datagrams on a lane the writer takes first, groups
/// on another. A publication that waits fills its own queue ([`Outbox`]), the one bound of
/// what it has not sent, which sheds as over QUIC.
struct WsOut {
    groups: mpsc::Sender<WsFrame>,
    datagrams: mpsc::Sender<WsFrame>,
}

/// The writer's end of a [`WsOut`].
struct WsQueue {
    groups: mpsc::Receiver<WsFrame>,
    datagrams: mpsc::Receiver<WsFrame>,
}

impl WsOut {
    async fn group(&self, conn: &Conn, frame: WsFrame) -> bool {
        handed(conn, &self.groups, frame).await
    }

    async fn datagram(&self, conn: &Conn, frame: WsFrame) -> bool {
        handed(conn, &self.datagrams, frame).await
    }
}

async fn handed(conn: &Conn, lane: &mpsc::Sender<WsFrame>, frame: WsFrame) -> bool {
    tokio::select! {
        biased;
        _ = conn.closing() => false,
        sent = lane.send(frame) => sent.is_ok(),
    }
}

fn ws_queue() -> (WsOut, WsQueue) {
    let (groups, queued_groups) = mpsc::channel(1);
    let (datagrams, queued_datagrams) = mpsc::channel(1);
    let out = WsOut { groups, datagrams };
    let queue = WsQueue {
        groups: queued_groups,
        datagrams: queued_datagrams,
    };
    (out, queue)
}

impl Path {
    fn name(&self) -> &'static str {
        match self {
            #[cfg(not(feature = "browser"))]
            Path::Quic(_) => "quic",
            Path::Ws(_) => "ws",
        }
    }
}

/// One live session with the node.
struct Conn {
    path: Path,
    /// The QUIC endpoint a session over QUIC sends from: a close waits on
    /// it to leave.
    #[cfg_attr(feature = "browser", allow(dead_code))]
    udp: Udp,
    /// Control messages to the node, in order (the control writer's queue;
    /// over the websocket, the socket's).
    control: mpsc::UnboundedSender<Control>,
    table: Mutex<Table>,
    next: AtomicU64,
    /// The session closed: every task of it that waits on something else
    /// (a writer on its queue) wakes and ends.
    closed: watch::Sender<Option<Close>>,
    /// A `Subscribed` named an alias, or the session closed: a group
    /// stream parked on an alias not yet named looks again.
    aliased: Notify,
    /// The session's tasks: a quit waits for them to end, so the session
    /// and its socket are freed with the close.
    tasks: Mutex<Vec<Handle>>,
    client: Weak<Inner>,
    /// The process that welcomed the session, let go with it.
    process: Mutex<Option<Process>>,
}

#[cfg(not(feature = "browser"))]
type Udp = Option<quinn::Endpoint>;
#[cfg(feature = "browser")]
type Udp = ();

#[cfg(not(feature = "browser"))]
type Handle = JoinHandle<()>;
#[cfg(feature = "browser")]
type Handle = rt::task::Task;

#[cfg(not(feature = "browser"))]
fn spawn(task: impl Future<Output = ()> + Send + 'static) -> Handle {
    tokio::spawn(task)
}

#[cfg(feature = "browser")]
fn spawn(task: impl Future<Output = ()> + 'static) -> Handle {
    rt::task::spawn(task)
}

#[cfg(not(feature = "browser"))]
type GroupStream = quinn::SendStream;
#[cfg(feature = "browser")]
type GroupStream = std::convert::Infallible;

#[derive(Default)]
struct Table {
    requests: HashMap<RequestId, Entry>,
    /// The subscription each alias in a data header names.
    aliases: HashMap<Alias, RequestId>,
    /// Aliases whose subscription went (withdrawn, or ended by the node):
    /// a stream of one is stopped, not parked.
    gone: HashSet<Alias>,
}

/// Who a stream-mode item is for ([`Conn::deliver`]).
#[cfg(not(feature = "browser"))]
enum Delivery {
    Readers(Vec<mpsc::Sender<Data>>),
    /// No `Subscribed` has named the alias yet: the control stream and the
    /// group's stream are two streams, and the group's can land first.
    NotYet,
    /// The alias's subscription went: the node is told to stop.
    Gone,
}

/// One node request. The node holds one subscriber per track and one
/// watcher per room for a session, so every request of the app that follows
/// the same track or room shares one: its readers. A publication has one
/// reader; a second publisher of a track in the app is refused.
struct Entry {
    readers: Vec<Reader>,
    /// The node holds the ask until the room grants it: a reader that
    /// joins meanwhile hears `Waiting` too.
    waiting: bool,
    kind: Kind,
}

/// What a node request is, and what the session keeps of it.
enum Kind {
    Publish {
        track: Track,
        /// The alias, handed to the publication's writer once the node
        /// took it; `None` once it did.
        taken: Option<oneshot::Sender<Alias>>,
    },
    Subscribe {
        track: Track,
        alias: Option<Alias>,
        /// Over the websocket, each group the subscription has open and
        /// its next object's number: the stream's implicit count, per
        /// group, since a late end of one group follows the next one's
        /// first objects.
        counted: HashMap<u64, u32>,
        /// The publisher and mode, once the node answered: a later
        /// reader's `Subscribed`.
        opened: Option<(u64, Mode)>,
        /// The group in flight, or the last one whole, for a later reader
        /// that asks `Latest`.
        in_flight: Option<InFlight>,
    },
    Watch {
        namespace: String,
        /// The room's tracks up now, for a later reader of its list.
        up: Vec<Heard>,
    },
}

/// One request of the app that a node request serves.
struct Reader {
    id: u64,
    heard: mpsc::UnboundedSender<Heard>,
    data: mpsc::Sender<Data>,
    latest: Arc<Latest>,
    published_anew: mpsc::UnboundedSender<mpsc::Receiver<Data>>,
    /// Groups up to this one are not its: it asked `Next` while the group
    /// was in flight.
    after: Option<u64>,
    /// Where it asked to start: with `Next` the group the node replays
    /// first (`Subscribed.latest`) is not its.
    from: Start,
    /// Over the websocket, each stream group it has an object of.
    groups: HashMap<u64, Taking>,
}

/// A websocket reader's standing in a group.
enum Taking {
    /// It has objects of the group, and the slot its end goes in.
    Owed(mpsc::OwnedPermit<Data>),
    /// The group was cut for it: the rest is dropped.
    Cut,
}

impl Reader {
    fn new(id: u64, ends: &Ends, from: Start) -> Reader {
        Reader {
            id,
            heard: ends.heard.clone(),
            data: ends.data.clone(),
            latest: ends.latest.clone(),
            published_anew: ends.published_anew.clone(),
            after: None,
            from,
            groups: HashMap::new(),
        }
    }

    /// One stream-mode item over the websocket, which carries every track
    /// on one socket: a reader that is behind cannot hold it. A group the
    /// reader cannot take an object of is cut for it (it hears
    /// `GroupEnd { complete: false }` once, in the slot reserved with the
    /// group's first object, and the rest of the group is dropped), never
    /// a single object: no one sees a hole as a complete group.
    fn offer(&mut self, data: Data) {
        match data {
            Data::Object { group, .. } => match self.groups.get(&group) {
                Some(Taking::Cut) => {}
                Some(Taking::Owed(_)) => {
                    if self.data.try_send(data).is_err() {
                        self.cut(group);
                    }
                }
                None => match self.data.clone().try_reserve_owned() {
                    Ok(end) => {
                        self.groups.insert(group, Taking::Owed(end));
                        if self.data.try_send(data).is_err() {
                            self.cut(group);
                        }
                    }
                    // nothing of the group reached it: no end is owed
                    Err(_) => {
                        self.groups.insert(group, Taking::Cut);
                    }
                },
            },
            Data::GroupEnd { group, .. } => match self.groups.remove(&group) {
                Some(Taking::Owed(end)) => {
                    end.send(data);
                }
                Some(Taking::Cut) => {}
                // a group of no objects
                None => {
                    let _ = self.data.try_send(data);
                }
            },
        }
    }

    fn cut(&mut self, group: u64) {
        if let Some(Taking::Owed(end)) = self.groups.insert(group, Taking::Cut) {
            end.send(Data::GroupEnd {
                group,
                complete: false,
            });
        }
    }

    fn start_over(&mut self) {
        let (data, datas) = mpsc::channel(super::DATA_BACKLOG);
        let _ = self.published_anew.send(datas);
        self.data = data;
        self.latest.clear();
        self.groups.clear();
        self.after = None;
    }

    fn follows(&self, data: &Data) -> bool {
        let group = match data {
            Data::Object { group, .. } | Data::GroupEnd { group, .. } => *group,
        };
        self.after.is_none_or(|after| group > after)
    }
}

/// A shared subscription's group in flight, from its first object, and
/// past its end the last group whole (the node's own cache rule): what a
/// later reader that asks `Latest` is handed. Kept while it fits a group's
/// cap ([`live_wire::MAX_GROUP_BYTES`]); dropped when a newer group starts
/// or the group is cut short. A datagram track keeps its newest object
/// only.
struct InFlight {
    group: u64,
    objects: Vec<Data>,
    bytes: usize,
    /// Every object since the group's first: a later reader can be handed
    /// it.
    whole: bool,
    /// The group ended complete: a later reader is handed its end too.
    ended: bool,
}

impl InFlight {
    /// What a later reader that asks `Latest` is handed: the objects, and
    /// the end once the group ended.
    fn replay(&self) -> impl Iterator<Item = Data> + '_ {
        let end = self.ended.then_some(Data::GroupEnd {
            group: self.group,
            complete: true,
        });
        self.objects.iter().cloned().chain(end)
    }
}

impl Kind {
    /// Whether `ask` asks what this request asks of the node: the same
    /// track published or followed, or the same room's list.
    fn serves(&self, ask: &Ask) -> bool {
        match (self, ask) {
            (Kind::Publish { track: held, .. }, Ask::Publish { track, .. })
            | (Kind::Subscribe { track: held, .. }, Ask::Subscribe { track, .. }) => held == track,
            (
                Kind::Watch {
                    namespace: held, ..
                },
                Ask::Watch { namespace },
            ) => held == namespace,
            _ => false,
        }
    }

    fn alias(&self) -> Option<Alias> {
        match self {
            Kind::Subscribe { alias, .. } => *alias,
            Kind::Publish { .. } | Kind::Watch { .. } => None,
        }
    }
}

impl Entry {
    /// `heard` to every reader.
    fn tell(&self, heard: Heard) {
        for reader in &self.readers {
            let _ = reader.heard.send(heard.clone());
        }
    }

    /// One item of the subscription's data: kept in the group in flight,
    /// and the readers it is for.
    fn keep(&mut self, data: &Data) -> impl Iterator<Item = &mut Reader> {
        if let Kind::Subscribe {
            opened, in_flight, ..
        } = &mut self.kind
        {
            match data {
                Data::Object {
                    group,
                    object,
                    body,
                } => {
                    let datagram = matches!(opened, Some((_, Mode::Datagram)));
                    let fresh = in_flight
                        .as_ref()
                        .is_none_or(|in_flight| in_flight.group != *group);
                    if fresh || datagram {
                        *in_flight = Some(InFlight {
                            group: *group,
                            objects: Vec::new(),
                            bytes: 0,
                            whole: datagram || *object == 0,
                            ended: false,
                        });
                    }
                    let in_flight = in_flight.as_mut().expect("kept just now");
                    let fits = in_flight.bytes + body.len() <= live_wire::MAX_GROUP_BYTES;
                    match in_flight.whole && fits {
                        true => {
                            in_flight.bytes += body.len();
                            in_flight.objects.push(data.clone());
                        }
                        false => {
                            in_flight.whole = false;
                            in_flight.objects = Vec::new();
                        }
                    }
                }
                Data::GroupEnd { group, complete } => {
                    let ended = in_flight.as_mut().filter(|held| held.group == *group);
                    match ended {
                        Some(held) if *complete && held.whole => held.ended = true,
                        Some(_) => *in_flight = None,
                        None => {}
                    }
                }
            }
        }
        self.readers
            .iter_mut()
            .filter(|reader| reader.follows(data))
    }

    /// A later request that follows this subscription: it hears that the
    /// ask waits, or what the node answered, and with `Latest` the group
    /// held (in flight, or the last one whole) first.
    fn join_subscription(&mut self, reader: Reader, ends: &Ends) {
        let mut reader = reader;
        let Kind::Subscribe {
            opened, in_flight, ..
        } = &self.kind
        else {
            return;
        };
        if self.waiting {
            let _ = reader.heard.send(Heard::Waiting);
        }
        if let Some((by, mode)) = *opened {
            let replay = match reader.from {
                Start::Latest | Start::Other(_) => {
                    in_flight.as_ref().filter(|in_flight| in_flight.whole)
                }
                Start::Next => {
                    reader.after = in_flight.as_ref().map(|in_flight| in_flight.group);
                    None
                }
            };
            let latest = replay.map(|in_flight| in_flight.group);
            let _ = reader.heard.send(Heard::Subscribed { by, mode, latest });
            for data in replay.iter().flat_map(|in_flight| in_flight.replay()) {
                match mode {
                    Mode::Datagram => ends.latest.put(data),
                    Mode::Stream | Mode::Other(_) => {
                        // the data path holds the replay (`request_holding`)
                        let _ = ends.data.try_send(data);
                    }
                }
            }
        }
        self.readers.push(reader);
    }

    /// A later request that follows this room's list: that the ask waits,
    /// or the tracks up now, first.
    fn join_list(&mut self, reader: Reader) {
        if self.waiting {
            let _ = reader.heard.send(Heard::Waiting);
        }
        if let Kind::Watch { up, .. } = &self.kind {
            for announce in up {
                let _ = reader.heard.send(announce.clone());
            }
        }
        self.readers.push(reader);
    }
}

/// Why a session closed: the log's `reason`, and the QUIC close's.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Close {
    Quit,
    ConnectionChanged,
    GoAway,
    #[cfg(not(feature = "browser"))]
    ControlClosed,
    #[cfg(not(feature = "browser"))]
    ConnectionClosed,
    #[cfg(not(feature = "browser"))]
    NodeClosed,
    SocketClosed,
    #[cfg(not(feature = "browser"))]
    SocketQuiet,
    PathLost,
    WireMismatch,
    ClientOnlyMessage,
}

impl Close {
    fn as_str(self) -> &'static str {
        match self {
            Close::Quit => "quit",
            Close::ConnectionChanged => "connection_changed",
            Close::GoAway => "go_away",
            #[cfg(not(feature = "browser"))]
            Close::ControlClosed => "control_closed",
            #[cfg(not(feature = "browser"))]
            Close::ConnectionClosed => "connection_closed",
            #[cfg(not(feature = "browser"))]
            Close::NodeClosed => "node_closed",
            Close::SocketClosed => "socket_closed",
            #[cfg(not(feature = "browser"))]
            Close::SocketQuiet => "socket_quiet",
            Close::PathLost => "path_lost",
            Close::WireMismatch => "wire_mismatch",
            Close::ClientOnlyMessage => "client_only_message",
        }
    }

    #[cfg(not(feature = "browser"))]
    fn is_no_ones_word(self) -> bool {
        matches!(self, Close::SocketQuiet | Close::PathLost)
    }

    #[cfg(feature = "browser")]
    fn is_no_ones_word(self) -> bool {
        false
    }
}

impl Conn {
    fn closed(&self) -> bool {
        self.closed.borrow().is_some()
    }

    /// Resolves once the session closed.
    async fn closing(&self) {
        let _ = self.closed.subscribe().wait_for(Option::is_some).await;
    }

    fn task(&self, task: Handle) {
        let mut tasks = lock(&self.tasks);
        // one per group stream: the ones that ended are let go
        tasks.retain(|task| !task.is_finished());
        tasks.push(task);
    }

    fn broke(&self) -> bool {
        self.closed.borrow().is_some_and(Close::is_no_ones_word)
    }

    /// Ends the session: every request's channels close, which its reader
    /// hears as the session gone.
    fn close(&self, why: Close) {
        #[cfg(not(feature = "browser"))]
        let why = match &self.path {
            Path::Quic(connection) if timed_out(connection) => Close::PathLost,
            _ => why,
        };
        let ends_it = self.closed.send_if_modified(|closed| {
            let open = closed.is_none();
            closed.get_or_insert(why);
            open
        });
        if !ends_it {
            return;
        }
        tracing::info!(target: "ducktape::app", event = "live_session", reason = why.as_str(), "a live session closed");
        *lock(&self.table) = Table::default();
        *lock(&self.process) = None;
        self.aliased.notify_waiters();
        self.released();
        #[cfg(not(feature = "browser"))]
        if let Path::Quic(connection) = &self.path {
            connection.close(0u32.into(), why.as_str().as_bytes());
        }
    }

    fn released(&self) {
        if let Some(client) = self.client.upgrade() {
            client.released.send_replace(());
        }
    }

    /// Ends the session as a wire mismatch: every request hears
    /// `refusal` and ends, rather than opening again on a session that
    /// would fail the same way.
    fn fail(&self, refusal: Error) {
        for (_, entry) in lock(&self.table).requests.drain() {
            entry.tell(Heard::Closed(refusal.clone()));
        }
        self.close(Close::WireMismatch);
    }

    /// `ask` as a request of the session: a new node request, or a share
    /// of the one that follows the same track or room already. A second
    /// publisher of a track in the app is refused `duplicate_track`: one
    /// publisher per track.
    fn open(self: &Arc<Self>, ask: Ask) -> Result<Request, Error> {
        let id = self.next.fetch_add(1, Ordering::SeqCst);
        let weak = Arc::downgrade(self);
        let withdraw = move || {
            if let Some(conn) = weak.upgrade() {
                conn.withdraw(id);
            }
        };
        let mut table = lock(&self.table);
        let held = table
            .requests
            .values_mut()
            .find(|held| held.kind.serves(&ask));
        if let Some(held) = held {
            return match ask {
                Ask::Publish { .. } => Err(Error::new(
                    refusal::DUPLICATE_TRACK,
                    "another window of this app publishes this track",
                )),
                Ask::Subscribe { from, .. } => {
                    let replayed = match &held.kind {
                        Kind::Subscribe {
                            in_flight: Some(in_flight),
                            ..
                        } => in_flight.replay().count(),
                        _ => 0,
                    };
                    let (request, ends) = request_holding(withdraw, replayed);
                    held.join_subscription(Reader::new(id, &ends, from), &ends);
                    Ok(request)
                }
                Ask::Watch { .. } => {
                    let (request, ends) = request(withdraw);
                    held.join_list(Reader::new(id, &ends, Start::Latest));
                    Ok(request)
                }
            };
        }
        let (request, ends) = request(withdraw);
        let from = match ask {
            Ask::Subscribe { from, .. } => from,
            Ask::Publish { .. } | Ask::Watch { .. } => Start::Latest,
        };
        let reader = Reader::new(id, &ends, from);
        let (kind, control) = match ask {
            Ask::Publish {
                track,
                mode,
                priority,
                objects,
            } => {
                let (taken, alias) = oneshot::channel();
                self.task(spawn(write(self.clone(), alias, objects, mode)));
                (
                    Kind::Publish {
                        track: track.clone(),
                        taken: Some(taken),
                    },
                    Control::Publish {
                        request: id,
                        track,
                        mode,
                        priority,
                    },
                )
            }
            Ask::Subscribe { track, from } => (
                Kind::Subscribe {
                    track: track.clone(),
                    alias: None,
                    counted: HashMap::new(),
                    opened: None,
                    in_flight: None,
                },
                Control::Subscribe {
                    request: id,
                    track,
                    from,
                },
            ),
            Ask::Watch { namespace } => (
                Kind::Watch {
                    namespace: namespace.clone(),
                    up: Vec::new(),
                },
                Control::Watch {
                    request: id,
                    namespace,
                },
            ),
        };
        table.requests.insert(
            id,
            Entry {
                readers: vec![reader],
                waiting: false,
                kind,
            },
        );
        drop(table);
        let _ = self.control.send(control);
        Ok(request)
    }

    /// Request `id` of the app was dropped: it leaves the node request it
    /// shares, and the node is told once its last reader went, unless the
    /// node ended it first.
    fn withdraw(&self, id: u64) {
        let gone = {
            let mut table = lock(&self.table);
            let Some((&request, entry)) = table
                .requests
                .iter_mut()
                .find(|(_, entry)| entry.readers.iter().any(|reader| reader.id == id))
            else {
                return;
            };
            entry.readers.retain(|reader| reader.id != id);
            if !entry.readers.is_empty() {
                return;
            }
            let entry = table.requests.remove(&request).expect("found just now");
            if let Some(alias) = entry.kind.alias() {
                table.aliases.remove(&alias);
                table.gone.insert(alias);
            }
            (request, entry.kind)
        };
        let control = match gone {
            (request, Kind::Publish { .. }) => {
                self.released();
                Control::Unpublish { request }
            }
            (request, Kind::Subscribe { .. }) => Control::Unsubscribe { request },
            (request, Kind::Watch { .. }) => Control::Unwatch { request },
        };
        let _ = self.control.send(control);
    }

    /// Request `id` ends with `word`: its entry goes, and its reader hears it.
    fn end(&self, table: &mut Table, id: RequestId, word: &'static str) {
        let Some(entry) = table.requests.remove(&id) else {
            return;
        };
        if let Some(alias) = entry.kind.alias() {
            table.aliases.remove(&alias);
            table.gone.insert(alias);
        }
        let what = match entry.kind {
            Kind::Publish { .. } => "the node ended this track",
            Kind::Subscribe { .. } => "the node ended this subscription",
            Kind::Watch { .. } => "the node ended this list",
        };
        entry.tell(Heard::Closed(Error::new(word, what)));
        self.released();
    }

    /// One control message from the node.
    fn heard(&self, control: Control) -> Result<(), Close> {
        let mut table = lock(&self.table);
        match control {
            Control::Published { request, alias } => {
                if let Some(Entry {
                    kind: Kind::Publish { taken, .. },
                    ..
                }) = table.requests.get_mut(&request)
                    && let Some(taken) = taken.take()
                {
                    let _ = taken.send(alias);
                }
                if let Some(entry) = table.requests.get_mut(&request) {
                    entry.waiting = false;
                    entry.tell(Heard::Published);
                }
            }
            Control::Subscribed {
                request,
                alias,
                by,
                mode,
                latest,
            } => {
                if let Some(Entry {
                    readers,
                    waiting,
                    kind:
                        Kind::Subscribe {
                            alias: held,
                            counted,
                            opened,
                            in_flight,
                            ..
                        },
                }) = table.requests.get_mut(&request)
                {
                    *waiting = false;
                    let old_publication = held.replace(alias).filter(|held| *held != alias);
                    if old_publication.is_some() {
                        counted.clear();
                        *in_flight = None;
                    }
                    *opened = Some((by, mode));
                    for reader in readers {
                        if old_publication.is_some() {
                            reader.start_over();
                        }
                        // the group the node replays is not a `Next` reader's
                        let latest = match reader.from {
                            Start::Next => {
                                reader.after = latest;
                                None
                            }
                            Start::Latest | Start::Other(_) => latest,
                        };
                        let _ = reader.heard.send(Heard::Subscribed { by, mode, latest });
                    }
                    if let Some(old) = old_publication {
                        table.aliases.remove(&old);
                        table.gone.insert(old);
                    }
                    table.aliases.insert(alias, request);
                    self.aliased.notify_waiters();
                }
            }
            Control::Subscribers { request, count } => {
                if let Some(entry) = table.requests.get(&request) {
                    entry.tell(Heard::Subscribers(count));
                }
            }
            Control::Announce {
                request,
                track,
                by,
                mode,
                up,
            } => {
                if let Some(entry) = table.requests.get_mut(&request) {
                    entry.waiting = false;
                    let announce = Heard::Announce {
                        track: track.clone(),
                        by,
                        mode,
                        up,
                    };
                    if let Kind::Watch { up: held, .. } = &mut entry.kind {
                        held.retain(
                            |held| !matches!(held, Heard::Announce { track: held, .. } if *held == track),
                        );
                        if up {
                            held.push(announce.clone());
                        }
                    }
                    entry.tell(announce);
                }
            }
            Control::Ended { request, reason } => {
                let word = match reason {
                    End::TrackEnded | End::Other(_) => refusal::TRACK_ENDED,
                    End::PublisherGone => refusal::PUBLISHER_GONE,
                    End::GrantRevoked => refusal::NOT_GRANTED,
                };
                self.end(&mut table, request, word);
            }
            Control::Waiting { request, .. } => {
                if let Some(entry) = table.requests.get_mut(&request) {
                    entry.waiting = true;
                    entry.tell(Heard::Waiting);
                }
            }
            // the watch is on: said once, before any Announce, so a room with
            // nothing up is answered too and a joiner no longer hears Waiting
            Control::Watching { request } => {
                if let Some(entry) = table.requests.get_mut(&request) {
                    entry.waiting = false;
                }
            }
            Control::Refused { request, code } => {
                // a publication the node took: one object of it refused
                let dropped = matches!(
                    table.requests.get(&request),
                    Some(Entry {
                        kind: Kind::Publish { taken: None, .. },
                        ..
                    })
                );
                match dropped {
                    true => table.requests[&request].tell(Heard::Dropped(code)),
                    false => self.end(&mut table, request, code.as_str()),
                }
            }
            Control::GoAway { .. } => {
                drop(table);
                let process = lock(&self.process).take();
                if let (Some(client), Some(process)) = (self.client.upgrade(), process) {
                    *lock(&client.leaving) = Some(process);
                }
                return Err(Close::GoAway);
            }
            Control::Hello(_)
            | Control::Challenge(_)
            | Control::Proof(_)
            | Control::Welcome(_)
            | Control::Publish { .. }
            | Control::Unpublish { .. }
            | Control::Subscribe { .. }
            | Control::Unsubscribe { .. }
            | Control::Watch { .. }
            | Control::Unwatch { .. } => return Err(Close::ClientOnlyMessage),
        }
        Ok(())
    }

    /// One stream-mode item of the subscription `alias` names, kept in
    /// its group in flight: the data paths of the readers it is for, to
    /// send to outside the lock.
    #[cfg(not(feature = "browser"))]
    fn deliver(&self, alias: Alias, data: &Data) -> Delivery {
        let mut table = lock(&self.table);
        let Some(request) = table.aliases.get(&alias).copied() else {
            return match table.gone.contains(&alias) {
                true => Delivery::Gone,
                false => Delivery::NotYet,
            };
        };
        let Some(entry) = table.requests.get_mut(&request) else {
            return Delivery::Gone;
        };
        Delivery::Readers(entry.keep(data).map(|reader| reader.data.clone()).collect())
    }

    /// [`Conn::deliver`], parked while no `Subscribed` has named `alias`
    /// yet; `None` once the alias's subscription went, or the session
    /// closed first.
    #[cfg(not(feature = "browser"))]
    async fn readers_of(&self, alias: Alias, data: &Data) -> Option<Vec<mpsc::Sender<Data>>> {
        loop {
            let mut named = std::pin::pin!(self.aliased.notified());
            named.as_mut().enable();
            match self.deliver(alias, data) {
                Delivery::Readers(readers) => return Some(readers),
                Delivery::Gone => return None,
                Delivery::NotYet if self.closed() => return None,
                Delivery::NotYet => named.await,
            }
        }
    }

    /// One datagram-mode object of the subscription `alias` names: the
    /// newest for each reader it is for.
    fn deliver_latest(&self, alias: Alias, data: Data) {
        let mut table = lock(&self.table);
        let Some(request) = table.aliases.get(&alias).copied() else {
            return;
        };
        if let Some(entry) = table.requests.get_mut(&request) {
            for reader in entry.keep(&data) {
                reader.latest.put(data.clone());
            }
        }
    }
}

/// Why a control message was not read.
#[derive(Debug)]
enum Unread {
    /// The stream ended or broke: the session is gone, and a new one may
    /// serve.
    Closed(String),
    /// Bytes came that are not the wire this client speaks: a new session
    /// would fail the same way.
    Mismatch(String),
}

impl Unread {
    /// The refusal of a request that was opening when it happened.
    fn refusal(self) -> Error {
        match self {
            Unread::Closed(why) => unavailable(why),
            Unread::Mismatch(what) => mismatch(what),
        }
    }
}

fn unasked(error: noded_client::Error) -> Error {
    match error {
        noded_client::Error::Refused(_) | noded_client::Error::Decode(_) => {
            super::super::refused(error)
        }
        lost => unavailable(lost),
    }
}

fn undialed(error: noded_client::Error) -> Undialed {
    let answered = matches!(
        error,
        noded_client::Error::Refused(_) | noded_client::Error::Decode(_)
    );
    match answered {
        true => Undialed::Refused(unasked(error)),
        false => Undialed::Unreached(unasked(error)),
    }
}

/// The node speaks another live wire than this client (`what` names the
/// message and the decode error): said in the log, and the refusal that
/// ends the requests.
fn mismatch(what: String) -> Error {
    tracing::warn!(target: "ducktape::app", reason = "wire_mismatch", %what, "the node's live message does not decode: it speaks another live wire");
    Error::new(
        refusal::NODE_FAILED,
        format!("the node speaks another live wire: {what}"),
    )
}

/// A control message or a stream-mode object on the wire: its `u32`
/// little-endian length, then the bytes.
#[cfg(not(feature = "browser"))]
fn framed(bytes: Vec<u8>) -> Vec<u8> {
    let mut framed = (bytes.len() as u32).to_le_bytes().to_vec();
    framed.extend(bytes);
    framed
}

/// `bytes` did not decode as a `kind`: which message it was (its borsh
/// variant tag, in live-wire's order) and its size.
fn undecoded(kind: &str, bytes: &[u8]) -> String {
    match bytes.first() {
        Some(tag) => format!("{kind} #{tag} of {} bytes", bytes.len()),
        None => format!("an empty {kind}"),
    }
}

/// A session with the node `rpc` reaches: its status for the key and the
/// chain, its live port, then the handshake: over the websocket where it
/// names no port, else over QUIC and the websocket started at once, the
/// first handshake done being the session and the other dropped. QUIC
/// carries datagrams, so once the node's UDP has answered it is waited
/// for, a round trip or two from done, should the websocket finish first:
/// up to [`QUIC_ANSWER`], after which, or on its failing, the welcomed
/// websocket is the session. Behind a tunnel that carries only TCP the UDP
/// never answers, and the websocket waits on nothing. A QUIC refusal
/// before any welcome is the node's word; a websocket failing waits on
/// QUIC, and QUIC silent waits on the websocket. Nothing is remembered
/// between dials: a node whose UDP comes back is on QUIC at the next one.
#[cfg(not(feature = "browser"))]
async fn dial(
    rpc: &RpcClient,
    client: Weak<Inner>,
    process: Option<Process>,
) -> Result<Arc<Conn>, Undialed> {
    let quic_answer = || tokio::time::sleep(QUIC_ANSWER);
    dial_with_deadlines(rpc, client, process, quic_answer, quic_answer).await
}

#[cfg(not(feature = "browser"))]
async fn dial_with_deadlines<Silent, Late>(
    rpc: &RpcClient,
    client: Weak<Inner>,
    process: Option<Process>,
    udp_is_silent: impl FnOnce() -> Silent,
    quic_is_late: impl FnOnce() -> Late,
) -> Result<Arc<Conn>, Undialed>
where
    Silent: Future<Output = ()>,
    Late: Future<Output = ()>,
{
    let status = rpc.status().await.map_err(undialed)?;
    let port = rpc.live_port().await.map_err(undialed)?;
    let seat = seat_of(&client)?;
    let key = seat.seated_key().await.map_err(super::super::unsigned)?;
    let scheme = seat.seated_scheme().map_err(super::super::unsigned)?;
    let endpoint = rpc.endpoint().to_owned();
    let carried_to = client.upgrade().and_then(|inner| inner.carried_to);
    let hello = Hello {
        chain: carried_to.unwrap_or(status.genesis),
        scheme,
        key,
    };
    if let Some(process) = &process {
        process.opened().await?;
    }
    let proving = Proving {
        hello,
        node: status.identity,
        client,
        process,
    };
    let over_ws = || over_ws(rpc, &proving);
    let Some(port) = port else {
        return over_ws().await.map(opened);
    };
    let answered = AtomicBool::new(false);
    let mut quic = std::pin::pin!(over_quic(
        &endpoint,
        port,
        &proving,
        &answered,
        udp_is_silent
    ));
    let mut ws = std::pin::pin!(over_ws());
    tokio::select! {
        // both done in one poll: QUIC, the path that carries datagrams
        biased;
        quic = &mut quic => match quic {
            Quic::Session(session) => Ok(opened(session)),
            Quic::Refused(refusal) => Err(refusal),
            Quic::Silent(error) => {
                tracing::info!(target: "ducktape::app", reason = "udp_silent", error, "the node's live UDP did not answer; the websocket goes on");
                ws.await.map(opened)
            }
        },
        ws = &mut ws => match ws {
            // UDP answered: QUIC is its live handshake from done; failing or
            // late, the node's welcome on the websocket stands
            Ok(session) if answered.load(Ordering::Relaxed) => {
                tokio::select! {
                    biased;
                    quic = quic => match quic {
                        Quic::Session(quic) => Ok(opened(quic)),
                        Quic::Refused(_) | Quic::Silent(_) => Ok(opened(session)),
                    },
                    () = quic_is_late() => Ok(opened(session)),
                }
            }
            Ok(session) => Ok(opened(session)),
            Err(refusal) => match quic.await {
                Quic::Session(session) => Ok(opened(session)),
                Quic::Refused(theirs) => Err(theirs),
                Quic::Silent(_) => Err(refusal),
            },
        },
    }
}

#[cfg(feature = "browser")]
async fn dial(
    rpc: &RpcClient,
    client: Weak<Inner>,
    process: Option<Process>,
) -> Result<Arc<Conn>, Undialed> {
    let status = rpc.status().await.map_err(undialed)?;
    let seat = seat_of(&client)?;
    let key = seat.seated_key().await.map_err(super::super::unsigned)?;
    let scheme = seat.seated_scheme().map_err(super::super::unsigned)?;
    let carried_to = client.upgrade().and_then(|inner| inner.carried_to);
    let hello = Hello {
        chain: carried_to.unwrap_or(status.genesis),
        scheme,
        key,
    };
    if let Some(process) = &process {
        process.opened().await?;
    }
    let proving = Proving {
        hello,
        node: status.identity,
        client,
        process,
    };
    over_ws(rpc, &proving).await.map(opened)
}

/// What a dial proves and to whom, the same over either path.
struct Proving {
    hello: Hello,
    node: Vec<u8>,
    client: Weak<Inner>,
    process: Option<Process>,
}

/// The seat of the network the client dials for: the key its handshake proves.
fn seat_of(client: &Weak<Inner>) -> Result<NetworkSeat, Error> {
    let inner = client.upgrade();
    (inner.map(|inner| inner.seat.clone())).ok_or_else(|| unavailable("the live client closed"))
}

/// A session handshaken over its link, not yet running its tasks.
struct Handshaken {
    conn: Arc<Conn>,
    link: Link,
    /// The node's welcome: whether the path carries datagrams.
    datagrams: bool,
}

/// The session is the one: its tasks run.
fn opened(session: Handshaken) -> Arc<Conn> {
    let Handshaken {
        conn,
        link,
        datagrams,
    } = session;
    tracing::info!(
        target: "ducktape::app",
        event = "live_session",
        path = conn.path.name(),
        datagrams,
        "a live session opened"
    );
    link.run(conn.clone());
    conn
}

#[cfg(not(feature = "browser"))]
fn ended(error: &tokio_tungstenite::tungstenite::Error) -> Close {
    match error {
        tokio_tungstenite::tungstenite::Error::Io(_) => Close::PathLost,
        _ => Close::SocketClosed,
    }
}

#[cfg(not(feature = "browser"))]
fn timed_out(connection: &quinn::Connection) -> bool {
    matches!(
        connection.close_reason(),
        Some(quinn::ConnectionError::TimedOut)
    )
}

/// How a QUIC dial ended.
#[cfg(not(feature = "browser"))]
enum Quic {
    Session(Handshaken),
    /// The handshake over the node's answered UDP failed: the node refused
    /// it, or the link closed. Final unless the websocket was already
    /// welcomed ([`dial`]).
    Refused(Undialed),
    /// No QUIC session: the UDP path did not answer, the certificate was
    /// not the node's, or no control stream opened.
    Silent(String),
}

/// The handshake over QUIC; `answered` is set once the node's UDP answered
/// with its own certificate.
#[cfg(not(feature = "browser"))]
async fn over_quic<Silent: Future<Output = ()>>(
    endpoint: &str,
    port: u16,
    proving: &Proving,
    answered: &AtomicBool,
    udp_is_silent: impl FnOnce() -> Silent,
) -> Quic {
    let (udp, connection) = match quic(endpoint, port, &proving.node, udp_is_silent).await {
        Ok(dialed) => dialed,
        Err(error) => return Quic::Silent(error),
    };
    answered.store(true, Ordering::Relaxed);
    let (send, recv) = match connection.open_bi().await {
        Ok(streams) => streams,
        Err(error) => return Quic::Silent(format!("no control stream: {error}")),
    };
    let (control, queue) = mpsc::unbounded_channel();
    let link = Link::Quic {
        connection: connection.clone(),
        send,
        recv,
        queue,
    };
    match handshaken(link, proving, Path::Quic(connection), Some(udp), control).await {
        Ok(session) => Quic::Session(session),
        Err(refusal) => Quic::Refused(refusal),
    }
}

#[cfg(not(feature = "browser"))]
async fn over_ws(rpc: &RpcClient, proving: &Proving) -> Result<Handshaken, Undialed> {
    let (socket, route) = (rpc.live_line(live_wire::WS_MESSAGE))
        .await
        .map_err(|error| unavailable(format!("the node serves no live socket: {error}")))?;
    let (frames, queue) = ws_queue();
    let (control, controls) = mpsc::unbounded_channel();
    let link = Link::Ws {
        socket: Box::new(socket),
        route,
        queue,
        controls,
    };
    handshaken(link, proving, Path::Ws(frames), None, control).await
}

#[cfg(feature = "browser")]
async fn over_ws(rpc: &RpcClient, proving: &Proving) -> Result<Handshaken, Undialed> {
    let (sender, stream) = (rpc.live_socket())
        .await
        .map_err(|error| unavailable(format!("the node serves no live socket: {error}")))?;
    let (frames, queue) = ws_queue();
    let (control, controls) = mpsc::unbounded_channel();
    let link = Link::Ws {
        socket: Box::new(Socket { sender, stream }),
        queue,
        controls,
    };
    handshaken(link, proving, Path::Ws(frames), (), control).await
}

/// The handshake over `link` and the session it opened. It has no deadline:
/// the node's answer or the link's end is its end, and a node holds the
/// handshake of a key with no account until a block gives it one.
async fn handshaken(
    mut link: Link,
    proving: &Proving,
    path: Path,
    udp: Udp,
    control: mpsc::UnboundedSender<Control>,
) -> Result<Handshaken, Undialed> {
    let seat = seat_of(&proving.client)?;
    let hello = proving.hello.clone();
    let datagrams = handshake(&mut link, hello, &proving.node, &seat).await?;
    let conn = Arc::new(Conn {
        path,
        udp,
        control,
        table: Mutex::new(Table::default()),
        next: AtomicU64::new(1),
        closed: watch::Sender::new(None),
        aliased: Notify::new(),
        tasks: Mutex::new(Vec::new()),
        client: proving.client.clone(),
        process: Mutex::new(proving.process.clone()),
    });
    Ok(Handshaken {
        conn,
        link,
        datagrams,
    })
}

/// The control side of a session as the handshake and the readers see it.
enum Link {
    #[cfg(not(feature = "browser"))]
    Quic {
        connection: quinn::Connection,
        send: quinn::SendStream,
        recv: quinn::RecvStream,
        queue: mpsc::UnboundedReceiver<Control>,
    },
    Ws {
        #[cfg(not(feature = "browser"))]
        socket: Box<noded_client::Socket>,
        #[cfg(not(feature = "browser"))]
        route: noded_client::Settled,
        #[cfg(feature = "browser")]
        socket: Box<Socket>,
        /// Data frames to the node: datagrams first, then groups in order.
        queue: WsQueue,
        /// Control messages, wrapped into frames on the way out.
        controls: mpsc::UnboundedReceiver<Control>,
    },
}

#[cfg(feature = "browser")]
struct Socket {
    sender: futures::channel::mpsc::UnboundedSender<Vec<u8>>,
    stream: rt::BoxStream<'static, noded_client::Result<Vec<u8>>>,
}

/// `Hello` → `Challenge` → `Proof` → `Welcome`: whether the path carries
/// datagrams, or the node's refusal. The proof signs the node's key too,
/// the one the client pinned (the QUIC certificate's, which is the key
/// `/v1/status` names, or that key over the websocket): a proof made for
/// one node is none to another.
async fn handshake(
    link: &mut Link,
    hello: Hello,
    node: &[u8],
    seat: &NetworkSeat,
) -> Result<bool, Undialed> {
    let (chain, key) = (hello.chain, hello.key.clone());
    link.send(&Control::Hello(hello)).await?;
    let heard = link.recv().await.map_err(Unread::refusal)?;
    let challenge = match heard {
        Control::Challenge(challenge) => challenge,
        Control::GoAway { .. } => return Err(Undialed::GoingAway),
        _ => return Err(unavailable("the node did not challenge the hello").into()),
    };
    let preimage = live_wire::proof_preimage(&chain, node, &challenge.nonce, &key);
    let signature = (seat.seats())
        .seated_sign(&key, live_wire::NAMESPACE, &preimage)
        .await
        .map_err(super::super::unsigned)?;
    link.send(&Control::Proof(Proof { signature })).await?;
    match link.recv().await.map_err(Unread::refusal)? {
        Control::Welcome(welcome) => Ok(welcome.datagrams),
        Control::GoAway { .. } => Err(Undialed::GoingAway),
        Control::Refused { code, .. } => Err(Undialed::Refused(Error::new(
            code.as_str(),
            "the node refused this key a live session",
        ))),
        Control::Hello(_)
        | Control::Challenge(_)
        | Control::Proof(_)
        | Control::Publish { .. }
        | Control::Unpublish { .. }
        | Control::Subscribe { .. }
        | Control::Unsubscribe { .. }
        | Control::Watch { .. }
        | Control::Unwatch { .. }
        | Control::Published { .. }
        | Control::Subscribed { .. }
        | Control::Subscribers { .. }
        | Control::Watching { .. }
        | Control::Announce { .. }
        | Control::Ended { .. }
        | Control::Waiting { .. } => Err(unavailable("the node did not welcome the proof").into()),
    }
}

impl Link {
    async fn send(&mut self, control: &Control) -> Result<(), Error> {
        match self {
            #[cfg(not(feature = "browser"))]
            Link::Quic { send, .. } => send
                .write_all(&framed(abi::encode(control)))
                .await
                .map_err(|error| unavailable(format!("the control stream closed: {error}"))),
            #[cfg(not(feature = "browser"))]
            Link::Ws { socket, .. } => socket
                .send(Message::Binary(abi::encode(&WsFrame::Control(
                    control.clone(),
                ))))
                .await
                .map_err(|error| unavailable(format!("the live socket closed: {error}"))),
            #[cfg(feature = "browser")]
            Link::Ws { socket, .. } => socket
                .sender
                .unbounded_send(abi::encode(&WsFrame::Control(control.clone())))
                .map_err(|error| unavailable(format!("the live socket closed: {error}"))),
        }
    }

    async fn recv(&mut self) -> Result<Control, Unread> {
        loop {
            match self.said().await? {
                Said::Known(control) => return Ok(control),
                Said::Later { .. } => {}
            }
        }
    }

    async fn said(&mut self) -> Result<Said<Control>, Unread> {
        match self {
            #[cfg(not(feature = "browser"))]
            Link::Quic { recv, .. } => read_control(recv).await,
            #[cfg(not(feature = "browser"))]
            Link::Ws { socket, .. } => loop {
                match tokio::time::timeout(IDLE, socket.next()).await {
                    Ok(Some(Ok(Message::Binary(bytes)))) => return control_frame(&bytes),
                    Ok(Some(Ok(Message::Close(Some(close))))) => {
                        let why = format!("the node closed the live session: {}", close.reason);
                        return Err(Unread::Closed(why));
                    }
                    Ok(Some(Ok(_))) => continue,
                    _ => return Err(Unread::Closed("the live socket closed".into())),
                }
            },
            #[cfg(feature = "browser")]
            Link::Ws { socket, .. } => match socket.stream.next().await {
                Some(Ok(bytes)) => control_frame(&bytes),
                _ => Err(Unread::Closed("the live socket closed".into())),
            },
        }
    }

    /// The session's tasks: the control writer and reader, and the data
    /// readers. Any of them failing closes the session, and the close ends
    /// them all at once.
    fn run(self, conn: Arc<Conn>) {
        match self {
            #[cfg(not(feature = "browser"))]
            Link::Quic {
                connection,
                mut send,
                mut recv,
                mut queue,
            } => {
                let writer = conn.clone();
                conn.task(tokio::spawn(async move {
                    loop {
                        let control = tokio::select! {
                            biased;
                            _ = writer.closing() => break,
                            control = queue.recv() => control,
                        };
                        let Some(control) = control else {
                            break;
                        };
                        if send
                            .write_all(&framed(abi::encode(&control)))
                            .await
                            .is_err()
                        {
                            break;
                        }
                    }
                    writer.close(Close::ControlClosed);
                }));
                let reader = conn.clone();
                conn.task(tokio::spawn(async move {
                    let why = loop {
                        match read_control(&mut recv).await {
                            Ok(Said::Later { .. }) => {}
                            Ok(Said::Known(control)) => {
                                if let Err(why) = reader.heard(control) {
                                    break why;
                                }
                            }
                            Err(Unread::Closed(_)) => break Close::ControlClosed,
                            Err(Unread::Mismatch(what)) => {
                                return reader.fail(mismatch(what));
                            }
                        }
                    };
                    reader.close(why);
                }));
                let groups = conn.clone();
                let streams = connection.clone();
                conn.task(tokio::spawn(async move {
                    while let Ok(stream) = streams.accept_uni().await {
                        groups.task(tokio::spawn(read_group(groups.clone(), stream)));
                    }
                    groups.close(Close::ConnectionClosed);
                }));
                let datagrams = conn.clone();
                conn.task(tokio::spawn(async move {
                    while let Ok(bytes) = connection.read_datagram().await {
                        heard_datagram(&datagrams, &bytes);
                    }
                }));
            }
            #[cfg(not(feature = "browser"))]
            Link::Ws {
                socket,
                mut route,
                queue,
                controls,
            } => run_ws(*socket, route.leaves(), route, queue, controls, conn),
            #[cfg(feature = "browser")]
            Link::Ws {
                socket,
                queue,
                controls,
            } => run_ws(*socket, queue, controls, conn),
        }
    }
}

/// The websocket's two halves for a session. Out: frames, control first,
/// and a ping every [`KEEP_ALIVE`], so no proxy on the way sees the socket
/// idle (Cloudflare's tunnel closes one after about two minutes). In:
/// frames, and the session ends after [`IDLE`] with nothing heard, the
/// node's pongs included: the QUIC path's keep-alive and idle limit. It ends
/// too once the socket `leaves`, another way leading to its node now, and the
/// next request opens it there. The close ends the writer at once, with the
/// socket's close frame.
#[cfg(not(feature = "browser"))]
fn run_ws<S, Route>(
    socket: tokio_tungstenite::WebSocketStream<S>,
    mut leaves: rt::BoxStream<'static, ()>,
    route: Route,
    mut queue: WsQueue,
    mut controls: mpsc::UnboundedReceiver<Control>,
    conn: Arc<Conn>,
) where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
    Route: Send + 'static,
{
    let (mut sink, mut stream) = socket.split();
    let writer = conn.clone();
    conn.task(tokio::spawn(async move {
        let mut ping = tokio::time::interval(KEEP_ALIVE);
        loop {
            let message = tokio::select! {
                biased;
                _ = writer.closing() => break,
                Some(control) = controls.recv() => {
                    Message::Binary(abi::encode(&WsFrame::Control(control)))
                }
                Some(datagram) = queue.datagrams.recv() => Message::Binary(abi::encode(&datagram)),
                Some(frame) = queue.groups.recv() => Message::Binary(abi::encode(&frame)),
                _ = ping.tick() => Message::Ping(Vec::new()),
            };
            if let Err(error) = sink.send(message).await {
                return writer.close(ended(&error));
            }
        }
        let _ = sink.close().await;
    }));
    let reader = conn.clone();
    conn.task(tokio::spawn(async move {
        let _held = route;
        let conn = reader;
        let why = loop {
            let heard = tokio::select! {
                heard = tokio::time::timeout(IDLE, stream.next()) => heard,
                Some(()) = leaves.next() => break Close::ConnectionChanged,
            };
            let bytes = match heard {
                Ok(Some(Ok(Message::Binary(bytes)))) => bytes,
                Ok(Some(Ok(Message::Close(Some(close))))) => {
                    tracing::info!(target: "ducktape::app", event = "live_session", reason = %close.reason, "the node closes a live session");
                    break Close::NodeClosed;
                }
                Ok(Some(Ok(_))) => continue,
                Ok(None) => break Close::SocketClosed,
                Ok(Some(Err(error))) => break ended(&error),
                Err(_) => break Close::SocketQuiet,
            };
            if let Err(why) = heard_frame(&conn, &bytes) {
                break why;
            }
        };
        conn.close(why);
    }));
}

#[cfg(feature = "browser")]
fn run_ws(
    socket: Socket,
    mut queue: WsQueue,
    mut controls: mpsc::UnboundedReceiver<Control>,
    conn: Arc<Conn>,
) {
    let Socket { sender, mut stream } = socket;
    let writer = conn.clone();
    conn.task(spawn(async move {
        loop {
            let frame = tokio::select! {
                biased;
                _ = writer.closing() => break,
                Some(control) = controls.recv() => WsFrame::Control(control),
                Some(datagram) = queue.datagrams.recv() => datagram,
                Some(frame) = queue.groups.recv() => frame,
                else => break,
            };
            if sender.unbounded_send(abi::encode(&frame)).is_err() {
                break;
            }
        }
        writer.close(Close::SocketClosed);
    }));
    let reader = conn.clone();
    conn.task(spawn(async move {
        let why = loop {
            let bytes = tokio::select! {
                biased;
                _ = reader.closing() => break Close::SocketClosed,
                next = stream.next() => match next {
                    Some(Ok(bytes)) => bytes,
                    _ => break Close::SocketClosed,
                },
            };
            if let Err(why) = heard_frame(&reader, &bytes) {
                break why;
            }
        };
        reader.close(why);
    }));
}

fn control_frame(bytes: &[u8]) -> Result<Said<Control>, Unread> {
    match WsFrame::heard(bytes) {
        Some(Said::Known(WsFrame::Control(control))) => Ok(Said::Known(control)),
        Some(Said::Known(_)) => Err(Unread::Mismatch(
            "a data frame before the session opened".into(),
        )),
        Some(Said::Later { kind, request }) => Ok(Said::Later { kind, request }),
        None => Err(Unread::Mismatch(undecoded("frame", bytes))),
    }
}

fn heard_frame(conn: &Conn, bytes: &[u8]) -> Result<(), Close> {
    match WsFrame::heard(bytes) {
        Some(Said::Known(WsFrame::Control(control))) => conn.heard(control),
        Some(Said::Known(WsFrame::Group {
            header,
            objects,
            end,
        })) => {
            heard_slice(conn, header, objects, end);
            Ok(())
        }
        Some(Said::Known(WsFrame::Datagram { header, payload })) => {
            let object = Data::Object {
                group: header.group,
                object: header.object,
                body: payload,
            };
            conn.deliver_latest(header.alias, object);
            Ok(())
        }
        Some(Said::Later { .. }) => Ok(()),
        None => {
            conn.fail(mismatch(undecoded("frame", bytes)));
            Err(Close::WireMismatch)
        }
    }
}

/// One length-prefixed control message: a stream that ends or breaks is
/// [`Unread::Closed`], bytes that are not a `Control` are
/// [`Unread::Mismatch`].
#[cfg(not(feature = "browser"))]
async fn read_control(recv: &mut quinn::RecvStream) -> Result<Said<Control>, Unread> {
    let closed = |error: quinn::ReadExactError| {
        Unread::Closed(format!("the control stream closed: {error}"))
    };
    let mut length = [0u8; 4];
    recv.read_exact(&mut length).await.map_err(closed)?;
    let length = u32::from_le_bytes(length) as usize;
    // Past the wire's own cap the node is not speaking the wire, and the
    // session ends.
    if length > live_wire::CONTROL_BYTES as usize {
        return Err(Unread::Mismatch(format!(
            "a control message of {length} bytes, over {}",
            live_wire::CONTROL_BYTES
        )));
    }
    let mut bytes = vec![0; length];
    recv.read_exact(&mut bytes).await.map_err(closed)?;
    Control::heard(&bytes).ok_or_else(|| Unread::Mismatch(undecoded("control message", &bytes)))
}

/// One group stream from the node: its objects in order, then whether it
/// ended whole (FIN) or was cut short (RESET, or a stream that broke). A
/// group of an alias no `Subscribed` has named yet (the node's replay can
/// land before its answer) waits for the name.
#[cfg(not(feature = "browser"))]
async fn read_group(conn: Arc<Conn>, mut stream: quinn::RecvStream) {
    let mut head = [0u8; GroupHeader::LEN];
    if stream.read_exact(&mut head).await.is_err() {
        return;
    }
    let Ok(header) = abi::decode::<GroupHeader>(&head) else {
        return;
    };
    let group = header.group;
    let mut object = 0u32;
    let complete = loop {
        let mut length = [0u8; 4];
        match stream.read_exact(&mut length).await {
            Ok(()) => {}
            Err(quinn::ReadExactError::FinishedEarly(0)) => break true,
            Err(_) => break false,
        }
        let length = u32::from_le_bytes(length) as usize;
        if length > live_wire::MAX_STREAM_OBJECT {
            let _ = stream.stop(0u32.into());
            break false;
        }
        let mut body = vec![0; length];
        if stream.read_exact(&mut body).await.is_err() {
            break false;
        }
        let item = Data::Object {
            group,
            object,
            body,
        };
        // nothing follows the track any more: the node is told to stop
        let Some(readers) = conn.readers_of(header.alias, &item).await else {
            let _ = stream.stop(0u32.into());
            return;
        };
        for reader in readers {
            let _ = reader.send(item.clone()).await;
        }
        object += 1;
    };
    let end = Data::GroupEnd { group, complete };
    for reader in conn
        .readers_of(header.alias, &end)
        .await
        .unwrap_or_default()
    {
        let _ = reader.send(end.clone()).await;
    }
}

#[cfg(not(feature = "browser"))]
fn heard_datagram(conn: &Conn, bytes: &[u8]) {
    let (Some(head), Some(payload)) = (
        bytes.get(..DatagramHeader::LEN),
        bytes.get(DatagramHeader::LEN..),
    ) else {
        return;
    };
    let Ok(header) = abi::decode::<DatagramHeader>(head) else {
        return;
    };
    let object = Data::Object {
        group: header.group,
        object: header.object,
        body: payload.to_vec(),
    };
    conn.deliver_latest(header.alias, object);
}

/// A slice of a group over the websocket: its objects numbered on from the
/// slice before, and how the group stands after it (`end`: more comes, it
/// is complete, or it was cut and nothing more of it comes). One socket
/// carries every track, so a reader that is behind has its group cut
/// ([`Reader::offer`]) rather than holding the socket.
fn heard_slice(conn: &Conn, header: GroupHeader, objects: Vec<Vec<u8>>, end: Ending) {
    let mut table = lock(&conn.table);
    let Some(id) = table.aliases.get(&header.alias).copied() else {
        return;
    };
    let Some(entry) = table.requests.get_mut(&id) else {
        return;
    };
    let hand = |entry: &mut Entry, data: Data| {
        for reader in entry.keep(&data) {
            reader.offer(data.clone());
        }
    };
    let Kind::Subscribe { counted, .. } = &mut entry.kind else {
        return;
    };
    let mut next = match end {
        Ending::More => *counted.entry(header.group).or_default(),
        Ending::Complete | Ending::Cut | Ending::Other(_) => {
            counted.remove(&header.group).unwrap_or_default()
        }
    };
    for body in objects {
        let item = Data::Object {
            group: header.group,
            object: next,
            body,
        };
        hand(entry, item);
        next += 1;
    }
    if let Kind::Subscribe { counted, .. } = &mut entry.kind
        && let Some(count) = counted.get_mut(&header.group)
    {
        *count = next;
    }
    let complete = match end {
        Ending::More => return,
        Ending::Complete => true,
        Ending::Cut | Ending::Other(_) => false,
    };
    let item = Data::GroupEnd {
        group: header.group,
        complete,
    };
    hand(entry, item);
}

/// A publication's writer: once the node took it (`alias`), each object
/// out as its mode says. Over QUIC a stream-mode group is one stream, ended
/// (FIN) by `end` or by the first object of a newer group, and RESET when
/// the queue abandoned it (the node then ends it short for everyone); a
/// datagram-mode object is one datagram, dropped when the path will not
/// take it. Over the websocket each is one frame, and an abandoned group
/// a frame that says `Cut`.
async fn write(conn: Arc<Conn>, alias: oneshot::Receiver<Alias>, objects: Arc<Outbox>, mode: Mode) {
    let Ok(alias) = alias.await else {
        return;
    };
    let mut open: Option<(u64, Option<GroupStream>)> = None;
    loop {
        let out = tokio::select! {
            biased;
            _ = conn.closing() => return,
            out = objects.take() => out,
        };
        let Some(out) = out else {
            break;
        };
        let Object {
            group,
            object,
            body,
            end,
        } = match out {
            Out::Object(object) => object,
            Out::Cut(group) => {
                match (&conn.path, open.take_if(|(at, _)| *at == group)) {
                    #[cfg(not(feature = "browser"))]
                    (_, Some((_, Some(mut stream)))) => {
                        let _ = stream.reset(0u32.into());
                    }
                    (Path::Ws(frames), Some(_)) => {
                        let cut = WsFrame::Group {
                            header: GroupHeader { alias, group },
                            objects: Vec::new(),
                            end: Ending::Cut,
                        };
                        if !frames.group(&conn, cut).await {
                            return;
                        }
                    }
                    _ => {}
                }
                continue;
            }
        };
        match (&conn.path, mode) {
            #[cfg(not(feature = "browser"))]
            (Path::Quic(connection), Mode::Datagram) => {
                let mut datagram = abi::encode(&DatagramHeader {
                    alias,
                    group,
                    object,
                });
                datagram.extend(body);
                let sent = tokio::select! {
                    biased;
                    _ = conn.closing() => return,
                    sent = connection.send_datagram_wait(datagram.into()) => sent,
                };
                if sent.is_err() {
                    return;
                }
            }
            (Path::Ws(frames), Mode::Datagram) => {
                let header = DatagramHeader {
                    alias,
                    group,
                    object,
                };
                let datagram = WsFrame::Datagram {
                    header,
                    payload: body,
                };
                if !frames.datagram(&conn, datagram).await {
                    return;
                }
            }
            #[cfg(not(feature = "browser"))]
            (Path::Quic(connection), Mode::Stream) => {
                if open.as_ref().is_none_or(|(at, _)| *at != group) {
                    if let Some((_, Some(mut stream))) = open.take() {
                        let _ = stream.finish();
                    }
                    let header = abi::encode(&GroupHeader { alias, group });
                    let opened = match connection.open_uni().await {
                        Ok(mut stream) => stream.write_all(&header).await.ok().map(|_| stream),
                        Err(_) => return,
                    };
                    open = Some((group, opened));
                }
                let Some((_, Some(stream))) = open.as_mut() else {
                    continue;
                };
                if (!body.is_empty() || !end) && stream.write_all(&framed(body)).await.is_err() {
                    open = None;
                    continue;
                }
                if end {
                    let _ = stream.finish();
                    open = None;
                }
            }
            (Path::Ws(frames), Mode::Stream) => {
                let header = |group| GroupHeader { alias, group };
                if let Some((before, _)) = open.take_if(|(at, _)| *at != group) {
                    let ended = WsFrame::Group {
                        header: header(before),
                        objects: Vec::new(),
                        end: Ending::Complete,
                    };
                    if !frames.group(&conn, ended).await {
                        return;
                    }
                }
                let objects = match body.is_empty() && end {
                    true => Vec::new(),
                    false => vec![body],
                };
                let frame = WsFrame::Group {
                    header: header(group),
                    objects,
                    end: match end {
                        true => Ending::Complete,
                        false => Ending::More,
                    },
                };
                if !frames.group(&conn, frame).await {
                    return;
                }
                open = (!end).then_some((group, None));
            }
            (_, Mode::Other(_)) => return,
        }
    }
    #[cfg(not(feature = "browser"))]
    if let Some((_, Some(mut stream))) = open {
        let _ = stream.finish();
    }
}

/// QUIC to the node's live port at the host of its `/v1` address, its key
/// pinned, within [`QUIC_ANSWER`].
#[cfg(not(feature = "browser"))]
async fn quic<Silent: Future<Output = ()>>(
    endpoint: &str,
    port: u16,
    identity: &[u8],
    udp_is_silent: impl FnOnce() -> Silent,
) -> Result<(quinn::Endpoint, quinn::Connection), String> {
    let url = url::Url::parse(endpoint).map_err(|error| error.to_string())?;
    let host = url.host_str().ok_or("the node's address names no host")?;
    let host = host.trim_start_matches('[').trim_end_matches(']');
    let at = tokio::net::lookup_host((host, port))
        .await
        .map_err(|error| error.to_string())?
        .next()
        .ok_or("the node's host resolves to no address")?;
    let key: [u8; 32] = identity
        .try_into()
        .map_err(|_| "the node's identity is not an ed25519 key")?;
    let local: SocketAddr = match at {
        SocketAddr::V4(_) => (std::net::Ipv4Addr::UNSPECIFIED, 0).into(),
        SocketAddr::V6(_) => (std::net::Ipv6Addr::UNSPECIFIED, 0).into(),
    };
    let udp = quinn::Endpoint::client(local).map_err(|error| error.to_string())?;
    let connecting = udp
        .connect_with(client_config(key)?, at, SERVER_NAME)
        .map_err(|error| error.to_string())?;
    let connection = tokio::select! {
        biased;
        connection = connecting => connection.map_err(|error| error.to_string())?,
        () = udp_is_silent() => return Err("no QUIC answer".to_owned()),
    };
    Ok((udp, connection))
}

#[cfg(not(feature = "browser"))]
fn client_config(key: [u8; 32]) -> Result<quinn::ClientConfig, String> {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let pinned = Pinned {
        key,
        algorithms: provider.signature_verification_algorithms,
    };
    let mut crypto = rustls::ClientConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(|error| error.to_string())?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(pinned))
        .with_no_client_auth();
    crypto.alpn_protocols = vec![live_wire::ALPN.to_vec()];
    let crypto = quinn::crypto::rustls::QuicClientConfig::try_from(crypto)
        .map_err(|error| error.to_string())?;
    let mut config = quinn::ClientConfig::new(Arc::new(crypto));
    let mut transport = quinn::TransportConfig::default();
    transport.keep_alive_interval(Some(KEEP_ALIVE));
    transport.max_idle_timeout(Some(
        quinn::IdleTimeout::try_from(IDLE).expect("thirty seconds is a valid idle timeout"),
    ));
    config.transport_config(Arc::new(transport));
    Ok(config)
}

/// The node's certificate holds the key `/v1/status` named, and its
/// handshake is signed by it: the node's self-signed certificate is its
/// node key, as halo's are.
#[cfg(not(feature = "browser"))]
#[derive(Debug)]
struct Pinned {
    key: [u8; 32],
    algorithms: rustls::crypto::WebPkiSupportedAlgorithms,
}

#[cfg(not(feature = "browser"))]
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
#[cfg(not(feature = "browser"))]
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};

#[cfg(not(feature = "browser"))]
impl ServerCertVerifier for Pinned {
    fn verify_server_cert(
        &self,
        cert: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        let parsed = webpki::EndEntityCert::try_from(cert)
            .map_err(|error| rustls::Error::General(format!("the node's certificate: {error}")))?;
        let pinned = [ED25519_SPKI.as_slice(), &self.key].concat();
        match parsed.subject_public_key_info().as_ref() == pinned.as_slice() {
            true => Ok(ServerCertVerified::assertion()),
            false => Err(rustls::Error::General(
                "the node's certificate holds another key than its status names".into(),
            )),
        }
    }

    fn verify_tls12_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &rustls::DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Err(rustls::Error::General("live speaks only tls 1.3".into()))
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        signed: &rustls::DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(message, cert, signed, &self.algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        vec![rustls::SignatureScheme::ED25519]
    }
}

#[cfg(test)]
mod tests;
