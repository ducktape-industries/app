//! ducktape in a browser: the desk on gpui's web platform, as the desktop starts it, in the page's own WebAssembly.
//! The browser's own services keep its files in IndexedDB and its device key in WebCrypto, so the page signs in and posts.

#[cfg_attr(target_family = "wasm", macro_use(phrase, say))]
#[cfg_attr(not(target_family = "wasm"), macro_use(say))]
extern crate ducktape_locale as _;

#[cfg(target_family = "wasm")]
mod crash;
pub mod document;
#[cfg(target_family = "wasm")]
mod icons;
#[cfg(target_family = "wasm")]
mod node;
#[cfg(target_family = "wasm")]
mod opening;
#[cfg(target_family = "wasm")]
mod os;
#[cfg(target_family = "wasm")]
mod page;
#[cfg(target_family = "wasm")]
mod push;
#[cfg(target_family = "wasm")]
mod reader;
#[cfg(any(test, target_family = "wasm"))]
mod shell;
#[cfg(target_family = "wasm")]
mod tab;
#[cfg(target_family = "wasm")]
mod tab_history;
#[cfg(target_family = "wasm")]
mod update;

#[cfg(target_family = "wasm")]
pub use page::run;

#[cfg(all(test, target_family = "wasm"))]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);

ducktape_locale::sentences!();
