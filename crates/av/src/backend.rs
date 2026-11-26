//! THE SEAM: every call into a capture or playback library, and nothing of
//! gpui. Cameras through our own capture (V4L2 on Linux in `v4l2.rs`,
//! AVFoundation on macOS and iOS in `apple.rs`, Camera2 on Android in
//! `android.rs`) driven by one stream loop here,
//! microphones and speakers through cpal, each piece on a thread of its
//! own that leaves what it has in a feed ([`CameraFeed`], [`MicFeed`]) for
//! the gpui side to read. Another backend replaces this file and those
//! two: the feeds, [`Device`], [`Status`] and the four functions are the
//! whole surface (each OS lists its own microphones and speakers:
//! `platform::audio_devices`).
use std::collections::VecDeque;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait as _, StreamTrait as _};

pub use crate::feed::*;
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
}

fn set(status: &Mutex<(Status, String)>, to: Status) {
    status.lock().expect("feed status").0 = to;
}

#[cfg(feature = "call")]
pub(crate) fn hold_microphone(held: Arc<dyn Held>) -> Holding {
    MICROPHONES.hold(held)
}

struct Holders {
    held: Mutex<Vec<Arc<dyn Held>>>,
    closed: Condvar,
}

static CAMERAS: Holders = Holders::new();
static MICROPHONES: Holders = Holders::new();

const DEVICE_RELEASE_WAIT: Duration = Duration::from_secs(2);

impl Holders {
    const fn new() -> Self {
        Self {
            held: Mutex::new(Vec::new()),
            closed: Condvar::new(),
        }
    }

    fn hold(&'static self, feed: Arc<dyn Held>) -> Holding {
        let deadline = Instant::now() + DEVICE_RELEASE_WAIT;
        let mut held = self.held.lock().expect("holders");
        while held.iter().any(|holder| holder.let_go()) {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            held = self.closed.wait_timeout(held, left).expect("holders").0;
        }
        held.push(feed.clone());
        Holding {
            holders: self,
            feed,
        }
    }
}

pub(crate) struct Holding {
    holders: &'static Holders,
    feed: Arc<dyn Held>,
}

impl Drop for Holding {
    fn drop(&mut self) {
        let mut held = self.holders.held.lock().expect("holders");
        held.retain(|holder| !Arc::ptr_eq(holder, &self.feed));
        self.holders.closed.notify_all();
    }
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

/// Opens `device` (the first camera when `None`) on a thread of its own
/// and feeds its pictures until `feed.stop`.
pub fn start_camera(device: Option<String>, feed: Arc<CameraFeed>) {
    let spawned = std::thread::Builder::new()
        .name("av-camera".into())
        .spawn(move || run_camera(device, feed));
    if let Err(error) = spawned {
        tracing_error("camera thread", &error);
    }
}

fn run_camera(device: Option<String>, feed: Arc<CameraFeed>) {
    let _held = CAMERAS.hold(feed.clone());
    if feed.let_go() {
        return;
    }
    let feed = &*feed;
    #[cfg(feature = "call")]
    if crate::fake::on() {
        feed.set_device("Fake camera".into());
        return stream(crate::fake::Bars::new(), feed);
    }
    let mut listed = cameras().unwrap_or_default().into_iter();
    let found = match &device {
        Some(id) => listed.find(|camera| &camera.device.id == id),
        None => listed.next(),
    };
    let Some(found) = found else {
        return feed.set_status(Status::NoDevice);
    };
    if !platform::camera_allowed() {
        return feed.set_status(Status::Denied);
    }
    if feed.let_go() {
        return;
    }
    feed.set_device(found.device.name.clone());
    match platform::open(&found.handle) {
        Ok(camera) => stream(camera, feed),
        Err(status) => feed.set_status(status),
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
fn shared(opened: Result<impl Source, Status>, feed: &CameraFeed) {
    match opened {
        Ok(screen) => stream(screen, feed),
        Err(status) => feed.set_status(status),
    }
}

pub(crate) const CAMERA_STOP_POLL_INTERVAL: Duration = Duration::from_millis(100);
pub(crate) const CAMERA_FRAME_SILENCE_TIMEOUT: Duration = Duration::from_millis(1500);
pub(crate) const CAMERA_FIRST_FRAME_TIMEOUT: Duration = Duration::from_secs(5);

pub(crate) fn stream(mut camera: impl Source, feed: &CameraFeed) {
    let opened = Instant::now();
    let mut last: Option<Instant> = None;
    let ended = loop {
        if feed.stop.load(Ordering::Relaxed) {
            break None;
        }
        let wanted = feed.wanted.load(Ordering::Relaxed) || feed.tapped.load(Ordering::Relaxed);
        let got = camera.next(
            CAMERA_STOP_POLL_INTERVAL,
            wanted,
            feed.mirror.load(Ordering::Relaxed),
        );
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
                    feed.set_status(Status::Live);
                }
                last = Some(Instant::now());
                if let Got::Picture(picture) = got {
                    if feed.tapped.load(Ordering::Relaxed) {
                        feed.leave_tap(picture.clone());
                    }
                    feed.show(picture);
                }
            }
        }
    };
    drop(camera);
    if let Some(status) = ended {
        feed.set_status(status);
    }
}

/// Opens `device` (the default microphone when `None`) on a thread of its
/// own: its level into `feed`, a recording asked through `feed.ask`
/// played back on `feed.output`, and the monitor while `feed.monitor`,
/// until `feed.stop`.
pub fn start_microphone(device: Option<String>, feed: Arc<MicFeed>) {
    let spawned = std::thread::Builder::new()
        .name("av-microphone".into())
        .spawn(move || run_microphone(device, &feed));
    if let Err(error) = spawned {
        tracing_error("microphone thread", &error);
    }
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

fn run_microphone(device: Option<String>, feed: &Arc<MicFeed>) {
    let _held = MICROPHONES.hold(feed.clone());
    if feed.let_go() {
        return;
    }
    #[cfg(feature = "call")]
    if crate::fake::on() {
        return crate::fake::run_microphone(feed);
    }
    let host = cpal::default_host();
    let prepared = match platform::prepare(device.as_deref()) {
        Ok(prepared) => prepared,
        Err(status) => return set(&feed.status, status),
    };
    let named = prepared.device().or(device.as_deref());
    let Some(input) = platform::find(&host, named, true) else {
        return set(&feed.status, Status::NoDevice);
    };
    if !platform::microphone_allowed() {
        return set(&feed.status, Status::Denied);
    }
    if feed.let_go() {
        return;
    }
    let _session = match platform::activate(Some((feed, device.as_deref()))) {
        Ok(session) => session,
        Err(status) => return set(&feed.status, status),
    };
    feed.status.lock().expect("feed status").1 = platform::input_name(&input);
    let config = match input.default_input_config() {
        Ok(config) => config,
        Err(error) => return set(&feed.status, audio_fault(&error, false)),
    };
    let rate = config.sample_rate();
    let recording = Recording::default();
    let heard = Queue::default();
    let stream = match capture(
        &input,
        device.as_deref(),
        &config,
        feed.clone(),
        recording.clone(),
        heard.clone(),
    ) {
        Ok(stream) => stream,
        Err(error) => return set(&feed.status, audio_fault(&error, false)),
    };
    if let Err(error) = stream.play() {
        return set(&feed.status, audio_fault(&error, false));
    }
    serve(stream, &host, rate, &recording, &heard, feed);
    feed.level.store(0f32.to_bits(), Ordering::Relaxed);
}

fn serve<S>(
    input: S,
    host: &cpal::Host,
    rate: u32,
    recording: &Recording,
    heard: &Queue,
    feed: &MicFeed,
) {
    let ended = || feed.ended.lock().expect("feed ended").is_some();
    {
        let mut status = feed.status.lock().expect("feed status");
        if status.0 == Status::Starting && !ended() {
            status.0 = Status::Live;
        }
    }
    let live = || feed.status.lock().expect("feed status").0 == Status::Live && !ended();
    let mut playing: Option<(cpal::Stream, Queue)> = None;
    let mut monitoring: Option<(cpal::Stream, Option<String>)> = None;
    let output = || feed.output.lock().expect("feed output").clone();
    let playback = |to: Playback| *feed.playback.lock().expect("feed playback") = to;
    let play = |on: Option<&str>, queue: Queue| {
        let device = platform::find(host, on, false).ok_or(Status::Failed("no speaker".into()))?;
        speaker(&device, rate, queue)
    };
    while !feed.stop.load(Ordering::Relaxed) && live() {
        std::thread::sleep(Duration::from_millis(10));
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
            match play(output().as_deref(), queue.clone()) {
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
            match play(on.as_deref(), heard.clone()) {
                Ok(stream) => monitoring = Some((stream, on)),
                Err(status) => {
                    set(&feed.status, status);
                    feed.silence();
                }
            }
        }
    }
    drop((input, playing, monitoring));
    let why = feed.ended.lock().expect("feed ended").take();
    if let Some(why) = why {
        set(&feed.status, why);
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
    input: &cpal::Device,
    named: Option<&str>,
    config: &cpal::SupportedStreamConfig,
    feed: Arc<MicFeed>,
    recording: Recording,
    heard: Queue,
) -> Result<cpal::Stream, cpal::Error> {
    let channels = usize::from(config.channels()).max(1);
    let rate = config.sample_rate() as usize;
    let errors = feed.clone();
    let on_samples = move |mono: &mut dyn Iterator<Item = f32>| {
        let mono: Vec<f32> = mono.collect();
        let power = mono.iter().map(|s| s * s).sum::<f32>() / mono.len().max(1) as f32;
        let db = 10.0 * power.max(1e-10).log10();
        let level = ((db + 60.0) / 60.0).clamp(0.0, 1.0);
        feed.level.store(level.to_bits(), Ordering::Relaxed);
        if let Some((samples, wanted)) = &mut *recording.lock().expect("recording") {
            let room = wanted.saturating_sub(samples.len());
            samples.extend(mono.iter().take(room));
        }
        if feed.monitoring() {
            let mut heard = heard.lock().expect("heard");
            heard.extend(&mono);
            let over = heard.len().saturating_sub(rate / 5);
            heard.drain(..over);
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
            run_microphone(Some(name.clone()), &feed);
            assert_eq!(feed.status.lock().unwrap().0, Status::NoDevice, "{name}");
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

    #[test]
    fn a_device_opens_only_once_the_one_let_go_has_closed() {
        static HOLDERS: Holders = Holders::new();
        let old = Arc::new(MicFeed::default());
        let closing = HOLDERS.hold(old.clone());
        old.stop.store(true, Ordering::Relaxed);
        let (opened, heard) = std::sync::mpsc::channel();
        let next = std::thread::spawn(move || {
            let held = HOLDERS.hold(Arc::new(MicFeed::default()));
            opened.send(Instant::now()).unwrap();
            held
        });
        assert!(
            heard.recv_timeout(Duration::from_millis(200)).is_err(),
            "opened while the old one still held the device"
        );
        let closed = Instant::now();
        drop(closing);
        let at = heard.recv_timeout(Duration::from_secs(1)).expect("opens");
        assert!(at >= closed);
        let _live = next.join().unwrap();
        let waited = Instant::now();
        let _other = HOLDERS.hold(Arc::new(MicFeed::default()));
        assert!(
            waited.elapsed() < Duration::from_millis(100),
            "a live holder held another up"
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
            if self.run.feed.let_go() {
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
        std::thread::spawn(move || stream(camera, &feed));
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

    #[test]
    fn a_microphone_no_longer_live_lets_its_device_go() {
        struct Stream(Arc<AtomicBool>);
        impl Drop for Stream {
            fn drop(&mut self) {
                self.0.store(true, Ordering::SeqCst);
            }
        }
        let serving = |feed: Arc<MicFeed>, closed: Arc<AtomicBool>| {
            std::thread::spawn(move || {
                let host = cpal::default_host();
                let (recording, heard) = (Recording::default(), Queue::default());
                serve(Stream(closed), &host, 48_000, &recording, &heard, &feed)
            })
        };
        let status = |feed: &MicFeed| feed.status.lock().unwrap().0.clone();
        let feed = Arc::new(MicFeed::default());
        let closed = Arc::new(AtomicBool::new(false));
        let served = serving(feed.clone(), closed.clone());
        until("live", || status(&feed) == Status::Live);
        assert!(!closed.load(Ordering::SeqCst));
        let took = Status::Gone("A call took the microphone.".into());
        set(&feed.status, took.clone());
        until("let go", || closed.load(Ordering::SeqCst));
        served.join().unwrap();
        assert_eq!(status(&feed), took);
        assert!(!feed.let_go(), "its piece still holds it");

        let ended = Arc::new(MicFeed::default());
        set(&ended.status, took.clone());
        let closed = Arc::new(AtomicBool::new(false));
        serving(ended.clone(), closed.clone()).join().unwrap();
        assert!(closed.load(Ordering::SeqCst));
        assert_eq!(status(&ended), took);
    }

    #[test]
    fn a_microphone_ended_under_its_piece_is_told_once_let_go() {
        struct Stream(Arc<AtomicBool>);
        impl Drop for Stream {
            fn drop(&mut self) {
                std::thread::sleep(Duration::from_millis(50));
                self.0.store(true, Ordering::SeqCst);
            }
        }
        let status = |feed: &MicFeed| feed.status.lock().unwrap().0.clone();
        let told = |end: &dyn Fn(&MicFeed)| {
            let feed = Arc::new(MicFeed::default());
            let closed = Arc::new(AtomicBool::new(false));
            let served = {
                let (feed, closed) = (feed.clone(), closed.clone());
                std::thread::spawn(move || {
                    let host = cpal::default_host();
                    let (recording, heard) = (Recording::default(), Queue::default());
                    serve(Stream(closed), &host, 48_000, &recording, &heard, &feed)
                })
            };
            until("live", || status(&feed) == Status::Live);
            end(&feed);
            until("told", || status(&feed) != Status::Live);
            assert!(closed.load(Ordering::SeqCst), "told before let go");
            served.join().unwrap();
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
        run.feed.stop();
        until("released", || run.released.load(Ordering::SeqCst));
        assert!(
            run.after_stop.load(Ordering::SeqCst) <= 1,
            "waited again after the stop"
        );
        assert_eq!(status(&run.feed), Status::Live);
    }
}
