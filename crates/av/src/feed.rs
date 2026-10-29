//! What a device leaves for its piece and what the piece asks, on every backend: the devices
//! listed, where a device is, the feeds of a camera and a microphone, and the release that lets
//! one go. A backend (backend.rs, in a browser web.rs) fills them.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

/// One camera, microphone or speaker: `id` opens it, `name` is shown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub default: bool,
}

/// Which way a camera looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Facing {
    /// at the person: a laptop's own camera, a phone's front one
    Front,
    /// away from the person: a phone's back camera
    Back,
    /// plugged in (a USB camera): which way it looks is the person's
    External,
}

/// One camera as listed: the device and which way it looks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CameraDevice {
    pub device: Device,
    pub facing: Facing,
    pub(crate) handle: String,
}

/// What a microphone or speaker is, as the system says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AudioKind {
    /// a loudspeaker, which the microphone hears
    Speaker,
    /// a phone's earpiece
    Earpiece,
    /// headphones or a headset; an input: the headset's microphone
    Headphones,
    /// anything else, or what the system says nothing of
    Other,
}

/// One microphone or speaker as listed: the device and what it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AudioDevice {
    pub device: Device,
    pub kind: AudioKind,
}

/// Where a piece's device is.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Status {
    #[default]
    Starting,
    Live,
    Denied,
    Busy,
    /// It went away while open: why, in a line, where the system says
    /// (a call took it), else empty.
    Gone(String),
    NoDevice,
    Failed(String),
}

/// A microphone piece's recording.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Playback {
    #[default]
    Idle,
    Recording,
    Playing,
}

/// One camera picture: BGRA rows, top to bottom, mirrored if asked.
/// ponytail: a copy per frame; a platform buffer (macOS `CVPixelBuffer`
/// into gpui's `surface`) is the zero-copy upgrade.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

impl Picture {
    /// The picture flipped left to right: a mirrored preview's picture as
    /// the camera saw it, for sending.
    #[cfg(feature = "call")]
    pub fn flip_horizontal(&mut self) {
        let row = self.width as usize * 4;
        for line in self.bgra.chunks_mut(row) {
            let pixels = line.len() / 4;
            for x in 0..pixels / 2 {
                let (a, b) = (x * 4, (pixels - 1 - x) * 4);
                for byte in 0..4 {
                    line.swap(a + byte, b + byte);
                }
            }
        }
    }
}

/// What a camera's thread leaves for its piece.
#[derive(Default)]
pub struct CameraFeed {
    /// The status and the device's name.
    pub status: Mutex<(Status, String)>,
    /// The newest picture, not yet shown: the latest wins.
    pub picture: Mutex<Option<Picture>>,
    pub mirror: AtomicBool,
    /// Whether the piece is being drawn: its pictures are wanted. Off, the
    /// thread still drains the camera but converts nothing (a hidden or
    /// minimised window costs no picture work).
    pub wanted: AtomicBool,
    /// Set when the piece is gone: the thread releases the camera.
    pub stop: AtomicBool,
    /// A second reader of the pictures (a call's encoder): the newest
    /// picture, as it was shown (mirrored if asked), not yet taken; set
    /// only while `tapped`, which keeps the thread converting when the
    /// piece is not drawn.
    pub tap: Mutex<Option<Picture>>,
    pub tapped: AtomicBool,
}

/// What a microphone's thread leaves for its piece, and what it asks.
#[derive(Default)]
pub struct MicFeed {
    pub status: Mutex<(Status, String)>,
    /// The level, 0 to 1 (-60 to 0 dBFS), as `f32` bits.
    pub level: AtomicU32,
    pub playback: Mutex<Playback>,
    pub(crate) monitor: AtomicBool,
    pub(crate) silenced: AtomicBool,
    #[cfg_attr(target_family = "wasm", allow(dead_code))]
    pub(crate) ended: Mutex<Option<Status>>,
    /// The speaker a recording and the monitor play on (an id this crate
    /// listed; `None`: the default), read each time one starts: another
    /// moves them without the microphone closing.
    pub output: Mutex<Option<String>>,
    /// What the piece asked last, not yet done.
    pub ask: Mutex<Option<Ask>>,
    pub stop: AtomicBool,
}

/// What a microphone piece asks of its thread.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    /// Record this many seconds, then play them back.
    Record(u8),
    /// End a recording or a playback.
    Stop,
}

impl MicFeed {
    pub fn level(&self) -> f32 {
        f32::from_bits(self.level.load(Ordering::Relaxed))
    }

    /// The piece's monitor, on or off, asked as often as it likes: on
    /// plays what the microphone hears straight back, unless it was
    /// turned off under the piece ([`MicFeed::silence`]), which holds
    /// until the piece asks it off.
    pub fn ask_monitor(&self, on: bool) {
        if !on {
            self.silenced.store(false, Ordering::Relaxed);
        }
        self.monitor.store(on, Ordering::Relaxed);
    }

    /// Whether the monitor plays: asked on, and not turned off since.
    pub fn monitoring(&self) -> bool {
        self.monitor.load(Ordering::Relaxed) && !self.silenced.load(Ordering::Relaxed)
    }

    /// Whether the monitor was turned off under its piece
    /// ([`MicFeed::silence`]): held off until the piece asks it off.
    pub fn monitor_stopped(&self) -> bool {
        self.silenced.load(Ordering::Relaxed)
    }

    #[cfg_attr(target_family = "wasm", allow(dead_code))]
    pub(crate) fn silence(&self) {
        self.silenced.store(true, Ordering::Relaxed);
    }

    #[cfg_attr(target_family = "wasm", allow(dead_code))]
    pub(crate) fn end(&self, why: Status) {
        self.ended.lock().expect("feed ended").get_or_insert(why);
    }

    #[cfg(test)]
    pub(crate) fn ended(&self) -> Option<Status> {
        self.ended.lock().unwrap().clone()
    }

    #[cfg(feature = "call")]
    #[cfg_attr(target_family = "wasm", allow(dead_code))]
    pub(crate) fn take_ended(&self) -> Option<Status> {
        self.ended.lock().expect("feed ended").take()
    }
}

pub(crate) trait Held: Send + Sync {
    #[cfg_attr(target_family = "wasm", allow(dead_code))]
    fn let_go(&self) -> bool;
    fn stop(&self);
}

impl Held for CameraFeed {
    fn let_go(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }
    fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl Held for MicFeed {
    fn let_go(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }
    fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// A piece's device, let go the moment this drops: its thread closes the
/// device, and a piece made in its place opens only after (the native backend's `Holders`).
/// A piece's own drop comes later: gpui drops a released entity once its
/// effects flush, by when the next piece may have started opening, and
/// found nothing let go to wait for. Whoever drops a piece holds this.
pub struct Release(pub(crate) Arc<dyn Held>);

impl Drop for Release {
    fn drop(&mut self) {
        self.0.stop();
    }
}

pub(crate) const MAX_RECORD_SECONDS: u8 = 10;

pub(crate) fn recorded(rate: u32, seconds: u8) -> usize {
    rate as usize * usize::from(seconds.clamp(1, MAX_RECORD_SECONDS))
}

pub(crate) fn chime(rate: u32) -> Vec<f32> {
    let rate = rate.max(1) as f32;
    let note = (rate * 0.3) as usize;
    let fade = (rate * 0.01) as usize;
    let amplitude = 10f32.powf(-12. / 20.);
    [440f32, 660.]
        .into_iter()
        .flat_map(|pitch| {
            (0..note).map(move |at| {
                let edge = at.min(note - 1 - at).min(fade) as f32 / fade.max(1) as f32;
                let phase = std::f32::consts::TAU * pitch * at as f32 / rate;
                amplitude * edge * phase.sin()
            })
        })
        .collect()
}
