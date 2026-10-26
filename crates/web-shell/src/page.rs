//! The page: gpui on the web platform, the host started on the browser's services and view runner, connected to the
//! node, and the opened program's seat drawn under a banner that says what sign-in waits on.

use crate::link::Opened;
use ducktape_host::contract::{Boot, Inbound, Signal};
use ducktape_host::runtime::Placed;
use ducktape_host::session::{AccountStep, Place, Screen, SeatsEvent, Shared};
use futures::StreamExt as _;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{
    App, AppContext as _, AppLifecyclePhase, Application, ApplicationHandle, AsyncApp, Context,
    IntoElement, ParentElement as _, Render, Styled as _, Subscription, Window, WindowOptions, div,
    px,
};
use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::Arc;
use wasm_bindgen::JsCast as _;
use wasm_bindgen::prelude::*;

const INSTANCE: u64 = 1;
const BANNER_HEIGHT: f32 = 28.;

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
    let opened = crate::link::from_path(&path);
    gpui_kit::platform::web_init();
    let platform = Rc::new(
        gpui_kit::web::WebPlatform::new_with_backend_and_font_fallback(
            false,
            renderer(),
            gpui_kit::web::CanvasFontFallback::EmojiAndCjk,
        ),
    );
    let http = Arc::new(platform.fetch_http_client());
    let handle = Application::with_platform(platform)
        .with_http_client(http)
        .run_embedded(move |cx: &mut App| launch(node, opened, disk, cx));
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

fn open_clicked(opened: ducktape_host::runtime::notify::Opened, _activation: Option<String>) {
    if let ducktape_host::runtime::notify::Opened::Link(link) = opened {
        crate::link::open(&link);
    }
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

fn launch(node: String, opened: Opened, disk: crate::os::disk::WebDisk, cx: &mut App) {
    gpui_kit::init(cx);
    let faces = ducktape_host::fonts::BUNDLED_FACES
        .iter()
        .copied()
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
        open: open_clicked,
    };
    let (host, inbound) = ducktape_host::start::start(boot, cx);
    crate::os::hear(inbound.clone());
    follow_visibility(inbound);
    host.shared
        .session
        .update(cx, |session, cx| session.connect(node, cx));
    let program: &'static str = Box::leak(opened.program.into_boxed_str());
    if let Some(route) = opened.route {
        ducktape_host::runtime::route_to(&host.shared.net.network, program, INSTANCE, route);
    }
    let (signals, mut asks) = (host.signals, host.consent);
    cx.spawn(async move |_: &mut AsyncApp| while signals.recv().await.is_ok() {})
        .detach();
    cx.spawn(async move |_: &mut AsyncApp| {
        while asks.next().await.is_some() {
            ducktape_host::runtime::consent::refuse_all();
        }
    })
    .detach();
    let shared = host.shared;
    let opened = gpui_kit::open_window(WindowOptions::default(), cx, move |window, cx| {
        cx.new(|cx| Root::new(shared, program, window, cx))
    });
    if let Err(error) = opened {
        web_sys::console::error_1(&format!("the page's window did not open: {error}").into());
    }
    cx.activate(true);
}

struct Root {
    shared: Shared,
    program: &'static str,
    placed: Option<((f32, f32), bool)>,
    seat_observed: Option<Subscription>,
    _subscriptions: Vec<Subscription>,
}

impl Root {
    fn new(
        shared: Shared,
        program: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let subscriptions = vec![
            cx.observe(&shared.session, |_, _, cx| cx.notify()),
            cx.observe(&shared.account, |this, _, cx| this.sign_in(cx)),
            cx.observe(&shared.screen, |this, _, cx| this.sign_in(cx)),
            cx.observe(&shared.seats, |this, _, cx| this.observe_seat(cx)),
            cx.subscribe(&shared.seats, |_, _, event: &SeatsEvent, _| match event {
                SeatsEvent::OpenLink(_, _, link) | SeatsEvent::OpenWindow(_, _, link) => {
                    crate::link::open(link)
                }
                _ => {}
            }),
            cx.observe_window_activation(window, |_, _, cx| cx.notify()),
        ];
        Self {
            shared,
            program,
            placed: None,
            seat_observed: None,
            _subscriptions: subscriptions,
        }
    }

    fn observe_seat(&mut self, cx: &mut Context<Self>) {
        let seat = self.shared.seats.read(cx).seat(INSTANCE);
        self.seat_observed = seat.map(|seat| cx.observe(&seat, |_, _, cx| cx.notify()));
        cx.notify();
    }

    fn place(&mut self, window: &Window, body: (f32, f32), cx: &mut Context<Self>) {
        let in_front = window.is_window_active();
        if self.placed == Some((body, in_front)) {
            return;
        }
        self.placed = Some((body, in_front));
        let place = (window.window_handle(), Some(body), in_front);
        let wanted: BTreeMap<u64, Place> =
            BTreeMap::from([(INSTANCE, (self.program, Some(place), Placed::default()))]);
        let seats = self.shared.seats.clone();
        cx.defer(move |cx| {
            seats.update(cx, |seats, cx| seats.place(wanted, cx));
            if let Some(seat) = seats.read(cx).seat(INSTANCE) {
                seat.update(cx, |seat, cx| seat.set_keys_free(true, cx));
            }
        });
    }

    fn sign_in(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        let account = self.shared.account.read(cx).get();
        let holds_no_account = account.account == Some(None);
        let nothing_under_way =
            account.link_code.is_empty() && !account.busy && account.error.is_empty();
        let on_the_account_step = *self.shared.screen.read(cx).get()
            == (Screen::Account {
                step: AccountStep::Name,
            });
        let starts_the_link = holds_no_account && nothing_under_way && on_the_account_step;
        if starts_the_link {
            let account = self.shared.account.clone();
            cx.defer(move |cx| account.update(cx, |account, cx| account.link_start(cx)));
        }
    }

    fn banner(&self, cx: &App) -> Option<String> {
        let session = self.shared.session.read(cx).get();
        if !session.error.is_empty() {
            return Some(format!("{}: {}", session.reaching, session.error));
        }
        let account = self.shared.account.read(cx).get();
        if !account.error.is_empty() {
            return Some(account.error.clone());
        }
        match account.link_code.is_empty() {
            true => None,
            false => Some(format!(
                "Sign in: approve code {} on a device that's signed in",
                account.link_code
            )),
        }
    }
}

impl Render for Root {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let viewport = window.viewport_size();
        let banner = self.banner(cx);
        let banner_height = match banner {
            Some(_) => BANNER_HEIGHT,
            None => 0.,
        };
        let body = (
            f32::from(viewport.width),
            f32::from(viewport.height) - banner_height,
        );
        self.place(window, body, cx);
        let tree = self
            .shared
            .seats
            .read(cx)
            .seat(INSTANCE)
            .and_then(|seat| seat.read(cx).tree());
        let theme = cx.theme();
        div()
            .size_full()
            .flex()
            .flex_col()
            .font_family(ducktape_host::fonts::FAMILY_UI)
            .children(banner.map(|banner| {
                div()
                    .flex_none()
                    .h(px(BANNER_HEIGHT))
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_sm()
                    .bg(theme.muted)
                    .text_color(theme.muted_foreground)
                    .child(banner)
            }))
            .child(div().w_full().flex_1().min_h_0().children(tree))
    }
}

#[cfg(test)]
mod tests {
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
