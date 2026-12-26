//! What a device leaves for its piece and what the piece asks, on every backend: the devices
//! listed, where a device is, the feeds of a camera and a microphone, and the release that lets
//! one go. A backend (backend.rs, in a browser web.rs) fills them.

use ducktape_locale::{Phrase, phrase};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError, Weak};

use futures_channel::mpsc as wake;

/// One camera, microphone or speaker: `id` opens it, `name` is shown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    pub id: String,
    pub name: Phrase,
    pub default: bool,
}

/// Which way a camera looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Facing {
    /// at the person: a laptop's own camera, a phone's front one
    Front,
    /// away from the person: a phone's back camera
    Back,
    /// plugged in (a USB camera): which way it looks is the person's
    External,
}

/// One camera as listed: the device and which way it looks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CameraDevice {
    pub device: Device,
    pub facing: Facing,
    pub(crate) handle: String,
}

/// What a microphone or speaker is, as the system says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AudioKind {
    /// a loudspeaker, which the microphone hears
    Speaker,
    /// a phone's earpiece
    Earpiece,
    /// headphones or a headset; an input: the headset's microphone
    Headphones,
    /// anything else, or what the system says nothing of
    Other,
}

/// One microphone or speaker as listed: the device and what it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AudioDevice {
    pub device: Device,
    pub kind: AudioKind,
}

/// Where a piece's device is.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Status {
    #[default]
    Starting,
    Live,
    Denied,
    Busy,
    /// The system stopped it for a while and gives it back by itself: why, in a line.
    Paused(Phrase),
    /// It went away while open: why, in a line, where the system says
    /// (a call took it), else empty.
    Gone(Phrase),
    NoDevice,
    Failed(Phrase),
}

impl Status {
    /// It failed as the system or a codec says.
    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn failed(fault: &dyn std::error::Error) -> Self {
        Status::Failed(theirs(fault))
    }
}

/// The system's or a codec's own words, an error of its: what the app says itself is a `phrase`.
#[cfg(not(target_family = "wasm"))]
pub(crate) fn theirs(fault: &dyn std::error::Error) -> Phrase {
    Phrase::as_is(fault.to_string())
}

/// What a view is refused with, beside its code.
pub(crate) fn in_english(why: Phrase) -> String {
    why.of(ducktape_locale::Tongue::English).to_string()
}

#[cfg(feature = "call")]
pub(crate) fn not_recorded(why: &str) -> Status {
    Status::Failed(phrase(
        format!("The recording failed: {why}"),
        format!("녹음하지 못했습니다: {why}"),
    ))
}

#[cfg(not(feature = "call"))]
pub(crate) fn records_nothing() -> Status {
    Status::Failed(phrase(
        "This app keeps no recordings.",
        "이 앱에서는 녹음할 수 없습니다.",
    ))
}

/// What is wrong with a speaker that is where `status` says, in a line; empty while nothing is.
pub fn speaker_problem(status: &Status) -> Phrase {
    match status {
        Status::Starting | Status::Live => Phrase::default(),
        Status::Denied => phrase(
            "The system refused the speaker.",
            "시스템이 스피커 사용을 거부했습니다.",
        ),
        Status::Busy => phrase(
            "Another app is using the speaker.",
            "다른 앱이 스피커를 쓰고 있습니다.",
        ),
        Status::NoDevice => phrase("No speaker found.", "스피커를 찾지 못했습니다."),
        Status::Gone(why) if why.is_empty() => {
            phrase("The speaker is gone.", "스피커 연결이 끊어졌습니다.")
        }
        Status::Gone(why) | Status::Paused(why) | Status::Failed(why) => why.clone(),
    }
}

/// A microphone piece's recording.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Playback {
    #[default]
    Idle,
    Recording,
    Playing,
    /// Its speaker did not play the recording or the monitor: why, in a line.
    Failed(Phrase),
}

/// One camera picture: BGRA rows, top to bottom, mirrored if asked.
/// ponytail: a copy per frame; a platform buffer (macOS `CVPixelBuffer`
/// into gpui's `surface`) is the zero-copy upgrade.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

impl Picture {
    /// The picture flipped left to right: a mirrored preview's picture as
    /// the camera saw it, for sending.
    #[cfg(feature = "call")]
    pub fn flip_horizontal(&mut self) {
        let row = self.width as usize * 4;
        for line in self.bgra.chunks_mut(row) {
            let pixels = line.len() / 4;
            for x in 0..pixels / 2 {
                let (a, b) = (x * 4, (pixels - 1 - x) * 4);
                for byte in 0..4 {
                    line.swap(a + byte, b + byte);
                }
            }
        }
    }
}

/// What a camera's thread leaves for its piece.
#[derive(Default)]
pub struct CameraFeed {
    /// The status and the device's name.
    status: Mutex<(Status, Phrase)>,
    /// The newest picture, not yet shown: the latest wins.
    picture: Mutex<Option<Picture>>,
    /// How wide and tall the last picture is, drawn already or not.
    picture_size: Mutex<Option<[u32; 2]>>,
    pub mirror: AtomicBool,
    /// Whether the pictures are read for something small held close, which a camera that can draws
    /// nearer ([`crate::backend::Source::draw_near`]).
    pub near: AtomicBool,
    /// Whether the piece is being drawn: its pictures are wanted. Off, the
    /// thread still drains the camera but converts nothing (a hidden or
    /// minimised window costs no picture work).
    pub wanted: AtomicBool,
    /// Set when the piece is gone: the thread releases the camera.
    pub stop: AtomicBool,
    on_stop: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    taps: Mutex<Vec<Weak<Kept>>>,
    pub sound: Sound,
    piece_wake: Wake,
    encoder_wake: Wake,
}

/// A reader of a feed's pictures beside its piece, as a call's encoder is:
/// each holds its own newest picture, as it was shown (mirrored if asked),
/// and is woken as one comes. The camera's thread converts pictures while
/// any is held, drawn or not, and one let go says nothing of another.
pub struct Tap {
    kept: Arc<Kept>,
    left: wake::Receiver<()>,
}

#[derive(Default)]
struct Kept {
    picture: Mutex<Option<Picture>>,
    wake: Wake,
}

impl Tap {
    pub fn take_picture(&self) -> Option<Picture> {
        self.kept.picture.lock().expect("feed tap").take()
    }
}

impl futures_lite::Stream for Tap {
    type Item = ();

    fn poll_next(
        mut self: Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<()>> {
        Pin::new(&mut self.left).poll_next(cx)
    }
}

/// One reader's wake: told on each change, the changes it has not heard yet coalesced into
/// one; a reader that listens again takes the place of the one before.
#[derive(Default)]
struct Wake(Mutex<Option<wake::Sender<()>>>);

impl Wake {
    fn tell(&self) {
        if let Some(listener) = self.0.lock().expect("feed wake").as_mut() {
            let _ = listener.try_send(());
        }
    }

    fn listen(&self) -> wake::Receiver<()> {
        let (listener, heard) = wake::channel(0);
        *self.0.lock().expect("feed wake") = Some(listener);
        heard
    }
}

impl CameraFeed {
    pub fn status(&self) -> (Status, Phrase) {
        self.status.lock().expect("feed status").clone()
    }

    pub fn set_status(&self, status: Status) {
        self.status.lock().expect("feed status").0 = status;
        self.piece_wake.tell();
        self.encoder_wake.tell();
    }

    pub fn set_device(&self, name: Phrase) {
        self.status.lock().expect("feed status").1 = name;
        self.piece_wake.tell();
    }

    pub fn show(&self, picture: Picture) {
        *self.picture_size.lock().expect("feed picture size") =
            Some([picture.width, picture.height]);
        *self.picture.lock().expect("feed picture") = Some(picture);
        self.piece_wake.tell();
    }

    pub(crate) fn picture_waits(&self) -> bool {
        self.picture.lock().expect("feed picture").is_some()
    }

    pub(crate) fn picture_size(&self) -> Option<[u32; 2]> {
        *self.picture_size.lock().expect("feed picture size")
    }

    pub(crate) fn take_picture(&self) -> Option<Picture> {
        self.picture.lock().expect("feed picture").take()
    }

    pub(crate) fn listen_as_piece(&self) -> wake::Receiver<()> {
        self.piece_wake.listen()
    }

    pub fn tap(&self) -> Tap {
        let kept = Arc::new(Kept::default());
        let left = kept.wake.listen();
        let mut taps = self.taps.lock().expect("feed taps");
        taps.retain(|tap| tap.strong_count() > 0);
        taps.push(Arc::downgrade(&kept));
        Tap { kept, left }
    }

    pub(crate) fn read(&self) -> bool {
        let tapped = |tap: &Weak<Kept>| tap.strong_count() > 0;
        self.wanted.load(Ordering::Relaxed)
            || self.taps.lock().expect("feed taps").iter().any(tapped)
    }

    pub(crate) fn give(&self, picture: Picture) {
        for tap in self.taps.lock().expect("feed taps").iter() {
            if let Some(kept) = tap.upgrade() {
                *kept.picture.lock().expect("feed tap") = Some(picture.clone());
                kept.wake.tell();
            }
        }
        self.show(picture);
    }

    #[cfg(feature = "call")]
    pub fn listen_as_encoder(&self) -> wake::Receiver<()> {
        self.encoder_wake.listen()
    }
}

pub const SOUND_FRAME: usize = 960;
const SOUND_QUEUE: usize = 50;

#[derive(Default)]
pub struct Sound {
    pub wanted: AtomicBool,
    held: Mutex<Heard>,
}

#[derive(Default)]
struct Heard {
    pending: Vec<f32>,
    reader: Option<wake::Sender<Vec<f32>>>,
}

impl Sound {
    pub fn hear(&self) -> wake::Receiver<Vec<f32>> {
        let (reader, heard) = wake::channel(SOUND_QUEUE);
        let mut held = self.held.lock().expect("feed sound");
        held.pending.clear();
        held.reader = Some(reader);
        heard
    }

    #[cfg_attr(
        not(any(target_os = "macos", target_family = "wasm", test)),
        allow(dead_code)
    )]
    pub(crate) fn push(&self, samples: &[f32]) {
        let mut held = self.held.lock().expect("feed sound");
        let Heard { pending, reader } = &mut *held;
        let Some(tell) = reader.as_mut() else {
            return;
        };
        pending.extend_from_slice(samples);
        let mut gone = false;
        while pending.len() >= SOUND_FRAME && !gone {
            let frame = pending.drain(..SOUND_FRAME).collect();
            gone = tell
                .try_send(frame)
                .is_err_and(|refused| refused.is_disconnected());
        }
        if gone {
            pending.clear();
            *reader = None;
        }
    }
}

/// What a microphone's thread leaves for its piece, and what it asks.
#[derive(Default)]
pub struct MicFeed {
    status: Mutex<(Status, Phrase)>,
    /// The level, 0 to 1 (-60 to 0 dBFS), as `f32` bits.
    level: AtomicU32,
    muted: AtomicBool,
    playback: Mutex<Playback>,
    taken: Mutex<Option<Taken>>,
    loudest: Mutex<Option<Loudest>>,
    pub(crate) monitor: AtomicBool,
    pub(crate) silenced: AtomicBool,
    #[cfg_attr(target_family = "wasm", allow(dead_code))]
    pub(crate) ended: Mutex<Option<Status>>,
    /// The speaker a recording and the monitor play on (an id this crate
    /// listed; `None`: the default), read each time one starts: another
    /// moves them without the microphone closing.
    output: Mutex<Option<String>>,
    /// What the piece asked last, not yet done.
    ask: Mutex<Option<Ask>>,
    pub stop: AtomicBool,
    owner_wake: Wake,
    asked_wake: Wake,
    piece_wake: Wake,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Taken {
    pub bytes: Arc<Vec<u8>>,
    pub ms: u64,
}

/// The loudest of a take since it was last told, 0 to 1, and how long the take is by now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Loudest {
    pub level: f32,
    pub at_ms: u64,
}

/// What a microphone piece asks of its thread.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    Take,
    Keep,
    /// Record this many seconds, then play them back.
    Record(u8),
    /// End a recording or a playback.
    Stop,
}

impl MicFeed {
    pub fn level(&self) -> f32 {
        f32::from_bits(self.level.load(Ordering::Relaxed))
    }

    pub(crate) fn muted(&self) -> bool {
        self.muted.load(Ordering::Relaxed)
    }

    #[cfg(feature = "call")]
    pub fn set_muted(&self, muted: bool) {
        self.muted.store(muted, Ordering::Relaxed);
        self.set_level(0.);
    }

    pub fn set_level(&self, level: f32) {
        self.level.store(level.to_bits(), Ordering::Relaxed);
        self.piece_wake.tell();
    }

    pub fn status(&self) -> (Status, Phrase) {
        self.status.lock().expect("feed status").clone()
    }

    pub fn set_status(&self, status: Status, device: Phrase) {
        let quiet = status != Status::Live;
        *self.status.lock().expect("feed status") = (status, device);
        if quiet {
            self.level.store(0f32.to_bits(), Ordering::Relaxed);
        }
        self.piece_wake.tell();
        self.asked_wake.tell();
    }

    pub(crate) fn playback(&self) -> Playback {
        self.playback.lock().expect("feed playback").clone()
    }

    pub(crate) fn set_playback(&self, playback: Playback) {
        *self.playback.lock().expect("feed playback") = playback;
        self.piece_wake.tell();
    }

    pub(crate) fn taken(&self) -> Option<Taken> {
        self.taken.lock().expect("feed take").clone()
    }

    #[cfg(feature = "call")]
    pub(crate) fn take_began(&self) {
        *self.taken.lock().expect("feed take") = None;
        *self.loudest.lock().expect("feed take's level") = None;
        self.set_playback(Playback::Recording);
    }

    #[cfg(feature = "call")]
    pub(crate) fn take_heard(&self, level: f32, at_ms: u64) {
        let mut loudest = self.loudest.lock().expect("feed take's level");
        let level = loudest.map_or(level, |before| before.level.max(level));
        *loudest = Some(Loudest { level, at_ms });
        drop(loudest);
        self.piece_wake.tell();
    }

    #[cfg(feature = "call")]
    pub(crate) fn take_ended(&self, taken: Option<Taken>) {
        *self.taken.lock().expect("feed take") = taken;
        self.set_playback(Playback::Idle);
    }

    pub(crate) fn take_level(&self) -> Option<Loudest> {
        self.loudest.lock().expect("feed take's level").take()
    }

    pub(crate) fn output(&self) -> Option<String> {
        self.output.lock().expect("feed output").clone()
    }

    pub(crate) fn set_output(&self, output: Option<String>) {
        *self.output.lock().expect("feed output") = output;
        self.asked_wake.tell();
    }

    pub(crate) fn ask(&self, ask: Ask) {
        *self.ask.lock().expect("feed ask") = Some(ask);
        self.asked_wake.tell();
    }

    pub(crate) fn take_ask(&self) -> Option<Ask> {
        self.ask.lock().expect("feed ask").take()
    }

    #[cfg(feature = "test-support")]
    pub(crate) fn asked(&self) -> Option<Ask> {
        *self.ask.lock().expect("feed ask")
    }

    pub(crate) fn listen_as_piece(&self) -> wake::Receiver<()> {
        self.piece_wake.listen()
    }

    #[cfg_attr(target_family = "wasm", allow(dead_code))]
    pub(crate) fn listen_for_asks(&self) -> wake::Receiver<()> {
        self.asked_wake.listen()
    }

    #[cfg_attr(target_family = "wasm", allow(dead_code))]
    pub(crate) fn wake_asked(&self) {
        self.asked_wake.tell();
    }

    /// The piece's monitor, on or off, asked as often as it likes: on
    /// plays what the microphone hears straight back, unless it was
    /// turned off under the piece ([`MicFeed::silence`]), which holds
    /// until the piece asks it off.
    pub fn ask_monitor(&self, on: bool) {
        if !on {
            self.silenced.store(false, Ordering::Relaxed);
        }
        self.monitor.store(on, Ordering::Relaxed);
        self.asked_wake.tell();
    }

    /// Whether the monitor plays: asked on, and not turned off since.
    pub fn monitoring(&self) -> bool {
        self.monitor.load(Ordering::Relaxed) && !self.silenced.load(Ordering::Relaxed)
    }

    /// Whether the monitor was turned off under its piece
    /// ([`MicFeed::silence`]): held off until the piece asks it off.
    pub fn monitor_stopped(&self) -> bool {
        self.silenced.load(Ordering::Relaxed)
    }

    pub(crate) fn silence(&self) {
        self.silenced.store(true, Ordering::Relaxed);
        self.piece_wake.tell();
        self.asked_wake.tell();
    }

    /// A monitor begins: why the last sound did not play is over.
    pub(crate) fn monitor_began(&self) {
        let failed = matches!(self.playback(), Playback::Failed(_));
        if failed {
            self.set_playback(Playback::Idle);
        }
    }

    /// The monitor's speaker did not play it: held off until the piece asks it off.
    pub(crate) fn monitor_failed(&self, why: Phrase) {
        self.set_playback(Playback::Failed(why));
        self.silence();
    }

    #[cfg_attr(target_family = "wasm", allow(dead_code))]
    pub(crate) fn end(&self, why: Status) {
        self.ended.lock().expect("feed ended").get_or_insert(why);
        self.owner_wake.tell();
    }

    #[cfg(test)]
    pub(crate) fn ended(&self) -> Option<Status> {
        self.ended.lock().unwrap().clone()
    }

    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn take_end(&self) -> Option<Status> {
        self.ended.lock().expect("feed ended").take()
    }

    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn has_ended(&self) -> bool {
        self.ended.lock().expect("feed ended").is_some()
    }

    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn wake(&self) {
        self.owner_wake.tell();
    }

    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn listen_as_owner(&self) -> wake::Receiver<()> {
        self.owner_wake.listen()
    }
}

pub(crate) struct Lease(Mutex<Option<Box<dyn FnOnce() + Send>>>);

impl Lease {
    pub(crate) fn new(end: impl FnOnce() + Send + 'static) -> Arc<Self> {
        Arc::new(Self(Mutex::new(Some(Box::new(end)))))
    }

    pub(crate) fn end(&self) {
        let end = self.0.lock().unwrap_or_else(PoisonError::into_inner).take();
        if let Some(end) = end {
            end();
        }
    }

    #[cfg(feature = "test-support")]
    pub(crate) fn ended(&self) -> bool {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_none()
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        self.end();
    }
}

impl CameraFeed {
    pub(crate) fn stopping(self: &Arc<Self>) -> Arc<Lease> {
        let feed = self.clone();
        Lease::new(move || {
            feed.stop.store(true, Ordering::Relaxed);
            let stopped = feed.on_stop.lock().expect("feed stop").take();
            if let Some(stopped) = stopped {
                stopped();
            }
        })
    }

    #[cfg_attr(
        not(any(target_os = "macos", target_os = "ios", target_family = "wasm", test)),
        allow(dead_code)
    )]
    pub(crate) fn once_stopped(&self, told: impl FnOnce() + Send + 'static) {
        *self.on_stop.lock().expect("feed stop") = Some(Box::new(told));
        if self.stop.load(Ordering::Relaxed) {
            let stopped = self.on_stop.lock().expect("feed stop").take();
            if let Some(stopped) = stopped {
                stopped();
            }
        }
    }
}

impl MicFeed {
    #[cfg_attr(
        all(not(feature = "call"), not(target_family = "wasm")),
        allow(dead_code)
    )]
    pub(crate) fn stopping(self: &Arc<Self>) -> Arc<Lease> {
        let feed = self.clone();
        Lease::new(move || feed.let_go())
    }

    pub(crate) fn let_go(&self) {
        self.stop.store(true, Ordering::Relaxed);
        self.asked_wake.tell();
    }
}

pub struct Release(pub(crate) Arc<Lease>);

impl Drop for Release {
    fn drop(&mut self) {
        self.0.end();
    }
}

pub(crate) const MAX_RECORD_SECONDS: u8 = 10;

pub(crate) fn recorded(rate: u32, seconds: u8) -> usize {
    rate as usize * usize::from(seconds.clamp(1, MAX_RECORD_SECONDS))
}

pub(crate) fn chime(rate: u32) -> Vec<f32> {
    let rate = rate.max(1) as f32;
    let note = (rate * 0.3) as usize;
    let fade = (rate * 0.01) as usize;
    let amplitude = 10f32.powf(-12. / 20.);
    [440f32, 660.]
        .into_iter()
        .flat_map(|pitch| {
            (0..note).map(move |at| {
                let edge = at.min(note - 1 - at).min(fade) as f32 / fade.max(1) as f32;
                let phase = std::f32::consts::TAU * pitch * at as f32 / rate;
                amplitude * edge * phase.sin()
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{
        CameraFeed, MicFeed, Picture, Playback, SOUND_FRAME, Sound, Status, speaker_problem,
    };
    use futures_lite::StreamExt as _;
    use futures_lite::future::{block_on, poll_once};
    use std::sync::{Arc, mpsc};

    #[test]
    fn a_reader_letting_go_after_another_began_leaves_it_its_pictures() {
        let feed = CameraFeed::default();
        assert!(!feed.read(), "neither drawn nor tapped");
        let old = feed.tap();
        let mut new = feed.tap();
        drop(old);
        assert!(feed.read(), "the new one is still held");
        let picture = Picture {
            width: 1,
            height: 1,
            bgra: vec![0; 4],
        };
        feed.give(picture.clone());
        assert_eq!(block_on(new.next()), Some(()));
        assert_eq!(new.take_picture(), Some(picture));
        assert_eq!(new.take_picture(), None, "taken once");
        drop(new);
        assert!(!feed.read());
    }

    #[test]
    fn a_camera_let_go_is_told_at_once_also_while_it_still_opens() {
        let feed = Arc::new(CameraFeed::default());
        let (tell, told) = mpsc::channel();
        let again = tell.clone();
        let lease = feed.stopping();
        feed.once_stopped(move || {
            let _ = tell.send("open");
        });
        assert!(told.try_recv().is_err());
        drop(lease);
        assert_eq!(told.try_recv(), Ok("open"));
        feed.once_stopped(move || {
            let _ = again.send("opened after");
        });
        assert_eq!(told.try_recv(), Ok("opened after"));
    }

    #[test]
    fn a_monitor_that_failed_stops_and_its_failure_ends_as_one_begins_again() {
        let feed = MicFeed::default();
        feed.ask_monitor(true);
        feed.monitor_began();
        assert_eq!(feed.playback(), Playback::Idle);
        feed.monitor_failed(speaker_problem(&Status::NoDevice));
        assert_eq!(
            feed.playback(),
            Playback::Failed(speaker_problem(&Status::NoDevice))
        );
        assert!(!feed.monitoring() && feed.monitor_stopped());
        feed.monitor_began();
        assert_eq!(feed.playback(), Playback::Idle);
        feed.set_playback(Playback::Playing);
        feed.monitor_began();
        assert_eq!(feed.playback(), Playback::Playing, "a recording plays on");
    }

    #[cfg(feature = "call")]
    #[test]
    fn slices_not_told_yet_are_told_as_one_at_the_length_the_take_has_now() {
        let feed = MicFeed::default();
        feed.take_began();
        assert_eq!(feed.take_level(), None);
        for (level, at_ms) in [(0.25, 100), (0.75, 200), (0.5, 300)] {
            feed.take_heard(level, at_ms);
        }
        let loudest = super::Loudest {
            level: 0.75,
            at_ms: 300,
        };
        assert_eq!(feed.take_level(), Some(loudest));
        assert_eq!(feed.take_level(), None);
    }

    #[test]
    fn sound_reaches_its_reader_a_whole_frame_at_a_time() {
        let sound = Sound::default();
        sound.push(&[1.0; SOUND_FRAME]);
        let mut heard = sound.hear();
        let mut next = || block_on(poll_once(heard.next())).flatten();
        sound.push(&[0.5; SOUND_FRAME + 10]);
        assert_eq!(next().map(|frame| frame.len()), Some(SOUND_FRAME));
        assert!(next().is_none(), "a part frame waits");
        sound.push(&[0.25; SOUND_FRAME - 10]);
        let frame = next().expect("the rest makes a frame");
        assert_eq!((frame[0], frame[SOUND_FRAME - 1]), (0.5, 0.25));
    }

    #[test]
    fn a_reader_gone_lets_the_sound_go() {
        let sound = Sound::default();
        drop(sound.hear());
        sound.push(&[0.0; SOUND_FRAME * 2]);
        assert!(sound.held.lock().unwrap().reader.is_none());
    }
}
