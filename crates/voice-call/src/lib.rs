//! One WebRTC voice call (str0m) on a thread of its own: Opus audio both ways and one text data
//! channel. The offer is made here, the answer is handed in, and the caller brings the sound: the
//! packets it speaks, and a sink for the packets the peer sends.
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::time::Instant;

use str0m::change::{SdpAnswer, SdpPendingOffer};
use str0m::channel::ChannelId;
use str0m::format::Codec;
use str0m::media::{Direction, Frequency, MediaKind, MediaTime, Mid, Pt};
use str0m::net::{Protocol, Receive};
use str0m::{Candidate, Event, IceConnectionState, Input, Output, Rtc, RtcConfig};
use tokio::net::UdpSocket;
use tokio::sync::{mpsc, oneshot};

const DATAGRAM_BYTES: usize = 2000;

pub const PACKET_SAMPLES: u64 = 960;

/// What a call tells its caller, in order: connected, each text the peer sent, its end.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Heard {
    /// Media and the data channel are up.
    Connected,
    /// One text message the peer sent on the data channel.
    Event(String),
    /// The call ended, in its words.
    Closed(String),
}

/// Why a call did not take an answer or a message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refused {
    /// The caller's input does not fit the call: a second answer, one that does not parse, or a
    /// message before the call connected.
    Malformed(String),
    /// The call or the network could not do it.
    Fault(String),
}

enum Command {
    Answer(String, oneshot::Sender<Result<(), Refused>>),
    Send(String, oneshot::Sender<Result<(), Refused>>),
    Speak(Vec<u8>),
}

/// Where the packets the peer sends go, each with its sequence number, on the call's thread.
pub type Played = Box<dyn FnMut(u64, Vec<u8>) + Send>;

/// A caller's handle on a call, from [`start`]: `answer` hands in the peer's SDP, `send` puts text
/// on the data channel, `speak` one 20 ms Opus packet. The call hangs up once [`start`]'s
/// [`Heard`] receiver is dropped.
#[derive(Clone)]
pub struct Call(mpsc::UnboundedSender<Command>);

pub fn start(
    channel: String,
    played: Played,
) -> Result<(String, Call, mpsc::UnboundedReceiver<Heard>), String> {
    let offered = offered(channel)?;
    let sdp = offered.sdp.clone();
    let (commands, commanded) = mpsc::unbounded_channel();
    let (tell, told) = mpsc::unbounded_channel();
    std::thread::Builder::new()
        .name("voice-call".into())
        .spawn(move || run(offered, commanded, tell, played))
        .map_err(|error| error.to_string())?;
    Ok((sdp, Call(commands), told))
}

impl Call {
    pub async fn answer(&self, sdp: String) -> Result<(), Refused> {
        self.ask(|reply| Command::Answer(sdp, reply)).await
    }

    pub async fn send(&self, event: String) -> Result<(), Refused> {
        self.ask(|reply| Command::Send(event, reply)).await
    }

    pub fn speak(&self, packet: Vec<u8>) -> bool {
        self.0.send(Command::Speak(packet)).is_ok()
    }

    pub fn ended(&self) -> bool {
        self.0.is_closed()
    }

    async fn ask(
        &self,
        command: impl FnOnce(oneshot::Sender<Result<(), Refused>>) -> Command,
    ) -> Result<(), Refused> {
        let (reply, replied) = oneshot::channel();
        self.0.send(command(reply)).map_err(|_| ended())?;
        replied.await.map_err(|_| ended())?
    }
}

fn ended() -> Refused {
    Refused::Fault("the call has ended".into())
}

struct Offered {
    rtc: Rtc,
    mid: Mid,
    channel: ChannelId,
    sdp: String,
    pending: SdpPendingOffer,
}

fn offered(label: String) -> Result<Offered, String> {
    let mut rtc = RtcConfig::new()
        .clear_codecs()
        .enable_opus(true, false)
        .build(Instant::now());
    let mut api = rtc.sdp_api();
    let mid = api.add_media(MediaKind::Audio, Direction::SendRecv, None, None, None);
    let channel = api.add_channel(label);
    let (offer, pending) = api.apply().ok_or("str0m made no offer")?;
    Ok(Offered {
        rtc,
        mid,
        channel,
        sdp: offer.to_sdp_string(),
        pending,
    })
}

fn run(
    offered: Offered,
    commands: mpsc::UnboundedReceiver<Command>,
    tell: mpsc::UnboundedSender<Heard>,
    played: Played,
) {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build();
    let reason = match runtime {
        Ok(runtime) => runtime.block_on(Engine::new(offered, tell.clone(), played).talk(commands)),
        Err(error) => error.to_string(),
    };
    let _ = tell.send(Heard::Closed(reason));
}

struct Engine {
    rtc: Rtc,
    mid: Mid,
    channel: ChannelId,
    pending: Option<SdpPendingOffer>,
    socket: Option<(UdpSocket, SocketAddr)>,
    opus: Option<Pt>,
    connected: bool,
    samples_spoken: u64,
    failed: Option<String>,
    tell: mpsc::UnboundedSender<Heard>,
    played: Played,
}

impl Engine {
    fn new(offered: Offered, tell: mpsc::UnboundedSender<Heard>, played: Played) -> Self {
        Self {
            rtc: offered.rtc,
            mid: offered.mid,
            channel: offered.channel,
            pending: Some(offered.pending),
            socket: None,
            opus: None,
            connected: false,
            samples_spoken: 0,
            failed: None,
            tell,
            played,
        }
    }

    fn say(&self, heard: Heard) -> Result<(), String> {
        self.tell.send(heard).map_err(|_| "hung up".to_owned())
    }

    async fn talk(mut self, mut commands: mpsc::UnboundedReceiver<Command>) -> String {
        let mut buffer = vec![0; DATAGRAM_BYTES];
        loop {
            let deadline = match self.drain().await {
                Ok(deadline) => deadline,
                Err(reason) => return reason,
            };
            let datagram = tokio::select! {
                () = self.tell.closed() => return "hung up".to_owned(),
                command = commands.recv() => match command {
                    Some(command) => {
                        self.obey(command).await;
                        if let Some(reason) = self.failed.take() {
                            return reason;
                        }
                        continue;
                    }
                    None => return "hung up".to_owned(),
                },
                heard = received(&self.socket, &mut buffer) => match heard {
                    Ok(datagram) => Some(datagram),
                    Err(error) => return error.to_string(),
                },
                () = tokio::time::sleep_until(tokio::time::Instant::from_std(deadline)) => None,
            };
            let handled = match (datagram, &self.socket) {
                (Some((length, source)), Some((_, local))) => match buffer[..length].try_into() {
                    Ok(contents) => self.rtc.handle_input(Input::Receive(
                        Instant::now(),
                        Receive {
                            proto: Protocol::Udp,
                            source,
                            destination: *local,
                            contents,
                        },
                    )),
                    Err(_) => continue,
                },
                _ => self.rtc.handle_input(Input::Timeout(Instant::now())),
            };
            if let Err(error) = handled {
                return error.to_string();
            }
        }
    }

    async fn drain(&mut self) -> Result<Instant, String> {
        loop {
            match self.rtc.poll_output().map_err(|error| error.to_string())? {
                Output::Timeout(at) => return Ok(at),
                Output::Transmit(out) => {
                    if let Some((socket, _)) = &self.socket {
                        let _ = socket.send_to(&out.contents, out.destination).await;
                    }
                }
                Output::Event(event) => self.heard(event)?,
            }
        }
    }

    fn heard(&mut self, event: Event) -> Result<(), String> {
        match event {
            Event::IceConnectionStateChange(IceConnectionState::Disconnected) => {
                Err("disconnected".to_owned())
            }
            Event::ChannelOpen(channel, _) if channel == self.channel => {
                self.connected = true;
                self.say(Heard::Connected)
            }
            Event::ChannelData(data) if data.id == self.channel => match data.binary {
                true => Ok(()),
                false => self.say(Heard::Event(
                    String::from_utf8_lossy(&data.data).into_owned(),
                )),
            },
            Event::ChannelClose(channel) if channel == self.channel => {
                Err("the data channel closed".to_owned())
            }
            Event::MediaData(data) if data.mid == self.mid => {
                (self.played)(**data.seq_range.start(), data.data.to_vec());
                Ok(())
            }
            _ => Ok(()),
        }
    }

    async fn obey(&mut self, command: Command) {
        match command {
            Command::Answer(sdp, reply) => {
                let _ = reply.send(self.answered(&sdp).await);
            }
            Command::Send(event, reply) => {
                let _ = reply.send(self.sent(&event));
            }
            Command::Speak(packet) => self.speak(packet),
        }
    }

    async fn answered(&mut self, sdp: &str) -> Result<(), Refused> {
        if self.pending.is_none() {
            return Err(malformed("the call has its answer already"));
        }
        let answer = SdpAnswer::from_sdp_string(sdp).map_err(malformed)?;
        let remote =
            remote_udp(sdp).ok_or_else(|| malformed("the answer offers no UDP candidate"))?;
        let socket = UdpSocket::bind(SocketAddr::new(route_to(remote)?, 0))
            .await
            .map_err(fault)?;
        let local = socket.local_addr().map_err(fault)?;
        let candidate = Candidate::host(local, "udp").map_err(fault)?;
        let Some(pending) = self.pending.take() else {
            return Err(malformed("the call has its answer already"));
        };
        self.rtc.add_local_candidate(candidate);
        if let Err(error) = self.rtc.sdp_api().accept_answer(pending, answer) {
            let why = error.to_string();
            self.failed = Some(format!("the answer was refused: {why}"));
            return Err(malformed(why));
        }
        self.socket = Some((socket, local));
        Ok(())
    }

    fn sent(&mut self, event: &str) -> Result<(), Refused> {
        if !self.connected {
            return Err(malformed("the call is not connected yet"));
        }
        let mut channel = self
            .rtc
            .channel(self.channel)
            .ok_or_else(|| fault("the data channel is gone"))?;
        match channel.write(false, event.as_bytes()).map_err(fault)? {
            true => Ok(()),
            false => Err(fault("the data channel is full")),
        }
    }

    fn speak(&mut self, packet: Vec<u8>) {
        let at = MediaTime::new(self.samples_spoken, Frequency::FORTY_EIGHT_KHZ);
        let Some(writer) = self.rtc.writer(self.mid) else {
            return;
        };
        self.samples_spoken += PACKET_SAMPLES;
        let opus = self.opus.or_else(|| {
            writer
                .payload_params()
                .find(|params| params.spec().codec == Codec::Opus)
                .map(|params| params.pt())
        });
        let Some(pt) = opus else {
            return;
        };
        self.opus = Some(pt);
        let _ = writer.write(pt, Instant::now(), at, packet);
    }
}

fn malformed(error: impl std::fmt::Display) -> Refused {
    Refused::Malformed(error.to_string())
}

fn fault(error: impl std::fmt::Display) -> Refused {
    Refused::Fault(error.to_string())
}

async fn received(
    socket: &Option<(UdpSocket, SocketAddr)>,
    buffer: &mut [u8],
) -> std::io::Result<(usize, SocketAddr)> {
    let Some((socket, _)) = socket else {
        return std::future::pending().await;
    };
    socket.recv_from(buffer).await
}

fn remote_udp(sdp: &str) -> Option<SocketAddr> {
    sdp.lines()
        .filter_map(|line| line.trim().strip_prefix("a=candidate:"))
        .find_map(|candidate| {
            let fields: Vec<&str> = candidate.split_whitespace().collect();
            let udp = fields.get(2)?.eq_ignore_ascii_case("udp");
            let ip: IpAddr = fields.get(4)?.parse().ok()?;
            let port: u16 = fields.get(5)?.parse().ok()?;
            udp.then_some(SocketAddr::new(ip, port))
        })
}

fn route_to(remote: SocketAddr) -> Result<IpAddr, Refused> {
    let any: IpAddr = match remote {
        SocketAddr::V4(_) => Ipv4Addr::UNSPECIFIED.into(),
        SocketAddr::V6(_) => Ipv6Addr::UNSPECIFIED.into(),
    };
    let probe = std::net::UdpSocket::bind(SocketAddr::new(any, 0)).map_err(fault)?;
    probe.connect(remote).map_err(fault)?;
    Ok(probe.local_addr().map_err(fault)?.ip())
}

#[cfg(test)]
mod tests;
