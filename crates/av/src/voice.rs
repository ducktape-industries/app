//! The app's one voice I/O, which every call shares: the microphone, echo-cancelled, to every
//! capture, and every remote voice mixed on one speaker. One thread owns its two devices, their
//! choice and its life, and moves only by what it is told.
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak, mpsc};

use ducktape_locale::Phrase;

use crate::backend::{self, Hears, MicFeed, Status};
use crate::changes;
use crate::choice::Pick;
use crate::codec::{FRAME, SAMPLE_RATE};
use crate::feed::Lease;
use crate::meter::{Loudness, Moment, Speaking};
use crate::mixer::{self, Mixer, Source};
use crate::owner::Sink;
use crate::platform;
pub use crate::route::{Captured, Played, Speaker};
use crate::route::{Choice, Devices, Happened, Opening, Route};
use crate::speaker::{self, Plays, Resample};

const BLOCK: usize = 480;
const DELAY_MS: i32 = 60;

type HearsCapture = Arc<dyn Fn(Captured<'_>) + Send + Sync>;
type HearsVoice = Arc<dyn Fn(Played) + Send + Sync>;

/// A hold on the app's voice I/O.
pub type Held = Arc<Io>;

struct Microphone {
    status: (Status, Phrase),
    captures: Vec<(u64, HearsCapture)>,
}

struct Output {
    speaker: Speaker,
    voices: Vec<(u64, HearsVoice)>,
}

/// The app's voice I/O while anything holds it.
pub struct Io {
    microphone: Mutex<Microphone>,
    output: Mutex<Output>,
    choice: Mutex<Choice>,
    apm: Mutex<sonora::AudioProcessing>,
    mixer: Mixer,
    next: AtomicU64,
    tell: mpsc::Sender<Happened>,
}

struct Life {
    io: Weak<Io>,
    running: bool,
    next: Option<mpsc::Receiver<Happened>>,
    told: Option<fn(bool)>,
}

static LIFE: Mutex<Life> = Mutex::new(Life {
    io: Weak::new(),
    running: false,
    next: None,
    told: None,
});

/// Sets what is told the voice I/O began and ended; the first set stands.
pub fn on_life(told: fn(bool)) {
    lock(&LIFE).told.get_or_insert(told);
}

/// The app's voice I/O, begun with the system's own devices where nothing holds it, and `pick`
/// chosen on it.
pub fn hold(pick: Pick) -> Arc<Io> {
    let mut life = lock(&LIFE);
    if let Some(io) = life.io.upgrade() {
        io.pick(pick);
        return io;
    }
    let (tell, happened) = mpsc::channel();
    let io = Io::new(tell);
    lock(&io.choice).take(pick);
    life.io = Arc::downgrade(&io);
    if life.running {
        life.next = Some(happened);
        return io;
    }
    let held = life.io.clone();
    let spawned = std::thread::Builder::new()
        .name("av-voice".into())
        .spawn(move || run(held, happened));
    match spawned {
        Ok(_) => {
            life.running = true;
            if let Some(told) = life.told {
                told(true);
            }
        }
        Err(error) => {
            let failed = Status::failed(&error);
            io.set_microphone(failed.clone(), Phrase::default());
            io.set_speaker(Speaker {
                status: failed,
                instead: false,
            });
        }
    }
    io
}

/// Moves every voice to `output`, told once it plays there or why it does not.
pub fn route_output(
    output: Option<String>,
    told: impl FnOnce(Result<(), Status>) + Send + 'static,
) {
    let io = lock(&LIFE).io.upgrade();
    let Some(io) = io else {
        return told(Ok(()));
    };
    lock(&io.choice).output = output;
    let _ = io.tell.send(Happened::Routed(Box::new(told)));
}

fn run(mut io: Weak<Io>, mut happened: mpsc::Receiver<Happened>) {
    loop {
        platform::call(true);
        serve(SYSTEM, &io, &happened);
        let mut life = lock(&LIFE);
        match life.next.take() {
            Some(next) => {
                io = life.io.clone();
                happened = next;
            }
            None => {
                platform::call(false);
                life.running = false;
                if let Some(told) = life.told {
                    told(false);
                }
                return;
            }
        }
    }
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

impl Io {
    fn new(tell: mpsc::Sender<Happened>) -> Arc<Self> {
        Arc::new(Self {
            microphone: Mutex::new(Microphone {
                status: Default::default(),
                captures: Vec::new(),
            }),
            output: Mutex::new(Output {
                speaker: Speaker::default(),
                voices: Vec::new(),
            }),
            choice: Mutex::default(),
            apm: Mutex::new(apm()),
            mixer: Mixer::default(),
            next: AtomicU64::new(0),
            tell,
        })
    }

    /// The person's pick of the app's microphone or speaker, for every call.
    pub fn pick(&self, pick: Pick) {
        if pick != Pick::default() {
            lock(&self.choice).take(pick);
            let _ = self.tell.send(Happened::Wanted);
        }
    }

    /// The microphone, open while any capture lives: `heard` is told where it is and what it
    /// hears, on its own thread.
    pub fn capture(
        self: &Arc<Self>,
        heard: impl Fn(Captured<'_>) + Send + Sync + 'static,
    ) -> Capture {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let mut microphone = lock(&self.microphone);
        let (status, name) = microphone.status.clone();
        heard(Captured::Status(status, name));
        microphone.captures.push((id, Arc::new(heard)));
        drop(microphone);
        let _ = self.tell.send(Happened::Wanted);
        Capture {
            id,
            io: self.clone(),
        }
    }

    /// One more remote voice on the speaker, which plays while any lives: `heard` is told where
    /// the speaker is and whether the person speaks. `Err` when this build decodes none.
    pub fn voice(
        self: &Arc<Self>,
        heard: impl Fn(Played) + Send + Sync + 'static,
    ) -> Result<Voice, String> {
        let heard: HearsVoice = Arc::new(heard);
        let (speaking, speaks) = (Mutex::new(Speaking::default()), heard.clone());
        let loudness = Arc::new(Loudness::default());
        let hears = loudness.clone();
        let source = self.mixer.source(move |level| {
            hears.hear(level);
            if let Some(now) = lock(&speaking).changed(level, Moment::now()) {
                speaks(Played::Speaking(now));
            }
        })?;
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let mut output = lock(&self.output);
        heard(Played::Speaker(output.speaker.clone()));
        output.voices.push((id, heard));
        drop(output);
        let _ = self.tell.send(Happened::Wanted);
        Ok(Voice {
            source,
            loudness,
            id,
            io: self.clone(),
        })
    }

    fn heard(&self, frame: [f32; FRAME]) {
        let level = mixer::level(&frame);
        let captures: Vec<HearsCapture> = lock(&self.microphone)
            .captures
            .iter()
            .map(|(_, heard)| heard.clone())
            .collect();
        for heard in captures {
            heard(Captured::Frame(&frame, level));
        }
    }

    fn set_microphone(&self, status: Status, name: Phrase) {
        let mut microphone = lock(&self.microphone);
        microphone.status = (status.clone(), name.clone());
        for (_, heard) in &microphone.captures {
            heard(Captured::Status(status.clone(), name.clone()));
        }
    }

    fn set_speaker(&self, speaker: Speaker) {
        let mut output = lock(&self.output);
        if output.speaker == speaker {
            return;
        }
        output.speaker = speaker.clone();
        for (_, heard) in &output.voices {
            heard(Played::Speaker(speaker.clone()));
        }
    }
}

impl Drop for Io {
    fn drop(&mut self) {
        let _ = self.tell.send(Happened::Wanted);
    }
}

/// A hold on the microphone, from [`Io::capture`].
pub struct Capture {
    id: u64,
    io: Arc<Io>,
}

impl Drop for Capture {
    fn drop(&mut self) {
        lock(&self.io.microphone)
            .captures
            .retain(|(id, _)| *id != self.id);
        let _ = self.io.tell.send(Happened::Wanted);
    }
}

/// A remote voice on the speaker, from [`Io::voice`].
pub struct Voice {
    source: Source,
    loudness: Arc<Loudness>,
    id: u64,
    io: Arc<Io>,
}

impl Voice {
    /// `packet` numbered `seq` by its sender.
    pub fn push(&self, seq: u64, packet: Vec<u8>) {
        self.source.push(seq, packet);
    }

    pub fn loudness(&self) -> &Arc<Loudness> {
        &self.loudness
    }
}

impl Drop for Voice {
    fn drop(&mut self) {
        lock(&self.io.output)
            .voices
            .retain(|(id, _)| *id != self.id);
        let _ = self.io.tell.send(Happened::Wanted);
    }
}

#[derive(Clone, Copy)]
struct System {
    microphone: fn(Option<String>, Arc<dyn Hears>) -> Arc<Lease>,
    speaker: fn(Option<String>, Arc<dyn Plays>) -> Arc<Lease>,
    lists_speaker: fn(&str) -> bool,
}

const SYSTEM: System = System {
    microphone: backend::lease_microphone_to,
    speaker: speaker::lease,
    lists_speaker: |id| platform::find(&cpal::default_host(), Some(id), false).is_some(),
};

struct Served<'a> {
    io: &'a Arc<Io>,
    system: System,
}

impl Devices for Served<'_> {
    type Lease = Arc<Lease>;

    fn choice(&self) -> Choice {
        lock(&self.io.choice).clone()
    }

    fn captures(&self) -> bool {
        !lock(&self.io.microphone).captures.is_empty()
    }

    fn plays(&self) -> bool {
        !lock(&self.io.output).voices.is_empty()
    }

    fn microphone(&self, device: Option<String>, opening: Opening) -> Arc<Lease> {
        (self.system.microphone)(device, Heard::new(self.io, opening))
    }

    fn speaker(&self, device: Option<String>, opening: Opening) -> Arc<Lease> {
        (self.system.speaker)(device, Playing::new(self.io, opening))
    }

    fn lists_speaker(&self, id: &str) -> bool {
        (self.system.lists_speaker)(id)
    }

    fn tell_microphone(&self, status: Status, name: Phrase) {
        self.io.set_microphone(status, name);
    }

    fn tell_speaker(&self, speaker: Speaker) {
        self.io.set_speaker(speaker);
    }
}

fn serve(system: System, held: &Weak<Io>, happened: &mpsc::Receiver<Happened>) {
    let Some(tell) = held.upgrade().map(|io| io.tell.clone()) else {
        return;
    };
    let _listening = changes::listen(move || {
        let _ = tell.send(Happened::DevicesChanged);
    });
    let mut route = Route::default();
    let mut news = Happened::Wanted;
    while let Some(io) = held.upgrade() {
        let on = Served { io: &io, system };
        route.heard(&on, news);
        route.settle(&on);
        drop(io);
        match happened.recv() {
            Ok(next) => news = next,
            Err(_) => return,
        }
    }
}

struct Heard {
    io: Weak<Io>,
    opening: Opening,
    tell: mpsc::Sender<Happened>,
    feed: Arc<MicFeed>,
    taken: Mutex<Taken>,
}

struct Taken {
    due: f64,
    block: Vec<f32>,
    processed: [f32; BLOCK],
    frame: Vec<f32>,
}

impl Heard {
    fn new(io: &Arc<Io>, opening: Opening) -> Arc<Self> {
        Arc::new(Self {
            io: Arc::downgrade(io),
            opening,
            tell: io.tell.clone(),
            feed: Arc::default(),
            taken: Mutex::new(Taken {
                due: 0.,
                block: Vec::with_capacity(BLOCK),
                processed: [0.; BLOCK],
                frame: Vec::with_capacity(FRAME),
            }),
        })
    }
}

impl Sink for Heard {
    fn told(&self, status: &Status, device: &Phrase) {
        self.feed.set_status(status.clone(), device.clone());
        let told = Happened::Microphone(self.opening.number, status.clone(), device.clone());
        let _ = self.tell.send(told);
    }
}

impl Hears for Heard {
    fn heard(&self, mono: &[f32], rate: u32) {
        let Some(io) = self.io.upgrade() else { return };
        self.opening.sounded.store(true, Ordering::Relaxed);
        let step = f64::from(SAMPLE_RATE) / f64::from(rate.max(1));
        let mut taken = lock(&self.taken);
        let Taken {
            due,
            block,
            processed,
            frame,
        } = &mut *taken;
        for &sample in mono {
            *due += step;
            while *due >= 1. {
                *due -= 1.;
                block.push(sample);
            }
            if block.len() < BLOCK {
                continue;
            }
            {
                let mut apm = lock(&io.apm);
                let _ = apm.set_stream_delay_ms(DELAY_MS);
                if apm
                    .process_capture_f32(&[&block[..BLOCK]], &mut [&mut processed[..]])
                    .is_err()
                {
                    processed.copy_from_slice(&block[..BLOCK]);
                }
            }
            block.clear();
            frame.extend_from_slice(&processed[..]);
            if frame.len() >= FRAME {
                let mut whole = [0f32; FRAME];
                whole.copy_from_slice(&frame[..FRAME]);
                frame.clear();
                io.heard(whole);
            }
        }
    }

    fn route(&self) -> Arc<MicFeed> {
        self.feed.clone()
    }
}

struct Playing {
    io: Weak<Io>,
    opening: Opening,
    tell: mpsc::Sender<Happened>,
    line: Mutex<Line>,
}

struct Line {
    resample: Resample,
    frame: [f32; FRAME],
    at: usize,
}

impl Playing {
    fn new(io: &Arc<Io>, opening: Opening) -> Arc<Self> {
        Arc::new(Self {
            io: Arc::downgrade(io),
            opening,
            tell: io.tell.clone(),
            line: Mutex::new(Line {
                resample: Resample::default(),
                frame: [0.; FRAME],
                at: FRAME,
            }),
        })
    }
}

impl Sink for Playing {
    fn told(&self, status: &Status, _: &Phrase) {
        let _ = self
            .tell
            .send(Happened::Speaker(self.opening.number, status.clone()));
    }
}

impl Plays for Playing {
    fn play(&self, mono: &mut [f32], rate: u32) {
        let Some(io) = self.io.upgrade() else { return };
        self.opening.sounded.store(true, Ordering::Relaxed);
        let mut held = lock(&self.line);
        let Line {
            resample,
            frame,
            at,
        } = &mut *held;
        for out in mono {
            *out = resample.next(SAMPLE_RATE, rate, || {
                if *at >= FRAME {
                    *at = 0;
                    io.mixer.pull(frame);
                    let mut echoed = [0f32; BLOCK];
                    let mut apm = lock(&io.apm);
                    for block in frame.chunks(BLOCK) {
                        let _ = apm.process_render_f32(&[block], &mut [&mut echoed[..]]);
                    }
                }
                *at += 1;
                frame[*at - 1]
            });
        }
    }
}

pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::choice::Named;
    use crate::owner::Owner;
    use std::sync::OnceLock;

    enum Told {
        Leases,
        Lost,
    }

    type Plugged = (&'static str, Option<mpsc::Sender<Told>>);

    /// Speakers a test plugs in and pulls out, each telling when it opens.
    struct Speakers {
        plugged: Mutex<Vec<Plugged>>,
        opened: Mutex<Option<mpsc::Sender<String>>>,
    }

    static SPEAKERS: Speakers = Speakers {
        plugged: Mutex::new(Vec::new()),
        opened: Mutex::new(None),
    };
    static OWNER: Owner<dyn Plays> = Owner::new("test-speaker", serve_speaker);

    const FAKE: System = System {
        microphone: |_, _| Lease::new(|| {}),
        speaker: |device, sink| OWNER.lease(device, sink),
        lists_speaker: |id| lock(&SPEAKERS.plugged).iter().any(|(name, _)| *name == id),
    };

    impl Speakers {
        fn plug(&self, name: &'static str) {
            lock(&self.plugged).push((name, None));
        }

        fn unplug(&self, name: &str) {
            let mut plugged = lock(&self.plugged);
            let at = plugged.iter().position(|(held, _)| *held == name);
            if let (_, Some(tell)) = plugged.remove(at.expect("plugged")) {
                let _ = tell.send(Told::Lost);
            }
        }
    }

    fn serve_speaker(owner: &'static Owner<dyn Plays>, device: &Option<String>) -> Option<Status> {
        let name = device.clone().unwrap_or("default".into());
        let (tell, told) = mpsc::channel();
        {
            let mut plugged = lock(&SPEAKERS.plugged);
            let Some((_, held)) = plugged.iter_mut().find(|(held, _)| *held == name) else {
                return Some(Status::NoDevice);
            };
            *held = Some(tell.clone());
        }
        owner.on_change(device, move || {
            let _ = tell.send(Told::Leases);
        });
        for sink in owner.sinks(device) {
            sink.play(&mut [0.; 8], SAMPLE_RATE);
        }
        owner.set_status(device, Status::Live);
        if let Some(opened) = &*lock(&SPEAKERS.opened) {
            let _ = opened.send(name);
        }
        while owner.wants(device) {
            if let Ok(Told::Lost) = told.recv() {
                return Some(Status::Gone(Phrase::as_is("The speaker was disconnected.")));
            }
        }
        None
    }

    fn served() -> Arc<Io> {
        let (tell, happened) = mpsc::channel();
        let io = Io::new(tell);
        let held = Arc::downgrade(&io);
        std::thread::spawn(move || serve(FAKE, &held, &happened));
        io
    }

    #[test]
    fn a_lost_speaker_is_told_and_the_voices_go_on_until_the_picked_one_is_back() {
        let (opened, opens) = mpsc::channel();
        *lock(&SPEAKERS.opened) = Some(opened);
        SPEAKERS.plug("headset");
        let io = served();
        io.pick(Pick {
            input: None,
            output: Some(Some("headset".into())),
        });
        let (tell, told) = mpsc::channel();
        let voice = io.voice(move |played| {
            let _ = tell.send(played);
        });
        let picked = |status| {
            Ok(Played::Speaker(Speaker {
                status,
                instead: false,
            }))
        };
        let instead = |status| {
            Ok(Played::Speaker(Speaker {
                status,
                instead: true,
            }))
        };
        assert_eq!(told.recv(), picked(Status::Starting));
        assert_eq!(opens.recv().unwrap(), "headset");
        assert_eq!(told.recv(), picked(Status::Live));
        SPEAKERS.unplug("headset");
        assert_eq!(told.recv(), instead(Status::Starting), "its loss is told");
        assert_eq!(told.recv(), instead(Status::NoDevice), "none is left");
        SPEAKERS.plug("default");
        changes::devices_changed();
        assert_eq!(opens.recv().unwrap(), "default", "one that comes is taken");
        assert_eq!(told.recv(), instead(Status::Live));
        SPEAKERS.plug("headset");
        changes::devices_changed();
        assert_eq!(opens.recv().unwrap(), "headset", "the picked one is back");
        assert_eq!(told.recv(), picked(Status::Live));
        SPEAKERS.unplug("headset");
        assert_eq!(told.recv(), instead(Status::Starting));
        assert_eq!(told.recv(), instead(Status::Live), "the voices go on");
        let (routed, moved) = mpsc::channel();
        lock(&io.choice).output = Some("missing".into());
        let _ = io.tell.send(Happened::Routed(Box::new(move |result| {
            let _ = routed.send(result);
        })));
        assert_eq!(moved.recv(), Ok(Err(Status::NoDevice)), "a pick not there");
        assert_eq!(told.recv(), instead(Status::Starting));
        assert_eq!(told.recv(), instead(Status::Live), "leaves them going on");
        drop(voice);
    }

    #[test]
    fn a_call_that_names_no_device_leaves_the_ones_the_first_call_picked() {
        static TOLD: OnceLock<Mutex<mpsc::Sender<bool>>> = OnceLock::new();
        fn told(alive: bool) {
            if let Some(tell) = TOLD.get() {
                let _ = lock(tell).send(alive);
            }
        }
        let (tell, lives) = mpsc::channel();
        TOLD.set(Mutex::new(tell)).expect("once");
        on_life(told);
        let headset = Some("headset".to_owned());
        let picked = || Choice {
            input: headset.clone(),
            output: headset.clone(),
        };
        let huddle = hold(Named::default().opened(&headset, &headset));
        assert!(lives.recv().unwrap());
        let call = hold(Named::default().opened(&None, &None));
        assert!(Arc::ptr_eq(&huddle, &call), "every call shares the one");
        assert_eq!(*lock(&huddle.choice), picked());
        drop(huddle);
        assert_eq!(*lock(&call.choice), picked());
        drop(call);
        assert!(!lives.recv().unwrap(), "told once its last hold went");
        let next = hold(Pick::default());
        assert_eq!(*lock(&next.choice), Choice::default(), "it begins anew");
        drop(next);
        let taken_while_that_one_ends = hold(Pick::default());
        let (tell, routed) = mpsc::channel();
        route_output(None, move |result| {
            let _ = tell.send(result);
        });
        assert_eq!(routed.recv(), Ok(Ok(())), "and it is served");
        drop(taken_while_that_one_ends);
    }
}
