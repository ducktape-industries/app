//! A name held against every other tab and worker of this browser: its Web Locks, which let a script's holds go as it ends.

use futures::channel::oneshot;
use futures::future::{Either, select};
use js_sys::{Function, Promise, Reflect};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast as _, JsValue};
use wasm_bindgen_futures::{JsFuture, future_to_promise};

/// The name of a turn's refusal where the browser ended the lock without granting it.
pub const UNGRANTED: &str = "UngrantedLock";

/// Held until it is dropped.
pub struct Turn {
    _held: oneshot::Sender<()>,
}

/// `name`, once no other turn holds it.
pub async fn taken(name: &str) -> Result<Turn, JsValue> {
    let (held, dropped) = oneshot::channel::<()>();
    let (tell, granted) = oneshot::channel();
    let grant = Closure::once_into_js(move |_: JsValue| -> Promise {
        let _ = tell.send(());
        future_to_promise(async move {
            let _ = dropped.await;
            Ok(JsValue::UNDEFINED)
        })
    });
    let ended = std::pin::pin!(JsFuture::from(asked(name, &grant)?));
    match select(granted, ended).await {
        Either::Left((Ok(()), _)) => Ok(Turn { _held: held }),
        Either::Right((Err(error), _)) => Err(error),
        _ => Err(crate::idb::named(
            "the browser ended a lock it did not grant",
            UNGRANTED,
        )),
    }
}

fn asked(name: &str, grant: &JsValue) -> Result<Promise, JsValue> {
    let navigator = crate::of_this_scope("navigator")?;
    let locks = Reflect::get(&navigator, &"locks".into())?;
    let request: Function = Reflect::get(&locks, &"request".into())?.dyn_into()?;
    let asked = request.call2(&locks, &JsValue::from_str(name), grant)?;
    Ok(asked.unchecked_into())
}
