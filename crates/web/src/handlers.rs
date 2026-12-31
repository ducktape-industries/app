//! Everything that names CEF's own handler types (they clash with gpui's
//! names): the app and process handlers, one client per browser, and the
//! IME and typing calls.
use crate::page::Shared;
use cef::*;
use std::os::raw::c_int;
use std::path::Path;
use std::rc::Rc;

/// CEF's "no range": `CefRange::InvalidRange()`.
const NO_RANGE: Range = Range {
    from: u32::MAX,
    to: u32::MAX,
};

/// The cursor `on_cursor_change` hands over: the cef crate names one on
/// Linux and Windows, and on macOS passes the `NSCursor` as a bare pointer.
#[cfg(target_os = "macos")]
type CursorHandle = *mut u8;

pub(crate) fn app() -> App {
    WebApp::new()
}

/// CEF up in this (the app's) process, its caches under `root`.
pub(crate) fn initialize(sandbox: bool, root: &Path) -> bool {
    let args = args::Args::new();
    let settings = Settings {
        no_sandbox: !sandbox as c_int,
        windowless_rendering_enabled: 1,
        root_cache_path: root.to_string_lossy().as_ref().into(),
        log_severity: LogSeverity::WARNING,
        // a SIGTERM is the app's: CEF's own handler exits before teardown
        disable_signal_handlers: 1,
        #[cfg(target_os = "macos")]
        framework_dir_path: crate::mac::framework()
            .unwrap_or_default()
            .to_string_lossy()
            .as_ref()
            .into(),
        #[cfg(target_os = "macos")]
        browser_subprocess_path: crate::mac::subprocess()
            .unwrap_or_default()
            .to_string_lossy()
            .as_ref()
            .into(),
        ..Default::default()
    };
    cef::initialize(
        Some(args.as_main_args()),
        Some(&settings),
        Some(&mut app()),
        std::ptr::null_mut(),
    ) == 1
}

/// A request context with its own cookies and cache in `profile`, a
/// directory under the root cache.
pub(crate) fn context(profile: &Path, fenced: bool) -> Option<RequestContext> {
    let _ = std::fs::create_dir_all(profile);
    let settings = RequestContextSettings {
        cache_path: profile.to_string_lossy().as_ref().into(),
        ..Default::default()
    };
    let mut gate = fenced.then(Gate::new);
    let context = request_context_create_context(Some(&settings), gate.as_mut())?;
    if fenced {
        context.register_scheme_handler_factory(
            Some(&crate::SCHEME.into()),
            None,
            Some(&mut crate::scheme::factory()),
        );
    }
    Some(context)
}

pub(crate) fn scheme(host: &BrowserHost, dark: bool) {
    let value = match dark {
        true => "dark",
        false => "light",
    };
    let (Some(mut params), Some(mut features), Some(mut feature)) = (
        dictionary_value_create(),
        list_value_create(),
        dictionary_value_create(),
    ) else {
        return;
    };
    feature.set_string(Some(&"name".into()), Some(&"prefers-color-scheme".into()));
    feature.set_string(Some(&"value".into()), Some(&value.into()));
    features.set_dictionary(0, Some(&mut feature));
    params.set_list(Some(&"features".into()), Some(&mut features));
    host.execute_dev_tools_method(
        0,
        Some(&"Emulation.setEmulatedMedia".into()),
        Some(&mut params),
    );
}

pub(crate) fn hide(host: &BrowserHost, hidden: bool) {
    host.was_hidden(c_int::from(hidden));
    if !hidden {
        host.invalidate(PaintElementType::VIEW);
    }
}

/// Asks CEF for the page's browser, in `context` (its profile); the
/// browser arrives in `on_after_created`. A fresh request context is not
/// initialized yet, which the synchronous call refuses.
pub(crate) fn create(shared: &Rc<Shared>, url: &str, context: Option<RequestContext>) -> bool {
    let window_info = windowless(crate::frame::accelerated());
    let settings = browser_settings();
    let mut client = page_client(shared);
    let mut context = context;
    let mut extra_info = crate::socket::extra_info(&shared.serves.borrow());
    browser_host_create_browser(
        Some(&window_info),
        Some(&mut client),
        Some(&url.into()),
        Some(&settings),
        extra_info.as_mut(),
        context.as_mut(),
    ) == 1
}

fn windowless(shared_texture: bool) -> WindowInfo {
    WindowInfo {
        windowless_rendering_enabled: 1,
        shared_texture_enabled: shared_texture as c_int,
        ..Default::default()
    }
}

fn browser_settings() -> BrowserSettings {
    BrowserSettings {
        windowless_frame_rate: 60,
        background_color: 0xFFFF_FFFF,
        ..Default::default()
    }
}

fn page_client(shared: &Rc<Shared>) -> Client {
    PageClient::new(
        PageRender::new(shared.clone()),
        PageDisplay::new(shared.clone()),
        PageLife::new(shared.clone()),
        PageFocus::new(shared.clone()),
        PageLoad::new(shared.clone()),
        PageRequest::new(shared.clone()),
        shared.clone(),
    )
}

fn asked_size(features: &PopupFeatures) -> Option<(i32, i32)> {
    let sized = features.width_set != 0 && features.height_set != 0;
    sized.then_some((features.width, features.height))
}

pub(crate) fn compose(host: &BrowserHost, text: &str, selected: std::ops::Range<usize>) {
    let length = text.encode_utf16().count() as u32;
    let underline = CompositionUnderline {
        range: Range {
            from: 0,
            to: length,
        },
        ..Default::default()
    };
    host.ime_set_composition(
        Some(&text.into()),
        Some(&[underline]),
        Some(&NO_RANGE),
        Some(&Range {
            from: selected.start as u32,
            to: selected.end as u32,
        }),
    );
}

pub(crate) fn commit(host: &BrowserHost, text: &str) {
    host.ime_commit_text(Some(&text.into()), Some(&NO_RANGE), 0);
}

pub(crate) fn type_text(host: &BrowserHost, text: &str, typed_by: Option<(c_int, u32)>) {
    let (native_key_code, modifiers) = typed_by.unwrap_or_default();
    for unit in text.encode_utf16() {
        let event = KeyEvent {
            type_: KeyEventType::CHAR,
            modifiers,
            windows_key_code: unit as c_int,
            native_key_code,
            character: unit,
            unmodified_character: unit,
            ..Default::default()
        };
        host.send_key_event(Some(&event));
    }
}

/// The address `request` asks for.
fn address(request: Option<&mut Request>) -> String {
    request
        .map(|request| CefString::from(&request.url()).to_string())
        .unwrap_or_default()
}

fn fenced_out(shared: &Shared, url: &str, user_gesture: c_int) -> bool {
    let away = !crate::scheme::ours(url) && user_gesture == 0;
    shared.fenced && (crate::private(url) || away)
}

/// A popup or new tab's address, opened in the page itself when the rule
/// allows it.
fn redirect(shared: &Shared, url: Option<&CefString>, user_gesture: c_int) {
    let url = url.map(CefString::to_string).unwrap_or_default();
    let refused = !crate::loadable(&url) || fenced_out(shared, &url, user_gesture);
    if refused {
        return;
    }
    let crosses = shared.fenced || crate::scheme::ours(&url);
    match crosses {
        true => *shared.leave.borrow_mut() = Some(url),
        false => *shared.redirect.borrow_mut() = Some(url),
    }
    shared.tell();
}

wrap_app! {
    struct WebApp;

    impl App {
        fn on_before_command_line_processing(
            &self,
            _process_type: Option<&CefString>,
            command_line: Option<&mut CommandLine>,
        ) {
            let Some(line) = command_line else { return };
            line.append_switch(Some(&"noerrdialogs".into()));
            #[cfg(target_os = "linux")]
            ozone(line, std::env::var_os("DISPLAY").is_some());
        }

        fn browser_process_handler(&self) -> Option<BrowserProcessHandler> {
            Some(WebProcess::new())
        }

        fn render_process_handler(&self) -> Option<RenderProcessHandler> {
            Some(crate::scheme::script())
        }

        fn on_register_custom_schemes(&self, registrar: Option<&mut SchemeRegistrar>) {
            if let Some(registrar) = registrar {
                crate::scheme::register(registrar);
            }
        }
    }
}

#[cfg(target_os = "linux")]
fn ozone(line: &mut CommandLine, display: bool) {
    let platform: CefString = "ozone-platform".into();
    if let (true, 0) = (display, line.has_switch(Some(&platform))) {
        line.append_switch_with_value(Some(&platform), Some(&"x11".into()));
    }
}

wrap_browser_process_handler! {
    struct WebProcess;

    impl BrowserProcessHandler {
        fn on_context_initialized(&self) {
            crate::ready();
        }

        fn on_before_child_process_launch(&self, command_line: Option<&mut CommandLine>) {
            let gpu_helper = command_line.is_some_and(|line| starts_the_gpu_helper(line));
            if gpu_helper {
                post_task(ThreadId::UI, Some(&mut GpuHelperStarted::new()));
            }
        }
    }
}

fn starts_the_gpu_helper(line: &CommandLine) -> bool {
    let process = CefString::from(&line.switch_value(Some(&"type".into())));
    process.to_string() == "gpu-process"
}

wrap_task! {
    struct GpuHelperStarted;

    impl Task {
        fn execute(&self) {
            crate::gpu_helper_started();
        }
    }
}

wrap_render_handler! {
    struct PageRender {
        shared: Rc<Shared>,
    }

    impl RenderHandler {
        fn accessibility_handler(&self) -> Option<AccessibilityHandler> {
            Some(crate::a11y::handler(self.shared.clone()))
        }

        fn on_scroll_offset_changed(&self, _browser: Option<&mut Browser>, x: f64, y: f64) {
            let scrolled = self.shared.a11y.tree.borrow_mut().scrolled(x, y);
            if scrolled {
                self.shared.tell();
            }
        }

        fn view_rect(&self, _browser: Option<&mut Browser>, rect: Option<&mut Rect>) {
            if let Some(rect) = rect {
                let (width, height) = self.shared.size.get();
                rect.width = width.max(1);
                rect.height = height.max(1);
            }
        }

        fn screen_info(&self, _browser: Option<&mut Browser>, info: Option<&mut ScreenInfo>) -> c_int {
            let Some(info) = info else { return 0 };
            info.device_scale_factor = self.shared.density().told;
            1
        }

        fn on_popup_show(&self, _browser: Option<&mut Browser>, show: c_int) {
            if show == 0 {
                self.shared.popup_rect.set(None);
            }
            self.shared.tell();
        }

        fn on_popup_size(&self, _browser: Option<&mut Browser>, rect: Option<&Rect>) {
            self.shared
                .popup_rect
                .set(rect.map(|r| (r.x, r.y, r.width, r.height)));
        }

        fn on_paint(
            &self,
            _browser: Option<&mut Browser>,
            type_: PaintElementType,
            _dirty_rects: Option<&[Rect]>,
            buffer: *const u8,
            width: c_int,
            height: c_int,
        ) {
            if buffer.is_null() || width <= 0 || height <= 0 {
                return;
            }
            let length = width as usize * height as usize * 4;
            // SAFETY: CEF passes a width x height BGRA buffer, valid for this call
            let bytes = unsafe { std::slice::from_raw_parts(buffer, length) };
            frames(&self.shared, type_).painted(bytes, width, height);
            self.shared.tell();
        }

        fn on_accelerated_paint(
            &self,
            browser: Option<&mut Browser>,
            type_: PaintElementType,
            _dirty_rects: Option<&[Rect]>,
            info: Option<&AcceleratedPaintInfo>,
        ) {
            let Some(info) = info else {
                return;
            };
            let taken = frames(&self.shared, type_).shared(info);
            if !taken {
                self.shared.paint_on_cpu(browser.as_deref());
            }
            self.shared.tell();
        }
    }
}

fn frames(shared: &Shared, type_: PaintElementType) -> &crate::frame::Frames {
    if type_ == PaintElementType::POPUP {
        &shared.popup
    } else {
        &shared.frames
    }
}

wrap_display_handler! {
    struct PageDisplay {
        shared: Rc<Shared>,
    }

    impl DisplayHandler {
        fn on_address_change(
            &self,
            _browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            url: Option<&CefString>,
        ) {
            if frame.is_some_and(|frame| frame.is_main() == 1) {
                self.shared.state.borrow_mut().url = url.map(CefString::to_string).unwrap_or_default();
                self.shared.sent.borrow_mut().take();
                self.shared.refused.borrow_mut().take();
                self.shared.tell();
            }
        }

        fn on_title_change(&self, _browser: Option<&mut Browser>, title: Option<&CefString>) {
            self.shared.state.borrow_mut().title = title.map(CefString::to_string).unwrap_or_default();
            self.shared.tell();
        }

        fn on_favicon_urlchange(
            &self,
            browser: Option<&mut Browser>,
            icon_urls: Option<&mut CefStringList>,
        ) {
            let first = icon_urls.and_then(|urls| urls.clone().into_iter().next());
            let Some(url) = first else {
                self.shared.icon_url.borrow_mut().clear();
                self.shared.state.borrow_mut().icon_png.clear();
                self.shared.tell();
                return;
            };
            self.shared.icon_url.replace(url.clone());
            if let Some(host) = browser.and_then(|browser| browser.host()) {
                let mut downloaded = IconDownload::new(self.shared.clone(), url.clone());
                host.download_image(Some(&url.as_str().into()), 1, ICON_PIXELS, 0, Some(&mut downloaded));
            }
        }

        fn on_fullscreen_mode_change(&self, _browser: Option<&mut Browser>, fullscreen: c_int) {
            self.shared.fullscreen.set(fullscreen != 0);
            self.shared.tell();
        }

        // off-screen, the page's box shows it: CEF has no window to set
        fn on_cursor_change(
            &self,
            _browser: Option<&mut Browser>,
            _cursor: CursorHandle,
            type_: CursorType,
            _custom_cursor_info: Option<&CursorInfo>,
        ) -> c_int {
            self.shared.cursor.set(crate::cursor::style(type_));
            self.shared.tell();
            1
        }
    }
}

const ICON_PIXELS: u32 = 32;

wrap_download_image_callback! {
    struct IconDownload {
        shared: Rc<Shared>,
        url: String,
    }

    impl DownloadImageCallback {
        fn on_download_image_finished(
            &self,
            _image_url: Option<&CefString>,
            _http_status_code: c_int,
            image: Option<&mut Image>,
        ) {
            let current = *self.shared.icon_url.borrow() == self.url;
            if !current {
                return;
            }
            let png = image.and_then(|image| png_of(image)).unwrap_or_default();
            self.shared.state.borrow_mut().icon_png = png;
            self.shared.tell();
        }
    }
}

fn png_of(image: &Image) -> Option<Vec<u8>> {
    let (mut width, mut height) = (0, 0);
    let png = image.as_png(1., 1, Some(&mut width), Some(&mut height))?;
    let mut bytes = vec![0; png.size()];
    png.data(Some(&mut bytes), 0);
    Some(bytes)
}

wrap_find_handler! {
    struct PageFind {
        shared: Rc<Shared>,
    }

    impl FindHandler {
        fn on_find_result(
            &self,
            _browser: Option<&mut Browser>,
            _identifier: c_int,
            count: c_int,
            _selection_rect: Option<&Rect>,
            active_match_ordinal: c_int,
            _final_update: c_int,
        ) {
            if self.shared.finding.borrow().is_empty() {
                return;
            }
            let matches = u32::try_from(count).unwrap_or_default();
            let active = u32::try_from(active_match_ordinal).unwrap_or_default();
            self.shared.state.borrow_mut().found = Some(crate::Found { matches, active });
            self.shared.tell();
        }
    }
}

fn copying() -> DragOperationsMask {
    DragOperationsMask::from(sys::cef_drag_operations_mask_t::DRAG_OPERATION_COPY)
}

pub(crate) fn drag_enter(host: &BrowserHost, paths: &[std::path::PathBuf], mouse: &MouseEvent) {
    let Some(mut data) = drag_data_create() else {
        return;
    };
    for path in paths {
        let name = (path.file_name())
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let path = path.to_string_lossy();
        data.add_file(Some(&path.as_ref().into()), Some(&name.as_str().into()));
    }
    host.drag_target_drag_enter(Some(&mut data), Some(mouse), copying());
}

pub(crate) fn drag_over(host: &BrowserHost, mouse: &MouseEvent) {
    host.drag_target_drag_over(Some(mouse), copying());
}

pub(crate) fn drag_leave(host: &BrowserHost) {
    host.drag_target_drag_leave();
}

pub(crate) fn drop_files(host: &BrowserHost, mouse: &MouseEvent) {
    host.drag_target_drop(Some(mouse));
}

wrap_life_span_handler! {
    struct PageLife {
        shared: Rc<Shared>,
    }

    impl LifeSpanHandler {
        #[allow(clippy::too_many_arguments)]
        fn on_before_popup(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            _popup_id: c_int,
            target_url: Option<&CefString>,
            _target_frame_name: Option<&CefString>,
            target_disposition: WindowOpenDisposition,
            user_gesture: c_int,
            popup_features: Option<&PopupFeatures>,
            window_info: Option<&mut WindowInfo>,
            client: Option<&mut Option<Client>>,
            settings: Option<&mut BrowserSettings>,
            _extra_info: Option<&mut Option<DictionaryValue>>,
            _no_javascript_access: Option<&mut c_int>,
        ) -> c_int {
            let address = target_url.map(CefString::to_string).unwrap_or_default();
            let popup = target_disposition == WindowOpenDisposition::NEW_POPUP;
            let asked = crate::window_asked(self.shared.fenced, popup, user_gesture != 0, &address);
            let (crate::WindowAsked::Opened, Some(window_info), Some(client), Some(settings)) =
                (asked, window_info, client, settings)
            else {
                redirect(&self.shared, target_url, user_gesture);
                return 1;
            };
            let opened = self.shared.open_window(address, popup_features.and_then(asked_size));
            *window_info = windowless(false);
            *client = Some(page_client(&opened));
            *settings = browser_settings();
            0
        }

        fn on_after_created(&self, browser: Option<&mut Browser>) {
            if self.shared.closing.get() {
                let browser = browser.map(|browser| browser.clone());
                *self.shared.browser.borrow_mut() = browser.clone();
                if let Some(browser) = browser {
                    crate::close_soon(browser);
                }
                return;
            }
            if let Some(browser) = browser {
                self.shared.arrived(browser.clone());
            }
            if self.shared.browser.borrow().is_none() {
                return;
            }
            if let (Some(dark), Some(host)) = (crate::dark(), self.shared.host()) {
                scheme(&host, dark);
            }
            self.shared.zoom(true);
            if let Some(host) = self.shared.host() {
                host.was_hidden(c_int::from(self.shared.hidden.get()));
                if self.shared.has_keys.get() {
                    host.set_focus(1);
                }
            }
            self.shared.tell();
        }

        fn on_before_close(&self, browser: Option<&mut Browser>) {
            self.shared.ended(browser.map(|browser| &*browser));
        }
    }
}

wrap_focus_handler! {
    struct PageFocus {
        shared: Rc<Shared>,
    }

    impl FocusHandler {
        fn on_set_focus(&self, _browser: Option<&mut Browser>, _source: FocusSource) -> c_int {
            c_int::from(!self.shared.has_keys.get())
        }

        fn on_take_focus(&self, _browser: Option<&mut Browser>, next: c_int) {
            self.shared.take_focus.set(Some(next != 0));
            self.shared.tell();
        }
    }
}

wrap_load_handler! {
    struct PageLoad {
        shared: Rc<Shared>,
    }

    impl LoadHandler {
        fn on_loading_state_change(
            &self,
            _browser: Option<&mut Browser>,
            is_loading: c_int,
            can_go_back: c_int,
            can_go_forward: c_int,
        ) {
            let mut state = self.shared.state.borrow_mut();
            state.loading = is_loading != 0;
            state.can_go_back = can_go_back != 0;
            state.can_go_forward = can_go_forward != 0;
            self.shared.tell();
        }

        fn on_load_start(&self, browser: Option<&mut Browser>, frame: Option<&mut Frame>, _transition_type: TransitionType) {
            takes_back_what_chromium_counted(browser, frame.as_deref());
            if let Some(frame) = frame.filter(|frame| frame.is_main() == 1) {
                self.shared.asks.loaded(&CefString::from(&frame.url()).to_string());
                self.shared.tell();
                crate::zoom::tell(frame, self.shared.app_zoom.get());
                self.shared.zoom(true);
            }
        }

        fn on_load_end(&self, _browser: Option<&mut Browser>, frame: Option<&mut Frame>, http_status_code: c_int) {
            let Some(frame) = frame.filter(|frame| frame.is_main() == 1) else {
                return;
            };
            crate::zoom::tell(frame, self.shared.app_zoom.get());
            let status = u16::try_from(http_status_code).unwrap_or_default();
            self.shared.state.borrow_mut().loaded = Some(crate::Loaded::Answered(status));
            self.shared.tell();
        }

        fn on_load_error(
            &self,
            _browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            error_code: Errorcode,
            _error_text: Option<&CefString>,
            failed_url: Option<&CefString>,
        ) {
            let main = frame.is_some_and(|frame| frame.is_main() == 1);
            if main {
                let failed_url = failed_url.map(CefString::to_string).unwrap_or_default();
                self.shared.unsent(&failed_url);
            }
            let failed = main && error_code != Errorcode::ABORTED;
            if failed {
                self.shared.state.borrow_mut().loaded = Some(crate::Loaded::Failed);
                self.shared.tell();
            }
        }
    }
}

wrap_resource_request_handler! {
    struct Fence;

    impl ResourceRequestHandler {
        fn on_before_resource_load(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            request: Option<&mut Request>,
            _callback: Option<&mut Callback>,
        ) -> ReturnValue {
            match crate::private(&address(request)) {
                true => ReturnValue::CANCEL,
                false => ReturnValue::CONTINUE,
            }
        }

        fn on_resource_redirect(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            _request: Option<&mut Request>,
            _response: Option<&mut Response>,
            new_url: Option<&mut CefString>,
        ) {
            let Some(new_url) = new_url else {
                return;
            };
            let private = crate::private(&new_url.to_string());
            if private {
                *new_url = "about:blank".into();
            }
        }
    }
}

wrap_request_context_handler! {
    struct Gate;

    impl RequestContextHandler {
        #[allow(clippy::too_many_arguments)]
        fn resource_request_handler(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            _request: Option<&mut Request>,
            _is_navigation: c_int,
            _is_download: c_int,
            _request_initiator: Option<&CefString>,
            _disable_default_handling: Option<&mut c_int>,
        ) -> Option<ResourceRequestHandler> {
            Some(Fence::new())
        }
    }
}

wrap_request_handler! {
    struct PageRequest {
        shared: Rc<Shared>,
    }

    impl RequestHandler {
        fn on_render_process_terminated(
            &self,
            _browser: Option<&mut Browser>,
            _status: TerminationStatus,
            _error_code: c_int,
            _error_string: Option<&CefString>,
        ) {
            let mut state = self.shared.state.borrow_mut();
            state.loading = false;
            state.loaded = Some(crate::Loaded::Failed);
            self.shared.tell();
        }

        // every navigation of the page itself (a link, a script, a
        // redirect) is held to the rule; frames inside it are the page's
        fn on_before_browse(
            &self,
            _browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            request: Option<&mut Request>,
            user_gesture: c_int,
            _is_redirect: c_int,
        ) -> c_int {
            if frame.is_none_or(|frame| frame.is_main() != 1) {
                return 0;
            }
            let kind = request
                .as_ref()
                .map_or(0, |request| request.transition_type().get_raw());
            let direct = kind & TransitionType::DIRECT_LOAD_FLAG.get_raw() != 0;
            let reload = kind & TransitionType::SOURCE_MASK.get_raw() == TransitionType::RELOAD.get_raw();
            let url = address(request);
            let held = fenced_out(&self.shared, &url, user_gesture);
            let crosses = crate::loadable(&url) && crate::scheme::ours(&url) != self.shared.fenced;
            let moves = self.shared.fenced && !direct && !reload && crate::scheme::ours(&url);
            let leaves = !held && (crate::scheme::leaves(&url) || crosses || moves);
            if leaves {
                self.shared.unsent(&url);
                *self.shared.leave.borrow_mut() = Some(url);
                self.shared.tell();
                return 1;
            }
            let loads = !held && self.shared.opens(&url);
            if loads {
                return 0;
            }
            let private = self.shared.fenced && crate::private(&url);
            let refusal = match (private, held) {
                (true, _) => crate::page::Refusal::Private,
                (false, true) => crate::page::Refusal::Unclicked,
                (false, false) => crate::page::Refusal::Unloadable,
            };
            self.shared.unsent(&url);
            *self.shared.refused.borrow_mut() = Some((url, refusal));
            self.shared.tell();
            1
        }

        // a middle click or a "new tab" opens in the page itself
        fn on_open_urlfrom_tab(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            target_url: Option<&CefString>,
            _target_disposition: WindowOpenDisposition,
            user_gesture: c_int,
        ) -> c_int {
            redirect(&self.shared, target_url, user_gesture);
            1
        }
    }
}

wrap_download_handler! {
    struct PageDownload {
        shared: Rc<Shared>,
    }

    impl DownloadHandler {
        fn can_download(
            &self,
            _browser: Option<&mut Browser>,
            _url: Option<&CefString>,
            _request_method: Option<&CefString>,
        ) -> c_int {
            c_int::from(crate::downloads::may_download(self.shared.fenced))
        }

        fn on_before_download(
            &self,
            _browser: Option<&mut Browser>,
            download_item: Option<&mut DownloadItem>,
            suggested_name: Option<&CefString>,
            callback: Option<&mut BeforeDownloadCallback>,
        ) -> c_int {
            let (Some(item), Some(callback)) = (download_item, callback) else {
                return 0;
            };
            let folder = crate::downloads::folder();
            let _ = std::fs::create_dir_all(&folder);
            let suggested = suggested_name.map(CefString::to_string).unwrap_or_default();
            let path = self
                .shared
                .downloads
                .borrow_mut()
                .begin(item.id(), &folder, &suggested);
            let path = path.to_string_lossy().into_owned();
            callback.cont(Some(&path.as_str().into()), 0);
            self.shared.tell();
            1
        }

        fn on_download_updated(
            &self,
            _browser: Option<&mut Browser>,
            download_item: Option<&mut DownloadItem>,
            _callback: Option<&mut DownloadItemCallback>,
        ) {
            let Some(item) = download_item else {
                return;
            };
            let told = crate::downloads::Told {
                id: item.id(),
                received: item.received_bytes(),
                total: item.total_bytes(),
                complete: item.is_complete() == 1,
                stopped: item.is_canceled() == 1 || item.is_interrupted() == 1,
            };
            if self.shared.downloads.borrow_mut().update(told) {
                self.shared.tell();
            }
        }
    }
}

wrap_jsdialog_handler! {
    struct PageDialog {
        shared: Rc<Shared>,
    }

    impl JsdialogHandler {
        fn on_before_unload_dialog(
            &self,
            browser: Option<&mut Browser>,
            _message_text: Option<&CefString>,
            _is_reload: c_int,
            callback: Option<&mut JsdialogCallback>,
        ) -> c_int {
            if !self.shared.leaving(browser.map(|browser| &*browser)) {
                return 0;
            }
            if let Some(callback) = callback {
                callback.cont(1, None);
            }
            1
        }
    }
}

wrap_permission_handler! {
    struct PagePermission {
        shared: Rc<Shared>,
    }

    impl PermissionHandler {
        fn on_request_media_access_permission(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            requesting_origin: Option<&CefString>,
            requested_permissions: u32,
            callback: Option<&mut MediaAccessCallback>,
        ) -> c_int {
            let Some(callback) = callback else {
                return 0;
            };
            let site = requesting_origin.map(CefString::to_string).unwrap_or_default();
            let kinds = crate::asks::of_media(requested_permissions);
            let callback = crate::asks::Callback::Media(callback.clone(), requested_permissions);
            self.shared.asks.ask(site, kinds, callback);
            self.shared.tell();
            1
        }

        fn on_show_permission_prompt(
            &self,
            _browser: Option<&mut Browser>,
            prompt_id: u64,
            requesting_origin: Option<&CefString>,
            requested_permissions: u32,
            callback: Option<&mut PermissionPromptCallback>,
        ) -> c_int {
            let Some(callback) = callback else {
                return 0;
            };
            let site = requesting_origin.map(CefString::to_string).unwrap_or_default();
            let kinds = crate::asks::of_prompt(requested_permissions);
            let callback = crate::asks::Callback::Prompt(prompt_id, callback.clone());
            self.shared.asks.ask(site, kinds, callback);
            self.shared.tell();
            1
        }

        fn on_dismiss_permission_prompt(
            &self,
            browser: Option<&mut Browser>,
            prompt_id: u64,
            _result: PermissionRequestResult,
        ) {
            self.shared.asks.dismissed(prompt_id);
            self.shared.tell();
            let page = browser.as_ref().and_then(|browser| browser.main_frame());
            takes_back_what_chromium_counted(browser, page.as_ref());
        }
    }
}

fn takes_back_what_chromium_counted(browser: Option<&mut Browser>, frame: Option<&Frame>) {
    let host = browser.and_then(|browser| browser.host());
    let context = host.and_then(|host| host.request_context());
    if let (Some(context), Some(frame)) = (context, frame) {
        let site = CefString::from(&frame.url()).to_string();
        post_task(ThreadId::UI, Some(&mut Uncounted::new(context, site)));
    }
}

wrap_task! {
    struct Uncounted {
        context: RequestContext,
        site: String,
    }

    impl Task {
        fn execute(&self) {
            let counted = ContentSettingTypes::PERMISSION_AUTOBLOCKER_DATA;
            let site = self.site.as_str().into();
            self.context.set_website_setting(Some(&site), None, counted, None);
        }
    }
}

wrap_client! {
    struct PageClient {
        render: RenderHandler,
        display: DisplayHandler,
        life: LifeSpanHandler,
        focus: FocusHandler,
        load: LoadHandler,
        request: RequestHandler,
        shared: Rc<Shared>,
    }

    impl Client {
        fn on_process_message_received(
            &self,
            browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            _source_process: ProcessId,
            message: Option<&mut ProcessMessage>,
        ) -> c_int {
            let Some(message) = message else {
                return 0;
            };
            let name = CefString::from(&message.name()).to_string();
            if name == crate::socket::MESSAGE {
                if self.shared.current(browser.map(|browser| &*browser)) {
                    self.shared.heard(crate::socket::received(message));
                }
                return 1;
            }
            if name != crate::scheme::HEIGHT {
                return 0;
            }
            let Some(arguments) = message.argument_list() else {
                return 0;
            };
            self.shared.state.borrow_mut().height = u32::try_from(arguments.int(0)).ok();
            self.shared.tell();
            1
        }

        fn render_handler(&self) -> Option<RenderHandler> {
            Some(self.render.clone())
        }

        fn display_handler(&self) -> Option<DisplayHandler> {
            Some(self.display.clone())
        }

        fn life_span_handler(&self) -> Option<LifeSpanHandler> {
            Some(self.life.clone())
        }

        fn focus_handler(&self) -> Option<FocusHandler> {
            Some(self.focus.clone())
        }

        fn load_handler(&self) -> Option<LoadHandler> {
            Some(self.load.clone())
        }

        fn request_handler(&self) -> Option<RequestHandler> {
            Some(self.request.clone())
        }

        fn context_menu_handler(&self) -> Option<ContextMenuHandler> {
            Some(crate::menu::PageMenu::new(self.shared.clone()))
        }

        fn download_handler(&self) -> Option<DownloadHandler> {
            Some(PageDownload::new(self.shared.clone()))
        }

        fn permission_handler(&self) -> Option<PermissionHandler> {
            Some(PagePermission::new(self.shared.clone()))
        }

        fn find_handler(&self) -> Option<FindHandler> {
            Some(PageFind::new(self.shared.clone()))
        }

        fn jsdialog_handler(&self) -> Option<JsdialogHandler> {
            Some(PageDialog::new(self.shared.clone()))
        }
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests;
