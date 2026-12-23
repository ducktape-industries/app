//! Web Push: through the service worker the page registered (`www/sw.js`), the browser's push subscription made with
//! the push relay's VAPID key once banners are allowed, handed to the registrar as this device's `web` token; a pushed
//! notice taken down with the page's own; a click heard back as its link; on an iPhone's tab, how to get pushes.

use ducktape_host::contract::{Inbound, Signal};
use ducktape_host::runtime::notify::Click;
use ducktape_host::session::Shared;
use gpui_kit::App;
use wasm_bindgen::JsCast as _;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;
use web_sys::{NotificationPermission, ServiceWorkerContainer, ServiceWorkerRegistration};

const VAPID_PUBLIC: &str =
    "BOnlxSHLhc80ehmJXC_d0XVawFVvIL6nIDiNY2kUCJ04GIIVb4guBHPEpeNvSuy2-41cKTuG29MDHaUrV_rCbN0";

const KIND: &str = "web";

pub fn follow(inbound: Inbound) {
    let Some(workers) = workers() else {
        return;
    };
    let heard =
        Closure::<dyn Fn(web_sys::MessageEvent)>::new(move |said: web_sys::MessageEvent| {
            let link = js_sys::Reflect::get(&said.data(), &"link".into()).ok();
            if let Some(link) = link.and_then(|link| link.as_string()) {
                inbound.send(Signal::BannerClick(Click::Link(link), None));
            }
        });
    workers.set_onmessage(Some(heard.as_ref().unchecked_ref()));
    heard.forget();
    subscribe_as_allowed();
}

pub fn withdraw(chain: &str, group: &str) {
    let Some(workers) = workers() else {
        return;
    };
    let (chain, group) = (chain.to_owned(), group.to_owned());
    wasm_bindgen_futures::spawn_local(async move {
        if let Err(error) = withdrawn(&workers, &chain, &group).await {
            web_sys::console::error_2(&"a pushed notice stays up".into(), &error);
        }
    });
}

fn of_network(tag: &str, chain: &str) -> bool {
    tag.strip_prefix(chain)
        .is_some_and(|rest| rest.starts_with('/'))
}

async fn withdrawn(
    workers: &ServiceWorkerContainer,
    chain: &str,
    group: &str,
) -> Result<(), JsValue> {
    let ready: ServiceWorkerRegistration = JsFuture::from(workers.ready()?).await?.unchecked_into();
    let shown = JsFuture::from(ready.get_notifications()?).await?;
    for standing in js_sys::Array::from(&shown).iter() {
        let standing: web_sys::Notification = standing.unchecked_into();
        let of = js_sys::Reflect::get(&standing.data(), &"group".into())?;
        let in_group = of.as_string().as_deref() == Some(group);
        let of_its_network = standing.tag().is_some_and(|tag| of_network(&tag, chain));
        if in_group & of_its_network {
            standing.close();
        }
    }
    Ok(())
}

pub fn subscribe_as_allowed() {
    let Some(workers) = workers() else {
        return;
    };
    match crate::os::permission() {
        Some(NotificationPermission::Granted) => {}
        Some(NotificationPermission::Denied) => {
            return ducktape_phone::os::push_token(KIND, String::new());
        }
        _ => return,
    }
    wasm_bindgen_futures::spawn_local(async move {
        match subscription(&workers).await {
            Ok(token) => ducktape_phone::os::push_token(KIND, token),
            Err(error) => web_sys::console::error_2(&"this page takes no pushes".into(), &error),
        }
    });
}

fn workers() -> Option<ServiceWorkerContainer> {
    let page = crate::node::page();
    let pushes = js_sys::Reflect::has(page.as_ref(), &"PushManager".into()).unwrap_or(false);
    let navigator = page.navigator();
    let workers =
        js_sys::Reflect::has(navigator.as_ref(), &"serviceWorker".into()).unwrap_or(false);
    (pushes & workers).then(|| navigator.service_worker())
}

async fn subscription(workers: &ServiceWorkerContainer) -> Result<String, JsValue> {
    let ready: ServiceWorkerRegistration = JsFuture::from(workers.ready()?).await?.unchecked_into();
    let manager = ready.push_manager()?;
    let kept = JsFuture::from(manager.get_subscription()?).await?;
    let subscription = match kept.is_null() {
        false => kept,
        true => {
            let options = web_sys::PushSubscriptionOptionsInit::new();
            options.set_user_visible_only(true);
            let key = server_key()?;
            options.set_application_server_key(&key);
            JsFuture::from(manager.subscribe_with_options(&options)?).await?
        }
    };
    js_sys::JSON::stringify(&subscription)?
        .as_string()
        .ok_or_else(|| "the subscription has no JSON".into())
}

fn server_key() -> Result<js_sys::Uint8Array, JsValue> {
    let standard: String = VAPID_PUBLIC
        .chars()
        .map(|said| match said {
            '-' => '+',
            '_' => '/',
            said => said,
        })
        .collect();
    let padded = format!("{standard}{}", "=".repeat((4 - standard.len() % 4) % 4));
    let binary = crate::node::page().atob(&padded)?;
    let bytes: Vec<u8> = binary.chars().map(|byte| byte as u8).collect();
    Ok(js_sys::Uint8Array::from(bytes.as_slice()))
}

pub(crate) const HOME_SCREEN: &str =
    "In Safari, tap Share, then Add to Home Screen, and open Ducktape from there.";

pub fn tell_of_the_home_screen(shared: &Shared, cx: &mut App) {
    let Some(device) = an_apple_tab() else {
        return;
    };
    let at = ducktape_host::runtime::notify::wall();
    let title = format!("Get notices on this {device}");
    ducktape_host::runtime::notify::center().lock().post_host(
        &title,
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
    use wasm_bindgen_test::wasm_bindgen_test;

    #[wasm_bindgen_test]
    fn a_pushed_notice_is_taken_down_on_its_own_network_alone() {
        assert!(super::of_network("garage#0a1b2c3d/7", "garage#0a1b2c3d"));
        assert!(!super::of_network("studio#0a1b2c3d/7", "garage#0a1b2c3d"));
        assert!(!super::of_network("garage#0a1b2c3d4/7", "garage#0a1b2c3d"));
    }
}
