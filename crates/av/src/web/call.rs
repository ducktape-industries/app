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
        gop: u32,
        chunk: &Closure<dyn FnMut(Uint8Array, bool, u32)>,
        failed: &Closure<dyn FnMut(String)>,
    ) -> Result<VideoSend, JsValue>;
    #[wasm_bindgen(method)]
    fn at(this: &VideoSend, width: u32, height: u32, bitrate: u32, fps: u32) -> bool;
    #[wasm_bindgen(method)]
    fn send(this: &VideoSend, on: bool);
    #[wasm_bindgen(method)]
    fn key(this: &VideoSend);
    #[wasm_bindgen(method)]
    fn close(this: &VideoSend);

    type VideoRecv;
    #[wasm_bindgen(constructor, catch)]
    fn new(
        picture: &Closure<dyn FnMut()>,
        failed: &Closure<dyn FnMut(String)>,
    ) -> Result<VideoRecv, JsValue>;
    #[wasm_bindgen(method)]
    fn push(this: &VideoRecv, data: &Uint8Array, key: bool, ms: u32);
    #[wasm_bindgen(method)]
    fn lost(this: &VideoRecv);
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
        gop_ms: u32,
        mut chunk: impl FnMut(Vec<u8>, bool, u32) + 'static,
        failed: impl FnMut(String) + 'static,
    ) -> Result<Option<Self>, String> {
        let Some(cam) = camera_of(feed) else {
            return Ok(None);
        };
        let chunk =
            Closure::new(move |data: Uint8Array, key: bool, ms: u32| chunk(data.to_vec(), key, ms));
        let failed = Closure::new(failed);
        let send = VideoSend::new(&cam, gop_ms, &chunk, &failed).map_err(said)?;
        Ok(Some(Self {
            send,
            _chunk: chunk,
            _failed: failed,
        }))
    }

    pub fn at(&self, width: u32, height: u32, bitrate: u32, fps: u32) -> bool {
        self.send.at(width, height, bitrate, fps)
    }

    pub fn sending(&self, on: bool) {
        self.send.send(on);
    }

    pub fn keyframe(&self) {
        self.send.key();
    }
}

impl Drop for VideoSender {
    fn drop(&mut self) {
        self.send.close();
    }
}

pub struct VideoReceiver {
    recv: Rc<RefCell<Option<VideoRecv>>>,
    _picture: Closure<dyn FnMut()>,
    _failed: Closure<dyn FnMut(String)>,
}

impl VideoReceiver {
    /// Its pictures go to `feed`; `failed` is told why no more will come.
    pub fn new(
        feed: Arc<CameraFeed>,
        failed: impl FnMut(String) + 'static,
    ) -> Result<Self, String> {
        let recv: Rc<RefCell<Option<VideoRecv>>> = Rc::new(RefCell::new(None));
        let shown = recv.clone();
        let picture = Closure::new(move || {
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
        let failed = Closure::new(failed);
        *recv.borrow_mut() = Some(VideoRecv::new(&picture, &failed).map_err(said)?);
        Ok(Self {
            recv,
            _picture: picture,
            _failed: failed,
        })
    }

    pub fn push(&self, data: &[u8], key: bool, ms: u32) {
        if let Some(recv) = self.recv.borrow().as_ref() {
            recv.push(&Uint8Array::from(data), key, ms);
        }
    }

    pub fn lost(&self) {
        if let Some(recv) = self.recv.borrow().as_ref() {
            recv.lost();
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
