//! What a phone gives the host core (`contract::OsServices`), and the one
//! place the phone shell names an OS: an arm per phone, the shape of gpui's
//! `current_platform`. Each arm is also where its launcher enters: the C ABI
//! `main` the iOS launcher calls ([`ios`]), the JNI entries of the Android
//! Activity ([`android`]).
//!
//! Directories are the app container's, handed in by the launcher (as the
//! Expo core takes its `data_dir`); keys are the Expo build's ([`crate::key`]);
//! banners are the OS's own while the app is in front ([`PhoneBanners`]); no
//! node runs here, so no invite is minted.

#[cfg(target_os = "android")]
pub mod android;
#[cfg(any(target_os = "ios", target_os = "android", test))]
mod keeps;
#[cfg(any(target_os = "ios", test))]
mod sheets;
/// iOS: the launcher's C entry ([`ios::ffi`]); gpui_ios answers the rest.
#[cfg(target_os = "ios")]
pub mod ios {
    pub(crate) mod artifact;
    pub mod ffi;
    pub(crate) mod pages;

    /// Tells gpui_ios the keyboard a field asks for, which its text view
    /// answers UIKit's `keyboardType` and `isSecureTextEntry` with.
    pub fn keyboard(keyboard: ducktape_host::contract::Keyboard) {
        use ducktape_gpui_ios::KeyboardKind as Kind;
        use view_wire::VirtualKeyboard as Asked;
        ducktape_gpui_ios::ios::set_keyboard(ducktape_gpui_ios::Keyboard {
            kind: match keyboard.kind {
                Asked::Text => Kind::Text,
                Asked::Numeric => Kind::Numeric,
                Asked::Decimal => Kind::Decimal,
                Asked::Tel => Kind::Tel,
                Asked::Email => Kind::Email,
                Asked::Url => Kind::Url,
                Asked::Search => Kind::Search,
            },
            secure: keyboard.secure,
        });
    }

    /// Tells gpui_ios where the focused field sits, which its text view takes
    /// touches over, and where its text is drawn, which UIKit lays its handles
    /// and loupe over.
    pub fn text_frame(frame: ducktape_host::contract::TextFrame) {
        ducktape_gpui_ios::ios::set_text_frame(ducktape_gpui_ios::TextFrame {
            field: frame.field,
            text: frame.text,
        });
    }

    pub(crate) fn hand_edits() {
        use ducktape_gpui_ios::EditItem;
        use ducktape_host::contract::{EditAction, Signal};
        fn edited(item: EditItem) {
            super::send(Signal::Edit(match item {
                EditItem::Cut => EditAction::Cut,
                EditItem::Copy => EditAction::Copy,
                EditItem::Paste => EditAction::Paste,
            }));
        }
        ducktape_gpui_ios::ios::on_edit(edited);
    }

    /// Which of Apple's servers this build's APNs tokens belong to: the
    /// `aps-environment` of the provisioning profile the app was signed
    /// with (`embedded.mobileprovision` beside the executable, its plist in
    /// the clear inside the signed blob): `development` is the sandbox, as
    /// an Xcode build on a device is; `production` is TestFlight's and the
    /// App Store's, which ships no profile at all.
    pub fn apns_environment() -> &'static str {
        static ENV: std::sync::OnceLock<&'static str> = std::sync::OnceLock::new();
        ENV.get_or_init(|| {
            let profile = std::env::current_exe()
                .ok()
                .and_then(|exe| exe.parent().map(|dir| dir.join("embedded.mobileprovision")));
            let bytes = profile
                .and_then(|profile| std::fs::read(profile).ok())
                .unwrap_or_default();
            let text = String::from_utf8_lossy(&bytes);
            let value = text
                .find("<key>aps-environment</key>")
                .and_then(|at| {
                    let rest = &text[at..];
                    rest.find("<string>")
                        .map(|open| &rest[open + "<string>".len()..])
                })
                .and_then(|rest| rest.split('<').next())
                .map(str::trim);
            match value {
                Some("development") => "sandbox",
                _ => "production",
            }
        })
    }
}

use ducktape_host::backend::Appearance;
use ducktape_host::backend::app_log::{self, Launches};
#[cfg(not(target_arch = "wasm32"))]
use ducktape_host::contract::{
    Banners, EditMenu, KeyKind, KeyRefusal, KeyStorage, Limits, MintInvite, NetworkKeys, OsFacts,
    OsServices, Preload, RunnerConfig, Secrets, SoftKeyboard, TextFrame, ViewRunner,
};
use ducktape_host::contract::{Dirs, Inbound, Signal};
#[cfg(not(target_arch = "wasm32"))]
use ducktape_host::motion;
#[cfg(not(target_arch = "wasm32"))]
use ducktape_host::runtime::Answered;
use ducktape_host::runtime::notify::Notice;
#[cfg(not(target_arch = "wasm32"))]
use ducktape_host::runtime::notify::{Click, NoticeKind};
#[cfg(not(target_arch = "wasm32"))]
use gpui_kit::WindowInsets;
use gpui_kit::{App, AppLifecyclePhase, Context, Subscription, Window};
use std::path::Path;
#[cfg(not(target_arch = "wasm32"))]
use std::path::PathBuf;
#[cfg(not(target_arch = "wasm32"))]
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock, PoisonError};

static INBOUND: OnceLock<Inbound> = OnceLock::new();

static APP_LOG: OnceLock<Option<Launches>> = OnceLock::new();

/// Keeps the host's inbound sender for [`send`]. Once: the host starts once
/// per process.
pub fn install_inbound(inbound: Inbound) {
    INBOUND.get_or_init(|| inbound);
}

/// Hands `signal` to the host; dropped before the host has started (the
/// state it nudges is read again when the window first draws).
pub fn send(signal: Signal) {
    if let Some(inbound) = INBOUND.get() {
        inbound.send(signal);
    }
}

static IN_HAND: Mutex<String> = Mutex::new(String::new());

static IN_FRONT: AtomicBool = AtomicBool::new(true);

pub(crate) fn hold_chain(chain: &str) {
    let mut held = IN_HAND.lock().unwrap_or_else(PoisonError::into_inner);
    if *held != chain {
        *held = chain.to_owned();
    }
}

fn in_hand() -> String {
    IN_HAND
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
}

#[cfg_attr(
    not(any(target_os = "ios", target_os = "android")),
    expect(dead_code, reason = "only a phone's lifecycle calls it")
)]
fn lifecycle(phase: AppLifecyclePhase) {
    let front = !matches!(
        phase,
        AppLifecyclePhase::Background | AppLifecyclePhase::Disconnected
    );
    IN_FRONT.store(front, Ordering::Relaxed);
    send(Signal::Lifecycle(phase));
}

static LINKS: OnceLock<(
    async_channel::Sender<String>,
    async_channel::Receiver<String>,
)> = OnceLock::new();

fn links() -> &'static (
    async_channel::Sender<String>,
    async_channel::Receiver<String>,
) {
    LINKS.get_or_init(async_channel::unbounded)
}

/// Hands `url` to the shell ([`links_to_open`]).
pub fn link(url: String) {
    if let Err(error) = links().0.try_send(url) {
        tracing::error!(target: "ducktape::phone", %error, "a link the OS handed over was lost");
    }
}

type AnswersByLink = std::collections::BTreeMap<String, (String, view_wire::methods::Answered)>;

fn answers_by_link() -> std::sync::MutexGuard<'static, AnswersByLink> {
    static ANSWERS: OnceLock<std::sync::Mutex<AnswersByLink>> = OnceLock::new();
    ANSWERS
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// An answer the person picked on a program's notice the OS showed: its link opens, and the
/// answer waits there for that program's seat ([`answer_for`]). Whether it was taken.
pub fn answer(payload: &str, key: String, text: String) -> bool {
    let Some(shown) = OsNotice::of(payload, 0, false, true) else {
        tracing::error!(target: "ducktape::phone", "an answer on a notice that is no program's");
        return false;
    };
    let notice = shown.notice;
    let banner_prefix = format!("{}/", notice.program);
    let tag = (notice.tag.strip_prefix(&banner_prefix))
        .unwrap_or(notice.tag.as_str())
        .to_owned();
    tracing::info!(target: "ducktape::phone", %tag, %key, "an answer on a notice: its link opens");
    let answered = view_wire::methods::Answered { tag, key, text };
    answers_by_link().insert(notice.link.clone(), (notice.program, answered));
    link(notice.link);
    true
}

/// The answer waiting under `link`, handed out once, and only to a seat of the program whose
/// notice it answers.
pub fn answer_for(link: &str, program: &str) -> Option<view_wire::methods::Answered> {
    let (answered_program, answered) = answers_by_link().remove(link)?;
    let same_program = answered_program == program;
    if !same_program {
        tracing::warn!(target: "ducktape::phone", %link, answered_program, program, "an answer on a notice is not handed to another program's seat");
        return None;
    }
    Some(answered)
}

/// A program's notice the OS showed (`App.swift`'s `Ring`, `Ring.kt`), as
/// the push server carried it: its payload is `Push::payload`'s in
/// `crates/pushd` (`kind`, `chain`, `program`, `tag`, `title`, `body`,
/// `link`, `until`; on Android every value a string, FCM's data), the
/// banner its centre let through. This phone's own banner carries the same
/// ([`banner_payload`]), and `at`, its row's time.
#[derive(Clone, Debug, PartialEq)]
pub struct OsNotice {
    /// The banner the push server's centre let through.
    pub notice: Notice,
    /// Unix seconds the OS showed it at.
    pub at: i64,
    /// Handed over as it came while the app was in front, and the OS
    /// showed nothing: this phone's own notifier banners it
    /// ([`OsNotice::shows_in_front`]).
    pub front: bool,
    /// The person opened it from the OS.
    pub opened: bool,
}

impl OsNotice {
    /// `payload` (JSON) as the OS kept it, shown at `at` unless it names
    /// its own time (this phone's banner: its row's, which the OS's comes a
    /// moment after); `None` for one that is no program's notice (a call, a
    /// withdraw, a banner with no row, not the carrier's).
    pub fn of(payload: &str, at: i64, front: bool, opened: bool) -> Option<Self> {
        let payload: serde_json::Value = serde_json::from_str(payload).ok()?;
        let text = |key: &str| payload[key].as_str().unwrap_or_default().to_owned();
        if text("kind") != "notice" || text("chain").is_empty() || text("program").is_empty() {
            return None;
        }
        let own = payload["at"].as_i64().or_else(|| text("at").parse().ok());
        let at = own.unwrap_or(at);
        Some(Self {
            notice: Notice {
                chain: text("chain"),
                title: text("title"),
                body: text("body"),
                tag: text("tag"),
                program: text("program"),
                link: text("link"),
                ..Notice::default()
            },
            at,
            front,
            opened,
        })
    }

    fn shows_in_front(&self, in_hand: &str, in_front: bool) -> bool {
        self.front && !(in_front && self.notice.chain == in_hand)
    }
}

static OS_NOTICES: OnceLock<(
    async_channel::Sender<OsNotice>,
    async_channel::Receiver<OsNotice>,
)> = OnceLock::new();

fn os_notice_channel() -> &'static (
    async_channel::Sender<OsNotice>,
    async_channel::Receiver<OsNotice>,
) {
    OS_NOTICES.get_or_init(async_channel::unbounded)
}

/// Hands the OS's notice `payload` (JSON), shown at `at`, to the shell
/// ([`os_notices`]); one that is no program's notice is let go. Whether the
/// OS shows one that came while the app is in front
/// ([`OsNotice::shows_in_front`]). From the OS's own thread: it reads only
/// what the shell published.
pub fn os_notice(payload: &str, at: i64, front: bool, opened: bool) -> bool {
    let Some(mut notice) = OsNotice::of(payload, at, front, opened) else {
        tracing::debug!(target: "ducktape::phone", "an OS notice that is no program's");
        return false;
    };
    let shows = notice.shows_in_front(&in_hand(), IN_FRONT.load(Ordering::Relaxed));
    notice.front &= !shows;
    if let Err(error) = os_notice_channel().0.try_send(notice) {
        tracing::error!(target: "ducktape::phone", %error, "an OS notice was lost");
    }
    shows
}

/// Takes the OS's notices under `tag` (the push server's banner tag,
/// `<program>/<tag>`; each notice is its own notification there) out of its
/// list: their row was read or cleared here, or its program said it was
/// seen. Nothing when none stands there. Any thread.
pub fn withdraw_notice(tag: &str) {
    #[cfg(target_os = "ios")]
    ios::ffi::withdraw_notice(tag);
    #[cfg(target_os = "android")]
    android::jni::withdraw_notice(tag);
    #[cfg(test)]
    WITHDRAWN.with(|withdrawn| withdrawn.borrow_mut().push(tag.to_owned()));
    #[cfg(not(any(target_os = "ios", target_os = "android", test)))]
    let _ = tag;
}

#[cfg(test)]
thread_local! {
    /// What [`withdraw_notice`] took out of the OS's list, in a test.
    pub static WITHDRAWN: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

pub(crate) fn os_notices() -> async_channel::Receiver<OsNotice> {
    os_notice_channel().1.clone()
}

type Tokens = std::collections::BTreeMap<String, String>;
type Moved = (async_channel::Sender<()>, async_channel::Receiver<()>);

#[cfg(not(test))]
static PUSH_TOKENS: std::sync::Mutex<Tokens> = std::sync::Mutex::new(Tokens::new());

#[cfg(not(test))]
static PUSH_MOVED: OnceLock<Moved> = OnceLock::new();

#[cfg(test)]
thread_local! {
    static PUSH_TOKENS: std::sync::Mutex<Tokens> = const { std::sync::Mutex::new(Tokens::new()) };
    static PUSH_MOVED: Moved = async_channel::bounded(1);
}

fn tokens<R>(change: impl FnOnce(&mut Tokens) -> R) -> R {
    let held = |tokens: &std::sync::Mutex<Tokens>| {
        change(
            &mut tokens
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()),
        )
    };
    #[cfg(not(test))]
    return held(&PUSH_TOKENS);
    #[cfg(test)]
    PUSH_TOKENS.with(held)
}

fn push_moved() -> Moved {
    #[cfg(not(test))]
    return PUSH_MOVED.get_or_init(|| async_channel::bounded(1)).clone();
    #[cfg(test)]
    PUSH_MOVED.with(Clone::clone)
}

/// Keeps `token` as this device's push token of `kind`; an empty one says
/// the OS took that kind back. The registrar is woken when the kept one moved.
pub fn push_token(kind: &str, token: String) {
    tracing::debug!(target: "ducktape::phone", kind, "this device's push token");
    let moved = tokens(|tokens| {
        let kept = tokens.insert(kind.to_owned(), token.clone());
        kept != Some(token)
    });
    if moved {
        push_moved().0.try_send(()).ok();
    }
}

/// Wakes once per move of the tokens ([`push_token`]).
pub fn push_tokens_moved() -> async_channel::Receiver<()> {
    push_moved().1
}

/// Which of Apple's servers this build's APNs tokens belong to
/// (`production` or `sandbox`); an Android build's tokens have no such
/// side, and the registrar sends none for them.
pub fn push_environment() -> &'static str {
    #[cfg(target_os = "ios")]
    {
        ios::apns_environment()
    }
    #[cfg(not(target_os = "ios"))]
    {
        "production"
    }
}

/// What the OS said of each push token kind this run ([`push_token`]): its
/// token, or empty once it took that kind back.
pub fn push_tokens() -> std::collections::BTreeMap<String, String> {
    tokens(|tokens| tokens.clone())
}

pub(crate) fn links_to_open() -> async_channel::Receiver<String> {
    links().1.clone()
}

/// The host's directories inside the app container: `documents` is the
/// directory the OS keeps and backs up (iOS `Documents`, Android
/// `filesDir`), `caches` the one it may purge (iOS `Library/Caches`, Android
/// `cacheDir`).
///
/// `remotes` is pinned to `<documents>/remotes`, where the Expo build kept
/// its keyrings (mobile `node.rs:156`, `index.ts:15`): the keyring's name is
/// the key's alias, so any other place loses the key on the update (SPEC
/// §4.8). The rest is the host's own, under `ducktape/`, beside the Expo
/// build's `store` and never in it. `runtime` (the AX door's file) is the
/// cache directory, where the walk reads it (SPEC §11.2).
pub fn dirs(documents: &Path, caches: &Path) -> Dirs {
    let own = documents.join("ducktape");
    let cache = caches.join("ducktape");
    Dirs {
        config: own.join("config"),
        data: own.join("data"),
        remotes: documents.join("remotes"),
        runtime: cache.clone(),
        cache,
        views_override: None,
    }
}

#[cfg_attr(
    not(any(target_os = "ios", target_os = "android")),
    expect(dead_code, reason = "only a phone's launcher enters")
)]
pub(crate) fn install_log(caches: Option<&Path>, stderr: bool) {
    APP_LOG.get_or_init(|| {
        let launches = caches.map(|caches| Launches::in_dir(&caches.join("ducktape")));
        let begun = launches.as_ref().map(Launches::begin).transpose();
        let (file, unbegun) = match begun {
            Ok(file) => (file, None),
            Err(error) => (None, Some(error)),
        };
        app_log::install(file, stderr, None);
        if let Some(error) = unbegun {
            tracing::error!(target: "ducktape::phone", %error, "the app's log could not be begun");
        }
        launches
    });
}

pub(crate) fn app_log() -> Option<&'static Launches> {
    APP_LOG.get().and_then(Option::as_ref)
}

#[cfg(not(target_arch = "wasm32"))]
fn made(dirs: &Dirs) -> std::io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt as _, PermissionsExt as _};
    for dir in [&dirs.config, &dirs.data, &dirs.remotes, &dirs.cache] {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&dirs.runtime)?;
    std::fs::set_permissions(&dirs.runtime, std::fs::Permissions::from_mode(0o700))
}

/// The phone's `OsServices`.
#[cfg(not(target_arch = "wasm32"))]
pub struct PhoneOs {
    dirs: Dirs,
    reader: Arc<dyn noded_client::Signer>,
}

#[cfg(not(target_arch = "wasm32"))]
impl PhoneOs {
    fn facts_of() -> OsFacts {
        OsFacts {
            mac_modifiers: false,
            rss_unit: if cfg!(target_os = "ios") { 1 } else { 1024 },
            touch_first: true,
            os_edits_touched_text: cfg!(target_os = "ios"),
            device_label: "Phone",
            device_noun: "phone",
            one_layout: true,
            floats: false,
            motion: if cfg!(target_os = "android") {
                motion::ANDROID
            } else {
                motion::IOS
            },
            os_asks_notices: true,
            feeds_follow_screen: true,
        }
    }

    pub(crate) fn open(documents: PathBuf, caches: PathBuf) -> Result<Self, String> {
        let dirs = dirs(&documents, &caches);
        made(&dirs).map_err(|error| format!("Could not make the app's folders: {error}"))?;
        let reader =
            crate::key::Reader::new().ok_or("This phone gave no randomness for a reader key.")?;
        Ok(Self {
            dirs,
            reader: Arc::new(reader),
        })
    }
}

#[cfg(not(target_arch = "wasm32"))]
struct PhoneArtifacts;

#[cfg(not(target_arch = "wasm32"))]
impl ducktape_host::contract::Artifacts for PhoneArtifacts {
    fn show(&self, address: &str) {
        #[cfg(target_os = "ios")]
        ios::artifact::show(address);
        #[cfg(not(target_os = "ios"))]
        let _ = address;
    }
}

#[cfg(not(target_arch = "wasm32"))]
struct PhoneBanners;

#[cfg(not(target_arch = "wasm32"))]
struct PhoneFiles;

#[cfg(not(target_arch = "wasm32"))]
impl ducktape_host::contract::Files for PhoneFiles {
    fn pick(&self, multiple: bool, done: ducktape_host::contract::PickDone) {
        let done = ducktape_host::files::opening_copies(done);
        #[cfg(target_os = "ios")]
        ios::ffi::pick(multiple, done);
        #[cfg(target_os = "android")]
        std::thread::spawn(move || done(android::jni::pick_files(multiple)));
        #[cfg(not(any(target_os = "ios", target_os = "android")))]
        {
            let _ = multiple;
            done(Err(NO_DIALOGS.into()));
        }
    }

    fn keep(
        &self,
        name: &str,
        parts: ducktape_host::contract::Parts,
        done: ducktape_host::contract::KeepDone,
    ) -> ducktape_host::contract::Unkeep {
        let cache = &ducktape_host::contract::os().dirs().cache;
        ducktape_host::files::keep_in_cache(cache, name, parts, done, keep_with_the_os)
    }
    fn preview(
        &self,
        files: Vec<(String, ducktape_host::contract::Parts)>,
        selected: u32,
        done: ducktape_host::contract::KeepDone,
    ) -> ducktape_host::contract::Unkeep {
        let cache = &ducktape_host::contract::os().dirs().cache;
        ducktape_host::files::keep_many_in_cache(cache, files, done, move |paths, done| {
            preview_with_the_os(paths, selected, done)
        })
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn preview_with_the_os(
    paths: &[PathBuf],
    selected: u32,
    done: ducktape_host::contract::KeepDone,
) -> ducktape_host::contract::Unkeep {
    #[cfg(target_os = "ios")]
    {
        ios::ffi::preview(paths, selected, done)
    }
    #[cfg(target_os = "android")]
    {
        let paths = paths.to_vec();
        let ticket = keeps::KEEPS.hand(done);
        std::thread::spawn(move || {
            keeps::KEEPS.answer(
                ticket,
                android::jni::preview_files(&paths, selected, ticket),
            );
        });
        Box::new(move || keeps::KEEPS.unkeep(ticket))
    }
    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    {
        let _ = (paths, selected);
        done(Err(NO_DIALOGS.into()));
        Box::new(|| {})
    }
}

#[cfg(target_os = "ios")]
pub(crate) fn keep_with_the_os(
    path: &Path,
    done: ducktape_host::contract::KeepDone,
) -> ducktape_host::contract::Unkeep {
    ios::ffi::keep(path, done)
}

#[cfg(target_os = "android")]
pub(crate) fn keep_with_the_os(
    path: &Path,
    done: ducktape_host::contract::KeepDone,
) -> ducktape_host::contract::Unkeep {
    let path = path.to_path_buf();
    let ticket = keeps::KEEPS.hand(done);
    std::thread::spawn(move || {
        keeps::KEEPS.answer(ticket, android::jni::keep_file(&path, ticket));
    });
    Box::new(move || keeps::KEEPS.unkeep(ticket))
}

#[cfg(not(any(target_os = "ios", target_os = "android")))]
pub(crate) fn keep_with_the_os(
    path: &Path,
    done: ducktape_host::contract::KeepDone,
) -> ducktape_host::contract::Unkeep {
    let _ = path;
    done(Err(NO_DIALOGS.into()));
    Box::new(|| {})
}

#[cfg(not(any(target_os = "ios", target_os = "android")))]
const NO_DIALOGS: &str = "this build of the phone has no launcher to open a file dialog";

#[cfg(not(target_arch = "wasm32"))]
impl Banners for PhoneBanners {
    fn post(&self, notice: &Notice, click: Option<Click>) -> bool {
        let row = match click {
            Some(Click::Row { chain, row }) => Some(row_at(&chain, row)),
            _ => None,
        };
        let front = IN_FRONT.load(Ordering::Relaxed);
        match banner_payload(notice, row, &in_hand(), front) {
            Some(payload) => show_banner(&payload.to_string()),
            None => false,
        }
    }

    fn withdraw(&self, _: &str, tag: &str) {
        withdraw_notice(tag);
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn row_at(chain: &str, id: u64) -> i64 {
    let center = ducktape_host::runtime::notify::center().lock();
    let row = center.entries(chain).find(|entry| entry.id == id);
    row.map_or_else(ducktape_host::runtime::notify::wall, |entry| entry.at)
}

#[cfg(not(target_arch = "wasm32"))]
fn banner_payload(
    notice: &Notice,
    row: Option<i64>,
    chain: &str,
    front: bool,
) -> Option<serde_json::Value> {
    if !front || chain.is_empty() || notice.kind == NoticeKind::Call {
        return None;
    }
    let mut payload = serde_json::json!({
        "kind": "banner",
        "chain": chain,
        "program": notice.program,
        "tag": notice.tag,
        "title": notice.title,
        "body": notice.body,
        "id": notice.os_id(),
    });
    if let Some(at) = row {
        payload["kind"] = "notice".into();
        payload["link"] = notice.link.clone().into();
        payload["until"] = notice.until.into();
        payload["at"] = at.into();
        if notice.attention {
            payload["attention"] = true.into();
        }
        if !notice.answers.is_empty() {
            payload["answers"] = serde_json::to_value(&notice.answers).unwrap_or_default();
        }
    }
    Some(payload)
}

#[cfg(not(target_arch = "wasm32"))]
fn show_banner(payload: &str) -> bool {
    #[cfg(target_os = "ios")]
    {
        ios::ffi::banner(payload)
    }
    #[cfg(target_os = "android")]
    {
        android::jni::banner(payload)
    }
    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    {
        let _ = payload;
        false
    }
}

#[cfg(target_os = "ios")]
struct Movies;

#[cfg(target_os = "ios")]
impl ducktape_host::contract::Videos for Movies {
    fn open(
        &self,
        name: &str,
        bytes: std::sync::Arc<dyn ducktape_av::MovieBytes>,
        paused: bool,
        fit: gpui_kit::ObjectFit,
        cx: &mut gpui_kit::App,
    ) -> gpui_kit::Entity<ducktape_av::Movie> {
        use gpui_kit::AppContext as _;
        cx.new(|cx| ducktape_av::Movie::new(bytes, name, paused, fit, cx))
    }
}

#[cfg(any(target_os = "ios", target_os = "android"))]
fn on_key_store<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, KeyRefusal> + Send + 'static,
) -> rt::Fut<'static, Result<T, KeyRefusal>> {
    Box::pin(async move {
        rt::task::blocking(work).await.unwrap_or_else(|_| {
            Err(KeyRefusal::Broken(
                "opening this device's key did not finish".into(),
            ))
        })
    })
}

#[cfg(any(target_os = "ios", target_os = "android"))]
fn kept_key(
    keyring: &str,
    kind: KeyKind,
) -> Result<Option<Arc<dyn noded_client::Signer>>, KeyRefusal> {
    match crate::key::held(keyring, kind).map_err(KeyRefusal::Denied)? {
        true => opened_key(keyring, kind).map(Some),
        false => Ok(None),
    }
}

#[cfg(any(target_os = "ios", target_os = "android"))]
fn opened_key(keyring: &str, kind: KeyKind) -> Result<Arc<dyn noded_client::Signer>, KeyRefusal> {
    let key: Arc<dyn noded_client::Signer> = match kind {
        KeyKind::Ed25519 => {
            Arc::new(crate::key::DeviceKey::open(keyring).map_err(KeyRefusal::Denied)?)
        }
        KeyKind::MlDsa65 => {
            Arc::new(crate::key::MovedKey::open(keyring).map_err(KeyRefusal::Denied)?)
        }
    };
    let public = noded_client::hex::hex_encode(&key.public_key());
    tracing::info!(target: "ducktape::phone", keyring, ?kind, %public, "this device's key opened");
    Ok(key)
}

#[cfg(not(target_arch = "wasm32"))]
impl OsServices for PhoneOs {
    fn dirs(&self) -> &Dirs {
        &self.dirs
    }

    fn disk(&self) -> &dyn noded_client::fs::Disk {
        &noded_client::fs::Native
    }

    fn network_keys(&self, keyring: &str) -> rt::Fut<'static, Result<NetworkKeys, KeyRefusal>> {
        #[cfg(any(target_os = "ios", target_os = "android"))]
        {
            let keyring = keyring.to_owned();
            on_key_store(move || {
                Ok(NetworkKeys {
                    classical: kept_key(&keyring, KeyKind::Ed25519)?,
                    moved: kept_key(&keyring, KeyKind::MlDsa65)?,
                })
            })
        }
        #[cfg(not(any(target_os = "ios", target_os = "android")))]
        {
            let _ = keyring;
            Box::pin(std::future::ready(Err(KeyRefusal::NoStore(
                NO_STORE.into(),
            ))))
        }
    }

    fn make_device_key(
        &self,
        keyring: &str,
        kind: KeyKind,
    ) -> rt::Fut<'static, Result<Option<Arc<dyn noded_client::Signer>>, KeyRefusal>> {
        #[cfg(any(target_os = "ios", target_os = "android"))]
        {
            let keyring = keyring.to_owned();
            on_key_store(move || opened_key(&keyring, kind).map(Some))
        }
        #[cfg(not(any(target_os = "ios", target_os = "android")))]
        {
            let _ = (keyring, kind);
            Box::pin(std::future::ready(Err(KeyRefusal::NoStore(
                NO_STORE.into(),
            ))))
        }
    }

    fn key_storage(&self, keyring: &str, kind: KeyKind) -> Result<KeyStorage, KeyRefusal> {
        #[cfg(any(target_os = "ios", target_os = "android"))]
        {
            crate::key::storage(keyring, kind).map_err(KeyRefusal::Broken)
        }
        #[cfg(not(any(target_os = "ios", target_os = "android")))]
        {
            let _ = (keyring, kind);
            Err(KeyRefusal::NoStore(NO_STORE.into()))
        }
    }

    fn secrets(&self) -> Option<&dyn Secrets> {
        #[cfg(any(target_os = "ios", target_os = "android"))]
        {
            Some(&crate::key::PhoneSecrets)
        }
        #[cfg(not(any(target_os = "ios", target_os = "android")))]
        {
            None
        }
    }

    fn reader(&self) -> Arc<dyn noded_client::Signer> {
        self.reader.clone()
    }

    fn banners(&self) -> &dyn Banners {
        &PhoneBanners
    }

    /// gpui's phone platforms have no file dialogs: the launchers' own
    /// ([`PhoneFiles`]).
    fn files(&self) -> Option<&dyn ducktape_host::contract::Files> {
        Some(&PhoneFiles)
    }

    fn artifacts(&self) -> Option<&dyn ducktape_host::contract::Artifacts> {
        cfg!(target_os = "ios")
            .then_some(&PhoneArtifacts as &dyn ducktape_host::contract::Artifacts)
    }

    #[cfg(target_os = "ios")]
    fn videos(&self) -> Option<&dyn ducktape_host::contract::Videos> {
        Some(&Movies)
    }

    fn memory_limit(&self) -> Option<u64> {
        #[cfg(target_os = "ios")]
        {
            let (info, filled) = vm_info()?;
            let reaches =
                std::mem::offset_of!(mach2::task_info::task_vm_info, limit_bytes_remaining)
                    + size_of::<u64>();
            let remaining = info.limit_bytes_remaining;
            let limit = info.phys_footprint + remaining;
            (reaches <= filled && remaining > 0).then_some(limit)
        }
        #[cfg(target_os = "android")]
        {
            mem_total_bytes(&std::fs::read_to_string("/proc/meminfo").ok()?)
        }
        #[cfg(not(any(target_os = "ios", target_os = "android")))]
        None
    }

    fn memory(&self, _regions: bool) -> Option<ducktape_host::memory::OsMemory> {
        use ducktape_host::memory::{Figure, OsMemory};
        let (footprint, peak) = footprint_bytes();
        let (figure, bytes) = match footprint {
            Some(bytes) => (Figure::Footprint, bytes),
            None => {
                let page = rt::process::page_size()? as u64;
                (Figure::Resident, rt::process::resident_pages()? * page)
            }
        };
        Some(OsMemory {
            figure,
            bytes,
            peak,
            heap: None,
            graphics: None,
            regions: None,
        })
    }

    /// gpui_ios answers the safe area and the keyboard itself; gm's host
    /// path answers neither, so Android's come from the Activity
    /// ([`android::insets`]).
    fn insets(&self, window: &Window) -> WindowInsets {
        #[cfg(target_os = "android")]
        {
            android::insets(window)
        }
        #[cfg(not(target_os = "android"))]
        {
            window.insets()
        }
    }

    fn soft_keyboard(&self, window: &Window, want: SoftKeyboard) {
        #[cfg(target_os = "android")]
        {
            let _ = window;
            android::soft_keyboard(want);
        }
        #[cfg(not(target_os = "android"))]
        match want {
            SoftKeyboard::Show(keyboard) => {
                #[cfg(target_os = "ios")]
                ios::keyboard(keyboard);
                let _ = keyboard;
                window.request_virtual_keyboard()
            }
            SoftKeyboard::Hide => window.dismiss_virtual_keyboard(),
        }
    }

    fn text_frame(&self, _window: &Window, frame: TextFrame) {
        #[cfg(target_os = "ios")]
        ios::text_frame(frame);
        #[cfg(not(target_os = "ios"))]
        let _ = frame;
    }

    fn edit_menu(&self, window: &Window, menu: EditMenu) {
        #[cfg(target_os = "android")]
        android::edit_menu(window, menu);
        #[cfg(not(target_os = "android"))]
        let _ = window;
        #[cfg(not(target_os = "android"))]
        let _ = menu;
    }

    fn open_web_page(&self, url: &str) -> bool {
        #[cfg(target_os = "android")]
        return android::jni::open_web_page(url);
        #[cfg(target_os = "ios")]
        return open_in_the_default_browser(url);
        #[cfg(not(any(target_os = "ios", target_os = "android")))]
        {
            let _ = url;
            false
        }
    }

    fn facts(&self) -> OsFacts {
        Self::facts_of()
    }

    fn limits(&self) -> Limits {
        Limits {
            loaders: 1,
            preload: Preload::Seat,
            snapshot_every: cfg!(target_os = "ios").then_some(std::time::Duration::from_secs(1)),
            snapshot_to_disk: true,
        }
    }

    /// No view ships in the app yet (the phone's `views.lock`, SPEC §4.7):
    /// every one is the network's.
    fn bundled_view(&self, _: &abi::BlobId) -> Option<Vec<u8>> {
        None
    }

    fn mint_invite(&self, _: MintInvite) -> Option<Answered> {
        None
    }
}

/// What runs the views (`contract::ViewRunner`): JavaScriptCore's page on
/// iOS, where no process of ours may JIT (`ducktape_host_jsc`); wasmtime
/// elsewhere, its traps without signals on Android (which make every arm64
/// guest trap a clean error on libc 0.2.189: SPEC C3, S0-android §A).
/// Either keeps its code under the cache ([`code_cache`]). A runner iOS
/// cannot make (not on the main thread, which the launch is) stops the
/// phone with the reason logged.
#[cfg(not(target_arch = "wasm32"))]
pub fn runner(dirs: &Dirs) -> Arc<dyn ViewRunner> {
    let config = RunnerConfig {
        signals_based_traps: !cfg!(target_os = "android"),
        cache_dir: code_cache(&dirs.cache),
        compile_apart: None,
    };
    #[cfg(target_os = "ios")]
    {
        match ducktape_host_jsc::JscRunner::new(config) {
            Ok(runner) => Arc::new(runner),
            Err(failure) => {
                tracing::error!(target: "ducktape::phone", %failure, "no view runner");
                std::process::abort();
            }
        }
    }
    #[cfg(not(target_os = "ios"))]
    {
        Arc::new(ducktape_host::runner::WasmtimeRunner::with_view_threads(
            config,
        ))
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn code_cache(cache: &Path) -> Option<PathBuf> {
    let dir = cache.join("view-code");
    match cfg!(target_os = "ios") {
        true => option_env!("DUCKTAPE_APP_BUILD")
            .map(|build| retain_only_current_build_cache(&dir, build)),
        false => Some(dir),
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn retain_only_current_build_cache(dir: &Path, build: &str) -> PathBuf {
    for old in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        if old.file_name() != build {
            let _gone = std::fs::remove_dir_all(old.path());
        }
    }
    dir.join(build)
}

#[cfg(any(target_os = "android", test))]
mod edit_items {
    use ducktape_host::contract::EditAction;
    use gpui_kit::{Bounds, Pixels};

    const ORDER: [EditAction; 4] = [
        EditAction::Cut,
        EditAction::Copy,
        EditAction::Paste,
        EditAction::SelectAll,
    ];

    pub(crate) fn codes(offers: &[EditAction]) -> Vec<i32> {
        offers
            .iter()
            .filter_map(|offer| ORDER.iter().position(|item| item == offer))
            .filter_map(|at| i32::try_from(at).ok())
            .collect()
    }

    pub(crate) fn picked(code: i32) -> Option<EditAction> {
        usize::try_from(code)
            .ok()
            .and_then(|at| ORDER.get(at))
            .copied()
    }

    pub(crate) fn pixels(at: Bounds<Pixels>, scale: f32) -> [i32; 4] {
        let edge = |points: Pixels, round: fn(f64) -> f64| {
            round(f64::from(points) * f64::from(scale)) as i32
        };
        [
            edge(at.left(), f64::floor),
            edge(at.top(), f64::floor),
            edge(at.right(), f64::ceil),
            edge(at.bottom(), f64::ceil),
        ]
    }
}

#[cfg(not(any(target_os = "ios", target_os = "android", target_arch = "wasm32")))]
const NO_STORE: &str = "This build runs on no phone, so it has no key store.";

#[cfg(not(target_arch = "wasm32"))]
#[cfg_attr(
    not(any(target_os = "ios", target_os = "android")),
    expect(dead_code, reason = "only a phone's launcher enters")
)]
pub(crate) fn start(documents: PathBuf, caches: PathBuf, cx: &mut App) {
    name_client();
    #[cfg(target_os = "ios")]
    ios::pages::install();
    #[cfg(target_os = "android")]
    android::pages::install();
    match PhoneOs::open(documents, caches) {
        Ok(os) => crate::shell::launch(Arc::new(os), cx),
        Err(error) => {
            tracing::error!(target: "ducktape::phone", %error, "the phone could not start");
            std::process::abort();
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn name_client() {
    noded_client::wire::name_client(client());
}

#[cfg(not(target_arch = "wasm32"))]
fn client() -> String {
    let build = option_env!("DUCKTAPE_APP_BUILD").unwrap_or("unknown");
    let version = env!("CARGO_PKG_VERSION");
    format!(
        "ducktape-app/{version}+{build} ({}; phone)",
        std::env::consts::OS
    )
}

/// Follows the app's place on screen into the host: iOS's own phases and
/// memory warnings; Android's window activation, which gm drives from the
/// Activity's resume and pause (its memory warning comes from the Activity,
/// [`android`]).
pub fn follow<T: 'static>(window: &mut Window, cx: &mut Context<T>) -> Vec<Subscription> {
    let _ = &window;
    #[cfg(target_os = "ios")]
    {
        vec![
            cx.on_app_lifecycle(|phase, _| lifecycle(phase)),
            cx.on_memory_warning(|_| send(Signal::MemoryWarning)),
        ]
    }
    #[cfg(target_os = "android")]
    {
        vec![cx.observe_window_activation(window, |_, window, _| {
            lifecycle(if window.is_window_active() {
                AppLifecyclePhase::Foreground
            } else {
                AppLifecyclePhase::Background
            })
        })]
    }
    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    {
        let _ = cx;
        Vec::new()
    }
}

/// Keeps the system bars readable over the app's appearance (`dark`: the
/// one the Account tab chose, or the system's): light content on dark (Expo
/// `app/_layout.tsx` `<StatusBar style={dark ? 'light' : 'dark'} />`). iOS:
/// the status bar's style; Android: the status and navigation bars' icons
/// (`MainActivity.systemBars`; the theme's `values-night` flip follows the
/// system only).
pub fn system_bars(dark: bool) {
    #[cfg(target_os = "ios")]
    ducktape_gpui_ios::ios::set_status_bar_style(match dark {
        true => ducktape_gpui_ios::StatusBarContentStyle::Light,
        false => ducktape_gpui_ios::StatusBarContentStyle::Dark,
    });
    #[cfg(target_os = "android")]
    android::jni::system_bars(dark);
    let _ = dark;
}

pub(crate) fn keep_clear(rects: &[gpui_kit::Bounds<gpui_kit::Pixels>]) {
    #[cfg(target_os = "ios")]
    ios::pages::keep_clear(rects);
    let _ = rects;
}

/// Puts the appearance the Account tab chose on the app's iOS windows
/// (`overrideUserInterfaceStyle`), so what UIKit draws for the app takes it
/// too: the keyboard, its own alerts and sheets, and the trait collection
/// gpui_ios reads `window.appearance()` from. System leaves them to the
/// system (`Unspecified`). Called before the theme reads the window, which
/// under System it must read without an override; a trait change UIKit
/// lands later is heard as the window's appearance changing. Android draws
/// its keyboard by the keyboard's own theme: nothing there.
pub fn interface_style(appearance: Appearance) {
    #[cfg(target_os = "ios")]
    {
        use objc2_ui_kit::{UIApplication, UIUserInterfaceStyle, UIWindowScene};
        let Some(main) = objc2::MainThreadMarker::new() else {
            return;
        };
        let style = match appearance {
            Appearance::System => UIUserInterfaceStyle::Unspecified,
            Appearance::Light => UIUserInterfaceStyle::Light,
            Appearance::Dark => UIUserInterfaceStyle::Dark,
        };
        for scene in UIApplication::sharedApplication(main).connectedScenes() {
            if let Ok(scene) = scene.downcast::<UIWindowScene>() {
                for window in scene.windows() {
                    window.setOverrideUserInterfaceStyle(style);
                }
            }
        }
    }
    let _ = appearance;
}

#[cfg(target_os = "ios")]
#[allow(
    unsafe_code,
    reason = "UIKit's openURL:options:completionHandler:, handed options of its own key type"
)]
fn open_in_the_default_browser(url: &str) -> bool {
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2_foundation::{NSDictionary, NSString, NSURL};
    use objc2_ui_kit::UIApplication;
    let Some(main) = objc2::MainThreadMarker::new() else {
        return false;
    };
    let Some(page) = NSURL::URLWithString(&NSString::from_str(url)) else {
        return false;
    };
    let options: Retained<NSDictionary<NSString, AnyObject>> = NSDictionary::new();
    // SAFETY: the options are an empty dictionary keyed by NSString, UIKit's own key type.
    unsafe {
        UIApplication::sharedApplication(main)
            .openURL_options_completionHandler(&page, &options, None);
    }
    true
}

/// The app's memory footprint now and at its peak, in bytes, on iOS:
/// Mach's `TASK_VM_INFO` `phys_footprint` and `ledger_phys_footprint_peak`,
/// the figure iOS's memory limit counts and Xcode's memory gauge shows
/// (dirty and compressed pages, not shared clean ones). Each is `None`
/// where the kernel's answer does not reach it, and both are elsewhere
/// (Android's resident figure is the host's, `/proc/self/statm`).
pub fn footprint_bytes() -> (Option<u64>, Option<u64>) {
    #[cfg(target_os = "ios")]
    {
        use mach2::task_info::task_vm_info;
        let Some((info, filled)) = vm_info() else {
            return (None, None);
        };
        let now = std::mem::offset_of!(task_vm_info, phys_footprint) + size_of::<u64>();
        let peak =
            std::mem::offset_of!(task_vm_info, ledger_phys_footprint_peak) + size_of::<i64>();
        (
            (now <= filled).then_some(info.phys_footprint),
            (peak <= filled)
                .then(|| u64::try_from(info.ledger_phys_footprint_peak).ok())
                .flatten(),
        )
    }
    #[cfg(not(target_os = "ios"))]
    (None, None)
}

/// This task's `TASK_VM_INFO` from one `task_info` call, and how many of
/// its bytes the kernel filled; `None` where the call fails.
#[cfg(target_os = "ios")]
#[allow(unsafe_code, reason = "Mach's task_info on this task")]
fn vm_info() -> Option<(mach2::task_info::task_vm_info, usize)> {
    use mach2::task_info::{TASK_VM_INFO, task_vm_info};
    use mach2::vm_types::natural_t;
    let mut info = task_vm_info::default();
    let mut count = (size_of::<task_vm_info>() / size_of::<natural_t>()) as u32;
    // SAFETY: this task's own port, and an out struct of `count`
    // naturals, which the kernel fills no further than
    let answered = unsafe {
        mach2::task::task_info(
            mach2::traps::mach_task_self(),
            TASK_VM_INFO,
            (&raw mut info).cast(),
            &mut count,
        )
    };
    (answered == mach2::kern_return::KERN_SUCCESS)
        .then_some((info, count as usize * size_of::<natural_t>()))
}

/// The device's physical memory in bytes, from `/proc/meminfo`'s `MemTotal`.
#[cfg(any(target_os = "android", test))]
fn mem_total_bytes(meminfo: &str) -> Option<u64> {
    let total = meminfo
        .lines()
        .find_map(|line| line.strip_prefix("MemTotal:"))?;
    let kib: u64 = total.trim().strip_suffix("kB")?.trim().parse().ok()?;
    Some(kib << 10)
}

/// The system, as a sentence names it ("Light and dark come from iOS's
/// setting."): Expo `platform.system`.
pub const SYSTEM: &str = if cfg!(target_os = "android") {
    "Android"
} else {
    "iOS"
};

/// The key store, named where it does not say how it keeps the key: Expo
/// `platform.keyStore`.
pub const KEY_STORE: &str = if cfg!(target_os = "android") {
    "Android Keystore"
} else {
    "iOS Keychain"
};

/// This phone, as the Account tab names it (Expo `platform.phone`): the model
/// and the system's version on Android; on iOS, where the Expo build read
/// no model name, "iPhone" and the system's version (UIKit's
/// `systemVersion`: major.minor, and the patch when there is one).
pub fn phone() -> String {
    #[cfg(target_os = "android")]
    {
        android::phone()
    }
    #[cfg(not(target_os = "android"))]
    {
        #[cfg(target_os = "ios")]
        let version = {
            let version = objc2_foundation::NSProcessInfo::processInfo().operatingSystemVersion();
            match version.patchVersion {
                0 => format!("{}.{}", version.majorVersion, version.minorVersion),
                patch => format!("{}.{}.{patch}", version.majorVersion, version.minorVersion),
            }
        };
        #[cfg(not(target_os = "ios"))]
        let version = "";
        format!("iPhone · iOS {version}")
    }
}

/// Brings up a refused camera's or microphone's settings page
/// (`render::av::settings_page`): a link the system opens on iOS; on
/// Android the Activity starts it, gm's platform opening no link (its
/// `open_url` only logs).
pub fn open_settings(page: &str, cx: &App) {
    #[cfg(target_os = "android")]
    {
        let _ = cx;
        android::jni::open_settings(page);
    }
    #[cfg(not(target_os = "android"))]
    ducktape_host::contract::open_web_page(page, cx);
}

/// What BACK does when the stack has nothing left to pop: Android puts the
/// app behind the others; iOS has no such gesture.
pub fn back_at_root() {
    #[cfg(target_os = "android")]
    android::jni::move_task_to_back();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_device_memory_is_meminfos_total() {
        let meminfo = "MemTotal:        3884512 kB\nMemFree:          120000 kB\n";
        assert_eq!(mem_total_bytes(meminfo), Some(3884512 << 10));
        assert_eq!(mem_total_bytes("MemFree:          120000 kB\n"), None);
    }

    #[test]
    fn a_frame_the_phone_signs_names_the_phone_as_its_client() {
        struct Key;
        impl noded_client::Signer for Key {
            fn scheme(&self) -> abi::Scheme {
                abi::Scheme::Ed25519
            }
            fn public_key(&self) -> Vec<u8> {
                vec![1; 32]
            }
            fn sign<'a>(
                &'a self,
                _: &'a [u8],
                _: &'a [u8],
            ) -> rt::Fut<'a, Result<Vec<u8>, noded_client::SignError>> {
                Box::pin(std::future::ready(Ok(vec![0; 64])))
            }
        }
        name_client();
        let anchor = noded_client::wire::Tip {
            height: 1,
            id: [0; 32],
        };
        let frame = futures::executor::block_on(noded_client::wire::Frame::sign(
            &Key,
            b"testkit",
            anchor,
            None,
            "chat",
            vec![],
        ))
        .map_err(|refused| refused.0);
        let client = frame
            .ok()
            .and_then(|frame| frame.body.client)
            .unwrap_or_default();
        let version = env!("CARGO_PKG_VERSION");
        assert!(
            client.starts_with(&format!("ducktape-app/{version}+")),
            "{client:?}"
        );
        assert!(client.ends_with("; phone)"), "{client:?}");
    }

    #[test]
    fn the_activitys_edit_menu_gets_its_items_in_pixels_and_hands_back_each_pick() {
        use ducktape_host::contract::EditAction;
        let offers = [EditAction::Copy, EditAction::Paste, EditAction::SelectAll];
        let codes = edit_items::codes(&offers);
        assert_eq!(codes, [1, 2, 3], "not MainActivity's EDIT_ITEMS order");
        let picks: Vec<_> = codes
            .iter()
            .filter_map(|code| edit_items::picked(*code))
            .collect();
        assert_eq!(picks, offers);
        assert_eq!(edit_items::codes(&[EditAction::Cut]), [0]);
        assert_eq!(edit_items::picked(4), None);
        assert_eq!(edit_items::picked(-1), None);
        let at = gpui_kit::Bounds::new(
            gpui_kit::point(gpui_kit::px(10.5), gpui_kit::px(20.)),
            gpui_kit::size(gpui_kit::px(30.), gpui_kit::px(8.25)),
        );
        assert_eq!(edit_items::pixels(at, 2.), [21, 40, 81, 57]);
    }

    #[test]
    fn push_tokens_are_kept_by_kind() {
        push_token("test-voip", "aa".into());
        push_token("test-voip", "bb".into());
        push_token("test-fcm", "f".into());
        assert_eq!(
            push_tokens().get("test-voip").map(String::as_str),
            Some("bb")
        );
        push_token("test-voip", String::new());
        let taken_back = push_tokens().get("test-voip").cloned();
        assert_eq!(taken_back.as_deref(), Some(""));
        assert!(push_tokens().contains_key("test-fcm"));
        assert!(push_tokens_moved().try_recv().is_ok());
        assert!(push_tokens_moved().try_recv().is_err());
        push_token("test-fcm", "f".into());
        assert!(
            push_tokens_moved().try_recv().is_err(),
            "an unmoved token woke it"
        );
    }

    #[test]
    fn only_the_carriers_notice_payload_is_a_notice() {
        let fcm = r#"{"kind":"notice","chain":"c#1","program":"chat","tag":"chat/#general",
            "title":"ada","body":"hey","link":"duck://c/chat/general/7","until":"0","quiet":"1"}"#;
        let shown = OsNotice::of(fcm, 5, false, true).expect("a notice");
        assert_eq!(
            (
                shown.notice.chain.as_str(),
                shown.notice.program.as_str(),
                shown.notice.tag.as_str()
            ),
            ("c#1", "chat", "chat/#general")
        );
        assert_eq!(shown.notice.link, "duck://c/chat/general/7");
        assert!((shown.at, shown.front, shown.opened) == (5, false, true));
        let call = r#"{"kind":"call","chain":"c#1","program":"huddle","tag":"huddle/call/1"}"#;
        assert_eq!(OsNotice::of(call, 5, false, false), None);
        assert_eq!(
            OsNotice::of(
                r#"{"kind":"withdraw","tag":"chat/#general"}"#,
                5,
                false,
                false
            ),
            None
        );
        assert_eq!(
            OsNotice::of(r#"{"aps":{"alert":"hi"}}"#, 5, false, false),
            None
        );
    }

    fn direct_message_push_payload(chain: &str, title: &str) -> String {
        serde_json::json!({
            "kind": "notice", "chain": chain, "program": "chat", "tag": format!("chat/@{title}"),
            "title": title, "body": "said", "link": "", "until": 0,
        })
        .to_string()
    }

    #[test]
    fn a_push_in_front_shows_unless_this_phone_banners_it() {
        let shows = |chain: &str, in_hand: &str, front: bool, in_front: bool| {
            let notice = OsNotice::of(&direct_message_push_payload(chain, "ada"), 5, front, false)
                .expect("a notice");
            notice.shows_in_front(in_hand, in_front)
        };
        assert!(
            !shows("garage#1", "garage#1", true, true),
            "shown over its own notifier's banner"
        );
        assert!(
            shows("other#2", "garage#1", true, true),
            "another chain's was hidden"
        );
        assert!(
            shows("garage#1", "", true, true),
            "hidden with no chain connected"
        );
        assert!(
            shows("garage#1", "garage#1", true, false),
            "hidden with the app behind, where this phone banners nothing"
        );
        assert!(
            !shows("other#2", "garage#1", false, true),
            "a delivered one shown again"
        );
    }

    #[test]
    fn this_phones_banner_is_the_pushs_payload_at_its_rows_time() {
        let notice = Notice {
            title: "ada".into(),
            body: "said".into(),
            tag: "chat/#room".into(),
            program: "chat".into(),
            link: "duck://garage/chat/room/7".into(),
            ..Notice::default()
        };
        let payload = banner_payload(&notice, Some(100), "garage#1", true).expect("a banner");
        let opened = OsNotice::of(&payload.to_string(), 101, false, true).expect("a notice");
        assert_eq!((opened.notice.chain.as_str(), opened.at), ("garage#1", 100));
        let carried = Notice {
            chain: "garage#1".into(),
            ..notice.clone()
        };
        assert_eq!(opened.notice, carried);
        assert_eq!(payload["id"], notice.os_id(), "not the push's id");
        let strings = payload.as_object().unwrap().iter();
        let strings: serde_json::Map<_, _> = strings
            .map(|(key, value)| (key.clone(), value.to_string().trim_matches('"').into()))
            .collect();
        let shade = OsNotice::of(
            &serde_json::Value::Object(strings).to_string(),
            101,
            false,
            false,
        );
        assert_eq!(
            shade.map(|it| it.at),
            Some(100),
            "the shade's copy at the OS's time"
        );
        assert_eq!(
            OsNotice::of(
                &direct_message_push_payload("garage#1", "ada"),
                101,
                false,
                false
            )
            .map(|it| it.at),
            Some(101)
        );

        let rowless = banner_payload(&notice, None, "garage#1", true).expect("a banner");
        assert_eq!(
            OsNotice::of(&rowless.to_string(), 101, false, true),
            None,
            "a banner with no row opened a row"
        );
        let call = Notice {
            kind: NoticeKind::Call,
            ..notice.clone()
        };
        assert_eq!(
            banner_payload(&call, Some(100), "garage#1", true),
            None,
            "a call bannered"
        );
        assert_eq!(
            banner_payload(&notice, Some(100), "garage#1", false),
            None,
            "bannered behind"
        );
        assert_eq!(
            banner_payload(&notice, Some(100), "", true),
            None,
            "bannered with no chain"
        );
    }

    #[test]
    fn in_front_each_notice_is_one_os_banner() {
        use ducktape_host::runtime::notify::{CenterHandle, Permission, Settings};
        assert!(PhoneOs::facts_of().os_asks_notices);
        let settings = Settings {
            banners: true,
            in_front: false,
            views: Default::default(),
            unasked: Some(Permission::Allow),
        };
        let handle = CenterHandle::of("garage#1");
        let mut center = handle.lock();
        let post = |title: &str| view_wire::methods::Notification {
            title: title.into(),
            body: "said".into(),
            tag: format!("@{title}"),
            ..Default::default()
        };
        let mut banners = Vec::new();

        let push = OsNotice::of(
            &direct_message_push_payload("garage#1", "ada"),
            100,
            true,
            false,
        )
        .unwrap();
        if push.shows_in_front("garage#1", true) {
            banners.push("ada, pushed");
        }
        let (_, raised) = center.post("garage#1", &settings, "chat", "Chat", post("ada"), 100);
        let row = center
            .entries("garage#1")
            .next()
            .map(|row| (row.id, row.at));
        let ours = raised
            .and_then(|notice| banner_payload(&notice, row.map(|row| row.1), "garage#1", true));
        if ours.is_some() {
            banners.push("ada, this phone's");
        }
        if OsNotice::of(
            &direct_message_push_payload("other#2", "bob"),
            110,
            true,
            false,
        )
        .unwrap()
        .shows_in_front("garage#1", true)
        {
            banners.push("bob, pushed");
        }
        let shown = OsNotice::of(
            &direct_message_push_payload("garage#1", "cy"),
            150,
            false,
            false,
        )
        .unwrap();
        center.carried(&settings, &shown.notice, shown.at, false);
        let (_, raised) = center.post("garage#1", &settings, "chat", "Chat", post("cy"), 160);
        if raised.is_some() {
            banners.push("cy, this phone's");
        }
        assert_eq!(banners, ["ada, this phone's", "bob, pushed"]);

        let tapped = OsNotice::of(&ours.unwrap().to_string(), 101, false, true).unwrap();
        center.carried(&settings, &tapped.notice, tapped.at, tapped.opened);
        let ada = center
            .entries("garage#1")
            .find(|entry| Some(entry.id) == row.map(|row| row.0));
        assert!(ada.is_some_and(|ada| ada.read), "tapped, and still unread");
        assert_eq!(
            center
                .entries("garage#1")
                .filter(|entry| entry.title == "ada")
                .count(),
            1
        );
    }

    #[test]
    fn each_app_build_keeps_its_code_apart() {
        let cache = tempfile::tempdir().unwrap();
        let dir = cache.path().join("view-code");
        let old = retain_only_current_build_cache(&dir, "a1");
        std::fs::create_dir_all(&old).unwrap();
        std::fs::write(old.join("code.metered.wasm"), b"old pass").unwrap();
        assert_eq!(
            retain_only_current_build_cache(&dir, "a1"),
            old,
            "the same build reads its own"
        );
        let new = retain_only_current_build_cache(&dir, "b2");
        assert_eq!(new, dir.join("b2"));
        assert!(!old.exists(), "another build's code stays");
    }

    #[test]
    fn the_container_holds_the_expo_keyrings_and_the_hosts_own_files() {
        let container = tempfile::tempdir().unwrap();
        let (documents, caches) = (
            container.path().join("Documents"),
            container.path().join("Caches"),
        );
        let os = PhoneOs::open(documents.clone(), caches.clone()).unwrap();
        let dirs = os.dirs();
        assert_eq!(dirs.remotes, documents.join("remotes"));
        assert!(dirs.config.starts_with(documents.join("ducktape")));
        assert!(dirs.data.starts_with(documents.join("ducktape")));
        assert_eq!(dirs.runtime, caches.join("ducktape"));
        use std::os::unix::fs::PermissionsExt as _;
        let mode = std::fs::metadata(&dirs.runtime)
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o700);
    }
}
