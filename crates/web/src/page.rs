//! One browser drawn into gpui: a [`Page`] entity, what its CEF callbacks
//! leave it ([`Shared`]), its frames painted (`frame.rs`), and the
//! pointer, keys, text and IME it forwards.

use std::cell::{Cell, RefCell};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use cef::{ImplBrowser as _, ImplBrowserHost as _, ImplFrame as _};
use ducktape_locale::{Phrase, Tongue, Words, phrase};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::{Leave, PageState};

#[derive(Clone, Copy)]
pub(crate) enum Refusal {
    Private,
    Unclicked,
    Unloadable,
}

/// A window the page's script opened, its browser on the way, and the size it asked for.
pub(crate) struct OpenedWindow {
    shared: Rc<Shared>,
    size: Option<(i32, i32)>,
}

/// What a page's CEF callbacks (main thread, inside CEF's work)
/// leave for the gpui side, and what the gpui side tells them back.
pub(crate) struct Shared {
    pub(crate) browser: RefCell<Option<cef::Browser>>,
    /// The page's profile directory: its cookies and cache.
    profile: PathBuf,
    /// The address to open once the engine can make the browser.
    pending: RefCell<Option<String>>,
    /// A browser was made, so one must be closed.
    made: Cell<bool>,
    pub(crate) closed: Cell<bool>,
    pub(crate) closing: Cell<bool>,
    pub(crate) hidden: Cell<bool>,
    /// The page's size in CEF's view pixels, for `view_rect`.
    pub(crate) size: Cell<(i32, i32)>,
    pub(crate) scale: Cell<f32>,
    pub(crate) zoom: Cell<Option<f64>>,
    pub(crate) page_zoom: Cell<f64>,
    pub(crate) app_zoom: Cell<f64>,
    pub(crate) finding: RefCell<String>,
    pub(crate) icon_url: RefCell<String>,
    pub(crate) fullscreen: Cell<bool>,
    pub(crate) asks: RefCell<crate::asks::Asks>,
    /// The newest frame CEF painted, not yet shown.
    pub(crate) frames: crate::frame::Frames,
    pub(crate) popup: crate::frame::Frames,
    /// The `<select>` popup's rect in page coordinates, while it is open.
    pub(crate) popup_rect: Cell<Option<PopupRect>>,
    pub(crate) dirty: Cell<bool>,
    pub(crate) has_keys: Cell<bool>,
    /// `on_take_focus`: Tab ran off the page's end (`true`) or start.
    pub(crate) take_focus: Cell<Option<bool>>,
    /// The pointer the page wants over its box ([`crate::cursor`]).
    pub(crate) cursor: Cell<CursorStyle>,
    /// A right-click's menu, not yet drawn ([`crate::menu`]).
    pub(crate) menu: RefCell<Option<crate::menu::Asked>>,
    pub(crate) state: RefCell<PageState>,
    /// An address the rule refused: the page says so until it moves.
    pub(crate) refused: RefCell<Option<(String, Refusal)>>,
    /// A popup's or a new tab's address, opened here instead.
    pub(crate) redirect: RefCell<Option<String>>,
    pub(crate) leave: RefCell<Option<String>>,
    pub(crate) opened_window: RefCell<Option<OpenedWindow>>,
    pub(crate) downloads: RefCell<crate::downloads::Downloads>,
    /// The page's accessibility tree, while the app's accessibility is on.
    pub(crate) a11y: crate::a11y::Accessibility,
    pub(crate) fenced: bool,
    owned: Option<String>,
    pub(crate) serves: RefCell<Vec<String>>,
    sockets: RefCell<Vec<crate::SocketHeard>>,
    bridge: RefCell<crate::socket::Bridge>,
    /// The served prefixes and address the browser was asked for with.
    asked: RefCell<(Vec<String>, String)>,
    pub(crate) sent: RefCell<Option<String>>,
    /// Browsers given up for a new one (their serves changed): closing,
    /// and nothing they say is the page's any more.
    retired: RefCell<Vec<std::os::raw::c_int>>,
}

impl Shared {
    pub(crate) fn new(profile: PathBuf, url: &str, hidden: bool, scale: f32) -> Self {
        let asks = RefCell::new(crate::asks::Asks::new(crate::answers(&profile)));
        Self {
            browser: RefCell::default(),
            profile,
            pending: RefCell::default(),
            made: Cell::default(),
            closed: Cell::default(),
            closing: Cell::default(),
            hidden: Cell::new(hidden),
            size: Cell::new((800, 600)),
            scale: Cell::new(scale),
            zoom: Cell::default(),
            page_zoom: Cell::new(1.),
            app_zoom: Cell::new(1.),
            finding: RefCell::default(),
            icon_url: RefCell::default(),
            fullscreen: Cell::default(),
            asks,
            frames: crate::frame::Frames::default(),
            popup: crate::frame::Frames::default(),
            popup_rect: Cell::default(),
            dirty: Cell::default(),
            has_keys: Cell::default(),
            take_focus: Cell::default(),
            cursor: Cell::default(),
            menu: RefCell::default(),
            state: RefCell::default(),
            refused: RefCell::default(),
            redirect: RefCell::default(),
            leave: RefCell::default(),
            opened_window: RefCell::default(),
            downloads: RefCell::default(),
            a11y: Default::default(),
            fenced: crate::scheme::ours(url),
            owned: crate::owned(url).then(|| url.to_owned()),
            serves: RefCell::default(),
            sockets: RefCell::default(),
            bridge: RefCell::default(),
            asked: RefCell::default(),
            sent: RefCell::default(),
            retired: RefCell::default(),
        }
    }

    pub(crate) fn open_window(&self, address: String, size: Option<(i32, i32)>) -> Rc<Shared> {
        let opened = Rc::new(Shared::new(
            self.profile.clone(),
            &address,
            self.hidden.get(),
            self.scale.get(),
        ));
        opened.made.set(true);
        *opened.asked.borrow_mut() = (Vec::new(), address);
        let window = OpenedWindow {
            shared: opened.clone(),
            size,
        };
        *self.opened_window.borrow_mut() = Some(window);
        self.tell();
        opened
    }

    pub(crate) fn density(&self) -> Density {
        density(self.scale.get())
    }

    pub(crate) fn zoom(&self, again: bool) {
        let app = self.app_zoom.get();
        let level = crate::zoom::level(app * f64::from(self.density().view) * self.page_zoom.get());
        if let (true, Some(host)) = (rezoom(&self.zoom, level, again), self.host()) {
            host.set_zoom_level(level);
        }
    }

    pub(crate) fn tell(&self) {
        self.dirty.set(true);
        crate::tell();
    }

    pub(crate) fn heard(&self, received: Option<crate::socket::Received>) {
        use crate::socket::Received;
        let heard = match received {
            Some(Received::One {
                token,
                socket,
                heard,
            }) => (self.bridge.borrow_mut().heard(token, socket, heard))
                .into_iter()
                .collect(),
            Some(Received::Gone(token)) => self.bridge.borrow_mut().gone(&token),
            Some(Received::Context) => self.bridge.borrow_mut().began(),
            None => Vec::new(),
        };
        self.sockets.borrow_mut().extend(heard);
        self.tell();
    }

    pub(crate) fn unsent(&self, url: &str) {
        let parsed = |address: &str| url::Url::parse(address).ok();
        let ended = parsed(url);
        let mut sent = self.sent.borrow_mut();
        let was_sent = ended.is_some() && sent.as_deref().and_then(parsed) == ended;
        if was_sent {
            sent.take();
        }
    }

    /// Whether `browser` is the page's own, not one given up for a new one.
    pub(crate) fn current(&self, browser: Option<&cef::Browser>) -> bool {
        let id = browser.map(|browser| browser.identifier());
        !id.is_some_and(|id| self.retired.borrow().contains(&id))
    }

    pub(crate) fn leaving(&self, browser: Option<&cef::Browser>) -> bool {
        self.closing.get() || !self.current(browser)
    }

    /// `browser` came: the page's, unless the serves changed while it was
    /// being made, when it is given up for one made with them.
    pub(crate) fn arrived(&self, browser: cef::Browser) {
        let asked = self.asked.borrow().clone();
        if asked.0 != *self.serves.borrow() {
            self.remake(browser, asked.1);
            return;
        }
        *self.browser.borrow_mut() = Some(browser);
    }

    /// `browser` closed: the page's own closing closes the page.
    pub(crate) fn ended(&self, browser: Option<&cef::Browser>) {
        let id = browser.map(|browser| browser.identifier());
        let mut retired = self.retired.borrow_mut();
        if let Some(at) = id.and_then(|id| retired.iter().position(|old| *old == id)) {
            retired.remove(at);
            return;
        }
        self.closed.set(true);
        self.tell();
    }

    /// Gives the page's browser up for a new one at the address it is at, which paints on the
    /// CPU: `browser`, the page's own, handed over a shared texture that was refused.
    pub(crate) fn paint_on_cpu(&self, browser: Option<&cef::Browser>) {
        let held = self.browser.borrow().as_ref().map(|held| held.identifier());
        let painted = browser.map(|browser| browser.identifier());
        let is_held = held.is_some() && held == painted;
        if is_held {
            self.remake_current();
        }
    }

    fn remake_current(&self) {
        let browser = self.browser.borrow_mut().take();
        let Some(browser) = browser else {
            return;
        };
        let sent = self.sent.borrow_mut().take();
        let address = sent.unwrap_or_else(|| {
            (browser.main_frame())
                .map(|frame| cef::CefString::from(&frame.url()).to_string())
                .unwrap_or_default()
        });
        self.remake(browser, address);
    }

    /// Gives `browser` up for a new one made with the page's served prefixes
    /// now, opening the address asked for since or else `address`: a
    /// renderer only ever learns its browser's list as it is made, so a
    /// changed list is a new browser, never a told one. Its sockets close.
    fn remake(&self, browser: cef::Browser, address: String) {
        self.retired.borrow_mut().push(browser.identifier());
        self.a11y.forgets();
        let address = if address.is_empty() {
            self.asked.borrow().1.clone()
        } else {
            address
        };
        let mut pending = self.pending.borrow_mut();
        if pending.is_none() && !address.is_empty() {
            *pending = Some(address);
        }
        drop(pending);
        self.made.set(false);
        let closed = self.bridge.borrow_mut().began();
        self.sockets.borrow_mut().extend(closed);
        crate::close_soon(browser);
        self.tell();
    }

    pub(crate) fn opens(&self, url: &str) -> bool {
        let its_own = self.owned.as_deref() == Some(url);
        crate::loadable(url) || its_own
    }

    /// Runs `function` on the socket the page knows as `socket`, in its own
    /// document, if it is still open there.
    fn command(&self, function: &str, socket: u32, text: Option<&str>, closing: bool) {
        let to = if closing {
            self.bridge.borrow_mut().close(socket)
        } else {
            self.bridge.borrow().to(socket)
        };
        if let Some((token, own)) = to {
            self.run(&crate::socket::call(function, &token, own, text));
        }
    }

    fn run(&self, code: &str) {
        let frame = self.browser.borrow().as_ref().and_then(|b| b.main_frame());
        if let Some(frame) = frame {
            frame.execute_java_script(Some(&code.into()), None, 0);
        }
    }

    pub(crate) fn set_focus(&self, focused: bool) {
        self.has_keys.set(focused);
        if let Some(host) = self.host() {
            host.set_focus(i32::from(focused));
        }
    }

    pub(crate) fn host(&self) -> Option<cef::BrowserHost> {
        self.browser.borrow().as_ref()?.host()
    }

    fn is_on_screen(&self) -> bool {
        !self.hidden.get() && !self.closing.get()
    }

    /// Chromium sends the tree of a page that is on screen and has loaded, and the next frame that holds
    /// the page tells it.
    pub(crate) fn owes_its_tree(&self, windows: &[WindowId]) -> bool {
        let state = self.state.borrow();
        let is_answered = matches!(state.loaded, Some(crate::Loaded::Answered(_)));
        let sends_one = self.is_on_screen() && is_answered && !state.loading;
        sends_one && self.a11y.is_owed_in(windows)
    }

    pub(crate) fn show_again(&self) {
        if let (true, Some(host)) = (self.is_on_screen(), self.host()) {
            self.tell_hidden(&host, true);
            self.tell_hidden(&host, false);
        }
    }

    fn tell_hidden(&self, host: &cef::BrowserHost, hidden: bool) {
        crate::handlers::hide(host, hidden);
        if !hidden {
            crate::a11y::asks_again(self);
        }
    }

    pub(crate) fn started(&self) -> bool {
        self.made.get()
    }

    /// A browser was made and has not closed.
    pub(crate) fn open(&self) -> bool {
        self.made.get() && !self.closed.get()
    }

    pub(crate) fn close(&self) {
        self.closing.set(true);
        self.pending.borrow_mut().take();
        let browser = self.browser.borrow().clone();
        if let Some(browser) = browser {
            crate::close_soon(browser);
        }
        crate::tell();
    }

    /// Drops the references CEF must not outlive.
    pub(crate) fn forget(&self) {
        self.browser.borrow_mut().take();
        self.frames.clear();
        self.popup.clear();
    }

    /// Asks for the browser of the pending address, in its profile's
    /// request context (`context`), once; it arrives in `on_after_created`.
    /// An address asked for before it arrived goes to it once it has. The
    /// address is held to [`crate::loadable`] here, at the call, as in
    /// [`Page::load`]: CEF runs `LoadURL("javascript:...")` without asking
    /// `on_before_browse`.
    pub(crate) fn create(
        self: &Rc<Self>,
        context: impl FnOnce(&Path, bool) -> Option<cef::RequestContext>,
    ) {
        let pending = || {
            self.pending
                .borrow_mut()
                .take()
                .filter(|url| self.opens(url))
        };
        if self.made.get() {
            let frame = self.browser.borrow().as_ref().and_then(|b| b.main_frame());
            if let Some(frame) = frame
                && let Some(url) = pending()
            {
                frame.load_url(Some(&url.as_str().into()));
            }
            return;
        }
        let Some(url) = pending() else {
            return;
        };
        *self.asked.borrow_mut() = (self.serves.borrow().clone(), url.clone());
        self.made.set(crate::handlers::create(
            self,
            &url,
            context(&self.profile, self.fenced),
        ));
    }
}

/// The page's downloads across its foot, newest last: each one's name, how far it has got,
/// and once it ended a way to show it in the file manager and to put its row away.
fn downloads_bar(rows: &[crate::downloads::Download], cx: &mut Context<Page>) -> AnyElement {
    let t = Tongue::of(cx);
    let shows_in = match cfg!(target_os = "macos") {
        true => t.says("Show in Finder", "Finder에서 보기"),
        false => t.says("Show in folder", "폴더에서 보기"),
    };
    let dismisses = t.says("Dismiss", "닫기");
    let colors = cx.theme().colors;
    let rows = rows.iter().map(|row| {
        let id = u64::from(row.id);
        let said = row.progress.said(t);
        let fraction = row.progress.fraction();
        let saved = row.progress == crate::downloads::Progress::Saved;
        let ended = row.progress.ended();
        let path = row.path.clone();
        let dismissed = row.id;
        div()
            .id(("web-download", id))
            .role(Role::Status)
            .aria_label(format!("{}: {said}", row.name))
            .flex()
            .items_center()
            .gap_2()
            .child(div().flex_1().min_w_0().truncate().child(row.name.clone()))
            .child(div().w(px(120.)).h(px(4.)).bg(colors.muted).when_some(
                fraction,
                |track, fraction| {
                    track.child(div().h_full().w(relative(fraction)).bg(colors.progress_bar))
                },
            ))
            .child(div().text_color(colors.muted_foreground).child(said))
            .when(saved, |row| {
                row.child(
                    div()
                        .id(("web-download-show", id))
                        .role(Role::Button)
                        .aria_label(shows_in.clone())
                        .cursor_pointer()
                        .text_color(colors.link)
                        .on_click(
                            cx.listener(move |_, _: &ClickEvent, _, cx| cx.reveal_path(&path)),
                        )
                        .child(shows_in.clone()),
                )
            })
            .when(ended, |row| {
                row.child(
                    div()
                        .id(("web-download-dismiss", id))
                        .role(Role::Button)
                        .aria_label(dismisses.clone())
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .px_1()
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            this.shared.downloads.borrow_mut().dismiss(dismissed);
                            cx.notify();
                        }))
                        .child(
                            svg()
                                .path("icons/x.svg")
                                .size(px(14.))
                                .text_color(colors.muted_foreground),
                        ),
                )
            })
    });
    let rows: Vec<_> = rows.collect();
    div()
        .id("web-downloads")
        .absolute()
        .bottom_0()
        .left_0()
        .right_0()
        .flex()
        .flex_col()
        .gap_1()
        .px_2()
        .py_1()
        .text_sm()
        .bg(colors.popover)
        .text_color(colors.popover_foreground)
        .border_t_1()
        .border_color(colors.border)
        .cursor_default()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_mouse_up(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .children(rows)
        .into_any_element()
}

/// One browser drawn into gpui, under one profile (cookies, cache). Made
/// with the address it opens; moved with [`Page::load`], [`Page::back`],
/// [`Page::forward`], [`Page::reload`] and [`Page::stop`]; emits its
/// [`PageState`] as it changes; closed when dropped.
pub struct Page {
    shared: Rc<Shared>,
    /// The window its pane is in, as its owner says ([`Page::set_window`]).
    window: AnyWindowHandle,
    focus: FocusHandle,
    shown: Option<crate::frame::Frame>,
    popup_shown: Option<crate::frame::Frame>,
    /// The canvas origin in window coordinates, for mouse positions.
    origin: Rc<Cell<Point<Pixels>>>,
    /// The composition CEF holds, in UTF-16 units of the marked text.
    marked: Option<Range<usize>>,
    key_down_awaiting_text: Cell<Option<(i32, u32)>>,
    /// The context menu on screen.
    menu: Option<crate::menu::Open>,
    told: PageState,
    hidden_by_owner: bool,
    window_hidden: bool,
    dragging: bool,
    opened: Option<Opened>,
    pinched: crate::wheel::Carry,
    scrolled: crate::wheel::Carry,
    _in_window: [Subscription; 4],
}

/// A window the page opened, drawn in a pane over it until it closes.
struct Opened {
    page: Entity<Page>,
    shared: Rc<Shared>,
    size: Option<(i32, i32)>,
    _events: [Subscription; 2],
}

impl EventEmitter<PageState> for Page {}

impl EventEmitter<Leave> for Page {}

impl EventEmitter<crate::SocketHeard> for Page {}

impl Page {
    /// A page opening `url`, its cookies and cache in `profile`. Every
    /// profile directory sits in one parent, CEF's root cache, which the
    /// first page starts CEF with.
    pub fn new(url: &str, profile: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let root = profile.parent().unwrap_or(&profile).to_path_buf();
        crate::start(&root, cx);
        let shared = Rc::new(Shared::new(
            profile,
            url,
            !window.is_visible(),
            window.scale_factor(),
        ));
        let mut page = Self::drawing(shared, window, cx);
        page.load(url, cx);
        page
    }

    fn drawing(shared: Rc<Shared>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        if crate::refused().is_none() {
            crate::register(cx.weak_entity(), shared.clone());
        }
        let focus = cx.focus_handle().tab_stop(true);
        let _in_window = Self::hears(&focus, window, cx);
        Self {
            shared,
            window: window.window_handle(),
            focus,
            shown: None,
            popup_shown: None,
            origin: Rc::default(),
            marked: None,
            key_down_awaiting_text: Cell::new(None),
            menu: None,
            told: PageState::default(),
            hidden_by_owner: false,
            window_hidden: !window.is_visible(),
            dragging: false,
            opened: None,
            pinched: crate::wheel::Carry::default(),
            scrolled: crate::wheel::Carry::default(),
            _in_window,
        }
    }

    fn hears(
        focus: &FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> [Subscription; 4] {
        [
            cx.on_focus(focus, window, |this: &mut Self, _, _| {
                this.shared.set_focus(true);
            }),
            // the page's own menu holds the keys for the page: CEF keeps
            // its focus, else it drops the edit command chosen there
            cx.on_blur(focus, window, |this: &mut Self, window, cx| {
                if this
                    .menu
                    .as_ref()
                    .is_some_and(|menu| menu.has_keys(window, cx))
                {
                    return;
                }
                this.shared.set_focus(false);
            }),
            cx.observe_window_visibility(window, |this: &mut Self, visibility, _, _| {
                this.window_hidden = !visibility.is_visible();
                this.tell_hidden();
            }),
            cx.on_release_in(window, |this: &mut Self, window, _| this.leaves(window)),
        ]
    }

    /// The page's pane is in `window` now, popped out of another or back into it. Said by whoever places
    /// the pane, as it does, so either window may be the one being updated: the page moves once it is not.
    pub fn set_window(&mut self, window: AnyWindowHandle, cx: &mut Context<Self>) {
        let left = std::mem::replace(&mut self.window, window);
        if left == window {
            return;
        }
        if let Some(opened) = &self.opened {
            opened
                .page
                .update(cx, |page, cx| page.set_window(window, cx));
        }
        let page = cx.weak_entity();
        cx.defer(move |cx| {
            let _ = left.update(cx, |_, window, cx| {
                page.update(cx, |page, _| page.leaves(window))
            });
            let _ = window.update(cx, |_, window, cx| {
                page.update(cx, |page, cx| page.enters(window, cx))
            });
        });
    }

    fn leaves(&self, window: &mut Window) {
        for frame in [&self.shown, &self.popup_shown].into_iter().flatten() {
            frame.clone().release(None, window);
        }
    }

    fn enters(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self._in_window = Self::hears(&self.focus, window, cx);
        self.menu = None;
        self.shared.set_focus(self.focus.is_focused(window));
        self.window_hidden = !window.is_visible();
        self.tell_hidden();
        self.settled_in(window, cx);
        cx.notify();
    }

    /// Opens `url`, if [`crate::loadable`] or the page its owner wrote itself; else the page
    /// says it was refused and stays where it is.
    pub fn load(&mut self, url: &str, cx: &mut Context<Self>) {
        if !self.shared.opens(url) {
            *self.shared.refused.borrow_mut() = Some((url.to_owned(), Refusal::Unloadable));
            cx.notify();
            return;
        }
        self.shared.refused.borrow_mut().take();
        match self
            .shared
            .browser
            .borrow()
            .as_ref()
            .and_then(|b| b.main_frame())
        {
            Some(frame) => {
                frame.load_url(Some(&url.into()));
                *self.shared.sent.borrow_mut() = Some(url.to_owned());
            }
            None => {
                *self.shared.pending.borrow_mut() = Some(url.to_owned());
                crate::tell();
            }
        }
        cx.notify();
    }

    /// The WebSocket addresses this page's owner serves, by prefix: a
    /// socket the page opens to one is the owner's, not the network's. A
    /// change after the page's browser was made makes it a new browser with
    /// the new list, at the address asked for next or else the one it is at,
    /// and closes the sockets the old one had.
    pub fn serve(&mut self, prefixes: Vec<String>) {
        if *self.shared.serves.borrow() == prefixes {
            return;
        }
        *self.shared.serves.borrow_mut() = prefixes;
        self.shared.remake_current();
    }

    pub fn accept(&self, socket: u32) {
        self.shared.command("accept", socket, None, false);
    }

    pub fn send(&self, socket: u32, text: &str) {
        self.shared.command("message", socket, Some(text), false);
    }

    pub fn close(&self, socket: u32) {
        self.shared.command("close", socket, None, true);
    }

    pub fn back(&self) {
        if let Some(browser) = self.shared.browser.borrow().as_ref() {
            browser.go_back();
        }
    }

    pub fn forward(&self) {
        if let Some(browser) = self.shared.browser.borrow().as_ref() {
            browser.go_forward();
        }
    }

    pub fn reload(&self) {
        if let Some(browser) = self.shared.browser.borrow().as_ref() {
            browser.reload();
        }
    }

    pub fn stop(&self) {
        if let Some(browser) = self.shared.browser.borrow().as_ref() {
            browser.stop_load();
        }
    }

    pub fn find(&self, text: &str, forward: bool) {
        if text.is_empty() {
            return self.unmark();
        }
        let again = *self.shared.finding.borrow() == text;
        self.shared.finding.replace(text.to_owned());
        if let Some(host) = self.shared.host() {
            let forward = std::os::raw::c_int::from(forward);
            host.find(
                Some(&text.into()),
                forward,
                0,
                std::os::raw::c_int::from(again),
            );
        }
    }

    fn unmark(&self) {
        self.shared.finding.borrow_mut().clear();
        self.shared.state.borrow_mut().found = None;
        if let Some(host) = self.shared.host() {
            host.stop_finding(1);
        }
        crate::tell();
    }

    pub fn zoom(&self, percent: u16) {
        self.shared.page_zoom.set(f64::from(percent) / 100.);
        self.shared.zoom(false);
    }

    pub fn follow_app_zoom(&self, factor: f64) {
        if self.shared.app_zoom.replace(factor) == factor {
            return;
        }
        self.shared.zoom(false);
        let browser = self.shared.browser.borrow();
        if let Some(frame) = browser.as_ref().and_then(|browser| browser.main_frame()) {
            crate::zoom::tell(&frame, factor);
        }
    }

    fn drag_moved(
        &mut self,
        event: &DragMoveEvent<ExternalPaths>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let inside = event.bounds.contains(&event.event.position);
        if !inside {
            return self.drag_left();
        }
        let Some(host) = self.shared.host() else {
            return;
        };
        let mouse = self.mouse(event.event.position, flags(&event.event.modifiers, None));
        match self.dragging {
            true => crate::handlers::drag_over(&host, &mouse),
            false => {
                crate::handlers::drag_enter(&host, event.drag(cx).paths(), &mouse);
                self.dragging = true;
            }
        }
    }

    fn drag_left(&mut self) {
        if !self.dragging {
            return;
        }
        self.dragging = false;
        if let Some(host) = self.shared.host() {
            crate::handlers::drag_leave(&host);
        }
    }

    fn dropped(&mut self, paths: &ExternalPaths, window: &Window) {
        let Some(host) = self.shared.host() else {
            return;
        };
        let mouse = self.mouse(window.mouse_position(), flags(&window.modifiers(), None));
        if !self.dragging {
            crate::handlers::drag_enter(&host, paths.paths(), &mouse);
        }
        self.dragging = false;
        crate::handlers::drop_files(&host, &mouse);
    }

    fn key_down(&mut self, event: &KeyDownEvent) {
        let leaves_fullscreen = self.shared.fullscreen.get() && event.keystroke.key == "escape";
        if !leaves_fullscreen {
            return self.key(&event.keystroke, true);
        }
        if let Some(host) = self.shared.host() {
            host.exit_fullscreen(1);
        }
    }

    fn modifiers_changed(&self, event: &ModifiersChangedEvent) {
        if let Some(host) = self.shared.host()
            && let Some(event) = modifier_key_event(event)
        {
            host.send_key_event(Some(&event));
        }
    }

    fn pinch(&mut self, event: &PinchEvent) {
        let Some(host) = self.shared.host() else {
            return;
        };
        let control = Modifiers {
            control: true,
            ..Default::default()
        };
        let mouse = self.mouse(event.position, flags(&control, None));
        let delta = crate::zoom::wheel(event.delta) * f64::from(self.shared.density().view);
        let started = matches!(event.phase, TouchPhase::Started);
        let (_, delta) = self.pinched.whole(started, 0., delta);
        host.send_mouse_wheel_event(Some(&mouse), 0, delta);
    }

    /// Where the page is, as last emitted.
    pub fn state(&self) -> &PageState {
        &self.told
    }

    pub fn notice(&self) -> Option<Phrase> {
        let (url, refusal) = self.shared.refused.borrow().clone()?;
        Some(match refusal {
            Refusal::Private => phrase(
                format!(
                    "An artifact reaches no address of this machine or a private network; not {url}"
                ),
                format!("아티팩트는 이 컴퓨터나 사설 네트워크의 주소에 접속할 수 없습니다: {url}"),
            ),
            Refusal::Unclicked => phrase(
                format!(
                    "An artifact opens another address only when you click a link to it; not {url}"
                ),
                format!("아티팩트는 링크를 눌렀을 때만 다른 주소를 엽니다: {url}"),
            ),
            Refusal::Unloadable => phrase(
                format!("Only http, https and duck pages open here; not {url}"),
                format!("여기서는 http, https, duck 페이지만 열립니다: {url}"),
            ),
        })
    }

    pub fn unavailable(&self) -> bool {
        crate::refused().is_some()
    }

    pub fn set_hidden(&mut self, hidden: bool, cx: &mut Context<Self>) {
        self.hidden_by_owner = hidden;
        self.tell_hidden();
        if let Some(opened) = &self.opened {
            opened
                .page
                .update(cx, |page, cx| page.set_hidden(hidden, cx));
        }
    }

    fn tell_hidden(&self) {
        let hidden = self.hidden_by_owner || self.window_hidden;
        let moved = self.shared.hidden.replace(hidden) != hidden;
        let Some(host) = self.shared.host() else {
            return;
        };
        if moved {
            self.shared.tell_hidden(&host, hidden);
            crate::tell();
        }
        if hidden {
            self.shared.frames.drop_buffers();
            self.shared.popup.drop_buffers();
        }
    }

    fn open(&self, opened: OpenedWindow, window: &mut Window, cx: &mut Context<Self>) -> Opened {
        let hidden = self.hidden_by_owner;
        let shared = opened.shared.clone();
        let page = cx.new(|cx| {
            let mut page = Page::drawing(shared, window, cx);
            page.set_hidden(hidden, cx);
            page
        });
        let focus = page.read(cx).focus.clone();
        window.focus(&focus, cx);
        Opened {
            _events: [
                cx.observe(&page, |_, _, cx| cx.notify()),
                cx.subscribe(&page, |_, _, leave: &Leave, cx| {
                    cx.emit(Leave(leave.0.clone()))
                }),
            ],
            page,
            shared: opened.shared,
            size: opened.size,
        }
    }

    /// After CEF told something, what takes the page's window, and waits in [`Shared`] while its pane is
    /// between two: the menu it asked for opened, the keys passed on where Tab ran off the page, a
    /// popup's address opened here.
    fn settled_in(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let asked = self.shared.menu.borrow_mut().take();
        if let Some(asked) = asked {
            let origin = self.origin.get();
            self.menu = Some(crate::menu::open(asked, &self.shared, origin, window, cx));
        }
        let ran_off = self.shared.take_focus.take();
        match ran_off.filter(|_| self.focus.is_focused(window)) {
            Some(true) => window.focus_next(cx),
            Some(false) => window.focus_prev(cx),
            None => {}
        }
        let opened_window = self.shared.opened_window.borrow_mut().take();
        if let Some(opened_window) = opened_window {
            self.opened = Some(self.open(opened_window, window, cx));
        }
    }

    /// After CEF told something, what takes no window: a popup that closed itself let go, an address
    /// that came back to the page loaded, what is the owner's emitted, the state among it if it moved,
    /// a redraw if CEF painted.
    fn settled(&mut self, cx: &mut Context<Self>) {
        let opened_closed = (self.opened.as_ref()).is_some_and(|opened| opened.shared.closed.get());
        if opened_closed {
            self.opened = None;
            cx.notify();
        }
        let redirect = self.shared.redirect.borrow_mut().take();
        if let Some(url) = redirect {
            self.load(&url, cx);
        }
        let leave = self.shared.leave.borrow_mut().take();
        if let Some(url) = leave {
            cx.emit(Leave(url));
        }
        let sockets = std::mem::take(&mut *self.shared.sockets.borrow_mut());
        for heard in sockets {
            cx.emit(heard);
        }
        let saved = self.shared.downloads.borrow_mut().take_saved();
        for path in saved {
            cx.reveal_path(&path);
        }
        let state = self.shared.state.borrow().clone();
        if state != self.told {
            self.told = state.clone();
            cx.emit(state);
        }
        if self.shared.dirty.replace(false) {
            cx.notify();
        }
    }

    pub(crate) fn settle(page: &WeakEntity<Self>, cx: &mut AsyncApp) {
        let Ok(window) = page.read_with(cx, |page, _| page.window) else {
            return;
        };
        let _ = window.update(cx, |_, window, cx| {
            page.update(cx, |page, cx| page.settled_in(window, cx))
        });
        let _ = page.update(cx, |page, cx| page.settled(cx));
    }

    /// The context menu closed; the kit gives the keys back to the page.
    pub(crate) fn menu_closed(&mut self, cx: &mut Context<Self>) {
        self.menu = None;
        cx.notify();
    }

    fn mouse(&self, position: Point<Pixels>, modifiers: u32) -> cef::MouseEvent {
        let at = position - self.origin.get();
        let view = self.shared.density().view;
        cef::MouseEvent {
            x: (at.x.as_f32() * view) as i32,
            y: (at.y.as_f32() * view) as i32,
            modifiers,
        }
    }

    fn press(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        window.focus(&self.focus, cx);
        self.button(
            event.position,
            event.button,
            &event.modifiers,
            false,
            event.click_count,
        );
    }

    fn wheel(&mut self, event: &ScrollEvent) {
        if let Some(host) = self.shared.host() {
            let delta = event.delta.pixel_delta(px(40.)) * self.shared.density().view;
            let mouse = self.mouse(event.position, flags(&event.modifiers, None));
            let (x, y) = self.scrolled.whole(
                matches!(event.touch_phase, TouchPhase::Started),
                f64::from(delta.x.as_f32()),
                f64::from(delta.y.as_f32()),
            );
            host.send_mouse_wheel_event(Some(&mouse), x, y);
        }
    }

    fn release(&mut self, event: &MouseUpEvent, _: &mut Window, _: &mut Context<Self>) {
        self.button(
            event.position,
            event.button,
            &event.modifiers,
            true,
            event.click_count,
        );
    }

    fn button(
        &self,
        position: Point<Pixels>,
        button: MouseButton,
        modifiers: &Modifiers,
        up: bool,
        clicks: usize,
    ) {
        let kind = match button {
            MouseButton::Left => cef::MouseButtonType::LEFT,
            MouseButton::Right => cef::MouseButtonType::RIGHT,
            MouseButton::Middle => cef::MouseButtonType::MIDDLE,
            MouseButton::Navigate(_) => return,
        };
        if let Some(host) = self.shared.host() {
            let event = self.mouse(position, flags(modifiers, Some(button)));
            host.send_mouse_click_event(Some(&event), kind, up as i32, clicks as i32);
        }
    }

    fn key(&self, keystroke: &Keystroke, down: bool) {
        let Some(host) = self.shared.host() else {
            return;
        };
        #[cfg(target_os = "macos")]
        if down && self.edit(keystroke) {
            return;
        }
        let event = key_event(keystroke, down);
        self.key_down_awaiting_text.set(
            event
                .as_ref()
                .filter(|_| down)
                .map(|event| (event.native_key_code, event.modifiers)),
        );
        let Some(event) = event else {
            return;
        };
        host.send_key_event(Some(&event));
        // Enter's character, `\r`, as a keyboard types it: the page submits a
        // form and breaks a line on it (the keypress), and gpui hands a
        // control key no text to come in as
        if down && keystroke.key == "enter" {
            host.send_key_event(Some(&cef::KeyEvent {
                type_: cef::KeyEventType::CHAR,
                character: 0x0D,
                unmodified_character: 0x0D,
                ..event
            }));
        }
    }
}

impl Page {
    /// macOS: Chromium leaves ⌘C, ⌘X, ⌘V, ⌘A, ⌘Z and ⇧⌘Z to the app's Edit
    /// menu, so as keys they do nothing in the page: its focused frame is
    /// told instead. `false`: not one of them.
    #[cfg(target_os = "macos")]
    fn edit(&self, keystroke: &Keystroke) -> bool {
        let modifiers = &keystroke.modifiers;
        if !modifiers.platform || modifiers.control || modifiers.alt {
            return false;
        }
        let Some(frame) = self
            .shared
            .browser
            .borrow()
            .as_ref()
            .and_then(|browser| browser.focused_frame())
        else {
            return false;
        };
        match (keystroke.key.as_str(), modifiers.shift) {
            ("c", false) => frame.copy(),
            ("x", false) => frame.cut(),
            ("v", false) => frame.paste(),
            ("a", false) => frame.select_all(),
            ("z", false) => frame.undo(),
            ("z", true) => frame.redo(),
            _ => return false,
        }
        true
    }
}

impl Drop for Page {
    fn drop(&mut self) {
        self.shared.asks.borrow_mut().refuse_all();
        self.shared.close();
        if let Some(parked) = self.shared.opened_window.borrow_mut().take() {
            parked.shared.close();
        }
    }
}

fn opened_pane(opened: &Opened, cx: &mut Context<Page>) -> AnyElement {
    let state = opened.page.read(cx).told.clone();
    let site = crate::origin(&state.url).unwrap_or(state.url);
    let named = match state.title.is_empty() {
        true => site.clone(),
        false => state.title,
    };
    let colors = cx.theme().colors;
    let closes = Tongue::of(cx).says("Close", "닫기");
    let close = div()
        .id("web-opened-close")
        .role(Role::Button)
        .aria_label(closes.clone())
        .focusable()
        .cursor_pointer()
        .px_2()
        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
            this.opened = None;
            cx.notify();
        }))
        .child(closes);
    let bar = div()
        .flex()
        .items_center()
        .gap_2()
        .px_2()
        .py_1()
        .text_sm()
        .bg(colors.popover)
        .text_color(colors.popover_foreground)
        .border_b_1()
        .border_color(colors.border)
        .child(div().flex_1().min_w_0().child(site))
        .child(close);
    let drawn = div().min_h_0().child(opened.page.clone());
    let drawn = match opened.size {
        Some((width, height)) => drawn.w(px(width as f32)).h(px(height as f32)).max_w_full(),
        None => drawn.flex_1().w_full(),
    };
    let pane = div()
        .id("web-opened")
        .role(Role::Dialog)
        .aria_label(named)
        .flex()
        .flex_col()
        .max_w_full()
        .max_h_full()
        .bg(colors.background)
        .border_1()
        .border_color(colors.border)
        .shadow_lg()
        .when(opened.size.is_none(), |pane| pane.size_full())
        .child(bar)
        .child(drawn);
    div()
        .id("web-opened-over")
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .bg(colors.overlay)
        .occlude()
        .child(pane)
        .into_any_element()
}

fn ask_bar(asked: Words, cx: &mut Context<Page>) -> AnyElement {
    let t = Tongue::of(cx);
    let colors = cx.theme().colors;
    let answer = |id: &'static str, label: Words, allowed: bool| {
        div()
            .id(id)
            .role(Role::Button)
            .aria_label(label.clone())
            .focusable()
            .cursor_pointer()
            .px_2()
            .when(allowed, |answer| {
                answer
                    .bg(colors.primary)
                    .text_color(colors.primary_foreground)
            })
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                this.shared.asks.borrow_mut().answer(allowed);
                cx.notify();
            }))
            .child(label)
    };
    let block = answer("web-ask-block", t.says("Block", "차단"), false);
    let allow = answer("web-ask-allow", t.says("Allow", "허용"), true);
    div()
        .id("web-ask")
        .role(Role::Status)
        .aria_label(asked.clone())
        .absolute()
        .top_0()
        .left_0()
        .right_0()
        .flex()
        .items_center()
        .gap_2()
        .px_2()
        .py_1()
        .text_sm()
        .bg(colors.popover)
        .text_color(colors.popover_foreground)
        .border_b_1()
        .border_color(colors.border)
        .cursor_default()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_mouse_up(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(div().flex_1().min_w_0().child(asked))
        .child(block)
        .child(allow)
        .into_any_element()
}

/// CEF `EVENTFLAG_*` bits.
fn flags(modifiers: &Modifiers, button: Option<MouseButton>) -> u32 {
    let mut bits = 0;
    for (on, bit) in [
        (modifiers.shift, 1 << 1),
        (modifiers.control, 1 << 2),
        (modifiers.alt, 1 << 3),
        (button == Some(MouseButton::Left), 1 << 4),
        (button == Some(MouseButton::Middle), 1 << 5),
        (button == Some(MouseButton::Right), 1 << 6),
        (modifiers.platform, 1 << 7),
    ] {
        if on {
            bits |= bit;
        }
    }
    bits
}

/// gpui key name -> Windows virtual key code, the code CEF's key events
/// carry. Printable text does not come through here: it arrives as gpui
/// text input (`replace_text_in_range`), so a key is never typed twice.
#[cfg(not(target_os = "macos"))]
fn windows_key_code(key: &str) -> Option<i32> {
    Some(match key {
        "backspace" => 0x08,
        "tab" => 0x09,
        "enter" => 0x0D,
        "escape" => 0x1B,
        "space" => 0x20,
        "pageup" => 0x21,
        "pagedown" => 0x22,
        "end" => 0x23,
        "home" => 0x24,
        "left" => 0x25,
        "up" => 0x26,
        "right" => 0x27,
        "down" => 0x28,
        "delete" => 0x2E,
        _ => match key.as_bytes() {
            [byte] if byte.is_ascii_alphanumeric() => byte.to_ascii_uppercase() as i32,
            _ => return None,
        },
    })
}

fn key_event_type(down: bool) -> cef::KeyEventType {
    if down {
        cef::KeyEventType::RAWKEYDOWN
    } else {
        cef::KeyEventType::KEYUP
    }
}

#[cfg(target_os = "macos")]
fn key_event(keystroke: &Keystroke, down: bool) -> Option<cef::KeyEvent> {
    let dispatched = if down {
        crate::mac::Dispatched::Down
    } else {
        crate::mac::Dispatched::Up
    };
    let key = crate::mac::dispatched(dispatched).or_else(|| crate::mac::key(&keystroke.key))?;
    Some(cef::KeyEvent {
        type_: key_event_type(down),
        modifiers: flags(&keystroke.modifiers, None),
        native_key_code: key.code,
        character: key.character,
        unmodified_character: key.unmodified,
        ..Default::default()
    })
}

#[cfg(not(target_os = "macos"))]
fn key_event(keystroke: &Keystroke, down: bool) -> Option<cef::KeyEvent> {
    Some(cef::KeyEvent {
        type_: key_event_type(down),
        modifiers: flags(&keystroke.modifiers, None),
        windows_key_code: windows_key_code(&keystroke.key)?,
        ..Default::default()
    })
}

#[cfg(target_os = "macos")]
fn modifier_key_event(event: &ModifiersChangedEvent) -> Option<cef::KeyEvent> {
    let key = crate::mac::dispatched(crate::mac::Dispatched::Flags)
        .filter(|key| key.code != crate::mac::FUNCTION)?;
    let caps_lock = u32::from(event.capslock.on);
    Some(cef::KeyEvent {
        type_: cef::KeyEventType::RAWKEYDOWN,
        modifiers: flags(&event.modifiers, None) | caps_lock,
        native_key_code: key.code,
        ..Default::default()
    })
}

#[cfg(not(target_os = "macos"))]
fn modifier_key_event(_: &ModifiersChangedEvent) -> Option<cef::KeyEvent> {
    None
}

impl Render for Page {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(reason) = crate::refused() {
            return div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(reason.of(Tongue::of(cx)).clone())
                .into_any_element();
        }
        // the newest frames in; the ones they replace out of the atlas
        if let Some(frame) = self.shared.frames.take() {
            let replaced = self.shown.replace(frame);
            if let Some(old) = replaced {
                old.release(self.shown.as_ref(), window);
            }
        }
        if let Some(frame) = self.shared.popup.take() {
            let replaced = self.popup_shown.replace(frame);
            if let Some(old) = replaced {
                old.release(self.popup_shown.as_ref(), window);
            }
        }
        if self.shared.popup_rect.get().is_none()
            && let Some(old) = self.popup_shown.take()
        {
            old.release(None, window);
        }
        let entity = cx.entity();
        let focus = self.focus.clone();
        let shared = self.shared.clone();
        let origin = self.origin.clone();
        let image = self.shown.clone();
        let popup = self.popup_shown.clone().zip(self.shared.popup_rect.get());
        let t = Tongue::of(cx);
        let colors = cx.theme().colors;
        let notice = self.notice().map(|notice| notice.of(t).clone());
        let title = self.shared.state.borrow().title.clone();
        let downloads = self.shared.downloads.borrow().rows().to_vec();
        let download_bar = (!downloads.is_empty()).then(|| downloads_bar(&downloads, cx));
        let asked = self.shared.asks.borrow().shown(t);
        let ask_bar = asked.map(|asked| ask_bar(asked, cx));
        // the context menu sits beside the page, not in it: the page's node
        // lists only the page's own tree to assistive technology, and keys
        // pressed in the menu do not bubble into the page
        let menu = self.menu.as_ref().map(|menu| menu.element());
        let page = div()
            .id("web-page")
            // the page to assistive technology: named by its title, with
            // the page's own tree inside
            .role(Role::Group)
            .aria_label(title)
            .a11y_synthetic_children({
                let shared = self.shared.clone();
                move |tree| crate::a11y::children(&shared, tree)
            })
            .relative()
            .size_full()
            .track_focus(&self.focus)
            .key_context(crate::keys::CONTEXT)
            .on_action(cx.listener(|this, _: &crate::keys::Tab, _, _| {
                this.key(&crate::keys::tab(false), true)
            }))
            .on_action(cx.listener(|this, _: &crate::keys::TabPrev, _, _| {
                this.key(&crate::keys::tab(true), true)
            }))
            .cursor(self.shared.cursor.get())
            .on_mouse_down(MouseButton::Left, cx.listener(Self::press))
            .on_mouse_down(MouseButton::Right, cx.listener(Self::press))
            .on_mouse_down(MouseButton::Middle, cx.listener(Self::press))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::release))
            .on_mouse_up(MouseButton::Right, cx.listener(Self::release))
            .on_mouse_up(MouseButton::Middle, cx.listener(Self::release))
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, _| {
                if let Some(host) = this.shared.host() {
                    let mouse = this.mouse(
                        event.position,
                        flags(&event.modifiers, event.pressed_button),
                    );
                    host.send_mouse_move_event(Some(&mouse), 0);
                }
            }))
            // moves reach the page only inside its box: the pointer leaving
            // it (onto the app, or out of the window) is told here, so the
            // page's hover ends; typing in the page is no leave
            .hover_listener_mode(HoverListenerMode::InputModalityIndependent)
            .on_hover(cx.listener(|this, hovered: &bool, window, _| {
                if !hovered && let Some(host) = this.shared.host() {
                    let mouse =
                        this.mouse(window.mouse_position(), flags(&window.modifiers(), None));
                    host.send_mouse_move_event(Some(&mouse), 1);
                }
            }))
            .map(|page| {
                owns_wheel(
                    page,
                    cx.listener(|this, event: &ScrollEvent, _, _| this.wheel(event)),
                )
            })
            .on_pinch(cx.listener(|this, event: &PinchEvent, _, _| this.pinch(event)))
            // no stop_propagation: an unhandled key with a character goes on
            // to gpui's text input, which is where the page gets its text
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, _| this.key_down(event)))
            .on_drag_move::<ExternalPaths>(cx.listener(Self::drag_moved))
            .on_drop(
                cx.listener(|this, paths: &ExternalPaths, window, _| this.dropped(paths, window)),
            )
            .on_file_drop_exit(cx.listener(|this, _, _, _| this.drag_left()))
            .on_key_up(
                cx.listener(|this, event: &KeyUpEvent, _, _| this.key(&event.keystroke, false)),
            )
            .on_modifiers_changed(cx.listener(|this, event: &ModifiersChangedEvent, _, _| {
                this.modifiers_changed(event)
            }))
            .child(
                canvas(
                    {
                        let shared = self.shared.clone();
                        move |_, window, _| crate::a11y::follow(&shared, window)
                    },
                    move |bounds, (), window, cx| {
                        window.handle_input(&focus, ElementInputHandler::new(bounds, entity), cx);
                        crate::a11y::actions(&shared, &focus, window);
                        origin.set(bounds.origin);
                        paint(&shared, bounds, image, popup, window);
                    },
                )
                .size_full(),
            )
            .when_some(notice, |page, notice| {
                page.child(
                    div()
                        .id("web-refused")
                        .role(Role::Status)
                        .aria_label(notice.clone())
                        .absolute()
                        .top_0()
                        .left_0()
                        .right_0()
                        .px_2()
                        .py_1()
                        .border_b_1()
                        .border_color(colors.warning)
                        .bg(colors.popover)
                        .text_color(colors.popover_foreground)
                        .child(notice),
                )
            })
            .children(ask_bar)
            .children(download_bar);
        let opened = self.opened.as_ref().map(|opened| opened_pane(opened, cx));
        div()
            .size_full()
            .child(div().relative().size_full().child(page).children(opened))
            .children(menu)
            .into_any_element()
    }
}

/// A `<select>` popup's x, y, width and height in page pixels.
type PopupRect = (i32, i32, i32, i32);

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Density {
    pub(crate) told: f32,
    pub(crate) view: f32,
}

pub(crate) fn density(scale: f32) -> Density {
    match cfg!(target_os = "linux") {
        true => Density {
            told: 1.,
            view: scale,
        },
        false => Density {
            told: scale,
            view: 1.,
        },
    }
}

pub(crate) fn rezoom(last: &Cell<Option<f64>>, level: f64, again: bool) -> bool {
    last.replace(Some(level)) != Some(level) || again
}

#[derive(Debug, PartialEq)]
pub(crate) struct Tell {
    pub(crate) screen: bool,
    pub(crate) resize: bool,
}

/// What CEF is told as the page's box is painted at `now_scale` and
/// `now_size`: a new scale is a new screen and a redraw, a new size a redraw.
pub(crate) fn tell(
    scale: &Cell<f32>,
    size: &Cell<(i32, i32)>,
    now_scale: f32,
    now_size: (i32, i32),
) -> Tell {
    let screen = scale.replace(now_scale) != now_scale;
    let resized = size.replace(now_size) != now_size;
    Tell {
        screen,
        resize: screen || resized,
    }
}

/// The page's newest frame (and an open `<select>` popup) into `bounds`;
/// CEF told of a new size or scale first.
fn paint(
    shared: &Shared,
    bounds: Bounds<Pixels>,
    image: Option<crate::frame::Frame>,
    popup: Option<(crate::frame::Frame, PopupRect)>,
    window: &mut Window,
) {
    let scale = window.scale_factor();
    let view = density(scale).view;
    let now = (
        (bounds.size.width.as_f32() * view).round() as i32,
        (bounds.size.height.as_f32() * view).round() as i32,
    );
    let told = tell(&shared.scale, &shared.size, scale, now);
    if let Some(host) = shared.host() {
        if told.screen {
            host.notify_screen_info_changed();
            shared.zoom(false);
        }
        if told.resize {
            host.was_resized();
        }
    }
    if let Some(frame) = image {
        frame.paint(bounds, window);
    }
    if let Some((popup, (x, y, width, height))) = popup {
        let at = Bounds::new(
            bounds.origin + point(px(x as f32 / view), px(y as f32 / view)),
            size(px(width as f32 / view), px(height as f32 / view)),
        );
        popup.paint(at, window);
    }
}

/// Text input and IME, the way gpui's platform layer drives them: a
/// preedit is `replace_and_mark_text_in_range`, a commit (and plain typed
/// text) is `replace_text_in_range`.
impl EntityInputHandler for Page {
    fn text_for_range(
        &mut self,
        _range: Range<usize>,
        _adjusted: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        None
    }

    // ponytail: the page's selection is not mirrored to gpui (CEF reports it in
    // `on_text_selection_changed`); the IME candidate window has no anchor
    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        None
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        self.marked.clone()
    }

    fn unmark_text(&mut self, _window: &mut Window, _cx: &mut Context<Self>) {
        if self.marked.take().is_some()
            && let Some(host) = self.shared.host()
        {
            host.ime_finish_composing_text(0);
        }
    }

    fn replace_text_in_range(
        &mut self,
        _range: Option<Range<usize>>,
        text: &str,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) {
        let composing = self.marked.take().is_some();
        let Some(host) = self.shared.host() else {
            return;
        };
        if text.is_empty() {
            if composing {
                host.ime_cancel_composition();
            }
            return;
        }
        if composing {
            crate::handlers::commit(&host, text);
        } else {
            // plain typing: the character events a keyboard makes, so the
            // text goes where the page's focus is (a commit with no
            // composition lands in the last text field instead)
            crate::handlers::type_text(&host, text, self.key_down_awaiting_text.take());
        }
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        _range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) {
        let Some(host) = self.shared.host() else {
            return;
        };
        if text.is_empty() {
            if self.marked.take().is_some() {
                host.ime_cancel_composition();
            }
            return;
        }
        let length = text.encode_utf16().count();
        crate::handlers::compose(&host, text, selected.unwrap_or(length..length));
        self.marked = Some(0..length);
    }

    fn bounds_for_range(
        &mut self,
        _range: Range<usize>,
        _element_bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        None
    }

    fn character_index_for_point(
        &mut self,
        _point: Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        None
    }
}

fn owns_wheel<E: InteractiveElement>(
    element: E,
    wheel: impl Fn(&ScrollEvent, &mut Window, &mut App) + 'static,
) -> E {
    element.on_scroll(move |event, window, cx| {
        cx.stop_propagation();
        wheel(event, window, cx);
    })
}

#[cfg(test)]
mod tests;
