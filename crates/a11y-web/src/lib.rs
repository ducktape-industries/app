//! A window's accessibility tree as elements of the web page it is drawn on, for the screen readers of a
//! browser, which read a page and nothing that a canvas shows. [`page`] works out the elements, natively
//! and with no browser; [`dom`] writes them over the canvas and hears what a reader does to them.

mod aria;
#[cfg(target_family = "wasm")]
mod dom;
pub mod page;

#[cfg(target_family = "wasm")]
pub use dom::{Adapter, TypingField, overlay};

pub const FIELD: &str = "ax-keys";
const SPEAKER: &str = "ax-spoken";
