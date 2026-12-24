//! The cameras, microphones and speakers of a gpui window, each device with one owner, and with
//! feature `call` a call's codecs and voice I/O. `README.md` says how the parts fit.
//! Without feature `capture` the crate is empty (`Cargo.toml` says why).
#![cfg(feature = "capture")]

use ducktape_locale::Phrase;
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
#[cfg(not(target_family = "wasm"))]
mod changes;
#[cfg(feature = "call")]
pub mod choice;
#[cfg(all(feature = "call", not(target_family = "wasm")))]
pub mod codec;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod devices;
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
mod movie;
#[cfg(feature = "call")]
mod ogg;
#[cfg(not(target_family = "wasm"))]
mod owner;
mod player;
#[cfg(target_os = "android")]
mod projection;
#[cfg(target_os = "linux")]
mod pulse;
#[cfg(feature = "call")]
mod route;
#[cfg(all(feature = "scan", not(target_family = "wasm")))]
mod scan;
#[cfg(target_os = "macos")]
mod sck;
mod screen;
mod sound;
#[cfg(not(target_family = "wasm"))]
mod speaker;
#[cfg(all(feature = "call", not(target_family = "wasm")))]
mod take;
#[cfg(target_os = "linux")]
mod v4l2;
#[cfg(all(feature = "call", not(target_family = "wasm")))]
pub mod voice;
#[cfg(target_os = "linux")]
mod watch;
#[cfg(target_os = "linux")]
mod wayland;
#[cfg(target_family = "wasm")]
pub mod web;
#[cfg(target_os = "linux")]
mod x11;

#[cfg(target_family = "wasm")]
use web as backend;
#[cfg(all(feature = "call", target_family = "wasm"))]
pub use web::voice;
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
pub use android::{Asker, asks_through, display_turned, recordings_changed};
#[cfg(feature = "test-support")]
pub use backend::Ask;
pub use backend::{
    AudioDevice, AudioKind, CameraDevice, Device, Facing, Playback, Release, Status, Taken,
};
#[cfg(feature = "call")]
pub use backend::{CameraFeed, MicFeed, Picture, SOUND_FRAME, Tap, speaker_problem};
#[cfg(target_os = "ios")]
pub use broadcast::{Broadcaster, TOKEN as BROADCAST_TOKEN, broadcasts_through};
pub use camera::Camera;
#[cfg(not(target_family = "wasm"))]
pub use changes::devices_changed;
#[cfg(feature = "call")]
pub use meter::Speaking;
pub use player::{Heard, Opens, Player};
#[cfg(target_os = "android")]
pub use projection::{Projector, projects_through, screen_stopped};

pub const SCREEN_SOUND: bool = cfg!(any(target_os = "macos", target_family = "wasm"));
#[cfg(all(feature = "test-support", not(target_family = "wasm")))]
pub use backend::leased;
pub use feed::Loudest;
pub use meter::{Loudness, Meter};
#[cfg(target_family = "wasm")]
pub use movie::movies_fed_by;
pub use movie::{Movie, MovieBytes, MovieEnd, MoviePiece, PLAYS_VIDEO};
#[cfg(all(feature = "scan", not(target_family = "wasm")))]
pub use scan::{Scanned, Scanner};
pub use sound::Sound;
#[cfg(not(target_family = "wasm"))]
pub use speaker::{Stopper, Stopping, play_chime, play_sound, stopping};

#[cfg(any(target_os = "ios", target_os = "android"))]
const MICROPHONE_TAKEN: ducktape_locale::Both<&str> = ducktape_locale::Both::new(
    "A call, another app or the background took the microphone.",
    "통화나 다른 앱이 마이크를 가져갔거나, 앱이 백그라운드로 가서 마이크가 꺼졌습니다.",
);

/// What a piece emits whenever any of it changes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct State {
    pub status: Status,
    /// The opened device's name; empty while none is.
    pub device: Phrase,
    pub playback: Playback,
    /// A microphone's: the person is speaking ([`meter`]'s hysteresis).
    pub speaking: bool,
    /// A microphone's: its monitor was turned off under its piece and is
    /// held off until the piece asks it off ([`backend::MicFeed::silence`]).
    pub monitor_stopped: bool,
    pub taken: Option<Taken>,
    /// A camera's or a screen's: how wide and tall its last picture is.
    pub picture: Option<[u32; 2]>,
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

#[cfg(not(target_family = "wasm"))]
pub fn play_sound_file(
    output: Option<&str>,
    mut sound: Sound,
    stopping: Stopping,
) -> Result<(), String> {
    let rate = sound.rate();
    let next = move || sound.next_samples().map_err(feed::in_english);
    speaker::play_streamed(output, rate, next, stopping)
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
pub fn allow(kind: Kind) -> ducktape_locale::Both<&'static str> {
    platform::allow(kind)
}

/// The system's own settings page that allows `kind` for this app, as a
/// link the system opens, where there is one (macOS's privacy pane,
/// iOS's and Android's page of the app; [`allow`] names it).
#[cfg(not(target_family = "wasm"))]
pub fn settings_page(kind: Kind) -> Option<&'static str> {
    platform::settings_page(kind)
}
