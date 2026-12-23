//! A page drawn by the phone's own web view: the phone installs the [`Engine`] that makes, places
//! and steers each view, a [`Page`] puts its view where it paints, and what the view hears comes
//! back through [`tell`], from any thread. A piece's own `duck://` page opens in place where the
//! engine reads them ([`Engine::reads_duck_pages`]); any other `duck://` address opens in the artifact sheet.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Mutex, OnceLock, PoisonError};

use futures::StreamExt as _;
use futures::channel::mpsc;
use gpui_kit::*;

use crate::{Abilities, Heard, Leave, Network, NewWindow, PageState, SocketHeard};

pub trait Engine: Send + Sync {
    fn open(&self, page: u64, address: &str);
    fn place(&self, page: u64, at: Option<Placed>);
    fn go(&self, page: u64, to: Go);
    fn new_windows_out(&self, page: u64, out: bool);
    fn appearance(&self, dark: bool, zoom: f64);
    fn close(&self, page: u64);
    fn abilities(&self) -> Abilities;
    fn serve(&self, page: u64, prefixes: &[String]);
    fn steer(&self, page: u64, socket: u32, steer: Steer);
    fn reads_duck_pages(&self) -> bool {
        false
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub scale: f32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Go {
    Load(String),
    Back,
    Forward,
    Reload,
    Stop,
    Find { text: String, forward: bool },
    StopFinding,
    Zoom(u16),
    Print,
}

/// What the owner says to a socket its page opened to an address it serves.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Steer {
    /// The owner takes the socket: it opens in the page.
    Accept,
    /// Text for the page.
    Send(String),
    /// The owner ends the socket.
    Close,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Told {
    State(PageState),
    Leave(String),
    NewWindow(String),
    Socket(SocketHeard),
}

type News = (u64, Told);
type Wire = (
    mpsc::UnboundedSender<News>,
    Mutex<Option<mpsc::UnboundedReceiver<News>>>,
);

static ENGINE: OnceLock<Box<dyn Engine>> = OnceLock::new();
static NEWS: OnceLock<Wire> = OnceLock::new();

thread_local! {
    static PAGES: RefCell<HashMap<u64, WeakEntity<Page>>> = RefCell::default();
    static NEXT: Cell<u64> = const { Cell::new(0) };
    static LOOK: Cell<(Option<bool>, Option<f64>)> = const { Cell::new((None, None)) };
}

pub fn abilities() -> Abilities {
    ENGINE
        .get()
        .map_or_else(Abilities::default, |engine| engine.abilities())
}

pub fn install(engine: Box<dyn Engine>) {
    let _ = ENGINE.set(engine);
}

fn news() -> &'static Wire {
    NEWS.get_or_init(|| {
        let (sender, inbox) = mpsc::unbounded();
        (sender, Mutex::new(Some(inbox)))
    })
}

pub fn tell(page: u64, told: Told) {
    let _ = news().0.unbounded_send((page, told));
}

fn listen(cx: &mut App) {
    let inbox = news()
        .1
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take();
    let Some(mut inbox) = inbox else { return };
    cx.spawn(async move |cx| {
        while let Some((id, told)) = inbox.next().await {
            let page = PAGES.with_borrow(|pages| pages.get(&id).cloned());
            if let Some(page) = page {
                let _ = page.update(cx, |page, cx| page.heard(told, cx));
            }
        }
    })
    .detach();
}

pub fn color_scheme(dark: bool) {
    look(|look| look.0 = Some(dark));
}

fn look(change: impl FnOnce(&mut (Option<bool>, Option<f64>))) {
    let was = LOOK.get();
    let mut now = was;
    change(&mut now);
    LOOK.set(now);
    if let ((Some(dark), Some(zoom)), true, Some(engine)) = (now, now != was, ENGINE.get()) {
        engine.appearance(dark, zoom);
    }
}

pub fn serve(_network: Network) {}

/// A phone confines its own web views.
pub fn owes_unconfined() -> bool {
    false
}

pub fn read_unconfined() {}

pub fn child() -> Option<i32> {
    None
}

pub fn shutdown() {}

pub struct Page {
    id: u64,
    state: PageState,
    unavailable: bool,
    opened: bool,
    owned: Option<String>,
    address: String,
    serves: Vec<String>,
    hidden: bool,
    new_windows_out: bool,
    painted: Rc<Cell<Option<Placed>>>,
    placed: Option<Placed>,
}

impl EventEmitter<PageState> for Page {}
impl EventEmitter<Leave> for Page {}
impl EventEmitter<NewWindow> for Page {}
impl EventEmitter<crate::SocketHeard> for Page {}

impl Page {
    pub fn new(url: &str, _profile: PathBuf, _window: &mut Window, cx: &mut Context<Self>) -> Self {
        listen(cx);
        let id = NEXT.get();
        NEXT.set(id + 1);
        PAGES.with_borrow_mut(|pages| pages.insert(id, cx.weak_entity()));
        let reads_duck_pages = ENGINE.get().is_some_and(|engine| engine.reads_duck_pages());
        let its_own_duck_page = reads_duck_pages && crate::loadable(url) && crate::is_duck(url);
        let owned = (crate::owned(url) || its_own_duck_page).then(|| url.to_owned());
        let opens = crate::loads(url) || owned.is_some();
        let address = url.to_owned();
        let page = cx.weak_entity();
        cx.defer(move |cx| {
            let _ = page.update(cx, |page, cx| page.load(&address, cx));
        });
        Self {
            id,
            state: PageState::default(),
            unavailable: ENGINE.get().is_none() || !opens,
            opened: false,
            owned,
            address: String::new(),
            serves: Vec::new(),
            hidden: false,
            new_windows_out: false,
            painted: Rc::default(),
            placed: None,
        }
    }

    pub fn load(&mut self, url: &str, cx: &mut Context<Self>) {
        let Some(engine) = ENGINE.get().filter(|_| self.opens(url)) else {
            return;
        };
        self.address = url.to_owned();
        if self.opened {
            engine.go(self.id, Go::Load(url.to_owned()));
            return;
        }
        self.open(engine.as_ref());
        self.unavailable = false;
        cx.notify();
    }

    fn opens(&self, url: &str) -> bool {
        let its_own = self.owned.as_deref() == Some(url);
        crate::loads(url) || its_own
    }

    fn open(&mut self, engine: &dyn Engine) {
        engine.serve(self.id, &self.serves);
        engine.open(self.id, &self.address);
        engine.new_windows_out(self.id, self.new_windows_out);
        engine.place(self.id, self.placed);
        self.opened = true;
    }

    pub fn back(&mut self) {
        self.go(Go::Back);
    }

    pub fn forward(&mut self) {
        self.go(Go::Forward);
    }

    pub fn reload(&mut self) {
        self.go(Go::Reload);
    }

    pub fn stop(&mut self) {
        self.go(Go::Stop);
    }

    pub fn find(&self, text: &str, forward: bool) {
        self.go(Go::Find {
            text: text.to_owned(),
            forward,
        });
    }

    pub fn stop_finding(&self) {
        self.go(Go::StopFinding);
    }

    pub fn zoom(&self, percent: u16) {
        self.go(Go::Zoom(percent));
    }

    pub fn follow_app_zoom(&self, factor: f64) {
        look(|look| look.1 = Some(factor));
    }

    pub fn print(&self) {
        self.go(Go::Print);
    }

    fn go(&self, to: Go) {
        if let (true, Some(engine)) = (self.opened, ENGINE.get()) {
            engine.go(self.id, to);
        }
    }

    pub fn state(&self) -> &PageState {
        &self.state
    }

    pub fn unavailable(&self) -> bool {
        self.unavailable
    }

    pub fn set_hidden(&mut self, hidden: bool, _: &mut Context<Self>) {
        self.hidden = hidden;
        if hidden {
            self.place(None);
        }
    }

    pub fn send_new_windows_out(&mut self, out: bool) {
        if self.new_windows_out == out {
            return;
        }
        self.new_windows_out = out;
        if let (false, Some(engine)) = (self.unavailable, ENGINE.get()) {
            engine.new_windows_out(self.id, out);
        }
    }

    pub fn serve(&mut self, prefixes: Vec<String>) {
        if self.serves == prefixes {
            return;
        }
        self.serves = prefixes;
        let Some(engine) = ENGINE.get().filter(|_| self.opened) else {
            return;
        };
        engine.close(self.id);
        if !self.state.url.is_empty() {
            self.address = self.state.url.clone();
        }
        self.open(engine.as_ref());
    }

    pub fn accept(&self, socket: u32) {
        self.steer(socket, Steer::Accept);
    }

    pub fn send(&self, socket: u32, text: &str) {
        self.steer(socket, Steer::Send(text.to_owned()));
    }

    pub fn close(&self, socket: u32) {
        self.steer(socket, Steer::Close);
    }

    fn steer(&self, socket: u32, steer: Steer) {
        if let (true, Some(engine)) = (self.opened, ENGINE.get()) {
            engine.steer(self.id, socket, steer);
        }
    }

    fn serves_url(&self, url: &str) -> bool {
        (self.serves.iter()).any(|prefix| url.starts_with(prefix.as_str()))
    }

    fn heard(&mut self, told: Told, cx: &mut Context<Self>) {
        match told {
            Told::State(state) if state != self.state => {
                self.state = state.clone();
                cx.emit(state);
            }
            Told::State(_) => {}
            Told::Leave(url) => cx.emit(Leave(url)),
            Told::NewWindow(url) if self.new_windows_out && crate::loads(&url) => {
                cx.emit(NewWindow(url));
            }
            Told::NewWindow(_) => {}
            Told::Socket(heard) => match &heard.heard {
                Heard::Opened(url) if !self.serves_url(url) => self.close(heard.socket),
                _ => cx.emit(heard),
            },
        }
    }

    fn place(&mut self, at: Option<Placed>) {
        let at = at.filter(|_| !self.hidden);
        if at == self.placed || self.unavailable {
            return;
        }
        self.placed = at;
        if let Some(engine) = ENGINE.get() {
            engine.place(self.id, at);
        }
    }
}

impl Render for Page {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.painted.set(None);
        let page = cx.weak_entity();
        let painted = self.painted.clone();
        window.defer(cx, move |_, cx| {
            let _ = page.update(cx, |page, _| page.place(painted.take()));
        });
        let painted = self.painted.clone();
        canvas(
            |_, _, _| {},
            move |bounds, (), window, _| {
                painted.set(Some(Placed {
                    x: f32::from(bounds.origin.x),
                    y: f32::from(bounds.origin.y),
                    width: f32::from(bounds.size.width),
                    height: f32::from(bounds.size.height),
                    scale: window.scale_factor(),
                }));
            },
        )
        .size_full()
    }
}

impl Drop for Page {
    fn drop(&mut self) {
        let _ = PAGES.try_with(|pages| pages.borrow_mut().remove(&self.id));
        if let (true, Some(engine)) = (self.opened, ENGINE.get()) {
            engine.close(self.id);
        }
    }
}
