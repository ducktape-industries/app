//! The browser's passkey touch: WebAuthn in this page on the auth page's RP ID where the browser takes a related
//! origin, else the auth page in a window of its own, which answers this page's origin by `postMessage`.

use ducktape_host::backend::passkey::{Answer, Touch, refusal};
use ducktape_host::contract::Passkeys;
use ducktape_host::locale::{Phrase, phrase};
use futures::channel::oneshot;
use js_sys::{Array, Function, Object, Promise, Reflect, Uint8Array};
use std::cell::RefCell;
use wasm_bindgen::{JsCast as _, JsValue, closure::Closure};
use wasm_bindgen_futures::JsFuture;

thread_local! {
    static AUTH_WINDOW: RefCell<Option<web_sys::Window>> = const { RefCell::new(None) };
}

/// The browser's passkeys.
pub struct WebPasskeys;

impl Passkeys for WebPasskeys {
    fn touch(&self, touch: Touch) -> rt::Fut<'static, Result<Answer, Phrase>> {
        Box::pin(async move {
            let auth_page = ducktape_host::backend::auth_page();
            let auth = web_sys::Url::new(&auth_page).map_err(|_| {
                phrase(
                    format!("{auth_page} isn't an address passkeys can use."),
                    format!("{auth_page}은(는) 패스키를 쓸 수 있는 주소가 아닙니다."),
                )
            })?;
            match takes_related_origins().await {
                true => in_this_page(&touch, &auth.hostname()).await,
                false => in_the_auth_window(&touch, &auth_page, &auth.origin()).await,
            }
        })
    }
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
    let origin = crate::node::page().location().origin().map_err(|_| {
        phrase(
            "This page has no origin for the passkey to answer.",
            "이 페이지에는 패스키가 응답할 origin이 없습니다.",
        )
    })?;
    let url = format!(
        "{auth_page}#{}&cb={}",
        touch.fragment(),
        noded_client::relay::url_encode(&origin)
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

/// A wait for the auth page's answer: the first string message from its origin.
struct Hearing {
    answered: oneshot::Receiver<String>,
    on_message: Closure<dyn FnMut(web_sys::MessageEvent)>,
}

impl Hearing {
    fn from(auth_origin: &str) -> Result<Hearing, Phrase> {
        let (answer, answered) = oneshot::channel();
        let mut answer = Some(answer);
        let auth_origin = auth_origin.to_owned();
        let on_message = Closure::<dyn FnMut(web_sys::MessageEvent)>::new(
            move |event: web_sys::MessageEvent| {
                let from_the_auth_page = event.origin() == auth_origin;
                let heard = event.data().as_string().filter(|_| from_the_auth_page);
                let Some(json) = heard else {
                    return;
                };
                if let Some(answer) = answer.take() {
                    let _ = answer.send(json);
                }
            },
        );
        crate::node::page()
            .add_event_listener_with_callback("message", on_message.as_ref().unchecked_ref())
            .map_err(|_| {
                phrase(
                    "This page can't hear the passkey window.",
                    "이 페이지가 패스키 창의 응답을 들을 수 없습니다.",
                )
            })?;
        Ok(Hearing {
            answered,
            on_message,
        })
    }

    async fn answer(mut self) -> Result<Answer, Phrase> {
        let heard = (&mut self.answered).await;
        drop(self);
        let json = heard.map_err(|_| {
            phrase(
                "The passkey window stopped answering. Try again.",
                "패스키 창이 응답을 멈췄습니다. 다시 시도하세요.",
            )
        })?;
        Answer::of_page(&json)
    }
}

impl Drop for Hearing {
    fn drop(&mut self) {
        let _ = crate::node::page().remove_event_listener_with_callback(
            "message",
            self.on_message.as_ref().unchecked_ref(),
        );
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
