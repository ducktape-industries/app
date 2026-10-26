//! The page: gpui on the web platform and the desk started on the browser's services and view runner, connected to
//! the node; a page that holds no account starts signing in by a code another device approves.

use ducktape_host::contract::{Boot, Inbound, Signal};
use ducktape_host::session::{AccountStep, Screen, Shared};
use gpui_kit::{App, AppLifecyclePhase, Application, ApplicationHandle};
use std::borrow::Cow;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use wasm_bindgen::JsCast as _;
use wasm_bindgen::prelude::*;

const WEB_SYSTEM_UI_FACE: &[u8] = include_bytes!("../../../assets/fonts/IBMPlexSans-Regular.ttf");

thread_local! {
    static APP: RefCell<Option<ApplicationHandle>> = const { RefCell::new(None) };
}

#[cfg_attr(not(test), wasm_bindgen(start))]
pub fn run() {
    draw_panics_on_the_page();
    wasm_bindgen_futures::spawn_local(boot());
}

fn draw_panics_on_the_page() {
    console_error_panic_hook::set_once();
    let logged = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |said| {
        logged(said);
        show_stopped(&said.to_string());
    }));
}

fn show_stopped(said: &str) {
    let Some(document) = crate::node::page().document() else {
        return;
    };
    let Ok(note) = document.create_element("pre") else {
        return;
    };
    note.set_id("stopped");
    note.set_text_content(Some(&format!(
        "The page stopped: {said}\nReload to start again."
    )));
    let _ = note.set_attribute("style", STOPPED_STYLE);
    if let Some(body) = document.body() {
        let _ = body.append_child(&note);
    }
}

const STOPPED_STYLE: &str = "position: fixed; left: 0; right: 0; bottom: 0; margin: 0; padding: 12px; max-height: 50vh; overflow: auto; white-space: pre-wrap; background: #fff3f3; color: #7a0000; font: 12px ui-monospace, monospace; z-index: 1;";

fn renderer() -> gpui_kit::web::WebBackendPreference {
    let search = crate::node::page().location().search().unwrap_or_default();
    let asked = web_sys::UrlSearchParams::new_with_str(&search)
        .ok()
        .and_then(|params| params.get("renderer"));
    match asked.as_deref() {
        Some("webgl") => gpui_kit::web::WebBackendPreference::WebGl,
        Some("webgpu") => gpui_kit::web::WebBackendPreference::WebGpu,
        _ => gpui_kit::web::WebBackendPreference::Auto,
    }
}

async fn boot() {
    let node = crate::node::choose().await;
    let disk = kept_files().await;
    let path = crate::node::page()
        .location()
        .pathname()
        .unwrap_or_default();
    gpui_kit::platform::web_init();
    let platform = Rc::new(
        gpui_kit::web::WebPlatform::new_with_backend_and_font_fallback(
            false,
            renderer(),
            gpui_kit::web::CanvasFontFallback::EmojiAndCjk,
        ),
    );
    let http = Arc::new(platform.fetch_http_client());
    let application = Application::with_platform(platform).with_http_client(http);
    let application = match crate::os::touch_is_the_primary_pointer() {
        true => application.with_assets(ducktape_phone::assets::PhoneAssets(Box::new(
            crate::icons::PageIcons,
        ))),
        false => application.with_assets(crate::icons::PageIcons),
    };
    let handle = application.run_embedded(move |cx: &mut App| launch(node, path, disk, cx));
    APP.with(|app| *app.borrow_mut() = Some(handle));
}

async fn kept_files() -> crate::os::disk::WebDisk {
    let loaded = match crate::idb::open().await {
        Ok(()) => crate::os::disk::WebDisk::load().await,
        Err(error) => Err(error),
    };
    loaded.unwrap_or_else(|error| {
        web_sys::console::error_2(&"this browser's kept files did not load".into(), &error);
        crate::os::disk::WebDisk::default()
    })
}

fn follow_visibility(inbound: Inbound) {
    let Some(document) = crate::node::page().document() else {
        return;
    };
    let watched = document.clone();
    let changed = Closure::<dyn Fn()>::new(move || {
        let phase = match watched.visibility_state() {
            web_sys::VisibilityState::Hidden => AppLifecyclePhase::Background,
            _ => AppLifecyclePhase::Foreground,
        };
        inbound.send(Signal::Lifecycle(phase));
    });
    let followed = document
        .add_event_listener_with_callback("visibilitychange", changed.as_ref().unchecked_ref());
    if let Err(error) = followed {
        web_sys::console::error_2(&"the page's visibility is not followed".into(), &error);
    }
    changed.forget();
}

fn launch(node: String, path: String, disk: crate::os::disk::WebDisk, cx: &mut App) {
    gpui_kit::init(cx);
    let faces = ducktape_host::fonts::BUNDLED_FACES
        .iter()
        .copied()
        .chain([WEB_SYSTEM_UI_FACE])
        .map(Cow::Borrowed)
        .collect();
    if let Err(error) = cx.text_system().add_fonts(faces) {
        web_sys::console::error_1(
            &format!("the bundled faces could not be registered: {error}").into(),
        );
    }
    ducktape_host::theme::configure_native_theme(cx);
    let boot = Boot {
        os: Arc::new(crate::os::WebOs::new(disk)),
        runner: Arc::new(ducktape_host_web::WebRunner::new()),
        open: |_, _| {},
    };
    let (shared, inbound) = match crate::os::touch_is_the_primary_pointer() {
        true => {
            let started = ducktape_phone::shell::started(boot.os, boot.runner, Some(node), cx);
            ducktape_phone::shell::open_window(cx);
            opened_by(&path)
                .into_iter()
                .for_each(ducktape_phone::os::link);
            started
        }
        false => ducktape_app::desk(boot, node, opened_by(&path), cx),
    };
    crate::os::hear(inbound.clone());
    follow_visibility(inbound);
    let (by_account, by_screen) = (shared.clone(), shared.clone());
    cx.observe(&shared.account, move |_, cx| {
        sign_in_by_code(&by_account, cx)
    })
    .detach();
    cx.observe(&shared.screen, move |_, cx| sign_in_by_code(&by_screen, cx))
        .detach();
    cx.activate(true);
}

fn opened_by(path: &str) -> Vec<String> {
    match path.trim_matches('/') {
        "" => Vec::new(),
        path => vec![format!("duck://{path}")],
    }
}

fn sign_in_by_code(shared: &Shared, cx: &mut App) {
    let account = shared.account.read(cx).get();
    let holds_no_account = account.account == Some(None);
    let nothing_under_way =
        account.link_code.is_empty() && !account.busy && account.error.is_empty();
    let on_the_account_step = *shared.screen.read(cx).get()
        == (Screen::Account {
            step: AccountStep::Name,
        });
    let starts_the_link = holds_no_account && nothing_under_way && on_the_account_step;
    if starts_the_link {
        let account = shared.account.clone();
        cx.defer(move |cx| account.update(cx, |account, cx| account.link_start(cx)));
    }
}

#[cfg(test)]
mod tests {
    use wasm_bindgen::JsCast as _;
    use wasm_bindgen::prelude::Closure;
    use wasm_bindgen_test::wasm_bindgen_test;

    #[wasm_bindgen_test]
    fn a_stopped_page_says_why_on_screen() {
        super::show_stopped("panicked at crates/x.rs:1:1:\nboom");
        let document = crate::node::page().document().expect("a document");
        let note = document
            .get_element_by_id("stopped")
            .expect("the note is drawn");
        let said = note.text_content().unwrap_or_default();
        assert!(
            said.starts_with("The page stopped: panicked at crates/x.rs:1:1:"),
            "{said}"
        );
        assert!(said.ends_with("Reload to start again."), "{said}");
        note.remove();
    }

    #[wasm_bindgen_test]
    async fn a_page_opened_from_the_app_gets_no_hold_on_it() {
        let channel = web_sys::BroadcastChannel::new("a-page-opened-from-the-app").unwrap();
        let (told, heard) = futures::channel::oneshot::channel::<Option<bool>>();
        let told = std::cell::Cell::new(Some(told));
        let hear =
            Closure::<dyn Fn(web_sys::MessageEvent)>::new(move |said: web_sys::MessageEvent| {
                if let Some(told) = told.take() {
                    let _ = told.send(said.data().as_bool());
                }
            });
        channel.set_onmessage(Some(hear.as_ref().unchecked_ref()));
        let page = "<script>new BroadcastChannel('a-page-opened-from-the-app').postMessage(window.opener === null)</script>";
        let kind = web_sys::BlobPropertyBag::new();
        kind.set_type("text/html");
        let blob = web_sys::Blob::new_with_str_sequence_and_options(
            &js_sys::Array::of1(&page.into()),
            &kind,
        )
        .unwrap();
        let url = web_sys::Url::create_object_url_with_blob(&blob).unwrap();
        crate::os::open_in_a_tab_of_its_own(&url);
        let without_an_opener = heard.await.unwrap();
        channel.close();
        assert_eq!(
            without_an_opener,
            Some(true),
            "the opened page could reach the app's tab"
        );
    }

    #[wasm_bindgen_test]
    fn the_platforms_own_panic_hook_never_replaces_the_one_that_draws_a_stop() {
        let runners = std::panic::take_hook();
        super::draw_panics_on_the_page();
        let ours = std::panic::take_hook();
        let installed = std::ptr::from_ref(&*ours);
        std::panic::set_hook(ours);
        gpui_kit::platform::web_init();
        let after = std::panic::take_hook();
        let kept = std::ptr::eq(installed, std::ptr::from_ref(&*after));
        std::panic::set_hook(runners);
        assert!(
            kept,
            "the platform's start replaced the hook that draws a stop"
        );
    }
}
