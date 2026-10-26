//! ducktape in a browser: the host on gpui's web platform and the page's own WebAssembly, one program's view on the page.
//! The browser's own services keep its files in IndexedDB and its device key in WebCrypto, so the page signs in and posts.

#[cfg(target_family = "wasm")]
mod idb;
mod link;
#[cfg(target_family = "wasm")]
mod node;
#[cfg(target_family = "wasm")]
mod os;
#[cfg(target_family = "wasm")]
mod page;

#[cfg(target_family = "wasm")]
pub use os::ask_for_banners;
#[cfg(target_family = "wasm")]
pub use page::run;

#[cfg(all(test, target_family = "wasm"))]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);
