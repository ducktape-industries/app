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
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait as _, StreamTrait as _};

pub use crate::feed::*;
use crate::owner::{Owner, Sink};
use crate::platform;

pub(crate) struct Moved {
    pub(crate) heard: Option<Device>,
    pub(crate) to_loudspeaker: bool,
}

pub(crate) fn moved(feed: &MicFeed, named: Option<&str>, moved: Moved) {
    if moved.to_loudspeaker && feed.monitoring() {
        feed.silence();
    }
    let mut status = feed.status.lock().expect("feed status");
    match (named, moved.heard) {
        (Some(named), heard) if heard.as_ref().is_none_or(|heard| heard.id != named) => {
            if matches!(status.0, Status::Starting | Status::Live) {
                feed.end(Status::Gone(
                    "The microphone you picked is no longer in use.".into(),
                ));
            }
        }
        (None, Some(heard)) => status.1 = heard.name,
        _ => {}
    }
    drop(status);
    feed.wake();
}

fn set(status: &Mutex<(Status, String)>, to: Status) {
    status.lock().expect("feed status").0 = to;
}

static CAMERAS: Owner<CameraFeed> = Owner::new("av-camera", serve_camera);
static MICROPHONES: Owner<dyn Hears> = Owner::new("av-microphone", serve_microphone);

pub(crate) trait Hears: Sink {
    fn heard(&self, mono: &[f32], rate: u32);
    fn route(&self) -> Arc<MicFeed>;
}

impl Sink for CameraFeed {
    fn told(&self, status: &Status, device: &str) {
        self.set_device(device.into());
        self.set_status(status.clone());
    }
}

struct Metered {
    feed: Arc<MicFeed>,
    recording: Recording,
    heard: Queue,
    rate: AtomicU32,
}

impl Metered {
    fn new(feed: Arc<MicFeed>) -> Self {
        Self {
            feed,
            recording: Recording::default(),
            heard: Queue::default(),
            rate: AtomicU32::new(0),
        }
    }
}

impl Sink for Metered {
    fn told(&self, status: &Status, device: &str) {
        if *status != Status::Live {
            self.feed.level.store(0f32.to_bits(), Ordering::Relaxed);
        }
        *self.feed.status.lock().expect("feed status") = (status.clone(), device.into());
    }
}

impl Hears for Metered {
    fn heard(&self, mono: &[f32], rate: u32) {
        self.rate.store(rate, Ordering::Relaxed);
        let power = mono.iter().map(|s| s * s).sum::<f32>() / mono.len().max(1) as f32;
        let db = 10.0 * power.max(1e-10).log10();
        let level = ((db + 60.0) / 60.0).clamp(0.0, 1.0);
        self.feed.level.store(level.to_bits(), Ordering::Relaxed);
        if let Some((samples, wanted)) = &mut *self.recording.lock().expect("recording") {
            let room = wanted.saturating_sub(samples.len());
            samples.extend(mono.iter().take(room));
        }
        if self.feed.monitoring() {
            let mut heard = self.heard.lock().expect("heard");
            heard.extend(mono);
            let over = heard.len().saturating_sub(rate as usize / 5);
            heard.drain(..over);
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
    #[cfg(feature = "call")]
    if crate::fake::on() {
        owner.set_device(device, "Fake camera".into());
        return stream(crate::fake::Bars::new(), &to);
    }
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
    if !owner.wants(device) {
        return None;
    }
    owner.set_device(device, found.device.name.clone());
    match platform::open(&found.handle) {
        Ok(camera) => stream(camera, &to),
        Err(status) => Some(status),
    }
}

pub(crate) trait Source {
    fn next(&mut self, wait: Duration, wanted: bool, mirror: bool) -> Result<Got, Status>;
}

pub(crate) enum Got {
    Nothing,
    Frame,
    Picture(Picture),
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
        tracing_error("screen thread", &error);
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
        Ok(screen) => stream(screen, feed),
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
    fn live(&self);
}

impl Pictures for Arc<CameraFeed> {
    fn keep(&self) -> bool {
        !self.stop.load(Ordering::Relaxed)
    }

    fn feeds(&self) -> Vec<Arc<CameraFeed>> {
        vec![self.clone()]
    }

    fn live(&self) {
        self.set_status(Status::Live);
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

    fn live(&self) {
        CAMERAS.set_status(self.0, Status::Live);
    }
}

fn give(feed: &CameraFeed, picture: Picture) {
    if feed.tapped.load(Ordering::Relaxed) {
        feed.leave_tap(picture.clone());
    }
    feed.show(picture);
}

pub(crate) fn stream(mut camera: impl Source, to: &impl Pictures) -> Option<Status> {
    let opened = Instant::now();
    let mut last: Option<Instant> = None;
    let ended = loop {
        if !to.keep() {
            break None;
        }
        let feeds = to.feeds();
        let wanted = feeds
            .iter()
            .any(|feed| feed.wanted.load(Ordering::Relaxed) || feed.tapped.load(Ordering::Relaxed));
        let mirror = feeds
            .first()
            .is_some_and(|feed| feed.mirror.load(Ordering::Relaxed));
        let got = camera.next(CAMERA_STOP_POLL_INTERVAL, wanted, mirror);
        match got {
            Err(status) => break Some(status),
            Ok(Got::Nothing) => match last {
                Some(at) if at.elapsed() > CAMERA_FRAME_SILENCE_TIMEOUT => {
                    break Some(Status::Gone(String::new()));
                }
                None if opened.elapsed() > CAMERA_FIRST_FRAME_TIMEOUT => {
                    break Some(Status::Failed("the camera sent no picture".into()));
                }
                _ => {}
            },
            Ok(got) => {
                if last.is_none() {
                    to.live();
                }
                last = Some(Instant::now());
                if let Got::Picture(picture) = got
                    && let Some((newest, others)) = feeds.split_first()
                {
                    for feed in others {
                        give(feed, picture.clone());
                    }
                    give(newest, picture);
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
        .spawn(move || meter(&metered));
    if let Err(error) = spawned {
        tracing_error("meter thread", &error);
    }
    Lease::new(move || {
        lease.end();
        feed.stop.store(true, Ordering::Relaxed);
    })
}

type Recording = Arc<Mutex<Option<(Vec<f32>, usize)>>>;

type Queue = Arc<Mutex<VecDeque<f32>>>;

pub(crate) fn audio_fault(error: &cpal::Error, open: bool) -> Status {
    match error.kind() {
        cpal::ErrorKind::DeviceBusy => Status::Busy,
        cpal::ErrorKind::PermissionDenied => Status::Denied,
        cpal::ErrorKind::DeviceNotAvailable if open => {
            Status::Gone("The microphone was disconnected.".into())
        }
        cpal::ErrorKind::StreamInvalidated if open => {
            Status::Gone("The system stopped the microphone.".into())
        }
        cpal::ErrorKind::DeviceNotAvailable => Status::NoDevice,
        _ => Status::Failed(error.to_string().chars().take(200).collect()),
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

pub(crate) fn stream_event(error: &cpal::Error, routed_in_place: bool) -> StreamEvent {
    match error.kind() {
        cpal::ErrorKind::DeviceChanged | cpal::ErrorKind::StreamInvalidated if routed_in_place => {
            StreamEvent::Kept
        }
        cpal::ErrorKind::DeviceChanged => StreamEvent::Moved,
        cpal::ErrorKind::DeviceNotAvailable
        | cpal::ErrorKind::BackendError
        | cpal::ErrorKind::StreamInvalidated => StreamEvent::Ended(audio_fault(error, true)),
        _ => StreamEvent::Kept,
    }
}

fn serve_microphone(owner: &'static Owner<dyn Hears>, device: &Option<String>) -> Option<Status> {
    #[cfg(feature = "call")]
    if crate::fake::on() {
        return crate::fake::microphone(owner, device);
    }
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
    let session = match platform::activate(Some((&route, device.as_deref()))) {
        Ok(session) => session,
        Err(status) => return Some(status),
    };
    let name = platform::input_name(&input);
    let config = match input.default_input_config() {
        Ok(config) => config,
        Err(error) => return Some(audio_fault(&error, false)),
    };
    let stream = match capture(owner, &input, device.as_deref(), &config, route.clone()) {
        Ok(stream) => stream,
        Err(error) => return Some(audio_fault(&error, false)),
    };
    if let Err(error) = stream.play() {
        return Some(audio_fault(&error, false));
    }
    held(owner, device, &route, (stream, session, prepared), name)
}

fn held(
    owner: &'static Owner<dyn Hears>,
    device: &Option<String>,
    route: &Arc<MicFeed>,
    open: impl Sized,
    mut named: String,
) -> Option<Status> {
    let mut woken = route.listen_as_owner();
    let wake = route.clone();
    owner.on_change(device, move || wake.wake());
    route.status.lock().expect("feed status").1 = named.clone();
    owner.set_device(device, named.clone());
    owner.set_status(device, Status::Live);
    while owner.wants(device) && !route.has_ended() {
        if futures_lite::future::block_on(futures_lite::StreamExt::next(&mut woken)).is_none() {
            break;
        }
        let now = route.status.lock().expect("feed status").1.clone();
        if now != named {
            named = now;
            owner.set_device(device, named.clone());
        }
    }
    drop(open);
    route.take_ended()
}

fn meter(metered: &Metered) {
    let feed = &*metered.feed;
    let (recording, heard) = (&metered.recording, &metered.heard);
    let host = cpal::default_host();
    let going = || {
        matches!(
            feed.status.lock().expect("feed status").0,
            Status::Starting | Status::Live
        )
    };
    let mut playing: Option<(cpal::Stream, Queue)> = None;
    let mut monitoring: Option<(cpal::Stream, Option<String>)> = None;
    let output = || feed.output.lock().expect("feed output").clone();
    let playback = |to: Playback| *feed.playback.lock().expect("feed playback") = to;
    let play = |on: Option<&str>, queue: Queue, rate: u32| {
        let device = platform::find(&host, on, false).ok_or(Status::Failed("no speaker".into()))?;
        speaker(&device, rate, queue)
    };
    while !feed.stop.load(Ordering::Relaxed) && going() {
        std::thread::sleep(Duration::from_millis(10));
        let rate = metered.rate.load(Ordering::Relaxed);
        if rate == 0 {
            continue;
        }
        let asked = feed.ask.lock().expect("feed ask").take();
        if let Some(ask) = asked {
            playing = None;
            *recording.lock().expect("recording") = match ask {
                Ask::Record(seconds) => Some((Vec::new(), recorded(rate, seconds))),
                Ask::Stop => None,
            };
            playback(match ask {
                Ask::Record(_) => Playback::Recording,
                Ask::Stop => Playback::Idle,
            });
        }
        let recorded = {
            let mut recording = recording.lock().expect("recording");
            match &*recording {
                Some((samples, wanted)) if samples.len() >= *wanted => {
                    recording.take().map(|(samples, _)| samples)
                }
                _ => None,
            }
        };
        if let Some(samples) = recorded {
            let queue = Queue::new(Mutex::new(VecDeque::from(samples)));
            match play(output().as_deref(), queue.clone(), rate) {
                Ok(stream) => {
                    playing = Some((stream, queue));
                    playback(Playback::Playing);
                }
                Err(status) => {
                    set(&feed.status, status);
                    playback(Playback::Idle);
                }
            }
        }
        if playing
            .as_ref()
            .is_some_and(|(_, queue)| queue.lock().expect("playback").is_empty())
        {
            std::thread::sleep(Duration::from_millis(100));
            playing = None;
            playback(Playback::Idle);
        }
        let monitor = feed.monitoring().then(output);
        if monitoring.as_ref().map(|(_, on)| on) != monitor.as_ref() {
            monitoring = None;
        }
        if let Some(on) = monitor
            && monitoring.is_none()
        {
            heard.lock().expect("heard").clear();
            match play(on.as_deref(), heard.clone(), rate) {
                Ok(stream) => monitoring = Some((stream, on)),
                Err(status) => {
                    set(&feed.status, status);
                    feed.silence();
                }
            }
        }
    }
    drop((playing, monitoring));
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
) -> Result<cpal::Stream, cpal::Error> {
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
    let on_error = move |error: cpal::Error| match stream_event(&error, platform::ROUTED_IN_PLACE) {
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
    match config.sample_format() {
        cpal::SampleFormat::F32 => typed!(f32),
        cpal::SampleFormat::I16 => typed!(i16),
        cpal::SampleFormat::I32 => typed!(i32),
        cpal::SampleFormat::U16 => typed!(u16),
        other => Err(cpal::Error::with_message(
            cpal::ErrorKind::UnsupportedConfig,
            format!("the microphone sends {other}"),
        )),
    }
}

/// [`crate::play_chime`]: the chime on its own speaker stream, waited
/// out. Bounded: a speaker that takes no samples for 2 s past the chime's
/// length is an error, not a wait forever.
pub fn play_chime(output: Option<&str>) -> Result<(), String> {
    play_made(output, |rate| (chime(rate), rate))
}

pub fn play_sound(output: Option<&str>, samples: Vec<f32>, rate: u32) -> Result<(), String> {
    play_made(output, move |_| (samples, rate))
}

fn speaker_refused(status: Status) -> String {
    match status {
        Status::Failed(why) => why,
        Status::Denied => "the system refused the speaker".into(),
        Status::Busy => "another app is using the speaker".into(),
        _ => "the speaker is gone".into(),
    }
}

/// [`crate::play_sound_file`]: `next` decoded into the speaker's queue
/// while it holds less than a second at `rate`, so a long file holds a
/// second of samples, not all of them. A speaker that takes no sample for
/// 2 s is an error, as the chime's is.
pub fn play_streamed(
    output: Option<&str>,
    rate: u32,
    mut next: impl FnMut() -> Result<Option<Vec<f32>>, String>,
    stopped: &std::sync::atomic::AtomicBool,
) -> Result<(), String> {
    let host = cpal::default_host();
    let found = platform::find(&host, output, false).ok_or("no such speaker")?;
    let _session = platform::activate(None).map_err(speaker_refused)?;
    let ahead = rate.max(1) as usize;
    let queue = Queue::new(Mutex::new(VecDeque::with_capacity(ahead)));
    let mut decoded_all = false;
    let mut fill = |decoded_all: &mut bool| -> Result<(usize, bool), String> {
        let mut pulled = false;
        loop {
            let held = queue.lock().expect("sound").len();
            let full = held >= ahead;
            if *decoded_all || full {
                return Ok((held, pulled));
            }
            match next()? {
                Some(samples) => {
                    pulled = true;
                    queue.lock().expect("sound").extend(samples);
                }
                None => *decoded_all = true,
            }
        }
    };
    let (mut held, _) = fill(&mut decoded_all)?;
    let stream = speaker(&found, rate, queue.clone()).map_err(speaker_refused)?;
    let mut moved_at = std::time::Instant::now();
    loop {
        if stopped.load(std::sync::atomic::Ordering::Relaxed) {
            queue.lock().expect("sound").clear();
            break;
        }
        let left = queue.lock().expect("sound").len();
        let played_out = decoded_all && left == 0;
        if played_out {
            break;
        }
        let taken = left < held;
        if taken {
            moved_at = std::time::Instant::now();
        } else if moved_at.elapsed() > Duration::from_secs(2) {
            return Err("the speaker did not play".into());
        }
        let (filled, pulled) = fill(&mut decoded_all)?;
        held = filled;
        if pulled {
            moved_at = std::time::Instant::now();
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    std::thread::sleep(Duration::from_millis(100));
    drop(stream);
    Ok(())
}

fn play_made(
    output: Option<&str>,
    made: impl FnOnce(u32) -> (Vec<f32>, u32),
) -> Result<(), String> {
    let said = speaker_refused;
    let host = cpal::default_host();
    let found = platform::find(&host, output, false).ok_or("no such speaker")?;
    let _session = platform::activate(None).map_err(said)?;
    let (samples, rate) = made(
        found
            .default_output_config()
            .map_err(|error| error.to_string())?
            .sample_rate(),
    );
    let length = Duration::from_secs_f32(samples.len() as f32 / rate.max(1) as f32);
    let queue = Queue::new(Mutex::new(VecDeque::from(samples)));
    let stream = speaker(&found, rate, queue.clone()).map_err(said)?;
    let deadline = std::time::Instant::now() + length + Duration::from_secs(2);
    while !queue.lock().expect("chime").is_empty() {
        if std::time::Instant::now() > deadline {
            return Err("the speaker did not play".into());
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    std::thread::sleep(Duration::from_millis(100));
    drop(stream);
    Ok(())
}

fn speaker(speaker: &cpal::Device, rate: u32, queue: Queue) -> Result<cpal::Stream, Status> {
    let config = speaker
        .default_output_config()
        .map_err(|error| audio_fault(&error, false))?;
    let channels = usize::from(config.channels()).max(1);
    let nearest_sample_rate_step = f64::from(rate) / f64::from(config.sample_rate());
    let mut due = 0.0f64;
    let mut sample = 0.0f32;
    let primed_at = rate as usize * 6 / 100;
    let mut primed = false;
    let mut next = move || {
        let mut queue = queue.lock().expect("speaker queue");
        primed = primed && !queue.is_empty() || queue.len() >= primed_at;
        if !primed {
            return 0.0;
        }
        due += nearest_sample_rate_step;
        while due >= 1.0 {
            due -= 1.0;
            sample = queue.pop_front().unwrap_or(0.0);
        }
        sample
    };
    macro_rules! typed {
        ($t:ty) => {
            speaker.build_output_stream::<$t, _, _>(
                with_twenty_millisecond_buffer(&config),
                move |data: &mut [$t], _| {
                    for frame in data.chunks_mut(channels) {
                        let value = <$t as cpal::FromSample<f32>>::from_sample_(next());
                        frame.fill(value);
                    }
                },
                |_| {},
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
            return Err(Status::Failed(format!("the speaker takes {other}")));
        }
    }
    .map_err(|error| audio_fault(&error, false))?;
    stream.play().map_err(|error| audio_fault(&error, false))?;
    Ok(stream)
}

fn tracing_error(what: &str, error: &dyn std::fmt::Display) {
    tracing::error!(target: "ducktape::av", %error, "{what} did not start");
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
                stream_event(&error(kind), true),
                StreamEvent::Kept
            ));
        }
        assert!(matches!(
            stream_event(&error(cpal::ErrorKind::StreamInvalidated), false),
            StreamEvent::Ended(Status::Gone(_))
        ));
        assert!(matches!(
            stream_event(&error(cpal::ErrorKind::DeviceChanged), false),
            StreamEvent::Moved
        ));
        for routed_in_place in [true, false] {
            assert!(matches!(
                stream_event(&error(cpal::ErrorKind::DeviceNotAvailable), routed_in_place),
                StreamEvent::Ended(Status::Gone(_))
            ));
        }
    }

    #[test]
    fn a_moved_microphone_is_told_and_its_monitor_stops_on_the_loudspeaker() {
        let live = || {
            let feed = MicFeed::default();
            feed.status.lock().unwrap().0 = Status::Live;
            feed
        };
        let to = |id: &str, name: &str, to_loudspeaker| Moved {
            heard: Some(Device {
                id: id.into(),
                name: name.into(),
                default: true,
            }),
            to_loudspeaker,
        };
        let feed = live();
        moved(&feed, Some("headset"), to("headset", "Headset", false));
        assert_eq!(feed.status.lock().unwrap().0, Status::Live);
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
        assert_eq!(
            *feed.status.lock().unwrap(),
            (Status::Live, "Headset".into())
        );
        feed.ask_monitor(true);
        moved(&feed, None, to("built-in", "Built-in", true));
        assert!(!feed.monitoring() && feed.monitor_stopped());
        assert_eq!(feed.status.lock().unwrap().1, "Built-in");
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
            *feed.output.lock().unwrap() = Some(name.clone());
            let lease = lease_microphone(Some(name.clone()), feed.clone());
            until(name, || feed.status.lock().unwrap().0 == Status::NoDevice);
            drop(lease);
        }
        assert!(!written.exists(), "a plugin wrote {path}");
    }

    #[test]
    fn a_device_id_past_the_bound_is_not_listed() {
        let device = |id: String| Device {
            id,
            name: "Camera".into(),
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
            if let Some(status) = stream(camera, &feed) {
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
        held(owner, device, &route, Stream, "Headset".into())
    }

    #[test]
    fn a_microphone_ended_under_its_lease_is_told_once_closed() {
        let status = |feed: &MicFeed| feed.status.lock().unwrap().0.clone();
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
        let took = Status::Gone("A call took the microphone.".into());
        let then = Status::Gone("The microphone was disconnected.".into());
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
        assert!(matches!(picked, Status::Gone(why) if why.contains("picked")));
    }

    #[test]
    fn a_camera_that_stops_delivering_is_gone_and_released() {
        let run = streaming(3, true);
        until("live", || status(&run.feed) == Status::Live);
        let gone = until("gone", || status(&run.feed) == Status::Gone(String::new()));
        assert!(
            run.released.load(Ordering::SeqCst),
            "told Gone before release"
        );
        assert!(run.feed.has_picture());
        let (_, last) = run.delivered.lock().unwrap().expect("frames came");
        assert!(
            gone - last > CAMERA_FRAME_SILENCE_TIMEOUT,
            "{:?} after the last frame",
            gone - last
        );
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
        assert!(!run.feed.has_picture());
        run.feed.stop.store(true, Ordering::Relaxed);
        until("released", || run.released.load(Ordering::SeqCst));
        assert!(
            run.after_stop.load(Ordering::SeqCst) <= 1,
            "waited again after the stop"
        );
        assert_eq!(status(&run.feed), Status::Live);
    }
}
