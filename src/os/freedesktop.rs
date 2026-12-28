//! Banners on every desktop off macOS: the freedesktop notifications
//! service (`org.freedesktop.Notifications` on the session D-Bus), which
//! each desktop answers through its own daemon. Pure Rust, over zbus.
//!
//! A thread waits for each answer of the bus itself, in a `zbus::block_on`,
//! which panics inside another one. So each wraps one wait and nothing else:
//! [`Bus::call`], and [`listen`]'s for the next message, never what is done with it.
//!
//! A banner's number is its daemon's: one that died and was started again numbers from 1 again, so
//! a number kept from before would name what someone has up now and hasn't read. A [`Banner`] is
//! the number and its daemon together, and the number is said to no other.

use super::{ANSWER, DECLINE, DEFAULT};
use ducktape_host::locale::Tongue;
use ducktape_host::runtime::notify::{Click, Notice, NoticeKind, SOUND};
use futures::StreamExt as _;
use std::collections::HashMap;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

/// The desktop entry the banner is filed under (`packaging`), which
/// is what gives it this app's icon and lets the desktop group it.
const DESKTOP_ENTRY: &str = "dev.ducktape.app";

/// The sound an ordinary notice plays ([`SOUND`]), carried in the binary:
/// the Linux app is one file, with nothing installed beside it.
const QUACK: &[u8] = include_bytes!("../../assets/sounds/quack.wav");

const NOTIFICATIONS: Address = Address {
    destination: "org.freedesktop.Notifications",
    path: "/org/freedesktop/Notifications",
    interface: "org.freedesktop.Notifications",
};

const BUS: Address = Address {
    destination: "org.freedesktop.DBus",
    path: "/org/freedesktop/DBus",
    interface: "org.freedesktop.DBus",
};

struct Address<'a> {
    destination: &'a str,
    path: &'static str,
    interface: &'static str,
}

/// A banner that was raised: the daemon that raised it, by the name the bus gave that connection
/// alone, and the number it has there.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Banner {
    daemon: String,
    number: u32,
}

impl Banner {
    fn at(&self) -> Address<'_> {
        Address {
            destination: &self.daemon,
            ..NOTIFICATIONS
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sounding {
    Ring,
    Hint,
    Itself,
}

fn sounding(kind: NoticeKind, daemon_sounds: bool) -> Sounding {
    match (kind, daemon_sounds) {
        (NoticeKind::Call, _) => Sounding::Ring,
        (NoticeKind::Notice, true) => Sounding::Hint,
        (NoticeKind::Notice, false) => Sounding::Itself,
    }
}

trait Bus {
    /// One method of `at` called with `asked`, and the bus's answer waited for.
    fn call(
        &self,
        at: &Address,
        method: &str,
        asked: &(impl serde::Serialize + zbus::DynamicType),
    ) -> zbus::Result<zbus::Message>;

    fn flag(&self, at: &Address, method: &str) -> Option<bool> {
        let reply = self.call(at, method, &()).ok()?;
        reply.body().deserialize::<bool>().ok()
    }

    fn property(&self, at: &Address, name: &str) -> Option<zbus::OwnedVariant> {
        let properties = Address {
            interface: "org.freedesktop.DBus.Properties",
            ..*at
        };
        let reply = self.call(&properties, "Get", &(at.interface, name)).ok()?;
        reply.body().deserialize::<zbus::OwnedVariant>().ok()
    }
}

impl Bus for zbus::Connection {
    fn call(
        &self,
        at: &Address,
        method: &str,
        asked: &(impl serde::Serialize + zbus::DynamicType),
    ) -> zbus::Result<zbus::Message> {
        zbus::block_on(self.call_method(
            Some(at.destination),
            at.path,
            Some(at.interface),
            method,
            asked,
        ))
    }
}

/// The daemon that answers for the service now, if one does.
fn answering(bus: &impl Bus) -> Option<String> {
    let asked = (NOTIFICATIONS.destination,);
    let reply = bus.call(&BUS, "GetNameOwner", &asked).ok()?;
    reply.body().deserialize::<String>().ok()
}

fn capabilities(bus: &impl Bus) -> Vec<String> {
    bus.call(&NOTIFICATIONS, "GetCapabilities", &())
        .and_then(|reply| reply.body().deserialize::<Vec<String>>())
        .unwrap_or_default()
}

fn server(bus: &impl Bus) -> String {
    bus.call(&NOTIFICATIONS, "GetServerInformation", &())
        .and_then(|reply| {
            reply
                .body()
                .deserialize::<(String, String, String, String)>()
        })
        .map(|(name, ..)| name)
        .unwrap_or_default()
}

fn quiet(bus: &impl Bus, server: &str, capabilities: &[String]) -> bool {
    let flagged = |value: Option<zbus::OwnedVariant>| {
        value.and_then(|value| bool::try_from(value).ok()) == Some(true)
    };
    let inhibited = capabilities
        .iter()
        .any(|capability| capability == "inhibitions")
        && flagged(bus.property(&NOTIFICATIONS, "Inhibited"));
    inhibited
        || match server {
            "dunst" => flagged(bus.property(
                &Address {
                    interface: "org.dunstproject.cmd0",
                    ..NOTIFICATIONS
                },
                "paused",
            )),
            "mako" => bus
                .property(
                    &Address {
                        destination: "org.freedesktop.Notifications",
                        path: "/fr/emersion/Mako",
                        interface: "fr.emersion.Mako",
                    },
                    "Modes",
                )
                .and_then(|modes| Vec::<String>::try_from(modes).ok())
                .is_some_and(|modes| modes.iter().any(|mode| mode == "do-not-disturb")),
            "SwayNotificationCenter" => {
                let control = Address {
                    destination: "org.erikreider.swaync.cc",
                    path: "/org/erikreider/swaync/cc",
                    interface: "org.erikreider.swaync.cc",
                };
                bus.flag(&control, "GetDnd") == Some(true)
            }
            _ => false,
        }
}

#[cfg(any(test, feature = "av"))]
fn quack_samples(wave: &[u8]) -> (Vec<f32>, u32) {
    let rate = u32::from_le_bytes([wave[24], wave[25], wave[26], wave[27]]);
    let samples = wave[44..]
        .chunks_exact(2)
        .map(|pair| f32::from(i16::from_le_bytes([pair[0], pair[1]])) / 32768.)
        .collect();
    (samples, rate)
}

#[cfg(feature = "av")]
fn quack() {
    let spawned = std::thread::Builder::new()
        .name("quack".into())
        .spawn(|| {
            let (samples, rate) = quack_samples(QUACK);
            if let Err(error) = ducktape_av::play_sound(None, samples, rate) {
                tracing::info!(target: "ducktape::app", reason = "no_quack", %error, "a desktop notice went without its quack");
            }
        });
    if let Err(error) = spawned {
        tracing::info!(target: "ducktape::app", reason = "no_quack", %error, "a desktop notice went without its quack");
    }
}

/// The quack where the daemon can play it (the `sound-file` hint), kept
/// in this user's cache; `None` when it cannot be kept there, and the
/// notice goes up all the same with the daemon's own sound.
fn sound_file() -> Option<String> {
    let kept = crate::backend::cache_dir()
        .map(|cache| cache.join("sounds"))
        .and_then(|dir| {
            kept_sound(&dir, QUACK).map_err(|error| format!("{}: {error}", dir.display()))
        });
    match kept {
        Ok(file) => file.to_str().map(str::to_owned),
        Err(error) => {
            tracing::debug!(
                target: "ducktape::app",
                reason = "no_sound_file",
                %error,
                "a desktop notice goes without its quack"
            );
            None
        }
    }
}

/// `bytes` as [`SOUND`] in `dir`: left as it is when those bytes are there
/// already, else written beside it and renamed into place, so none of this
/// user's other processes plays it half written. Read at each notice, so
/// a cache cleared under a running app is mended at its next one.
fn kept_sound(dir: &Path, bytes: &[u8]) -> std::io::Result<PathBuf> {
    let file = dir.join(SOUND);
    if std::fs::read(&file).is_ok_and(|kept| kept == bytes) {
        return Ok(file);
    }
    std::fs::create_dir_all(dir)?;
    let part = dir.join(format!("{SOUND}.{}", std::process::id()));
    std::fs::write(&part, bytes)?;
    std::fs::rename(&part, &file)?;
    Ok(file)
}

/// One session-bus connection per process. A host with no session bus
/// answers every banner the same way, and says so once.
fn session_bus() -> Option<&'static zbus::Connection> {
    static BUS: OnceLock<Option<zbus::Connection>> = OnceLock::new();
    BUS.get_or_init(|| match zbus::block_on(zbus::Connection::session()) {
        Ok(connection) => Some(connection),
        Err(error) => {
            tracing::info!(
                target: "ducktape::app",
                reason = "no_session_bus",
                %error,
                "desktop notices are off on this host"
            );
            None
        }
    })
    .as_ref()
}

/// The banner a chain's tag is standing under, so the next notice under
/// that tag replaces it instead of stacking a second one: two networks'
/// programs may share a tag, and each stands.
type Standing = HashMap<(String, String), Banner>;

fn standing() -> &'static Mutex<Standing> {
    static STANDING: OnceLock<Mutex<Standing>> = OnceLock::new();
    STANDING.get_or_init(Mutex::default)
}

/// The freedesktop body is markup for the servers that render it, so the
/// notice's own angle brackets and ampersands are escaped rather than
/// swallowed as tags.
pub(super) fn markup_escaped(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// What a click on each clickable banner opens.
fn clicks() -> &'static Mutex<HashMap<Banner, Click>> {
    static CLICKS: OnceLock<Mutex<HashMap<Banner, Click>>> = OnceLock::new();
    CLICKS.get_or_init(Mutex::default)
}

#[derive(Debug, PartialEq)]
enum Said {
    Token(Banner, String),
    Action(Banner, String),
}

fn acted(
    tokens: &mut HashMap<Banner, String>,
    said: Said,
) -> Option<(Banner, String, Option<String>)> {
    match said {
        Said::Token(banner, token) => {
            tokens.insert(banner, token);
            None
        }
        Said::Action(banner, action) => {
            let token = tokens.remove(&banner);
            Some((banner, action, token))
        }
    }
}

/// One thread for the life of the process, hearing the daemon say a
/// banner was clicked: what it names is opened.
fn listen(bus: &zbus::Connection) {
    static LISTENING: OnceLock<()> = OnceLock::new();
    LISTENING.get_or_init(|| {
        let rule = zbus::MatchRule::builder()
            .msg_type(zbus::message::Type::Signal)
            .interface(NOTIFICATIONS.interface)
            .build();
        let messages = rule.and_then(|rule| {
            let queued = NonZeroUsize::new(64);
            zbus::block_on(zbus::MessageStream::for_match_rule(rule, bus, queued))
        });
        let mut messages = match messages {
            Ok(messages) => messages,
            Err(error) => {
                tracing::info!(target: "ducktape::app", %error, "banner clicks are not heard");
                return;
            }
        };
        let spawned = std::thread::Builder::new()
            .name("notice-clicks".into())
            .spawn(move || {
                let mut tokens = HashMap::new();
                while let Some(message) = zbus::block_on(messages.next()) {
                    let Ok(message) = message else {
                        continue;
                    };
                    let header = message.header();
                    let told = message.body().deserialize::<(u32, String)>();
                    let (Some(member), Some(daemon), Ok((number, word))) =
                        (header.member(), header.sender(), told)
                    else {
                        continue;
                    };
                    let banner = Banner {
                        daemon: daemon.as_str().to_owned(),
                        number,
                    };
                    let said = match member.as_str() {
                        "ActivationToken" => Said::Token(banner, word),
                        "ActionInvoked" => Said::Action(banner, word),
                        _ => continue,
                    };
                    let Some((banner, action, activation)) = acted(&mut tokens, said) else {
                        continue;
                    };
                    let click = clicks()
                        .lock()
                        .expect("banner clicks")
                        .get(&banner)
                        .cloned();
                    tracing::info!(target: "ducktape::app", banner = banner.number, %action, known = click.is_some(), activation = activation.is_some(), "the notification daemon said a banner was acted on");
                    let Some(click) = click else {
                        continue;
                    };
                    // a call's Decline is this device's alone (SPEC D11)
                    if action == DECLINE {
                        declined(&banner);
                    } else if let Some(click) = super::pressed(click, &action) {
                        super::clicked(click, activation);
                    }
                }
            });
        if let Err(error) = spawned {
            tracing::info!(target: "ducktape::app", %error, "banner clicks are not heard");
        }
    });
}

pub(super) fn post(notice: &Notice, click: Option<Click>) -> bool {
    let Some(bus) = session_bus() else {
        return false;
    };
    if click.is_some() {
        listen(bus);
    }
    // held across the call: two notices under one tag posted at once
    // would otherwise both read "none standing" and stack
    let mut standing = standing().lock().expect("standing notices");
    // the host's notice (a click opens Updates) replaces the one any of
    // this session's processes left standing
    let host = click == Some(Click::Updates);
    let before = match host {
        true => host_banner(bus),
        false => replaced(&standing, notice).cloned(),
    };
    match notify(bus, notice, before.as_ref(), click.is_some()) {
        Ok(raised) => {
            if host {
                keep_host_banner(bus, Some(&raised));
            } else if !notice.tag.is_empty() {
                standing.insert((notice.chain.clone(), notice.tag.clone()), raised.clone());
            }
            let mut clicks = clicks().lock().expect("banner clicks");
            match click {
                Some(click) => clicks.insert(raised, click),
                None => clicks.remove(&raised),
            };
            true
        }
        Err(error) => {
            tracing::debug!(
                target: "ducktape::app",
                reason = "notice_refused",
                %error,
                "the notification daemon refused a desktop notice"
            );
            false
        }
    }
}

/// The banner `notice` replaces: the one standing under its chain's tag;
/// none with no tag.
fn replaced<'a>(standing: &'a Standing, notice: &Notice) -> Option<&'a Banner> {
    let under = (notice.chain.clone(), notice.tag.clone());
    match notice.tag.is_empty() {
        true => None,
        false => standing.get(&under),
    }
}

/// A call's banner declined: no longer standing, and closed (a daemon
/// that keeps a banner after its action would leave it up); the centre
/// holding its chain's log hears it (the one in hand, or that network's
/// followed set).
fn declined(banner: &Banner) {
    let under = standing()
        .lock()
        .expect("standing notices")
        .iter()
        .find(|(_, raised)| *raised == banner)
        .map(|(under, _)| under.clone());
    if let Some((chain, tag)) = under {
        withdraw(&chain, std::slice::from_ref(&tag));
        ducktape_host::runtime::notify::declined(&chain, &tag);
    }
}

/// The banners standing under `tags` on `chain`, closed.
pub(super) fn withdraw(chain: &str, tags: &[String]) {
    let mut standing = standing().lock().expect("standing notices");
    let over: Vec<Banner> = (tags.iter())
        .filter_map(|tag| standing.remove(&(chain.to_owned(), tag.clone())))
        .collect();
    drop(standing);
    if let Some(bus) = session_bus() {
        over.iter().for_each(|banner| taken_down(bus, banner));
    }
}

fn taken_down(bus: &impl Bus, banner: &Banner) {
    clicks().lock().expect("banner clicks").remove(banner);
    close(bus, banner);
}

/// One banner closed (`CloseNotification`) by the daemon that raised it:
/// once that one is gone, so is the banner, and nobody is asked.
fn close(bus: &impl Bus, banner: &Banner) {
    if let Err(error) = bus.call(&banner.at(), "CloseNotification", &(banner.number,)) {
        tracing::debug!(target: "ducktape::app", %error, "a standing banner was not closed");
    }
}

/// The host's notice down, whichever of this session's processes raised it.
pub(super) fn withdraw_host() {
    let Some(bus) = session_bus() else {
        return;
    };
    let Some(banner) = host_banner(bus) else {
        return;
    };
    keep_host_banner(bus, None);
    taken_down(bus, &banner);
}

/// Where the host's banner is kept for the session's other processes, beside
/// the app's log (whose dir `main` makes at its start), as [`keeping`] writes it.
fn host_banner_path() -> Option<std::path::PathBuf> {
    let log = crate::backend::app_log_path().ok()?;
    Some(log.with_file_name("update-notice"))
}

/// `<bus> <daemon> <number>`: a daemon's name is its own on one bus alone, and
/// the next login has another bus.
fn keeping(bus: &str, banner: &Banner) -> String {
    format!("{bus} {} {}\n", banner.daemon, banner.number)
}

/// The banner [`keeping`] wrote, if it was raised on `bus`.
fn kept(text: &str, bus: &str) -> Option<Banner> {
    let mut words = text.split_whitespace();
    let (on, daemon, number) = (words.next()?, words.next()?, words.next()?);
    let banner = Banner {
        daemon: daemon.to_owned(),
        number: number.parse().ok()?,
    };
    (on == bus).then_some(banner)
}

/// The host's banner standing on this session's bus, if one is.
fn host_banner(bus: &zbus::Connection) -> Option<Banner> {
    let text = std::fs::read_to_string(host_banner_path()?).ok()?;
    kept(&text, bus.server_guid().as_str())
}

fn keep_host_banner(bus: &zbus::Connection, banner: Option<&Banner>) {
    let Some(path) = host_banner_path() else {
        return;
    };
    let _ = match banner {
        Some(banner) => std::fs::write(&path, keeping(bus.server_guid().as_str(), banner)),
        None => std::fs::remove_file(&path),
    };
}

/// What a `Notify` request carries besides its words: the actions, the
/// hints, and how long it stays. A banner that opens something declares
/// the default action, a click on it, and the button for the other place
/// its notice may open in, if the host offers one. A call's has Answer and
/// Decline, rings with the theme's incoming-call sound and stays until the host
/// takes it down (its `until`, or the view's `notify.seen`). Any other
/// plays `sound`, the quack's file ([`sound_file`]), when there is one: the
/// daemon decides whether it sounds (its do-not-disturb, its settings).
fn request(
    notice: &Notice,
    clickable: bool,
    sound: Option<String>,
    t: Tongue,
) -> (
    Vec<String>,
    HashMap<&'static str, zbus::Variant<'static>>,
    i32,
) {
    let mut hints = HashMap::from([("desktop-entry", zbus::Variant::from(DESKTOP_ENTRY))]);
    let call = notice.kind == NoticeKind::Call;
    if call {
        // critical: the daemon keeps it up, over a do-not-disturb
        hints.insert("urgency", zbus::Variant::U8(2));
        hints.insert("category", zbus::Variant::from("call.incoming"));
        hints.insert("sound-name", zbus::Variant::from("phone-incoming-call"));
    } else if let Some(sound) = sound {
        hints.insert("sound-file", zbus::Variant::from(sound));
    }
    let actions = match (clickable, call) {
        (true, true) => vec![
            (DEFAULT, t.says("Answer", "받기")),
            (ANSWER, t.says("Answer", "받기")),
            (DECLINE, t.says("Decline", "거절")),
        ],
        (true, false) => [(DEFAULT, t.says("Open", "열기"))]
            .into_iter()
            .chain((notice.opens_in).map(|place| (place.word(), place.said(t))))
            .collect(),
        (false, _) => Vec::new(),
    };
    let actions = (actions.into_iter())
        .flat_map(|(key, said)| [key.to_owned(), said.to_string()])
        .collect();
    (actions, hints, if call { 0 } else { -1 })
}

fn notify(
    bus: &impl Bus,
    notice: &Notice,
    before: Option<&Banner>,
    clickable: bool,
) -> zbus::Result<Banner> {
    let capabilities = capabilities(bus);
    let daemon_sounds = capabilities.iter().any(|capability| capability == "sound");
    let sounding = sounding(notice.kind, daemon_sounds || !cfg!(feature = "av"));
    let sound = (sounding == Sounding::Hint).then(sound_file).flatten();
    let raised = raise(bus, notice, before, clickable, sound)?;
    if sounding == Sounding::Itself && !quiet(bus, &server(bus), &capabilities) {
        #[cfg(feature = "av")]
        quack();
    }
    Ok(raised)
}

/// One `Notify` request, `(app_name, replaces_id, app_icon, summary, body,
/// actions, hints, expire_timeout)` → the banner's number: in place of
/// `before` while the daemon that raised that one still answers for the
/// service, and beside whatever is up otherwise.
fn raise(
    bus: &impl Bus,
    notice: &Notice,
    before: Option<&Banner>,
    clickable: bool,
    sound: Option<String>,
) -> zbus::Result<Banner> {
    let (actions, hints, timeout) = request(notice, clickable, sound, super::tongue());
    let body = markup_escaped(&notice.body);
    let replaces =
        before.filter(|banner| answering(bus).as_deref() == Some(banner.daemon.as_str()));
    let asked = (
        "Ducktape",
        replaces.map_or(0, |banner| banner.number),
        "",
        notice.headline(),
        body.as_str(),
        actions,
        hints,
        timeout,
    );
    let at = replaces.map_or(NOTIFICATIONS, Banner::at);
    let reply = bus.call(&at, "Notify", &asked)?;
    let header = reply.header();
    let daemon = header.sender().ok_or(zbus::Error::MissingField)?;
    Ok(Banner {
        daemon: daemon.as_str().to_owned(),
        number: reply.body().deserialize::<u32>()?,
    })
}

#[cfg(test)]
#[test]
fn a_click_carries_the_token_the_daemon_sent_for_it() {
    let mut tokens = HashMap::new();
    let banner = |number| Banner {
        daemon: ":1.7".into(),
        number,
    };
    let token = |number, token: &str| Said::Token(banner(number), token.into());
    let action = |number, action: &str| Said::Action(banner(number), action.into());
    assert_eq!(acted(&mut tokens, token(5, "kwin-42")), None);
    assert_eq!(
        acted(&mut tokens, action(5, "default")),
        Some((banner(5), "default".into(), Some("kwin-42".into())))
    );
    assert_eq!(
        acted(&mut tokens, action(5, "default")),
        Some((banner(5), "default".into(), None)),
        "a token is spent on the click it came for"
    );
    assert_eq!(acted(&mut tokens, token(6, "mako-7")), None);
    assert_eq!(
        acted(&mut tokens, action(7, "default")),
        Some((banner(7), "default".into(), None)),
        "another banner's token is not this one's"
    );
    assert!(tokens.contains_key(&banner(6)));
}

#[cfg(test)]
/// A notice's own markup characters reach the freedesktop body escaped,
/// so a server that renders markup shows them as the view typed them.
#[test]
fn the_freedesktop_body_escapes_the_notices_markup() {
    assert_eq!(markup_escaped("a <b> & c"), "a &lt;b&gt; &amp; c");
}

#[cfg(test)]
/// A call's banner offers Answer and Decline, rings as an incoming call and
/// stays; a plain notice's opens on a click and expires as the daemon says.
#[test]
fn a_calls_banner_answers_declines_and_stays() {
    let call = Notice {
        title: "Ada is calling".into(),
        kind: NoticeKind::Call,
        until: 1,
        ..Notice::default()
    };
    let quack = Some("/run/quack.wav".to_owned());
    let (actions, hints, timeout) = request(&call, true, quack, Tongue::English);
    assert_eq!(
        actions,
        [
            "default", "Answer", "answer", "Answer", "decline", "Decline"
        ]
    );
    assert_eq!(hints["category"], zbus::Variant::from("call.incoming"));
    assert_eq!(hints["urgency"], zbus::Variant::U8(2));
    assert_eq!(timeout, 0);
    assert!(!hints.contains_key("sound-file"), "a call quacked");
    let plain = Notice::default();
    let (actions, hints, timeout) = request(&plain, true, None, Tongue::Korean);
    assert_eq!(
        (actions, hints.len(), timeout),
        (vec!["default".to_owned(), "열기".to_owned()], 1, -1)
    );
    assert!(request(&plain, false, None, Tongue::English).0.is_empty());
}

#[cfg(test)]
/// A banner of a network the console does not show names the other place as
/// its button, in the reader's language; pressed, it opens there, and the
/// banner itself where the setting says.
#[test]
fn another_networks_banner_has_a_button_for_the_other_place() {
    use ducktape_host::runtime::notify::OpensIn;
    let elsewhere = |opens_in| Notice {
        title: "ada mentioned you".into(),
        opens_in,
        ..Notice::default()
    };
    let new = elsewhere(Some(OpensIn::NewWindow));
    let (actions, ..) = request(&new, true, None, Tongue::Korean);
    assert_eq!(actions, ["default", "열기", "new_window", "새 창으로 열기"]);
    let here = elsewhere(Some(OpensIn::ThisWindow));
    let (actions, ..) = request(&here, true, None, Tongue::English);
    assert_eq!(
        actions,
        ["default", "Open", "this_window", "Open in this window"]
    );
    let (actions, ..) = request(&new, false, None, Tongue::English);
    assert!(actions.is_empty(), "a button that opens nothing");
    let ringing = Notice {
        kind: NoticeKind::Call,
        ..new
    };
    let (actions, ..) = request(&ringing, true, None, Tongue::English);
    assert_eq!(actions.len(), 6, "a call has its own two buttons alone");

    let row = |opens_in| Click::Row {
        chain: "garage#01".into(),
        row: 7,
        opens_in,
    };
    for place in OpensIn::ALL {
        let named = super::pressed(row(None), place.word());
        assert_eq!(named, Some(row(Some(place))));
    }
    assert_eq!(super::pressed(row(None), "default"), Some(row(None)));
    assert_eq!(super::pressed(row(None), "answer"), Some(row(None)));
    assert_eq!(super::pressed(row(None), "decline"), None);
}

#[cfg(test)]
/// A notice's banner plays the quack's file; a call's rings as it did and
/// does not quack.
#[test]
fn a_notice_quacks_and_a_call_keeps_its_ring() {
    let quack = "/home/ada/.cache/ducktape/sounds/quack.wav".to_owned();
    let (_, hints, _) = request(
        &Notice::default(),
        false,
        Some(quack.clone()),
        Tongue::English,
    );
    assert_eq!(hints["sound-file"], zbus::Variant::from(quack.clone()));
    assert!(!hints.contains_key("sound-name"));
    let call = Notice {
        kind: NoticeKind::Call,
        ..Notice::default()
    };
    let (_, hints, _) = request(&call, false, Some(quack), Tongue::English);
    let ring = zbus::Variant::from("phone-incoming-call");
    assert_eq!(hints["sound-name"], ring);
    assert!(!hints.contains_key("sound-file"));
}

#[cfg(test)]
#[test]
fn a_daemon_that_plays_no_sound_leaves_the_quack_to_the_app() {
    assert_eq!(sounding(NoticeKind::Notice, true), Sounding::Hint);
    assert_eq!(sounding(NoticeKind::Notice, false), Sounding::Itself);
    assert_eq!(sounding(NoticeKind::Call, false), Sounding::Ring);
    assert_eq!(sounding(NoticeKind::Call, true), Sounding::Ring);
    let (samples, rate) = quack_samples(QUACK);
    assert_eq!(
        rate,
        u32::from_le_bytes([QUACK[24], QUACK[25], QUACK[26], QUACK[27]])
    );
    assert_eq!(samples.len(), (QUACK.len() - 44) / 2);
    assert!(samples.iter().all(|sample| (-1.0..1.0).contains(sample)));
    assert!(
        samples.iter().any(|sample| sample.abs() > 0.1),
        "a quack, not silence"
    );
}

#[cfg(test)]
#[derive(Default)]
struct FakeBus {
    flags: HashMap<(String, String), bool>,
    properties: HashMap<(String, String), zbus::Variant<'static>>,
}

#[cfg(test)]
impl FakeBus {
    fn with_flag(mut self, at: &Address, method: &str, on: bool) -> Self {
        self.flags.insert(
            (
                at.destination.to_owned(),
                format!("{}.{method}", at.interface),
            ),
            on,
        );
        self
    }

    fn with_property(mut self, at: &Address, name: &str, value: zbus::Variant<'static>) -> Self {
        let key = (
            at.destination.to_owned(),
            format!("{}{}.{name}", at.path, at.interface),
        );
        self.properties.insert(key, value);
        self
    }
}

#[cfg(test)]
impl Bus for FakeBus {
    fn call(
        &self,
        _: &Address,
        _: &str,
        _: &(impl serde::Serialize + zbus::DynamicType),
    ) -> zbus::Result<zbus::Message> {
        Err(zbus::Error::Unsupported)
    }

    fn flag(&self, at: &Address, method: &str) -> Option<bool> {
        let key = (
            at.destination.to_owned(),
            format!("{}.{method}", at.interface),
        );
        self.flags.get(&key).copied()
    }

    fn property(&self, at: &Address, name: &str) -> Option<zbus::OwnedVariant> {
        let key = (
            at.destination.to_owned(),
            format!("{}{}.{name}", at.path, at.interface),
        );
        self.properties
            .get(&key)
            .and_then(|value| value.try_to_owned().ok())
    }
}

#[cfg(test)]
#[test]
fn each_known_daemon_says_when_it_is_quiet() {
    use zbus::Variant;
    let dunst = Address {
        interface: "org.dunstproject.cmd0",
        ..NOTIFICATIONS
    };
    let mako = Address {
        destination: "org.freedesktop.Notifications",
        path: "/fr/emersion/Mako",
        interface: "fr.emersion.Mako",
    };
    let swaync = Address {
        destination: "org.erikreider.swaync.cc",
        path: "/org/erikreider/swaync/cc",
        interface: "org.erikreider.swaync.cc",
    };
    let none: &[String] = &[];
    let paused = FakeBus::default().with_property(&dunst, "paused", Variant::from(true));
    assert!(quiet(&paused, "dunst", none));
    let running = FakeBus::default().with_property(&dunst, "paused", Variant::from(false));
    assert!(!quiet(&running, "dunst", none));
    let modes = |modes: &[&str]| {
        let modes: Vec<String> = modes.iter().map(|mode| (*mode).to_owned()).collect();
        FakeBus::default().with_property(&mako, "Modes", Variant::from(modes))
    };
    assert!(quiet(&modes(&["default", "do-not-disturb"]), "mako", none));
    assert!(!quiet(&modes(&["default"]), "mako", none));
    let dnd = FakeBus::default().with_flag(&swaync, "GetDnd", true);
    assert!(quiet(&dnd, "SwayNotificationCenter", none));
    let open = FakeBus::default().with_flag(&swaync, "GetDnd", false);
    assert!(!quiet(&open, "SwayNotificationCenter", none));
    let inhibitions = ["inhibitions".to_owned()];
    let inhibited =
        FakeBus::default().with_property(&NOTIFICATIONS, "Inhibited", Variant::from(true));
    assert!(quiet(&inhibited, "Plasma", &inhibitions));
    assert!(
        !quiet(&inhibited, "Plasma", none),
        "Inhibited read only where it is offered"
    );
    assert!(
        !quiet(&paused, "mako", none),
        "another daemon's word is not this one's"
    );
    assert!(
        !quiet(&FakeBus::default(), "dunst", none),
        "no answer is not quiet"
    );
    assert!(!quiet(&FakeBus::default(), "some-daemon", none));
}

#[cfg(test)]
/// The quack is kept once in its directory, written again over other
/// bytes, and leaves no part file behind.
#[test]
fn the_quack_is_kept_once_and_mended() {
    let dir = tempfile::tempdir().unwrap();
    let sounds = dir.path().join("sounds");
    let file = kept_sound(&sounds, QUACK).unwrap();
    assert_eq!(file, sounds.join(SOUND));
    assert_eq!(std::fs::read(&file).unwrap(), QUACK);
    std::fs::write(&file, b"stale").unwrap();
    assert_eq!(kept_sound(&sounds, QUACK).unwrap(), file);
    assert_eq!(std::fs::read(&file).unwrap(), QUACK);
    let names: Vec<String> = std::fs::read_dir(&sounds)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, [SOUND]);
}

#[cfg(test)]
/// The quack is a sound every notifier plays: RIFF PCM, 16-bit, mono, one
/// short quack of a second at most.
#[test]
fn the_quack_is_a_short_pcm_wave() {
    let word = |at: usize| u16::from_le_bytes([QUACK[at], QUACK[at + 1]]);
    let long =
        |at: usize| u32::from_le_bytes([QUACK[at], QUACK[at + 1], QUACK[at + 2], QUACK[at + 3]]);
    assert_eq!(&QUACK[..4], b"RIFF");
    assert_eq!(&QUACK[8..16], b"WAVEfmt ");
    assert_eq!(&QUACK[36..40], b"data");
    // PCM, one channel, 16 bits
    assert_eq!((word(20), word(22), word(34)), (1, 1, 16));
    let (rate, bytes) = (long(24), long(40));
    assert_eq!(QUACK.len(), 44 + bytes as usize);
    assert!(
        bytes <= rate * 2,
        "{bytes} bytes at {rate} Hz: over a second"
    );
}

#[cfg(test)]
/// Two networks' programs raise one tag (garage's and duckpond's
/// `chat/#general`): each banner stands, and a later one replaces only its
/// own chain's.
#[test]
fn one_tag_on_two_chains_stands_twice() {
    let on = |chain: &str| Notice {
        title: "ada mentioned you".into(),
        tag: "chat/#general".into(),
        chain: chain.into(),
        ..Notice::default()
    };
    let garages = Banner {
        daemon: ":1.7".into(),
        number: 5,
    };
    let under = ("garage#01".into(), "chat/#general".into());
    let standing = HashMap::from([(under, garages.clone())]);
    assert_eq!(
        replaced(&standing, &on("duckpond#02")),
        None,
        "garage's was replaced"
    );
    assert_eq!(replaced(&standing, &on("garage#01")), Some(&garages));
    let untagged = Notice {
        tag: String::new(),
        ..on("garage#01")
    };
    assert_eq!(replaced(&standing, &untagged), None);
}

#[cfg(test)]
/// A bus with one notifications daemon on it, which has a new name there and
/// numbers from 1 again each time it is started.
#[derive(Default)]
struct FakeDaemon {
    started: std::cell::Cell<u32>,
    last: std::cell::Cell<u32>,
    up: std::cell::RefCell<std::collections::BTreeMap<u32, String>>,
}

#[cfg(test)]
impl FakeDaemon {
    fn starts_again(&self) {
        self.started.set(self.started.get() + 1);
        self.last.set(0);
        self.up.borrow_mut().clear();
    }

    fn up(&self) -> Vec<String> {
        self.up.borrow().values().cloned().collect()
    }
}

#[cfg(test)]
impl Bus for FakeDaemon {
    fn call(
        &self,
        at: &Address,
        method: &str,
        asked: &(impl serde::Serialize + zbus::DynamicType),
    ) -> zbus::Result<zbus::Message> {
        type Asked = (
            String,
            u32,
            String,
            String,
            String,
            Vec<String>,
            HashMap<String, zbus::OwnedVariant>,
            i32,
        );
        let daemon = format!(":1.{}", self.started.get());
        let somebody_else = at.destination.starts_with(':') && at.destination != daemon;
        if somebody_else {
            return Err(zbus::Error::Failure("no such name on the bus".into()));
        }
        let said = zbus::Message::method_call(at.path, method).build(asked)?;
        let answer = zbus::Message::method_return(&said.header()).sender(daemon.clone());
        match method {
            "GetNameOwner" => answer.build(&daemon),
            "CloseNotification" => {
                let number = said.body().deserialize::<u32>()?;
                self.up.borrow_mut().remove(&number);
                answer.build(&())
            }
            "Notify" => {
                let (_, replaces, _, title, ..) = said.body().deserialize::<Asked>()?;
                let number = match replaces {
                    0 => self.last.get() + 1,
                    standing => standing,
                };
                self.last.set(self.last.get().max(number));
                self.up.borrow_mut().insert(number, title);
                answer.build(&number)
            }
            _ => Err(zbus::Error::Unsupported),
        }
    }
}

#[cfg(test)]
/// orthory's daemon died of a notice and was started again (task 2696). What
/// the app raised before that is read later on, and gets a newer notice: what
/// the daemon has up since, under the same number, is unread and stays.
#[test]
fn a_daemon_started_again_keeps_what_it_raised_since() {
    let bus = FakeDaemon::default();
    let up = |title: &str, before: Option<&Banner>| {
        let notice = Notice {
            title: title.into(),
            ..Notice::default()
        };
        raise(&bus, &notice, before, false, None).unwrap()
    };
    let before = up("before it died", None);
    bus.starts_again();
    let unread = up("unread", None);
    assert_eq!(before.number, unread.number, "it numbers from 1 again");

    close(&bus, &before);
    assert_eq!(bus.up(), ["unread"]);
    let next = up("next", Some(&before));
    assert_eq!(bus.up(), ["unread", "next"]);

    up("newer", Some(&next));
    assert_eq!(bus.up(), ["unread", "newer"], "one tag stands once");
    close(&bus, &unread);
    assert_eq!(bus.up(), ["newer"]);
}

#[cfg(test)]
/// The host's banner is found again by this session's other processes, and by
/// none of the next login's.
#[test]
fn the_hosts_banner_is_kept_for_its_own_bus() {
    let banner = Banner {
        daemon: ":1.7".into(),
        number: 5,
    };
    let text = keeping("0fe1", &banner);
    assert_eq!(kept(&text, "0fe1"), Some(banner));
    assert_eq!(kept(&text, "93ab"), None);
}
