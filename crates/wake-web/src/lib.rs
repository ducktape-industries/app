//! What the page's push worker asks of a push: what it says, and the link that answers a ring it showed. The worker runs
//! while no page does, and beside one that enrolls anew, so each asking reads what this browser keeps then; what it notes
//! has landed once it answers, for the browser may stop the worker there.
#![cfg(target_family = "wasm")]

use ducktape_locale::{Phrase, Tongue, phrase};
use ducktape_web_store::{said, secrets};
use wake::{Change, Items};
use wasm_bindgen::prelude::*;

/// What this browser keeps; one it does not open is said to the console, and its push reads as one no network here sent.
struct Kept;

impl Items for Kept {
    fn get<'a>(&'a self, name: &'a str) -> rt::Fut<'a, Result<Option<Vec<u8>>, Phrase>> {
        Box::pin(async move {
            let read = secrets::get(name).await;
            read.map_err(|unread| told(name, &unread.into()))
        })
    }

    fn change<'a>(&'a self, name: &'a str, change: Change<'a>) -> rt::Fut<'a, Result<(), Phrase>> {
        Box::pin(async move {
            let logged = |said: Phrase| said.of(Tongue::English).to_string();
            let changed = secrets::change(name, |kept| change(kept).map_err(logged)).await;
            changed.map_err(|error| told(name, &error))
        })
    }
}

fn told(name: &str, error: &JsValue) -> Phrase {
    let what = format!("this browser did not read or keep `{name}`");
    web_sys::console::error_2(&what.into(), error);
    let error = said(error);
    phrase(
        format!("this browser did not read or keep what it holds for pushes: {error}"),
        format!("이 브라우저가 푸시를 위해 보관하는 정보를 읽거나 쓰지 못했습니다: {error}"),
    )
}

fn handed(woken: &wake::Woken) -> Result<String, JsValue> {
    serde_json::to_string(woken).map_err(|error| error.to_string().into())
}

/// What a push says by itself, no network asked, as `woken` hands it.
#[wasm_bindgen]
pub async fn opened(carried: String, languages: String) -> Result<String, JsValue> {
    handed(&wake::opened(&Kept, &carried, &languages).await)
}

/// `wake::Woken` as JSON; `languages` as `wake::opened` takes them.
#[wasm_bindgen]
pub async fn woken(carried: String, languages: String) -> Result<String, JsValue> {
    handed(&wake::woken(&Kept, &carried, &languages).await)
}

/// The link that answers the ring `id`.
#[wasm_bindgen]
pub async fn answering(id: String) -> Result<String, JsValue> {
    let known = wake::item_of(&Kept, &id).await;
    let (network, ring) = known.ok_or("this browser no longer knows the network that rang")?;
    let links = wake::links(&network, ring).await;
    let links = links.map_err(|said| JsValue::from_str(said.of(Tongue::English)))?;
    Ok(links.answer)
}
