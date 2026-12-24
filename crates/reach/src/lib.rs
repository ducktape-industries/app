//! How this device reaches a node from anywhere: per node, a halo on this device's own halo key, asking
//! the node's coordinators to introduce it until the link holds, and a way the client opens in this
//! process, each stream of which crosses to the node on the `ducktape/halo` lane.
use std::collections::HashMap;
use std::io;
use std::net::Ipv4Addr;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use commonware_codec::{Copying, DecodeExt as _};
use commonware_cryptography::Signer as _;
use commonware_cryptography::ed25519::{PrivateKey, PublicKey};
use commonware_runtime::{Runner as _, Supervisor as _, tokio as runtime};
use ducktape_locale::{Phrase, phrase};
pub use halo::Unmet;
use halo::{Class, Door, Halo, Lane, Seat, UNNUMBERED, Udp};
use node_seal::reach::{Access, Coordinator};
use noded_client::ways;
use noded_client::words::{Told, because, own, why};
use tokio::io::{AsyncRead, AsyncWrite, DuplexStream};
use tokio::sync::{Notify, mpsc, oneshot, watch};
use tokio::task::JoinSet;

const KEY: &str = "halo.key";
const KEY_BYTES: usize = 32;

const PIPED_BYTES: usize = 8 * 1024;

pub struct Node {
    pub base: String,
    pub access: Access,
    /// Each says why the node should take this device: the next is said once it turned one down.
    pub proofs: Vec<Vec<u8>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reaching {
    Seeking,
    Linked,
    Unmet(Vec<(String, Unmet)>),
    Unstarted(Phrase),
}

pub struct Reach {
    key: [u8; 32],
    named: AtomicU64,
    asked: mpsc::UnboundedSender<Asked>,
}

struct Bound {
    known: watch::Receiver<Node>,
    named: u64,
    opened: mpsc::UnboundedReceiver<Opening>,
    held: Held,
}

enum Asked {
    Reach(Box<Bound>, watch::Sender<Reaching>),
    Learn(Box<Node>),
    Again,
    Release(String),
}

type Opening = oneshot::Sender<io::Result<DuplexStream>>;

struct Ways(mpsc::UnboundedSender<Opening>);

impl ways::Opener for Ways {
    /// Asked again of the next halo where the one asked ends before it answers.
    fn open(&self) -> ways::Opened {
        let opens = self.0.clone();
        Box::pin(async move {
            loop {
                let (answer, answered) = oneshot::channel();
                let gone = |_| io::Error::other(Told(stopped()));
                opens.send(answer).map_err(gone)?;
                if let Ok(opened) = answered.await {
                    return Ok(Box::new(opened?) as Box<dyn ways::Carried>);
                }
            }
        })
    }
}

impl Reach {
    pub fn start(keys: &Path) -> io::Result<Reach> {
        let identity = identity(&keys.join(KEY))?;
        let key = identity.public_key();
        let key = key.as_ref().try_into().expect("an ed25519 key is 32 bytes");
        let (asked, heard) = mpsc::unbounded_channel();
        std::thread::Builder::new()
            .name("reach".to_owned())
            .spawn(move || {
                runtime::Runner::default().start(|context| reaching(context, identity, heard))
            })?;
        Ok(Reach {
            key,
            named: AtomicU64::new(0),
            asked,
        })
    }

    pub fn key(&self) -> [u8; 32] {
        self.key
    }

    pub fn reach(&self, node: Node) -> watch::Receiver<Reaching> {
        let (report, reported) = watch::channel(Reaching::Seeking);
        let named = self.named.fetch_add(1, Ordering::Relaxed) + 1;
        let (opens, opened) = mpsc::unbounded_channel();
        let opener: Arc<dyn ways::Opener> = Arc::new(Ways(opens));
        ways::hold(&node.base, opener.clone(), node.access.node);
        let base = node.base.clone();
        let (learned, known) = watch::channel(node);
        let held = Held {
            base,
            opener,
            learned,
            again: Arc::default(),
            task: None,
        };
        let bound = Bound {
            known,
            named,
            opened,
            held,
        };
        if let Err(mpsc::error::SendError(Asked::Reach(_, report))) =
            self.asked.send(Asked::Reach(Box::new(bound), report))
        {
            report.send_replace(Reaching::Unstarted(stopped()));
        }
        reported
    }

    /// What is new of a node reached now, its coordinators and this device's proofs: the link it is
    /// reached over stays.
    pub fn learn(&self, node: Node) {
        let _ = self.asked.send(Asked::Learn(Box::new(node)));
    }

    /// The app is back from the background, where its links may have ended unheard: each node whose
    /// link no longer carries is reached anew.
    pub fn again(&self) {
        let _ = self.asked.send(Asked::Again);
    }

    pub fn release(&self, base: &str) {
        ways::let_go(base);
        let _ = self.asked.send(Asked::Release(base.to_owned()));
    }
}

fn stopped() -> Phrase {
    phrase(
        "this device's reach has stopped",
        "이 기기의 연결 기능이 멈췄습니다",
    )
}

fn identity(path: &Path) -> io::Result<PrivateKey> {
    match std::fs::read(path) {
        Ok(seed) if seed.len() < KEY_BYTES => made(path),
        Ok(seed) => read(path, &seed),
        Err(error) if error.kind() == io::ErrorKind::NotFound => made(path),
        Err(error) => Err(error),
    }
}

fn made(path: &Path) -> io::Result<PrivateKey> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let seed: [u8; KEY_BYTES] = rand::random();
    noded_client::fs::atomic_write(path, &seed, true)?;
    read(path, &seed)
}

fn read(path: &Path, seed: &[u8]) -> io::Result<PrivateKey> {
    PrivateKey::decode(Copying(seed)).map_err(|_| {
        let at = path.display();
        let said = phrase(
            format!("{at} holds no halo key"),
            format!("{at}에 halo 키가 없습니다"),
        );
        io::Error::new(io::ErrorKind::InvalidData, Told(said))
    })
}

struct Held {
    base: String,
    opener: Arc<dyn ways::Opener>,
    learned: watch::Sender<Node>,
    again: Arc<Notify>,
    task: Option<tokio::task::JoinHandle<()>>,
}

impl Drop for Held {
    fn drop(&mut self) {
        ways::release(&self.base, &self.opener);
        if let Some(task) = &self.task {
            task.abort();
        }
    }
}

async fn reaching(
    context: runtime::Context,
    identity: PrivateKey,
    mut heard: mpsc::UnboundedReceiver<Asked>,
) {
    let mut held: HashMap<String, Held> = HashMap::new();
    while let Some(asked) = heard.recv().await {
        match asked {
            Asked::Reach(bound, report) => {
                let Bound {
                    known,
                    named,
                    opened,
                    held: mut reached,
                } = *bound;
                held.remove(&reached.base);
                let context = context.child("reach").with_attribute("node", named);
                let (identity, again) = (identity.clone(), reached.again.clone());
                let kept = kept(context, identity, known, opened, again, sockets, report);
                reached.task = Some(tokio::spawn(kept));
                held.insert(reached.base.clone(), reached);
            }
            Asked::Learn(node) => {
                if let Some(held) = held.get(&node.base) {
                    held.learned.send_replace(*node);
                }
            }
            Asked::Again => {
                for held in held.values() {
                    held.again.notify_one();
                }
            }
            Asked::Release(base) => {
                held.remove(&base);
            }
        }
    }
}

/// What a halo of this device links over: its socket, and the door that dials and is dialed by IPv6.
struct Sockets {
    udp: Udp,
    door: Option<Door>,
}

fn sockets() -> io::Result<Sockets> {
    let udp = std::net::UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?;
    let door = halo::door::beside(udp.local_addr()?)?;
    Ok(Sockets {
        udp: udp.into(),
        door: door.map(Door::from),
    })
}

/// The one lane this device opens, by its name: a node tells the number it goes by there. A halo
/// opens no lane its own table does not list.
fn lane() -> Lane {
    Lane {
        name: halo_lane::LANE.to_owned(),
        id: UNNUMBERED,
        cap: Class::Client,
        enabled: true,
        pinned: false,
        since: 0,
    }
}

type Started = (Arc<Halo>, PublicKey);

/// Reaches one node for as long as it is held: by another halo on a socket of its own once the one
/// before lost its socket, which a system may take back while the app sleeps, was turned down with
/// another proof left to say, or no longer carries when asked `again`.
async fn kept(
    context: runtime::Context,
    identity: PrivateKey,
    mut known: watch::Receiver<Node>,
    mut opened: mpsc::UnboundedReceiver<Opening>,
    again: Arc<Notify>,
    sockets: impl Fn() -> io::Result<Sockets>,
    report: watch::Sender<Reaching>,
) {
    let (latest, learned) = (known.clone(), known.clone());
    let mut turn = 0_u64;
    let mut another = move || {
        turn += 1;
        let context = context.child("halo").with_attribute("turn", turn);
        sockets().and_then(|on| started(&context, &identity, &latest.borrow(), on))
    };
    let mut nth = 0;
    let mut begun = another();
    loop {
        let (halo, node) = match begun {
            Ok(started) => started,
            Err(error) => {
                report.send_replace(Reaching::Unstarted(why(&error)));
                return;
            }
        };
        let next = tokio::select! {
            () = halo.endpoint_lost() => {
                tracing::warn!("the halo that reaches a node lost its socket");
                None
            }
            () = accepting(&mut opened, &halo, &node, &report) => return,
            () = tended(&halo, &node, &mut known, &mut nth, &report) => None,
            next = followed(&again, &halo, &node, &learned, &report, &mut another) => {
                nth = 0;
                Some(next)
            }
        };
        report.send_replace(Reaching::Seeking);
        begun = next.unwrap_or_else(&mut another);
    }
}

/// The halo that follows `halo` once the app is back from the background and `halo` no longer
/// carries. Whether it does is asked of the link itself, since a process a call kept awake never
/// lost it: another halo sets out at once and is let go when the node answers over the first. That
/// the other does not link says nothing of the first.
async fn followed(
    again: &Notify,
    halo: &Halo,
    node: &PublicKey,
    known: &watch::Receiver<Node>,
    report: &watch::Sender<Reaching>,
    another: &mut impl FnMut() -> io::Result<Started>,
) -> io::Result<Started> {
    loop {
        again.notified().await;
        let next = another()?;
        let linked = *report.borrow() == Reaching::Linked;
        if !linked {
            return Ok(next);
        }
        asking(&next.0, &next.1, &known.borrow(), 0);
        let carries = tokio::select! {
            carries = carries(halo, node) => carries,
            () = next.0.linked(&next.1) => false,
        };
        if !carries {
            return Ok(next);
        }
    }
}

/// Whether the node answers a stream asked for over its link: one it refuses came back over it too.
async fn carries(halo: &Halo, node: &PublicKey) -> bool {
    let plane = halo.plane();
    let stream = plane.open(halo_lane::LANE, node, Class::Client, &[]);
    match stream.await {
        Ok(_) => true,
        Err(error) => matches!(
            error,
            halo::Error::Refused { .. } | halo::Error::Untold { .. }
        ),
    }
}

fn started(
    context: &runtime::Context,
    identity: &PrivateKey,
    node: &Node,
    on: Sockets,
) -> io::Result<Started> {
    let key = PublicKey::decode(Copying(node.access.node.as_slice())).map_err(|_| {
        let said = phrase(
            "access info names no node key",
            "접속 정보에 노드 키가 없습니다",
        );
        io::Error::new(io::ErrorKind::InvalidData, Told(said))
    })?;
    let config = halo::Config {
        egress_bytes_per_sec: None,
        udp: on.udp,
        door: on.door,
        connections: Arc::default(),
        reach: halo::Https::shared(),
        queues: halo::Queues::default(),
        admission: None,
        lanes: Some(vec![lane()]),
    };
    let halo = Halo::start(context, identity.clone(), config).map_err(io::Error::other)?;
    halo.peer([Seat {
        key: key.clone(),
        halo: None,
        https: None,
        validator: false,
    }]);
    Ok((Arc::new(halo), key))
}

fn seats(coordinators: &[Coordinator]) -> Vec<Seat> {
    coordinators
        .iter()
        .filter_map(|coordinator| {
            Some(Seat {
                key: PublicKey::decode(Copying(coordinator.key.as_slice())).ok()?,
                halo: Some(coordinator.at.clone()),
                https: None,
                validator: false,
            })
        })
        .collect()
}

/// Has `node`'s coordinators introduce this device by its `nth` proof until their link holds, and
/// again once it ends. Returns where another halo is to ask afresh: by the next proof, or by what
/// was learned while no link held.
async fn tended(
    halo: &Halo,
    node: &PublicKey,
    known: &mut watch::Receiver<Node>,
    nth: &mut usize,
    report: &watch::Sender<Reaching>,
) {
    loop {
        let asking = asking(halo, node, &known.borrow_and_update(), *nth);
        tokio::select! {
            linked = met(halo, node, &asking, report) => {
                if !linked {
                    *nth += 1;
                    return;
                }
            }
            Ok(()) = known.changed() => {
                *nth = 0;
                return;
            }
        }
        halo.coordinate(Vec::new());
        let mut coordinators = asking.coordinators;
        loop {
            tokio::select! {
                () = halo.unlinked(node) => break,
                () = met_again(halo, node, &coordinators, report) => {}
                Ok(()) = known.changed() => {
                    *nth = 0;
                    let learned = known.borrow_and_update();
                    halo.prove(node, learned.proofs.first().cloned());
                    coordinators.clone_from(&learned.access.coordinators);
                }
            }
            halo.coordinate(Vec::new());
        }
        report.send_replace(Reaching::Seeking);
    }
}

struct Asking {
    coordinators: Vec<Coordinator>,
    another_proof: bool,
}

fn asking(halo: &Halo, node: &PublicKey, known: &Node, nth: usize) -> Asking {
    halo.prove(node, known.proofs.get(nth).cloned());
    halo.coordinate(seats(&known.access.coordinators));
    Asking {
        coordinators: known.access.coordinators.clone(),
        another_proof: nth + 1 < known.proofs.len(),
    }
}

/// True once linked; false once the node turned this device down with another proof left to say.
async fn met(
    halo: &Halo,
    node: &PublicKey,
    asking: &Asking,
    report: &watch::Sender<Reaching>,
) -> bool {
    let at = |key: &PublicKey| {
        let named = (asking.coordinators)
            .iter()
            .find(|listed| listed.key == key.as_ref());
        named.map_or_else(|| key.to_string(), |listed| listed.at.clone())
    };
    loop {
        let mut changes = halo.link_changes(node);
        changes.borrow_and_update();
        let Err(unmet) = halo.sought(node).await else {
            return true;
        };
        let declined = unmet.iter().any(|(_, step)| *step == Unmet::Declined);
        if declined && asking.another_proof {
            return false;
        }
        let named = unmet.iter().map(|(key, step)| (at(key), *step));
        report.send_replace(Reaching::Unmet(named.collect()));
        let _ = changes.changed().await;
    }
}

async fn met_again(
    halo: &Halo,
    node: &PublicKey,
    coordinators: &[Coordinator],
    report: &watch::Sender<Reaching>,
) {
    let mut strayed = std::pin::pin!(halo.strayed(node));
    tokio::select! {
        biased;
        () = &mut strayed => {}
        () = std::future::ready(()) => {
            report.send_if_modified(|now| {
                std::mem::replace(now, Reaching::Linked) != Reaching::Linked
            });
            strayed.await;
        }
    }
    report.send_replace(Reaching::Seeking);
    halo.coordinate(seats(coordinators));
    loop {
        let mut changes = halo.link_changes(node);
        changes.borrow_and_update();
        if halo.sought(node).await.is_ok() {
            return;
        }
        let _ = changes.changed().await;
    }
}

/// Opens each stream asked for on `halo`, and ends every one with it: none is left waiting on a halo
/// another has followed.
async fn accepting(
    opened: &mut mpsc::UnboundedReceiver<Opening>,
    halo: &Arc<Halo>,
    node: &PublicKey,
    report: &watch::Sender<Reaching>,
) {
    let mut streams = JoinSet::new();
    loop {
        tokio::select! {
            Some(answer) = opened.recv() => {
                streams.spawn(carried(answer, halo.clone(), node.clone(), report.subscribe()));
            }
            Some(_) = streams.join_next() => {}
            else => return,
        }
    }
}

/// Answers with a stream once the node is reported linked, and with a refusal once it is reported
/// out of reach: a proof turned down with another left to say is reported as neither.
async fn carried(
    mut answer: Opening,
    halo: Arc<Halo>,
    node: PublicKey,
    mut reported: watch::Receiver<Reaching>,
) {
    let stream = async {
        let settled = reported.wait_for(|now| *now != Reaching::Seeking);
        let linked = settled.await.is_ok_and(|now| *now == Reaching::Linked);
        if !linked {
            return Err(unlinked());
        }
        let plane = halo.plane();
        let stream = plane.open(halo_lane::LANE, &node, Class::Client, &[]);
        stream.await.map_err(|error| untaken(&own(error)))
    };
    let opened = tokio::select! {
        opened = stream => opened,
        () = answer.closed() => return,
    };
    let stream = match opened {
        Ok(stream) => stream,
        Err(said) => {
            let error = io::Error::new(io::ErrorKind::NotConnected, Told(said));
            let _ = answer.send(Err(error));
            return;
        }
    };
    let (near, far) = tokio::io::duplex(PIPED_BYTES);
    let taken = answer.send(Ok(near)).is_ok();
    if taken {
        piped(far, stream).await;
    }
}

fn unlinked() -> Phrase {
    phrase(
        "no link to the node opened over halo",
        "halo로 노드에 연결하지 못했습니다",
    )
}

fn untaken(why: &Phrase) -> Phrase {
    because(
        "no stream opened over the link to the node",
        "노드와 이어진 연결에서 통로가 열리지 않았습니다",
        why,
    )
}

async fn piped<L: AsyncRead + AsyncWrite + Unpin, S: AsyncRead + AsyncWrite>(
    mut local: L,
    stream: S,
) {
    let mut stream = Box::pin(stream);
    if let Err(error) = tokio::io::copy_bidirectional(&mut local, &mut stream).await {
        tracing::debug!(%error, "a connection to the node over halo ended with an error");
    }
}

#[cfg(test)]
mod tests;
