//! How this device reaches a node from anywhere: per node, a halo on this device's own halo key under
//! the node's chain, asking the node's coordinators to introduce it until the link holds, and a Unix
//! socket whose every connection crosses to the node on the `ducktape/halo` lane (`ways::hold`).
use std::collections::HashMap;
use std::io::{self, Write as _};
use std::net::Ipv4Addr;
use std::os::unix::fs::{OpenOptionsExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use commonware_codec::DecodeExt as _;
use commonware_cryptography::Signer as _;
use commonware_cryptography::ed25519::{PrivateKey, PublicKey};
use commonware_runtime::{Runner as _, Supervisor as _, tokio as runtime};
pub use halo::Unmet;
use halo::{Class, Halo, Seat};
use node_seal::reach::{Access, Coordinator};
use noded_client::ways;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::UnixListener;
use tokio::sync::{mpsc, watch};

const KEY: &str = "halo.key";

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
    Unstarted(String),
}

pub struct Reach {
    key: [u8; 32],
    sockets: PathBuf,
    named: AtomicU64,
    asked: mpsc::UnboundedSender<Asked>,
}

struct Bound {
    node: Node,
    named: u64,
    listener: std::os::unix::net::UnixListener,
    held: Held,
}

enum Asked {
    Reach(Box<Bound>, watch::Sender<Reaching>),
    Release(String),
}

impl Reach {
    pub fn start(keys: &Path, sockets: &Path) -> io::Result<Reach> {
        let identity = identity(&keys.join(KEY))?;
        let key = identity.public_key();
        let key = key.as_ref().try_into().expect("an ed25519 key is 32 bytes");
        std::fs::create_dir_all(sockets)?;
        let (asked, heard) = mpsc::unbounded_channel();
        std::thread::Builder::new()
            .name("reach".to_owned())
            .spawn(move || {
                runtime::Runner::default().start(|context| reaching(context, identity, heard))
            })?;
        Ok(Reach {
            key,
            sockets: sockets.to_owned(),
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
        let socket = self.sockets.join(format!("{named}.sock"));
        let listener = match bound(&socket) {
            Ok(listener) => listener,
            Err(error) => {
                report.send_replace(Reaching::Unstarted(error.to_string()));
                return reported;
            }
        };
        ways::hold(&node.base, socket.clone());
        let held = Held {
            base: node.base.clone(),
            socket,
            tasks: Vec::new(),
        };
        let bound = Bound {
            node,
            named,
            listener,
            held,
        };
        if let Err(mpsc::error::SendError(Asked::Reach(_, report))) =
            self.asked.send(Asked::Reach(Box::new(bound), report))
        {
            let stopped = "this device's reach has stopped".to_owned();
            report.send_replace(Reaching::Unstarted(stopped));
        }
        reported
    }

    pub fn release(&self, base: &str) {
        let _ = self.asked.send(Asked::Release(base.to_owned()));
    }
}

fn identity(path: &Path) -> io::Result<PrivateKey> {
    match std::fs::read(path) {
        Ok(seed) => PrivateKey::decode(seed.as_slice()).map_err(|_| {
            let said = format!("{} holds no halo key", path.display());
            io::Error::new(io::ErrorKind::InvalidData, said)
        }),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            if let Some(folder) = path.parent() {
                std::fs::create_dir_all(folder)?;
            }
            let seed: [u8; 32] = rand::random();
            let mut file = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(path)?;
            file.write_all(&seed)?;
            identity(path)
        }
        Err(error) => Err(error),
    }
}

struct Held {
    base: String,
    socket: PathBuf,
    tasks: Vec<tokio::task::JoinHandle<()>>,
}

impl Drop for Held {
    fn drop(&mut self) {
        ways::release(&self.base, &self.socket);
        for task in &self.tasks {
            task.abort();
        }
        let _ = std::fs::remove_file(&self.socket);
    }
}

fn bound(socket: &Path) -> io::Result<std::os::unix::net::UnixListener> {
    match std::fs::remove_file(socket) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    let listener = std::os::unix::net::UnixListener::bind(socket)?;
    std::fs::set_permissions(socket, std::fs::Permissions::from_mode(0o600))?;
    listener.set_nonblocking(true)?;
    Ok(listener)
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
                match reached(&context, &identity, *bound, report.clone()) {
                    Ok(reached) => {
                        held.insert(base, reached);
                    }
                    Err(error) => {
                        report.send_replace(Reaching::Unstarted(error.to_string()));
                    }
                }
            }
            Asked::Release(base) => {
                held.remove(&base);
            }
        }
    }
}

fn reached(
    context: &runtime::Context,
    identity: &PrivateKey,
    bound: Bound,
    report: watch::Sender<Reaching>,
) -> io::Result<Held> {
    let Bound {
        node,
        listener,
        mut held,
        ..
    } = bound;
    let key = PublicKey::decode(node.access.node.as_slice())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "access info names no node key"))?;
    let udp = std::net::UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?;
    let config = halo::Config {
        chain: node.access.chain.clone(),
        egress_bytes_per_sec: None,
        udp: udp.into(),
        reach: halo::Https::shared(),
        queues: halo::Queues::default(),
        admission: None,
    };
    let halo = Halo::start(context, identity.clone(), config).map_err(io::Error::other)?;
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
    let listener = UnixListener::from_std(listener)?;
    held.tasks = vec![
        tokio::spawn(accepting(listener, halo.clone(), key.clone())),
        tokio::spawn(tended(halo, key, coordinators, report)),
    ];
    Ok(held)
}

fn seats(coordinators: &[Coordinator]) -> Vec<Seat> {
    coordinators
        .iter()
        .filter_map(|coordinator| {
            Some(Seat {
                key: PublicKey::decode(coordinator.key.as_slice()).ok()?,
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

async fn accepting(listener: UnixListener, halo: Arc<Halo>, node: PublicKey) {
    while let Ok((local, _)) = listener.accept().await {
        let halo = halo.clone();
        let node = node.clone();
        tokio::spawn(async move {
            let opened = async {
                halo.sought(&node).await.ok()?;
                let plane = halo.plane();
                plane
                    .open(halo_lane::LANE, &node, Class::Client, &[])
                    .await
                    .ok()
            };
            piped(local, opened).await;
        });
    }
}

async fn piped<L: AsyncRead + AsyncWrite + Unpin, S: AsyncRead + AsyncWrite>(
    mut local: L,
    opened: impl Future<Output = Option<S>>,
) {
    let Some(stream) = opened.await else {
        return;
    };
    let mut stream = Box::pin(stream);
    if let Err(error) = tokio::io::copy_bidirectional(&mut local, &mut stream).await {
        tracing::debug!(%error, "a connection to the node over halo ended with an error");
    }
}

#[cfg(test)]
mod tests;
