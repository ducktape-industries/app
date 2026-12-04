//! The browser's backend: microphones, cameras and speakers through the page (`web/media.js`),
//! each piece's device driven by what the page hands it (a 20 ms frame, a camera's frame) and
//! filling the feeds the native backend fills; with `call`, the page's codecs (`web/call.rs`).

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use js_sys::{Array, Float32Array, Promise, Uint8Array};
use wasm_bindgen::JsCast as _;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::{JsFuture, spawn_local};

pub use crate::feed::*;

#[cfg(feature = "call")]
pub mod call;

const RATE: u32 = 48_000;

#[wasm_bindgen(module = "/src/web/media.js")]
extern "C" {
    fn devices() -> Promise;
    fn speaker(id: Option<String>) -> Promise;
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
    #[wasm_bindgen(method)]
    fn monitor(this: &Mic, on: bool);
    #[wasm_bindgen(method)]
    fn close(this: &Mic);

    type Sounding;
    #[wasm_bindgen(constructor, catch)]
    fn new(samples: &Float32Array, rate: u32) -> Result<Sounding, JsValue>;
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
        why => Status::Failed(why.to_owned()),
    }
}

fn said(error: &JsValue) -> String {
    refusal(error)
}

fn set(status: &std::sync::Mutex<(Status, String)>, to: Status) {
    status.lock().expect("feed status").0 = to;
}

pub fn level(mean_square: f32) -> f32 {
    let decibels = 10. * mean_square.max(1e-12).log10();
    ((decibels + 60.) / 60.).clamp(0., 1.)
}

fn heard_level(frame: &[f32]) -> f32 {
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

fn named(found: Vec<(String, String)>, called: &str) -> Vec<Device> {
    let default = found
        .iter()
        .position(|(id, _)| id == "default")
        .unwrap_or(0);
    found
        .into_iter()
        .enumerate()
        .map(|(at, (id, name))| Device {
            name: match name.is_empty() {
                true => format!("{called} {}", at + 1),
                false => name,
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
    Ok(named(of_kind(&listed, "videoinput"), "Camera")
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
        audio("audioinput", "Microphone"),
        audio("audiooutput", "Speaker"),
    ))
}

async fn sound(output: Option<String>, samples: &[f32], rate: u32) -> Result<Sounding, String> {
    JsFuture::from(speaker(output))
        .await
        .map_err(|error| said(&error))?;
    Sounding::new(&Float32Array::from(samples), rate).map_err(|error| said(&error))
}

pub fn select_output(output: Option<String>) {
    spawn_local(async move {
        let _ = JsFuture::from(speaker(output)).await;
    });
}

pub async fn play_sound(
    output: Option<String>,
    samples: Vec<f32>,
    rate: u32,
) -> Result<(), String> {
    let sounding = sound(output, &samples, rate).await?;
    JsFuture::from(sounding.done())
        .await
        .map(|_| ())
        .map_err(|error| said(&error))
}

pub async fn play_chime(output: Option<String>) -> Result<(), String> {
    play_sound(output, chime(RATE), RATE).await
}

pub fn allow(kind: crate::Kind) -> &'static str {
    match kind {
        crate::Kind::Camera => "Allow the camera for this site in the browser's site settings.",
        crate::Kind::Microphone => {
            "Allow the microphone for this site in the browser's site settings."
        }
        crate::Kind::Screen => {
            "Pick a screen, window or tab when the browser asks, then try again."
        }
    }
}

pub fn settings_page(_: crate::Kind) -> Option<&'static str> {
    None
}

pub struct MicStream {
    mic: Mic,
    _frame: Closure<dyn FnMut(Float32Array)>,
    _ended: Closure<dyn FnMut()>,
}

impl MicStream {
    pub async fn open(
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

    fn monitor(&self, on: bool) {
        self.mic.monitor(on);
    }
}

impl Drop for MicStream {
    fn drop(&mut self) {
        self.mic.close();
    }
}

fn let_go<T: 'static>(held: T) {
    spawn_local(async move { drop(held) });
}

#[derive(Default)]
struct Meter {
    stream: Option<MicStream>,
    monitoring: bool,
    output: Option<Option<String>>,
    recording: Option<(Vec<f32>, usize)>,
    playing: Option<Sounding>,
    round: u64,
}

pub(crate) fn lease_microphone(
    device: Option<String>,
    feed: Arc<MicFeed>,
) -> Arc<crate::feed::Lease> {
    let lease = feed.stopping();
    start_microphone(device, feed);
    lease
}

pub(crate) fn start_microphone(device: Option<String>, feed: Arc<MicFeed>) {
    let meter = Rc::new(RefCell::new(Meter::default()));
    spawn_local(async move {
        let (heard, fed, gone) = (meter.clone(), feed.clone(), feed.clone());
        let opened = MicStream::open(
            device,
            move |frame| hear(&heard, &fed, frame),
            move || set(&gone.status, Status::Gone(String::new())),
        )
        .await;
        match opened {
            Ok((stream, name)) => {
                *feed.status.lock().expect("feed status") = (Status::Live, name);
                match feed.stop.load(Ordering::Relaxed) {
                    true => drop(stream),
                    false => meter.borrow_mut().stream = Some(stream),
                }
            }
            Err(status) => set(&feed.status, status),
        }
    });
}

fn playback(feed: &MicFeed, to: Playback) {
    *feed.playback.lock().expect("feed playback") = to;
}

fn hear(meter: &Rc<RefCell<Meter>>, feed: &Arc<MicFeed>, frame: &[f32]) {
    let mut held = meter.borrow_mut();
    if feed.stop.load(Ordering::Relaxed) {
        if let Some(stream) = held.stream.take() {
            let_go(stream);
        }
        if let Some(playing) = held.playing.take() {
            playing.stop();
        }
        return;
    }
    feed.level
        .store(heard_level(frame).to_bits(), Ordering::Relaxed);
    let output = feed.output.lock().expect("feed output").clone();
    if held.output.as_ref() != Some(&output) {
        held.output = Some(output.clone());
        spawn_local(async move {
            let _ = JsFuture::from(speaker(output)).await;
        });
    }
    let monitor = feed.monitoring();
    if monitor != held.monitoring {
        held.monitoring = monitor;
        if let Some(stream) = &held.stream {
            stream.monitor(monitor);
        }
    }
    match feed.ask.lock().expect("feed ask").take() {
        Some(Ask::Record(seconds)) => {
            if let Some(playing) = held.playing.take() {
                playing.stop();
            }
            let wanted = recorded(RATE, seconds);
            held.recording = Some((Vec::with_capacity(wanted), wanted));
            playback(feed, Playback::Recording);
        }
        Some(Ask::Stop) => {
            held.recording = None;
            if let Some(playing) = held.playing.take() {
                playing.stop();
            }
            playback(feed, Playback::Idle);
        }
        None => {}
    }
    let Some((samples, wanted)) = held.recording.as_mut() else {
        return;
    };
    samples.extend_from_slice(frame);
    if samples.len() < *wanted {
        return;
    }
    let mut samples = std::mem::take(samples);
    samples.truncate(*wanted);
    held.recording = None;
    let Ok(sounding) = Sounding::new(&Float32Array::from(&samples[..]), RATE) else {
        playback(feed, Playback::Idle);
        return;
    };
    held.round += 1;
    let (round, done) = (held.round, sounding.done());
    held.playing = Some(sounding);
    playback(feed, Playback::Playing);
    let (meter, feed) = (meter.clone(), feed.clone());
    spawn_local(async move {
        let _ = JsFuture::from(done).await;
        let mut held = meter.borrow_mut();
        if held.round == round && held.playing.take().is_some() {
            playback(&feed, Playback::Idle);
        }
    });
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

thread_local! {
    static CAMERAS: RefCell<HashMap<usize, Cam>> = RefCell::new(HashMap::new());
}

fn key(feed: &Arc<CameraFeed>) -> usize {
    Arc::as_ptr(feed) as usize
}

#[cfg(feature = "call")]
fn camera_of(feed: &Arc<CameraFeed>) -> Option<Cam> {
    CAMERAS.with_borrow(|cameras| cameras.get(&key(feed)).cloned())
}

pub(crate) fn lease_camera(
    device: Option<String>,
    feed: Arc<CameraFeed>,
) -> Arc<crate::feed::Lease> {
    let lease = feed.stopping();
    start_camera(device, feed);
    lease
}

pub(crate) fn start_camera(device: Option<String>, feed: Arc<CameraFeed>) {
    start_cam(feed, move |frame, ended, _| {
        Cam::open_camera(device, frame, ended)
    });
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
    let slot: Rc<RefCell<Option<CamStream>>> = Rc::new(RefCell::new(None));
    spawn_local(async move {
        let (shown, fed, gone) = (slot.clone(), feed.clone(), feed.clone());
        let frame = Closure::new(move || show(&shown, &fed));
        let ended = Closure::new(move || gone.set_status(Status::Gone(String::new())));
        let heard = feed.clone();
        let sound = Closure::new(move |samples: Float32Array| heard.sound.push(&samples.to_vec()));
        let opened = match JsFuture::from(open(&frame, &ended, &sound)).await {
            Ok(opened) => opened,
            Err(error) => return feed.set_status(refused(&error)),
        };
        let cam: Cam = opened.unchecked_into();
        feed.set_device(cam.label());
        feed.set_status(Status::Live);
        CAMERAS.with_borrow_mut(|cameras| cameras.insert(key(&feed), cam.clone()));
        let stream = CamStream {
            cam,
            _frame: frame,
            _ended: ended,
            _sound: sound,
        };
        match feed.stop.load(Ordering::Relaxed) {
            true => stopped(&feed, stream),
            false => *slot.borrow_mut() = Some(stream),
        }
    });
}

fn stopped(feed: &Arc<CameraFeed>, stream: CamStream) {
    CAMERAS.with_borrow_mut(|cameras| cameras.remove(&key(feed)));
    let_go(stream);
}

fn show(slot: &Rc<RefCell<Option<CamStream>>>, feed: &Arc<CameraFeed>) {
    if feed.stop.load(Ordering::Relaxed) {
        if let Some(stream) = slot.borrow_mut().take() {
            stopped(feed, stream);
        }
        return;
    }
    let tapped = feed.tapped.load(Ordering::Relaxed);
    if !feed.wanted.load(Ordering::Relaxed) && !tapped {
        return;
    }
    let held = slot.borrow();
    let Some(stream) = held.as_ref() else {
        return;
    };
    let rgba = stream.cam.read().to_vec();
    if rgba.is_empty() {
        return;
    }
    let mirror = feed.mirror.load(Ordering::Relaxed);
    let shown = picture(rgba, stream.cam.width(), stream.cam.height(), mirror);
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
