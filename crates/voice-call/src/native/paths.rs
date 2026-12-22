//! The local ends a call answers from: a UDP socket on each address a route to one of the answer's
//! candidates leaves from, and a TCP connection to each candidate that takes one (RFC 6544, every
//! packet after its length as RFC 4571 frames it), so a network that passes no UDP carries it too.
//! Sending never waits: what an end has no room for is lost, as a datagram is.
use std::collections::BTreeSet;
use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::Arc;

use str0m::net::{DatagramSend, Protocol, TcpType, Transmit};
use str0m::{Candidate, Rtc};
use tokio::io::{AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _};
use tokio::net::{TcpStream, UdpSocket};
use tokio::sync::mpsc;
use tokio::task::AbortHandle;

use super::PACKET_SAMPLES;
use crate::Refused;

const DATAGRAM_BYTES: usize = 2000;
/// A second of the call's sound.
const QUEUED: usize = (48_000 / PACKET_SAMPLES) as usize;

/// Where the peer says it answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Remote {
    Udp(SocketAddr),
    Tcp(SocketAddr),
}

/// The candidates of an answer this side can call, each once.
pub(super) fn remotes(sdp: &str) -> Vec<Remote> {
    let mut found: Vec<Remote> = Vec::new();
    let candidates = sdp
        .lines()
        .filter_map(|line| line.trim().strip_prefix("a=candidate:"));
    for remote in candidates.filter_map(remote) {
        if !found.contains(&remote) {
            found.push(remote);
        }
    }
    found
}

fn remote(candidate: &str) -> Option<Remote> {
    let fields: Vec<&str> = candidate.split_whitespace().collect();
    let ip: IpAddr = fields.get(4)?.parse().ok()?;
    let port: u16 = fields.get(5)?.parse().ok()?;
    let at = SocketAddr::new(ip, port);
    let takes = fields.windows(2).find(|pair| pair[0] == "tcptype");
    let calls_us = takes.is_some_and(|pair| pair[1] != "passive");
    match fields.get(2)?.to_ascii_lowercase().as_str() {
        "udp" => Some(Remote::Udp(at)),
        "tcp" if !calls_us => Some(Remote::Tcp(at)),
        _ => None,
    }
}

pub(super) struct Packet {
    pub(super) proto: Protocol,
    pub(super) source: SocketAddr,
    pub(super) destination: SocketAddr,
    pub(super) contents: Vec<u8>,
}

/// What a socket's own task says.
pub(super) enum Told {
    Packet(Packet),
    Opened(TcpStream, SocketAddr),
    Ended(Protocol, SocketAddr),
}

struct Task(AbortHandle);

impl Task {
    fn of(task: impl Future<Output = ()> + Send + 'static) -> Self {
        Self(tokio::spawn(task).abort_handle())
    }
}

impl Drop for Task {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// A connection's packets on their way out, written by a task of its own and at most [`QUEUED`]
/// waiting for it, so a peer that takes nothing holds up no one.
struct Writes {
    queue: mpsc::Sender<DatagramSend>,
    _task: Task,
}

impl Writes {
    fn on(
        mut connection: impl AsyncWrite + Unpin + Send + 'static,
        ended: impl Future<Output = ()> + Send + 'static,
    ) -> Self {
        let (queue, mut queued) = mpsc::channel::<DatagramSend>(QUEUED);
        let _task = Task::of(async move {
            while let Some(packet) = queued.recv().await {
                if write(&mut connection, &packet).await.is_err() {
                    return ended.await;
                }
            }
        });
        Self { queue, _task }
    }

    fn send(&self, packet: DatagramSend) {
        let _ = self.queue.try_send(packet);
    }
}

struct Udp {
    socket: Arc<UdpSocket>,
    candidate: Candidate,
    _reads: Task,
}

struct Tcp {
    remote: SocketAddr,
    writes: Writes,
    candidate: Candidate,
    _reads: Task,
}

pub(super) struct Paths {
    remotes: Vec<Remote>,
    udp: Vec<Udp>,
    tcp: Vec<Tcp>,
    dials: Vec<Task>,
    tell: mpsc::Sender<Told>,
    told: mpsc::Receiver<Told>,
}

impl Paths {
    /// No end yet: nothing is told before [`Paths::open`].
    pub(super) fn none() -> Self {
        let (tell, told) = mpsc::channel(1);
        Self {
            remotes: Vec::new(),
            udp: Vec::new(),
            tcp: Vec::new(),
            dials: Vec::new(),
            tell,
            told,
        }
    }

    /// The ends that reach `remotes`: `Err` where no socket opens and none may be dialed.
    pub(super) async fn open(&mut self, remotes: Vec<Remote>) -> Result<(), Refused> {
        self.remotes = remotes;
        let mut refused = None;
        for ip in self.routes() {
            match self.bind(ip).await {
                Ok(end) => self.udp.push(end),
                Err(error) => refused = Some(error),
            }
        }
        self.dial();
        let unreached = self.udp.is_empty() && self.dials.is_empty();
        match unreached {
            true => Err(Refused::Fault(refused.map_or_else(
                || "this computer has no route to the voice service".into(),
                |error| error.to_string(),
            ))),
            false => Ok(()),
        }
    }

    pub(super) fn candidates(&self) -> impl Iterator<Item = &Candidate> {
        self.udp.iter().map(|end| &end.candidate)
    }

    /// The path was lost: every end tries again, on the routes there are now.
    pub(super) async fn again(&mut self, rtc: &mut Rtc) {
        for end in std::mem::take(&mut self.tcp) {
            rtc.direct_api().invalidate_candidate(&end.candidate);
        }
        self.dial();
        let routes = self.routes();
        for end in std::mem::take(&mut self.udp) {
            rtc.direct_api().invalidate_candidate(&end.candidate);
            let still_routed = routes.is_empty() || routes.contains(&end.candidate.addr().ip());
            if still_routed {
                self.udp.push(end);
            }
        }
        for ip in routes {
            let bound = self.udp.iter().any(|end| end.candidate.addr().ip() == ip);
            if bound {
                continue;
            }
            if let Ok(end) = self.bind(ip).await {
                self.udp.push(end);
            }
        }
        for candidate in self.candidates() {
            rtc.add_local_candidate(candidate.clone());
        }
    }

    /// The next thing a socket says; never `None`, as the paths hold a sender of their own.
    pub(super) async fn told(&mut self) -> Option<Told> {
        self.told.recv().await
    }

    /// Takes in what a socket said: the packet, where it is one.
    pub(super) fn take(&mut self, told: Told, rtc: &mut Rtc) -> Option<Packet> {
        match told {
            Told::Packet(packet) => return Some(packet),
            Told::Opened(stream, remote) => {
                if let Ok(end) = self.connected(stream, remote) {
                    rtc.add_local_candidate(end.candidate.clone());
                    self.tcp.push(end);
                }
            }
            Told::Ended(proto, local) => self.ended(proto, local, rtc),
        }
        None
    }

    pub(super) fn send(&self, out: Transmit) {
        if out.proto == Protocol::Udp {
            let from = |end: &&Udp| end.candidate.addr() == out.source;
            if let Some(end) = self.udp.iter().find(from) {
                let _ = end.socket.try_send_to(&out.contents, out.destination);
            }
            return;
        }
        let along =
            |end: &&Tcp| end.candidate.addr() == out.source && end.remote == out.destination;
        if let Some(end) = self.tcp.iter().find(along) {
            end.writes.send(out.contents);
        }
    }

    fn ended(&mut self, proto: Protocol, local: SocketAddr, rtc: &mut Rtc) {
        let went = |candidate: &Candidate| candidate.addr() == local;
        let gone: Vec<Candidate> = match proto {
            Protocol::Udp => (self.udp.extract_if(.., |end| went(&end.candidate)))
                .map(|end| end.candidate)
                .collect(),
            _ => (self.tcp.extract_if(.., |end| went(&end.candidate)))
                .map(|end| end.candidate)
                .collect(),
        };
        for candidate in gone {
            rtc.direct_api().invalidate_candidate(&candidate);
        }
    }

    fn routes(&self) -> BTreeSet<IpAddr> {
        let udp = self.remotes.iter().filter_map(|remote| match remote {
            Remote::Udp(at) => Some(*at),
            Remote::Tcp(_) => None,
        });
        udp.filter_map(|at| route_to(at).ok()).collect()
    }

    fn dial(&mut self) {
        let tcp = self.remotes.iter().filter_map(|remote| match remote {
            Remote::Tcp(at) => Some(*at),
            Remote::Udp(_) => None,
        });
        self.dials = tcp
            .map(|at| {
                let tell = self.tell.clone();
                Task::of(async move {
                    if let Ok(stream) = TcpStream::connect(at).await {
                        let _ = tell.send(Told::Opened(stream, at)).await;
                    }
                })
            })
            .collect();
    }

    async fn bind(&self, ip: IpAddr) -> io::Result<Udp> {
        let socket = Arc::new(UdpSocket::bind(SocketAddr::new(ip, 0)).await?);
        socket.writable().await?;
        let local = socket.local_addr()?;
        let candidate = Candidate::host(local, "udp").map_err(io::Error::other)?;
        let (reads, tell) = (socket.clone(), self.tell.clone());
        let _reads = Task::of(async move {
            let mut buffer = vec![0; DATAGRAM_BYTES];
            while let Ok((length, source)) = reads.recv_from(&mut buffer).await {
                let packet = Packet {
                    proto: Protocol::Udp,
                    source,
                    destination: local,
                    contents: buffer[..length].to_vec(),
                };
                if tell.send(Told::Packet(packet)).await.is_err() {
                    return;
                }
            }
            let _ = tell.send(Told::Ended(Protocol::Udp, local)).await;
        });
        Ok(Udp {
            socket,
            candidate,
            _reads,
        })
    }

    fn connected(&self, stream: TcpStream, remote: SocketAddr) -> io::Result<Tcp> {
        stream.set_nodelay(true)?;
        let local = stream.local_addr()?;
        let candidate = dialed(local)?;
        let (mut reads, writes) = stream.into_split();
        let tell = self.tell.clone();
        let writes = Writes::on(writes, async move {
            let _ = tell.send(Told::Ended(Protocol::Tcp, local)).await;
        });
        let tell = self.tell.clone();
        let _reads = Task::of(async move {
            while let Ok(contents) = read(&mut reads).await {
                let packet = Packet {
                    proto: Protocol::Tcp,
                    source: remote,
                    destination: local,
                    contents,
                };
                if tell.send(Told::Packet(packet)).await.is_err() {
                    return;
                }
            }
            let _ = tell.send(Told::Ended(Protocol::Tcp, local)).await;
        });
        Ok(Tcp {
            remote,
            writes,
            candidate,
            _reads,
        })
    }
}

/// The candidate of a connection made from `local`.
pub(super) fn dialed(local: SocketAddr) -> io::Result<Candidate> {
    Candidate::builder()
        .tcp()
        .host(local)
        .tcptype(TcpType::Active)
        .build()
        .map_err(io::Error::other)
}

async fn read(reads: &mut (impl AsyncRead + Unpin)) -> io::Result<Vec<u8>> {
    let length = reads.read_u16().await?;
    let mut packet = vec![0; usize::from(length)];
    reads.read_exact(&mut packet).await?;
    Ok(packet)
}

async fn write(writes: &mut (impl AsyncWrite + Unpin), packet: &[u8]) -> io::Result<()> {
    let length = u16::try_from(packet.len()).map_err(io::Error::other)?;
    let framed = [&length.to_be_bytes(), packet].concat();
    writes.write_all(&framed).await
}

fn route_to(remote: SocketAddr) -> io::Result<IpAddr> {
    let any: IpAddr = match remote {
        SocketAddr::V4(_) => Ipv4Addr::UNSPECIFIED.into(),
        SocketAddr::V6(_) => Ipv6Addr::UNSPECIFIED.into(),
    };
    let probe = std::net::UdpSocket::bind(SocketAddr::new(any, 0))?;
    probe.connect(remote)?;
    Ok(probe.local_addr()?.ip())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_peer_that_takes_nothing_holds_up_no_one_and_hears_a_second_of_it_once_it_does() {
        let (ours, mut theirs) = tokio::io::duplex(1);
        let (tell, ended) = tokio::sync::oneshot::channel();
        let writes = Writes::on(ours, async move {
            let _ = tell.send(());
        });
        let packet = |nth: usize| vec![nth as u8; 3];
        for nth in 0..QUEUED + 10 {
            writes.send(packet(nth).into());
        }
        for nth in 0..QUEUED {
            assert_eq!(read(&mut theirs).await.unwrap(), packet(nth), "{nth}");
        }
        writes.send(packet(200).into());
        assert_eq!(read(&mut theirs).await.unwrap(), packet(200));
        drop(theirs);
        writes.send(packet(201).into());
        ended.await.expect("a connection that went is told");
    }
}
