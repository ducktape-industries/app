//! This page as the registrar's device (`push::Device`): Web Push through a push worker (`www/push.js`) registered for
//! each relay's web key, since a browser's subscription is bound to the key it was made with; what those workers showed
//! taken down with the page's own banners; a pressed one's link; on an iPhone's tab, how to get pushes.

use ducktape_host::contract::{Inbound, Signal};
use ducktape_host::locale::Phrase;
use ducktape_host::runtime::notify::Click;
use ducktape_host::session::Shared;
use gpui_kit::App;
use noded_client::hex::hex_encode;
use push::{Address, Allowed, Change, Device, Items, Kept, Kind, RelayAt, Woken};
use std::sync::{Arc, OnceLock};
use wasm_bindgen::JsCast as _;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;
use web_sys::{
    Notification, NotificationPermission, PushEncryptionKeyName, PushSubscription,
    ServiceWorkerContainer, ServiceWorkerRegistration, ServiceWorkerState,
};

pub struct Browser;

impl Device for Browser {
    fn kind(&self) -> Kind {
        Kind::Browser
    }

    fn address(&self, relay: RelayAt) -> rt::Fut<'static, Option<Address>> {
        Box::pin(async move {
            let workers = workers()?;
            let allowed = crate::os::permission() == Some(NotificationPermission::Granted);
            let key = relay.web.filter(|_| allowed)?;
            match subscribed(&workers, &key).await {
                Ok(address) => Some(address),
                Err(error) => {
                    web_sys::console::error_2(&"this page takes no pushes".into(), &error);
                    None
                }
            }
        })
    }

    /// Yes too where the browser has no notices to allow: there it has no address either.
    fn allowed(&self) -> Allowed {
        match crate::os::permission() {
            Some(NotificationPermission::Denied) => Allowed::No,
            Some(NotificationPermission::Default) => Allowed::Unasked,
            _ => Allowed::Yes,
        }
    }

    fn moved(&self) -> async_channel::Receiver<()> {
        moves().1.clone()
    }

    fn items(&self) -> Option<Kept> {
        Some(Arc::new(push::Secrets))
    }

    fn reads_unwoken(&self) -> bool {
        false
    }

    fn show(&self, woken: Woken) {
        let Some(workers) = workers() else {
            return;
        };
        wasm_bindgen_futures::spawn_local(async move {
            if let Err(error) = shown_again(&workers, &woken).await {
                web_sys::console::error_2(&"a pushed notice keeps its first words".into(), &error);
            }
        });
    }

    /// None once the person said no: a browser lets no page ask again, or open its settings.
    fn allow(&self) -> Option<Box<dyn Fn()>> {
        let unasked = self.allowed() == Allowed::Unasked;
        unasked.then(|| Box::new(ask) as Box<dyn Fn()>)
    }
}

type Moves = (async_channel::Sender<()>, async_channel::Receiver<()>);

/// A page opened by a link that only reads: no push comes to it, and what this browser keeps for the pushes of a person
/// who has an account in it is neither read nor changed.
pub struct Unreached;

impl Device for Unreached {
    fn kind(&self) -> Kind {
        Kind::Browser
    }

    fn address(&self, _: RelayAt) -> rt::Fut<'static, Option<Address>> {
        Box::pin(std::future::ready(None))
    }

    fn allowed(&self) -> Allowed {
        Allowed::Yes
    }

    fn moved(&self) -> async_channel::Receiver<()> {
        moves().1.clone()
    }

    fn items(&self) -> Option<Kept> {
        Some(Arc::new(NothingKept))
    }

    fn reads_unwoken(&self) -> bool {
        false
    }

    fn show(&self, _: Woken) {}

    fn allow(&self) -> Option<Box<dyn Fn()>> {
        None
    }
}

struct NothingKept;

impl Items for NothingKept {
    fn get<'a>(&'a self, _: &'a str) -> rt::Fut<'a, Result<Option<Vec<u8>>, Phrase>> {
        Box::pin(std::future::ready(Ok(None)))
    }

    fn change<'a>(&'a self, _: &'a str, _: Change<'a>) -> rt::Fut<'a, Result<(), Phrase>> {
        Box::pin(std::future::ready(Ok(())))
    }
}

fn moves() -> &'static Moves {
    static MOVES: OnceLock<Moves> = OnceLock::new();
    MOVES.get_or_init(|| async_channel::bounded(1))
}

#[expect(
    clippy::disallowed_methods,
    reason = "the press that asked for this question and nothing else"
)]
fn ask() {
    let Ok(answered) = Notification::request_permission() else {
        return;
    };
    wasm_bindgen_futures::spawn_local(async move {
        let _answered = JsFuture::from(answered).await;
        moves().0.try_send(()).ok();
    });
}

/// Hears what the push workers say to this page: the link of a pressed notice, and what one showed, which goes where
/// this page bannered it itself.
pub fn follow(inbound: Inbound) {
    let Some(workers) = workers() else {
        return;
    };
    let heard =
        Closure::<dyn Fn(web_sys::MessageEvent)>::new(move |said: web_sys::MessageEvent| {
            let said = said.data();
            if let Some(link) = text(&said, "link") {
                inbound.send(Signal::BannerClick(Click::Link(link), None));
            }
            if let (Some(chain), Some(tag)) = (text(&said, "chain"), text(&said, "tag"))
                && crate::os::bannered(&chain, &tag)
            {
                withdraw(&chain, &[tag]);
            }
        });
    workers.set_onmessage(Some(heard.as_ref().unchecked_ref()));
    heard.forget();
}

/// Takes down what a push worker showed of `chain` about any of `tags`, each a notice's own or its place's.
pub fn withdraw(chain: &str, tags: &[String]) {
    let Some(workers) = workers() else {
        return;
    };
    let (chain, tags) = (chain.to_owned(), tags.to_vec());
    wasm_bindgen_futures::spawn_local(async move {
        if let Err(error) = withdrawn(&workers, &chain, &tags).await {
            web_sys::console::error_2(&"a pushed notice stays up".into(), &error);
        }
    });
}

async fn withdrawn(
    workers: &ServiceWorkerContainer,
    chain: &str,
    tags: &[String],
) -> Result<(), JsValue> {
    for registered in registrations(workers).await? {
        let shown = JsFuture::from(registered.get_notifications()?).await?;
        for standing in js_sys::Array::from(&shown).iter() {
            let standing: Notification = standing.unchecked_into();
            if is_about(&standing.data(), chain, tags) {
                standing.close();
            }
        }
    }
    Ok(())
}

fn is_about(shown: &JsValue, chain: &str, tags: &[String]) -> bool {
    let named = |name: &str| text(shown, name).is_some_and(|value| tags.contains(&value));
    text(shown, "chain").as_deref() == Some(chain) && (named("tag") || named("group"))
}

fn text(of: &JsValue, name: &str) -> Option<String> {
    let value = js_sys::Reflect::get(of, &name.into()).ok()?;
    value.as_string().filter(|text| !text.is_empty())
}

async fn registrations(
    workers: &ServiceWorkerContainer,
) -> Result<Vec<ServiceWorkerRegistration>, JsValue> {
    let all = JsFuture::from(workers.get_registrations()).await?;
    let all = js_sys::Array::from(&all);
    Ok(all.iter().map(JsCast::unchecked_into).collect())
}

/// Hands `woken` to the workers, of which the one that showed its first words shows it in their place.
async fn shown_again(workers: &ServiceWorkerContainer, woken: &Woken) -> Result<(), JsValue> {
    let said = serde_json::to_string(woken).map_err(|error| error.to_string())?;
    let said = js_sys::JSON::parse(&said)?;
    for registered in registrations(workers).await? {
        if let Some(worker) = registered.active() {
            worker.post_message(&said)?;
        }
    }
    Ok(())
}

fn workers() -> Option<ServiceWorkerContainer> {
    let page = crate::node::page();
    let pushes = js_sys::Reflect::has(page.as_ref(), &"PushManager".into()).unwrap_or(false);
    let navigator = page.navigator();
    let workers =
        js_sys::Reflect::has(navigator.as_ref(), &"serviceWorker".into()).unwrap_or(false);
    (pushes & workers).then(|| navigator.service_worker())
}

/// Where the relay whose web key is `key` reaches this browser: the subscription its own worker holds, made if none.
async fn subscribed(workers: &ServiceWorkerContainer, key: &[u8]) -> Result<Address, JsValue> {
    let options = web_sys::RegistrationOptions::new();
    let page = crate::page::PAGE_PATH;
    options.set_scope(&format!("{page}/push/{}/", hex_encode(key)));
    let registering = workers.register_with_options(&format!("{page}/push.js"), &options);
    let registered: ServiceWorkerRegistration = JsFuture::from(registering).await?.unchecked_into();
    active(&registered).await?;
    let manager = registered.push_manager()?;
    let kept = JsFuture::from(manager.get_subscription()?).await?;
    let subscription: PushSubscription = match kept.is_null() {
        false => kept,
        true => {
            let options = web_sys::PushSubscriptionOptionsInit::new();
            options.set_user_visible_only(true);
            options.set_application_server_key(&js_sys::Uint8Array::from(key));
            JsFuture::from(manager.subscribe_with_options(&options)?).await?
        }
    }
    .unchecked_into();
    let sealed_to = |name| {
        let key = subscription.get_key(name)?;
        let key = key.ok_or("the browser gave its subscription no key")?;
        Ok::<_, JsValue>(js_sys::Uint8Array::new(&key).to_vec())
    };
    Ok(Address::Web {
        endpoint: subscription.endpoint(),
        p256dh: sealed_to(PushEncryptionKeyName::P256dh)?,
        auth: sealed_to(PushEncryptionKeyName::Auth)?,
    })
}

/// Waits until the worker of `registered` runs: a browser subscribes through no other.
async fn active(registered: &ServiceWorkerRegistration) -> Result<(), JsValue> {
    if registered.active().is_some() {
        return Ok(());
    }
    let coming = registered.installing().or_else(|| registered.waiting());
    let coming = coming.ok_or("the push worker is not registered")?;
    let runs = js_sys::Promise::new(&mut |resolve, reject| {
        let watched = coming.clone();
        let moved = Closure::<dyn Fn()>::new(move || {
            let told = match watched.state() {
                ServiceWorkerState::Activated => resolve.call0(&JsValue::NULL),
                ServiceWorkerState::Redundant => {
                    reject.call1(&JsValue::NULL, &"the push worker did not install".into())
                }
                _ => return,
            };
            if let Err(error) = told {
                web_sys::console::error_1(&error);
            }
        });
        coming.set_onstatechange(Some(moved.as_ref().unchecked_ref()));
        moved.forget();
    });
    JsFuture::from(runs).await.map(drop)
}

pub(crate) const HOME_SCREEN: Phrase = crate::sentences::in_safari_tap_share_then;

pub fn tell_of_the_home_screen(shared: &Shared, cx: &mut App) {
    let Some(device) = an_apple_tab() else {
        return;
    };
    let at = ducktape_host::runtime::notify::wall();
    let title = phrase!(get_notices_on_this_device, device);
    ducktape_host::runtime::notify::center().lock().post_host(
        title,
        HOME_SCREEN,
        "home-screen",
        at,
    );
    shared
        .notifications
        .update(cx, |notifications, cx| notifications.refresh(cx));
}

fn an_apple_tab() -> Option<&'static str> {
    let page = crate::node::page();
    let navigator = page.navigator();
    let agent = navigator.user_agent().ok()?;
    let pad =
        agent.contains("iPad") || agent.contains("Macintosh") && navigator.max_touch_points() > 1;
    let device = match (agent.contains("iPhone"), pad) {
        (true, _) => "iPhone",
        (false, true) => "iPad",
        (false, false) => return None,
    };
    let installed = page
        .match_media("(display-mode: standalone)")
        .ok()
        .flatten()
        .is_some_and(|query| query.matches());
    (!installed).then_some(device)
}

#[cfg(test)]
mod tests {
    use wasm_bindgen::JsValue;
    use wasm_bindgen_test::wasm_bindgen_test;

    fn shown(said: &str) -> JsValue {
        js_sys::JSON::parse(said).expect("JSON")
    }

    #[wasm_bindgen_test]
    fn one_network_s_withdrawal_takes_down_its_own_notice_or_its_place_s() {
        let pushed = shown(
            r#"{"chain":"net#1","tag":"chat/message/7","group":"chat/room","id":"net#1/61"}"#,
        );
        let about = |shown: &JsValue, chain: &str, tags: &[&str]| {
            let tags: Vec<String> = tags.iter().map(|tag| (*tag).to_owned()).collect();
            super::is_about(shown, chain, &tags)
        };
        assert!(about(&pushed, "net#1", &["chat/message/7"]));
        assert!(about(&pushed, "net#1", &["chat/message/8", "chat/room"]));
        assert!(!about(
            &pushed,
            "net#1",
            &["chat/message/8", "chat/message/9"]
        ));
        assert!(!about(&pushed, "other#2", &["chat/message/7"]));
        let ring = shown(r#"{"chain":"net#1","tag":"","group":"","id":"net#1/62"}"#);
        assert!(!about(&ring, "net#1", &[""]));
        assert!(!about(&JsValue::NULL, "net#1", &["chat/room"]));
    }
}
