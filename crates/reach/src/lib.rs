//! How this device reaches a node from anywhere: per node, a halo on this device's own halo key under
//! the node's chain, asking the node's coordinators to introduce it until the link holds, and a way the
//! client opens in this process, each stream of which crosses to the node on the `ducktape/halo` lane.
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
use halo::{Class, Halo, Lane, Seat, UNNUMBERED, Udp};
use node_seal::reach::{Access, Coordinator};
use noded_client::ways;
use noded_client::words::{Told, why};
use tokio::io::{AsyncRead, AsyncWrite, DuplexStream};
use tokio::sync::{mpsc, oneshot, watch};

const KEY: &str = "halo.key";
const KEY_BYTES: usize = 32;

const PIPED_BYTES: usize = 8 * 1024;

pub struct Node {
    pub base: String,
    pub access: Access,
    pub proof: Option<Vec<u8>>,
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
    node: Node,
    named: u64,
    opened: mpsc::UnboundedReceiver<Opening>,
    held: Held,
}

enum Asked {
    Reach(Box<Bound>, watch::Sender<Reaching>),
    Release(String),
}

type Opening = oneshot::Sender<io::Result<DuplexStream>>;

struct Ways(mpsc::UnboundedSender<Opening>);

impl ways::Opener for Ways {
    fn open(&self) -> ways::Opened {
        let (answer, answered) = oneshot::channel();
        let _ = self.0.send(answer);
        Box::pin(async move {
            let gone = |_| io::Error::other(Told(stopped()));
            let stream = answered.await.map_err(gone)??;
            Ok(Box::new(stream) as Box<dyn ways::Carried>)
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
        let held = Held {
            base: node.base.clone(),
            opener,
            tasks: Vec::new(),
        };
        let bound = Bound {
            node,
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
    tasks: Vec<tokio::task::JoinHandle<()>>,
}

impl Drop for Held {
    fn drop(&mut self) {
        ways::release(&self.base, &self.opener);
        for task in &self.tasks {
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
                held.remove(&bound.node.base);
                let context = context.child("reach").with_attribute("node", bound.named);
                let base = bound.node.base.clone();
                let reached = socket()
                    .and_then(|udp| reached(&context, &identity, *bound, udp, report.clone()));
                match reached {
                    Ok(reached) => {
                        held.insert(base, reached);
                    }
                    Err(error) => {
                        report.send_replace(Reaching::Unstarted(why(&error)));
                    }
                }
            }
            Asked::Release(base) => {
                held.remove(&base);
            }
        }
    }
}

fn socket() -> io::Result<Udp> {
    Ok(std::net::UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?.into())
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

fn reached(
    context: &runtime::Context,
    identity: &PrivateKey,
    bound: Bound,
    udp: Udp,
    report: watch::Sender<Reaching>,
) -> io::Result<Held> {
    let Bound {
        node,
        opened,
        mut held,
        ..
    } = bound;
    let key = PublicKey::decode(Copying(node.access.node.as_slice())).map_err(|_| {
        let said = phrase(
            "access info names no node key",
            "접속 정보에 노드 키가 없습니다",
        );
        io::Error::new(io::ErrorKind::InvalidData, Told(said))
    })?;
    let config = halo::Config {
        chain: node.access.chain.clone(),
        egress_bytes_per_sec: None,
        udp,
        reach: halo::Https::shared(),
        queues: halo::Queues::default(),
        admission: None,
    };
    let halo = Halo::start(context, identity.clone(), config).map_err(io::Error::other)?;
    halo.plane().lanes(vec![lane()]);
    let halo = Arc::new(halo);
    halo.peer([Seat {
        key: key.clone(),
        halo: None,
        https: None,
        validator: false,
    }]);
    halo.prove(&key, node.proof);
    let coordinators = node.access.coordinators;
    halo.coordinate(seats(&coordinators));
    held.tasks = vec![
        tokio::spawn(accepting(opened, halo.clone(), key.clone())),
        tokio::spawn(tended(halo, key, coordinators, report)),
    ];
    Ok(held)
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

async fn tended(
    halo: Arc<Halo>,
    node: PublicKey,
    coordinators: Vec<Coordinator>,
    report: watch::Sender<Reaching>,
) {
    let at = |key: &PublicKey| {
        let named = coordinators
            .iter()
            .find(|listed| listed.key == key.as_ref());
        named.map_or_else(|| key.to_string(), |listed| listed.at.clone())
    };
    loop {
        let mut changes = halo.link_changes(&node);
        changes.borrow_and_update();
        match halo.sought(&node).await {
            Ok(()) => {
                report.send_replace(Reaching::Linked);
                halo.coordinate(Vec::new());
                halo.unlinked(&node).await;
                report.send_replace(Reaching::Seeking);
                halo.coordinate(seats(&coordinators));
            }
            Err(unmet) => {
                let named = unmet.iter().map(|(key, step)| (at(key), *step));
                report.send_replace(Reaching::Unmet(named.collect()));
                if changes.changed().await.is_err() {
                    return;
                }
            }
        }
    }
}

async fn accepting(mut opened: mpsc::UnboundedReceiver<Opening>, halo: Arc<Halo>, node: PublicKey) {
    while let Some(mut answer) = opened.recv().await {
        let halo = halo.clone();
        let node = node.clone();
        tokio::spawn(async move {
            let stream = async {
                halo.sought(&node).await.ok()?;
                let plane = halo.plane();
                plane
                    .open(halo_lane::LANE, &node, Class::Client, &[])
                    .await
                    .ok()
            };
            let opened = tokio::select! {
                opened = stream => opened,
                () = answer.closed() => return,
            };
            let Some(stream) = opened else {
                let said = Told(phrase(
                    "no stream to the node opened over halo",
                    "halo로 노드에 연결하지 못했습니다",
                ));
                let _ = answer.send(Err(io::Error::new(io::ErrorKind::NotConnected, said)));
                return;
            };
            let (near, far) = tokio::io::duplex(PIPED_BYTES);
            let taken = answer.send(Ok(near)).is_ok();
            if taken {
                piped(far, stream).await;
            }
        });
    }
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
