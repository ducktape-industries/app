//! The browser's backend: microphones, cameras and speakers through the page (`web/media.js`),
//! each piece's device a task of the page that fills the feeds the native backend fills and ends
//! with its lease; with `call`, the page's codecs (`web/call.rs`) and voice I/O (`web/voice.rs`).

use ducktape_locale::{Both, Phrase, Words};
use std::cell::RefCell;
#[cfg(feature = "call")]
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use futures_lite::StreamExt as _;
use js_sys::{Array, Float32Array, Promise, Uint8Array};
use wasm_bindgen::JsCast as _;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::{JsFuture, spawn_local};

pub use crate::feed::*;

#[cfg(feature = "call")]
pub mod call;
#[cfg(feature = "call")]
pub mod voice;

const RATE: u32 = 48_000;

#[wasm_bindgen(module = "/src/web/media.js")]
extern "C" {
    fn devices() -> Promise;
    fn refusal(error: &JsValue) -> String;

    type Mic;
    #[wasm_bindgen(static_method_of = Mic)]
    fn open(
        device: Option<String>,
        frame: &Closure<dyn FnMut(Float32Array)>,
        ended: &Closure<dyn FnMut()>,
    ) -> Promise;
    #[wasm_bindgen(method, getter)]
    fn label(this: &Mic) -> String;
    #[cfg(feature = "call")]
    #[wasm_bindgen(method, getter)]
    fn track(this: &Mic) -> JsValue;
    #[wasm_bindgen(method)]
    fn close(this: &Mic);

    type Sounding;
    #[wasm_bindgen(static_method_of = Sounding)]
    fn play(samples: &Float32Array, rate: u32, output: Option<String>) -> Promise;
    #[wasm_bindgen(static_method_of = Sounding)]
    fn monitor(mic: &Mic, output: Option<String>) -> Promise;
    #[wasm_bindgen(method)]
    fn done(this: &Sounding) -> Promise;
    #[wasm_bindgen(method)]
    fn stop(this: &Sounding);

    #[derive(Clone)]
    type Cam;
    #[wasm_bindgen(static_method_of = Cam, js_name = open)]
    fn open_camera(
        device: Option<String>,
        frame: &Closure<dyn FnMut()>,
        ended: &Closure<dyn FnMut()>,
    ) -> Promise;
    #[wasm_bindgen(static_method_of = Cam, js_name = openScreen)]
    fn open_screen(
        frame: &Closure<dyn FnMut()>,
        ended: &Closure<dyn FnMut()>,
        with_sound: bool,
        sound: &Closure<dyn FnMut(Float32Array)>,
    ) -> Promise;
    #[wasm_bindgen(method, getter)]
    fn label(this: &Cam) -> String;
    #[wasm_bindgen(method)]
    fn width(this: &Cam) -> u32;
    #[wasm_bindgen(method)]
    fn height(this: &Cam) -> u32;
    #[wasm_bindgen(method)]
    fn read(this: &Cam) -> Uint8Array;
    #[wasm_bindgen(method)]
    fn close(this: &Cam);
}

fn refused(error: &JsValue) -> Status {
    match refusal(error).as_str() {
        "denied" => Status::Denied,
        "busy" => Status::Busy,
        "none" => Status::NoDevice,
        "gone" => Status::Gone(Phrase::default()),
        why => Status::Failed(Phrase::as_is(why.to_owned())),
    }
}

fn said(error: &JsValue) -> String {
    refusal(error)
}

pub(crate) fn level(mean_square: f32) -> f32 {
    let decibels = 10. * mean_square.max(1e-12).log10();
    ((decibels + 60.) / 60.).clamp(0., 1.)
}

pub(crate) fn heard_level(frame: &[f32]) -> f32 {
    let sum: f32 = frame.iter().map(|sample| sample * sample).sum();
    level(sum / frame.len().max(1) as f32)
}

pub(crate) fn picture(rgba: Vec<u8>, width: u32, height: u32, mirror: bool) -> Picture {
    let mut bgra = rgba;
    for pixel in bgra.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
    if mirror {
        let row = width as usize * 4;
        for line in bgra.chunks_mut(row.max(4)) {
            let pixels = line.len() / 4;
            for x in 0..pixels / 2 {
                let (a, b) = (x * 4, (pixels - 1 - x) * 4);
                for byte in 0..4 {
                    line.swap(a + byte, b + byte);
                }
            }
        }
    }
    Picture {
        width,
        height,
        bgra,
    }
}

async fn listed() -> Result<Vec<(String, String, String)>, String> {
    let listed = JsFuture::from(devices())
        .await
        .map_err(|error| said(&error))?;
    Ok(Array::from(&listed)
        .iter()
        .map(|entry| {
            let entry = Array::from(&entry);
            let text = |at| entry.get(at).as_string().unwrap_or_default();
            (text(0), text(1), text(2))
        })
        .collect())
}

fn named(found: Vec<(String, String)>, called: Both<&'static str>) -> Vec<Device> {
    let default = found
        .iter()
        .position(|(id, _)| id == "default")
        .unwrap_or(0);
    found
        .into_iter()
        .enumerate()
        .map(|(at, (id, name))| Device {
            name: match name.is_empty() {
                true => Phrase::each(|t| Words::as_is(format!("{} {}", called.of(t), at + 1))),
                false => Phrase::as_is(name),
            },
            id,
            default: at == default,
        })
        .collect()
}

fn of_kind(listed: &[(String, String, String)], kind: &str) -> Vec<(String, String)> {
    listed
        .iter()
        .filter(|(of, id, _)| of == kind && !id.is_empty())
        .map(|(_, id, name)| (id.clone(), name.clone()))
        .collect()
}

pub async fn cameras() -> Result<Vec<CameraDevice>, String> {
    let listed = listed().await?;
    Ok(named(
        of_kind(&listed, "videoinput"),
        Both::new("Camera", "카메라"),
    )
    .into_iter()
    .map(|device| CameraDevice {
        handle: device.id.clone(),
        device,
        facing: Facing::External,
    })
    .collect())
}

pub async fn audio_devices() -> Result<(Vec<AudioDevice>, Vec<AudioDevice>), String> {
    let listed = listed().await?;
    let audio = |kind, called| {
        named(of_kind(&listed, kind), called)
            .into_iter()
            .map(|device| AudioDevice {
                device,
                kind: AudioKind::Other,
            })
            .collect()
    };
    Ok((
        audio("audioinput", Both::new("Microphone", "마이크")),
        audio("audiooutput", Both::new("Speaker", "스피커")),
    ))
}

struct Sounds(Sounding);

fn unplayed(error: JsValue) -> Phrase {
    speaker_problem(&refused(&error))
}

impl Sounds {
    async fn begun(asked: Promise) -> Result<Self, Phrase> {
        let begun = JsFuture::from(asked).await;
        begun
            .map(|sounding| Self(sounding.unchecked_into()))
            .map_err(unplayed)
    }

    fn ended(&self) -> impl Future<Output = Result<(), Phrase>> + 'static {
        let done = JsFuture::from(self.0.done());
        async move { done.await.map(drop).map_err(unplayed) }
    }
}

impl Drop for Sounds {
    fn drop(&mut self) {
        self.0.stop();
    }
}

pub async fn play_sound(
    output: Option<String>,
    samples: Vec<f32>,
    rate: u32,
) -> Result<(), String> {
    let samples = Float32Array::from(&samples[..]);
    let sounds = Sounds::begun(Sounding::play(&samples, rate, output))
        .await
        .map_err(in_english)?;
    sounds.ended().await.map_err(in_english)
}

pub async fn play_chime(output: Option<String>) -> Result<(), String> {
    play_sound(output, chime(RATE), RATE).await
}

pub fn allow(kind: crate::Kind) -> Both<&'static str> {
    match kind {
        crate::Kind::Camera => Both::new(
            "Allow the camera for this site in the browser's site settings.",
            "브라우저의 사이트 설정에서 이 사이트의 카메라를 허용하세요.",
        ),
        crate::Kind::Microphone => Both::new(
            "Allow the microphone for this site in the browser's site settings.",
            "브라우저의 사이트 설정에서 이 사이트의 마이크를 허용하세요.",
        ),
        crate::Kind::Screen => Both::new(
            "Pick a screen, window or tab when the browser asks, then try again.",
            "브라우저가 물으면 화면이나 창, 탭을 고른 뒤 다시 시도하세요.",
        ),
    }
}

pub fn settings_page(_: crate::Kind) -> Option<&'static str> {
    None
}

pub(crate) struct MicStream {
    mic: Mic,
    _frame: Closure<dyn FnMut(Float32Array)>,
    _ended: Closure<dyn FnMut()>,
}

impl MicStream {
    pub(crate) async fn open(
        device: Option<String>,
        mut frame: impl FnMut(&[f32]) + 'static,
        ended: impl FnMut() + 'static,
    ) -> Result<(MicStream, String), Status> {
        let frame = Closure::new(move |samples: Float32Array| frame(&samples.to_vec()));
        let ended = Closure::new(ended);
        let opened = JsFuture::from(Mic::open(device, &frame, &ended))
            .await
            .map_err(|error| refused(&error))?;
        let mic: Mic = opened.unchecked_into();
        let name = mic.label();
        let stream = MicStream {
            mic,
            _frame: frame,
            _ended: ended,
        };
        Ok((stream, name))
    }

    #[cfg(feature = "call")]
    fn track(&self) -> JsValue {
        self.mic.track()
    }
}

impl Drop for MicStream {
    fn drop(&mut self) {
        self.mic.close();
    }
}

pub(crate) fn lease_microphone(device: Option<String>, feed: Arc<MicFeed>) -> Arc<Lease> {
    let lease = feed.stopping();
    let mut asked = feed.listen_for_asks();
    spawn_local(async move {
        let recording: Rc<RefCell<Option<Recording>>> = Rc::default();
        let (fills, heard, gone) = (recording.clone(), feed.clone(), feed.clone());
        let opened = MicStream::open(
            device,
            move |frame| {
                let level = heard_level(frame);
                heard.set_level(level);
                let whole = match &mut *fills.borrow_mut() {
                    Some(Recording::Echo(echo)) => echo.fill(frame),
                    #[cfg(feature = "call")]
                    Some(Recording::Kept(take)) => {
                        take.hear(frame, level, &heard);
                        false
                    }
                    None => false,
                };
                if whole {
                    heard.wake_asked();
                }
            },
            move || gone.set_status(Status::Gone(Phrase::default()), Phrase::default()),
        );
        let stream = match opened.await {
            Ok((stream, name)) => {
                feed.set_status(Status::Live, Phrase::as_is(name));
                stream
            }
            Err(status) => return feed.set_status(status, Phrase::default()),
        };
        let mut meter = Meter {
            stream,
            recording,
            playing: None,
            monitor: None,
        };
        while !feed.stop.load(Ordering::Relaxed) {
            meter.follow(&feed).await;
            if asked.next().await.is_none() {
                break;
            }
        }
    });
    lease
}

enum Recording {
    Echo(Echo),
    #[cfg(feature = "call")]
    Kept(Take),
}

#[cfg(feature = "call")]
struct Take {
    coder: call::VoiceSender,
    ogg: Rc<RefCell<crate::ogg::Ogg>>,
    failure: Rc<RefCell<Option<String>>>,
    samples: u64,
    loudest: f32,
}

#[cfg(feature = "call")]
impl Take {
    fn new(feed: &Arc<MicFeed>) -> Result<Self, String> {
        let ogg = Rc::new(RefCell::new(crate::ogg::Ogg::new()));
        let failure: Rc<RefCell<Option<String>>> = Rc::default();
        let (laid, failed, meter) = (ogg.clone(), failure.clone(), feed.clone());
        let coder = call::VoiceSender::new(
            32_000,
            move |packet| laid.borrow_mut().push(&packet),
            move |why| {
                *failed.borrow_mut() = Some(why);
                meter.wake_asked();
            },
        )?;
        Ok(Self {
            coder,
            ogg,
            failure,
            samples: 0,
            loudest: 0.,
        })
    }

    fn hear(&mut self, frame: &[f32], level: f32, feed: &MicFeed) {
        const SLICE: u64 = RATE as u64 / 10;
        if !self.coder.encode(frame) {
            return;
        }
        let before = self.samples / SLICE;
        self.samples += frame.len() as u64;
        self.loudest = self.loudest.max(level);
        if self.samples / SLICE > before {
            feed.take_heard(std::mem::take(&mut self.loudest), self.ms());
        }
    }

    fn ms(&self) -> u64 {
        self.samples * 1000 / u64::from(RATE)
    }

    async fn finish(self) -> Result<Option<Taken>, String> {
        use crate::ogg::{CODER_DELAY, Ogg, PACKET};
        if let Some(why) = self.failure.borrow_mut().take() {
            return Err(why);
        }
        if self.samples == 0 {
            return Ok(None);
        }
        let short = (self.samples + CODER_DELAY).next_multiple_of(PACKET) - self.samples;
        self.coder.encode(&vec![0.; short as usize]);
        let flushed = self.coder.flushed().await;
        if let Some(why) = self.failure.borrow_mut().take() {
            return Err(why);
        }
        flushed?;
        let ogg = std::mem::replace(&mut *self.ogg.borrow_mut(), Ogg::new());
        Ok(Some(Taken {
            ms: self.ms(),
            bytes: ogg.finish(self.samples).into(),
        }))
    }
}

struct Echo {
    samples: Vec<f32>,
    wanted: usize,
}

impl Echo {
    fn fill(&mut self, frame: &[f32]) -> bool {
        let room = self.wanted.saturating_sub(self.samples.len());
        self.samples.extend(frame.iter().take(room));
        self.samples.len() >= self.wanted
    }
}

struct Plays {
    _sounds: Sounds,
    ended: Rc<RefCell<Option<Result<(), Phrase>>>>,
}

impl Plays {
    async fn begun(asked: Promise, feed: &Arc<MicFeed>) -> Result<Self, Phrase> {
        let sounds = Sounds::begun(asked).await?;
        let ended: Rc<RefCell<Option<_>>> = Rc::default();
        let (tell, feed, done) = (ended.clone(), feed.clone(), sounds.ended());
        spawn_local(async move {
            *tell.borrow_mut() = Some(done.await);
            feed.wake_asked();
        });
        Ok(Self {
            _sounds: sounds,
            ended,
        })
    }

    fn ended(&self) -> Option<Result<(), Phrase>> {
        self.ended.borrow_mut().take()
    }
}

struct Meter {
    stream: MicStream,
    recording: Rc<RefCell<Option<Recording>>>,
    playing: Option<Plays>,
    monitor: Option<(Option<String>, Plays)>,
}

impl Meter {
    async fn follow(&mut self, feed: &Arc<MicFeed>) {
        let asked = feed.take_ask();
        #[cfg(feature = "call")]
        {
            let gone = !matches!(feed.status().0, Status::Starting | Status::Live);
            let broke = match &*self.recording.borrow() {
                Some(Recording::Kept(take)) => take.failure.borrow().is_some(),
                _ => false,
            };
            let ends = gone || broke || asked == Some(Ask::Keep);
            if ends {
                self.keep(feed).await;
            }
        }
        match asked {
            #[cfg(feature = "call")]
            Some(Ask::Take) => {
                self.playing = None;
                match Take::new(feed) {
                    Ok(take) => {
                        feed.take_began();
                        *self.recording.borrow_mut() = Some(Recording::Kept(take));
                    }
                    Err(why) => feed.set_status(not_recorded(&why), Phrase::default()),
                }
            }
            #[cfg(not(feature = "call"))]
            Some(Ask::Take) => {
                feed.set_status(records_nothing(), Phrase::default());
            }
            Some(Ask::Record(seconds)) => {
                self.playing = None;
                *self.recording.borrow_mut() = Some(Recording::Echo(Echo {
                    samples: Vec::new(),
                    wanted: recorded(RATE, seconds),
                }));
                feed.set_playback(Playback::Recording);
            }
            Some(Ask::Keep | Ask::Stop) => {
                self.playing = None;
                *self.recording.borrow_mut() = None;
                feed.set_playback(Playback::Idle);
            }
            None => {}
        }
        let whole = |held: &mut Recording| match held {
            Recording::Echo(echo) => echo.samples.len() >= echo.wanted,
            #[cfg(feature = "call")]
            Recording::Kept(_) => false,
        };
        let recorded = self.recording.borrow_mut().take_if(whole);
        if let Some(Recording::Echo(Echo { samples, .. })) = recorded {
            let samples = Float32Array::from(&samples[..]);
            let asked = Sounding::play(&samples, RATE, feed.output());
            match Plays::begun(asked, feed).await {
                Ok(playing) => {
                    self.playing = Some(playing);
                    feed.set_playback(Playback::Playing);
                }
                Err(why) => feed.set_playback(Playback::Failed(why)),
            }
        }
        if let Some(ended) = self.playing.as_ref().and_then(Plays::ended) {
            self.playing = None;
            feed.set_playback(ended.map_or_else(Playback::Failed, |()| Playback::Idle));
        }
        self.follow_monitor(feed).await;
    }

    #[cfg(feature = "call")]
    async fn keep(&mut self, feed: &Arc<MicFeed>) {
        let kept = |held: &mut Recording| matches!(held, Recording::Kept(_));
        let taken = self.recording.borrow_mut().take_if(kept);
        let Some(Recording::Kept(take)) = taken else {
            return;
        };
        match take.finish().await {
            Ok(taken) => feed.take_ended(taken),
            Err(why) => {
                feed.set_status(not_recorded(&why), Phrase::default());
                feed.take_ended(None);
            }
        }
    }

    async fn follow_monitor(&mut self, feed: &Arc<MicFeed>) {
        let ended = self.monitor.as_ref().and_then(|(_, plays)| plays.ended());
        if let Some(Err(why)) = ended {
            feed.monitor_failed(why);
        }
        let wanted = feed.monitoring().then(|| feed.output());
        if self.monitor.as_ref().map(|(output, _)| output) == wanted.as_ref() {
            return;
        }
        self.monitor = None;
        let Some(output) = wanted else { return };
        feed.monitor_began();
        let asked = Sounding::monitor(&self.stream.mic, output.clone());
        match Plays::begun(asked, feed).await {
            Ok(plays) => self.monitor = Some((output, plays)),
            Err(why) => feed.monitor_failed(why),
        }
    }
}

struct CamStream {
    cam: Cam,
    _frame: Closure<dyn FnMut()>,
    _ended: Closure<dyn FnMut()>,
    _sound: Closure<dyn FnMut(Float32Array)>,
}

impl Drop for CamStream {
    fn drop(&mut self) {
        self.cam.close();
    }
}

#[cfg(feature = "call")]
thread_local! {
    static CAMERAS: RefCell<HashMap<usize, Cam>> = RefCell::new(HashMap::new());
}

#[cfg(feature = "call")]
fn key(feed: &Arc<CameraFeed>) -> usize {
    Arc::as_ptr(feed) as usize
}

#[cfg(feature = "call")]
fn camera_of(feed: &Arc<CameraFeed>) -> Option<Cam> {
    CAMERAS.with_borrow(|cameras| cameras.get(&key(feed)).cloned())
}

pub(crate) fn lease_camera(device: Option<String>, feed: Arc<CameraFeed>) -> Arc<Lease> {
    let lease = feed.stopping();
    start_cam(feed, move |frame, ended, _| {
        Cam::open_camera(device, frame, ended)
    });
    lease
}

pub(crate) fn start_screen(feed: Arc<CameraFeed>) {
    let with_sound = feed.sound.wanted.load(Ordering::Relaxed);
    start_cam(feed, move |frame, ended, sound| {
        Cam::open_screen(frame, ended, with_sound, sound)
    });
}

fn start_cam(
    feed: Arc<CameraFeed>,
    open: impl FnOnce(
        &Closure<dyn FnMut()>,
        &Closure<dyn FnMut()>,
        &Closure<dyn FnMut(Float32Array)>,
    ) -> Promise
    + 'static,
) {
    let (tell, let_go) = futures_channel::oneshot::channel();
    feed.once_stopped(move || {
        let _ = tell.send(());
    });
    spawn_local(async move {
        let shown: Rc<RefCell<Option<Cam>>> = Rc::default();
        let (drawn, fed, gone) = (shown.clone(), feed.clone(), feed.clone());
        let frame = Closure::new(move || {
            if let Some(cam) = &*drawn.borrow() {
                show(cam, &fed);
            }
        });
        let ended = Closure::new(move || gone.set_status(Status::Gone(Phrase::default())));
        let heard = feed.clone();
        let sound = Closure::new(move |samples: Float32Array| heard.sound.push(&samples.to_vec()));
        let opened = match JsFuture::from(open(&frame, &ended, &sound)).await {
            Ok(opened) => opened,
            Err(error) => return feed.set_status(refused(&error)),
        };
        let cam: Cam = opened.unchecked_into();
        let stream = CamStream {
            cam: cam.clone(),
            _frame: frame,
            _ended: ended,
            _sound: sound,
        };
        #[cfg(feature = "call")]
        CAMERAS.with_borrow_mut(|cameras| cameras.insert(key(&feed), cam.clone()));
        feed.set_device(Phrase::as_is(cam.label()));
        feed.set_status(Status::Live);
        *shown.borrow_mut() = Some(cam);
        let _ = let_go.await;
        #[cfg(feature = "call")]
        CAMERAS.with_borrow_mut(|cameras| cameras.remove(&key(&feed)));
        drop(stream);
    });
}

fn show(cam: &Cam, feed: &CameraFeed) {
    let tapped = feed.tapped.load(Ordering::Relaxed);
    let wanted = feed.wanted.load(Ordering::Relaxed) || tapped;
    if !wanted {
        return;
    }
    let rgba = cam.read().to_vec();
    if rgba.is_empty() {
        return;
    }
    let mirror = feed.mirror.load(Ordering::Relaxed);
    let shown = picture(rgba, cam.width(), cam.height(), mirror);
    if tapped {
        feed.leave_tap(shown.clone());
    }
    feed.show(shown);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_turns_rgba_to_bgra_and_mirrors_each_row() {
        let rgba = vec![1, 2, 3, 4, 5, 6, 7, 8];
        assert_eq!(
            picture(rgba.clone(), 2, 1, false).bgra,
            [3, 2, 1, 4, 7, 6, 5, 8]
        );
        assert_eq!(picture(rgba, 2, 1, true).bgra, [7, 6, 5, 8, 3, 2, 1, 4]);
    }

    #[test]
    fn the_level_is_minus_sixty_to_zero_decibels() {
        assert_eq!(level(0.), 0.);
        assert_eq!(level(1.), 1.);
        assert!((level(1e-3) - 0.5).abs() < 1e-6);
    }
}
