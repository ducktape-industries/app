//! What a phone gives the host core (`contract::OsServices`), and the one
//! place the phone shell names an OS. The arm of an OS is also where its
//! launcher enters: the C ABI `main` the iOS launcher calls ([`ios`]).
//!
//! Directories are the app container's, handed in by the launcher (as the
//! Expo core takes its `data_dir`); keys are the Expo build's ([`crate::key`]);
//! banners are the OS's own while the app is in front ([`PhoneBanners`]); no
//! node runs here, so no invite is minted.

#[cfg(any(target_os = "ios", test))]
mod keeps;
#[cfg(any(target_os = "ios", test))]
mod launcher;
#[cfg(any(target_os = "ios", test))]
mod sheets;
/// iOS: the launcher's C entry ([`ios::ffi`]); gpui_platform_ios answers the rest.
#[cfg(target_os = "ios")]
pub mod ios {
    pub(crate) mod app_icon;
    pub(crate) mod artifact;
    pub(crate) mod cards;
    pub mod ffi;
    pub(crate) mod haptics;
    pub(crate) mod pages;
    pub(super) mod person_keys;

    /// Tells gpui_platform_ios the keyboard a field asks for, which its text view
    /// answers UIKit's `keyboardType` and `isSecureTextEntry` with, and what its
    /// edit menu may paste.
    pub fn keyboard(keyboard: ducktape_host::contract::Keyboard) {
        use gpui_platform_ios::KeyboardKind as Kind;
        use view_wire::VirtualKeyboard as Asked;
        gpui_platform_ios::ios::set_keyboard(gpui_platform_ios::Keyboard {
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
            takes_pictures: keyboard.takes_pictures,
        });
    }

    /// Tells gpui_platform_ios where the focused field sits, which its text view takes
    /// touches over, and where its text is drawn, which UIKit lays its handles
    /// and loupe over.
    pub fn text_frame(frame: ducktape_host::contract::TextFrame) {
        gpui_platform_ios::ios::set_text_frame(gpui_platform_ios::TextFrame {
            field: frame.field,
            text: frame.text,
        });
    }

    pub(crate) fn hand_edits() {
        use ducktape_host::contract::{EditAction, Signal};
        use gpui_platform_ios::EditItem;
        fn edited(item: EditItem) {
            super::send(Signal::Edit(match item {
                EditItem::Cut => EditAction::Cut,
                EditItem::Copy => EditAction::Copy,
                EditItem::Paste => EditAction::Paste,
            }));
        }
        gpui_platform_ios::ios::on_edit(edited);
    }

    /// The two-finger scrub a VoiceOver user goes back with, where nothing took it as Escape.
    pub(crate) fn hand_escapes() {
        fn escaped() {
            super::send(ducktape_host::contract::Signal::Back);
        }
        gpui_platform_ios::ios::on_escape(escaped);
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
#[cfg(target_os = "ios")]
use ducktape_host::contract::Raise;
#[cfg(not(target_arch = "wasm32"))]
use ducktape_host::contract::{
    Banners, KeyKind, KeyRefusal, KeyStorage, Limits, MintInvite, Minted, NetworkKeys, OsFacts,
    OsServices, Preload, RunnerConfig, Secrets, SoftKeyboard, TextFrame, ViewRunner,
};
use ducktape_host::contract::{Dirs, Inbound, Signal};
use ducktape_host::locale::Phrase;
#[cfg(not(target_arch = "wasm32"))]
use ducktape_host::locale::{Spoken, Tongue};
#[cfg(not(target_arch = "wasm32"))]
use ducktape_host::motion;
#[cfg(not(target_arch = "wasm32"))]
use ducktape_host::runtime::notify::Click;
use ducktape_host::runtime::notify::Notice;
#[cfg(any(target_os = "ios", test))]
use ducktape_host::runtime::notify::NoticeKind;
#[cfg(not(target_arch = "wasm32"))]
use futures::FutureExt as _;
#[cfg(not(target_arch = "wasm32"))]
use gpui_kit::App;
use gpui_kit::{AppLifecyclePhase, Context, Subscription, Window};
use std::collections::HashSet;
use std::path::Path;
#[cfg(not(target_arch = "wasm32"))]
use std::path::PathBuf;
#[cfg(not(target_arch = "wasm32"))]
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock, PoisonError};

static INBOUND: OnceLock<Inbound> = OnceLock::new();

/// What tells the person a notice or a ring on this phone. Its push and this phone's own banner both could, and
/// come in either order: the first one here tells it, but for a push in front, which leaves it to the banner of the
/// notifier that runs then. This phone's own banner is silent only for a push that came, never for one it expects.
#[derive(Clone, Debug, PartialEq)]
enum Teller {
    /// The push: this phone's own banner of it is not raised.
    Push,
    /// This phone's own banner, by the id its OS keeps it under, and under this tag until it was taken down. The push
    /// is still to come.
    #[cfg_attr(
        target_arch = "wasm32",
        allow(dead_code, reason = "a page raises its own banners")
    )]
    Ours { tag: Option<String>, banner: String },
    /// The same banner. The push came in front and showed nothing, before it or after.
    Both(Option<String>),
    /// The same banner, not raised yet, for the push came first.
    Awaited(String),
}

impl Teller {
    fn tag(&self) -> Option<&str> {
        match self {
            Teller::Push => None,
            Teller::Ours { tag, .. } | Teller::Both(tag) => tag.as_deref(),
            Teller::Awaited(tag) => Some(tag),
        }
    }
}

type Tellers = std::collections::BTreeMap<String, Teller>;

/// By the push's id (`wake::Woken::id`), until the notice is over or read here. Held while one is told.
static TELLERS: Mutex<Tellers> = Mutex::new(Tellers::new());

fn tellers() -> std::sync::MutexGuard<'static, Tellers> {
    TELLERS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Whether the OS shows the push `id` that came in front. `ours` where this phone's notifier runs on its network, and
/// so banners it itself, under `tag`.
pub(crate) fn push_tells(id: &str, tag: &str, ours: bool) -> bool {
    let mut tellers = tellers();
    let teller = match tellers.remove(id) {
        Some(Teller::Ours { tag, .. }) => Teller::Both(tag),
        Some(told) => told,
        None if ours => Teller::Awaited(tag.to_owned()),
        None => Teller::Push,
    };
    let tells = teller == Teller::Push;
    tellers.insert(id.to_owned(), teller);
    tells
}

/// A push rings `id` on this phone: this phone's own banner of it goes.
#[cfg(any(target_os = "ios", test))]
pub(crate) fn rings(id: &str) {
    let before = tellers().insert(id.to_owned(), Teller::Push);
    let ours = before.as_ref().and_then(Teller::tag);
    if let (Some(tag), Some((chain, _))) = (ours, id.rsplit_once('/')) {
        withdraw_notices(chain, &[tag.to_owned()]);
    }
}

/// The notice or the ring `id` is over: the tag of this phone's own banner, where that told it.
#[cfg(any(target_os = "ios", test))]
pub(crate) fn over(id: &str) -> Option<String> {
    tellers().remove(id)?.tag().map(str::to_owned)
}

/// What tells `id` so far. A push that `came` here, to the push handler, does where nothing else did before: that shows
/// it whatever this app does.
#[cfg(not(target_arch = "wasm32"))]
fn told_so_far<'a>(tellers: &'a mut Tellers, id: &str, came: bool) -> Option<&'a Teller> {
    if came {
        tellers.entry(id.to_owned()).or_insert(Teller::Push);
    }
    tellers.get(id)
}

/// Whether this phone's own banner is to tell the notice of the push `id`, filed with the app in `front` or not, so
/// that what it shows is worth reading.
#[cfg(any(target_os = "ios", test))]
pub(crate) fn tells_itself(items: &dyn wake::Items, id: &str, front: bool) -> bool {
    let came = came(items, id);
    match told_so_far(&mut tellers(), id, came) {
        Some(Teller::Push) => false,
        Some(Teller::Awaited(_)) => true,
        Some(Teller::Ours { .. } | Teller::Both(_)) | None => front,
    }
}

/// Raises this phone's own banner of the notice the push `id` tells, by `show`, under `tag` and the OS's id `banner`,
/// unless that push tells it: it `came` here, or it rang.
#[cfg(not(target_arch = "wasm32"))]
fn bannered(
    id: &str,
    (tag, banner): (&str, String),
    came: bool,
    show: impl FnOnce() -> bool,
) -> bool {
    let mut tellers = tellers();
    let tag = Some(tag.to_owned());
    let teller = match told_so_far(&mut tellers, id, came) {
        Some(Teller::Push) => Teller::Push,
        Some(Teller::Awaited(_) | Teller::Both(_)) => Teller::Both(tag),
        None | Some(Teller::Ours { .. }) => Teller::Ours { tag, banner },
    };
    let ours = teller != Teller::Push;
    tellers.insert(id.to_owned(), teller);
    ours && show()
}

/// Keeps this phone's own banners whose push is still to come where the push handler looks (`wake::leaves`): with the
/// app no longer active the OS asks it about no push.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn leaves(items: &dyn wake::Items) {
    let tellers = tellers();
    let banners = tellers.iter().filter_map(|(id, teller)| match teller {
        Teller::Ours { banner, .. } => Some((id.clone(), banner.clone())),
        _ => None,
    });
    let kept = wake::leaves(items, &banners.collect()).now_or_never();
    if let Some(Err(error)) = kept {
        let error = error.english();
        tracing::warn!(target: "ducktape::phone", %error, "a push may ring again what this phone bannered");
    }
}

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

/// A launcher's word on two fingers: `phase` 0 as they start, 1 as they
/// move, 2 as they let go, 3 when the OS took them back.
#[cfg_attr(
    not(target_os = "ios"),
    allow(dead_code, reason = "only a phone's launcher calls it")
)]
pub(crate) fn pinch(x: f32, y: f32, delta: f32, phase: u8) {
    use gpui_kit::TouchPhase;
    let phase = match phase {
        0 => TouchPhase::Started,
        1 => TouchPhase::Moved,
        2 => TouchPhase::Ended,
        _ => TouchPhase::Cancelled,
    };
    send(Signal::Pinch { x, y, delta, phase });
}

static IN_HAND: Mutex<String> = Mutex::new(String::new());

static IN_FRONT: AtomicBool = AtomicBool::new(true);

/// In front with nothing over the app: the OS then asks it about each push that comes (`App.swift`'s `willPresent`).
static ACTIVE: AtomicBool = AtomicBool::new(true);
#[cfg(not(target_arch = "wasm32"))]
static SPOKEN: Spoken = Spoken::new();

/// The language the app speaks, for what the OS half and the launcher say.
#[cfg(not(target_arch = "wasm32"))]
fn tell(tongue: Tongue) {
    SPOKEN.tell(tongue);
    #[cfg(target_os = "ios")]
    ios::ffi::speaks(&launcher::words(tongue));
}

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
    not(target_os = "ios"),
    expect(dead_code, reason = "only a phone's lifecycle calls it")
)]
fn lifecycle(phase: AppLifecyclePhase) {
    let front = !matches!(
        phase,
        AppLifecyclePhase::Background | AppLifecyclePhase::Disconnected
    );
    IN_FRONT.store(front, Ordering::Relaxed);
    let active = ACTIVE.swap(phase == AppLifecyclePhase::Active, Ordering::SeqCst);
    #[cfg(target_os = "ios")]
    if active && phase != AppLifecyclePhase::Active {
        leaves(&*crate::device::items());
    }
    #[cfg(not(target_os = "ios"))]
    let _ = active;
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

static SAID: OnceLock<(
    async_channel::Sender<Phrase>,
    async_channel::Receiver<Phrase>,
)> = OnceLock::new();

fn said() -> &'static (
    async_channel::Sender<Phrase>,
    async_channel::Receiver<Phrase>,
) {
    SAID.get_or_init(async_channel::unbounded)
}

/// Hands the shell what failed, to say to the person ([`sentences`]). Any thread.
#[cfg(target_os = "ios")]
pub(crate) fn say(sentence: Phrase) {
    if let Err(error) = said().0.try_send(sentence) {
        tracing::error!(target: "ducktape::phone", %error, "a sentence for the person was lost");
    }
}

pub(crate) fn sentences() -> async_channel::Receiver<Phrase> {
    said().1.clone()
}

/// A program's notice the OS showed (`App.swift`'s `Ring`), as its
/// push said it (`wake::Woken`, every value a string). This phone's own
/// banner carries the same ([`banner_payload`]).
#[derive(Clone, Debug, PartialEq)]
pub struct OsNotice {
    /// The notice the OS showed.
    pub notice: Notice,
    /// Unix seconds the OS showed it at.
    pub at: i64,
    /// Handed over as it came while the app was in front, and the OS
    /// showed nothing: this phone's own notifier banners it
    /// ([`shows_in_front`]).
    pub front: bool,
    /// The person opened it from the OS.
    pub opened: bool,
}

impl OsNotice {
    /// `payload` (JSON) as the OS kept it, shown at `at`; `None` for one that
    /// is no program's notice (a ring, an end, a push whose words could not be
    /// read, a banner with no row). Which change it tells, a push says in its id
    /// and this phone's banner by itself.
    pub fn of(payload: &str, at: i64, front: bool, opened: bool) -> Option<Self> {
        let payload: serde_json::Value = serde_json::from_str(payload).ok()?;
        let text = |key: &str| payload[key].as_str().unwrap_or_default().to_owned();
        if text("kind") != "notice" || text("chain").is_empty() || text("program").is_empty() {
            return None;
        }
        let pushed = || text("id").rsplit_once('/')?.1.parse().ok();
        let change = payload["change"].as_u64().or_else(pushed);
        Some(Self {
            notice: Notice {
                chain: text("chain"),
                title: text("title"),
                body: text("body"),
                tag: text("tag"),
                program: text("program"),
                link: text("link"),
                change,
                ..Notice::default()
            },
            at,
            front,
            opened,
        })
    }
}

/// Whether the OS shows what the push `id` of `chain` said while the app is in front. Not an end, which has
/// nothing to show, and not what this phone's own notifier banners: a notice of the very network in hand, unless
/// the push already tells it.
fn shows_in_front<'a>(said: &impl Fn(&str) -> &'a str, in_hand: &str, in_front: bool) -> bool {
    let (id, chain) = (said("id"), said("chain"));
    let ours = in_front && !chain.is_empty() && chain == in_hand;
    let change = id.rsplit_once('/').map(|(_, change)| change.parse::<u64>());
    match (said("kind"), matches!(change, Some(Ok(_)))) {
        ("over", _) => false,
        (_, true) => push_tells(id, said("tag"), ours),
        (_, false) => !ours,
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

/// Hands the push `payload` (JSON, `wake::Woken`), shown at `at`, to the
/// shell ([`os_notices`]), whose list keeps a program's notice. Whether the
/// OS shows one that came while the app is in front ([`shows_in_front`]).
/// One the person `opened` opens what it leads to ([`Leads`]).
/// From the OS's own thread: it reads only what the shell published.
pub fn os_notice(payload: &str, at: i64, front: bool, opened: bool) -> bool {
    let said: serde_json::Value = serde_json::from_str(payload).unwrap_or_default();
    let text = |key: &str| said[key].as_str().unwrap_or_default();
    if opened {
        match Leads::of(&text) {
            Leads::To(url) => link(url.to_owned()),
            Leads::Unread { id, letter } => opens_unread(id, letter),
            Leads::Nowhere => {}
        }
    }
    let in_front = IN_FRONT.load(Ordering::Relaxed);
    let shows = front && shows_in_front(&text, &in_hand(), in_front);
    let Some(mut notice) = OsNotice::of(payload, at, front, opened) else {
        return shows;
    };
    notice.front &= !shows;
    if let Err(error) = os_notice_channel().0.try_send(notice) {
        tracing::error!(target: "ducktape::phone", %error, "an OS notice was lost");
    }
    shows
}

/// What a notice of the OS's list opens, pressed there.
#[derive(Debug, PartialEq)]
enum Leads<'a> {
    /// The `duck://` link it came with.
    To(&'a str),
    /// What its network says it leads to, its words not read here as it came:
    /// by its id (`wake::Kind::Unread`), and with none, since no handler ran
    /// for its push, by the letter that carried.
    Unread { id: &'a str, letter: &'a str },
    /// The app alone: an end, a banner with no row.
    Nowhere,
}

impl<'a> Leads<'a> {
    fn of(said: &impl Fn(&str) -> &'a str) -> Self {
        let (id, letter) = (said("id"), said("wake"));
        match (said("kind"), said("link")) {
            ("unread", _) => Self::Unread { id, letter },
            ("", "") if !letter.is_empty() => Self::Unread { id, letter },
            (_, "") => Self::Nowhere,
            (_, link) => Self::To(link),
        }
    }
}

/// Opens what the notice `id`, or the one `letter` tells, leads to once its
/// network said it, or says why nothing does.
fn opens_unread(id: &str, letter: &str) {
    #[cfg(target_os = "ios")]
    crate::ringing::opens(id.to_owned(), letter.to_owned());
    #[cfg(not(target_os = "ios"))]
    tracing::debug!(target: "ducktape::phone", id, letter, "a notice opened unread");
}

/// Takes the OS's notices of `chain` under any of `tags` (each
/// `<program>/<tag>`, its banner's and its push's alike; each notice is its
/// own notification there) out of its list: their rows were read or cleared
/// here, or their programs said they were seen. The OS is asked for its list
/// once, however many tags. Nothing where none stands there. Any thread.
pub fn withdraw_notices(chain: &str, tags: &[String]) {
    if tags.is_empty() {
        return;
    }
    let gone: HashSet<&str> = tags.iter().map(String::as_str).collect();
    tellers().retain(|id, teller| {
        let of_the_chain = id.rsplit_once('/').is_some_and(|(of, _)| of == chain);
        let goes = of_the_chain && teller.tag().is_some_and(|tag| gone.contains(tag));
        match teller {
            Teller::Ours { tag, .. } if goes => {
                *tag = None;
                true
            }
            _ => !goes,
        }
    });
    #[cfg(target_os = "ios")]
    let listed = serde_json::to_string(tags).unwrap_or_default();
    #[cfg(target_os = "ios")]
    ios::ffi::withdraw_notices(chain, &listed);
    #[cfg(test)]
    WITHDRAWN.with(|withdrawn| {
        withdrawn
            .borrow_mut()
            .push((chain.to_owned(), tags.to_vec()))
    });
}

/// Shows `message` in the OS's list in the place of what stood there for its push, without a sound; nothing
/// where that push no longer stands there. Any thread.
#[cfg(target_os = "ios")]
pub(crate) fn show(message: &wake::Message) {
    let message = serde_json::to_string(message).unwrap_or_default();
    ios::ffi::show(&message);
}

#[cfg(test)]
thread_local! {
    /// What each [`withdraw_notices`] took out of the OS's list, in a test.
    pub static WITHDRAWN: std::cell::RefCell<Vec<(String, Vec<String>)>> = const { std::cell::RefCell::new(Vec::new()) };
    /// The payload of each banner this phone raised itself, in a test.
    pub static BANNERED: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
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

#[cfg(not(target_arch = "wasm32"))]
static ALERTS: Mutex<push::Allowed> = Mutex::new(push::Allowed::Yes);

/// What the OS says of whether the person lets this app's notices show: 1 yes, 0 nobody asked yet, else no.
/// The launcher tells it at launch and each time the app comes back in front; the registrar is woken when it
/// moved.
#[cfg(target_os = "ios")]
pub(crate) fn alerts_are(said: i32) {
    let allowed = match said {
        0 => push::Allowed::Unasked,
        1 => push::Allowed::Yes,
        _ => push::Allowed::No,
    };
    let was = std::mem::replace(
        &mut *ALERTS.lock().unwrap_or_else(PoisonError::into_inner),
        allowed,
    );
    if was != allowed {
        push_moved().0.try_send(()).ok();
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn alerts() -> push::Allowed {
    *ALERTS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Asks the person to let notices show, or opens the app's page in the phone's settings where the OS asks
/// only once.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn allow_notices() {
    #[cfg(target_os = "ios")]
    ios::ffi::allow_notices();
}

/// Which of Apple's servers this build's APNs tokens belong to
/// (`production` or `sandbox`).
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
/// directory the OS keeps and backs up (iOS `Documents`), `caches` the one
/// it may purge (iOS `Library/Caches`).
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
    not(target_os = "ios"),
    expect(dead_code, reason = "only a phone's launcher enters")
)]
pub(crate) fn install_log(caches: Option<&Path>) {
    APP_LOG.get_or_init(|| {
        let launches = caches.map(|caches| Launches::in_dir(&caches.join("ducktape")));
        let begun = launches.as_ref().map(Launches::begin).transpose();
        let (file, unbegun) = match begun {
            Ok(file) => (file, None),
            Err(error) => (None, Some(error)),
        };
        app_log::install(file, true, None);
        if let Some(error) = unbegun {
            tracing::error!(target: "ducktape::phone", %error, "the app's log could not be begun");
        }
        launches
    });
}

pub(crate) fn app_log() -> Option<&'static Launches> {
    APP_LOG.get().and_then(Option::as_ref)
}

/// The log of what the app takes of this phone, beside the app's own.
pub(crate) fn spent_log() -> Option<Launches> {
    let folder = app_log()?.path().parent()?;
    Some(Launches::of(folder, "spent"))
}

/// The commit this build was made from, as a crash report calls it.
pub const COMMIT: Option<&str> = option_env!("DUCKTAPE_APP_COMMIT");

/// A crash of this run is kept beside the app's log.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn this_run() -> ducktape_host::crash::Run {
    use ducktape_host::crash::{Folder, Keeps, Run};
    let folder = app_log().and_then(|log| log.path().parent());
    Run {
        commit: COMMIT,
        keeps: folder.map(|folder| Box::new(Folder(folder.to_owned())) as Box<dyn Keeps>),
    }
}

/// The battery and whether the phone saves power, as the OS last told them.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Battery {
    pub percent: u8,
    pub charging: bool,
    pub saves_power: bool,
}

#[cfg(not(target_arch = "wasm32"))]
static BATTERY: OnceLock<(
    async_channel::Sender<Battery>,
    async_channel::Receiver<Battery>,
)> = OnceLock::new();

#[cfg(target_os = "ios")]
pub(crate) fn battery_moved(battery: Battery) {
    let (moves, _) = BATTERY.get_or_init(async_channel::unbounded);
    if let Err(error) = moves.try_send(battery) {
        tracing::error!(target: "ducktape::phone", %error, "a move of the battery was lost");
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn battery_moves() -> async_channel::Receiver<Battery> {
    BATTERY.get_or_init(async_channel::unbounded).1.clone()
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
            touch_first: true,
            os_edits_touched_text: cfg!(target_os = "ios"),
            tells_the_keyboard_ahead: cfg!(target_os = "ios"),
            device_label: "Phone",
            device_noun: crate::sentences::phone,
            local_network_page: cfg!(target_os = "ios")
                .then_some(crate::sentences::settings_privacy_security_local_network),
            floats: false,
            draws_the_title_bar: false,
            motion: motion::IOS,
            os_asks_notices: true,
            notices_show_in_front: false,
            feeds_wait_for_screen: true,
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
pub(crate) struct PhoneBanners;

#[cfg(not(target_arch = "wasm32"))]
struct PhoneFiles;

#[cfg(not(target_arch = "wasm32"))]
impl ducktape_host::contract::Files for PhoneFiles {
    fn pick(&self, multiple: bool, done: ducktape_host::contract::PickDone) {
        let done = ducktape_host::files::opening_copies(done);
        #[cfg(target_os = "ios")]
        ios::ffi::pick(multiple, done);
        #[cfg(not(target_os = "ios"))]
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
    #[cfg(not(target_os = "ios"))]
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

#[cfg(not(target_os = "ios"))]
pub(crate) fn keep_with_the_os(
    path: &Path,
    done: ducktape_host::contract::KeepDone,
) -> ducktape_host::contract::Unkeep {
    let _ = path;
    done(Err(NO_DIALOGS.into()));
    Box::new(|| {})
}

#[cfg(not(target_os = "ios"))]
const NO_DIALOGS: &str = "this build of the phone has no launcher to open a file dialog";

/// The system's sheet that a person sends a link from; none where the app reaches no such sheet, as in a browser's page.
pub(crate) fn share_sheet() -> Option<fn(&str)> {
    #[cfg(target_os = "ios")]
    {
        Some(ios::ffi::share)
    }
    #[cfg(all(test, not(target_os = "ios")))]
    {
        Some(|link| SHARED.with(|shared| shared.borrow_mut().push(link.to_owned())))
    }
    #[cfg(not(any(test, target_os = "ios")))]
    {
        None
    }
}

#[cfg(test)]
thread_local! {
    /// What a test handed to the system to send.
    pub(crate) static SHARED: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

#[cfg(not(target_arch = "wasm32"))]
impl Banners for PhoneBanners {
    #[cfg(target_os = "ios")]
    fn read_first(&self, notice: &Notice) -> Option<rt::Fut<'static, Raise>> {
        let id = read_by(notice)?;
        let front = IN_FRONT.load(Ordering::Relaxed);
        let read = rt::task::blocking_on(move || async move {
            let items = crate::device::items();
            match tells_itself(&*items, &id, front) {
                true => wake::told_here(&*items, &id, &ios::ffi::pictured()).await,
                false => None,
            }
        });
        Some(Box::pin(async move {
            let drawn = read.await.ok().flatten();
            let raise: Raise = Box::new(move |notice, click| {
                let has_a_row = matches!(click, Some(Click::Row { .. }));
                let items = crate::device::items();
                posted(Some(&*items), notice, has_a_row, front, drawn)
            });
            raise
        }))
    }

    fn post(&self, notice: &Notice, click: Option<Click>) -> bool {
        let has_a_row = matches!(click, Some(Click::Row { .. }));
        let front = IN_FRONT.load(Ordering::Relaxed);
        #[cfg(target_os = "ios")]
        return posted(
            Some(&*crate::device::items()),
            notice,
            has_a_row,
            front,
            None,
        );
        #[cfg(not(target_os = "ios"))]
        return posted(None, notice, has_a_row, front, None);
    }

    fn withdraw(&self, chain: &str, tags: &[String]) {
        withdraw_notices(chain, tags);
    }
}

/// The id of the push that tells `notice` too (`wake::Woken::id`).
#[cfg(not(target_arch = "wasm32"))]
fn push_of(notice: &Notice) -> Option<String> {
    let change = notice.change?;
    Some(format!("{}/{change}", notice.chain))
}

/// The id of the push whose reader says how `notice` looks. None for a call, which rings at once in its own words, and
/// for a notice that no push tells.
#[cfg(any(target_os = "ios", test))]
fn read_by(notice: &Notice) -> Option<String> {
    push_of(notice).filter(|_| notice.kind == NoticeKind::Notice)
}

/// Whether the push `id` came to the push handler, by what that kept in `items`, which answer at once.
#[cfg(not(target_arch = "wasm32"))]
fn came(items: &dyn wake::Items, id: &str) -> bool {
    let Some((chain, change)) = id.rsplit_once('/') else {
        return false;
    };
    let came = |change| wake::came(items, chain, change).now_or_never();
    change.parse().ok().and_then(came) == Some(true)
}

/// Raises `notice` as this phone's own banner where no push tells it, by what the push handler kept in `items`; none
/// where no handler runs. One filed with the app not in `front` it leaves to its push, but for one that a push in front
/// was silent for.
///
/// It looks as that push would, by what was read of it (`drawn`, `wake::told_here`), and has the words it was filed with
/// where that gave nothing. One its network says is over goes up no more.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn posted(
    items: Option<&dyn wake::Items>,
    notice: &Notice,
    has_a_row: bool,
    front: bool,
    drawn: Option<wake::Message>,
) -> bool {
    let told = push_of(notice);
    let awaited = |id: &String| matches!(tellers().get(id), Some(Teller::Awaited(_)));
    let front = front || told.as_ref().is_some_and(awaited);
    let Some(mut payload) = banner_payload(notice, has_a_row, front) else {
        return false;
    };
    let Some(id) = told else {
        return show_banner(&payload.to_string());
    };
    let is_over = |drawn: &wake::Message| drawn.said.kind == wake::Kind::Over;
    if drawn.as_ref().is_some_and(is_over) {
        return false;
    }
    if let Some(Ok(drawn)) = drawn.map(serde_json::to_value) {
        payload["drawn"] = drawn;
    }
    let came = items.is_some_and(|items| came(items, &id));
    let named = (notice.tag.as_str(), notice.os_id());
    let show = || show_banner(&payload.to_string());
    let raised = bannered(&id, named, came, show);
    if let Some(items) = items.filter(|_| raised && !ACTIVE.load(Ordering::SeqCst)) {
        leaves(items);
    }
    raised
}

/// What Swift makes this phone's own banner of (`Message(banner:)`): `drawn`, where [`posted`] adds it, is how the
/// notice is drawn, and all else what the banner carries for a press, a read and an end to find it by.
#[cfg(not(target_arch = "wasm32"))]
fn banner_payload(notice: &Notice, has_a_row: bool, front: bool) -> Option<serde_json::Value> {
    if !front {
        return None;
    }
    let mut payload = serde_json::json!({
        "kind": "banner",
        "chain": notice.chain,
        "program": notice.program,
        "tag": notice.tag,
        "title": notice.title,
        "network": notice.network,
        "body": notice.body,
        "id": notice.os_id(),
        "group": notice.group(),
    });
    if has_a_row {
        payload["kind"] = "notice".into();
        payload["link"] = notice.link.clone().into();
        payload["until"] = notice.until.into();
        if let Some(change) = notice.change {
            payload["change"] = change.into();
        }
        if notice.attention {
            payload["attention"] = true.into();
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
    #[cfg(not(target_os = "ios"))]
    {
        let _ = payload;
        #[cfg(test)]
        BANNERED.with(|bannered| bannered.borrow_mut().push(payload.to_owned()));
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

#[cfg(target_os = "ios")]
pub(crate) fn on_key_store<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, KeyRefusal> + Send + 'static,
) -> rt::Fut<'static, Result<T, KeyRefusal>> {
    Box::pin(async move {
        rt::task::blocking(work)
            .await
            .unwrap_or(Err(KeyRefusal::Broken(phrase!(key_stores_work_did_not))))
    })
}

#[cfg(target_os = "ios")]
fn kept_key(
    keyring: &str,
    kind: KeyKind,
) -> Result<Option<Arc<dyn noded_client::Signer>>, KeyRefusal> {
    match crate::key::held(keyring, kind).map_err(KeyRefusal::Denied)? {
        true => opened_key(keyring, kind).map(Some),
        false => Ok(None),
    }
}

#[cfg(target_os = "ios")]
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
        #[cfg(target_os = "ios")]
        {
            let keyring = keyring.to_owned();
            on_key_store(move || {
                Ok(NetworkKeys {
                    classical: kept_key(&keyring, KeyKind::Ed25519)?,
                    moved: kept_key(&keyring, KeyKind::MlDsa65)?,
                    password_locked: false,
                })
            })
        }
        #[cfg(not(target_os = "ios"))]
        {
            let _ = keyring;
            Box::pin(std::future::ready(Err(KeyRefusal::NoStore(NO_STORE))))
        }
    }

    fn make_device_key(
        &self,
        keyring: &str,
    ) -> rt::Fut<'static, Result<Arc<dyn noded_client::Signer>, KeyRefusal>> {
        #[cfg(target_os = "ios")]
        {
            let keyring = keyring.to_owned();
            on_key_store(move || opened_key(&keyring, KeyKind::MlDsa65))
        }
        #[cfg(not(target_os = "ios"))]
        {
            let _ = keyring;
            Box::pin(std::future::ready(Err(KeyRefusal::NoStore(NO_STORE))))
        }
    }

    fn key_storage(&self, keyring: &str, kind: KeyKind) -> Result<KeyStorage, KeyRefusal> {
        #[cfg(target_os = "ios")]
        {
            crate::key::storage(keyring, kind).map_err(KeyRefusal::Broken)
        }
        #[cfg(not(target_os = "ios"))]
        {
            let _ = (keyring, kind);
            Err(KeyRefusal::NoStore(NO_STORE))
        }
    }

    fn secrets(&self) -> Option<&dyn Secrets> {
        #[cfg(target_os = "ios")]
        {
            Some(&crate::key::PhoneSecrets)
        }
        #[cfg(not(target_os = "ios"))]
        {
            None
        }
    }

    #[cfg(target_os = "ios")]
    fn person_keys(&self) -> Option<&dyn ducktape_host::contract::PersonKeys> {
        Some(&ios::person_keys::PERSON_KEYS)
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

    #[cfg(target_os = "ios")]
    fn lending(&self) -> Option<&dyn ducktape_host::contract::Lending> {
        static LENT: std::sync::LazyLock<push::LentIn> =
            std::sync::LazyLock::new(|| push::LentIn(crate::device::items()));
        Some(&*LENT)
    }

    #[cfg(target_os = "ios")]
    fn share_text(&self) -> Option<fn(&str)> {
        Some(ios::ffi::share_text)
    }

    #[cfg(target_os = "ios")]
    fn cards(&self) -> Option<&dyn ducktape_host::contract::Cards> {
        Some(ios::cards::kept()?)
    }

    fn artifacts(&self) -> Option<&dyn ducktape_host::contract::Artifacts> {
        cfg!(target_os = "ios")
            .then_some(&PhoneArtifacts as &dyn ducktape_host::contract::Artifacts)
    }

    #[cfg(target_os = "ios")]
    fn videos(&self) -> Option<&dyn ducktape_host::contract::Videos> {
        Some(&Movies)
    }

    fn feels(&self, _haptic: view_wire::methods::Haptic) -> bool {
        cfg!(target_os = "ios")
    }

    fn haptic(&self, haptic: view_wire::methods::Haptic) {
        #[cfg(target_os = "ios")]
        ios::haptics::play(haptic);
        #[cfg(not(target_os = "ios"))]
        let _ = haptic;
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
        #[cfg(not(target_os = "ios"))]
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

    fn soft_keyboard(&self, window: &Window, want: SoftKeyboard) {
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

    fn open_web_page(&self, url: &str) -> bool {
        #[cfg(target_os = "ios")]
        return open_in_the_default_browser(url);
        #[cfg(not(target_os = "ios"))]
        {
            let _ = url;
            false
        }
    }

    fn speaks(&self, tongue: Tongue) {
        tell(tongue);
    }

    fn tongue(&self) -> Tongue {
        SPOKEN.now()
    }

    fn facts(&self) -> OsFacts {
        Self::facts_of()
    }

    fn limits(&self) -> Limits {
        Limits {
            loaders: 1,
            preload: Preload::Seat,
            revives: cfg!(target_os = "ios"),
            snapshot_to_disk: true,
        }
    }

    fn mint_invite(&self, _: MintInvite) -> Option<Minted> {
        None
    }
}

/// What runs the views (`contract::ViewRunner`): JavaScriptCore's page on
/// iOS, where no process of ours may JIT (`ducktape_host_jsc`); wasmtime
/// where the phone's shell is built for this computer. Either keeps its code in one folder under the cache. A runner iOS
/// cannot make (not on the main thread, which the launch is) stops the
/// phone with the reason logged.
#[cfg(not(target_arch = "wasm32"))]
pub fn runner(dirs: &Dirs) -> Arc<dyn ViewRunner> {
    let config = RunnerConfig {
        cache_dir: Some(dirs.cache.join("view-code")),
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

#[cfg(not(any(target_os = "ios", target_arch = "wasm32")))]
const NO_STORE: Phrase = crate::sentences::this_build_runs_on_no;

#[cfg(not(target_arch = "wasm32"))]
#[cfg_attr(
    not(target_os = "ios"),
    expect(dead_code, reason = "only a phone's launcher enters")
)]
pub(crate) fn opened(documents: PathBuf, caches: PathBuf) -> Arc<dyn OsServices> {
    name_client();
    match PhoneOs::open(documents, caches) {
        Ok(os) => {
            let os: Arc<dyn OsServices> = Arc::new(os);
            ducktape_host::contract::install(os.clone());
            os
        }
        Err(error) => {
            tracing::error!(target: "ducktape::phone", %error, "the phone could not start");
            std::process::abort();
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[cfg_attr(
    not(target_os = "ios"),
    expect(dead_code, reason = "only a phone's launcher enters")
)]
pub(crate) fn start(os: Arc<dyn OsServices>, cx: &mut App) {
    #[cfg(target_os = "ios")]
    ios::pages::install();
    crate::shell::launch(os, cx);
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
/// memory warnings.
pub fn follow<T: 'static>(window: &mut Window, cx: &mut Context<T>) -> Vec<Subscription> {
    let _ = &window;
    #[cfg(target_os = "ios")]
    {
        vec![
            cx.on_app_lifecycle(|phase, _| lifecycle(phase)),
            cx.on_memory_warning(|_| send(Signal::MemoryWarning)),
        ]
    }
    #[cfg(not(target_os = "ios"))]
    {
        let _ = cx;
        Vec::new()
    }
}

/// Keeps the system bars readable over the app's appearance (`dark`: the
/// one the Account tab chose, or the system's): light content on dark (Expo
/// `app/_layout.tsx` `<StatusBar style={dark ? 'light' : 'dark'} />`): iOS's
/// status bar's style.
pub fn system_bars(dark: bool) {
    #[cfg(target_os = "ios")]
    gpui_platform_ios::ios::set_status_bar_style(match dark {
        true => gpui_platform_ios::StatusBarContentStyle::Light,
        false => gpui_platform_ios::StatusBarContentStyle::Dark,
    });
    let _ = dark;
}

/// Puts the appearance the Account tab chose on the app's iOS windows
/// (`overrideUserInterfaceStyle`), so what UIKit draws for the app takes it
/// too: the keyboard, its own alerts and sheets, and the trait collection
/// gpui_platform_ios reads `window.appearance()` from. System leaves them to the
/// system (`Unspecified`). Called before the theme reads the window, which
/// under System it must read without an override; a trait change UIKit
/// lands later is heard as the window's appearance changing.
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
/// where the kernel's answer does not reach it, and both are elsewhere.
pub fn footprint_bytes() -> (Option<u64>, Option<u64>) {
    #[cfg(target_os = "ios")]
    {
        use mach2::task_info::task_vm_info;
        let Some((info, filled)) = vm_info() else {
            return (None, None);
        };
        let footprint = std::mem::offset_of!(task_vm_info, phys_footprint) + size_of::<u64>();
        let peak =
            std::mem::offset_of!(task_vm_info, ledger_phys_footprint_peak) + size_of::<i64>();
        (
            (footprint <= filled).then_some(info.phys_footprint),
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

/// This phone's own lock over the app, as its launcher says it stands (`phone/ios/Lock.swift`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Lock {
    pub stands: LockStands,
    pub asks_for: LockAsksFor,
    /// It covers the app now, so nobody sees what is drawn.
    pub is_closed: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(
    not(any(test, target_os = "ios")),
    expect(dead_code, reason = "only a phone's launcher says one")
)]
pub(crate) enum LockStands {
    /// The phone has no passcode, so nobody can be told from its owner.
    NoPasscode,
    On,
    Off,
}

/// What the OS asks the owner for first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(
    not(any(test, target_os = "ios")),
    expect(dead_code, reason = "only a phone's launcher says one")
)]
pub(crate) enum LockAsksFor {
    Passcode,
    Finger,
    Face,
}

struct LockSeat {
    lock: std::cell::Cell<Option<Lock>>,
    moves: (async_channel::Sender<()>, async_channel::Receiver<()>),
}

thread_local! {
    /// On the main thread, where the launcher says it and the shell draws it.
    static LOCK: LockSeat = LockSeat {
        lock: std::cell::Cell::new(None),
        moves: async_channel::bounded(1),
    };
}

/// None where the phone has none.
pub(crate) fn lock() -> Option<Lock> {
    LOCK.with(|seat| seat.lock.get())
}

/// Wakes once the lock moved.
pub(crate) fn lock_moves() -> async_channel::Receiver<()> {
    LOCK.with(|seat| seat.moves.1.clone())
}

#[cfg(any(test, target_os = "ios"))]
pub(crate) fn lock_stands(lock: Lock) {
    LOCK.with(|seat| {
        if seat.lock.replace(Some(lock)) != Some(lock) {
            // full: a wake is on its way already
            seat.moves.0.try_send(()).ok();
        }
    });
}

/// Asks the launcher to turn the lock on or off; [`lock_moves`] wakes if it did.
pub(crate) fn keep_lock(on: bool) {
    #[cfg(target_os = "ios")]
    ios::ffi::keep_lock(on);
    #[cfg(all(test, not(target_os = "ios")))]
    LOCK_KEPT.with(|kept| kept.borrow_mut().push(on));
    let _ = on;
}

#[cfg(test)]
thread_local! {
    pub(crate) static LOCK_KEPT: std::cell::RefCell<Vec<bool>> = const { std::cell::RefCell::new(Vec::new()) };
}

#[cfg(any(test, target_os = "ios"))]
pub(crate) const INSTALLED_ICON: &str = "AppIcon";

/// Hears whether the home screen took an icon, or why not.
pub(crate) type IconAnswered = Box<dyn FnOnce(Result<(), String>) + Send>;

pub(crate) fn app_icon() -> Option<String> {
    #[cfg(target_os = "ios")]
    return ios::app_icon::worn();
    #[cfg(all(test, not(target_os = "ios")))]
    return Some(HOME_SCREEN.with(|screen| screen.borrow().icon.clone()));
    #[cfg(not(any(test, target_os = "ios")))]
    None
}

pub(crate) fn wear_app_icon(set: &'static str, done: IconAnswered) {
    #[cfg(target_os = "ios")]
    ios::app_icon::wear(set, done);
    #[cfg(all(test, not(target_os = "ios")))]
    HOME_SCREEN.with(|screen| screen.borrow_mut().asked(set, done));
    #[cfg(not(any(test, target_os = "ios")))]
    drop((set, done));
}

/// The home screen of a test, which refuses the next icon asked for where `refuses` says why.
#[cfg(test)]
pub(crate) struct HomeScreen {
    pub icon: String,
    pub refuses: Option<&'static str>,
}

#[cfg(test)]
impl HomeScreen {
    fn asked(&mut self, set: &str, done: IconAnswered) {
        let refused = self.refuses.take().map(str::to_owned);
        if refused.is_none() {
            self.icon = set.to_owned();
        }
        done(refused.map_or(Ok(()), Err));
    }
}

#[cfg(test)]
thread_local! {
    pub(crate) static HOME_SCREEN: std::cell::RefCell<HomeScreen> = std::cell::RefCell::new(HomeScreen {
        icon: INSTALLED_ICON.to_owned(),
        refuses: None,
    });
}

#[cfg(target_os = "ios")]
pub(crate) fn phone() -> String {
    let version = objc2_foundation::NSProcessInfo::processInfo().operatingSystemVersion();
    match version.patchVersion {
        0 => format!(
            "iPhone · iOS {}.{}",
            version.majorVersion, version.minorVersion
        ),
        patch => format!(
            "iPhone · iOS {}.{}.{patch}",
            version.majorVersion, version.minorVersion
        ),
    }
}

#[cfg(not(target_os = "ios"))]
pub(crate) fn phone() -> String {
    ducktape_host::contract::os()
        .facts()
        .device_label
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let frame = futures::executor::block_on(noded_client::wire::sign(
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
    fn a_pressed_notice_opens_its_link_or_asks_its_network_for_it() {
        use serde_json::json;
        let of = |said: serde_json::Value| {
            let said: &'static serde_json::Value = Box::leak(Box::new(said));
            Leads::of(&|key: &str| said[key].as_str().unwrap_or_default())
        };
        let link = "duck://garage-1/chat/room/7";
        let read = json!({"kind": "notice", "id": "garage#1/7", "link": link, "wake": "letter"});
        assert_eq!(of(read), Leads::To(link));
        let unread = json!({"kind": "unread", "id": "garage#1/7", "link": "", "wake": "letter"});
        let (id, letter) = ("garage#1/7", "letter");
        assert_eq!(of(unread), Leads::Unread { id, letter });
        let untouched = json!({"aps": {}, "wake": "letter"});
        assert_eq!(of(untouched), Leads::Unread { id: "", letter });
        for kind in ["over", "banner"] {
            assert_eq!(of(json!({"kind": kind, "id": id})), Leads::Nowhere);
        }
    }

    #[test]
    fn push_tokens_are_kept_by_kind() {
        push_token("test-voip", "aa".into());
        push_token("test-voip", "bb".into());
        push_token("test-alert", "f".into());
        assert_eq!(
            push_tokens().get("test-voip").map(String::as_str),
            Some("bb")
        );
        push_token("test-voip", String::new());
        let taken_back = push_tokens().get("test-voip").cloned();
        assert_eq!(taken_back.as_deref(), Some(""));
        assert!(push_tokens().contains_key("test-alert"));
        assert!(push_tokens_moved().try_recv().is_ok());
        assert!(push_tokens_moved().try_recv().is_err());
        push_token("test-alert", "f".into());
        assert!(
            push_tokens_moved().try_recv().is_err(),
            "an unmoved token woke it"
        );
    }

    #[test]
    fn only_a_worded_push_is_a_notice() {
        let worded = r#"{"kind":"notice","chain":"c#1","program":"chat","tag":"chat/#general",
            "title":"ada","body":"hey","link":"duck://c/chat/general/7","group":""}"#;
        let shown = OsNotice::of(worded, 5, false, true).expect("a notice");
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
        for kind in ["ring", "over", "unread"] {
            let payload = worded.replace("\"notice\"", &format!("\"{kind}\""));
            assert_eq!(OsNotice::of(&payload, 5, false, false), None, "{kind}");
        }
        assert_eq!(
            OsNotice::of(r#"{"aps":{"alert":"hi"}}"#, 5, false, false),
            None
        );
    }

    fn direct_message_push_payload(chain: &str, title: &str, change: u64) -> String {
        serde_json::json!({
            "kind": "notice", "chain": chain, "program": "chat", "tag": format!("chat/@{title}"),
            "title": title, "body": "said", "link": "", "id": format!("{chain}/{change}"),
        })
        .to_string()
    }

    /// Whether the OS shows a push of `kind` and `id` that came in front, `hand` the chain in hand.
    fn shows(kind: &str, id: &str, hand: &str, in_front: bool) -> bool {
        let chain = id.rsplit_once('/').map_or("", |(chain, _)| chain);
        let said = |key: &str| match key {
            "kind" => kind,
            "id" => id,
            "chain" => chain,
            _ => "chat/@ada",
        };
        shows_in_front(&said, hand, in_front)
    }

    #[test]
    fn a_push_in_front_shows_unless_this_phone_banners_it() {
        for (kind, at) in [("notice", "1"), ("unread", "2"), ("unread", "unread")] {
            let of = |chain: &str| format!("{chain}/{at}");
            assert!(
                !shows(kind, &of("front#1"), "front#1", true),
                "over its own banner"
            );
            assert!(
                shows(kind, &of("front#2"), "front#1", true),
                "another chain's hidden"
            );
            assert!(
                shows(kind, &of("front#3"), "front#3", false),
                "hidden behind"
            );
        }
        assert!(
            shows("unread", "unread", "", true),
            "hidden with no chain connected"
        );
        assert!(!shows("over", "front#2/3", "front#1", true), "an end shown");
    }

    fn said_by_ada(chain: &str, change: u64) -> Notice {
        Notice {
            chain: chain.into(),
            tag: "chat/@ada".into(),
            change: Some(change),
            ..Notice::default()
        }
    }

    /// The banners this phone raises itself of `notice` as its notifier files it.
    fn raised(notice: &Notice, front: bool) -> usize {
        BANNERED.with(|bannered| bannered.borrow_mut().clear());
        posted(None, notice, true, front, None);
        BANNERED.with(|bannered| bannered.borrow().len())
    }

    #[test]
    fn a_notice_is_told_once_whichever_of_its_push_and_its_banner_comes_first() {
        let push = |change: u64| shows("notice", &format!("once#1/{change}"), "once#1", true);
        let raised = |change: u64, front| raised(&said_by_ada("once#1", change), front);

        assert_eq!(raised(1, true), 1, "it waited for a push that may not come");
        assert!(!push(1), "a push beside the banner");

        assert!(!push(2));
        assert_eq!(raised(2, true), 1, "the push was silent for a banner");
        assert!(!push(2));

        assert!(!push(3));
        assert_eq!(raised(3, false), 1, "lost as the app went behind");
        assert_eq!(raised(4, false), 0, "bannered behind");
        assert_eq!(raised(4, true), 1, "no push told it");

        let show = || panic!("a banner beside a push that came");
        let named = ("chat/@ada", "5".to_owned());
        assert!(!bannered("once#1/5", named, true, show));
        assert!(push(5), "the banner was silent for a push");
        assert_eq!(raised(5, true), 0, "a banner beside the push shown");
    }

    fn told_by_ada(change: u64) -> wake::Message {
        let said = wake::Woken {
            kind: wake::Kind::Notice,
            id: format!("drawn#1/{change}"),
            text: "is this ready?".into(),
            ..wake::Woken::default()
        };
        let who = wake::Face {
            name: "ada".into(),
            picture: "a file".into(),
            agent: false,
        };
        wake::Message {
            who: Some(who),
            ..wake::Message::from(said)
        }
    }

    #[test]
    fn this_phones_banner_is_drawn_by_what_its_push_would_say() {
        let raised = |notice: &Notice, told: Option<wake::Message>| {
            BANNERED.with(|bannered| bannered.borrow_mut().clear());
            posted(None, notice, true, true, told);
            let raised = BANNERED.with(|bannered| bannered.borrow_mut().pop());
            serde_json::from_str::<serde_json::Value>(&raised.expect("a banner")).unwrap()
        };
        let notice = said_by_ada("drawn#1", 1);
        assert_eq!(read_by(&notice).as_deref(), Some("drawn#1/1"));
        let payload = raised(&notice, Some(told_by_ada(1)));
        let as_a_push = serde_json::to_value(told_by_ada(1)).unwrap();
        assert_eq!(payload["drawn"], as_a_push);
        assert_eq!(payload["id"], notice.os_id());
        let payload = raised(&said_by_ada("drawn#1", 2), None);
        assert!(
            payload.get("drawn").is_none(),
            "a network that said nothing"
        );

        let call = Notice {
            kind: NoticeKind::Call,
            ..said_by_ada("drawn#1", 3)
        };
        assert_eq!(read_by(&call), None, "a call waited for who rings");
        let of_no_change = Notice {
            change: None,
            ..said_by_ada("drawn#1", 4)
        };
        assert_eq!(read_by(&of_no_change), None, "no push says how it looks");
    }

    #[test]
    fn a_notice_its_network_says_is_over_goes_up_no_more() {
        let raised = |change: u64, told: wake::Message| {
            BANNERED.with(|bannered| bannered.borrow_mut().clear());
            posted(
                None,
                &said_by_ada("drawn#1", change),
                true,
                true,
                Some(told),
            );
            BANNERED.with(|bannered| bannered.borrow().len())
        };
        let over = wake::Woken {
            kind: wake::Kind::Over,
            ..wake::Woken::default()
        };
        assert_eq!(raised(11, over.into()), 0);
        assert_eq!(raised(12, told_by_ada(12)), 1);
    }

    #[test]
    fn a_push_read_as_it_came_is_not_awaited_as_a_banner_the_app_raised() {
        let push = |id: &str| shows("notice", id, "", true);
        assert!(push("other#5/1"));
        assert_eq!(raised(&said_by_ada("other#5", 1), true), 0);
        assert_eq!(
            over("other#5/1"),
            None,
            "an end names a banner never raised"
        );
    }

    #[test]
    fn a_row_read_here_is_no_longer_awaited_by_its_end() {
        for chain in ["garage-0000000a", "garage-0000000b"] {
            assert_eq!(raised(&said_by_ada(chain, 7), true), 1);
        }
        withdraw_notices("garage-0000000a", &["chat/@ada".to_owned()]);
        assert_eq!(over("garage-0000000a/7"), None);
        let other = over("garage-0000000b/7");
        assert_eq!(other.as_deref(), Some("chat/@ada"));
    }

    #[test]
    fn this_phones_banner_says_which_change_it_tells_as_a_push_does() {
        let notice = Notice {
            title: "ada".into(),
            body: "said".into(),
            tag: "chat/#room".into(),
            program: "chat".into(),
            link: "duck://garage/chat/room/7".into(),
            chain: "garage#1".into(),
            change: Some(7),
            ..Notice::default()
        };
        let payload = banner_payload(&notice, true, true).expect("a banner");
        let opened = OsNotice::of(&payload.to_string(), 101, false, true).expect("a notice");
        assert_eq!((&opened.notice, opened.at), (&notice, 101));
        assert_eq!(payload["id"], notice.os_id(), "not the push's id");
        let named = Notice {
            network: "garage".into(),
            ..notice.clone()
        };
        let named = banner_payload(&named, true, true).expect("a banner");
        assert_eq!(
            (&named["title"], &named["network"]),
            (&"ada".into(), &"garage".into())
        );
        let pushed = direct_message_push_payload("garage#1", "ada", 7);
        let pushed = OsNotice::of(&pushed, 101, false, false).expect("a notice");
        assert_eq!(pushed.notice.change, notice.change);

        let of_no_change = Notice {
            change: None,
            ..notice.clone()
        };
        let payload = banner_payload(&of_no_change, true, true).expect("a banner");
        let nothing_ios_refuses = |value: &serde_json::Value| !value.is_null();
        assert!(
            payload
                .as_object()
                .unwrap()
                .values()
                .all(nothing_ios_refuses)
        );
        let opened = OsNotice::of(&payload.to_string(), 101, false, true).expect("a notice");
        assert_eq!(opened.notice, of_no_change);

        let rowless = banner_payload(&notice, false, true).expect("a banner");
        assert_eq!(
            OsNotice::of(&rowless.to_string(), 101, false, true),
            None,
            "a banner with no row opened a row"
        );
        assert_eq!(
            banner_payload(&notice, true, false),
            None,
            "bannered behind"
        );
    }

    #[test]
    fn a_call_is_told_once_by_the_push_that_rings_it_or_by_this_phones_banner() {
        let posted = |change: u64| {
            let (id, tag) = (format!("garage#1/{change}"), format!("huddle/ask/{change}"));
            bannered(&id, (&tag, String::new()), false, || true)
        };
        assert!(posted(81), "no push rang it, and nothing told it");

        rings("garage#1/82");
        assert!(!posted(82), "bannered beside its ring");
        assert!(posted(83), "another call's ring silenced it");
        over("garage#1/82");
        assert!(posted(82));

        WITHDRAWN.with(|withdrawn| withdrawn.borrow_mut().clear());
        rings("garage#1/83");
        let gone = WITHDRAWN.with(|withdrawn| withdrawn.borrow().clone());
        assert_eq!(
            gone,
            [("garage#1".to_owned(), vec!["huddle/ask/83".to_owned()])],
            "the push came second and its banner stayed"
        );
    }

    #[test]
    fn in_front_each_notice_is_one_os_banner() {
        use ducktape_host::runtime::notify::{About, Center, CenterHandle, Permission, Settings};
        assert!(PhoneOs::facts_of().os_asks_notices);
        let settings = Settings {
            banners: true,
            in_front: false,
            views: Default::default(),
            other_network: Default::default(),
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
        let filed = |center: &mut Center, title: &str, change: u64| {
            let about = About {
                change: Some(change),
                at: Some(90),
                ..About::default()
            };
            let notice = post(title);
            center.post_about("garage#1", &settings, "chat", "Sidebar", notice, about, 100)
        };
        let mut banners = Vec::new();

        if shows("notice", "garage#1/7", "garage#1", true) {
            banners.push("ada, pushed");
        }
        let (_, raised) = filed(&mut center, "ada", 7);
        let row = center.logged("garage#1");
        let ours = raised.and_then(|notice| banner_payload(&notice, row.is_some(), true));
        if ours.is_some() {
            banners.push("ada, this phone's");
        }
        if shows("notice", "other#2/7", "garage#1", true) {
            banners.push("bob, pushed");
        }
        let shown = OsNotice::of(
            &direct_message_push_payload("garage#1", "cy", 8),
            150,
            false,
            false,
        )
        .unwrap();
        center.carried(&settings, &shown.notice, shown.at, false);
        let (_, raised) = filed(&mut center, "cy", 8);
        if raised.is_some() {
            banners.push("cy, this phone's");
        }
        assert_eq!(banners, ["ada, this phone's", "bob, pushed"]);

        let tapped = OsNotice::of(&ours.unwrap().to_string(), 101, false, true).unwrap();
        center.carried(&settings, &tapped.notice, tapped.at, tapped.opened);
        let ada = center
            .entries("garage#1")
            .find(|entry| Some(entry.id) == row);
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
