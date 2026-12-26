//! Web pages in a gpui window: a [`Page`] is one browser (CEF off-screen, or with feature
//! `native` the phone's own web view) drawn as a gpui view, telling its owner where it is
//! ([`PageState`]). How it is built is README.md.
#![cfg(any(feature = "cef", feature = "native"))]

#[cfg(feature = "cef")]
mod a11y;
#[cfg(feature = "cef")]
mod asks;
#[cfg(all(feature = "cef", target_os = "linux"))]
mod confined;
#[cfg(feature = "cef")]
mod cursor;
#[cfg(feature = "cef")]
mod downloads;
#[cfg(all(feature = "cef", target_os = "linux"))]
#[path = "engine/linux.rs"]
mod engine;
#[cfg(all(feature = "cef", target_os = "macos"))]
#[path = "engine/macos.rs"]
mod engine;
#[cfg(feature = "cef")]
mod frame;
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
mod wheel;
#[cfg(feature = "cef")]
mod zoom;

#[cfg(feature = "cef")]
pub use ducktape_artifact_fence::private;
#[cfg(not(feature = "cef"))]
pub use native::{
    Engine, Go, Page, Placed, Steer, Told, abilities, child, color_scheme, install,
    owes_unconfined, read_unconfined, serve, shutdown, tell, tree_owed,
};
#[cfg(feature = "cef")]
pub use page::Page;
#[cfg(feature = "cef")]
pub use scheme::serve;
pub use served::{Answer, Network, SCHEME, Served};
pub use state::{Found, Heard, Leave, Loaded, PageState, SocketHeard};

/// What this build's pages do beyond loading, going back and forward, reloading and stopping.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Abilities {
    pub serves_sockets: bool,
    pub finds: bool,
    pub zooms: bool,
}

#[cfg(feature = "cef")]
pub fn abilities() -> Abilities {
    Abilities {
        serves_sockets: true,
        finds: true,
        zooms: true,
    }
}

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
use ducktape_locale::{Phrase, phrase};
#[cfg(feature = "cef")]
use futures::StreamExt as _;
#[cfg(feature = "cef")]
use futures::channel::{mpsc, oneshot};
#[cfg(feature = "cef")]
use gpui_kit::{App, AsyncApp, WeakEntity, WindowId};
#[cfg(feature = "cef")]
use std::cell::RefCell;
#[cfg(feature = "cef")]
use std::collections::HashMap;
#[cfg(feature = "cef")]
use std::path::{Path, PathBuf};
#[cfg(feature = "cef")]
use std::rc::Rc;

/// `address`'s origin as an address (`https://host:port/`), when it has
/// one (not `data:` or `about:`): what a page's address is cut back to when
/// the whole one cannot be told, as it names the same site.
pub fn origin(address: &str) -> Option<String> {
    let origin = url::Url::parse(address).ok()?.origin();
    origin
        .is_tuple()
        .then(|| format!("{}/", origin.ascii_serialization()))
}

const THE_ENGINE_LOADS_PLAIN_HTTP: bool = cfg!(feature = "cef");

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
        ("http", Some(_)) if THE_ENGINE_LOADS_PLAIN_HTTP => true,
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

/// Where a page's ask for a new window goes.
#[cfg(feature = "cef")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WindowAsked {
    /// A browser of its own, drawn over the page, its opener kept.
    Opened,
    /// Its address, to the page itself or to its owner as a new window.
    Redirected,
}

#[cfg(feature = "cef")]
fn window_asked(fenced: bool, popup: bool, gestured: bool, address: &str) -> WindowAsked {
    let blank = address.is_empty() || address == "about:blank";
    let web = blank || (loadable(address) && !scheme::ours(address));
    let opened = !fenced && popup && gestured && web;
    match opened {
        true => WindowAsked::Opened,
        false => WindowAsked::Redirected,
    }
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
/// After gpui's run returns, on the main thread. On macOS it never returns:
/// AppKit ends the process inside it.
#[cfg(feature = "cef")]
pub fn shutdown() {
    #[cfg(target_os = "linux")]
    {
        let pages = ENGINE.with_borrow(|engine| match engine.status {
            Status::Running => Some(engine.pages.clone()),
            _ => None,
        });
        let Some(pages) = pages else { return };
        for (_, shared) in &pages {
            shared.close();
        }
        engine::turn_until(|| {
            close_held_browsers();
            !pages.iter().any(|(_, shared)| shared.open())
        });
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
}

#[derive(Default)]
#[cfg(feature = "cef")]
enum Status {
    #[default]
    Idle,
    /// Asked for by the first page, with the folder its profiles live under.
    Asked(PathBuf),
    Running,
    /// Why no page can show: said by every page.
    Refused(Phrase),
    #[cfg(target_os = "linux")]
    Down,
}

/// The engine, on the main thread: whether CEF runs and can make browsers, its pages,
/// one request context (cookies, cache) per profile directory.
#[derive(Default)]
#[cfg(feature = "cef")]
struct Engine {
    status: Status,
    ready: bool,
    pages: Vec<(WeakEntity<Page>, Rc<page::Shared>)>,
    contexts: HashMap<PathBuf, cef::RequestContext>,
    answers: HashMap<PathBuf, Rc<RefCell<asks::Answers>>>,
    dark: Option<bool>,
    /// Pages run outside Chromium's sandbox and the person has not said they read so: the file that will keep that they
    /// did.
    owed: Option<PathBuf>,
    /// Each told once the pages have heard something more ([`tree_owed`]).
    waiting: Vec<oneshot::Sender<()>>,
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
    static HELD_TO_CLOSE: RefCell<Vec<cef::Browser>> = RefCell::default();
    static TOLD: RefCell<Option<mpsc::Sender<()>>> = const { RefCell::new(None) };
}

#[cfg(feature = "cef")]
fn start(root: &Path, cx: &mut App) {
    if first_asked(root, cx) {
        engine::run(cx, begin);
    }
}

#[cfg(feature = "cef")]
fn first_asked(root: &Path, cx: &mut App) -> bool {
    let first = ENGINE.with_borrow_mut(|engine| {
        let idle = matches!(engine.status, Status::Idle);
        if idle {
            engine.status = Status::Asked(root.to_owned());
        }
        idle
    });
    if first {
        let (sender, inbox) = mpsc::channel(1);
        TOLD.set(Some(sender));
        keys::bind(cx);
        cx.spawn(async move |cx: &mut AsyncApp| settle(inbox, cx).await)
            .detach();
    }
    first
}

#[cfg(feature = "cef")]
fn begin() -> bool {
    let root = ENGINE.with_borrow(|engine| match &engine.status {
        Status::Asked(root) => Some(root.clone()),
        _ => None,
    });
    root.is_some_and(|root| began(initialize(&root)))
}

#[cfg(feature = "cef")]
fn began(outcome: Result<Option<PathBuf>, Phrase>) -> bool {
    let runs = outcome.is_ok();
    ENGINE.with_borrow_mut(|engine| {
        (engine.status, engine.owed) = match outcome {
            Ok(owed) => (Status::Running, owed),
            Err(reason) => (Status::Refused(reason), None),
        };
    });
    tell();
    runs
}

#[cfg(feature = "cef")]
pub(crate) fn refused() -> Option<Phrase> {
    ENGINE.with_borrow(|engine| match &engine.status {
        Status::Refused(reason) => Some(reason.clone()),
        #[cfg(target_os = "linux")]
        Status::Down => Some(phrase(
            "The web view has shut down.",
            "웹 보기가 종료되었습니다.",
        )),
        _ => None,
    })
}

#[cfg(feature = "cef")]
fn initialize(root: &Path) -> Result<Option<PathBuf>, Phrase> {
    #[cfg(target_os = "linux")]
    let sandbox = confined::usable();
    #[cfg(not(target_os = "linux"))]
    let sandbox = true;
    #[cfg(target_os = "macos")]
    if !mac::load() {
        return Err(phrase(
            "The web view's framework is not beside the app.",
            "웹 보기에 필요한 프레임워크가 앱 옆에 없습니다.",
        ));
    }
    let _ = cef::api_hash(cef::sys::CEF_API_VERSION_LAST, 0);
    let _ = std::fs::create_dir_all(root);
    if !handlers::initialize(sandbox, root) {
        let code = cef::get_exit_code();
        return Err(phrase(
            format!("The web view did not start (CEF exit code {code})."),
            format!("웹 보기를 시작하지 못했습니다(CEF 종료 코드 {code})."),
        ));
    }
    Ok(owed(sandbox, root.join(READ_UNCONFINED)))
}

/// Kept beside the pages' profiles once the person has read, on this device, that no sandbox works here.
#[cfg(feature = "cef")]
const READ_UNCONFINED: &str = "read-unconfined";

#[cfg(feature = "cef")]
fn owed(confined: bool, kept: PathBuf) -> Option<PathBuf> {
    (!confined && !kept.exists()).then_some(kept)
}

/// Pages run here with the person's own rights, and nobody has said on this device that they read so: the owner of a
/// page says it beside the page until [`read_unconfined`].
#[cfg(feature = "cef")]
pub fn owes_unconfined() -> bool {
    ENGINE.with_borrow(|engine| engine.owed.is_some())
}

#[cfg(feature = "cef")]
pub fn read_unconfined() {
    let owed = ENGINE.with_borrow_mut(|engine| engine.owed.take());
    if let Some(kept) = owed {
        let _ = std::fs::write(kept, "");
    }
}

/// CEF told something, or a page went out of sight, or drew its tree or let it go: the pages hear it,
/// outside CEF's callbacks and the draw, and so does who waits for a tree ([`tree_owed`]).
#[cfg(feature = "cef")]
pub(crate) fn tell() {
    TOLD.with_borrow_mut(|told| {
        if let Some(told) = told {
            let _ = told.try_send(());
        }
    });
}

#[cfg(feature = "cef")]
pub(crate) fn ready() {
    ENGINE.with_borrow_mut(|engine| engine.ready = true);
    tell();
}

#[cfg(feature = "cef")]
pub(crate) fn gpu_helper_started() {
    let pages = ENGINE.with_borrow(|engine| engine.pages.clone());
    for (_, shared) in &pages {
        shared.show_again();
    }
}

#[cfg(feature = "cef")]
fn running() -> bool {
    ENGINE.with_borrow(|engine| matches!(engine.status, Status::Running))
}

#[cfg(feature = "cef")]
async fn settle(mut told: mpsc::Receiver<()>, cx: &mut AsyncApp) {
    while told.next().await.is_some() {
        if refused().is_some() {
            refuse_pages(cx);
            return;
        }
        if !running() {
            continue;
        }
        close_held_browsers();
        let (ready, pages) = ENGINE.with_borrow_mut(|engine| {
            engine.drop_closed_pages();
            (engine.ready, engine.pages.clone())
        });
        for (page, shared) in pages {
            if ready {
                shared.create(context);
            }
            let _ = page.update(cx, |page, cx| page.settled(cx));
        }
        for waiting in ENGINE.with_borrow_mut(|engine| std::mem::take(&mut engine.waiting)) {
            let _ = waiting.send(());
        }
    }
}

/// While the newest frame of one of `windows` holds a page that has loaded, and none of the
/// accessibility tree the page was asked for: the wait until the pages have heard something more. A page
/// that has none to send, as its renderer ended or it went out of sight, owes none, nor does one its owner
/// draws no more.
#[cfg(feature = "cef")]
pub fn tree_owed(windows: &[WindowId]) -> Option<oneshot::Receiver<()>> {
    ENGINE.with_borrow_mut(|engine| {
        let mut pages = engine.pages.iter();
        let is_owed = pages.any(|(_, page)| page.owes_its_tree(windows));
        is_owed.then(|| {
            let (tell, told) = oneshot::channel();
            engine.waiting.push(tell);
            told
        })
    })
}

#[cfg(feature = "cef")]
fn refuse_pages(cx: &mut AsyncApp) {
    let pages = ENGINE.with_borrow_mut(|engine| {
        engine.waiting.clear();
        std::mem::take(&mut engine.pages)
    });
    for (page, shared) in pages {
        shared.state.borrow_mut().loaded = Some(Loaded::Failed);
        shared.dirty.set(true);
        let _ = page.update(cx, |page, cx| page.settled(cx));
    }
}

/// Closed by the next [`settle`]: CEF refuses a close inside its own callback.
#[cfg(feature = "cef")]
pub(crate) fn close_soon(browser: cef::Browser) {
    HELD_TO_CLOSE.with_borrow_mut(|browsers| browsers.push(browser));
    tell();
}

#[cfg(feature = "cef")]
fn close_held_browsers() {
    use cef::{ImplBrowser as _, ImplBrowserHost as _};
    for browser in HELD_TO_CLOSE.take() {
        if let Some(host) = browser.host() {
            host.close_browser(1);
        }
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

#[cfg(feature = "cef")]
fn answers(profile: &Path) -> Rc<RefCell<asks::Answers>> {
    ENGINE.with_borrow_mut(|engine| {
        (engine.answers.entry(profile.to_path_buf()))
            .or_insert_with(|| Rc::new(RefCell::new(asks::Answers::read(profile))))
            .clone()
    })
}

#[cfg(feature = "cef")]
fn register(page: WeakEntity<Page>, shared: Rc<page::Shared>) {
    ENGINE.with_borrow_mut(|engine| engine.pages.push((page, shared)));
    tell();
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

    #[test]
    fn a_phone_page_loads_plain_http_only_from_this_machine() {
        for address in [
            "http://127.0.0.1:8765/page.html",
            "http://127.0.0.2/",
            "http://localhost/",
            "http://[::1]:8000/",
            "http://localhost\\@evil.com/",
        ] {
            assert!(loads(address), "{address}");
        }
        for address in [
            "http://example.com",
            "http://localhost:80@evil.com/",
            "http://evil.com\\@localhost/",
            "http://evil.com\\.localhost/",
            "http://localhost.evil.com/",
            "http://127.0.0.1.nip.io/",
            "http://[::2]/",
            "http://[::ffff:127.0.0.1]/",
            "http://0.0.0.0/",
            "http://0/",
            "http://l\u{43e}calhost/",
            "http://xn--lcalhost-nbh/",
            "http://foo.localhost/",
            "http://localhost./",
        ] {
            assert!(!loads(address), "{address}");
        }
    }
}

#[cfg(all(test, feature = "cef"))]
mod tests {
    use super::{WindowAsked, color_scheme, dark, loadable, loads, origin, window_asked};

    #[test]
    fn a_device_is_told_once_that_no_sandbox_works_and_never_where_one_does() {
        let kept = std::env::temp_dir().join(format!("read-unconfined-{}", std::process::id()));
        let _ = std::fs::remove_file(&kept);
        assert_eq!(super::owed(true, kept.clone()), None);
        assert_eq!(super::owed(false, kept.clone()), Some(kept.clone()));
        std::fs::write(&kept, "").unwrap();
        assert_eq!(super::owed(false, kept.clone()), None);
        let _ = std::fs::remove_file(&kept);
    }

    #[test]
    fn a_web_pages_pressed_popup_opens_a_window_of_its_own() {
        let sign_in = "https://accounts.google.com/o/oauth2/v2/auth";
        assert_eq!(
            window_asked(false, true, true, sign_in),
            WindowAsked::Opened
        );
        assert_eq!(
            window_asked(false, true, true, "about:blank"),
            WindowAsked::Opened
        );
        assert_eq!(window_asked(false, true, true, ""), WindowAsked::Opened);
    }

    #[test]
    fn a_tab_an_unpressed_popup_a_duck_pages_popup_or_a_duck_address_is_redirected() {
        let site = "https://example.com/";
        assert_eq!(
            window_asked(false, false, true, site),
            WindowAsked::Redirected
        );
        assert_eq!(
            window_asked(false, true, false, site),
            WindowAsked::Redirected
        );
        assert_eq!(
            window_asked(true, true, true, site),
            WindowAsked::Redirected
        );
        let duck = "duck://duckpond-725bcad1/files/shared/a.html";
        assert_eq!(
            window_asked(false, true, true, duck),
            WindowAsked::Redirected
        );
        let file = "file:///etc/passwd";
        assert_eq!(
            window_asked(false, true, true, file),
            WindowAsked::Redirected
        );
    }

    #[test]
    fn a_desktop_page_opens_duck_addresses_too() {
        assert!(loads("duck://duckpond-725bcad1/files/shared/a.html"));
        assert!(loads("https://example.com/a"));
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
    fn https_http_and_duck_load_and_nothing_else() {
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
            "http://example.com",
            "http://neverssl.com/a?b",
            "http://192.168.1.1/",
            "http://localhost.evil.com/",
            "http://0.0.0.0/",
            "duck://duckpond-725bcad1/files/shared/plan.html",
            "duck://duckpond-725bcad1/blobs/00ff",
        ] {
            assert!(loadable(address), "{address}");
        }
        for address in [
            "",
            "https://",
            "example.com",
            "http://",
            "http://user:secret@example.com/",
            // user info: the host is evil.com
            "http://localhost:80@evil.com/",
            "http://127.0.0.1@evil.com/",
            "https://user:secret@example.com/",
            "https://user@example.com/",
            // not http(s), whatever follows
            "view-source:https://example.com/",
            "view-source:http://localhost/",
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
