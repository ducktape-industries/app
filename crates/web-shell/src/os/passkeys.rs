//! The browser's passkeys, at an address the auth page lists: WebAuthn in this page on the auth page's RP ID where the
//! browser takes a related origin, else the auth page in a window of its own, which answers by `postMessage`.

use ducktape_host::backend::passkey::{Answer, Touch, refusal};
use ducktape_host::contract::Passkeys;
use ducktape_host::locale::{Phrase, phrase};
use futures::channel::oneshot;
use js_sys::{Array, Function, Object, Promise, Reflect, Uint8Array};
use std::cell::RefCell;
use wasm_bindgen::{JsCast as _, JsValue, closure::Closure};
use wasm_bindgen_futures::JsFuture;

const WINDOW_CLOSED: &str = "ducktape:passkey-window-closed";
const RETURNS_TO_THIS_PAGE: [&str; 2] = ["focus", "visibilitychange"];

thread_local! {
    static AUTH_WINDOW: RefCell<Option<web_sys::Window>> = const { RefCell::new(None) };
}

/// The browser's passkeys.
pub struct WebPasskeys;

impl Passkeys for WebPasskeys {
    fn here(&self) -> rt::Fut<'static, Result<(), Phrase>> {
        Box::pin(async {
            let auth = address_of(&ducktape_host::backend::auth_page())?;
            let list = format!("{}/.well-known/webauthn", auth.origin());
            listed_on(&list, &auth.host(), &this_origin()?).await
        })
    }

    fn touch(&self, touch: Touch) -> rt::Fut<'static, Result<Answer, Phrase>> {
        Box::pin(async move {
            let auth_page = ducktape_host::backend::auth_page();
            let auth = address_of(&auth_page)?;
            match takes_related_origins().await {
                true => in_this_page(&touch, &auth.hostname()).await,
                false => in_the_auth_window(&touch, &auth_page, &auth.origin()).await,
            }
        })
    }
}

fn address_of(auth_page: &str) -> Result<web_sys::Url, Phrase> {
    web_sys::Url::new(auth_page).map_err(|_| {
        phrase(
            format!("{auth_page} isn't an address passkeys can use."),
            format!("{auth_page}은(는) 패스키를 쓸 수 있는 주소가 아닙니다."),
        )
    })
}

fn this_origin() -> Result<String, Phrase> {
    crate::node::page().location().origin().map_err(|_| {
        phrase(
            "This page has no origin for the passkey to answer.",
            "이 페이지에는 패스키가 응답할 origin이 없습니다.",
        )
    })
}

async fn listed_on(list: &str, auth_host: &str, origin: &str) -> Result<(), Phrase> {
    let listed = origins_on(list).await.map_err(|error| {
        web_sys::console::error_2(&format!("{list} was not read").into(), &error);
        phrase(
            format!("Passkeys can't be used now: {auth_host} didn't answer."),
            format!("지금은 패스키를 쓸 수 없습니다. {auth_host}에서 응답이 없습니다."),
        )
    })?;
    match listed.iter().any(|listed| listed == origin) {
        true => Ok(()),
        false => Err(phrase(
            "Passkeys don't work at this address. They do in the desktop app.",
            "이 주소에서는 패스키를 쓸 수 없습니다. 데스크톱 앱에서는 쓸 수 있습니다.",
        )),
    }
}

async fn origins_on(list: &str) -> Result<Vec<String>, JsValue> {
    let fetched = crate::node::page().fetch_with_str(list);
    let answer: web_sys::Response = JsFuture::from(fetched).await?.dyn_into()?;
    let file = JsFuture::from(answer.json()?).await?;
    let origins: Array = Reflect::get(&file, &"origins".into())?.dyn_into()?;
    Ok(origins
        .iter()
        .filter_map(|origin| origin.as_string())
        .collect())
}

async fn takes_related_origins() -> bool {
    let credential = Reflect::get(&js_sys::global(), &"PublicKeyCredential".into())
        .unwrap_or(JsValue::UNDEFINED);
    let asked = method(&credential, "getClientCapabilities").and_then(|ask| ask.call0(&credential));
    let Ok(asked) = asked else {
        return false;
    };
    let Ok(capabilities) = JsFuture::from(Promise::resolve(&asked)).await else {
        return false;
    };
    Reflect::get(&capabilities, &"relatedOrigins".into())
        .ok()
        .and_then(|related| related.as_bool())
        .unwrap_or(false)
}

async fn in_this_page(touch: &Touch, rp_id: &str) -> Result<Answer, Phrase> {
    let options = fields(&[("publicKey", public_key_options(touch, rp_id).into())]);
    let credentials =
        Reflect::get(&crate::node::page().navigator(), &"credentials".into()).map_err(refused)?;
    let asked = method(&credentials, touch.op())
        .and_then(|ask| ask.call1(&credentials, &options))
        .map_err(refused)?;
    let credential = JsFuture::from(Promise::resolve(&asked))
        .await
        .map_err(refused)?;
    let response = Reflect::get(&credential, &"response".into()).map_err(refused)?;
    let field = |name: &str| Reflect::get(&response, &name.into()).unwrap_or(JsValue::NULL);
    match touch {
        Touch::Create { .. } => {
            let spki = method(&response, "getPublicKey")
                .and_then(|get| get.call0(&response))
                .map_err(refused)?;
            Answer::of_public_key_info(&bytes_of(&spki))
        }
        Touch::Get { .. } => {
            let user_handle = field("userHandle");
            Answer::of_assertion(
                bytes_of(&field("authenticatorData")),
                bytes_of(&field("clientDataJSON")),
                &bytes_of(&field("signature")),
                (!user_handle.is_null()).then(|| bytes_of(&user_handle)),
            )
        }
    }
}

fn public_key_options(touch: &Touch, rp_id: &str) -> Object {
    match touch {
        Touch::Create { user, name } => fields(&[
            (
                "rp",
                fields(&[("id", rp_id.into()), ("name", "ducktape".into())]).into(),
            ),
            (
                "user",
                fields(&[
                    ("id", bytes(user)),
                    ("name", name.as_str().into()),
                    ("displayName", name.as_str().into()),
                ])
                .into(),
            ),
            ("challenge", bytes(&rand::random::<[u8; 32]>())),
            (
                "pubKeyCredParams",
                Array::of1(&fields(&[
                    ("type", "public-key".into()),
                    ("alg", (-7).into()),
                ]))
                .into(),
            ),
            (
                "authenticatorSelection",
                fields(&[
                    ("residentKey", "required".into()),
                    ("userVerification", "preferred".into()),
                ])
                .into(),
            ),
            ("attestation", "none".into()),
        ]),
        Touch::Get { challenge, .. } => fields(&[
            ("rpId", rp_id.into()),
            ("challenge", bytes(challenge)),
            ("allowCredentials", Array::new().into()),
            ("userVerification", "preferred".into()),
        ]),
    }
}

async fn in_the_auth_window(
    touch: &Touch,
    auth_page: &str,
    auth_origin: &str,
) -> Result<Answer, Phrase> {
    let origin = this_origin()?;
    let url = format!(
        "{auth_page}#{}&cb={}",
        touch.fragment(),
        noded_client::form::url_encode(&origin)
    );
    let hearing = Hearing::from(auth_origin)?;
    let window = auth_window(&url)?;
    let answer = hearing.answer().await;
    let finished = touch.is_last() || answer.is_err();
    if finished {
        let _ = window.close();
        AUTH_WINDOW.with(|held| held.borrow_mut().take());
    }
    answer
}

fn auth_window(url: &str) -> Result<web_sys::Window, Phrase> {
    let open = AUTH_WINDOW
        .with(|held| held.borrow().clone())
        .filter(|window| !window.closed().unwrap_or(true));
    if let Some(window) = open {
        window.location().set_href(url).map_err(|_| {
            phrase(
                "The passkey window didn't move on. Try again.",
                "패스키 창이 다음으로 넘어가지 않았습니다. 다시 시도하세요.",
            )
        })?;
        return Ok(window);
    }
    let opened = crate::node::page()
        .open_with_url_and_target_and_features(
            url,
            "ducktape-passkey",
            "popup,width=480,height=720",
        )
        .ok()
        .flatten()
        .ok_or_else(|| {
            phrase(
                "The browser blocked the passkey window. Allow pop-ups for this page and try again.",
                "브라우저가 패스키 창을 막았습니다. 이 페이지의 팝업을 허용한 뒤 다시 시도하세요.",
            )
        })?;
    AUTH_WINDOW.with(|held| held.replace(Some(opened.clone())));
    Ok(opened)
}

fn auth_window_is_closed() -> bool {
    AUTH_WINDOW.with(|held| {
        let held = held.borrow();
        held.as_ref()
            .is_some_and(|window| window.closed().unwrap_or(true))
    })
}

/// A wait for the auth page: the first string message from its origin, or its window closed before one.
struct Hearing {
    heard: oneshot::Receiver<Heard>,
    on_message: Closure<dyn FnMut(web_sys::MessageEvent)>,
    on_return: Closure<dyn Fn()>,
}

/// How a wait for the auth page ends.
enum Heard {
    /// The page's own words.
    Answer(String),
    /// Its window is closed and said nothing.
    Closed,
}

impl Hearing {
    fn from(auth_origin: &str) -> Result<Hearing, Phrase> {
        let (tell, heard) = oneshot::channel();
        let mut tell = Some(tell);
        let auth_origin = auth_origin.to_owned();
        let this_origin = this_origin()?;
        let told_to = this_origin.clone();
        let on_message = Closure::<dyn FnMut(web_sys::MessageEvent)>::new(
            move |event: web_sys::MessageEvent| {
                let Some(said) = event.data().as_string() else {
                    return;
                };
                let closed = event.origin() == this_origin && said == WINDOW_CLOSED;
                let heard = match (closed, event.origin() == auth_origin) {
                    (true, _) => Heard::Closed,
                    (false, true) => Heard::Answer(said),
                    (false, false) => return,
                };
                if let Some(tell) = tell.take() {
                    let _ = tell.send(heard);
                }
            },
        );
        let on_return = Closure::<dyn Fn()>::new(move || {
            if auth_window_is_closed() {
                let after_what_it_said = &WINDOW_CLOSED.into();
                let _ = crate::node::page().post_message(after_what_it_said, &told_to);
            }
        });
        let hearing = Hearing {
            heard,
            on_message,
            on_return,
        };
        for (event, hears) in hearing.listeners() {
            crate::node::page()
                .add_event_listener_with_callback(event, hears)
                .map_err(|_| {
                    phrase(
                        "This page can't hear the passkey window.",
                        "이 페이지가 패스키 창의 응답을 들을 수 없습니다.",
                    )
                })?;
        }
        Ok(hearing)
    }

    fn listeners(&self) -> impl Iterator<Item = (&'static str, &Function)> {
        let on_return: &Function = self.on_return.as_ref().unchecked_ref();
        let on_message: &Function = self.on_message.as_ref().unchecked_ref();
        let returns = RETURNS_TO_THIS_PAGE.map(|event| (event, on_return));
        returns.into_iter().chain([("message", on_message)])
    }

    async fn answer(mut self) -> Result<Answer, Phrase> {
        let heard = (&mut self.heard).await;
        drop(self);
        let heard = heard.map_err(|_| {
            phrase(
                "The passkey window stopped answering. Try again.",
                "패스키 창이 응답을 멈췄습니다. 다시 시도하세요.",
            )
        })?;
        match heard {
            Heard::Answer(json) => Answer::of_page(&json),
            Heard::Closed => Err(refusal("AbortError")),
        }
    }
}

impl Drop for Hearing {
    fn drop(&mut self) {
        for (event, hears) in self.listeners() {
            let _ = crate::node::page().remove_event_listener_with_callback(event, hears);
        }
    }
}

fn method(on: &JsValue, name: &str) -> Result<Function, JsValue> {
    Reflect::get(on, &name.into())?.dyn_into::<Function>()
}

fn fields(pairs: &[(&str, JsValue)]) -> Object {
    let object = Object::new();
    for (name, value) in pairs {
        let _ = Reflect::set(&object, &(*name).into(), value);
    }
    object
}

fn bytes(of: &[u8]) -> JsValue {
    Uint8Array::from(of).into()
}

fn bytes_of(buffer: &JsValue) -> Vec<u8> {
    Uint8Array::new(buffer).to_vec()
}

fn refused(error: JsValue) -> Phrase {
    let name = Reflect::get(&error, &"name".into())
        .ok()
        .and_then(|name| name.as_string())
        .unwrap_or_else(|| "Error".into());
    refusal(&name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use wasm_bindgen_test::wasm_bindgen_test;

    const NOBODY: &str = "https://auth.example";

    fn comes_back_to_the_page() {
        let focus = web_sys::Event::new("focus").expect("an event");
        crate::node::page().dispatch_event(&focus).expect("heard");
    }

    #[wasm_bindgen_test]
    async fn passkeys_work_only_at_an_address_the_auth_page_lists() {
        let list = r#"data:application/json,{"origins":["https://listed.example"]}"#;
        let at = |list, origin| listed_on(list, "auth.example", origin);
        assert_eq!(at(list, "https://listed.example").await, Ok(()));
        let elsewhere = at(list, "https://node.example").await.expect_err("listed");
        let unread = at("data:text/html,none", "https://listed.example")
            .await
            .expect_err("a list read out of no list");
        assert_ne!(elsewhere, unread);
    }

    #[wasm_bindgen_test]
    async fn an_auth_window_closed_before_it_says_anything_ends_the_wait() {
        let hearing = Hearing::from(NOBODY).expect("heard");
        let window = auth_window("about:blank").expect("a window");
        comes_back_to_the_page();
        window.close().expect("closed");
        comes_back_to_the_page();
        assert_eq!(hearing.answer().await, Err(refusal("AbortError")));
    }

    #[wasm_bindgen_test]
    async fn what_the_auth_window_said_before_it_closed_is_what_is_heard() {
        let here = this_origin().expect("an origin");
        let hearing = Hearing::from(&here).expect("heard");
        let window = auth_window("about:blank").expect("a window");
        let said = r#"{"op":"get","error":"InvalidStateError"}"#;
        crate::node::page()
            .post_message(&said.into(), &here)
            .expect("said");
        window.close().expect("closed");
        comes_back_to_the_page();
        assert_eq!(hearing.answer().await, Err(refusal("InvalidStateError")));
    }
}
