//! The page: gpui on the web platform and the desk started on the browser's services and view runner, connected to
//! the node; a page that holds no account shows the launcher's account step, where one is created or this browser is linked.
//! Its service worker (`www/sw.js`), which feeds videos, is registered as the page starts; `push` registers its own.

use crate::shell::Shell;
use ducktape_host::contract::{Boot, Inbound, OsServices, Signal};
use ducktape_host::locale::Tongue;
use ducktape_host::session::Shared;
use ducktape_web_store::idb::{self, Update};
use gpui_kit::{App, AppLifecyclePhase, Application, ApplicationHandle};
use noded_client::fs::Disk;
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
    ducktape_av::movies_fed_by(&registering);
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
        ducktape_host::crash::panicked(said, &"");
        show_stopped(&said.to_string());
    }));
}

fn show_stopped(said: &str) {
    crate::opening::is_over();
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

/// The page in place of the app where what this browser keeps can't be read: that it is still there, what happened, and a
/// button that reloads.
fn show_unread(error: &JsValue) {
    crate::opening::is_over();
    let tongue = ducktape_host::locale::Tongue::among(browser_languages());
    if let Err(undrawn) = draw_unread(&crate::os::said(error).said(tongue)) {
        web_sys::console::error_2(&"the unread files' page is not drawn".into(), &undrawn);
    }
}

fn draw_unread(why: &str) -> Result<(), JsValue> {
    let document = crate::node::page()
        .document()
        .ok_or("the page has no document")?;
    let t = tongue();
    let page = document.create_element("div")?;
    page.set_id("unread");
    page.set_attribute("role", "alert")?;
    for (tag, said) in [
        ("h1", &*say!(t, what_you_keep_here_is_here)),
        ("p", &*say!(t, browser_could_not_read_it)),
        ("small", why),
    ] {
        let part = document.create_element(tag)?;
        part.set_text_content(Some(said));
        page.append_child(&part)?;
    }
    let button = document.create_element("button")?;
    button.set_text_content(Some(&say!(t, reload)));
    let reload = Closure::<dyn Fn()>::new(|| {
        let _ = crate::node::page().location().reload();
    });
    button.add_event_listener_with_callback("click", reload.as_ref().unchecked_ref())?;
    reload.forget();
    page.append_child(&button)?;
    let body = document.body().ok_or("the page has no body")?;
    body.append_child(&page)?;
    Ok(())
}

pub(crate) fn tongue() -> Tongue {
    Tongue::among(browser_languages())
}

fn browser_languages() -> Vec<String> {
    ducktape_host::locale::of_reader(None)
}

/// A newer Ducktape moves the database's schema in this tab or another, which the person hears.
fn hear_of_an_update(update: Update) {
    match update {
        Update::Waits => crate::opening::says(&say!(tongue(), ducktape_is_updating)),
        Update::Taken(database) => ducktape_host::disk::refused(
            std::path::Path::new(database),
            ducktape_host::disk::Why::Said(crate::os::said(&idb::outdated())),
        ),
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
    crate::tab_history::follow();
    load_again_for_another_link();
    let reads = crate::node::reads_asked();
    let setup_asked = crate::node::setup_asked();
    let path = crate::node::page()
        .location()
        .pathname()
        .unwrap_or_default();
    let mut links = opened_by(&path);
    if reads.is_some() && ducktape_app::asks_for_a_network(&links) {
        links.clear();
    }
    let asks_for_a_network = ducktape_app::asks_for_a_network(&links);
    if asks_for_a_network {
        crate::tab_history::stand_at(&format!("{PAGE_PATH}/"));
    }
    let disk: Box<dyn Disk> = match &reads {
        Some(_) => Box::new(crate::os::disk::Passing::default()),
        None => match kept_files().await {
            Ok(disk) => Box::new(disk),
            Err(error) => return show_unread(&error),
        },
    };
    let is_this_browsers = !asks_for_a_network & reads.is_none();
    let setup = match setup_asked {
        None if is_this_browsers => crate::node::setup_left().await,
        asked => asked,
    };
    let shell = Shell::of(crate::os::touch_is_the_primary_pointer(), setup.is_some());
    let node = match setup {
        Some(_) => Some(crate::node::origin()),
        None if asks_for_a_network => None,
        None => crate::node::served().await,
    };
    gpui_kit::platform::web_init();
    let platform = Rc::new(
        gpui_kit::web::WebPlatform::new_with_backend_and_font_fallback(
            false,
            renderer(),
            gpui_kit::web::CanvasFontFallback::EmojiAndCjk,
        ),
    );
    let reader = platform.screen_reader();
    platform.on_graphics_unavailable(|error| show_stopped(&format!("{error:#}")));
    let http = Arc::new(platform.fetch_http_client());
    let platform = ducktape_host::platform::wrap(platform);
    let application = Application::with_platform(platform).with_http_client(http);
    let application = match shell {
        Shell::Phone => application.with_assets(ducktape_phone::assets::PhoneAssets(Box::new(
            crate::icons::PageIcons,
        ))),
        Shell::Desk => application.with_assets(crate::icons::PageIcons),
    };
    let os = crate::os::WebOs::new(disk, reads, shell);
    let handle = application
        .run_embedded(move |cx: &mut App| launch(node, links, os, setup, shell, reader, cx));
    APP.with(|app| *app.borrow_mut() = Some(handle));
}

async fn kept_files() -> Result<crate::os::disk::WebDisk, JsValue> {
    idb::hear(hear_of_an_update);
    idb::open().await?;
    crate::os::disk::WebDisk::load().await
}

/// Another link typed over the one this page was opened by, alike but for what follows its `#`, moves nothing by itself.
fn load_again_for_another_link() {
    let changed = Closure::<dyn Fn()>::new(|| {
        let _ = crate::node::page().location().reload();
    });
    crate::node::page().set_onhashchange(Some(changed.as_ref().unchecked_ref()));
    changed.forget();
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
    links: Vec<String>,
    os: crate::os::WebOs,
    setup: Option<String>,
    shell: Shell,
    reader: gpui_kit::web::ScreenReader,
    cx: &mut App,
) {
    gpui_kit::init(cx);
    let window = crate::opening::window(cx);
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
    let reads_only = os.reads_only();
    let has_answered = node.is_some();
    let os: Arc<dyn OsServices> = Arc::new(os);
    ducktape_host::contract::install(os.clone());
    crate::reader::offer(reader);
    let node =
        node.or_else(|| crate::node::reached_before(&links, &ducktape_host::backend::networks()));
    let boot = Boot {
        os,
        runner: Arc::new(ducktape_host_web::WebRunner::new()),
        open: |_, _| {},
        run: ducktape_host::crash::Run {
            commit: ducktape_phone::os::COMMIT,
            keeps: Some(Box::new(crate::crash::PageStorage)),
        },
    };
    let device: Arc<dyn push::Device> = match reads_only {
        true => Arc::new(crate::push::Unreached),
        false => Arc::new(crate::push::Browser),
    };
    let (shared, inbound) = match shell {
        Shell::Phone => {
            let Boot {
                os, runner, run, ..
            } = boot;
            let started = ducktape_phone::shell::started(os, runner, device, node, run, cx);
            ducktape_phone::shell::open_window(cx);
            links.into_iter().for_each(ducktape_phone::os::link);
            started
        }
        Shell::Desk => {
            let opened = ducktape_app::desk(boot, node.clone(), links, cx);
            if let (Some(code), Some(node)) = (setup, node) {
                set_up_by_the_link(&opened.0, node, code, cx);
            }
            let registrar = push::Registrar::start(opened.0.clone(), device, cx);
            cx.set_global(push::Registered(registrar));
            opened
        }
    };
    crate::opening::follow(window, has_answered.then(|| shared.clone()), cx);
    crate::os::hear(inbound.clone());
    crate::tab_history::hear(inbound.clone());
    if !reads_only {
        crate::push::follow(inbound.clone());
        crate::push::tell_of_the_home_screen(&shared, cx);
    }
    follow_visibility(inbound);
    crate::update::follow(shared, cx);
    crate::tab::follow(cx);
    cx.activate(true);
}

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
    use wasm_bindgen::prelude::{Closure, JsValue};
    use wasm_bindgen_test::wasm_bindgen_test;

    #[wasm_bindgen_test]
    fn a_reader_who_chose_no_language_is_spoken_to_in_the_browsers() {
        let navigator = crate::node::page().navigator();
        let name = JsValue::from("languages");
        let asked = js_sys::Array::of2(&"ko-KR".into(), &"en".into());
        let listed = js_sys::Object::new();
        js_sys::Reflect::set(&listed, &"value".into(), &asked).expect("a plain object");
        js_sys::Reflect::set(&listed, &"configurable".into(), &JsValue::TRUE)
            .expect("a plain object");
        js_sys::Object::define_property(&navigator, &name, &listed);
        let languages = ducktape_host::locale::of_reader(None);
        js_sys::Reflect::delete_property(&navigator, &name).expect("the browser's own list again");
        assert_eq!(languages, ["ko-KR", "en"]);
    }

    #[wasm_bindgen_test]
    fn only_emoji_with_their_own_ink_go_to_the_color_atlas() {
        use gpui_kit::{FontRun, Platform as _, RenderGlyphParams, font, px};

        let platform = gpui_kit::web::WebPlatform::new_with_backend_and_font_fallback(
            false,
            gpui_kit::web::WebBackendPreference::Auto,
            gpui_kit::web::CanvasFontFallback::EmojiAndCjk,
        );
        let system = platform.text_system();
        system
            .add_fonts(vec![std::borrow::Cow::Borrowed(super::WEB_SYSTEM_UI_FACE)])
            .unwrap();
        let font_id = system.font_id(&font("IBM Plex Sans")).unwrap();
        let draw = |text: &str, scale_factor| {
            let font_size = px(14.);
            let run = FontRun {
                len: text.len(),
                font_id,
            };
            let line = system.layout_line(text, font_size, &[run]);
            let run = &line.runs[0];
            let glyph = &run.glyphs[0];
            let params = RenderGlyphParams {
                font_id: run.font_id,
                glyph_id: glyph.id,
                font_size,
                subpixel_variant: Default::default(),
                scale_factor,
                is_emoji: glyph.is_emoji,
                subpixel_rendering: false,
                dilation: 0,
            };
            let bounds = system.glyph_raster_bounds(&params).unwrap();
            let (_, pixels) = system.rasterize_glyph(&params, bounds).unwrap();
            (glyph.is_emoji, pixels)
        };
        let restore: js_sys::Function = js_sys::Function::new_no_args(
            r#"
            const context = OffscreenCanvasRenderingContext2D.prototype;
            const {measureText, fillText} = context;
            context.measureText = () => ({width: 2, actualBoundingBoxLeft: 0,
                actualBoundingBoxRight: 2, actualBoundingBoxAscent: 2, actualBoundingBoxDescent: 0});
            context.fillText = function(text) {
                this.save();
                if (text === '😀') this.fillStyle = 'rgb(255,80,0)';
                if (text === '⚫') this.fillStyle = 'black';
                this.fillRect(1, 1, 2, 2);
                this.restore();
            };
            return () => Object.assign(context, {measureText, fillText});
            "#,
        )
        .call0(&JsValue::NULL)
        .unwrap()
        .unchecked_into();
        let face = draw("😂", 1.);
        let repeated = draw("😂", 2.);
        let orange = draw("😀", 1.);
        let black = draw("⚫", 1.);
        restore.call0(&JsValue::NULL).unwrap();

        assert_eq!(face, repeated);
        assert!(!face.0);
        assert_eq!(face.1.len(), 16);
        assert_eq!(face.1[5], 255);
        assert!(orange.0);
        assert_eq!(&orange.1[20..24], &[0, 80, 255, 255]);
        assert!(black.0);
        assert_eq!(&black.1[20..24], &[0, 0, 0, 255]);
    }

    #[wasm_bindgen_test]
    async fn a_copy_is_answered_as_the_browser_answered_it() {
        use gpui_kit::{
            ClipboardItem, ClipboardWriteError, Image, ImageFormat, Platform as _, SvgRenderer,
        };
        const GIF: &[u8] =
            b"GIF89a\x01\0\x01\0\x80\0\0\0\0\0\xff\xff\xff,\0\0\0\0\x01\0\x01\0\0\x02\x02D\x01\0;";
        let platform = gpui_kit::web::WebPlatform::new_with_backend_and_font_fallback(
            false,
            gpui_kit::web::WebBackendPreference::Auto,
            gpui_kit::web::CanvasFontFallback::EmojiAndCjk,
        );
        let navigator = crate::node::page().navigator();
        let clipboard: js_sys::Object = js_sys::Reflect::get(&navigator, &"clipboard".into())
            .expect("a page of this machine has a clipboard")
            .unchecked_into();
        let answers = |asked: &str, how: &str| {
            let answer = js_sys::Function::new_with_args("asked", how);
            js_sys::Reflect::set(&clipboard, &asked.into(), &answer).expect("the page's own");
        };
        let copies = |item| platform.write_to_clipboard_async(item);
        let link = || ClipboardItem::new_string("duck://duckpond-725bcad1".into());
        let picture = |bytes: &[u8]| {
            let picture = Image::from_bytes(ImageFormat::Gif, bytes.to_vec());
            ClipboardItem::new_image(&picture)
        };

        answers("writeText", "return Promise.resolve()");
        assert_eq!(copies(link()).await, Ok(()));
        answers(
            "writeText",
            "return Promise.reject(new DOMException('too late', 'NotAllowedError'))",
        );
        let refused = ClipboardWriteError::Denied("too late".into());
        assert_eq!(copies(link()).await, Err(refused));

        answers(
            "write",
            "return asked[0].getType('image/png').then(png => createImageBitmap(png))",
        );
        assert_eq!(copies(picture(GIF)).await, Ok(()));
        assert!(copies(picture(b"no picture")).await.is_err());
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="6" height="4"/>"#;
        let svg = ClipboardItem::new_image(&Image::from_bytes(ImageFormat::Svg, svg.to_vec()));
        let svg = svg.with_svgs_as_png(&SvgRenderer::new(std::sync::Arc::new(())));
        assert_eq!(copies(svg).await, Ok(()));
        for asked in ["writeText", "write"] {
            js_sys::Reflect::delete_property(&clipboard, &asked.into())
                .expect("the browser's own again");
        }
    }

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
    fn a_tab_whose_files_a_newer_ducktape_took_asks_the_person_to_reload() {
        use ducktape_host::disk::{Why, kept, unkept};
        let files = std::path::Path::new("ducktape");
        let outdated = phrase!(newer_ducktape_is_open);
        super::hear_of_an_update(super::Update::Taken("ducktape"));
        let said = unkept().borrow().get(files).cloned();
        assert_eq!(said, Some(Why::Said(outdated)));
        kept(files);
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
    fn a_page_that_cannot_read_its_files_says_they_are_there_and_reloads_on_a_press() {
        super::show_unread(&js_sys::Error::new("the store is broken").into());
        let document = crate::node::page().document().expect("a document");
        let page = document.get_element_by_id("unread").expect("drawn");
        let part = |tag: &str| {
            let part = page.query_selector(tag).expect("a selector");
            part.and_then(|part| part.text_content())
        };
        let t = super::tongue();
        assert_eq!(
            part("h1").as_deref(),
            Some(&*say!(t, what_you_keep_here_is_here))
        );
        assert_eq!(
            part("p").as_deref(),
            Some(&*say!(t, browser_could_not_read_it))
        );
        assert_eq!(part("small").as_deref(), Some("the store is broken"));
        assert_eq!(part("button").as_deref(), Some(&*say!(t, reload)));
        assert!(document.get_element_by_id("stopped").is_none());
        page.remove();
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
    fn a_wait_is_asked_of_the_browser_in_whole_milliseconds_and_never_cut() {
        use std::time::Duration;
        let asked = gpui_kit::web::timeout_millis;
        assert_eq!(asked(Duration::ZERO), 0);
        assert_eq!(asked(Duration::from_millis(999)), 999);
        assert_eq!(asked(Duration::from_micros(999_001)), 1000);
        assert_eq!(asked(Duration::from_nanos(1)), 1);
        assert_eq!(asked(Duration::MAX), i32::MAX);
    }

    #[wasm_bindgen_test]
    fn a_keyboard_over_the_page_takes_its_height_from_it_and_a_zoom_takes_none() {
        use gpui_kit::web::keyboard_over;
        assert_eq!(keyboard_over(713., 713., 1.), 0.);
        assert_eq!(keyboard_over(713., 413., 1.), 300.);
        assert_eq!(keyboard_over(713., 740., 1.), 0.);
        assert_eq!(keyboard_over(713., 356., 2.), 0.);
    }

    #[wasm_bindgen_test]
    fn shift_turns_a_mouses_wheel_sideways_and_a_mac_has_turned_it_already() {
        let moved = |x: f64, y: f64, shift: bool, is_mac: bool| {
            let turned = web_sys::WheelEventInit::new();
            turned.set_delta_x(x);
            turned.set_delta_y(y);
            turned.set_shift_key(shift);
            let turned =
                web_sys::WheelEvent::new_with_event_init_dict("wheel", &turned).expect("a wheel");
            let delta = gpui_kit::web::wheel_delta(&turned, is_mac).pixel_delta(gpui_kit::px(20.));
            (f32::from(delta.x), f32::from(delta.y))
        };
        assert_eq!(moved(0., 120., false, false), (0., -120.));
        assert_eq!(moved(0., 120., true, false), (-120., 0.));
        assert_eq!(moved(0., -120., true, false), (120., 0.));
        assert_eq!(moved(120., 0., true, false), (-120., 0.));
        assert_eq!(moved(0., 120., true, true), (0., -120.));
    }

    #[wasm_bindgen_test]
    fn one_press_of_enter_is_one_enter_to_the_app() {
        use gpui_kit::web::is_written_as_a_line;
        use web_sys::{KeyboardEvent, KeyboardEventInit};
        let goes_down = |key: &str, code: u32, held: fn(&KeyboardEventInit)| {
            let press = KeyboardEventInit::new();
            press.set_key(key);
            press.set_key_code(code);
            held(&press);
            KeyboardEvent::new_with_keyboard_event_init_dict("keydown", &press).expect("a key")
        };
        let alone: fn(&KeyboardEventInit) = |_| {};
        let with: [fn(&KeyboardEventInit); 4] = [
            alone,
            |press| press.set_shift_key(true),
            |press| press.set_ctrl_key(true),
            |press| press.set_alt_key(true),
        ];
        for held in with {
            assert!(is_written_as_a_line(&goes_down("Enter", 13, held)));
        }
        for (key, code) in [("F5", 116), ("t", 84), ("ArrowLeft", 37), ("Tab", 9)] {
            let shortcut = goes_down(key, code, |press| press.set_ctrl_key(true));
            assert!(!is_written_as_a_line(&shortcut), "{key} is the browser's");
        }
    }

    #[wasm_bindgen_test]
    fn a_key_that_erases_nothing_of_the_field_is_the_apps() {
        use gpui_kit::web::has_nothing_to_erase;
        for (key, value, caret) in [
            ("backspace", "", 0),
            ("backspace", "two lines", 0),
            ("delete", "", 0),
            ("delete", "오리 🦆", 5),
        ] {
            assert!(
                has_nothing_to_erase(key, value, caret),
                "{key} in {value:?}"
            );
        }
        for (key, value, caret) in [
            ("backspace", "two lines", 3),
            ("delete", "오리 🦆", 3),
            ("enter", "", 0),
            ("a", "", 0),
        ] {
            assert!(
                !has_nothing_to_erase(key, value, caret),
                "{key} in {value:?}"
            );
        }
    }

    #[wasm_bindgen_test]
    fn a_press_in_a_composition_is_told_to_the_app_once() {
        use gpui_kit::web::InputMethodKeys;
        use web_sys::{KeyboardEvent, KeyboardEventInit};
        const METHODS: u32 = 229;
        let goes_down = |key: &str, code: u32, with_command: bool, at: f64| {
            let press = KeyboardEventInit::new();
            press.set_key(key);
            press.set_code(key);
            press.set_key_code(code);
            press.set_meta_key(with_command);
            press.set_is_composing(code == METHODS);
            let press = KeyboardEvent::new_with_keyboard_event_init_dict("keydown", &press);
            let press = press.expect("a key");
            let time = js_sys::Object::new();
            js_sys::Reflect::set(&time, &"value".into(), &at.into()).expect("a plain object");
            js_sys::Object::define_property(&press, &"timeStamp".into(), &time);
            press
        };

        let keys = InputMethodKeys::default();
        assert!(!keys.gives_to_the_app(&goes_down("Enter", METHODS, false, 1.)));
        assert!(
            keys.composition_ends().is_none(),
            "Enter may be the method's own"
        );
        let said_again = goes_down("Enter", 13, false, 1.);
        assert!(
            keys.gives_to_the_app(&said_again),
            "it ended a syllable and went on"
        );

        assert!(!keys.gives_to_the_app(&goes_down("k", METHODS, true, 2.)));
        let waited = keys.composition_ends().map(|key| key.key());
        assert_eq!(waited.as_deref(), Some("k"), "the page hears no more of it");
        assert!(keys.composition_ends().is_none());

        assert!(!keys.gives_to_the_app(&goes_down("Backspace", METHODS, true, 3.)));
        assert!(keys.composition_ends().is_some());
        keys.goes_up();
        let said_again = goes_down("Backspace", 8, true, 3.);
        assert!(
            !keys.gives_to_the_app(&said_again),
            "it was told as the composition ended"
        );
        let pressed_again = goes_down("Backspace", 8, true, 4.);
        assert!(keys.gives_to_the_app(&pressed_again));

        assert!(!keys.gives_to_the_app(&goes_down("ArrowDown", METHODS, true, 5.)));
        keys.goes_up();
        assert!(
            keys.composition_ends().is_none(),
            "the method went on composing with it"
        );
    }

    #[wasm_bindgen_test]
    fn a_read_a_paste_key_caused_waits_for_what_the_key_brings() {
        use futures::FutureExt as _;
        use gpui_kit::ClipboardItem;
        use gpui_kit::web::{KeyWent, PasteKey};
        let copied = || ClipboardItem::new_string("two".into());
        let paste = PasteKey::default();
        paste.goes_down();
        paste.went(KeyWent::ToTheApp);
        let mut read = paste.read().expect("the key brings something");
        assert_eq!((&mut read).now_or_never(), None);
        paste.is_past();
        assert!(paste.read().is_none(), "read after another press");
        assert!(
            !paste.brings(copied()),
            "another paste supplied the old read"
        );
        assert_eq!(read.now_or_never(), Some(None));

        paste.goes_down();
        let read = paste.read().unwrap();
        paste.went(KeyWent::ToTheApp);
        assert!(paste.brings(copied()));
        paste.is_past();
        assert_eq!(read.now_or_never(), Some(Some(copied())));

        paste.goes_down();
        paste.went(KeyWent::Held);
        assert!(!paste.brings(copied()), "nobody took the key yet");
        let read = paste.read().expect("the key may still be the app's");
        assert_eq!(read.now_or_never(), Some(Some(copied())));

        paste.goes_down();
        paste.went(KeyWent::ToTheBrowser);
        assert!(!paste.is_awaited() && paste.read().is_none());
    }

    #[wasm_bindgen_test]
    fn a_pasted_files_path_is_no_words() {
        use gpui_kit::{ClipboardEntry, ClipboardItem, ClipboardString, ExternalPaths};
        let picture = std::path::PathBuf::from("/dropped/1/0/image.png");
        let picture = ClipboardEntry::ExternalPaths(ExternalPaths([picture].into_iter().collect()));
        let words = ClipboardEntry::String(ClipboardString::new("two".into()));
        let says = |entries| ClipboardItem { entries }.text();
        assert_eq!(says(vec![picture.clone()]), None);
        assert_eq!(says(vec![picture, words]), Some("two".into()));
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
    fn a_page_names_its_run_so_search_can_list_an_act() {
        use ducktape_host::runtime::acts::boot;
        assert_eq!(boot(), boot());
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
