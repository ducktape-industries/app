//! Shared call voice I/O: selected devices, echo cancellation and mixed playback.
//! Capture and playback holders control stream lifetime; a changed selection closes the old stream.
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak, mpsc};
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait as _, StreamTrait as _};

use crate::backend::{self, MicFeed, Status};
use crate::codec::{FRAME, SAMPLE_RATE};
use crate::mixer::{self, Mixer, Source};
use crate::platform;

const BLOCK: usize = 480;
const CAPTURE_BACKLOG: usize = 8;
const TICK: Duration = Duration::from_millis(10);
const DELAY_MS: i32 = 60;
const RETRY: Duration = Duration::from_secs(2);

#[derive(Default)]
struct Retry {
    until: Option<Instant>,
    denied: bool,
}

impl Retry {
    fn may(&self, now: Instant) -> bool {
        !self.denied && self.until.is_none_or(|until| now >= until)
    }

    fn failed(&mut self, now: Instant, status: &Status) {
        match status {
            Status::Denied => self.denied = true,
            _ => self.until = Some(now + RETRY),
        }
    }

    fn reset(&mut self) {
        *self = Self::default();
    }
}

/// The app's voice I/O while anything holds it.
pub struct Io {
    status: Mutex<(Status, String)>,
    speaker: Mutex<Status>,
    feed: Arc<MicFeed>,
    apm: Mutex<sonora::AudioProcessing>,
    mixer: Mixer,
    captures: Mutex<Vec<mpsc::SyncSender<[f32; FRAME]>>>,
    capturing: AtomicUsize,
    level: AtomicU32,
    delay_ms: i32,
    stop: AtomicBool,
}

#[derive(Clone)]
struct Devices {
    input: Option<String>,
    output: Option<String>,
    output_asked: u64,
}

static IO: Mutex<Weak<Io>> = Mutex::new(Weak::new());

static DEVICES: Mutex<Devices> = Mutex::new(Devices {
    input: None,
    output: None,
    output_asked: 0,
});

type Routed = Box<dyn FnOnce(Result<(), Status>) + Send>;

static ROUTED: Mutex<Vec<(u64, Routed)>> = Mutex::new(Vec::new());

static LIFE: std::sync::OnceLock<fn(bool)> = std::sync::OnceLock::new();

/// Sets what is told the voice I/O's life ([`LIFE`]); the first set stands.
pub fn on_life(told: fn(bool)) {
    if LIFE.set(told).is_err() {
        tracing::warn!(target: "ducktape::av", "the voice I/O's life is already followed");
    }
}

pub fn select_devices(input: Option<String>, output: Option<String>) {
    let mut devices = lock(&DEVICES);
    devices.input = input;
    devices.output = output;
}

pub fn select_output(output: Option<String>) {
    lock(&DEVICES).output = output;
}

pub fn route_output(
    output: Option<String>,
    told: impl FnOnce(Result<(), Status>) + Send + 'static,
) {
    if crate::fake::on() {
        return told(Ok(()));
    }
    let mut devices = lock(&DEVICES);
    devices.output = output;
    devices.output_asked += 1;
    lock(&ROUTED).push((devices.output_asked, Box::new(told)));
}

fn tell_routed(applied: u64, routed: &Result<(), Status>) {
    let waiting = std::mem::take(&mut *lock(&ROUTED));
    let (due, later): (Vec<_>, Vec<_>) = waiting
        .into_iter()
        .partition(|(asked, _)| *asked <= applied);
    lock(&ROUTED).extend(later);
    for (_, told) in due {
        told(routed.clone());
    }
}

pub fn hold() -> Arc<Io> {
    let mut held = lock(&IO);
    if let Some(io) = held.upgrade() {
        return io;
    }
    let delay_ms = std::env::var("DUCKTAPE_AEC_DELAY_MS")
        .ok()
        .and_then(|ms| ms.parse().ok())
        .unwrap_or(DELAY_MS);
    let io = Arc::new(Io {
        status: Mutex::new((Status::Starting, String::new())),
        speaker: Mutex::new(Status::Starting),
        feed: Arc::new(MicFeed::default()),
        apm: Mutex::new(apm()),
        mixer: Mixer::default(),
        captures: Mutex::new(Vec::new()),
        capturing: AtomicUsize::new(0),
        level: AtomicU32::new(0),
        delay_ms,
        stop: AtomicBool::new(false),
    });
    *held = Arc::downgrade(&io);
    let weak = held.clone();
    let spawned = std::thread::Builder::new()
        .name("av-voice".into())
        .spawn(move || match crate::fake::on() {
            true => crate::fake::run_voice(weak),
            false => run(weak),
        });
    if let Err(error) = spawned {
        tracing::error!(target: "ducktape::av", %error, "voice thread did not start");
    }
    if let Some(told) = LIFE.get() {
        told(true);
    }
    io
}

fn apm() -> sonora::AudioProcessing {
    use sonora::config::{EchoCanceller, GainController2, NoiseSuppression};
    let config = sonora::Config {
        echo_canceller: Some(EchoCanceller::default()),
        noise_suppression: Some(NoiseSuppression::default()),
        gain_controller2: Some(GainController2::default()),
        ..Default::default()
    };
    sonora::AudioProcessing::builder()
        .config(config)
        .capture_config(sonora::StreamConfig::new(SAMPLE_RATE, 1))
        .render_config(sonora::StreamConfig::new(SAMPLE_RATE, 1))
        .build()
}

impl Drop for Io {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        let held = lock(&IO);
        if held.strong_count() == 0
            && let Some(told) = LIFE.get()
        {
            told(false);
        }
    }
}

impl backend::Held for Io {
    fn let_go(&self) -> bool {
        self.stop.load(Ordering::Relaxed) || self.capturing.load(Ordering::Relaxed) == 0
    }
    fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl Io {
    /// The microphone's status and name.
    pub fn status(&self) -> (Status, String) {
        lock(&self.status).clone()
    }

    /// The microphone's level now, 0 to 1 (-60 to 0 dBFS), after
    /// processing.
    pub fn level(&self) -> f32 {
        f32::from_bits(self.level.load(Ordering::Relaxed))
    }

    /// The speaker's status.
    pub fn speaker(&self) -> Status {
        lock(&self.speaker).clone()
    }

    /// What the microphone hears, echo-cancelled, in 20 ms frames: the
    /// microphone opens while any capture lives.
    pub fn capture(self: &Arc<Self>) -> Capture {
        let (give, frames) = mpsc::sync_channel(CAPTURE_BACKLOG);
        lock(&self.captures).push(give);
        self.capturing.fetch_add(1, Ordering::Relaxed);
        Capture {
            frames,
            io: self.clone(),
        }
    }

    /// One more remote voice on the speaker, which plays while any lives;
    /// `Err` when this build decodes none.
    pub fn voice(self: &Arc<Self>) -> Result<Voice, String> {
        Ok(Voice {
            source: self.mixer.source()?,
            _io: self.clone(),
        })
    }

    pub(crate) fn heard(&self, frame: [f32; FRAME]) {
        self.level
            .store(mixer::level(&frame).to_bits(), Ordering::Relaxed);
        lock(&self.captures).retain(|give| {
            !matches!(
                give.try_send(frame),
                Err(mpsc::TrySendError::Disconnected(_))
            )
        });
    }

    pub(crate) fn capturing(&self) -> bool {
        self.capturing.load(Ordering::Relaxed) > 0
    }

    pub(crate) fn mixer(&self) -> &Mixer {
        &self.mixer
    }

    pub(crate) fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    pub(crate) fn set_status(&self, status: Status, name: impl Into<String>) {
        *lock(&self.status) = (status, name.into());
    }

    fn set_speaker(&self, status: Status) {
        *lock(&self.speaker) = status;
    }
}

/// A publishing microphone piece's hold on the microphone: its frames.
pub struct Capture {
    frames: mpsc::Receiver<[f32; FRAME]>,
    io: Arc<Io>,
}

impl Capture {
    /// The next frame, waited for at most `wait`.
    pub fn recv_timeout(&self, wait: Duration) -> Option<[f32; FRAME]> {
        self.frames.recv_timeout(wait).ok()
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        self.io.capturing.fetch_sub(1, Ordering::Relaxed);
    }
}

/// A remote audio piece's voice on the speaker.
pub struct Voice {
    source: Source,
    _io: Arc<Io>,
}

impl Voice {
    /// `packet` numbered `seq` by its sender.
    pub fn push(&self, seq: u64, packet: Vec<u8>) {
        self.source.push(seq, packet);
    }

    /// The voice's level now, 0 to 1.
    pub fn level(&self) -> f32 {
        self.source.level()
    }
}

fn run(io: Weak<Io>) {
    let host = cpal::default_host();
    let mut input: Option<Opened> = None;
    let mut output: Option<(cpal::Stream, platform::Active)> = None;
    let (mut retry_in, mut retry_out) = (Retry::default(), Retry::default());
    let (mut input_device, mut output_device) = (None, None);
    let mut output_applied = 0;
    platform::call(true);
    loop {
        let Some(io) = io.upgrade() else { break };
        if io.stopped() {
            break;
        }
        let devices = lock(&DEVICES).clone();
        if select_device(&mut input, &mut input_device, &devices.input) {
            retry_in.reset();
        }
        if select_device(&mut output, &mut output_device, &devices.output) {
            retry_out.reset();
        }
        if devices.output_asked != output_applied {
            output = None;
            output_applied = devices.output_asked;
            retry_out.reset();
        }
        let now = Instant::now();
        if input.is_some()
            && let Some(why) = io.feed.take_ended()
        {
            input = None;
            retry_in.failed(now, &why);
            io.set_status(why, String::new());
        }
        match (io.capturing(), input.is_some()) {
            (true, false) if retry_in.may(now) => {
                match open_input(&host, &io, devices.input.as_deref()) {
                    Ok(opened) => input = Some(opened),
                    Err(status) => {
                        retry_in.failed(now, &status);
                        io.set_status(status, String::new());
                    }
                }
            }
            (false, true) => {
                input = None;
                io.set_status(Status::Starting, String::new());
            }
            (false, false) => retry_in.reset(),
            _ => {}
        }
        match (io.mixer.any(), output.is_some()) {
            (true, false) if retry_out.may(now) => {
                match open_output(&host, &io, devices.output.as_deref()) {
                    Ok(opened) => {
                        output = Some(opened);
                        io.set_speaker(Status::Live);
                        tell_routed(output_applied, &Ok(()));
                    }
                    Err(status) => {
                        retry_out.failed(now, &status);
                        tell_routed(output_applied, &Err(status.clone()));
                        io.set_speaker(status);
                    }
                }
            }
            (false, true) => {
                output = None;
                io.set_speaker(Status::Starting);
            }
            (false, false) => retry_out.reset(),
            _ => {}
        }
        drop(io);
        std::thread::sleep(TICK);
    }
    drop((input, output));
    lock(&ROUTED).clear();
    platform::call(false);
}

fn select_device<T>(
    stream: &mut Option<T>,
    selected: &mut Option<String>,
    requested: &Option<String>,
) -> bool {
    if selected == requested {
        return false;
    }
    *stream = None;
    selected.clone_from(requested);
    true
}

fn open_input(host: &cpal::Host, io: &Arc<Io>, selected: Option<&str>) -> Result<Opened, Status> {
    let holding = backend::hold_microphone(io.clone());
    let prepared = platform::prepare(selected)?;
    let named = prepared.device().or(selected);
    let device = platform::find(host, named, true).ok_or(Status::NoDevice)?;
    if !platform::microphone_allowed() {
        return Err(Status::Denied);
    }
    let session = platform::activate(Some((&io.feed, selected)))?;
    let config = device
        .default_input_config()
        .map_err(|error| backend::audio_fault(&error, false))?;
    let name = platform::input_name(&device);
    let channels = usize::from(config.channels()).max(1);
    let nearest_sample_rate_step = f64::from(SAMPLE_RATE) / f64::from(config.sample_rate());
    let mut due = 0f64;
    let mut block = Vec::with_capacity(BLOCK);
    let mut processed = [0f32; BLOCK];
    let mut frame = Vec::with_capacity(FRAME);
    let delay_ms = io.delay_ms;
    let weak = Arc::downgrade(io);
    let mut on_mono = move |sample: f32| {
        due += nearest_sample_rate_step;
        while due >= 1. {
            due -= 1.;
            block.push(sample);
        }
        if block.len() < BLOCK {
            return;
        }
        let Some(io) = weak.upgrade() else { return };
        {
            let mut apm = lock(&io.apm);
            let _ = apm.set_stream_delay_ms(delay_ms);
            if apm
                .process_capture_f32(&[&block[..BLOCK]], &mut [&mut processed[..]])
                .is_err()
            {
                processed.copy_from_slice(&block[..BLOCK]);
            }
        }
        block.clear();
        frame.extend_from_slice(&processed);
        if frame.len() >= FRAME {
            let mut whole = [0f32; FRAME];
            whole.copy_from_slice(&frame[..FRAME]);
            frame.clear();
            io.heard(whole);
        }
    };
    let errors = io.clone();
    let on_error = move |error: cpal::Error| {
        if matches!(
            error.kind(),
            cpal::ErrorKind::DeviceNotAvailable
                | cpal::ErrorKind::BackendError
                | cpal::ErrorKind::StreamInvalidated
        ) {
            errors.set_status(backend::audio_fault(&error, true), String::new());
        }
    };
    macro_rules! typed {
        ($t:ty) => {
            device.build_input_stream::<$t, _, _>(
                backend::with_twenty_millisecond_buffer(&config),
                move |data: &[$t], _| {
                    for chunk in data.chunks(channels) {
                        let mono = chunk
                            .iter()
                            .map(|s| <f32 as cpal::FromSample<$t>>::from_sample_(*s))
                            .sum::<f32>()
                            / chunk.len() as f32;
                        on_mono(mono);
                    }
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
            return Err(Status::Failed(format!("the microphone sends {other}")));
        }
    }
    .map_err(|error| backend::audio_fault(&error, false))?;
    stream
        .play()
        .map_err(|error| backend::audio_fault(&error, false))?;
    io.set_status(Status::Live, name);
    Ok((stream, holding, session, prepared))
}

type Opened = (
    cpal::Stream,
    backend::Holding,
    platform::Active,
    platform::Prepared,
);

fn open_output(
    host: &cpal::Host,
    io: &Arc<Io>,
    selected: Option<&str>,
) -> Result<(cpal::Stream, platform::Active), Status> {
    let device = platform::find(host, selected, false).ok_or(Status::NoDevice)?;
    let session = platform::activate(None)?;
    let config = device
        .default_output_config()
        .map_err(|error| backend::audio_fault(&error, false))?;
    let channels = usize::from(config.channels()).max(1);
    let nearest_sample_rate_step = f64::from(SAMPLE_RATE) / f64::from(config.sample_rate());
    let mut due = 0f64;
    let mut frame = [0f32; FRAME];
    let mut at = FRAME;
    let mut sample = 0f32;
    let mut scratch = [0f32; BLOCK];
    let weak = Arc::downgrade(io);
    let mut next = move || {
        due += nearest_sample_rate_step;
        while due >= 1. {
            due -= 1.;
            if at >= FRAME {
                at = 0;
                match weak.upgrade() {
                    Some(io) => {
                        io.mixer.pull(&mut frame);
                        let mut apm = lock(&io.apm);
                        for block in frame.chunks(BLOCK) {
                            let _ = apm.process_render_f32(&[block], &mut [&mut scratch[..]]);
                        }
                    }
                    None => frame.fill(0.),
                }
            }
            sample = frame[at];
            at += 1;
        }
        sample
    };
    macro_rules! typed {
        ($t:ty) => {
            device.build_output_stream::<$t, _, _>(
                backend::with_twenty_millisecond_buffer(&config),
                move |data: &mut [$t], _| {
                    for chunk in data.chunks_mut(channels) {
                        let value = <$t as cpal::FromSample<f32>>::from_sample_(next());
                        chunk.fill(value);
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
    .map_err(|error| backend::audio_fault(&error, false))?;
    stream
        .play()
        .map_err(|error| backend::audio_fault(&error, false))?;
    Ok((stream, session))
}

pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub(crate) fn frame_due(started: Instant, n: u64) -> Instant {
    started + Duration::from_millis(20 * n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failed_device_is_asked_again_after_the_retry_a_denied_one_after_a_reset() {
        let now = Instant::now();
        let mut retry = Retry::default();
        assert!(retry.may(now));
        retry.failed(now, &Status::Busy);
        assert!(!retry.may(now + RETRY / 2));
        assert!(retry.may(now + RETRY));
        retry.failed(now, &Status::Denied);
        assert!(!retry.may(now + RETRY * 10));
        retry.reset();
        assert!(retry.may(now));
    }

    #[test]
    fn a_changed_device_closes_its_old_stream_before_replacement() {
        struct Stream(Arc<Mutex<Vec<&'static str>>>);
        impl Drop for Stream {
            fn drop(&mut self) {
                lock(&self.0).push("closed");
            }
        }
        let events = Arc::new(Mutex::new(Vec::new()));
        let mut stream = Some(Stream(events.clone()));
        let mut selected = Some("first".into());
        assert!(!select_device(
            &mut stream,
            &mut selected,
            &Some("first".into())
        ));
        assert!(stream.is_some());
        assert!(lock(&events).is_empty());
        assert!(select_device(
            &mut stream,
            &mut selected,
            &Some("second".into())
        ));
        assert!(stream.is_none());
        assert_eq!(*lock(&events), ["closed"]);
        stream = Some(Stream(events.clone()));
        assert!(select_device(&mut stream, &mut selected, &None));
        assert!(stream.is_none());
        assert_eq!(*lock(&events), ["closed", "closed"]);
        assert_eq!(selected, None);
    }

    #[test]
    fn a_routed_output_tells_each_ask_it_covers_once_and_keeps_the_later_ones() {
        let (told, heard) = mpsc::channel();
        let first = told.clone();
        lock(&ROUTED).push((
            1,
            Box::new(move |routed| {
                let _ = first.send((1, routed));
            }),
        ));
        lock(&ROUTED).push((
            2,
            Box::new(move |routed| {
                let _ = told.send((2, routed));
            }),
        ));
        tell_routed(1, &Ok(()));
        assert_eq!(heard.try_recv(), Ok((1, Ok(()))));
        assert!(heard.try_recv().is_err());
        tell_routed(2, &Err(Status::NoDevice));
        assert_eq!(heard.try_recv(), Ok((2, Err(Status::NoDevice))));
        assert!(lock(&ROUTED).is_empty());
    }

    #[test]
    fn voice_io_honors_new_device_choices_until_its_last_hold() {
        static TOLD: Mutex<Option<mpsc::Sender<bool>>> = Mutex::new(None);
        fn told(alive: bool) {
            if let Some(sender) = lock(&TOLD).as_ref() {
                let _ = sender.send(alive);
            }
        }
        let (sender, receiver) = mpsc::channel();
        *lock(&TOLD) = Some(sender);
        on_life(told);
        select_devices(Some("first-input".into()), Some("first-output".into()));
        let first = hold();
        select_devices(Some("second-input".into()), Some("second-output".into()));
        let second = hold();
        assert!(Arc::ptr_eq(&first, &second));
        assert!(receiver.recv().unwrap());
        assert_eq!(lock(&DEVICES).input.as_deref(), Some("second-input"));
        assert_eq!(lock(&DEVICES).output.as_deref(), Some("second-output"));
        select_output(Some("playback-output".into()));
        assert_eq!(lock(&DEVICES).input.as_deref(), Some("second-input"));
        assert_eq!(lock(&DEVICES).output.as_deref(), Some("playback-output"));
        select_devices(None, None);
        assert!(lock(&DEVICES).input.is_none());
        drop(first);
        assert_eq!(receiver.try_recv(), Err(mpsc::TryRecvError::Empty));
        drop(second);
        assert!(!receiver.recv().unwrap());
    }
}
