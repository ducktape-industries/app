//! THE SEAM: every call into a capture or playback library, and nothing of
//! gpui. Cameras through our own capture (V4L2 on Linux in `v4l2.rs`,
//! AVFoundation on macOS and iOS in `apple.rs`, Camera2 on Android in
//! `android.rs`) driven by one stream loop here,
//! microphones and speakers through cpal; each device kind has one owner
//! (`owner.rs`) whose session for each leased device leaves what it has in each lease's feed
//! ([`CameraFeed`], [`MicFeed`]) for the gpui side to read. Another backend replaces this file and those
//! two: the feeds, [`Device`], [`Status`] and the four functions are the
//! whole surface (each OS lists its own microphones and speakers:
//! `platform::audio_devices`).
use ducktape_locale::{Both, Phrase, Tongue, phrase};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait as _, StreamTrait as _};

pub use crate::feed::*;
use crate::owner::{Owner, Sink};
use crate::platform;
use crate::speaker::{self, Queued, Told};

/// What holds the system's audio while a stream of it is open.
pub(crate) enum Holds<'a> {
    #[cfg_attr(not(target_os = "ios"), allow(dead_code))]
    Microphone(&'a Arc<MicFeed>, Option<&'a str>),
    #[cfg_attr(not(target_os = "ios"), allow(dead_code))]
    Speaker(Arc<dyn Fn(Status) + Send + Sync>),
}

pub(crate) struct Moved {
    pub(crate) heard: Option<Device>,
    pub(crate) to_loudspeaker: bool,
}

pub(crate) fn moved(feed: &MicFeed, named: Option<&str>, moved: Moved) {
    if moved.to_loudspeaker && feed.monitoring() {
        feed.silence();
    }
    let (status, _) = feed.status();
    match (named, moved.heard) {
        (Some(named), heard) if heard.as_ref().is_none_or(|heard| heard.id != named) => {
            if matches!(status, Status::Starting | Status::Live) {
                feed.end(Status::Gone(phrase(
                    "The microphone you picked is no longer in use.",
                    "고르신 마이크를 더 이상 쓰고 있지 않습니다.",
                )));
            }
        }
        (None, Some(heard)) => feed.set_status(status, heard.name),
        _ => {}
    }
    feed.wake();
}

static CAMERAS: Owner<CameraFeed> = Owner::new("av-camera", serve_camera);
static MICROPHONES: Owner<dyn Hears> = Owner::new("av-microphone", serve_microphone);

pub(crate) trait Hears: Sink {
    fn heard(&self, mono: &[f32], rate: u32);
    fn route(&self) -> Arc<MicFeed>;
}

impl Sink for CameraFeed {
    fn told(&self, status: &Status, device: &Phrase) {
        self.set_device(device.clone());
        self.set_status(status.clone());
    }
}

struct Metered {
    feed: Arc<MicFeed>,
    recording: Mutex<Option<Recording>>,
    monitor: Mutex<Option<Arc<Queued>>>,
    rate: AtomicU32,
}

enum Recording {
    Echo {
        seconds: u8,
        samples: Vec<f32>,
    },
    #[cfg(feature = "call")]
    Kept(crate::take::Slice),
}

impl Metered {
    fn new(feed: Arc<MicFeed>) -> Self {
        Self {
            feed,
            recording: Mutex::default(),
            monitor: Mutex::default(),
            rate: AtomicU32::new(0),
        }
    }

    fn take_recorded(&self, rate: u32) -> Option<Vec<f32>> {
        let whole = |recording: &mut Recording| match recording {
            Recording::Echo { seconds, samples } => samples.len() >= recorded(rate, *seconds),
            #[cfg(feature = "call")]
            Recording::Kept(_) => false,
        };
        let mut recording = self.recording.lock().expect("recording");
        match recording.take_if(whole)? {
            Recording::Echo { samples, .. } => Some(samples),
            #[cfg(feature = "call")]
            Recording::Kept(_) => None,
        }
    }

    #[cfg(feature = "call")]
    fn next_slice(&self, last: bool) -> Option<(Vec<f32>, f32)> {
        let ready = |slice: &crate::take::Slice| last || slice.whole();
        match &mut *self.recording.lock().expect("recording") {
            Some(Recording::Kept(slice)) if ready(slice) => Some(slice.next()),
            _ => None,
        }
    }
}

impl Sink for Metered {
    fn told(&self, status: &Status, device: &Phrase) {
        self.feed.set_status(status.clone(), device.clone());
    }
}

impl Hears for Metered {
    fn heard(&self, mono: &[f32], rate: u32) {
        let first = self.rate.swap(rate, Ordering::Relaxed) == 0;
        let power = mono.iter().map(|s| s * s).sum::<f32>() / mono.len().max(1) as f32;
        let db = 10.0 * power.max(1e-10).log10();
        let level = ((db + 60.0) / 60.0).clamp(0.0, 1.0);
        self.feed.set_level(level);
        let whole = match &mut *self.recording.lock().expect("recording") {
            Some(Recording::Echo { seconds, samples }) => {
                let wanted = recorded(rate, *seconds);
                let room = wanted.saturating_sub(samples.len());
                samples.extend(mono.iter().take(room));
                samples.len() >= wanted
            }
            #[cfg(feature = "call")]
            Some(Recording::Kept(slice)) => {
                slice.hear(mono, rate, level);
                slice.whole()
            }
            None => false,
        };
        if let Some(monitor) = &*self.monitor.lock().expect("monitor") {
            monitor.push_newest(mono);
        }
        if first || whole {
            self.feed.wake_asked();
        }
    }

    fn route(&self) -> Arc<MicFeed> {
        self.feed.clone()
    }
}

#[cfg(feature = "call")]
pub(crate) fn lease_microphone_to(device: Option<String>, sink: Arc<dyn Hears>) -> Arc<Lease> {
    MICROPHONES.lease(device, sink)
}

#[cfg(feature = "test-support")]
pub fn leased(device: &str) -> usize {
    CAMERAS.leased(device) + MICROPHONES.leased(device)
}

const MAX_ID_BYTES: usize = 256;

pub(crate) fn nameable(device: &Device) -> bool {
    device.id.len() <= MAX_ID_BYTES
}

/// The cameras the system lists now; the first is the default.
pub fn cameras() -> Result<Vec<CameraDevice>, String> {
    let found = platform::cameras()?;
    Ok(found
        .into_iter()
        .filter(|camera| nameable(&camera.device))
        .collect())
}

pub(crate) fn lease_camera(device: Option<String>, feed: Arc<CameraFeed>) -> Arc<Lease> {
    CAMERAS.lease(device, feed)
}

fn serve_camera(owner: &'static Owner<CameraFeed>, device: &Option<String>) -> Option<Status> {
    let to = Cameras(device);
    let mut listed = cameras().unwrap_or_default().into_iter();
    let found = match device {
        Some(id) => listed.find(|camera| &camera.device.id == id),
        None => listed.next(),
    };
    let Some(found) = found else {
        return Some(Status::NoDevice);
    };
    if !platform::camera_allowed() {
        return Some(Status::Denied);
    }
    owner.set_device(device, found.device.name.clone());
    reopened(
        || match owner.wants(device) {
            true => Ok(stream(platform::open(&found.handle)?, &to)),
            false => Ok(None),
        },
        || owner.set_status(device, Status::Starting),
    )
}

/// How a camera's stream ended, let go aside.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum End {
    /// It showed pictures and stopped, and nothing says why.
    Silent,
    /// The system has it paused, and someone asks for it anew.
    AskedAgain,
    Said(Status),
}

impl End {
    fn told(self) -> Status {
        match self {
            End::Silent | End::AskedAgain => Status::Gone(Phrase::default()),
            End::Said(status) => status,
        }
    }
}

fn reopened(
    mut serve: impl FnMut() -> Result<Option<End>, Status>,
    starting: impl Fn(),
) -> Option<Status> {
    let mut lost = None;
    loop {
        match serve() {
            Ok(Some(End::Silent)) => lost = Some(End::Silent),
            Ok(Some(End::AskedAgain)) => lost = None,
            Ok(ended) => return ended.map(End::told),
            Err(unopened) => return Some(lost.map_or(unopened, End::told)),
        }
        starting();
    }
}

pub(crate) trait Source {
    fn next(&mut self, wait: Duration, wanted: bool, mirror: bool) -> Result<Got, Status>;

    /// What stands closer than the lens focuses drawn nearer from farther off, or as before.
    fn draw_near(&mut self, _near: bool) {}
}

pub(crate) enum Got {
    Nothing,
    Frame,
    Picture(Picture),
    /// The system stopped it for a while, and why; the same source goes on once it is given back.
    #[cfg_attr(not(any(target_os = "ios", test)), allow(dead_code))]
    Paused(Phrase),
    /// The system gave it back.
    #[cfg_attr(not(any(target_os = "ios", test)), allow(dead_code))]
    Resumed,
}

#[cfg(any(
    target_os = "linux",
    target_os = "macos",
    target_os = "android",
    target_os = "ios"
))]
pub(crate) fn start_screen(feed: Arc<CameraFeed>) {
    #[cfg(target_os = "ios")]
    use crate::broadcast::open;
    #[cfg(target_os = "android")]
    use crate::projection::open;
    #[cfg(target_os = "macos")]
    use crate::sck::open;
    #[cfg(target_os = "linux")]
    use crate::x11::open;
    let unstarted = feed.clone();
    let spawned = std::thread::Builder::new()
        .name("av-screen".into())
        .spawn(move || {
            #[cfg(target_os = "linux")]
            if crate::wayland::session() {
                return shared(crate::wayland::open(&feed), &feed);
            }
            shared(open(&feed), &feed)
        });
    if let Err(error) = spawned {
        unstarted.set_status(Status::failed(&error));
    }
}

#[cfg(any(
    target_os = "linux",
    target_os = "macos",
    target_os = "android",
    target_os = "ios"
))]
fn shared(opened: Result<impl Source, Status>, feed: &Arc<CameraFeed>) {
    let ended = match opened {
        Ok(screen) => stream(screen, feed).map(End::told),
        Err(status) => Some(status),
    };
    if let Some(status) = ended {
        feed.set_status(status);
    }
}

pub(crate) const CAMERA_STOP_POLL_INTERVAL: Duration = Duration::from_millis(100);
pub(crate) const CAMERA_FRAME_SILENCE_TIMEOUT: Duration = Duration::from_millis(1500);
pub(crate) const CAMERA_FIRST_FRAME_TIMEOUT: Duration = Duration::from_secs(5);

pub(crate) trait Pictures {
    fn keep(&self) -> bool;
    fn feeds(&self) -> Vec<Arc<CameraFeed>>;
    fn tell(&self, status: Status);
    fn asked_again(&self) -> bool;
}

impl Pictures for Arc<CameraFeed> {
    fn keep(&self) -> bool {
        !self.stop.load(Ordering::Relaxed)
    }

    fn feeds(&self) -> Vec<Arc<CameraFeed>> {
        vec![self.clone()]
    }

    fn tell(&self, status: Status) {
        self.set_status(status);
    }

    fn asked_again(&self) -> bool {
        false
    }
}

struct Cameras<'a>(&'a Option<String>);

impl Pictures for Cameras<'_> {
    fn keep(&self) -> bool {
        CAMERAS.wants(self.0)
    }

    fn feeds(&self) -> Vec<Arc<CameraFeed>> {
        CAMERAS.sinks(self.0)
    }

    fn tell(&self, status: Status) {
        CAMERAS.set_status(self.0, status);
    }

    fn asked_again(&self) -> bool {
        CAMERAS.asked_again(self.0)
    }
}

/// What a stream waits for: a picture, for so long since then, or the system to give the camera
/// back, for as long as that takes. Only the system's word ends a pause: a picture that was on its
/// way as the camera stopped may come after it, and is let go.
enum Awaits {
    First(Instant),
    Next(Instant),
    Resume,
}

impl Awaits {
    fn over(&self) -> Option<End> {
        match self {
            Awaits::First(since) if since.elapsed() > CAMERA_FIRST_FRAME_TIMEOUT => {
                Some(End::Said(Status::Failed(phrase(
                    "The camera sent no picture.",
                    "카메라에서 영상이 오지 않습니다.",
                ))))
            }
            Awaits::Next(since) if since.elapsed() > CAMERA_FRAME_SILENCE_TIMEOUT => {
                Some(End::Silent)
            }
            _ => None,
        }
    }
}

pub(crate) fn stream(mut camera: impl Source, to: &impl Pictures) -> Option<End> {
    let mut awaits = Awaits::First(Instant::now());
    let ended = loop {
        if !to.keep() {
            break None;
        }
        if to.asked_again() {
            break Some(End::AskedAgain);
        }
        let feeds = to.feeds();
        let wanted = feeds.iter().any(|feed| feed.read());
        let mirror = feeds
            .first()
            .is_some_and(|feed| feed.mirror.load(Ordering::Relaxed));
        camera.draw_near(feeds.iter().any(|feed| feed.near.load(Ordering::Relaxed)));
        let got = camera.next(CAMERA_STOP_POLL_INTERVAL, wanted, mirror);
        match got {
            Err(status) => break Some(End::Said(status)),
            Ok(Got::Nothing) => {
                if let Some(over) = awaits.over() {
                    break Some(over);
                }
            }
            Ok(Got::Paused(why)) => {
                awaits = Awaits::Resume;
                to.tell(Status::Paused(why));
            }
            Ok(Got::Resumed) => {
                awaits = Awaits::First(Instant::now());
                to.tell(Status::Starting);
            }
            Ok(Got::Frame | Got::Picture(_)) if matches!(awaits, Awaits::Resume) => {}
            Ok(got) => {
                if !matches!(awaits, Awaits::Next(_)) {
                    to.tell(Status::Live);
                }
                awaits = Awaits::Next(Instant::now());
                if let Got::Picture(picture) = got
                    && let Some((newest, others)) = feeds.split_first()
                {
                    for feed in others {
                        feed.give(picture.clone());
                    }
                    newest.give(picture);
                }
            }
        }
    };
    drop(camera);
    ended
}

pub(crate) fn lease_microphone(device: Option<String>, feed: Arc<MicFeed>) -> Arc<Lease> {
    let metered = Arc::new(Metered::new(feed.clone()));
    let lease = MICROPHONES.lease(device, metered.clone());
    let spawned = std::thread::Builder::new()
        .name("av-meter".into())
        .spawn(move || meter(&metered, speaker::lease));
    if let Err(error) = spawned {
        feed.set_playback(Playback::Failed(theirs(&error)));
    }
    Lease::new(move || {
        lease.end();
        feed.let_go();
    })
}

pub(crate) fn refused(error: &cpal::Error) -> Status {
    match error.kind() {
        cpal::ErrorKind::DeviceBusy => Status::Busy,
        cpal::ErrorKind::PermissionDenied => Status::Denied,
        cpal::ErrorKind::DeviceNotAvailable => Status::NoDevice,
        _ => Status::Failed(Phrase::as_is(
            error.to_string().chars().take(200).collect::<String>(),
        )),
    }
}

const MICROPHONE: Both<&str> = Both::new("microphone", "마이크");
pub(crate) const SPEAKER: Both<&str> = Both::new("speaker", "스피커");

fn ended(error: &cpal::Error, device: Both<&str>) -> Status {
    let (en, ko) = (device.of(Tongue::English), device.of(Tongue::Korean));
    match error.kind() {
        cpal::ErrorKind::DeviceNotAvailable => Status::Gone(phrase(
            format!("The {en} was disconnected."),
            format!("{ko} 연결이 끊어졌습니다."),
        )),
        cpal::ErrorKind::StreamInvalidated => Status::Gone(phrase(
            format!("The system stopped the {en}."),
            format!("시스템이 {ko}를 껐습니다."),
        )),
        _ => refused(error),
    }
}

/// What an open audio stream's error means for it.
pub(crate) enum StreamEvent {
    /// The stream goes on as it is.
    Kept,
    /// The system moved the stream to another device.
    Moved,
    /// The stream ended, for the reason given.
    Ended(Status),
}

pub(crate) fn stream_event(
    error: &cpal::Error,
    routed_in_place: bool,
    device: Both<&str>,
) -> StreamEvent {
    match error.kind() {
        cpal::ErrorKind::DeviceChanged | cpal::ErrorKind::StreamInvalidated if routed_in_place => {
            StreamEvent::Kept
        }
        cpal::ErrorKind::DeviceChanged => StreamEvent::Moved,
        cpal::ErrorKind::DeviceNotAvailable
        | cpal::ErrorKind::BackendError
        | cpal::ErrorKind::StreamInvalidated => StreamEvent::Ended(ended(error, device)),
        _ => StreamEvent::Kept,
    }
}

fn serve_microphone(owner: &'static Owner<dyn Hears>, device: &Option<String>) -> Option<Status> {
    let route = owner.sinks(device).first()?.route();
    let host = cpal::default_host();
    let prepared = match platform::prepare(device.as_deref()) {
        Ok(prepared) => prepared,
        Err(status) => return Some(status),
    };
    let named = prepared.device().or(device.as_deref());
    let Some(input) = platform::find(&host, named, true) else {
        return Some(Status::NoDevice);
    };
    if !platform::microphone_allowed() {
        return Some(Status::Denied);
    }
    if !owner.wants(device) {
        return None;
    }
    let session = match platform::activate(Holds::Microphone(&route, device.as_deref())) {
        Ok(session) => session,
        Err(status) => return Some(status),
    };
    let name = platform::input_name(&input);
    let config = match input.default_input_config() {
        Ok(config) => config,
        Err(error) => return Some(refused(&error)),
    };
    let stream = match capture(owner, &input, device.as_deref(), &config, route.clone()) {
        Ok(stream) => stream,
        Err(status) => return Some(status),
    };
    if let Err(error) = stream.play() {
        return Some(refused(&error));
    }
    held(owner, device, &route, (stream, session, prepared), name)
}

fn held(
    owner: &'static Owner<dyn Hears>,
    device: &Option<String>,
    route: &Arc<MicFeed>,
    open: impl Sized,
    mut named: Phrase,
) -> Option<Status> {
    let mut woken = route.listen_as_owner();
    let wake = route.clone();
    owner.on_change(device, move || wake.wake());
    let (status, _) = route.status();
    route.set_status(status, named.clone());
    owner.set_device(device, named.clone());
    owner.set_status(device, Status::Live);
    while owner.wants(device) && !route.has_ended() {
        if futures_lite::future::block_on(futures_lite::StreamExt::next(&mut woken)).is_none() {
            break;
        }
        let (_, now) = route.status();
        if now != named {
            named = now;
            owner.set_device(device, named.clone());
        }
    }
    drop(open);
    route.take_end()
}

/// A recording's playback or the monitor on its speaker.
struct Sounding {
    output: Option<String>,
    heard: Arc<Mutex<Option<Told>>>,
    _lease: Arc<Lease>,
}

impl Sounding {
    fn on(
        output: Option<String>,
        feed: &Arc<MicFeed>,
        leases: Leases,
        queued: impl FnOnce(Box<dyn Fn(Told) + Send + Sync>) -> Arc<Queued>,
    ) -> Self {
        let heard: Arc<Mutex<Option<Told>>> = Arc::default();
        let (left, woken) = (heard.clone(), feed.clone());
        let queued = queued(Box::new(move |told| {
            *left.lock().expect("sounding") = Some(told);
            woken.wake_asked();
        }));
        Self {
            _lease: leases(output.clone(), queued),
            output,
            heard,
        }
    }

    fn over(&self) -> Option<Playback> {
        match self.heard.lock().expect("sounding").take()? {
            Told::Low | Told::At(_) => None,
            Told::Played | Told::Stopped => Some(Playback::Idle),
            Told::Ended(status) => Some(Playback::Failed(speaker_problem(&status))),
        }
    }
}

type Leases = fn(Option<String>, Arc<dyn speaker::Plays>) -> Arc<Lease>;

const MONITOR_BEHIND: u32 = 5;

fn meter(metered: &Metered, leases: Leases) {
    let feed = &metered.feed;
    let mut woken = feed.listen_for_asks();
    let mut playing: Option<Sounding> = None;
    let mut monitoring: Option<Sounding> = None;
    #[cfg(feature = "call")]
    let mut taking: Option<crate::take::Take> = None;
    loop {
        let going = matches!(feed.status().0, Status::Starting | Status::Live);
        if feed.stop.load(Ordering::Relaxed) || !going {
            break;
        }
        let rate = metered.rate.load(Ordering::Relaxed);
        if rate > 0 {
            if let Some(ask) = feed.take_ask() {
                playing = None;
                #[cfg(feature = "call")]
                if ask == Ask::Keep {
                    keep(metered, taking.take());
                }
                let recording = match ask {
                    Ask::Record(seconds) => {
                        let samples = Vec::new();
                        feed.set_playback(Playback::Recording);
                        Some(Recording::Echo { seconds, samples })
                    }
                    #[cfg(feature = "call")]
                    Ask::Take => match crate::take::Take::new() {
                        Ok(take) => {
                            taking = Some(take);
                            feed.take_began();
                            Some(Recording::Kept(Default::default()))
                        }
                        Err(why) => {
                            feed.set_status(not_recorded(&why), Phrase::default());
                            None
                        }
                    },
                    #[cfg(not(feature = "call"))]
                    Ask::Take => {
                        feed.set_status(crate::feed::records_nothing(), Phrase::default());
                        None
                    }
                    Ask::Keep | Ask::Stop => {
                        feed.set_playback(Playback::Idle);
                        None
                    }
                };
                #[cfg(feature = "call")]
                if !matches!(recording, Some(Recording::Kept(_))) {
                    taking = None;
                }
                *metered.recording.lock().expect("recording") = recording;
            }
            #[cfg(feature = "call")]
            if let (Some(take), Some((samples, loudest))) = (&mut taking, metered.next_slice(false))
            {
                match take.push(&samples) {
                    Ok(()) => feed.take_heard(loudest, take.ms()),
                    Err(why) => {
                        taking = None;
                        *metered.recording.lock().expect("recording") = None;
                        feed.set_status(not_recorded(&why), Phrase::default());
                        feed.take_ended(None);
                    }
                }
            }
            if let Some(samples) = metered.take_recorded(rate) {
                let queued = |tell| Queued::whole(rate, samples, tell);
                playing = Some(Sounding::on(feed.output(), feed, leases, queued));
                feed.set_playback(Playback::Playing);
            }
            if let Some(over) = playing.as_ref().and_then(Sounding::over) {
                playing = None;
                feed.set_playback(over);
            }
            let failed = monitoring.as_ref().and_then(Sounding::over);
            if let Some(Playback::Failed(why)) = failed {
                feed.monitor_failed(why);
            }
            let wanted = feed.monitoring().then(|| feed.output());
            if monitoring.as_ref().map(|on| &on.output) != wanted.as_ref() {
                *metered.monitor.lock().expect("monitor") = None;
                monitoring = wanted.map(|output| {
                    feed.monitor_began();
                    Sounding::on(output, feed, leases, |tell| {
                        let queued = Queued::new(rate, (rate / MONITOR_BEHIND) as usize, tell);
                        *metered.monitor.lock().expect("monitor") = Some(queued.clone());
                        queued
                    })
                });
            }
        }
        if futures_lite::future::block_on(futures_lite::StreamExt::next(&mut woken)).is_none() {
            break;
        }
    }
    *metered.monitor.lock().expect("monitor") = None;
    #[cfg(feature = "call")]
    if !feed.stop.load(Ordering::Relaxed) {
        keep(metered, taking);
    }
}

#[cfg(feature = "call")]
fn keep(metered: &Metered, taking: Option<crate::take::Take>) {
    let Some(mut take) = taking else { return };
    let last = metered.next_slice(true);
    let pushed = last.map_or(Ok(()), |(samples, _)| take.push(&samples));
    match pushed.and_then(|()| take.finish()) {
        Ok(taken) => metered.feed.take_ended(taken),
        Err(why) => {
            metered
                .feed
                .set_status(not_recorded(&why), Phrase::default());
            metered.feed.take_ended(None);
        }
    }
}

pub(crate) fn with_twenty_millisecond_buffer(
    config: &cpal::SupportedStreamConfig,
) -> cpal::StreamConfig {
    let mut short = config.config();
    if let cpal::SupportedBufferSize::Range { min, max } = config.buffer_size() {
        let frames = config.sample_rate() / 50;
        short.buffer_size = cpal::BufferSize::Fixed(frames.clamp(*min, *max));
    }
    short
}

fn capture(
    owner: &'static Owner<dyn Hears>,
    input: &cpal::Device,
    named: Option<&str>,
    config: &cpal::SupportedStreamConfig,
    errors: Arc<MicFeed>,
) -> Result<cpal::Stream, Status> {
    let channels = usize::from(config.channels()).max(1);
    let rate = config.sample_rate();
    let device = named.map(str::to_owned);
    let on_samples = move |mono: &mut dyn Iterator<Item = f32>| {
        let mono: Vec<f32> = mono.collect();
        for sink in owner.sinks(&device) {
            sink.heard(&mono, rate);
        }
    };
    let named = named.map(str::to_owned);
    let on_error =
        move |error: cpal::Error| match stream_event(&error, platform::ROUTED_IN_PLACE, MICROPHONE)
        {
            StreamEvent::Kept => {}
            StreamEvent::Moved => {
                let to = Moved {
                    heard: platform::heard(),
                    to_loudspeaker: false,
                };
                moved(&errors, named.as_deref(), to);
            }
            StreamEvent::Ended(status) => errors.end(status),
        };
    macro_rules! typed {
        ($t:ty) => {
            input.build_input_stream::<$t, _, _>(
                with_twenty_millisecond_buffer(config),
                move |data: &[$t], _| {
                    on_samples(&mut data.chunks(channels).map(|frame| {
                        frame
                            .iter()
                            .map(|s| <f32 as cpal::FromSample<$t>>::from_sample_(*s))
                            .sum::<f32>()
                            / frame.len() as f32
                    }))
                },
                on_error,
                None,
            )
        };
    }
    let stream = match config.sample_format() {
        cpal::SampleFormat::F32 => typed!(f32),
        cpal::SampleFormat::I16 => typed!(i16),
        cpal::SampleFormat::I32 => typed!(i32),
        cpal::SampleFormat::U16 => typed!(u16),
        other => {
            return Err(Status::Failed(phrase(
                format!("The microphone sends only {other} sound, which the app does not read."),
                format!("마이크가 앱이 읽지 못하는 {other} 형식의 소리만 보냅니다."),
            )));
        }
    };
    stream.map_err(|error| refused(&error))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicU32};

    #[test]
    fn a_stream_the_system_reroutes_in_place_is_kept_and_elsewhere_ends() {
        let error = |kind| cpal::Error::with_message(kind, "told");
        let rerouted = [
            cpal::ErrorKind::StreamInvalidated,
            cpal::ErrorKind::DeviceChanged,
        ];
        for kind in rerouted {
            assert!(matches!(
                stream_event(&error(kind), true, SPEAKER),
                StreamEvent::Kept
            ));
        }
        assert!(matches!(
            stream_event(&error(cpal::ErrorKind::StreamInvalidated), false, SPEAKER),
            StreamEvent::Ended(Status::Gone(_))
        ));
        assert!(matches!(
            stream_event(&error(cpal::ErrorKind::DeviceChanged), false, SPEAKER),
            StreamEvent::Moved
        ));
        for routed_in_place in [true, false] {
            assert!(matches!(
                stream_event(
                    &error(cpal::ErrorKind::DeviceNotAvailable),
                    routed_in_place,
                    SPEAKER
                ),
                StreamEvent::Ended(Status::Gone(_))
            ));
        }
    }

    #[test]
    fn a_moved_microphone_is_told_and_its_monitor_stops_on_the_loudspeaker() {
        let live = || {
            let feed = MicFeed::default();
            feed.set_status(Status::Live, Phrase::default());
            feed
        };
        let to = |id: &str, name: &'static str, to_loudspeaker| Moved {
            heard: Some(Device {
                id: id.into(),
                name: Phrase::as_is(name),
                default: true,
            }),
            to_loudspeaker,
        };
        let feed = live();
        moved(&feed, Some("headset"), to("headset", "Headset", false));
        assert_eq!(feed.status().0, Status::Live);
        moved(&feed, Some("headset"), to("built-in", "Built-in", false));
        assert!(matches!(feed.ended(), Some(Status::Gone(why)) if !why.is_empty()));
        let feed = live();
        let none = Moved {
            heard: None,
            to_loudspeaker: false,
        };
        moved(&feed, Some("headset"), none);
        assert!(matches!(feed.ended(), Some(Status::Gone(_))));
        let feed = live();
        moved(&feed, None, to("headset", "Headset", false));
        assert_eq!(feed.status(), (Status::Live, Phrase::as_is("Headset")));
        feed.ask_monitor(true);
        moved(&feed, None, to("built-in", "Built-in", true));
        assert!(!feed.monitoring() && feed.monitor_stopped());
        assert_eq!(feed.status().1, Phrase::as_is("Built-in"));
        feed.ask_monitor(true);
        assert!(!feed.monitoring(), "asked on again, it stays off");
        feed.ask_monitor(false);
        assert!(!feed.monitor_stopped(), "asked off, it is no longer held");
        feed.ask_monitor(true);
        assert!(feed.monitoring());
        let feed = live();
        moved(&feed, None, to("built-in", "Built-in", true));
        feed.ask_monitor(true);
        assert!(feed.monitoring(), "a monitor off is not held off");
    }

    #[test]
    fn a_recording_is_one_to_ten_seconds() {
        assert_eq!(recorded(48_000, 0), 48_000);
        assert_eq!(recorded(48_000, 4), 4 * 48_000);
        assert_eq!(recorded(48_000, u8::MAX), 10 * 48_000);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_name_this_crate_did_not_list_reaches_no_device() {
        let host = cpal::default_host();
        let written = std::env::temp_dir().join(format!("ducktape-av-{}", std::process::id()));
        let path = written.display();
        let names = [
            "alsa:null".to_owned(),
            format!("alsa:file:'{path}',raw"),
            format!("alsa:file:'|touch {path}',raw"),
        ];
        for name in &names {
            assert!(platform::find(&host, Some(name), true).is_none(), "{name}");
            assert!(platform::find(&host, Some(name), false).is_none(), "{name}");
            let feed = Arc::new(MicFeed::default());
            feed.set_output(Some(name.clone()));
            let lease = lease_microphone(Some(name.clone()), feed.clone());
            until(name, || feed.status().0 == Status::NoDevice);
            drop(lease);
        }
        assert!(!written.exists(), "a plugin wrote {path}");
    }

    #[test]
    fn a_device_id_past_the_bound_is_not_listed() {
        let device = |id: String| Device {
            id,
            name: Phrase::as_is("Camera"),
            default: false,
        };
        let longest = "d".repeat(MAX_ID_BYTES);
        let past = "d".repeat(MAX_ID_BYTES + 1);
        let kept: Vec<String> = [
            device("video0".into()),
            device(past.clone()),
            device(longest.clone()),
        ]
        .into_iter()
        .filter(nameable)
        .map(|device| device.id)
        .collect();
        assert_eq!(kept, ["video0".to_owned(), longest]);
    }

    #[test]
    fn the_chime_is_two_short_quiet_notes() {
        let samples = chime(48_000);
        assert_eq!(samples.len(), 28_800);
        let peak = samples.iter().fold(0f32, |peak, s| peak.max(s.abs()));
        assert!(peak <= 0.252 && peak > 0.24, "{peak}");
        assert_eq!(samples[0], 0.);
        assert!(samples[samples.len() - 1].abs() < 1e-3);
        let crossings = |half: &[f32]| half.windows(2).filter(|w| w[0] < 0. && w[1] >= 0.).count();
        let (low, high) = samples.split_at(14_400);
        assert!((130..=133).contains(&crossings(low)), "{}", crossings(low));
        assert!(
            (196..=199).contains(&crossings(high)),
            "{}",
            crossings(high)
        );
    }

    struct Fake {
        frames: usize,
        run: Run,
    }

    #[derive(Clone)]
    struct Run {
        feed: Arc<CameraFeed>,
        released: Arc<AtomicBool>,
        delivered: Arc<Mutex<Option<(Instant, Instant)>>>,
        after_stop: Arc<AtomicU32>,
    }

    impl Source for Fake {
        fn next(&mut self, wait: Duration, wanted: bool, _: bool) -> Result<Got, Status> {
            if self.run.feed.stop.load(Ordering::SeqCst) {
                self.run.after_stop.fetch_add(1, Ordering::SeqCst);
            }
            if self.frames == 0 {
                std::thread::sleep(wait);
                return Ok(Got::Nothing);
            }
            self.frames -= 1;
            std::thread::sleep(Duration::from_millis(33));
            let now = Instant::now();
            let mut delivered = self.run.delivered.lock().unwrap();
            *delivered = Some((delivered.map_or(now, |(first, _)| first), now));
            Ok(match wanted {
                true => Got::Picture(Picture {
                    width: 1,
                    height: 1,
                    bgra: vec![0; 4],
                }),
                false => Got::Frame,
            })
        }
    }

    impl Drop for Fake {
        fn drop(&mut self) {
            self.run.released.store(true, Ordering::SeqCst);
        }
    }

    fn streaming(frames: usize, wanted: bool) -> Run {
        let run = Run {
            feed: Arc::new(CameraFeed::default()),
            released: Arc::default(),
            delivered: Arc::default(),
            after_stop: Arc::default(),
        };
        run.feed.wanted.store(wanted, Ordering::Relaxed);
        let camera = Fake {
            frames,
            run: run.clone(),
        };
        let feed = run.feed.clone();
        std::thread::spawn(move || {
            if let Some(status) = stream(camera, &feed).map(End::told) {
                feed.set_status(status);
            }
        });
        run
    }

    fn status(feed: &CameraFeed) -> Status {
        feed.status().0
    }

    fn until(what: &str, holds: impl Fn() -> bool) -> Instant {
        let failsafe = Instant::now() + Duration::from_secs(30);
        loop {
            if holds() {
                return Instant::now();
            }
            assert!(Instant::now() < failsafe, "never {what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    static ROUTED: Owner<dyn Hears> = Owner::new("test-microphone", routed);
    static CLOSED: AtomicBool = AtomicBool::new(false);

    fn routed(owner: &'static Owner<dyn Hears>, device: &Option<String>) -> Option<Status> {
        struct Stream;
        impl Drop for Stream {
            fn drop(&mut self) {
                std::thread::sleep(Duration::from_millis(50));
                CLOSED.store(true, Ordering::SeqCst);
            }
        }
        let route = owner.sinks(device).first()?.route();
        held(owner, device, &route, Stream, Phrase::as_is("Headset"))
    }

    #[test]
    fn a_microphone_ended_under_its_lease_is_told_once_closed() {
        let status = |feed: &MicFeed| feed.status().0.clone();
        let told = |end: &dyn Fn(&MicFeed)| {
            CLOSED.store(false, Ordering::SeqCst);
            let feed = Arc::new(MicFeed::default());
            let lease = ROUTED.lease(Some("headset".into()), Arc::new(Metered::new(feed.clone())));
            until("live", || status(&feed) == Status::Live);
            end(&feed);
            until("told", || status(&feed) != Status::Live);
            assert!(CLOSED.load(Ordering::SeqCst), "told before closed");
            drop(lease);
            status(&feed)
        };
        let took = Status::Gone(Phrase::as_is("A call took the microphone."));
        let then = Status::Gone(phrase(
            "The microphone was disconnected.",
            "마이크 연결이 끊어졌습니다.",
        ));
        let ended = told(&|feed| {
            feed.end(took.clone());
            feed.end(then.clone());
        });
        assert_eq!(ended, took);
        let unheard = || Moved {
            heard: None,
            to_loudspeaker: false,
        };
        let picked = told(&|feed| moved(feed, Some("headset"), unheard()));
        assert!(matches!(picked, Status::Gone(why) if why.of(Tongue::English).contains("picked")));
    }

    #[test]
    fn a_camera_that_stops_delivering_is_gone_and_released() {
        let run = streaming(3, true);
        until("live", || status(&run.feed) == Status::Live);
        let gone = until("gone", || {
            status(&run.feed) == Status::Gone(Phrase::default())
        });
        assert!(
            run.released.load(Ordering::SeqCst),
            "told Gone before release"
        );
        assert!(run.feed.picture_waiting().is_some());
        let (_, last) = run.delivered.lock().unwrap().expect("frames came");
        assert!(
            gone - last > CAMERA_FRAME_SILENCE_TIMEOUT,
            "{:?} after the last frame",
            gone - last
        );
    }

    #[test]
    fn a_camera_that_fell_silent_is_opened_again_and_lost_only_if_it_does_not_open() {
        let served = |script: Vec<Result<Option<End>, Status>>| {
            let starting = std::cell::Cell::new(0);
            let mut script = script.into_iter();
            let over = reopened(
                || script.next().expect("served no further"),
                || starting.set(starting.get() + 1),
            );
            assert_eq!(script.count(), 0, "served to the end");
            (over, starting.get())
        };
        let silent = || Ok(Some(End::Silent));
        let gone = Status::Gone(Phrase::default());
        assert_eq!(served(vec![silent(), silent(), Ok(None)]), (None, 2));
        assert_eq!(served(vec![silent(), Err(Status::Busy)]), (Some(gone), 1));
        assert_eq!(
            served(vec![Err(Status::Busy)]),
            (Some(Status::Busy), 0),
            "never opened"
        );
        let asked_again = || Ok(Some(End::AskedAgain));
        assert_eq!(
            served(vec![silent(), asked_again(), Err(Status::Busy)]),
            (Some(Status::Busy), 2),
            "opened anew, so told why it does not open"
        );
        let unplugged = Status::Gone(phrase("The camera was unplugged.", "카메라가 빠졌습니다."));
        let said = Ok(Some(End::Said(unplugged.clone())));
        assert_eq!(served(vec![silent(), said]), (Some(unplugged), 1));
    }

    struct Scripted(std::vec::IntoIter<Got>);

    impl Source for Scripted {
        fn next(&mut self, _: Duration, _: bool, _: bool) -> Result<Got, Status> {
            self.0.next().ok_or(Status::NoDevice)
        }
    }

    #[derive(Default)]
    struct Told {
        statuses: Mutex<Vec<Status>>,
        asks_again_once: Option<Status>,
    }

    impl Pictures for Told {
        fn keep(&self) -> bool {
            true
        }

        fn feeds(&self) -> Vec<Arc<CameraFeed>> {
            Vec::new()
        }

        fn tell(&self, status: Status) {
            self.statuses.lock().unwrap().push(status);
        }

        fn asked_again(&self) -> bool {
            let told = self.statuses.lock().unwrap();
            self.asks_again_once.is_some() & (told.last() == self.asks_again_once.as_ref())
        }
    }

    #[test]
    fn a_camera_the_system_pauses_is_kept_and_goes_on_where_it_stopped() {
        let hot = || Phrase::as_is("The phone cools down.");
        let script = vec![
            Got::Paused(hot()),
            Got::Frame,
            Got::Nothing,
            Got::Resumed,
            Got::Frame,
            Got::Frame,
            Got::Paused(hot()),
            Got::Frame,
        ];
        let told = Told::default();
        let ended = stream(Scripted(script.into_iter()), &told);
        assert_eq!(ended, Some(End::Said(Status::NoDevice)), "ended by a pause");
        let paused = Status::Paused(hot());
        assert_eq!(
            *told.statuses.lock().unwrap(),
            [paused.clone(), Status::Starting, Status::Live, paused],
            "a picture on its way as the camera stopped ended the pause"
        );

        let long_ago = Instant::now() - CAMERA_FIRST_FRAME_TIMEOUT * 2;
        assert_eq!(Awaits::Next(long_ago).over(), Some(End::Silent));
        assert!(matches!(
            Awaits::First(long_ago).over(),
            Some(End::Said(Status::Failed(_)))
        ));
        assert_eq!(Awaits::Resume.over(), None, "a pause has no length");
    }

    #[test]
    fn a_paused_camera_someone_asks_for_anew_is_opened_again() {
        let hot = Phrase::as_is("The phone cools down.");
        let told = Told {
            asks_again_once: Some(Status::Paused(hot.clone())),
            ..Told::default()
        };
        let script = vec![Got::Frame, Got::Paused(hot), Got::Frame];
        let ended = stream(Scripted(script.into_iter()), &told);
        assert_eq!(ended, Some(End::AskedAgain));
    }

    #[test]
    fn stop_releases_at_once_and_a_hidden_camera_stays_live() {
        let run = streaming(usize::MAX, false);
        until("live", || status(&run.feed) == Status::Live);
        until("frames past QUIET", || {
            run.delivered.lock().unwrap().is_some_and(|(first, last)| {
                last - first > CAMERA_FRAME_SILENCE_TIMEOUT + CAMERA_STOP_POLL_INTERVAL * 2
            })
        });
        assert_eq!(status(&run.feed), Status::Live);
        assert!(run.feed.picture_waiting().is_none());
        run.feed.stop.store(true, Ordering::Relaxed);
        until("released", || run.released.load(Ordering::SeqCst));
        assert!(
            run.after_stop.load(Ordering::SeqCst) <= 1,
            "waited again after the stop"
        );
        assert_eq!(status(&run.feed), Status::Live);
    }
}
