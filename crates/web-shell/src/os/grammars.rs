//! The packed grammars the page carries beside its script (`ops/web/build.sh`): a visit fetches only the ones whose
//! languages it draws.

use std::borrow::Cow;
use std::io::{Error, Result};
use wasm_bindgen::{JsCast as _, JsValue};
use wasm_bindgen_futures::JsFuture;

pub(super) async fn read(file: String) -> Result<Cow<'static, [u8]>> {
    let path = format!("{}/grammars/{file}.zst", crate::page::PAGE_PATH);
    let unread = |error: JsValue| Error::other(super::logged(&error));
    let fetched = crate::node::page().fetch_with_str(&path);
    let answer: web_sys::Response =
        (JsFuture::from(fetched).await.map_err(unread)?).unchecked_into();
    if !answer.ok() {
        return Err(Error::other(format!("{path} answered {}", answer.status())));
    }
    let bytes = JsFuture::from(answer.array_buffer().map_err(unread)?);
    let bytes = js_sys::Uint8Array::new(&bytes.await.map_err(unread)?);
    Ok(Cow::Owned(bytes.to_vec()))
}

#[cfg(test)]
mod tests {
    use wasm_bindgen_test::wasm_bindgen_test;

    #[wasm_bindgen_test]
    async fn a_grammar_the_page_does_not_have_is_not_read() {
        let read = super::read("none".to_owned()).await;
        assert!(read.is_err());
    }
}
