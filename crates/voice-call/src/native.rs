//! The native call: str0m on a thread of its own, the caller bringing the sound: the packets it
//! speaks, and a sink for the packets the peer sends.
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use str0m::change::{SdpAnswer, SdpPendingOffer};
use str0m::channel::ChannelId;
use str0m::format::Codec;
use str0m::media::{Direction, Frequency, MediaKind, MediaTime, Mid, Pt};
use str0m::net::Receive;
use str0m::{Event, IceConnectionState, Input, Output, Rtc, RtcConfig};
use tokio::sync::{mpsc, oneshot};

use crate::{Heard, Refused};
use paths::Paths;

mod paths;

const CONSENT: Duration = Duration::from_secs(30);

pub const PACKET_SAMPLES: u64 = 960;

enum Command {
    Answer(String, oneshot::Sender<Result<(), Refused>>),
    Send(String, oneshot::Sender<Result<(), Refused>>),
    Speak(Vec<u8>),
    Farewell(String),
}

/// Where the packets the peer sends go, each with its sequence number, on the call's thread.
pub type Played = Box<dyn FnMut(u64, Vec<u8>) + Send>;

/// A caller's handle on a call, from [`start`]: `answer` hands in the peer's SDP, `send` puts text
/// on the data channel, `speak` one 20 ms Opus packet, `farewell` the text it sends as it hangs up.
/// The call hangs up once [`start`]'s [`Heard`] receiver or every handle is dropped.
#[derive(Clone)]
pub struct Call {
    commands: mpsc::UnboundedSender<Command>,
    spoken: Arc<AtomicU64>,
}

pub fn start(
    channel: String,
    played: Played,
) -> Result<(String, Call, mpsc::UnboundedReceiver<Heard>), String> {
    let offered = offered(channel)?;
    let sdp = offered.sdp.clone();
    let (commands, commanded) = mpsc::unbounded_channel();
    let (tell, told) = mpsc::unbounded_channel();
    let spoken = Arc::new(AtomicU64::new(0));
    let counted = spoken.clone();
    std::thread::Builder::new()
        .name("voice-call".into())
        .spawn(move || run(offered, commanded, tell, played, counted))
        .map_err(|error| error.to_string())?;
    Ok((sdp, Call { commands, spoken }, told))
}

impl Call {
    pub async fn answer(&self, sdp: String) -> Result<(), Refused> {
        self.ask(|reply| Command::Answer(sdp, reply)).await
    }

    pub async fn send(&self, event: String) -> Result<(), Refused> {
        self.ask(|reply| Command::Send(event, reply)).await
    }

    pub fn speak(&self, packet: Vec<u8>) -> bool {
        self.commands.send(Command::Speak(packet)).is_ok()
    }

    pub fn farewell(&self, event: String) -> bool {
        self.commands.send(Command::Farewell(event)).is_ok()
    }

    pub fn ended(&self) -> bool {
        self.commands.is_closed()
    }

    pub fn packets_spoken(&self) -> u64 {
        self.spoken.load(Ordering::Relaxed) / PACKET_SAMPLES
    }

    async fn ask(
        &self,
        command: impl FnOnce(oneshot::Sender<Result<(), Refused>>) -> Command,
    ) -> Result<(), Refused> {
        let (reply, replied) = oneshot::channel();
        self.commands.send(command(reply)).map_err(|_| ended())?;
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
    spoken: Arc<AtomicU64>,
) {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build();
    let reason = match runtime {
        Ok(runtime) => {
            runtime.block_on(Engine::new(offered, tell.clone(), played, spoken).talk(commands))
        }
        Err(error) => error.to_string(),
    };
    let _ = tell.send(Heard::Closed(reason));
}

struct Engine {
    rtc: Rtc,
    mid: Mid,
    channel: ChannelId,
    pending: Option<SdpPendingOffer>,
    paths: Paths,
    lost_at: Option<Instant>,
    stale: bool,
    opus: Option<Pt>,
    connected: bool,
    spoken: Arc<AtomicU64>,
    failed: Option<String>,
    farewell: Option<String>,
    leaving: bool,
    tell: mpsc::UnboundedSender<Heard>,
    played: Played,
}

impl Engine {
    fn new(
        offered: Offered,
        tell: mpsc::UnboundedSender<Heard>,
        played: Played,
        spoken: Arc<AtomicU64>,
    ) -> Self {
        Self {
            rtc: offered.rtc,
            mid: offered.mid,
            channel: offered.channel,
            pending: Some(offered.pending),
            paths: Paths::none(),
            lost_at: None,
            stale: false,
            opus: None,
            connected: false,
            spoken,
            failed: None,
            farewell: None,
            leaving: false,
            tell,
            played,
        }
    }

    fn say(&self, heard: Heard) -> Result<(), String> {
        if self.leaving {
            return Ok(());
        }
        self.tell.send(heard).map_err(|_| "hung up".to_owned())
    }

    fn leave(&mut self, commands: &mut mpsc::UnboundedReceiver<Command>) -> Option<String> {
        while let Ok(command) = commands.try_recv() {
            if let Command::Farewell(event) = command {
                self.farewell = Some(event);
            }
        }
        let farewell = self.farewell.take().filter(|_| self.connected);
        let said = farewell.is_some_and(|event| self.sent(&event).is_ok());
        self.leaving = said;
        let delivered = self.rtc.channel(self.channel).is_none_or(|mut channel| {
            channel.set_buffered_amount_low_threshold(0);
            channel.buffered_amount() == 0
        });
        if said && delivered {
            self.rtc.direct_api().close_data_channel(self.channel);
        }
        match said {
            true => None,
            false => Some("hung up".to_owned()),
        }
    }

    async fn talk(mut self, mut commands: mpsc::UnboundedReceiver<Command>) -> String {
        loop {
            let deadline = match self.drain() {
                Ok(deadline) => deadline,
                Err(reason) => return reason,
            };
            if self.lost_at.is_some_and(|lost| lost.elapsed() >= CONSENT) {
                return self.gone();
            }
            if std::mem::take(&mut self.stale) {
                self.paths.again(&mut self.rtc).await;
            }
            let deadline = self
                .lost_at
                .map_or(deadline, |lost| deadline.min(lost + CONSENT));
            let leaving = self.leaving;
            let packet = tokio::select! {
                () = self.tell.closed(), if !leaving => match self.leave(&mut commands) {
                    Some(reason) => return reason,
                    None => continue,
                },
                command = commands.recv(), if !leaving => match command {
                    Some(command) => {
                        self.obey(command).await;
                        if let Some(reason) = self.failed.take() {
                            return reason;
                        }
                        continue;
                    }
                    None => match self.leave(&mut commands) {
                        Some(reason) => return reason,
                        None => continue,
                    },
                },
                Some(told) = self.paths.told() => match self.paths.take(told, &mut self.rtc) {
                    Some(packet) => Some(packet),
                    None => continue,
                },
                () = tokio::time::sleep_until(tokio::time::Instant::from_std(deadline)) => None,
            };
            let handled = match &packet {
                Some(packet) => match packet.contents.as_slice().try_into() {
                    Ok(contents) => self.rtc.handle_input(Input::Receive(
                        Instant::now(),
                        Receive {
                            proto: packet.proto,
                            source: packet.source,
                            destination: packet.destination,
                            contents,
                        },
                    )),
                    Err(_) => continue,
                },
                None => self.rtc.handle_input(Input::Timeout(Instant::now())),
            };
            if let Err(error) = handled {
                return error.to_string();
            }
        }
    }

    fn drain(&mut self) -> Result<Instant, String> {
        loop {
            match self.rtc.poll_output().map_err(|error| error.to_string())? {
                Output::Timeout(at) => return Ok(at),
                Output::Transmit(out) => self.paths.send(out),
                Output::Event(event) => self.heard(event)?,
            }
        }
    }

    fn heard(&mut self, event: Event) -> Result<(), String> {
        match event {
            Event::IceConnectionStateChange(IceConnectionState::Disconnected) => {
                self.stale = true;
                if self.lost_at.is_some() {
                    return Ok(());
                }
                self.lost_at = Some(Instant::now());
                match self.connected {
                    true => self.say(Heard::Reconnecting),
                    false => Ok(()),
                }
            }
            Event::IceConnectionStateChange(state) if state.is_connected() => {
                match self.lost_at.take().is_some() && self.connected {
                    true => self.say(Heard::Connected),
                    false => Ok(()),
                }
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
            Event::ChannelBufferedAmountLow(channel) if channel == self.channel && self.leaving => {
                self.rtc.direct_api().close_data_channel(self.channel);
                Ok(())
            }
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

    fn gone(&self) -> String {
        let seconds = CONSENT.as_secs();
        match self.connected {
            true => format!("the network was gone for {seconds} s"),
            false => format!("no path to the voice service answered within {seconds} s"),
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
            Command::Farewell(event) => self.farewell = Some(event),
        }
    }

    async fn answered(&mut self, sdp: &str) -> Result<(), Refused> {
        if self.pending.is_none() {
            return Err(malformed("the call has its answer already"));
        }
        let answer = SdpAnswer::from_sdp_string(sdp).map_err(malformed)?;
        let remotes = paths::remotes(sdp);
        if remotes.is_empty() {
            return Err(malformed(
                "the answer offers no candidate this call can reach",
            ));
        }
        self.paths.open(remotes).await?;
        let Some(pending) = self.pending.take() else {
            return Err(malformed("the call has its answer already"));
        };
        for candidate in self.paths.candidates() {
            self.rtc.add_local_candidate(candidate.clone());
        }
        if let Err(error) = self.rtc.sdp_api().accept_answer(pending, answer) {
            let why = error.to_string();
            self.failed = Some(format!("the answer was refused: {why}"));
            return Err(malformed(why));
        }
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
        let at = MediaTime::new(
            self.spoken.load(Ordering::Relaxed),
            Frequency::FORTY_EIGHT_KHZ,
        );
        let Some(writer) = self.rtc.writer(self.mid) else {
            return;
        };
        self.spoken.fetch_add(PACKET_SAMPLES, Ordering::Relaxed);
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

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
