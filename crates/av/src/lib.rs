//! The camera and the microphone in a gpui window: a [`Camera`] draws a
//! camera's pictures (the whole picture, centred, mirrored if asked), a
//! [`Meter`] draws a microphone's level and records and plays back, and
//! [`cameras`] and [`audio_devices`] list what can be opened,
//! [`play_chime`] tests a speaker, and [`allow`] says how a person lets a
//! refused device open here. Each piece emits its device's [`State`] as a
//! gpui event. Nothing here knows of views or the wire.
//!
//! Shape:
//! - every device call is in [`backend`] (cpal for microphones and
//!   speakers, on every OS; the camera's stream loop) over one module per
//!   OS, picked below as `platform`: `v4l2` on Linux, `mac` on macOS,
//!   `ios` on iOS (the last two over `apple`, the AVFoundation they
//!   share), `android` on Android. A platform module is the whole OS
//!   seam: `cameras()` (each with the system's own handle to it),
//!   `open(handle)` (a [`backend::Source`]), `camera_allowed()` and
//!   `microphone_allowed()`, what a person is told of a refused device
//!   (`allow`, `settings_page`), and the microphones and speakers:
//!   `audio_devices()` (each saying what it is), `find()` (the cpal
//!   device a piece's id opens), `input_name()`, `heard()` (the
//!   microphone heard now), `activate()` (what is held while a microphone
//!   or the chime plays) and `ROUTED_IN_PLACE` (whether the system moves
//!   a stream in place, then telling an open microphone's moves to
//!   `backend::moved` itself).
//!   Linux and macOS share theirs (`devices`: cpal's own devices,
//!   nothing held); iOS lists its audio session's routes instead of
//!   cpal's one device, routes the session to the one picked, holds it
//!   active and observes its route changes. Android lists cpal's AAudio
//!   devices, one row each a person picks, named by what Android says of
//!   them (`recognizable`, in `android_rules`, built for every OS's tests
//!   so they run on Linux), and holds a watcher while a microphone is
//!   open: a recording Android silenced (`silenced`) ends it, the
//!   monitor's sound falling onto the loudspeaker turns the monitor off.
//!   Another OS is another module and one more line below; nothing that
//!   calls this crate moves.
//!   Each device kind has one owner (`owner`): a piece or a call leases
//!   a device, and the owner's session for each leased device opens it, leaves
//!   pictures, the level and its status in each lease's feed (the latest
//!   picture wins), and closes it once its last lease goes. A shared screen stays its piece's own. A camera that stops delivering is told gone within
//!   [`backend::QUIET`] and released.
//! - the gpui side reads its feed on a 30 Hz timer while it lives and
//!   redraws only on news: a new picture, a level that moved, a new state.
//! - a piece's lease ends when the piece is dropped, or at once when its
//!   [`Release`] is; the owner closes the device once no lease of it is
//!   left (the camera's light off).
//!
//! - with feature `call`: [`codec`] turns a microphone's samples and a
//!   camera's [`Picture`]s into packets and back; [`voice`] is the one
//!   full-duplex 48 kHz voice I/O of the app, echo-cancelled, whose
//!   playback is [`mixer`]'s sum of every remote voice (each through
//!   [`jitter`]); [`fake`] stands in for every device when
//!   `DUCKTAPE_AV_FAKE=1` (a proof with no camera and no sound card).
//!   [`Camera::remote`] draws a picture someone else's camera sent.
//!
//! Without feature `capture` the crate is empty (`Cargo.toml` says why).
#![cfg(feature = "capture")]

#[cfg(not(any(
    target_os = "linux",
    target_os = "macos",
    target_os = "ios",
    target_os = "android",
    target_family = "wasm"
)))]
compile_error!(
    "ducktape-av captures cameras on Linux (V4L2), macOS and iOS (AVFoundation), Android (Camera2) and in a browser (the page's) only: build the app without `av` here"
);

#[cfg(target_os = "android")]
mod android;
#[cfg(any(target_os = "android", test))]
mod android_rules;
#[cfg(any(target_os = "macos", target_os = "ios"))]
mod apple;
#[cfg(not(target_family = "wasm"))]
mod backend;
#[cfg(any(target_os = "ios", all(test, not(target_family = "wasm"))))]
mod broadcast;
mod camera;
#[cfg(all(feature = "call", not(target_family = "wasm")))]
pub mod codec;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod devices;
#[cfg(all(feature = "call", not(target_family = "wasm")))]
pub mod fake;
mod feed;
#[cfg(target_os = "ios")]
mod ios;
#[cfg(feature = "call")]
pub mod jitter;
#[cfg(target_os = "macos")]
mod mac;
mod meter;
#[cfg(all(feature = "call", not(target_family = "wasm")))]
pub mod mixer;
#[cfg(not(target_family = "wasm"))]
mod movie;
#[cfg(not(target_family = "wasm"))]
mod owner;
#[cfg(target_os = "android")]
mod projection;
#[cfg(target_os = "linux")]
mod pulse;
#[cfg(target_os = "macos")]
mod sck;
mod screen;
mod sound;
#[cfg(target_os = "linux")]
mod v4l2;
#[cfg(all(feature = "call", not(target_family = "wasm")))]
pub mod voice;
#[cfg(target_os = "linux")]
mod wayland;
#[cfg(target_family = "wasm")]
pub mod web;
#[cfg(target_os = "linux")]
mod x11;

#[cfg(target_family = "wasm")]
use web as backend;
#[cfg(target_family = "wasm")]
pub use web::{allow, audio_devices, cameras, play_chime, play_sound, settings_page};

#[cfg(target_os = "android")]
use android as platform;
#[cfg(target_os = "ios")]
use ios as platform;
#[cfg(target_os = "macos")]
use mac as platform;
#[cfg(target_os = "linux")]
use v4l2 as platform;

#[cfg(target_os = "android")]
pub use android::{Asker, asks_through};
#[cfg(feature = "test-support")]
pub use backend::Ask;
pub use backend::{
    AudioDevice, AudioKind, CameraDevice, Device, Facing, Playback, Release, Status,
};
#[cfg(feature = "call")]
pub use backend::{CameraFeed, MicFeed, Picture};
#[cfg(target_os = "ios")]
pub use broadcast::{Broadcaster, TOKEN as BROADCAST_TOKEN, broadcasts_through};
pub use camera::Camera;
#[cfg(target_os = "android")]
pub use projection::{Projector, projects_through, screen_stopped};

pub const SCREEN_SOUND: bool = cfg!(any(target_os = "macos", target_family = "wasm"));
#[cfg(all(feature = "test-support", not(target_family = "wasm")))]
pub use backend::leased;
pub use meter::Meter;
#[cfg(feature = "call")]
pub use meter::Speaking;
#[cfg(not(target_family = "wasm"))]
pub use movie::{Movie, MovieBytes, MovieEnd, MoviePiece, PLAYS_VIDEO};
pub use sound::Sound;

#[cfg(any(target_os = "ios", target_os = "android"))]
const MICROPHONE_TAKEN: &str = "A call, another app or the background took the microphone.";

/// What a piece emits whenever any of it changes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct State {
    pub status: Status,
    /// The opened device's name; empty while none is.
    pub device: String,
    pub playback: Playback,
    /// A microphone's: the person is speaking ([`meter`]'s hysteresis).
    pub speaking: bool,
    /// A microphone's: its monitor was turned off under its piece and is
    /// held off until the piece asks it off ([`backend::MicFeed::silence`]).
    pub monitor_stopped: bool,
}

/// The cameras the system lists now; the first is the default.
#[cfg(not(target_family = "wasm"))]
pub fn cameras() -> Result<Vec<CameraDevice>, String> {
    backend::cameras()
}

/// The microphones and the speakers the system lists now.
#[cfg(not(target_family = "wasm"))]
pub fn audio_devices() -> Result<(Vec<AudioDevice>, Vec<AudioDevice>), String> {
    platform::audio_devices()
}

/// Plays the test chime on `output` (the system's speaker when `None`)
/// and returns once it has sounded, about 0.7 s: the speaker test, apart
/// from any microphone. Blocks the calling thread.
#[cfg(not(target_family = "wasm"))]
pub fn play_chime(output: Option<&str>) -> Result<(), String> {
    backend::play_chime(output)
}

#[cfg(not(target_family = "wasm"))]
pub fn play_sound(output: Option<&str>, samples: Vec<f32>, rate: u32) -> Result<(), String> {
    backend::play_sound(output, samples, rate)
}

/// Plays `sound` on `output` as it decodes, a second of it ahead of the
/// speaker, until it ends or `stopped` is set. Blocks the calling thread.
#[cfg(not(target_family = "wasm"))]
pub fn play_sound_file(
    output: Option<&str>,
    mut sound: Sound,
    stopped: &std::sync::atomic::AtomicBool,
) -> Result<(), String> {
    let rate = sound.rate();
    backend::play_streamed(output, rate, move || sound.next_samples(), stopped)
}

/// A camera, a microphone or a shared screen, as a person is told how to allow it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Camera,
    Microphone,
    /// the screen shared into a call
    Screen,
}

/// How a person allows `kind` once this system refused it
/// ([`Status::Denied`]), in one line.
#[cfg(not(target_family = "wasm"))]
pub fn allow(kind: Kind) -> &'static str {
    platform::allow(kind)
}

/// The system's own settings page that allows `kind` for this app, as a
/// link the system opens, where there is one (macOS's privacy pane,
/// iOS's and Android's page of the app; [`allow`] names it).
#[cfg(not(target_family = "wasm"))]
pub fn settings_page(kind: Kind) -> Option<&'static str> {
    platform::settings_page(kind)
}

const POLL: std::time::Duration = std::time::Duration::from_millis(33);
