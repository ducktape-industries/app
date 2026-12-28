//! GPUI's browser platform uses one document-owned canvas and supports one top-level window.
//! Browser WebGPU is preferred by default, with an automatic WebGL2 fallback. Applications can
//! force either backend with `WebBackendPreference`. Opening a second top-level window, or
//! reopening one after it closes, returns `WebWindowError`.

pub mod canvas_fallback;

pub use canvas_fallback::CanvasFontFallback;

#[cfg(target_family = "wasm")]
mod a11y;
#[cfg(target_family = "wasm")]
mod canvas_text;
#[cfg(target_family = "wasm")]
mod dispatcher;
#[cfg(target_family = "wasm")]
mod display;
#[cfg(target_family = "wasm")]
mod events;
#[cfg(any(target_family = "wasm", test))]
mod glyph_cache;
#[cfg(target_family = "wasm")]
mod http_client;
#[cfg(target_family = "wasm")]
mod ime_mirror;
#[cfg(target_family = "wasm")]
mod input_method;
#[cfg(target_family = "wasm")]
mod keyboard;
#[cfg(target_family = "wasm")]
mod logging;
#[cfg(target_family = "wasm")]
mod paste;
#[cfg(target_family = "wasm")]
mod platform;
#[cfg(any(target_family = "wasm", test))]
mod run_replacements;
#[cfg(target_family = "wasm")]
mod text_scale;
#[cfg(target_family = "wasm")]
mod text_system;
#[cfg(target_family = "wasm")]
mod viewport;
#[cfg(target_family = "wasm")]
mod window;

#[cfg(target_family = "wasm")]
pub use a11y::ScreenReader;
#[cfg(target_family = "wasm")]
pub use dispatcher::{WebDispatcher, timeout_millis};
#[cfg(target_family = "wasm")]
pub use events::{is_written_as_a_line, take_dropped_file, wheel_delta};
#[cfg(target_family = "wasm")]
pub use display::WebDisplay;
#[cfg(target_family = "wasm")]
pub use gpui_renderer_wgpu::WebBackendPreference;
#[cfg(target_family = "wasm")]
pub use http_client::{FetchCredentials, FetchHttpClient};
#[cfg(target_family = "wasm")]
pub use ime_mirror::has_nothing_to_erase;
#[cfg(target_family = "wasm")]
pub use input_method::InputMethodKeys;
#[cfg(target_family = "wasm")]
pub use keyboard::WebKeyboardLayout;
#[cfg(target_family = "wasm")]
pub use logging::init_logging;
#[cfg(target_family = "wasm")]
pub use paste::{KeyWent, PasteKey};
#[cfg(target_family = "wasm")]
pub use platform::{WebPlatform, WebWindowError};
#[cfg(target_family = "wasm")]
pub use viewport::keyboard_over;
#[cfg(target_family = "wasm")]
pub use window::WebWindow;
