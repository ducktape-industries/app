//! A name held against every other tab and worker of this browser: its Web Locks, which let a script's holds go as it ends.

use futures::channel::oneshot;
use futures::future::{Either, select};
use js_sys::{Function, Object, Promise, Reflect};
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
    granted(name, false).await?.ok_or_else(ungranted)
}

/// `name`, or none where another turn holds it now.
pub async fn taken_if_free(name: &str) -> Result<Option<Turn>, JsValue> {
    granted(name, true).await
}

async fn granted(name: &str, if_free: bool) -> Result<Option<Turn>, JsValue> {
    let (held, dropped) = oneshot::channel::<()>();
    let (tell, told) = oneshot::channel();
    let grant = Closure::once_into_js(move |lock: JsValue| -> Promise {
        let is_ours = !lock.is_null();
        let _ = tell.send(is_ours);
        future_to_promise(async move {
            if is_ours {
                let _ = dropped.await;
            }
            Ok(JsValue::UNDEFINED)
        })
    });
    let ended = std::pin::pin!(JsFuture::from(asked(name, if_free, &grant)?));
    match select(told, ended).await {
        Either::Left((Ok(is_ours), _)) => Ok(is_ours.then_some(Turn { _held: held })),
        Either::Right((Err(error), _)) => Err(error),
        _ => Err(ungranted()),
    }
}

fn ungranted() -> JsValue {
    crate::idb::named("the browser ended a lock it did not grant", UNGRANTED)
}

fn asked(name: &str, if_free: bool, grant: &JsValue) -> Result<Promise, JsValue> {
    let navigator = crate::of_this_scope("navigator")?;
    let locks = Reflect::get(&navigator, &"locks".into())?;
    let request: Function = Reflect::get(&locks, &"request".into())?.dyn_into()?;
    let options = Object::new();
    Reflect::set(&options, &"ifAvailable".into(), &if_free.into())?;
    let asked = request.call3(&locks, &JsValue::from_str(name), &options, grant)?;
    Ok(asked.unchecked_into())
}
