//! The iOS launcher's entry. `phone/ios/App.swift`'s `main` calls
//! [`ducktape_phone_main`] with the app container's Documents and Caches
//! paths; it never returns: gpui_platform_ios runs `UIApplicationMain` with its own
//! delegate, and the host starts on the main thread once a window comes.
//! What iOS starts the app for with no window (a push, a reply typed on a
//! notice) runs without the host, on the services it installs first.
//!
//! Foreign functions defined here, called on the main thread:
//! - `ducktape_phone_main(documents, caches)`, once: two NUL-terminated
//!   UTF-8 paths the caller owns, read before anything else runs.
//! - `ducktape_phone_swipe_begins(x, y, vx, vy, held) -> begins`: whether
//!   the launcher's swipe from anywhere starts (the left edge's always
//!   does): back, or at a tab root the tabs'. Called from inside UIKit's
//!   touch handling.
//! - `ducktape_phone_swipe_drag(x, speed)`: a swipe under way, `x` points
//!   to the right (negative to the left), `speed` points per second;
//!   `ducktape_phone_swipe_let_go()`: let go, the shell judges whether it
//!   goes back, or which tab it lands on; `ducktape_phone_swipe_cancel()`:
//!   ended without going on.
//! - `ducktape_phone_pinch_begins(x, y) -> begins`: whether something
//!   under two fingers, their middle at (`x`, `y`), hears a pinch. Called
//!   from inside UIKit's touch handling.
//! - `ducktape_phone_pinch(x, y, delta, phase)`: that pinch ([`crate::os::pinch`]).
//! - `ducktape_phone_wake(wake, languages) -> json`: what a VoIP push says,
//!   no network asked ([`crate::ringing::opened`]); let go with
//!   `ducktape_phone_text_free(text)`.
//! - `ducktape_phone_ring_follow(id)`, `ducktape_phone_ring_settled(id)`,
//!   `ducktape_phone_ring_answered(id)`, `ducktape_phone_ring_left(id)`: a
//!   ring CallKit shows, followed until it is over, no longer ringing here,
//!   answered, or hung up ([`crate::ringing`]).
//! - `ducktape_phone_alerts(allowed)`: whether the person lets alerts show.
//! - `ducktape_phone_push_token(kind, token)`: PushKit's token, as hex.
//! - `ducktape_phone_notice(payload, at, front, opened) -> shows`: a
//!   program's notice the OS showed, delivered or opened; for one that
//!   came in front, whether the OS shows it.
//! - `ducktape_phone_send(id, typed, languages)`: words typed on a notice
//!   that takes an answer, sent with no view of its network open
//!   ([`crate::ringing::sent`]); `ducktape_phone_sent` hears what came of it.
//! - `ducktape_phone_press(chain, program, op, languages) -> json`: what one
//!   press on a widget does, sent with no window open
//!   ([`crate::ringing::pressed`]); null once it was, else what says it was
//!   not, let go with `ducktape_phone_text_free(text)`. Any thread but the
//!   main one: it waits for the network.
//! - `ducktape_phone_call_audio(active)`: CallKit's audio session up or down.
//! - `ducktape_phone_lock(stands, asks_for, closed)`: how the lock over the
//!   app stands (`Lock.swift`), at launch and each time it changes.
//! - `ducktape_phone_app_icon(set, length) -> png`: the picture of an icon
//!   the app ships. Any thread.
//! - `ducktape_phone_battery(percent, charging, saves_power)`: how full the
//!   battery is, whether it is on a cable and whether the phone saves power,
//!   now and each time one of them changes.
//! - `ducktape_phone_picked(ticket, paths, error)`: the launcher's answer to
//!   the pick `ticket` ([`pick`]): a JSON array of its copies' paths, null
//!   when cancelled; or what went wrong.
//! - `ducktape_phone_kept(ticket, kept, error)`: its answer to the keep
//!   `ticket` ([`keep`]): 1 when the person kept the file; or what went
//!   wrong.
//!
//! Swift's entries called from here (`App.swift`):
//! - `ducktape_phone_call_voice(active)`: the call's voice I/O made or gone
//!   (`ducktape_av::voice`): CallKit's answered call ends with it. Any
//!   thread.
//! - `ducktape_phone_over(id, tag)`: the ring or the notice `id` is over, as
//!   a background push the app delegate (gpui_platform_ios) handed over said, or its
//!   network. Main thread for a push, which is answered as it returns; any
//!   thread else.
//! - `ducktape_phone_call_failed(id)`: the ring answered here did not open.
//!   Any thread.
//! - `ducktape_phone_withdraw_notices(chain, tags)`: `chain`'s notices under
//!   any of `tags` (a JSON array) out of the OS's list, this phone's own
//!   banners with them. Any thread.
//! - `ducktape_phone_show(json)`: a push read again (`os::show`), in the
//!   place of its first words. Any thread.
//! - `ducktape_phone_pictured() -> path`: the folder a notice's pictures are
//!   drawn from (`Pictured.folder`), from `strdup`. Any thread.
//! - `ducktape_phone_sent(id, title, why)`: the words typed on the notice
//!   `id` were sent, both others null; or were not, and what says so. Any
//!   thread.
//! - `ducktape_phone_allow_notices()`: the person has an account now, or
//!   pressed to let notices show. Any thread.
//! - `ducktape_phone_banner(json) -> handed`: this phone's own banner of a
//!   notice, its payload as JSON (`os::banner_payload`). Any thread (the
//!   host's banner queue's).
//! - `ducktape_phone_lock_keep(on)` (`Lock.swift`): the lock over the app
//!   turned on, or off once the phone's owner says so. Any thread.
//! - `ducktape_phone_pick(multiple, ticket)`: the sheet of Photo Library and
//!   Files to pick from (`Files.pick`); `ducktape_phone_keep(path, ticket)`:
//!   a file to keep, in the share sheet (`Files.keep`). `ducktape_phone_share(link)` hands the app's own link to
//!   `Files.share`, `ducktape_phone_share_text(bytes, len)` only plain text. Neither gets an answer. Any thread.
//!
//! The regular remote-notification token (kind `apns`, the one notices and
//! ends are pushed to) comes through gpui_platform_ios's delegate hooks, set on the
//! platform before UIKit runs; the launcher asks UIKit to register.
//!
//! No `catch_unwind`: the phone profile builds with `panic = "abort"`
//! (gpui_platform_ios's ObjC entries have no unwind guard, `README.ducktape.md`).
#![allow(unsafe_code, reason = "the C ABI entry the Swift launcher calls")]

use crate::os::keeps::KEEPS;
use ducktape_host::contract::{KeepDone, Unkeep};
use ducktape_host::files::CopiesDone;
use ducktape_host::locale::Tongue;
use std::collections::BTreeMap;
use std::ffi::{CStr, CString, c_char, c_void};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};

#[cfg(feature = "call")]
unsafe extern "C" {
    fn ducktape_phone_call_voice(active: u8);
}

unsafe extern "C" {
    fn ducktape_phone_broadcast(port: u16, token: *mut u8) -> u8;
}

fn broadcast(port: u16) -> Option<[u8; ducktape_av::BROADCAST_TOKEN]> {
    let mut token = [0; ducktape_av::BROADCAST_TOKEN];
    // SAFETY: a Swift `@_cdecl` entry writing BROADCAST_TOKEN bytes to `token`; any thread but the main one (it
    // waits on the main queue)
    let offered = unsafe { ducktape_phone_broadcast(port, token.as_mut_ptr()) };
    (offered != 0).then_some(token)
}

unsafe extern "C" {
    fn ducktape_phone_preview(paths: *const c_char, selected: u32, ticket: u64);
    fn ducktape_phone_pick(multiple: u8, ticket: u64);
    fn ducktape_phone_keep(path: *const c_char, ticket: u64);
    fn ducktape_phone_share(link: *const c_char);
    fn ducktape_phone_share_text(bytes: *const u8, len: usize);
}

static PICKS: Mutex<BTreeMap<u64, CopiesDone>> = Mutex::new(BTreeMap::new());
static TICKETS: AtomicU64 = AtomicU64::new(0);

pub(crate) fn pick(multiple: bool, done: CopiesDone) {
    let ticket = TICKETS.fetch_add(1, Ordering::Relaxed);
    PICKS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(ticket, done);
    // SAFETY: a Swift `@_cdecl` entry taking a byte and a number, any
    // thread (it hands on to the main queue).
    unsafe { ducktape_phone_pick(u8::from(multiple), ticket) }
}

pub(crate) fn preview(paths: &[PathBuf], selected: u32, done: KeepDone) -> Unkeep {
    let paths = serde_json::to_string(paths)
        .ok()
        .and_then(|json| CString::new(json).ok());
    let Some(paths) = paths else {
        done(Err("The preview paths are not text.".into()));
        return Box::new(|| {});
    };
    let ticket = KEEPS.hand(done);
    unsafe { ducktape_phone_preview(paths.as_ptr(), selected, ticket) }
    Box::new(move || KEEPS.unkeep(ticket))
}

pub(crate) fn share(link: &str) {
    let Ok(link) = CString::new(link) else {
        return;
    };
    // SAFETY: a Swift `@_cdecl` entry taking a C string alive for the call (it copies it), any thread.
    unsafe { ducktape_phone_share(link.as_ptr()) }
}

pub(crate) fn share_text(text: &str) {
    // SAFETY: Swift copies the UTF-8 slice while it is borrowed, before handing the string to the main queue.
    unsafe { ducktape_phone_share_text(text.as_ptr(), text.len()) }
}

pub(crate) fn keep(path: &Path, done: KeepDone) -> Unkeep {
    let Some(path) = path.to_str().and_then(|path| CString::new(path).ok()) else {
        done(Err("the file's path is not text".into()));
        return Box::new(|| {});
    };
    let ticket = KEEPS.hand(done);
    // SAFETY: a Swift `@_cdecl` entry taking a C string alive for the call
    // (it copies it) and a number, any thread.
    unsafe { ducktape_phone_keep(path.as_ptr(), ticket) }
    Box::new(move || KEEPS.unkeep(ticket))
}

unsafe extern "C" {
    fn ducktape_phone_speaks(words: *const c_char);
}

unsafe extern "C" {
    fn ducktape_phone_lock_keep(on: u8);
}

/// Turns the lock over the app on, or off once the phone's owner says so (`Lock.swift`).
pub(crate) fn keep_lock(on: bool) {
    // SAFETY: a Swift `@_cdecl` entry taking a byte, any thread (it hands on to the main queue).
    unsafe { ducktape_phone_lock_keep(u8::from(on)) }
}

/// How the lock over the app stands: `stands` 0 where the phone has no passcode, 1 on, else off; `asks_for` what iOS
/// asks for, 1 Touch ID, 2 Face ID, else the passcode; `closed` whether it covers the app now. Main thread.
#[unsafe(no_mangle)]
pub extern "C" fn ducktape_phone_lock(stands: u8, asks_for: u8, closed: u8) {
    use crate::os::{Lock, LockAsksFor, LockStands};
    let stands = match stands {
        0 => LockStands::NoPasscode,
        1 => LockStands::On,
        _ => LockStands::Off,
    };
    let asks_for = match asks_for {
        1 => LockAsksFor::Finger,
        2 => LockAsksFor::Face,
        _ => LockAsksFor::Passcode,
    };
    crate::os::lock_stands(Lock {
        stands,
        asks_for,
        is_closed: closed != 0,
    });
}

/// The picture of the icon `set` (null the one the app comes with) as a PNG, its size in `length`; null where the app
/// ships none of that name. Any thread.
///
/// # Safety
/// `set` is null or a NUL-terminated string alive for the call; `length` is the caller's to write.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ducktape_phone_app_icon(
    set: *const c_char,
    length: *mut usize,
) -> *const u8 {
    // SAFETY: the caller's contract above.
    let set = unsafe { text_from_optional_nul_terminated_pointer(set) };
    let set = set.as_deref().unwrap_or(crate::os::INSTALLED_ICON);
    let Some(picture) = crate::shell::app_icon::picture_of(set) else {
        return std::ptr::null();
    };
    // SAFETY: the caller's contract above.
    unsafe { length.write(picture.len()) };
    picture.as_ptr()
}

/// The launcher's own words (its pickers, its pages) in the language the app speaks (`launcher::words`).
pub(crate) fn speaks(words: &str) {
    let Ok(words) = CString::new(words) else {
        return;
    };
    // SAFETY: a Swift `@_cdecl` entry taking a C string alive for the call (it copies it), any thread.
    unsafe { ducktape_phone_speaks(words.as_ptr()) }
}

/// The launcher's answer to the pick `ticket`: `paths` a JSON array of the
/// paths of its copies, null when the person cancelled; `error` what went
/// wrong, else null. Main thread.
///
/// # Safety
/// `paths` and `error` are each null or a NUL-terminated string alive for
/// the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ducktape_phone_picked(
    ticket: u64,
    paths: *const c_char,
    error: *const c_char,
) {
    let Some(done) = PICKS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .remove(&ticket)
    else {
        return;
    };
    // SAFETY: the caller's contract above.
    let (paths, error) = unsafe {
        (
            text_from_optional_nul_terminated_pointer(paths),
            text_from_optional_nul_terminated_pointer(error),
        )
    };
    done(match (error, paths) {
        (Some(error), _) => Err(error),
        (None, None) => Ok(None),
        (None, Some(paths)) => serde_json::from_str::<Vec<PathBuf>>(&paths)
            .map(Some)
            .map_err(|error| error.to_string()),
    });
}

/// The launcher's answer to the keep `ticket`: `kept` 1 when the person
/// kept the file (0: cancelled); `error` what went wrong, else null. Main
/// thread.
///
/// # Safety
/// `error` is null or a NUL-terminated string alive for the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ducktape_phone_kept(ticket: u64, kept: u8, error: *const c_char) {
    // SAFETY: the caller's contract above.
    let error = unsafe { text_from_optional_nul_terminated_pointer(error) };
    let answer = match error {
        Some(error) => Err(error),
        None => Ok(kept != 0),
    };
    KEEPS.answer(ticket, answer);
}

/// Whether the keep `ticket` is still wanted, marked shown when it is. Main thread.
#[unsafe(no_mangle)]
pub extern "C" fn ducktape_phone_keep_shows(ticket: u64) -> u8 {
    u8::from(KEEPS.shows(ticket))
}

unsafe extern "C" {
    fn ducktape_phone_over(id: *const c_char, tag: *const c_char);
    fn ducktape_phone_call_failed(id: *const c_char);
    fn ducktape_phone_withdraw_notices(chain: *const c_char, tags: *const c_char);
    fn ducktape_phone_show(json: *const c_char);
    fn ducktape_phone_pictured() -> *mut c_char;
    fn ducktape_phone_sent(id: *const c_char, title: *const c_char, why: *const c_char);
    fn ducktape_phone_allow_notices();
    fn ducktape_phone_banner(json: *const c_char) -> u8;
    fn free(pointer: *mut c_void);
}

fn text(text: &str) -> Option<CString> {
    let text = CString::new(text);
    if text.is_err() {
        tracing::error!(target: "ducktape::phone", "a notice's words held a NUL");
    }
    text.ok()
}

fn over(id: &str, tag: &str) {
    if let (Some(id), Some(tag)) = (text(id), text(tag)) {
        // SAFETY: a Swift `@_cdecl` entry taking C strings alive for the call, any thread.
        unsafe { ducktape_phone_over(id.as_ptr(), tag.as_ptr()) }
    }
}

pub(crate) fn withdraw_notices(chain: &str, tags: &str) {
    if let (Some(chain), Some(tags)) = (text(chain), text(tags)) {
        // SAFETY: a Swift `@_cdecl` entry taking C strings alive for the call, any thread.
        unsafe { ducktape_phone_withdraw_notices(chain.as_ptr(), tags.as_ptr()) }
    }
}

pub(crate) fn show(json: &str) {
    if let Some(json) = text(json) {
        // SAFETY: a Swift `@_cdecl` entry taking a C string alive for the call, any thread.
        unsafe { ducktape_phone_show(json.as_ptr()) }
    }
}

/// The folder Swift draws a notice's pictures from, by the names `crates/wake` keeps them under there.
pub(crate) fn pictured() -> PathBuf {
    // SAFETY: a Swift `@_cdecl` entry taking nothing, any thread; it answers a string from `strdup`.
    let path = unsafe { ducktape_phone_pictured() };
    // SAFETY: NUL-terminated, and alive until it is freed below.
    let folder = unsafe { text_from_optional_nul_terminated_pointer(path) };
    // SAFETY: allocated by `strdup` (malloc), freed once, here.
    unsafe { free(path.cast()) };
    folder.unwrap_or_default().into()
}

pub(crate) fn allow_notices() {
    // SAFETY: a Swift `@_cdecl` entry taking nothing, any thread.
    unsafe { ducktape_phone_allow_notices() }
}

pub(crate) fn banner(json: &str) -> bool {
    match std::ffi::CString::new(json) {
        // SAFETY: a Swift `@_cdecl` entry taking a C string alive for the
        // call, any thread
        Ok(json) => unsafe { ducktape_phone_banner(json.as_ptr()) != 0 },
        Err(_) => {
            tracing::error!(target: "ducktape::phone", "a banner's payload held a NUL");
            false
        }
    }
}

/// A background push, its payload as JSON: the end it says is kept for the widgets and told before this returns, for
/// iOS may suspend the app then.
fn remote_notification(json: String) -> bool {
    let payload: serde_json::Value = serde_json::from_str(&json).unwrap_or_default();
    let carried = payload["wake"].as_str().unwrap_or_default();
    let Some(end) = crate::ringing::ended(&*crate::device::items(), carried) else {
        tracing::warn!(target: "ducktape::phone", "a background push that ends nothing");
        return false;
    };
    over(&end.id, &end.tag);
    true
}

#[cfg(feature = "call")]
fn call_voice(alive: bool) {
    // SAFETY: a Swift `@_cdecl` entry taking one byte, any thread.
    unsafe { ducktape_phone_call_voice(u8::from(alive)) }
}

/// Runs the phone: the host over `documents` and `caches`, its one window.
///
/// # Safety
/// `documents` and `caches` are NUL-terminated strings alive for the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ducktape_phone_main(documents: *const c_char, caches: *const c_char) {
    // SAFETY: the caller's contract above.
    let (documents, caches) = unsafe {
        (
            text_from_optional_nul_terminated_pointer(documents),
            text_from_optional_nul_terminated_pointer(caches),
        )
    };
    let (documents, caches) = (documents.map(PathBuf::from), caches.map(PathBuf::from));
    crate::os::install_log(caches.as_deref());
    crate::os::tell(Tongue::among(ducktape_host::locale::of_reader(None)));
    let (Some(documents), Some(caches)) = (documents, caches) else {
        tracing::error!(target: "ducktape::phone", "the launcher passed no app container");
        std::process::abort();
    };
    #[cfg(feature = "call")]
    ducktape_av::voice::on_life(call_voice);
    ducktape_av::broadcasts_through(ducktape_av::Broadcaster { pick: broadcast });
    let platform = gpui_platform_ios::IosPlatform::new();
    platform.on_remote_notification_token(Box::new(|token| match token {
        Ok(token) => {
            let token: String = token.iter().map(|byte| format!("{byte:02x}")).collect();
            crate::os::push_token("apns", token);
        }
        Err(why) => {
            tracing::warn!(target: "ducktape::phone", %why, "no remote-notification token");
        }
    }));
    platform.on_remote_notification(Box::new(remote_notification));
    crate::os::ios::hand_edits();
    crate::os::ios::hand_escapes();
    let os = crate::os::opened(documents, caches);
    let platform: std::rc::Rc<dyn gpui_kit::Platform> = std::rc::Rc::new(platform);
    let platform = ducktape_host::platform::wrap(platform);
    let app =
        gpui_kit::Application::with_platform(platform).with_assets(crate::assets::PhoneAssets);
    app.on_open_urls(|urls| urls.into_iter().for_each(crate::os::link));
    app.run(move |cx| {
        crate::os::start(os, cx);
        crate::shell::open_window(cx);
        cx.activate(true);
    });
}

/// Whether the launcher's swipe from anywhere on the screen begins
/// (`App.swift`, as UIKit is about to start it), back or at a tab root the
/// tabs' (`shell::swipe::begins`): its finger came down at
/// (`x`, `y`) in the window's points, moves at (`vx`, `vy`) points per
/// second, and rested `held` seconds before it moved; 1 when it begins.
/// Read against what the last draw showed (`shell::swipe`): UIKit asks
/// from inside its touch handling, where the app is not reached.
#[unsafe(no_mangle)]
pub extern "C" fn ducktape_phone_swipe_begins(x: f64, y: f64, vx: f64, vy: f64, held: f64) -> u8 {
    use gpui_kit::{point, px};
    let held = std::time::Duration::try_from_secs_f64(held).unwrap_or(std::time::Duration::MAX);
    let start = point(px(x as f32), px(y as f32));
    let moving = point(px(vx as f32), px(vy as f32));
    u8::from(crate::shell::swipe::begins(start, moving, held))
}

/// A swipe under way (`App.swift`: from the left edge, or from anywhere it
/// began), `x` points to the right of where it started (negative to the
/// left), moving `speed` points per second to the right: the screen on
/// top follows the finger, or at a tab root the tabs do.
/// gpui_platform_ios hands no gesture of the system's to the app, so Back has no
/// other source on iOS. It ends with [`ducktape_phone_swipe_let_go`] or
/// [`ducktape_phone_swipe_cancel`].
#[unsafe(no_mangle)]
pub extern "C" fn ducktape_phone_swipe_drag(x: f64, speed: f64) {
    crate::os::send(ducktape_host::contract::Signal::Swipe {
        x: x as f32,
        speed: speed as f32,
    });
}

/// The swipe let go, where and as fast as its last drag said: Back (or the
/// tab beside) when it went far or fast enough, else the screen on top
/// goes back into place.
#[unsafe(no_mangle)]
pub extern "C" fn ducktape_phone_swipe_let_go() {
    crate::os::send(ducktape_host::contract::Signal::SwipeLetGo);
}

/// The swipe ended without going on (UIKit cancelled its touch, or a
/// presented controller took it): the screen on top, or the tabs, go back
/// into place.
#[unsafe(no_mangle)]
pub extern "C" fn ducktape_phone_swipe_cancel() {
    crate::os::send(ducktape_host::contract::Signal::SwipeCancelled);
}

/// The battery, for what the app takes of this phone (`shell::spent`).
#[unsafe(no_mangle)]
pub extern "C" fn ducktape_phone_battery(percent: u8, charging: u8, saves_power: u8) {
    crate::os::battery_moved(crate::os::Battery {
        percent,
        charging: charging != 0,
        saves_power: saves_power != 0,
    });
}

/// Whether the screen at a point hears a pinch: UIKit asks before its
/// recognizer takes two fingers that would else scroll.
#[unsafe(no_mangle)]
pub extern "C" fn ducktape_phone_pinch_begins(x: f64, y: f64) -> u8 {
    let at = gpui_kit::point(gpui_kit::px(x as f32), gpui_kit::px(y as f32));
    u8::from(crate::shell::swipe::pinches(at))
}

/// One step of a pinch at a point: how much it grew or shrank since the
/// step before, and its phase as [`crate::os::pinch`] reads it.
#[unsafe(no_mangle)]
pub extern "C" fn ducktape_phone_pinch(x: f64, y: f64, delta: f64, phase: u8) {
    crate::os::pinch(x as f32, y as f32, delta as f32, phase);
}

/// What a VoIP push's `wake` says to a reader of `languages`, as JSON; the
/// caller frees it ([`ducktape_phone_text_free`]).
///
/// # Safety
/// `wake` and `languages` are null or NUL-terminated strings alive for the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ducktape_phone_wake(
    wake: *const c_char,
    languages: *const c_char,
) -> *mut c_char {
    // SAFETY: the caller's contract above.
    let (wake, languages) = unsafe {
        (
            text_from_optional_nul_terminated_pointer(wake),
            text_from_optional_nul_terminated_pointer(languages),
        )
    };
    let said = crate::ringing::opened(
        &*crate::device::items(),
        &wake.unwrap_or_default(),
        &languages.unwrap_or_default(),
    );
    let said = serde_json::to_string(&said).unwrap_or_default();
    text(&said).map_or(std::ptr::null_mut(), CString::into_raw)
}

/// Frees what [`ducktape_phone_wake`] or [`ducktape_phone_press`] answered.
///
/// # Safety
/// `text` is null or came from one of them, and is freed once.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ducktape_phone_text_free(text: *mut c_char) {
    if !text.is_null() {
        // SAFETY: the caller's contract above.
        drop(unsafe { CString::from_raw(text) });
    }
}

/// CallKit rings `id`: its end is heard from its network, on a thread that
/// waits for it, and told to `ducktape_phone_over`.
///
/// # Safety
/// `id` is null or a NUL-terminated string alive for the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ducktape_phone_ring_follow(id: *const c_char) {
    // SAFETY: the caller's contract above.
    let Some(id) = (unsafe { text_from_optional_nul_terminated_pointer(id) }) else {
        return;
    };
    std::thread::spawn(move || {
        if crate::ringing::over(&*crate::device::items(), &id) {
            over(&id, "");
        }
    });
}

/// The ring `id` rings here no more.
///
/// # Safety
/// `id` is null or a NUL-terminated string alive for the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ducktape_phone_ring_settled(id: *const c_char) {
    // SAFETY: the caller's contract above.
    if let Some(id) = unsafe { text_from_optional_nul_terminated_pointer(id) } {
        crate::ringing::settled(&id);
    }
}

/// The ring `id` answered in CallKit: what answers it opens; where nothing
/// does, `ducktape_phone_call_failed` hears it.
///
/// # Safety
/// `id` is null or a NUL-terminated string alive for the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ducktape_phone_ring_answered(id: *const c_char) {
    // SAFETY: the caller's contract above.
    let Some(id) = (unsafe { text_from_optional_nul_terminated_pointer(id) }) else {
        return;
    };
    let failed = text(&id);
    crate::ringing::answer(id, move || {
        if let Some(id) = failed {
            // SAFETY: a Swift `@_cdecl` entry taking a C string alive for the call, any thread.
            unsafe { ducktape_phone_call_failed(id.as_ptr()) }
        }
    });
}

/// The ring `id`, answered here, hung up in CallKit's own screen: what
/// leaves it opens.
///
/// # Safety
/// `id` is null or a NUL-terminated string alive for the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ducktape_phone_ring_left(id: *const c_char) {
    // SAFETY: the caller's contract above.
    let id = unsafe { text_from_optional_nul_terminated_pointer(id) };
    if let Some(leave) = id.and_then(|id| crate::ringing::left(&id)) {
        crate::os::link(leave);
    }
}

/// Whether the person lets this app's alerts show: 1 yes, 0 nobody asked
/// yet, 2 no.
#[unsafe(no_mangle)]
pub extern "C" fn ducktape_phone_alerts(allowed: u8) {
    crate::os::alerts_are(allowed.into());
}

/// This device's push token of `kind` (`voip`: PushKit's, as hex), for the
/// device registry; empty when the OS withdrew it.
///
/// # Safety
/// `kind` and `token` are null or NUL-terminated strings alive for the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ducktape_phone_push_token(kind: *const c_char, token: *const c_char) {
    // SAFETY: the caller's contract above.
    let (kind, token) = unsafe {
        (
            text_from_optional_nul_terminated_pointer(kind),
            text_from_optional_nul_terminated_pointer(token),
        )
    };
    if let (Some(kind), Some(token)) = (kind, token) {
        crate::os::push_token(&kind, token);
    }
}

/// A program's notice the OS showed (`App.swift` `Ring`): its payload as
/// JSON, the Unix seconds it was shown at; `front` when it came while the
/// app was in front, `opened` when the person opened it. For the
/// Notifications tab, and what one opened leads to
/// ([`crate::os::os_notice`]); 1 when the OS shows one that came in front.
///
/// # Safety
/// `payload` is null or a NUL-terminated string alive for the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ducktape_phone_notice(
    payload: *const c_char,
    at: f64,
    front: u8,
    opened: u8,
) -> u8 {
    // SAFETY: the caller's contract above.
    match unsafe { text_from_optional_nul_terminated_pointer(payload) } {
        Some(payload) => u8::from(crate::os::os_notice(
            &payload,
            at as i64,
            front != 0,
            opened != 0,
        )),
        None => {
            tracing::error!(target: "ducktape::phone", "an OS notice's payload was not UTF-8");
            0
        }
    }
}

/// The words `typed` on the notice `id`, one that takes an answer, sent on
/// a thread of their own; `ducktape_phone_sent` hears what came of it.
///
/// # Safety
/// `id`, `typed` and `languages` are null or NUL-terminated strings alive
/// for the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ducktape_phone_send(
    id: *const c_char,
    typed: *const c_char,
    languages: *const c_char,
) {
    // SAFETY: the caller's contract above.
    let (id, typed, languages) = unsafe {
        (
            text_from_optional_nul_terminated_pointer(id).unwrap_or_default(),
            text_from_optional_nul_terminated_pointer(typed).unwrap_or_default(),
            text_from_optional_nul_terminated_pointer(languages).unwrap_or_default(),
        )
    };
    std::thread::spawn(move || {
        let unsent = crate::ringing::sent(&*crate::device::items(), &id, &typed, &languages);
        let said = unsent.map(|unsent| (text(&unsent.title), text(&unsent.why)));
        let (title, why) = said.unwrap_or_default();
        let handed =
            |text: &Option<CString>| text.as_ref().map_or(std::ptr::null(), |t| t.as_ptr());
        if let Some(id) = text(&id) {
            // SAFETY: a Swift `@_cdecl` entry taking C strings alive for the call, or null, any thread.
            unsafe { ducktape_phone_sent(id.as_ptr(), handed(&title), handed(&why)) }
        }
    });
}

/// Sends `op` (hex) to `program` of the network `chain`: null once it was,
/// else [`crate::ringing::Unsent`]'s JSON; the caller frees it
/// ([`ducktape_phone_text_free`]).
///
/// # Safety
/// `chain`, `program`, `op` and `languages` are null or NUL-terminated
/// strings alive for the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ducktape_phone_press(
    chain: *const c_char,
    program: *const c_char,
    op: *const c_char,
    languages: *const c_char,
) -> *mut c_char {
    // SAFETY: the caller's contract above.
    let [chain, program, op, languages] = [chain, program, op, languages]
        .map(|raw| unsafe { text_from_optional_nul_terminated_pointer(raw) }.unwrap_or_default());
    let sent = (chain.as_str(), program.as_str(), op.as_str());
    crate::ringing::pressed(&*crate::device::items(), sent, &languages)
        .and_then(|unsent| text(&serde_json::to_string(&unsent).ok()?))
        .map_or(std::ptr::null_mut(), CString::into_raw)
}

/// CallKit's audio session up (non-zero) or down, a call answered or ended.
// ponytail: logged only; the call's voice (`ducktape_av`, lane B-HOST)
// opens on this session from here.
#[unsafe(no_mangle)]
pub extern "C" fn ducktape_phone_call_audio(active: u8) {
    tracing::info!(target: "ducktape::phone", active = active != 0, "CallKit's audio session");
}

pub(super) unsafe fn text_from_optional_nul_terminated_pointer(
    raw: *const c_char,
) -> Option<String> {
    if raw.is_null() {
        return None;
    }
    // SAFETY: non-null, NUL-terminated and alive (the caller's contract).
    let text = unsafe { CStr::from_ptr(raw) }.to_str().ok()?;
    Some(text.to_owned())
}
