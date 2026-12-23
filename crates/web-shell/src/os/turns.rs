//! A name held against every other tab of the page: the browser's Web Locks, which let a tab's holds go when it closes.

use js_sys::{Function, Promise, Reflect};
use std::io::{Error, Result};
use tokio::sync::oneshot;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast as _, JsValue};
use wasm_bindgen_futures::{JsFuture, future_to_promise};

struct Turn {
    _held: oneshot::Sender<()>,
}

/// `name`, once no other tab or turn of this one holds it, held until the answer is dropped.
pub async fn taken(name: String) -> Result<Box<dyn Send>> {
    let (held, dropped) = oneshot::channel::<()>();
    let (tell, granted) = oneshot::channel();
    let grant = Closure::once_into_js(move |_: JsValue| -> Promise {
        let _ = tell.send(());
        future_to_promise(async move {
            let _ = dropped.await;
            Ok(JsValue::UNDEFINED)
        })
    });
    let ended = asked(&name, &grant).map_err(refused)?;
    let ended = std::pin::pin!(JsFuture::from(ended));
    match futures::future::select(granted, ended).await {
        futures::future::Either::Left((Ok(()), _)) => Ok(Box::new(Turn { _held: held })),
        futures::future::Either::Right((Err(error), _)) => Err(refused(error)),
        _ => Err(Error::other("the browser ended a lock it did not grant")),
    }
}

fn asked(name: &str, grant: &JsValue) -> std::result::Result<Promise, JsValue> {
    let navigator = crate::node::page().navigator();
    let locks = Reflect::get(&navigator, &"locks".into())?;
    let request: Function = Reflect::get(&locks, &"request".into())?.dyn_into()?;
    let asked = request.call2(&locks, &JsValue::from_str(name), grant)?;
    Ok(asked.unchecked_into())
}

fn refused(error: JsValue) -> Error {
    Error::other(format!(
        "this browser gave no lock across its tabs: {}",
        super::said(&error)
    ))
}
