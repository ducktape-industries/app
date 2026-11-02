//! Web pages in a gpui window through CEF off-screen rendering: a [`Page`]
//! is one browser, drawn as a gpui view, that shows an address, tells its
//! owner where it is ([`PageState`], as a gpui event) and takes back,
//! forward, reload and stop. Nothing here knows of views or the wire.
//!
//! Shape:
//! - subprocesses are the app's own binary: [`child`] is the first thing in
//!   `main`, before anything of the app starts.
//! - CEF starts on the first page, not at app start. On Linux it runs in its
//!   setuid sandbox when `chrome-sandbox` beside the binary is root's and
//!   setuid, and without one otherwise: releases ship no helper.
//!   macOS: CEF's framework sits beside the binary (`build.rs` links it
//!   there) or in the bundle's `Frameworks/` beside its helper apps, the app
//!   loads it before any CEF call (`mac.rs`), and each child enters its
//!   seatbelt sandbox first.
//!   CEF's signal handlers are off: a SIGTERM is the app's to handle.
//! - the message loop is CEF's external pump: `on_schedule_message_pump_work`
//!   (any CEF thread) sends its delay down a channel; one gpui foreground
//!   task runs `do_message_loop_work` on the main thread once that delay
//!   falls due and sleeps otherwise, so every CEF callback runs on gpui's thread. Callbacks
//!   only write into a page's [`page::Shared`]; the pump hands the page its
//!   frame, its state and its browser after the work returns.
//! - every page loads only what [`loadable`] allows, its own navigations
//!   included; a popup opens in its page, or goes to the owner as a [`NewWindow`] when the
//!   owner takes them and a press or key asked for it; permission prompts are refused. A web
//!   page's download (never an artifact's) saves to `~/Downloads` (`downloads.rs`), its progress
//!   drawn over the page's foot, and the file is shown in the file manager (Finder) once saved.
//! - a `duck://` address is answered by what the app hands [`serve`]
//!   (`scheme.rs`), never by the web.
//! - [`shutdown`] after gpui returns: browsers closed, pumped until each has, then CEF.
//!
//! Feature `native` (a phone, which has no CEF) draws the same [`Page`] with the phone's own web
//! view instead (`native.rs`). Without either the crate is empty (`Cargo.toml` says why).
#![cfg(any(feature = "cef", feature = "native"))]

#[cfg(feature = "cef")]
mod a11y;
#[cfg(feature = "cef")]
mod cursor;
#[cfg(feature = "cef")]
mod downloads;
#[cfg(all(feature = "cef", target_os = "linux"))]
mod glib;
#[cfg(feature = "cef")]
mod handlers;
#[cfg(feature = "cef")]
mod keys;
#[cfg(all(feature = "cef", target_os = "macos"))]
mod mac;
#[cfg(feature = "cef")]
mod menu;
#[cfg(not(feature = "cef"))]
mod native;
#[cfg(feature = "cef")]
mod page;
#[cfg(feature = "cef")]
mod scheme;
mod served;
#[cfg(feature = "cef")]
mod socket;
mod state;
#[cfg(feature = "cef")]
mod zoom;

#[cfg(feature = "cef")]
pub use ducktape_artifact_fence::private;
#[cfg(not(feature = "cef"))]
pub use native::{
    Engine, Go, Page, Placed, Steer, Told, child, color_scheme, install, serve, shutdown, tell,
    zoom,
};
#[cfg(feature = "cef")]
pub use page::Page;
#[cfg(feature = "cef")]
pub use scheme::serve;
pub use served::{Answer, Network, SCHEME, Served};
pub use state::{Heard, Leave, Loaded, NewWindow, PageState, SocketHeard};

#[cfg(feature = "cef")]
pub fn color_scheme(dark: bool) {
    ENGINE.with_borrow_mut(|engine| {
        if engine.dark == Some(dark) {
            return;
        }
        engine.dark = Some(dark);
        for (_, shared) in &engine.pages {
            if let Some(host) = shared.host() {
                handlers::scheme(&host, dark);
            }
        }
    });
}

#[cfg(feature = "cef")]
fn dark() -> Option<bool> {
    ENGINE.with_borrow(|engine| engine.dark)
}

#[cfg(feature = "cef")]
pub fn zoom(factor: f64) {
    use cef::{ImplBrowser as _, ImplBrowserHost as _};
    ENGINE.with_borrow_mut(|engine| {
        if engine.zoom == Some(factor) {
            return;
        }
        engine.zoom = Some(factor);
        for (_, shared) in &engine.pages {
            if let Some(host) = shared.host() {
                host.set_zoom_level(zoom::level(factor));
            }
            let frame = shared
                .browser
                .borrow()
                .as_ref()
                .and_then(|browser| browser.main_frame());
            if let Some(frame) = frame {
                zoom::tell(&frame, factor);
            }
        }
    });
}

#[cfg(feature = "cef")]
fn zoomed() -> f64 {
    ENGINE.with_borrow(|engine| engine.zoom).unwrap_or(1.)
}

#[cfg(feature = "cef")]
use std::cell::RefCell;
#[cfg(feature = "cef")]
use std::collections::HashMap;
#[cfg(feature = "cef")]
use std::path::{Path, PathBuf};
#[cfg(feature = "cef")]
use std::rc::Rc;
#[cfg(feature = "cef")]
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(feature = "cef")]
use std::sync::{Mutex, PoisonError};
#[cfg(feature = "cef")]
use std::time::{Duration, Instant};

#[cfg(feature = "cef")]
use futures::channel::mpsc;
#[cfg(feature = "cef")]
use futures::{FutureExt as _, StreamExt as _};
#[cfg(feature = "cef")]
use gpui_kit::{App, AsyncApp, SharedString, WeakEntity};

#[cfg(feature = "cef")]
type Wake = Box<dyn Fn(i64) + Send>;

#[cfg(feature = "cef")]
static PUMP: Mutex<Option<Wake>> = Mutex::new(None);
/// `on_context_initialized` has run: browsers may be created.
#[cfg(feature = "cef")]
static READY: AtomicBool = AtomicBool::new(false);
#[cfg(all(feature = "cef", target_os = "linux"))]
const GLIB_TURN_EVERY: Option<Duration> = Some(Duration::from_millis(33));
#[cfg(all(feature = "cef", not(target_os = "linux")))]
const GLIB_TURN_EVERY: Option<Duration> = None;
#[cfg(feature = "cef")]
const MAX_TURN_EVERY: Duration = Duration::from_millis(33);

/// `address`'s origin as an address (`https://host:port/`), when it has
/// one (not `data:` or `about:`): what a page's address is cut back to when
/// the whole one cannot be told, as it names the same site.
pub fn origin(address: &str) -> Option<String> {
    let origin = url::Url::parse(address).ok()?.origin();
    origin
        .is_tuple()
        .then(|| format!("{}/", origin.ascii_serialization()))
}

/// Whether a page may load `address`: `https://` or `duck://` with a host, or `http://`
/// on this machine (`localhost`, a loopback address), never with a user
/// name or password, no control characters.
/// Read with the WHATWG parser, as Chromium reads it, so the host checked
/// is the host loaded. The one rule every load and every navigation of a
/// page is held to.
pub fn loadable(address: &str) -> bool {
    if address.contains(char::is_control) {
        return false;
    }
    let Ok(url) = url::Url::parse(address) else {
        return false;
    };
    if !url.username().is_empty() || url.password().is_some() {
        return false;
    }
    match (url.scheme(), url.host()) {
        ("https", Some(_)) => true,
        ("duck", Some(url::Host::Domain(name))) => !name.is_empty() && url.port().is_none(),
        ("http", Some(url::Host::Domain(name))) => name == "localhost",
        ("http", Some(url::Host::Ipv4(ip))) => ip.is_loopback(),
        ("http", Some(url::Host::Ipv6(ip))) => ip.is_loopback(),
        _ => false,
    }
}

pub fn owned(address: &str) -> bool {
    address.starts_with("data:text/html")
}

pub(crate) fn is_duck(address: &str) -> bool {
    url::Url::parse(address).is_ok_and(|url| url.scheme() == SCHEME)
}

pub fn loads(address: &str) -> bool {
    loadable(address) && (cfg!(feature = "cef") || !is_duck(address))
}

/// A CEF child process (zygote, renderer, GPU, utility: this binary started
/// with `--type=...`): runs it and returns its exit code. `None` in the
/// app's own process, which goes on to start the app.
#[cfg(feature = "cef")]
pub fn child() -> Option<i32> {
    if !std::env::args().any(|arg| arg.starts_with("--type=")) {
        return None;
    }
    let args = cef::args::Args::new();
    #[cfg(target_os = "macos")]
    if !mac::sandbox(args.as_main_args()) || !mac::load() {
        return Some(1);
    }
    let _ = cef::api_hash(cef::sys::CEF_API_VERSION_LAST, 0);
    Some(cef::execute_process(
        Some(args.as_main_args()),
        Some(&mut handlers::app()),
        std::ptr::null_mut(),
    ))
}

/// Closes every browser and shuts CEF down, if a page ever started it.
/// After gpui's run returns, on the main thread.
#[cfg(feature = "cef")]
pub fn shutdown() {
    let pages = ENGINE.with_borrow(|engine| match engine.status {
        Status::Running => Some(engine.pages.clone()),
        _ => None,
    });
    let Some(pages) = pages else { return };
    let (sender, inbox) = std::sync::mpsc::channel();
    pump_to(Box::new(move |delay| {
        let _ = sender.send(delay);
    }));
    for (_, shared) in &pages {
        shared.close();
    }
    let mut due = Some(Instant::now());
    while pages.iter().any(|(_, shared)| shared.open()) {
        let now = Instant::now();
        let asked = match due {
            Some(at) if at <= now => {
                cef::do_message_loop_work();
                due = None;
                continue;
            }
            Some(at) => match inbox.recv_timeout(at - now) {
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
                asked => asked.ok(),
            },
            None => inbox.recv().ok(),
        };
        let Some(delay) = asked else { break };
        due = Some(next_due(due, delay, Instant::now()));
    }
    for (_, shared) in &pages {
        shared.forget();
    }
    ENGINE.with_borrow_mut(|engine| {
        engine.pages.clear();
        engine.contexts.clear();
        engine.status = Status::Down;
    });
    cef::shutdown();
}

#[derive(Default)]
#[cfg(feature = "cef")]
enum Status {
    #[default]
    Idle,
    Running,
    /// Why no page can show: said by every page.
    Refused(SharedString),
    Down,
}

/// The engine, on the main thread: whether CEF runs, the pages it pumps,
/// one request context (cookies, cache) per profile directory.
#[derive(Default)]
#[cfg(feature = "cef")]
struct Engine {
    status: Status,
    pages: Vec<(WeakEntity<Page>, Rc<page::Shared>)>,
    contexts: HashMap<PathBuf, cef::RequestContext>,
    dark: Option<bool>,
    zoom: Option<f64>,
}

#[cfg(feature = "cef")]
impl Engine {
    fn drop_closed_pages(&mut self) {
        self.pages.retain(|(page, shared)| {
            let stays = shared.open() || (!shared.started() && page.upgrade().is_some());
            if !stays {
                shared.forget();
            }
            stays
        });
    }
}

#[cfg(feature = "cef")]
thread_local! {
    static ENGINE: RefCell<Engine> = RefCell::default();
}

/// CEF up, once, for a page whose profiles live under `root`: `Ok` while
/// it runs, else why there is no web view.
#[cfg(feature = "cef")]
fn start(root: &Path, cx: &mut App) -> Result<(), SharedString> {
    let status = ENGINE.with_borrow(|engine| match &engine.status {
        Status::Idle => None,
        Status::Running => Some(Ok(())),
        Status::Refused(reason) => Some(Err(reason.clone())),
        Status::Down => Some(Err("The web view has shut down.".into())),
    });
    if let Some(status) = status {
        return status;
    }
    // CEF may ask for work while it initializes
    let (sender, inbox) = mpsc::unbounded();
    pump_to(Box::new(move |delay| {
        let _ = sender.unbounded_send(delay);
    }));
    let outcome = initialize(root);
    ENGINE.with_borrow_mut(|engine| {
        engine.status = match &outcome {
            Ok(()) => Status::Running,
            Err(reason) => Status::Refused(reason.clone()),
        }
    });
    if outcome.is_ok() {
        keys::bind(cx);
        #[cfg(target_os = "linux")]
        gpui_linux::set_clipboard_wait(glib::turn);
        cx.spawn(async move |cx: &mut AsyncApp| pump(inbox, cx).await)
            .detach();
    }
    outcome
}

#[cfg(feature = "cef")]
fn initialize(root: &Path) -> Result<(), SharedString> {
    let sandbox = sandbox_helper_installed();
    #[cfg(target_os = "macos")]
    if !mac::load() {
        return Err("The web view's framework is not beside the app.".into());
    }
    let _ = cef::api_hash(cef::sys::CEF_API_VERSION_LAST, 0);
    let _ = std::fs::create_dir_all(root);
    if !handlers::initialize(sandbox, root) {
        return Err(format!(
            "The web view did not start (CEF exit code {}).",
            cef::get_exit_code()
        )
        .into());
    }
    Ok(())
}

/// Linux: the setuid helper CEF's sandbox runs through, beside the binary,
/// root's with the setuid bit; without it CEF runs with no sandbox.
#[cfg(all(feature = "cef", target_os = "linux"))]
fn sandbox_helper_installed() -> bool {
    use std::os::unix::fs::MetadataExt as _;
    std::env::current_exe()
        .map(|exe| exe.with_file_name("chrome-sandbox"))
        .and_then(std::fs::metadata)
        .is_ok_and(|helper| helper.uid() == 0 && helper.mode() & 0o4000 != 0)
}

#[cfg(all(feature = "cef", not(target_os = "linux")))]
fn sandbox_helper_installed() -> bool {
    true
}

#[cfg(feature = "cef")]
async fn pump(mut inbox: mpsc::UnboundedReceiver<i64>, cx: &mut AsyncApp) {
    let mut due = Some(Instant::now());
    let mut glib_due = GLIB_TURN_EVERY.map(|every| Instant::now() + every);
    let mut max_due = None;
    loop {
        let now = Instant::now();
        if glib_due.is_some_and(|at| at <= now) {
            #[cfg(target_os = "linux")]
            glib::turn();
            glib_due = GLIB_TURN_EVERY.map(|every| now + every);
        }
        let work_due = due.is_some_and(|at| at <= now);
        let turn_now = work_due || max_due.is_some_and(|at| at <= now);
        if turn_now {
            if work_due {
                due = None;
            }
            if !turn(cx) {
                return;
            }
            max_due = a_browser_wants_turns().then(|| Instant::now() + MAX_TURN_EVERY);
            continue;
        }
        let wake = [due, glib_due, max_due].into_iter().flatten().min();
        let asked = if let Some(at) = wake {
            let wait = at.saturating_duration_since(now);
            let timer = cx.background_executor().timer(wait).fuse();
            futures::pin_mut!(timer);
            futures::select_biased! {
                asked = inbox.next() => asked,
                _ = timer => continue,
            }
        } else {
            inbox.next().await
        };
        let Some(delay) = asked else { return };
        due = Some(next_due(due, delay, Instant::now()));
    }
}

#[cfg(feature = "cef")]
fn turn(cx: &mut AsyncApp) -> bool {
    let running = ENGINE.with_borrow(|engine| matches!(engine.status, Status::Running));
    if !running {
        return false;
    }
    #[cfg(target_os = "linux")]
    glib::turn();
    cef::do_message_loop_work();
    let pages = ENGINE.with_borrow_mut(|engine| {
        engine.drop_closed_pages();
        engine.pages.clone()
    });
    let ready = READY.load(Ordering::SeqCst);
    for (page, shared) in pages {
        if ready {
            shared.create(context);
        }
        let _ = page.update(cx, |page, cx| page.pumped(cx));
    }
    true
}

/// Asks the pump for work in `delay_ms` (any thread).
#[cfg(feature = "cef")]
fn schedule(delay_ms: i64) {
    let pump = PUMP.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(wake) = pump.as_ref() {
        wake(delay_ms);
    }
}

#[cfg(feature = "cef")]
fn pump_to(wake: Wake) {
    *PUMP.lock().unwrap_or_else(PoisonError::into_inner) = Some(wake);
}

#[cfg(feature = "cef")]
fn wants_turns(made: bool, arrived: bool, closing: bool, closed: bool, hidden: bool) -> bool {
    made && !closed && (!arrived || closing || !hidden)
}

#[cfg(feature = "cef")]
fn a_browser_wants_turns() -> bool {
    ENGINE.with_borrow(|engine| engine.pages.iter().any(|(_, shared)| shared.wants_turns()))
}

#[cfg(feature = "cef")]
fn next_due(due: Option<Instant>, delay_ms: i64, now: Instant) -> Instant {
    match due {
        Some(at) if at <= now => at,
        _ => now + Duration::from_millis(u64::try_from(delay_ms).unwrap_or(0)),
    }
}

/// The request context of `profile`: its own cookies and cache, made the
/// first time a page of it opens.
#[cfg(feature = "cef")]
fn context(profile: &Path, fenced: bool) -> Option<cef::RequestContext> {
    let profile = profile_dir(profile, fenced);
    ENGINE.with_borrow_mut(|engine| {
        if let Some(context) = engine.contexts.get(&profile) {
            return Some(context.clone());
        }
        let context = handlers::context(&profile, fenced)?;
        engine.contexts.insert(profile, context.clone());
        Some(context)
    })
}

/// A page joins the pump.
#[cfg(feature = "cef")]
fn register(page: WeakEntity<Page>, shared: Rc<page::Shared>) {
    ENGINE.with_borrow_mut(|engine| engine.pages.push((page, shared)));
    schedule(0);
}

#[cfg(feature = "cef")]
fn profile_dir(profile: &Path, fenced: bool) -> PathBuf {
    match fenced {
        true => {
            let mut dir = profile.as_os_str().to_owned();
            dir.push(".artifact");
            PathBuf::from(dir)
        }
        false => profile.to_owned(),
    }
}

#[cfg(all(test, not(feature = "cef")))]
mod native_tests {
    use super::{loads, owned};

    #[test]
    fn a_page_its_owner_wrote_is_html_data_and_loads_as_no_navigation() {
        assert!(owned("data:text/html;base64,PGI+aGk8L2I+"));
        assert!(!owned("data:text/plain,hello"));
        assert!(!owned("https://example.com/data:text/html"));
        assert!(!loads("data:text/html,hi"));
    }

    #[test]
    fn a_phone_page_opens_the_web_and_leaves_duck_to_the_artifact_sheet() {
        assert!(loads("https://example.com/a"));
        assert!(loads("http://127.0.0.1:8080/"));
        assert!(!loads("duck://duckpond-725bcad1/files/shared/a.html"));
        assert!(!loads("http://example.com/"));
    }
}

#[cfg(all(test, feature = "cef"))]
mod tests {
    use super::{color_scheme, dark, loadable, loads, next_due, origin, wants_turns};

    #[test]
    fn the_pump_turns_while_a_browser_is_made_shown_or_closed() {
        assert!(wants_turns(true, false, false, false, true));
        assert!(wants_turns(true, true, false, false, false));
        assert!(wants_turns(true, true, true, false, true));
        assert!(!wants_turns(true, true, false, false, true));
        assert!(!wants_turns(true, true, true, true, false));
        assert!(!wants_turns(false, false, false, false, false));
    }

    #[test]
    fn a_desktop_page_opens_duck_addresses_too() {
        assert!(loads("duck://duckpond-725bcad1/files/shared/a.html"));
        assert!(loads("https://example.com/a"));
    }
    use std::time::{Duration, Instant};

    #[test]
    fn cef_asking_for_work_now_makes_it_due_now() {
        let now = Instant::now();
        assert_eq!(next_due(None, 0, now), now);
        assert_eq!(next_due(None, -1, now), now);
        let pending = now + Duration::from_millis(40);
        assert_eq!(next_due(Some(pending), 0, now), now);
    }

    #[test]
    fn a_new_ask_replaces_the_pending_one() {
        let now = Instant::now();
        let ms = Duration::from_millis;
        assert_eq!(next_due(None, 25, now), now + ms(25));
        assert_eq!(next_due(Some(now + ms(5)), 100, now), now + ms(100));
        assert_eq!(next_due(Some(now + ms(100)), 5, now), now + ms(5));
    }

    #[test]
    fn work_already_due_is_never_put_off() {
        let then = Instant::now();
        let now = then + Duration::from_millis(3);
        assert_eq!(next_due(Some(then), 100, now), then);
        assert_eq!(next_due(Some(now), 100, now), now);
    }

    #[test]
    fn a_page_made_after_a_theme_switch_is_told_the_theme_now() {
        assert_eq!(dark(), None, "no theme told before the app tells one");
        color_scheme(true);
        assert_eq!(dark(), Some(true));
        color_scheme(false);
        assert_eq!(dark(), Some(false), "the switch, not the first theme");
        color_scheme(false);
        assert_eq!(dark(), Some(false));
    }

    #[test]
    fn an_origin_names_the_site_and_nothing_else() {
        let long = format!("https://example.com/{}", "a".repeat(4096));
        for (address, expected) in [
            (long.as_str(), Some("https://example.com/")),
            (
                "https://example.com:8443/a?b#c",
                Some("https://example.com:8443/"),
            ),
            ("https://example.com:443/a", Some("https://example.com/")),
            (
                "https://user:secret@example.com/a",
                Some("https://example.com/"),
            ),
            (
                "https://한글.example/",
                Some("https://xn--bj0bj06e.example/"),
            ),
            ("http://[::1]:8000/x", Some("http://[::1]:8000/")),
            ("data:text/plain,hello", None),
            ("about:blank", None),
            ("", None),
        ] {
            assert_eq!(origin(address).as_deref(), expected, "{address}");
        }
    }

    #[test]
    fn only_https_and_this_machines_http_load() {
        for address in [
            "https://example.com",
            "https://ko.wikipedia.org/wiki/한글",
            "https://example.com:8443/a?b#c",
            "http://127.0.0.1:8765/page.html",
            "http://127.0.0.2/",
            "http://localhost/",
            "http://localhost",
            "http://[::1]:8000/",
            // `\` is `/` in an http address: this is localhost's path
            "http://localhost\\@evil.com/",
            "duck://duckpond-725bcad1/files/shared/plan.html",
            "duck://duckpond-725bcad1/blobs/00ff",
        ] {
            assert!(loadable(address), "{address}");
        }
        for address in [
            "",
            "https://",
            "example.com",
            "http://example.com",
            // user info: the host is evil.com
            "http://localhost:80@evil.com/",
            "http://127.0.0.1@evil.com/",
            "https://user:secret@example.com/",
            "https://user@example.com/",
            // `\` ends the host: evil.com
            "http://evil.com\\@localhost/",
            "http://evil.com\\.localhost/",
            "http://localhost.evil.com/",
            "http://127.0.0.1.nip.io/",
            "http://[::2]/",
            // not http(s), whatever follows
            "view-source:https://example.com/",
            "view-source:http://localhost/",
            // an IPv4-mapped loopback is no IPv6 loopback
            "http://[::ffff:127.0.0.1]/",
            // every address of this machine, and of every other
            "http://0.0.0.0/",
            "http://0/",
            // Cyrillic `о`: the parser makes it punycode, not localhost
            "http://l\u{43e}calhost/",
            "http://xn--lcalhost-nbh/",
            // a name under localhost is the resolver's to place
            "http://foo.localhost/",
            "http://localhost./",
            "file:///etc/passwd",
            "javascript:alert(1)",
            "data:text/html,hi",
            "about:blank",
            "chrome://settings",
            "ftp://localhost/",
            "https://example.com/\n",
            "duck:///files/plan.html",
            "duck://user@duckpond-725bcad1/files/plan.html",
            "duck://duckpond-725bcad1:80/files/plan.html",
        ] {
            assert!(!loadable(address), "{address}");
        }
        let long = |n: usize| format!("https://example.com/{}", "a".repeat(n));
        assert!(
            loadable(&long(1 << 20)),
            "a long address is the engine's to refuse"
        );
    }
}
