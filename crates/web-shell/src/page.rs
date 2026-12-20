//! The page: gpui on the web platform and the desk started on the browser's services and view runner, connected to
//! the node; a page that holds no account shows the launcher's account step, where one is created or this browser is linked.
//! Its service worker (`www/sw.js`), which feeds videos and takes pushes, is registered as the page starts.

use ducktape_host::contract::{Boot, Inbound, OsServices, Signal};
use ducktape_host::session::Shared;
use gpui_kit::{App, AppLifecyclePhase, Application, ApplicationHandle};
use std::borrow::Cow;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use wasm_bindgen::JsCast as _;
use wasm_bindgen::prelude::*;

const WEB_SYSTEM_UI_FACE: &[u8] = include_bytes!("../../../assets/fonts/IBMPlexSans-Regular.ttf");

pub(crate) const PAGE_PATH: &str = "/app";

thread_local! {
    static APP: RefCell<Option<ApplicationHandle>> = const { RefCell::new(None) };
}

#[cfg_attr(not(test), wasm_bindgen(start))]
pub fn run() {
    if web_sys::window().is_none() {
        return;
    }
    draw_panics_on_the_page();
    register_the_worker();
    wasm_bindgen_futures::spawn_local(boot());
}

fn register_the_worker() {
    let navigator = crate::node::page().navigator();
    let workers =
        js_sys::Reflect::has(navigator.as_ref(), &"serviceWorker".into()).unwrap_or(false);
    if !workers {
        return;
    }
    let registering = navigator
        .service_worker()
        .register(&format!("{PAGE_PATH}/sw.js"));
    wasm_bindgen_futures::spawn_local(async move {
        if let Err(error) = wasm_bindgen_futures::JsFuture::from(registering).await {
            web_sys::console::error_2(
                &"the page's service worker is not registered".into(),
                &error,
            );
        }
    });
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
    end_the_loading();
    let Some(document) = crate::node::page().document() else {
        return;
    };
    let Ok(note) = document.create_element("pre") else {
        return;
    };
    note.set_id("stopped");
    note.set_text_content(Some(&crate::document::stop_note(
        &browser_languages(),
        said,
    )));
    if let Some(body) = document.body() {
        let _ = body.append_child(&note);
    }
}

fn browser_languages() -> Vec<String> {
    crate::node::page()
        .navigator()
        .languages()
        .iter()
        .filter_map(|tag| tag.as_string())
        .collect()
}

fn end_the_loading() {
    let loading = crate::node::page()
        .document()
        .and_then(|document| document.get_element_by_id("loading"));
    if let Some(loading) = loading {
        loading.remove();
    }
}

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
    let setup = crate::node::setup_asked();
    let node = match setup {
        Some(_) => Some(crate::node::origin()),
        None => crate::node::served().await,
    };
    let disk = kept_files().await;
    let secrets = kept_secrets().await;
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
    platform.on_graphics_unavailable(|error| show_stopped(&format!("{error:#}")));
    let http = Arc::new(platform.fetch_http_client());
    let application = Application::with_platform(platform).with_http_client(http);
    let application = match crate::os::touch_is_the_primary_pointer() {
        true => application.with_assets(ducktape_phone::assets::PhoneAssets(Box::new(
            crate::icons::PageIcons,
        ))),
        false => application.with_assets(crate::icons::PageIcons),
    };
    let handle =
        application.run_embedded(move |cx: &mut App| launch(node, path, disk, secrets, setup, cx));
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

async fn kept_secrets() -> Option<crate::os::secrets::WebSecrets> {
    let loaded = crate::os::secrets::WebSecrets::load().await;
    loaded
        .inspect_err(|error| {
            web_sys::console::error_2(
                &"this browser's secrets did not load, so it keeps none".into(),
                error,
            );
        })
        .ok()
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

fn launch(
    node: Option<String>,
    path: String,
    disk: crate::os::disk::WebDisk,
    secrets: Option<crate::os::secrets::WebSecrets>,
    setup: Option<String>,
    cx: &mut App,
) {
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
    let os: Arc<dyn OsServices> = Arc::new(crate::os::WebOs::new(disk, secrets));
    ducktape_host::contract::install(os.clone());
    let links = opened_by(&path);
    let node = node.or_else(|| {
        crate::node::reached_before(&links, &ducktape_host::backend::recent_endpoints())
    });
    crate::node::boot_on(node.clone());
    let boot = Boot {
        os,
        runner: Arc::new(ducktape_host_web::WebRunner::new()),
        open: |_, _| {},
    };
    let (shared, inbound) = match crate::os::touch_is_the_primary_pointer() {
        true => {
            let started = ducktape_phone::shell::started(boot.os, boot.runner, node, cx);
            ducktape_phone::shell::open_window(cx);
            links.into_iter().for_each(ducktape_phone::os::link);
            started
        }
        false => {
            let opened = ducktape_app::desk(boot, node.clone(), links, cx);
            if let (Some(code), Some(node)) = (setup, node) {
                set_up_by_the_link(&opened.0, node, code, cx);
            }
            let registrar = ducktape_phone::push::Registrar::start(opened.0.clone(), cx);
            cx.set_global(Registered {
                _registrar: registrar,
            });
            opened
        }
    };
    crate::os::hear(inbound.clone());
    crate::os::ask_on_first_gesture();
    crate::push::follow(inbound.clone());
    follow_visibility(inbound);
    crate::push::tell_of_the_home_screen(&shared, cx);
    crate::update::follow(shared, cx);
    cx.activate(true);
    end_the_loading();
}

struct Registered {
    _registrar: gpui_kit::Entity<ducktape_phone::push::Registrar>,
}

impl gpui_kit::Global for Registered {}

fn set_up_by_the_link(shared: &Shared, node: String, code: String, cx: &mut App) {
    shared
        .net
        .founding
        .update(cx, |founding, cx| founding.attach(node, code, cx));
}

pub(crate) fn page_of(address: &str) -> String {
    let shown = address.strip_prefix("duck://").unwrap_or(address);
    format!("{PAGE_PATH}/{shown}")
}

fn opened_by(path: &str) -> Vec<String> {
    let under_the_page = path
        .strip_prefix(PAGE_PATH)
        .filter(|link| link.is_empty() || link.starts_with('/'));
    match under_the_page.unwrap_or(path).trim_matches('/') {
        "" => Vec::new(),
        address if address.starts_with(ducktape_app::ADDRESS_SCHEME) => vec![address.to_owned()],
        link => vec![format!("duck://{link}")],
    }
}

#[cfg(test)]
mod tests {
    use wasm_bindgen::JsCast as _;
    use wasm_bindgen::prelude::Closure;
    use wasm_bindgen_test::wasm_bindgen_test;

    #[wasm_bindgen_test]
    fn the_path_after_app_is_the_duck_link_it_opens() {
        assert_eq!(
            super::opened_by("/app/duckpond-725bcad1/chat/room/7"),
            vec!["duck://duckpond-725bcad1/chat/room/7".to_owned()]
        );
        assert!(super::opened_by("/app").is_empty());
        assert!(super::opened_by("/app/").is_empty());
        assert!(super::opened_by("/").is_empty());
        assert_eq!(
            super::opened_by("/apple-7/chat"),
            vec!["duck://apple-7/chat".to_owned()]
        );
    }

    #[wasm_bindgen_test]
    fn a_windows_page_opens_its_address_again() {
        for address in [
            "duck://duckpond-725bcad1/chat/room/7",
            "ducktape:settings/notifications",
        ] {
            assert_eq!(
                super::opened_by(&super::page_of(address)),
                vec![address.to_owned()]
            );
        }
    }

    #[wasm_bindgen_test]
    fn a_stopped_page_says_why_on_screen() {
        super::show_stopped("panicked at crates/x.rs:1:1:\nboom");
        let document = crate::node::page().document().expect("a document");
        let note = document
            .get_element_by_id("stopped")
            .expect("the note is drawn");
        let said = note.text_content().unwrap_or_default();
        assert_eq!(
            said,
            crate::document::stop_note(
                &super::browser_languages(),
                "panicked at crates/x.rs:1:1:\nboom"
            )
        );
        note.remove();
    }

    #[wasm_bindgen_test]
    fn a_stop_takes_the_place_of_the_loading() {
        let document = crate::node::page().document().expect("a document");
        let loading = document.create_element("div").expect("an element");
        loading.set_id("loading");
        document
            .body()
            .expect("a body")
            .append_child(&loading)
            .expect("the loading is drawn");
        super::show_stopped("panicked at crates/x.rs:1:1:\nboom");
        assert!(
            document.get_element_by_id("loading").is_none(),
            "the loading still shows beside the stop"
        );
        document
            .get_element_by_id("stopped")
            .expect("the note is drawn")
            .remove();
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
