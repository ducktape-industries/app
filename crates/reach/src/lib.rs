//! How this device reaches a node from anywhere: a halo on its own key, introduced by the node's
//! coordinators, and a way the client opens in this process, each stream of it crossing on the
//! `ducktape/halo` lane; and the network's other computers, by a halo beside that one (`computers`).

#[macro_use(phrase)]
extern crate ducktape_locale as _;

mod computers;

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
use ducktape_locale::Phrase;
pub use halo::Unmet;
use halo::{Class, Door, Halo, Lane, Seat, UNNUMBERED, Udp};
use node_seal::reach::{Access, Coordinator};
use noded_client::wire::LaneCall;
use noded_client::words::{Told, own, why};
use noded_client::{LaneSaid, ways};
use tokio::io::{AsyncRead, AsyncWrite, DuplexStream};
use tokio::sync::{Notify, mpsc, oneshot, watch};
use tokio::task::JoinSet;

pub use computers::Proving;
use computers::{Calling, Computers};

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
    /// Nothing answered while this device had no way out, which says nothing of what was asked. It stands until the
    /// node is heard of or the way is looked for anew ([`Reach::links_may_have_ended`]).
    Offline,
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
    Call(String, Box<Calling>),
    Learn(Box<Node>),
    Again,
    Release(String),
}

type Opening = oneshot::Sender<io::Result<DuplexStream>>;

struct Ways {
    opens: mpsc::UnboundedSender<Opening>,
    reported: watch::Receiver<Reaching>,
}

impl ways::Opener for Ways {
    /// Asked again of the next halo where the one asked ends before it answers.
    fn open(&self) -> ways::Opened {
        let opens = self.opens.clone();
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

    /// A reach that is over has no link again.
    fn links(&self, stands: bool) -> ways::Links {
        let mut reported = self.reported.clone();
        Box::pin(async move {
            let is_so = |now: &Reaching| (*now == Reaching::Linked) == stands;
            let is_over = reported.wait_for(is_so).await.is_err();
            if is_over && stands {
                std::future::pending::<()>().await;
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
                runtime::Runner::default()
                    .start(|context| reaching(context, identity, heard, sockets))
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
        let opener: Arc<dyn ways::Opener> = Arc::new(Ways {
            opens,
            reported: reported.clone(),
        });
        ways::hold(&node.base, opener.clone(), node.access.node);
        let base = node.base.clone();
        let (learned, known) = watch::channel(node);
        let held = Held {
            base,
            opener,
            learned,
            again: Arc::default(),
            task: None,
            computers: None,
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

    pub async fn lane_said_over_its_own_link(
        &self,
        base: &str,
        call: LaneCall,
        proving: Proving,
    ) -> Option<mpsc::Receiver<LaneSaid>> {
        let (tells_if_linked, answered) = oneshot::channel();
        let calling = Calling {
            call,
            proving,
            tells_if_linked,
        };
        let asked = Asked::Call(base.to_owned(), Box::new(calling));
        self.asked.send(asked).ok()?;
        answered.await.ok()
    }

    /// What is new of a node reached now, its coordinators and this device's proofs: the link it is
    /// reached over stays.
    pub fn learn(&self, node: Node) {
        let _ = self.asked.send(Asked::Learn(Box::new(node)));
    }

    pub fn links_may_have_ended(&self) {
        let _ = self.asked.send(Asked::Again);
    }

    pub fn release(&self, base: &str) {
        ways::let_go(base);
        let _ = self.asked.send(Asked::Release(base.to_owned()));
    }
}

fn stopped() -> Phrase {
    phrase!(this_devices_reach_has_stopped)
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
        let said = phrase!(at_holds_no_halo_key, at);
        io::Error::new(io::ErrorKind::InvalidData, Told(said))
    })
}

struct Held {
    base: String,
    opener: Arc<dyn ways::Opener>,
    learned: watch::Sender<Node>,
    again: Arc<Notify>,
    task: Option<tokio::task::JoinHandle<()>>,
    computers: Option<Computers>,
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
    sockets: impl Fn() -> io::Result<Sockets> + Clone + Send + 'static,
) {
    let mut held: HashMap<String, Held> = HashMap::new();
    let mut turn = 0_u64;
    while let Some(asked) = heard.recv().await {
        match asked {
            Asked::Reach(bound, report) => {
                let Bound {
                    known,
                    named,
                    opened,
                    held: mut reached,
                } = *bound;
                let before = held.remove(&reached.base);
                let computers = before.and_then(|mut before| before.computers.take());
                reached.computers = computers.filter(|computers| computers.are_of(&known.borrow()));
                let context = context.child("reach").with_attribute("node", named);
                let (identity, again) = (identity.clone(), reached.again.clone());
                let on = sockets.clone();
                let kept = kept(context, identity, known, opened, again, on, report);
                reached.task = Some(tokio::spawn(kept));
                held.insert(reached.base.clone(), reached);
            }
            Asked::Call(base, calling) => {
                let Some(held) = held.get_mut(&base) else {
                    continue;
                };
                let node = held.learned.borrow();
                let is_the_node_itself = calling.call.node == node.access.node;
                if is_the_node_itself {
                    continue;
                }
                let have_a_socket = held
                    .computers
                    .as_ref()
                    .is_some_and(Computers::have_a_socket);
                if !have_a_socket {
                    turn += 1;
                    let context = context.child("computers").with_attribute("turn", turn);
                    let halo = sockets().and_then(|on| halo_on(&context, &identity, on, None));
                    held.computers = match halo {
                        Ok(halo) => Some(Computers::over(halo, &node)),
                        Err(error) => {
                            tracing::warn!(%error, "this device links to no computer but its node");
                            None
                        }
                    };
                }
                if let Some(computers) = &held.computers {
                    computers.call(*calling, &node);
                }
            }
            Asked::Learn(node) => {
                if let Some(held) = held.get_mut(&node.base) {
                    held.computers.take_if(|computers| !computers.are_of(&node));
                    held.learned.send_replace(*node);
                }
            }
            Asked::Again => {
                for held in held.values_mut() {
                    held.computers = None;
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

fn lane_numbered_by_its_far_end(name: &str) -> Lane {
    Lane {
        name: name.to_owned(),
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
/// lost it: another halo sets out at once and is let go when the node answers over the first. The
/// other takes its place once it is linked and the first fell silent. That it links says nothing of
/// the first, whose answer may be the slower one, and neither does that it does not.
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
        let silent = async {
            next.0.linked(&next.1).await;
            halo.strayed(node).await;
        };
        let carries = tokio::select! {
            carries = carries(halo, node) => carries,
            () = silent => false,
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
        let said = phrase!(access_info_names_no_node);
        io::Error::new(io::ErrorKind::InvalidData, Told(said))
    })?;
    let lanes = vec![lane_numbered_by_its_far_end(halo_lane::LANE)];
    let halo = halo_on(context, identity, on, Some(lanes))?;
    halo.peer([reached_where_coordinators_say(key.clone())]);
    Ok((Arc::new(halo), key))
}

fn halo_on(
    context: &runtime::Context,
    identity: &PrivateKey,
    on: Sockets,
    lanes: Option<Vec<Lane>>,
) -> io::Result<Halo> {
    let config = halo::Config {
        egress_bytes_per_sec: None,
        udp: on.udp,
        door: on.door,
        connections: Arc::default(),
        reach: halo::Https::shared(),
        queues: halo::Queues::default(),
        admission: None,
        lanes,
    };
    Halo::start(context, identity.clone(), config).map_err(io::Error::other)
}

fn reached_where_coordinators_say(key: PublicKey) -> Seat {
    Seat {
        key,
        halo: None,
        https: None,
        validator: false,
    }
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
        let began_offline = noded_client::is_offline();
        let Err(unmet) = halo.sought(node).await else {
            return true;
        };
        let declined = unmet.iter().any(|(_, step)| *step == Unmet::Declined);
        if declined && asking.another_proof {
            return false;
        }
        let named = unmet.iter().map(|(key, step)| (at(key), *step));
        let was_offline = began_offline || noded_client::is_offline();
        report.send_replace(came_to(named.collect(), was_offline));
        let _ = changes.changed().await;
    }
}

fn came_to(steps: Vec<(String, Unmet)>, was_offline: bool) -> Reaching {
    let is_unanswered = steps.iter().all(|(_, step)| *step == Unmet::Unreached);
    match was_offline && !steps.is_empty() && is_unanswered {
        true => Reaching::Offline,
        false => Reaching::Unmet(steps),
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
    phrase!(no_link_to_node_opened)
}

fn untaken(why: &Phrase) -> Phrase {
    phrase!(no_stream_opened_over_link, why)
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

ducktape_locale::sentences!();
