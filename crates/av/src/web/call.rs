//! A call's codecs in a browser: the page's WebCodecs (`media.js`) on the native codecs' wire,
//! Opus voice in 20 ms packets and H.264 pictures in Annex B, each side owning its closures.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use js_sys::{Float32Array, Uint8Array};
use wasm_bindgen::prelude::*;

use super::{Cam, CameraFeed, camera_of, picture};

#[wasm_bindgen(module = "/src/web/media.js")]
extern "C" {
    type VoiceSend;
    #[wasm_bindgen(constructor, catch)]
    fn new(
        bitrate: u32,
        packet: &Closure<dyn FnMut(Uint8Array)>,
        failed: &Closure<dyn FnMut(String)>,
    ) -> Result<VoiceSend, JsValue>;
    #[wasm_bindgen(method)]
    fn encode(this: &VoiceSend, frame: &Float32Array) -> bool;
    #[wasm_bindgen(method)]
    fn flush(this: &VoiceSend) -> js_sys::Promise;
    #[wasm_bindgen(method)]
    fn close(this: &VoiceSend);

    type VoiceRecv;
    #[wasm_bindgen(constructor, catch)]
    fn new(
        heard: &super::voice::Heard,
        depth: u32,
        most: u32,
        failed: &Closure<dyn FnMut(String)>,
    ) -> Result<VoiceRecv, JsValue>;
    #[wasm_bindgen(method)]
    fn push(this: &VoiceRecv, packet: &Uint8Array);
    #[wasm_bindgen(method)]
    fn close(this: &VoiceRecv);

    type VideoSend;
    #[wasm_bindgen(constructor, catch)]
    fn new(
        cam: &Cam,
        chunk: &Closure<dyn FnMut(Uint8Array, bool, u32)>,
        failed: &Closure<dyn FnMut(String)>,
    ) -> Result<VideoSend, JsValue>;
    #[wasm_bindgen(method)]
    fn at(this: &VideoSend, width: u32, height: u32, bitrate: u32, fps: u32, group: u32) -> bool;
    #[wasm_bindgen(method)]
    fn send(this: &VideoSend, on: bool);
    #[wasm_bindgen(method)]
    fn key(this: &VideoSend, at_once: bool);
    #[wasm_bindgen(method)]
    fn newest(this: &VideoSend) -> bool;
    #[wasm_bindgen(method)]
    fn close(this: &VideoSend);

    type VideoRecv;
    #[wasm_bindgen(constructor, catch)]
    fn new(
        picture: &Closure<dyn FnMut()>,
        broke: &Closure<dyn FnMut()>,
        failed: &Closure<dyn FnMut(String)>,
    ) -> Result<VideoRecv, JsValue>;
    #[wasm_bindgen(method)]
    fn push(this: &VideoRecv, data: &Uint8Array, key: bool, ms: u32);
    #[wasm_bindgen(method)]
    fn start(this: &VideoRecv);
    #[wasm_bindgen(method)]
    fn read(this: &VideoRecv) -> Uint8Array;
    #[wasm_bindgen(method)]
    fn width(this: &VideoRecv) -> u32;
    #[wasm_bindgen(method)]
    fn height(this: &VideoRecv) -> u32;
    #[wasm_bindgen(method)]
    fn close(this: &VideoRecv);
}

fn said(error: JsValue) -> String {
    super::said(&error)
}

pub struct VoiceSender {
    send: VoiceSend,
    _packet: Closure<dyn FnMut(Uint8Array)>,
    _failed: Closure<dyn FnMut(String)>,
}

impl VoiceSender {
    /// `packet` is handed each 20 ms, `failed` why no more will come.
    pub fn new(
        bitrate: u32,
        mut packet: impl FnMut(Vec<u8>) + 'static,
        failed: impl FnMut(String) + 'static,
    ) -> Result<Self, String> {
        let packet = Closure::new(move |data: Uint8Array| packet(data.to_vec()));
        let failed = Closure::new(failed);
        let send = VoiceSend::new(bitrate, &packet, &failed).map_err(said)?;
        Ok(Self {
            send,
            _packet: packet,
            _failed: failed,
        })
    }

    pub fn encode(&self, frame: &[f32]) -> bool {
        self.send.encode(&Float32Array::from(frame))
    }

    pub(crate) async fn flushed(&self) -> Result<(), String> {
        let flushed = wasm_bindgen_futures::JsFuture::from(self.send.flush());
        flushed.await.map(drop).map_err(said)
    }
}

impl Drop for VoiceSender {
    fn drop(&mut self) {
        self.send.close();
    }
}

pub(crate) struct VoiceReceiver {
    recv: VoiceRecv,
    _failed: Closure<dyn FnMut(String)>,
}

impl VoiceReceiver {
    pub(crate) fn new(
        heard: &super::voice::Heard,
        failed: impl FnMut(String) + 'static,
    ) -> Result<Self, String> {
        let (depth, most) = (crate::jitter::DEPTH, crate::jitter::MAX_DEPTH);
        let failed = Closure::new(failed);
        let recv = VoiceRecv::new(heard, depth as u32, most as u32, &failed).map_err(said)?;
        Ok(Self {
            recv,
            _failed: failed,
        })
    }

    pub(crate) fn push(&self, packet: &[u8]) {
        self.recv.push(&Uint8Array::from(packet));
    }
}

impl Drop for VoiceReceiver {
    fn drop(&mut self) {
        self.recv.close();
    }
}

pub struct VideoSender {
    send: VideoSend,
    _chunk: Closure<dyn FnMut(Uint8Array, bool, u32)>,
    _failed: Closure<dyn FnMut(String)>,
}

impl VideoSender {
    /// The encoder of `feed`'s camera, `None` while it is not open: `chunk` is handed each
    /// encoded picture, `failed` why no more will come.
    pub fn of(
        feed: &Arc<CameraFeed>,
        mut chunk: impl FnMut(Vec<u8>, bool, u32) + 'static,
        failed: impl FnMut(String) + 'static,
    ) -> Result<Option<Self>, String> {
        let Some(cam) = camera_of(feed) else {
            return Ok(None);
        };
        let chunk =
            Closure::new(move |data: Uint8Array, key: bool, ms: u32| chunk(data.to_vec(), key, ms));
        let failed = Closure::new(failed);
        let send = VideoSend::new(&cam, &chunk, &failed).map_err(said)?;
        Ok(Some(Self {
            send,
            _chunk: chunk,
            _failed: failed,
        }))
    }

    /// `group`: how many pictures follow one another before a key frame comes unasked.
    pub fn at(&self, width: u32, height: u32, bitrate: u32, fps: u32, group: u32) -> bool {
        self.send.at(width, height, bitrate, fps, group)
    }

    pub fn sending(&self, on: bool) {
        self.send.send(on);
    }

    /// The next picture is a key frame; `at_once`, the one before the camera now is sent as it.
    pub fn keyframe(&self, at_once: bool) {
        self.send.key(at_once);
    }

    /// Whether the newest picture the camera gave was handed to the encoder.
    pub fn newest_sent(&self) -> bool {
        self.send.newest()
    }
}

impl Drop for VideoSender {
    fn drop(&mut self) {
        self.send.close();
    }
}

/// What a [`VideoReceiver`]'s decoder tells of the pictures pushed.
pub enum Decoded {
    /// A picture came out of it.
    Shown,
    /// It failed on what it was handed and begins again at the next key frame.
    Broke,
    /// It never gave a picture and gives none here: why.
    Failed(String),
}

pub struct VideoReceiver {
    recv: Rc<RefCell<Option<VideoRecv>>>,
    _picture: Closure<dyn FnMut()>,
    _broke: Closure<dyn FnMut()>,
    _failed: Closure<dyn FnMut(String)>,
}

impl VideoReceiver {
    /// Its pictures go to `feed`, and `told` hears what became of the ones pushed.
    pub fn new(
        feed: Arc<CameraFeed>,
        told: impl Fn(Decoded) + Clone + 'static,
    ) -> Result<Self, String> {
        let recv: Rc<RefCell<Option<VideoRecv>>> = Rc::new(RefCell::new(None));
        let shown = recv.clone();
        let came = told.clone();
        let picture = Closure::new(move || {
            came(Decoded::Shown);
            let held = shown.borrow();
            let Some(recv) = held.as_ref() else {
                return;
            };
            let rgba = recv.read().to_vec();
            if rgba.is_empty() || !feed.wanted.load(Ordering::Relaxed) {
                return;
            }
            let shown = picture(rgba, recv.width(), recv.height(), false);
            feed.show(shown);
            feed.set_status(super::Status::Live);
        });
        let failing = told.clone();
        let broke = Closure::new(move || told(Decoded::Broke));
        let failed = Closure::new(move |why| failing(Decoded::Failed(why)));
        *recv.borrow_mut() = Some(VideoRecv::new(&picture, &broke, &failed).map_err(said)?);
        Ok(Self {
            recv,
            _picture: picture,
            _broke: broke,
            _failed: failed,
        })
    }

    pub fn push(&self, data: &[u8], key: bool, ms: u32) {
        if let Some(recv) = self.recv.borrow().as_ref() {
            recv.push(&Uint8Array::from(data), key, ms);
        }
    }

    /// Begins with a new decoder, at the next key frame pushed: nothing pushed before comes out.
    pub fn restart(&self) {
        if let Some(recv) = self.recv.borrow().as_ref() {
            recv.start();
        }
    }
}

impl Drop for VideoReceiver {
    fn drop(&mut self) {
        if let Some(recv) = self.recv.borrow_mut().take() {
            recv.close();
        }
    }
}
