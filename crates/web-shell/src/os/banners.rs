//! The browser's banners: a `Notification` per notice, raised only once the person allowed them and closed on withdraw;
//! a click goes to the host as `Signal::BannerClick`.

use ducktape_host::contract::{Banners, Inbound, Signal};
use ducktape_host::runtime::notify::{Click, Notice};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::sync::OnceLock;
use wasm_bindgen::JsCast as _;
use wasm_bindgen::closure::Closure;
use web_sys::{Notification, NotificationOptions, NotificationPermission};

static INBOUND: OnceLock<Inbound> = OnceLock::new();

struct Standing {
    chain: String,
    tag: String,
    banner: Notification,
    _clicked: Closure<dyn FnMut()>,
}

thread_local! {
    static STANDING: RefCell<HashMap<String, Standing>> = RefCell::new(HashMap::new());
}

pub fn hear(inbound: Inbound) {
    let _ = INBOUND.set(inbound);
}

pub fn permission() -> Option<NotificationPermission> {
    let page = crate::node::page();
    js_sys::Reflect::has(page.as_ref(), &"Notification".into())
        .unwrap_or(false)
        .then(Notification::permission)
}

/// Whether the page raised a banner of `chain` about `tag`, and nothing withdrew it since.
pub fn bannered(chain: &str, tag: &str) -> bool {
    STANDING.with(|standing| {
        let standing = standing.borrow();
        standing
            .values()
            .any(|kept| kept.chain == chain && kept.tag == tag)
    })
}

/// Has the browser ask the person whether notices show, and tells the registrar's device they answered.
pub fn ask() {
    let Ok(answered) = Notification::request_permission() else {
        return;
    };
    wasm_bindgen_futures::spawn_local(async move {
        let _answered = wasm_bindgen_futures::JsFuture::from(answered).await;
        crate::push::permission_moved();
    });
}

pub fn ask_on_first_gesture() {
    if permission() != Some(NotificationPermission::Default) {
        return;
    }
    let Some(document) = crate::node::page().document() else {
        return;
    };
    let asked = Cell::new(false);
    let ask = Closure::<dyn Fn()>::new(move || {
        if asked.replace(true) {
            return;
        }
        if permission() == Some(NotificationPermission::Default) {
            ask();
        }
    });
    for gesture in ["click", "keydown"] {
        let listened = document.add_event_listener_with_callback_and_bool(
            gesture,
            ask.as_ref().unchecked_ref(),
            true,
        );
        if let Err(error) = listened {
            web_sys::console::error_2(&"banners are never asked for".into(), &error);
        }
    }
    ask.forget();
}

pub struct WebBanners;

impl Banners for WebBanners {
    fn post(&self, notice: &Notice, click: Option<Click>) -> bool {
        if permission() != Some(NotificationPermission::Granted) {
            return false;
        }
        let tag = format!("{}/{}", notice.chain, notice.os_id());
        let replaced = STANDING.with(|standing| standing.borrow_mut().remove(&tag));
        if let Some(replaced) = replaced {
            replaced.banner.close();
        }
        let options = NotificationOptions::new();
        options.set_body(&notice.body);
        options.set_tag(&tag);
        let Ok(banner) = Notification::new_with_options(&notice.headline(), &options) else {
            return false;
        };
        let clicked = Closure::<dyn FnMut()>::new(move || {
            let (Some(inbound), Some(click)) = (INBOUND.get(), click.clone()) else {
                return;
            };
            inbound.send(Signal::BannerClick(click, None));
        });
        banner.set_onclick(Some(clicked.as_ref().unchecked_ref()));
        let standing = Standing {
            chain: notice.chain.clone(),
            tag: notice.tag.clone(),
            banner,
            _clicked: clicked,
        };
        STANDING.with(|kept| kept.borrow_mut().insert(tag, standing));
        crate::push::withdraw(&notice.chain, std::slice::from_ref(&notice.tag));
        true
    }

    fn withdraw(&self, chain: &str, tags: &[String]) {
        crate::push::withdraw(chain, tags);
        STANDING.with(|standing| {
            standing.borrow_mut().retain(|_, kept| {
                let withdrawn = kept.chain == chain && tags.contains(&kept.tag);
                if withdrawn {
                    kept.banner.close();
                }
                !withdrawn
            })
        });
    }
}

#[cfg(test)]
mod tests {
    use super::{STANDING, WebBanners};
    use ducktape_host::contract::Banners as _;
    use ducktape_host::runtime::notify::Notice;
    use wasm_bindgen_test::wasm_bindgen_test;
    use web_sys::{Notification, NotificationPermission};

    #[wasm_bindgen_test]
    fn a_banner_stands_until_withdrawn_once_the_person_allowed_them() {
        let notice = Notice {
            title: "A post".into(),
            body: "in chat".into(),
            tag: "post".into(),
            chain: "duckpond#tests".into(),
            ..Notice::default()
        };
        let allowed = Notification::permission() == NotificationPermission::Granted;
        web_sys::console::log_1(&format!("banners allowed in this browser: {allowed}").into());
        let standing = || STANDING.with(|standing| standing.borrow().len());
        assert_eq!(WebBanners.post(&notice, None), allowed);
        assert_eq!(standing(), usize::from(allowed));
        WebBanners.withdraw("duckpond#other", &["post".to_owned()]);
        assert_eq!(standing(), usize::from(allowed));
        WebBanners.withdraw("duckpond#tests", &["post".to_owned()]);
        assert_eq!(standing(), 0);
    }
}
