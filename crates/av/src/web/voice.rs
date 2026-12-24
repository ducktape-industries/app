//! The app's one voice I/O in a browser, as `voice.rs` is on every other system: one microphone
//! for every capture and one audio context the calls play on, whose speaker nothing else moves.
//! `route.rs` decides; here the page's devices are opened and their news is told.
use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::sync::atomic::Ordering;

use ducktape_locale::{Phrase, phrase};
use futures_channel::{mpsc, oneshot};
use futures_lite::StreamExt as _;
use js_sys::Promise;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::{JsFuture, spawn_local};

use super::call::VoiceReceiver;
use super::{MicStream, heard_level, level, listed, of_kind, refused};
use crate::choice::Pick;
use crate::feed::{SOUND_FRAME, Status};
use crate::meter::{Loudness, Moment, Speaking};
pub use crate::route::{Captured, Played, Speaker};
use crate::route::{Choice, Devices, Happened, Opening, Route};

#[wasm_bindgen(module = "/src/web/media.js")]
extern "C" {
    type Watch;
    #[wasm_bindgen(constructor)]
    fn new(changed: &Closure<dyn FnMut()>) -> Watch;
    #[wasm_bindgen(method)]
    fn close(this: &Watch);

    type CallSpeaker;
    #[wasm_bindgen(constructor)]
    fn new() -> CallSpeaker;
    #[wasm_bindgen(method)]
    fn route(this: &CallSpeaker, output: Option<String>) -> Promise;
    #[wasm_bindgen(method)]
    fn close(this: &CallSpeaker);

    pub(crate) type Heard;
    #[wasm_bindgen(constructor, catch)]
    fn new(speaker: &CallSpeaker, level: &Closure<dyn FnMut(f32)>) -> Result<Heard, JsValue>;
    #[wasm_bindgen(method, catch)]
    fn play(this: &Heard, stream: &JsValue) -> Result<(), JsValue>;
    #[wasm_bindgen(method)]
    fn close(this: &Heard);
}

type HearsCapture = Rc<dyn Fn(Captured<'_>)>;
type HearsVoice = Rc<dyn Fn(Played)>;
type Tell = mpsc::UnboundedSender<Happened>;

/// A hold on the app's voice I/O.
pub type Held = Rc<Io>;

/// The app's voice I/O while anything holds it.
pub struct Io {
    microphone: RefCell<(Status, Phrase)>,
    captures: RefCell<Vec<(u64, HearsCapture)>>,
    track: RefCell<Option<(u64, JsValue)>>,
    speaker: RefCell<Speaker>,
    voices: RefCell<Vec<(u64, HearsVoice)>>,
    choice: RefCell<Choice>,
    listed: RefCell<Vec<String>>,
    plays_on: RefCell<Option<(u64, String)>>,
    context: CallSpeaker,
    next: Cell<u64>,
    tell: Tell,
    watch: Watch,
    _changed: Closure<dyn FnMut()>,
}

thread_local! {
    static HELD: RefCell<Weak<Io>> = const { RefCell::new(Weak::new()) };
}

/// The app's voice I/O, begun with the system's own devices where nothing holds it, and `pick`
/// chosen on it.
pub fn hold(pick: Pick) -> Held {
    if let Some(io) = HELD.with_borrow(Weak::upgrade) {
        io.pick(pick);
        return io;
    }
    let (tell, happened) = mpsc::unbounded();
    let io = Rc::new_cyclic(|io| Io::new(io.clone(), tell));
    io.choice.borrow_mut().take(pick);
    HELD.set(Rc::downgrade(&io));
    spawn_local(serve(Rc::downgrade(&io), happened));
    io
}

/// Moves every voice to `output`, told once it plays there or why it does not.
pub fn route_output(
    output: Option<String>,
    told: impl FnOnce(Result<(), Status>) + Send + 'static,
) {
    let Some(io) = HELD.with_borrow(Weak::upgrade) else {
        return told(Ok(()));
    };
    io.choice.borrow_mut().output = output;
    io.say(Happened::Routed(Box::new(told)));
}

async fn serve(held: Weak<Io>, mut happened: mpsc::UnboundedReceiver<Happened>) {
    let mut route = Route::default();
    let mut news = Happened::Wanted;
    while let Some(io) = held.upgrade() {
        let on = Served(&io);
        route.heard(&on, news);
        route.settle(&on);
        drop(io);
        match happened.next().await {
            Some(next) => news = next,
            None => return,
        }
    }
}

impl Io {
    fn new(io: Weak<Self>, tell: Tell) -> Self {
        let changed = Closure::new(move || {
            let io = io.clone();
            spawn_local(async move {
                let Ok(listed) = listed().await else { return };
                if let Some(io) = io.upgrade() {
                    io.devices_listed(of_kind(&listed, "audiooutput"));
                }
            });
        });
        Self {
            microphone: RefCell::default(),
            captures: RefCell::default(),
            track: RefCell::default(),
            speaker: RefCell::default(),
            voices: RefCell::default(),
            choice: RefCell::default(),
            listed: RefCell::default(),
            plays_on: RefCell::default(),
            context: CallSpeaker::new(),
            next: Cell::new(0),
            tell,
            watch: Watch::new(&changed),
            _changed: changed,
        }
    }

    fn say(&self, news: Happened) {
        let _ = self.tell.unbounded_send(news);
    }

    fn devices_listed(&self, speakers: Vec<(String, String)>) {
        let listed: Vec<String> = speakers.into_iter().map(|(id, _)| id).collect();
        let lost = self
            .plays_on
            .borrow_mut()
            .take_if(|(_, on)| !listed.contains(on));
        *self.listed.borrow_mut() = listed;
        if let Some((number, _)) = lost {
            let gone = Status::Gone(phrase(
                "The speaker was disconnected.",
                "스피커 연결이 끊어졌습니다.",
            ));
            self.say(Happened::Speaker(number, gone));
        }
        self.say(Happened::DevicesChanged);
    }

    /// The person's pick of the app's microphone or speaker, for every call.
    pub fn pick(&self, pick: Pick) {
        if pick != Pick::default() {
            self.choice.borrow_mut().take(pick);
            self.say(Happened::Wanted);
        }
    }

    fn numbered(&self) -> u64 {
        self.next.replace(self.next.get() + 1)
    }

    /// The microphone, open while any capture lives: `heard` is told where it is and what it
    /// hears.
    pub fn capture(self: &Rc<Self>, heard: impl Fn(Captured<'_>) + 'static) -> Capture {
        let id = self.numbered();
        let (status, name) = self.microphone.borrow().clone();
        heard(Captured::Status(status, name));
        self.captures.borrow_mut().push((id, Rc::new(heard)));
        self.say(Happened::Wanted);
        Capture {
            id,
            io: self.clone(),
        }
    }

    /// The open microphone's `MediaStreamTrack`, for the page's own peer connection: shared, so
    /// never stopped or disabled by whoever sends it.
    pub fn track(&self) -> Option<JsValue> {
        self.track.borrow().as_ref().map(|(_, track)| track.clone())
    }

    /// One more remote voice on the speaker, its packets pushed: `heard` is told where the
    /// speaker is and whether the person speaks. `Err` when this browser decodes none.
    pub fn voice(self: &Rc<Self>, heard: impl Fn(Played) + 'static) -> Result<Voice, String> {
        let heard: HearsVoice = Rc::new(heard);
        let line = Line::new(&self.context, heard.clone())?;
        let failed = heard.clone();
        let packets = VoiceReceiver::new(&line.heard, move |why| failed(Played::Undecoded(why)))?;
        Ok(self.play(heard, line, Some(packets)))
    }

    /// One more remote voice on the speaker, `stream` the `MediaStream` the page's own peer
    /// connection plays.
    pub fn voice_of(
        self: &Rc<Self>,
        stream: &JsValue,
        heard: impl Fn(Played) + 'static,
    ) -> Result<Voice, String> {
        let heard: HearsVoice = Rc::new(heard);
        let line = Line::new(&self.context, heard.clone())?;
        line.heard
            .play(stream)
            .map_err(|error| super::said(&error))?;
        Ok(self.play(heard, line, None))
    }

    fn play(
        self: &Rc<Self>,
        heard: HearsVoice,
        line: Line,
        packets: Option<VoiceReceiver>,
    ) -> Voice {
        let id = self.numbered();
        heard(Played::Speaker(self.speaker.borrow().clone()));
        self.voices.borrow_mut().push((id, heard));
        self.say(Happened::Wanted);
        Voice {
            packets,
            last: Cell::new(None),
            line,
            id,
            io: self.clone(),
        }
    }

    fn heard(&self, frame: &[f32]) {
        let Ok(frame) = <&[f32; SOUND_FRAME]>::try_from(frame) else {
            return;
        };
        let level = heard_level(frame);
        for heard in told(&self.captures) {
            heard(Captured::Frame(frame, level));
        }
    }
}

fn told<T: Clone>(held: &RefCell<Vec<(u64, T)>>) -> Vec<T> {
    held.borrow()
        .iter()
        .map(|(_, heard)| heard.clone())
        .collect()
}

impl Drop for Io {
    fn drop(&mut self) {
        self.watch.close();
        self.context.close();
        self.say(Happened::Wanted);
    }
}

/// A hold on the microphone, from [`Io::capture`].
pub struct Capture {
    id: u64,
    io: Held,
}

impl Drop for Capture {
    fn drop(&mut self) {
        self.io
            .captures
            .borrow_mut()
            .retain(|(id, _)| *id != self.id);
        self.io.say(Happened::Wanted);
    }
}

struct Line {
    heard: Heard,
    loudness: Arc<Loudness>,
    _level: Closure<dyn FnMut(f32)>,
}

impl Line {
    fn new(context: &CallSpeaker, told: HearsVoice) -> Result<Self, String> {
        let mut speaking = Speaking::default();
        let loudness = Arc::new(Loudness::default());
        let hears = loudness.clone();
        let levels = Closure::new(move |mean_square: f32| {
            let level = level(mean_square);
            hears.hear(level);
            if let Some(now) = speaking.changed(level, Moment::now()) {
                told(Played::Speaking(now));
            }
        });
        let heard = Heard::new(context, &levels).map_err(|error| super::said(&error))?;
        Ok(Self {
            heard,
            loudness,
            _level: levels,
        })
    }
}

impl Drop for Line {
    fn drop(&mut self) {
        self.heard.close();
    }
}

/// A remote voice on the speaker, from [`Io::voice`] or [`Io::voice_of`].
pub struct Voice {
    packets: Option<VoiceReceiver>,
    last: Cell<Option<u64>>,
    line: Line,
    id: u64,
    io: Held,
}

impl Voice {
    /// `packet` numbered `seq` by its sender; one behind the last is dropped, unless so far
    /// behind that the sender began again.
    pub fn push(&self, seq: u64, packet: Vec<u8>) {
        let late = |last| seq <= last && last - seq < crate::jitter::RESTART;
        if self.last.get().is_some_and(late) {
            return;
        }
        self.last.set(Some(seq));
        if let Some(packets) = &self.packets {
            packets.push(&packet);
        }
    }

    pub fn loudness(&self) -> &Arc<Loudness> {
        &self.line.loudness
    }
}

impl Drop for Voice {
    fn drop(&mut self) {
        self.io.voices.borrow_mut().retain(|(id, _)| *id != self.id);
        self.io.say(Happened::Wanted);
    }
}

struct Served<'a>(&'a Held);

impl Devices for Served<'_> {
    type Lease = Option<oneshot::Sender<()>>;

    fn choice(&self) -> Choice {
        self.0.choice.borrow().clone()
    }

    fn captures(&self) -> bool {
        !self.0.captures.borrow().is_empty()
    }

    fn plays(&self) -> bool {
        !self.0.voices.borrow().is_empty()
    }

    fn microphone(&self, device: Option<String>, opening: Opening) -> Self::Lease {
        let (lease, let_go) = oneshot::channel();
        spawn_local(capture(Rc::downgrade(self.0), device, opening, let_go));
        Some(lease)
    }

    fn speaker(&self, device: Option<String>, Opening { number, sounded }: Opening) -> Self::Lease {
        *self.0.plays_on.borrow_mut() = device.clone().map(|device| (number, device));
        let (tell, routed) = (self.0.tell.clone(), self.0.context.route(device));
        spawn_local(async move {
            let status = match JsFuture::from(routed).await {
                Ok(_) => Status::Live,
                Err(error) => refused(&error),
            };
            sounded.store(status == Status::Live, Ordering::Relaxed);
            let _ = tell.unbounded_send(Happened::Speaker(number, status));
        });
        None
    }

    fn lists_speaker(&self, id: &str) -> bool {
        self.0.listed.borrow().iter().any(|listed| listed == id)
    }

    fn tell_microphone(&self, status: Status, name: Phrase) {
        *self.0.microphone.borrow_mut() = (status.clone(), name.clone());
        for heard in told(&self.0.captures) {
            heard(Captured::Status(status.clone(), name.clone()));
        }
    }

    fn tell_speaker(&self, speaker: Speaker) {
        if self.0.speaker.replace(speaker.clone()) == speaker {
            return;
        }
        for heard in told(&self.0.voices) {
            heard(Played::Speaker(speaker.clone()));
        }
    }
}

async fn capture(
    io: Weak<Io>,
    device: Option<String>,
    Opening { number, sounded }: Opening,
    let_go: oneshot::Receiver<()>,
) {
    let say = {
        let io = io.clone();
        move |status, name| {
            if let Some(io) = io.upgrade() {
                io.say(Happened::Microphone(number, status, name));
            }
        }
    };
    let (gone, heard) = (say.clone(), io.clone());
    let opened = MicStream::open(
        device,
        move |frame| {
            if let Some(io) = heard.upgrade() {
                io.heard(frame);
            }
        },
        move || gone(Status::Gone(Phrase::default()), Phrase::default()),
    );
    let (stream, name) = match opened.await {
        Ok(opened) => opened,
        Err(status) => return say(status, Phrase::default()),
    };
    sounded.store(true, Ordering::Relaxed);
    if let Some(io) = io.upgrade() {
        *io.track.borrow_mut() = Some((number, stream.track()));
    }
    say(Status::Live, Phrase::as_is(name));
    let _ = let_go.await;
    if let Some(io) = io.upgrade() {
        io.track.borrow_mut().take_if(|(held, _)| *held == number);
    }
    drop(stream);
}
