//! The packed grammars the page carries beside its script (`ops/web/build.sh`): a visit fetches only the ones whose
//! languages it draws. A file keeps its name when a build changes its bytes, so it is asked for with the running
//! script's name, which its content makes, and a new build never reads a file kept for an older one.

use std::borrow::Cow;
use std::io::{Error, Result};
use wasm_bindgen::{JsCast as _, JsValue};
use wasm_bindgen_futures::JsFuture;

pub(super) async fn read(file: String) -> Result<Cow<'static, [u8]>> {
    let page = crate::node::page();
    let build = page
        .document()
        .and_then(|page| crate::update::running_build(&page));
    let path = address(&file, build.as_deref());
    let unread = |error: JsValue| Error::other(super::logged(&error));
    let fetched = page.fetch_with_str(&path);
    let answer: web_sys::Response =
        (JsFuture::from(fetched).await.map_err(unread)?).unchecked_into();
    if !answer.ok() {
        return Err(Error::other(format!("{path} answered {}", answer.status())));
    }
    let bytes = JsFuture::from(answer.array_buffer().map_err(unread)?);
    let bytes = js_sys::Uint8Array::new(&bytes.await.map_err(unread)?);
    Ok(Cow::Owned(bytes.to_vec()))
}

fn address(file: &str, build: Option<&str>) -> String {
    let path = format!("{}/grammars/{file}.zst", crate::page::PAGE_PATH);
    match build {
        Some(build) => format!("{path}?{build}"),
        None => path,
    }
}

#[cfg(test)]
mod tests {
    use wasm_bindgen_test::wasm_bindgen_test;

    #[wasm_bindgen_test]
    async fn a_grammar_the_page_does_not_have_is_not_read() {
        let read = super::read("none".to_owned()).await;
        assert!(read.is_err());
    }

    #[wasm_bindgen_test]
    fn two_builds_of_the_page_never_share_a_grammars_address() {
        let of = |build| super::address("rust", Some(build));
        let one = of("ducktape_web_shell.71b3ce70d0e9ea01.js");
        assert_eq!(
            one,
            "/app/grammars/rust.zst?ducktape_web_shell.71b3ce70d0e9ea01.js"
        );
        assert_ne!(one, of("ducktape_web_shell.8462581c64174051.js"));
    }
}
