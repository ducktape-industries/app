//! `voice.lend` and `voice.join`: a view lends a room of its own to one voice call that a view of
//! another program opens here; the call hears the room's voices mixed, speaks on the lent track and
//! the speaker, and tells who is here and who speaks. Either end ending ends the other.
use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{self as sync_mpsc, TryRecvError};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use ducktape_av::choice::Pick;
use ducktape_av::codec::{AudioEncoder, FRAME};
use ducktape_av::mixer::{Mixer, Source};
use ducktape_av::{Speaking, voice};
use ducktape_voice_call::Call;
use tokio::sync::{mpsc, watch};
use wire::methods::{LiveTrack, VoiceItem, VoiceJoin, VoiceLend, VoiceLent};

use super::live::{HostLive, HostPublication, LEND_ENDED, Lender, Subscribed, TrackHeard};
use super::node::spawn_host_subscription;
use super::voice::{Hears, Mic, Speaks, VOICE_BITRATE};
use super::*;
use crate::backend::live::media::{AudioNumbering, VOICE_PRIORITY};
use crate::backend::live::{Data, Mode, Object, Start};

const PACKET: Duration = Duration::from_millis(20);
const HUNG_UP: &str = "the voice call hung up";

struct Lend {
    serial: u64,
    from: String,
    to: String,
    track: LiveTrack,
    tracks: Vec<String>,
    hears: Vec<String>,
    live: HostLive,
    told: mpsc::UnboundedSender<VoiceLent>,
    gone: watch::Receiver<()>,
    claimed: bool,
}

fn lends() -> MutexGuard<'static, HashMap<String, Lend>> {
    static LENDS: OnceLock<Mutex<HashMap<String, Lend>>> = OnceLock::new();
    lock(LENDS.get_or_init(Mutex::default))
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

struct Lending {
    key: String,
    serial: u64,
    _gone: watch::Sender<()>,
}

impl Drop for Lending {
    fn drop(&mut self) {
        let mut lends = lends();
        if lends
            .get(&self.key)
            .is_some_and(|lend| lend.serial == self.serial)
        {
            lends.remove(&self.key);
        }
    }
}

struct Terms {
    from: String,
    to: String,
    track: LiveTrack,
    tracks: Vec<String>,
    hears: Vec<String>,
}

fn lend_room(
    key: String,
    terms: Terms,
    live: HostLive,
) -> Result<(Lending, mpsc::UnboundedReceiver<VoiceLent>), String> {
    let Terms {
        from,
        to,
        track,
        tracks,
        hears,
    } = terms;
    static SERIAL: AtomicU64 = AtomicU64::new(1);
    let mut lends = lends();
    if lends.contains_key(&key) {
        return Err(format!("room {} is lent already", track.room));
    }
    let serial = SERIAL.fetch_add(1, Ordering::Relaxed);
    let (told, hearing) = mpsc::unbounded_channel();
    let (ending, gone) = watch::channel(());
    let lend = Lend {
        serial,
        from,
        to,
        track,
        tracks,
        hears,
        live,
        told,
        gone,
        claimed: false,
    };
    lends.insert(key.clone(), lend);
    let lending = Lending {
        key,
        serial,
        _gone: ending,
    };
    Ok((lending, hearing))
}

pub(super) fn lend(view: &mut View, id: u64, payload: &[u8]) {
    let ask = match wire::decode_asked::<VoiceLend>(payload) {
        Ok(ask) => ask,
        Err(error) => return view.refuse(id, refusal::MALFORMED_REQUEST, error),
    };
    let track = LiveTrack {
        room: ask.room,
        name: ask.track,
    };
    let lent_tracks_hold = ask.tracks.iter().try_for_each(|name| {
        let lent = LiveTrack {
            room: track.room.clone(),
            name: name.clone(),
        };
        lent.check()
    });
    let lent = track
        .check()
        .and(lent_tracks_hold)
        .map_err(str::to_owned)
        .and_then(|()| super::live::stamp_room(&view.connection.chain, view.program, &track.room))
        .and_then(|key| {
            let live = HostLive::of(view.program, &view.connection.on);
            let terms = Terms {
                from: view.program.to_owned(),
                to: ask.to,
                track,
                tracks: ask.tracks,
                hears: ask.hears,
            };
            lend_room(key, terms, live)
        });
    let (lending, mut hearing) = match lent {
        Ok(lent) => lent,
        Err(why) => return view.refuse(id, refusal::MALFORMED_REQUEST, why),
    };
    spawn_host_subscription(view, id, move |mut items| async move {
        let _lending = lending;
        while let Some(lent) = hearing.recv().await {
            let bytes = Ok(wire::encode(&lent));
            if matches!(lent, VoiceLent::Ended { .. }) {
                return items.end(bytes);
            }
            if !items.send(bytes).await {
                return;
            }
        }
    });
}

pub(super) fn lender_of(
    chain: &str,
    program: &str,
    track: &LiveTrack,
) -> Option<Result<Lender, String>> {
    let lends = lends();
    let lend = lends.iter().find_map(|(key, lend)| {
        let joined_by_this_program = lend.claimed && lend.to == program;
        let claimed_here = joined_by_this_program
            && super::live::stamp_room(chain, &lend.from, &track.room)
                .is_ok_and(|claimed| claimed == *key);
        claimed_here.then_some(lend)
    })?;
    let lent = lend.tracks.contains(&track.name);
    Some(match lent {
        true => Ok((lend.from.clone(), lend.gone.clone())),
        false => Err(format!(
            "room {} lends this call {:?}, not {}",
            track.room, lend.tracks, track.name
        )),
    })
}

struct Claimed {
    track: LiveTrack,
    hears: Vec<String>,
    live: HostLive,
    told: mpsc::UnboundedSender<VoiceLent>,
    gone: watch::Receiver<()>,
}

fn claim(key: &str, program: &str, room: &str) -> Result<Claimed, String> {
    let mut lends = lends();
    let Some(lend) = lends.get_mut(key) else {
        return Err(format!("no view here lends room {room}"));
    };
    if lend.to != program {
        return Err(format!("room {room} is lent to {}, not {program}", lend.to));
    }
    if lend.claimed {
        return Err(format!("room {room} is in a call already"));
    }
    lend.claimed = true;
    let _ = lend.told.send(VoiceLent::Claimed);
    Ok(Claimed {
        track: lend.track.clone(),
        hears: lend.hears.clone(),
        live: lend.live.clone(),
        told: lend.told.clone(),
        gone: lend.gone.clone(),
    })
}

pub(super) fn join(view: &mut View, id: u64, payload: &[u8]) {
    let ask = match wire::decode_asked::<VoiceJoin>(payload) {
        Ok(ask) => ask,
        Err(error) => return view.refuse(id, refusal::MALFORMED_REQUEST, error),
    };
    let (chain, program) = (view.connection.chain.clone(), view.program);
    let hears = move |_: &sync_mpsc::Sender<Mic>| {
        let key = super::live::stamp_room(&chain, &ask.program, &ask.room)?;
        claim(&key, program, &ask.room).map(joined)
    };
    super::voice::begin(view, id, ask.call, ask.channel, hears);
}

fn joined(claimed: Claimed) -> Hears {
    let Claimed {
        track,
        hears,
        live,
        told,
        gone,
    } = claimed;
    let room = Room::default();
    let publication = live.publish(&track, Mode::Datagram, VOICE_PRIORITY);
    let mixing = room.clone();
    let speaks: Speaks =
        Box::new(move |call, changes, told| speak(&mixing, &call, &changes, &told));
    let lent = Lent {
        publication,
        numbering: AudioNumbering::default(),
        up: false,
    };
    let ends = Ends {
        told,
        reason: HUNG_UP.into(),
    };
    let watch = Watch {
        live,
        track,
        hears,
        gone,
        room,
    };
    Hears {
        io: voice::hold(Pick::default()),
        speaks,
        asks: None,
        lent: Some(lent),
        room: Some(Hearing { ends, watch }),
        hears_the_person: None,
    }
}

pub(super) struct Lent {
    publication: HostPublication,
    numbering: AudioNumbering,
    up: bool,
}

impl Lent {
    pub(super) fn play(&mut self, packet: &[u8]) {
        while let Some(heard) = self.publication.heard() {
            self.up = matches!(heard, TrackHeard::Up { .. });
        }
        if !self.up {
            return;
        }
        let (group, object) = self.numbering.next();
        let _ = self.publication.push(Object {
            group,
            object,
            body: packet.to_vec(),
            end: false,
        });
    }
}

pub(super) struct Hearing {
    ends: Ends,
    watch: Watch,
}

impl Hearing {
    pub(super) fn closed(&mut self, reason: &str) {
        self.ends.closed(reason);
    }

    pub(super) fn split(self) -> (Ends, Watch) {
        (self.ends, self.watch)
    }
}

pub(super) struct Ends {
    told: mpsc::UnboundedSender<VoiceLent>,
    reason: String,
}

impl Ends {
    pub(super) fn closed(&mut self, reason: &str) {
        reason.clone_into(&mut self.reason);
    }
}

impl Drop for Ends {
    fn drop(&mut self) {
        let reason = std::mem::take(&mut self.reason);
        let _ = self.told.send(VoiceLent::Ended { reason });
    }
}

/// How loud a voice last was, 0 to 1.
#[derive(Default)]
struct Loudness(AtomicU32);

impl Loudness {
    fn set(&self, level: f32) {
        self.0.store(level.to_bits(), Ordering::Relaxed);
    }

    fn now(&self) -> f32 {
        f32::from_bits(self.0.load(Ordering::Relaxed))
    }
}

type Voices = BTreeMap<String, (u64, Arc<Loudness>)>;

#[derive(Clone, Default)]
struct Room {
    mixer: Arc<Mixer>,
    voices: Arc<Mutex<Voices>>,
}

pub(super) struct Watch {
    live: HostLive,
    track: LiveTrack,
    hears: Vec<String>,
    gone: watch::Receiver<()>,
    room: Room,
}

impl Watch {
    pub(super) async fn run(mut self, told: mpsc::UnboundedSender<VoiceItem>) {
        let mut tracks = self.live.tracks(&self.track.room);
        let mut reading: HashMap<String, Reading> = HashMap::new();
        loop {
            let announce = tokio::select! {
                _ = self.gone.changed() => {
                    let _ = told.send(VoiceItem::Closed { reason: LEND_ENDED.into() });
                    return;
                }
                announce = tracks.recv() => match announce {
                    Some(announce) => announce,
                    None => return,
                },
            };
            if !heard(&self.hears, &self.track.name, &announce.name) {
                continue;
            }
            if !announce.up {
                reading.remove(&announce.name);
                lock(&self.room.voices).remove(&announce.name);
                continue;
            }
            if reading.contains_key(&announce.name) {
                continue;
            }
            let loudness = Arc::new(Loudness::default());
            let heard = loudness.clone();
            let Ok(source) = self.room.mixer.source(move |level| heard.set(level)) else {
                continue;
            };
            let track = LiveTrack {
                room: self.track.room.clone(),
                name: announce.name.clone(),
            };
            reading.insert(
                announce.name.clone(),
                Reading::of(&self.live, &track, source),
            );
            lock(&self.room.voices).insert(announce.name, (announce.by, loudness));
        }
    }
}

fn heard(hears: &[String], lent: &str, name: &str) -> bool {
    name != lent && hears.iter().any(|start| name.starts_with(start.as_str()))
}

struct Reading(rt::task::Task);

impl Reading {
    fn of(live: &HostLive, track: &LiveTrack, source: Source) -> Self {
        let mut subscription = live.subscribe(track, Start::Next);
        Self(rt::task::spawn(async move {
            while let Some(item) = subscription.recv().await {
                if let Subscribed::Data(Data::Object {
                    group,
                    object,
                    body,
                }) = item
                {
                    source.push(
                        group * u64::from(wire::track::VOICE_PACKETS_A_GROUP) + u64::from(object),
                        body,
                    );
                }
            }
        }))
    }
}

impl Drop for Reading {
    fn drop(&mut self) {
        self.0.abort();
    }
}

fn speak(
    room: &Room,
    call: &Call,
    changes: &sync_mpsc::Receiver<Mic>,
    told: &mpsc::UnboundedSender<VoiceItem>,
) {
    let mut encoder = AudioEncoder::new(VOICE_BITRATE).ok();
    let (mut connected, mut muted) = (false, false);
    let mut people = People::default();
    let mut frame = [0f32; FRAME];
    let mut next = Instant::now();
    loop {
        loop {
            match changes.try_recv() {
                Ok(Mic::Connected) => connected = true,
                Ok(Mic::Muted(now)) => muted = now,
                Ok(Mic::Allowed(_) | Mic::Frame(_) | Mic::Microphone(_)) => {}
                Ok(Mic::Ended) | Err(TryRecvError::Disconnected) => return,
                Err(TryRecvError::Empty) => break,
            }
        }
        room.mixer.pull(&mut frame);
        let levels: Vec<(u64, f32)> = lock(&room.voices)
            .values()
            .map(|(by, loudness)| (*by, loudness.now()))
            .collect();
        let sent_ms = call.packets_spoken() * PACKET.as_millis() as u64;
        if let Some(said) = people.heard(levels, sent_ms, Instant::now())
            && told.send(said).is_err()
        {
            return;
        }
        let packet = match (connected && !muted, encoder.as_mut()) {
            (true, Some(encoder)) => encoder.encode(&frame).ok(),
            _ => None,
        };
        let spoken = packet.map(|packet| call.speak(packet));
        if spoken == Some(false) || call.ended() {
            return;
        }
        next += PACKET;
        match next.checked_duration_since(Instant::now()) {
            Some(wait) => std::thread::sleep(wait),
            None => next = Instant::now(),
        }
    }
}

#[derive(Default)]
struct People {
    speaking: HashMap<u64, Speaking>,
    told: Option<(Vec<u64>, Vec<u64>)>,
}

impl People {
    fn heard(
        &mut self,
        levels: impl IntoIterator<Item = (u64, f32)>,
        sent_ms: u64,
        now: Instant,
    ) -> Option<VoiceItem> {
        let mut loudest: BTreeMap<u64, f32> = BTreeMap::new();
        for (who, level) in levels {
            let held = loudest.entry(who).or_default();
            *held = held.max(level);
        }
        self.speaking.retain(|who, _| loudest.contains_key(who));
        let here: Vec<u64> = loudest.keys().copied().collect();
        let speaking: Vec<u64> = loudest
            .iter()
            .filter_map(|(who, level)| {
                let speaks = self.speaking.entry(*who).or_default().heard(*level, now);
                speaks.then_some(*who)
            })
            .collect();
        let told = Some((here, speaking));
        if self.told == told {
            return None;
        }
        self.told.clone_from(&told);
        let (here, speaking) = told?;
        Some(VoiceItem::Room {
            here,
            speaking,
            at_ms: sent_ms,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lent(room: &str) -> (String, LiveTrack) {
        let track = LiveTrack {
            room: room.into(),
            name: "voice/18".into(),
        };
        (format!("net#1/huddle/{room}"), track)
    }

    fn lender(chain: &str, program: &str, track: &LiveTrack) -> Option<Result<String, String>> {
        lender_of(chain, program, track).map(|lent| lent.map(|(lender, _)| lender))
    }

    #[test]
    fn a_lent_room_is_claimed_once_and_only_by_the_program_it_is_lent_to() {
        let (key, track) = lent("call-claimed");
        let lend = || {
            let live = HostLive::of("huddle", &crate::runtime::roster::On::none());
            let terms = Terms {
                from: "huddle".into(),
                to: "speech".into(),
                track: track.clone(),
                tracks: vec!["words/18".into()],
                hears: vec!["mic/".into()],
            };
            lend_room(key.clone(), terms, live)
        };
        let (lending, mut told) = lend().unwrap();
        assert!(lend().is_err(), "a room is lent to one call at a time");
        assert!(claim(&key, "chat", "call-claimed").is_err());
        let words = LiveTrack {
            room: "call-claimed".into(),
            name: "words/18".into(),
        };
        assert_eq!(
            lender("net#1", "speech", &words),
            None,
            "not lent before it is claimed"
        );
        let claimed = claim(&key, "speech", "call-claimed").unwrap();
        assert_eq!(lender("net#1", "speech", &words), Some(Ok("huddle".into())));
        assert_eq!(
            lender("net#2", "speech", &words),
            None,
            "a room of the same name on another network is not this lend"
        );
        let unnamed = LiveTrack {
            name: "cam/18".into(),
            ..words.clone()
        };
        assert!(matches!(lender("net#1", "speech", &unnamed), Some(Err(_))));
        assert_eq!(
            lender("net#1", "chat", &words),
            None,
            "only the claimant publishes as the lender"
        );
        let Some(Ok((_, published_until))) = lender_of("net#1", "speech", &words) else {
            panic!("the claimant publishes as the lender");
        };
        assert_eq!(told.try_recv(), Ok(VoiceLent::Claimed));
        assert!(
            claim(&key, "speech", "call-claimed").is_err(),
            "claimed once"
        );
        drop(lending);
        assert!(
            claimed.gone.has_changed().is_err(),
            "the call hears the lend end"
        );
        assert!(
            published_until.has_changed().is_err(),
            "what it published as the lender hears the lend end"
        );
        assert!(claim(&key, "speech", "call-claimed").is_err());
        assert_eq!(lender("net#1", "speech", &words), None, "the lend is over");
        assert!(lend().is_ok(), "the room is free to lend again");
    }

    #[test]
    fn a_call_ending_tells_its_lend_why() {
        let (told, mut hearing) = mpsc::unbounded_channel();
        drop(Ends {
            told: told.clone(),
            reason: HUNG_UP.into(),
        });
        let ended = |reason: &str| {
            Ok(VoiceLent::Ended {
                reason: reason.into(),
            })
        };
        assert_eq!(hearing.try_recv(), ended(HUNG_UP));
        let mut ends = Ends {
            told,
            reason: HUNG_UP.into(),
        };
        ends.closed("the peer left");
        drop(ends);
        assert_eq!(hearing.try_recv(), ended("the peer left"));
    }

    #[test]
    fn a_room_hears_the_tracks_it_names_and_never_the_lent_one() {
        let hears = ["mic/".to_owned()];
        assert!(heard(&hears, "voice/18", "mic/15"));
        assert!(!heard(&hears, "voice/18", "cam/15"));
        assert!(!heard(&["voice/".to_owned()], "voice/18", "voice/18"));
    }

    #[test]
    fn who_is_here_and_who_speaks_is_told_on_each_change_only() {
        let mut people = People::default();
        let start = Instant::now();
        let room = |here: &[u64], speaking: &[u64], at_ms: u64| {
            Some(VoiceItem::Room {
                here: here.to_vec(),
                speaking: speaking.to_vec(),
                at_ms,
            })
        };
        assert_eq!(
            people.heard([(15, 0.), (18, 0.9)], 0, start),
            room(&[15, 18], &[], 0)
        );
        assert_eq!(people.heard([(15, 0.), (18, 0.9)], 20, start), None);
        let later = start + Duration::from_millis(200);
        let both = [(15, 0.), (18, 0.), (18, 0.9)];
        assert_eq!(people.heard(both, 200, later), room(&[15, 18], &[18], 200));
        assert_eq!(
            people.heard([(18, 0.9)], 220, later),
            room(&[18], &[18], 220)
        );
    }
}
