//! What a browser keeps of ducktape, for whichever of its scripts reads it: the page, or the worker that hears a push
//! while no page is open. Several run at once over one IndexedDB, so nothing here is read ahead of its asking. Each browser
//! service is taken from the script's own global scope.
#![cfg(target_family = "wasm")]

pub mod idb;
pub mod secrets;
pub mod turns;

use wasm_bindgen::JsValue;

fn of_this_scope(service: &str) -> Result<JsValue, JsValue> {
    js_sys::Reflect::get(&js_sys::global(), &service.into())
}

/// What the browser says of `error`.
pub fn said(error: &JsValue) -> String {
    let message = || {
        js_sys::Reflect::get(error, &"message".into())
            .ok()?
            .as_string()
    };
    error
        .as_string()
        .or_else(message)
        .unwrap_or_else(|| format!("{error:?}"))
}

#[cfg(test)]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);
