//! The status item: you and your network, what needs you (a ringing call, the asks waiting
//! longest), the unread places, Open, Do Not Disturb and Quit, one line a row. Built when what it
//! says moves, and once more as it opens (`Pick::Opening`), which is when its ages are worked out.

use crate::runtime::WindowKey;
use crate::runtime::notify::Entry;
use crate::shell::entities::{
    AccountState, Entities, Known, KnownState, Net, Prefs, SessionState, Slice, Windows,
};
use ducktape_host::locale::{Tongue, Words};
use ducktape_host::session::{Link, Standing};
use futures::channel::mpsc::{UnboundedReceiver, unbounded};
use gpui_kit::{App, AppContext as _, Context, Entity, Subscription};
use std::cmp::Reverse;
use std::collections::HashMap;
use std::sync::Arc;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod native;
#[cfg(any(target_os = "macos", target_os = "linux"))]
mod shortcut;
#[cfg(test)]
mod tests;

const NEEDS_YOU_SHOWN: usize = 3;
const PLACES_SHOWN: usize = 4;
const MESSAGES: &str = "chat";
const WIDTH: usize = 40;
const MORNING: i64 = 8 * 3_600;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Pausing {
    Hour,
    Morning,
    Always,
    Resume,
}

impl Pausing {
    pub(crate) fn until(self, now: i64) -> u64 {
        let at = match self {
            Pausing::Hour => now + 3_600,
            Pausing::Morning => {
                let today = crate::clock::local_midnight(now) + MORNING;
                if today > now {
                    today
                } else {
                    crate::clock::local_midnight(now + 86_400) + MORNING
                }
            }
            Pausing::Always => return u64::MAX,
            Pausing::Resume => return 0,
        };
        u64::try_from(at).unwrap_or(0)
    }

    fn word(self) -> &'static str {
        match self {
            Pausing::Hour => "hour",
            Pausing::Morning => "morning",
            Pausing::Always => "always",
            Pausing::Resume => "resume",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Pick {
    Opening,
    Open,
    Quit,
    Switch(String),
    AddNetwork,
    ManageNetworks,
    Account,
    Settings,
    Lock,
    Spotlight,
    Window(u64),
    Row(u64),
    Notifications,
    Pause(Pausing),
}

impl Pick {
    #[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
    pub(crate) fn id(&self) -> String {
        match self {
            Pick::Opening => "opening".into(),
            Pick::Open => "open".into(),
            Pick::Quit => "quit".into(),
            Pick::Switch(url) => format!("switch/{url}"),
            Pick::AddNetwork => "add-network".into(),
            Pick::ManageNetworks => "manage-networks".into(),
            Pick::Account => "account".into(),
            Pick::Settings => "settings".into(),
            Pick::Lock => "lock".into(),
            Pick::Spotlight => "spotlight".into(),
            Pick::Window(key) => format!("window/{key}"),
            Pick::Row(row) => format!("row/{row}"),
            Pick::Notifications => "notifications".into(),
            Pick::Pause(pausing) => format!("pause/{}", pausing.word()),
        }
    }

    pub(crate) fn of(id: &str) -> Option<Self> {
        let (kind, rest) = id.split_once('/').unwrap_or((id, ""));
        match kind {
            "opening" => Some(Pick::Opening),
            "open" => Some(Pick::Open),
            "quit" => Some(Pick::Quit),
            "add-network" => Some(Pick::AddNetwork),
            "manage-networks" => Some(Pick::ManageNetworks),
            "account" => Some(Pick::Account),
            "settings" => Some(Pick::Settings),
            "lock" => Some(Pick::Lock),
            "spotlight" => Some(Pick::Spotlight),
            "window" => rest.parse().ok().map(Pick::Window),
            "notifications" => Some(Pick::Notifications),
            "switch" => Some(Pick::Switch(rest.to_owned())),
            "row" => rest.parse().ok().map(Pick::Row),
            "pause" => [
                Pausing::Hour,
                Pausing::Morning,
                Pausing::Always,
                Pausing::Resume,
            ]
            .into_iter()
            .find(|pausing| pausing.word() == rest)
            .map(Pick::Pause),
            _ => None,
        }
    }
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Row {
    pub(crate) label: Words,
    pub(crate) tip: Words,
    pub(crate) trailing: Words,
    pub(crate) key: &'static str,
    pub(crate) checked: bool,
    pub(crate) pick: Option<Pick>,
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Item {
    Header(Words),
    Row(Row),
    Menu(Row, Vec<Item>),
    Line,
}

fn row(label: Words, pick: Pick) -> Row {
    Row {
        label,
        pick: Some(pick),
        ..Row::default()
    }
}

fn clip(text: &str) -> Words {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    Words::as_is(match line.chars().count() > WIDTH {
        true => format!("{}…", line.chars().take(WIDTH - 1).collect::<String>()),
        false => line,
    })
}

fn said(entry: &Entry, t: Tongue) -> Words {
    let (title, body) = entry.said(t);
    match body.trim().is_empty() {
        true => title,
        false => Words::as_is(format!("{title}: {body}")),
    }
}

pub(crate) struct Seen<'a> {
    pub(crate) session: &'a SessionState,
    pub(crate) known: &'a KnownState,
    pub(crate) account: &'a AccountState,
    pub(crate) entries: &'a [Arc<Entry>],
    pub(crate) paused_until: u64,
    pub(crate) now: i64,
    pub(crate) named: bool,
    pub(crate) headless: bool,
    pub(crate) windows: &'a [(u64, Words)],
    pub(crate) tongue: Tongue,
}

impl Seen<'_> {
    fn rows(&self) -> impl Iterator<Item = &Entry> {
        self.entries.iter().map(Arc::as_ref)
    }
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Snapshot {
    pub(crate) connected: bool,
    pub(crate) tooltip: Words,
    pub(crate) title: Option<Words>,
    pub(crate) items: Vec<Item>,
}

impl Snapshot {
    pub(crate) fn of(seen: &Seen) -> Self {
        let session = seen.session;
        let t = seen.tongue;
        let network = match session.network.is_empty() {
            true => t.says("No network", "네트워크 없음"),
            false => Words::as_is(session.network.clone()),
        };
        let reaching = seen.known.named(&session.reaching);
        let reaching = reaching.of(t);
        let trouble = match (session.connecting, session.connected, &session.link) {
            (true, _, _) => Some(t.says(
                format!("Reaching {reaching}…"),
                format!("{reaching}에 연결하는 중…"),
            )),
            (false, false, _) => Some(t.says("Not connected", "연결 안 됨")),
            (false, true, Link::Reconnecting | Link::Offline) => {
                Some(t.says("Reconnecting…", "다시 연결하는 중…"))
            }
            (false, true, Link::Disconnected(_)) => Some(t.says("Disconnected", "연결 끊김")),
            (false, true, Link::Down(down)) => Some(down.state(t)),
            (false, true, Link::Connected) => None,
        };
        let place = match &trouble {
            Some(trouble) => Words::as_is(format!("{network} — {trouble}")),
            None => network.clone(),
        };
        let now = u64::try_from(seen.now).unwrap_or(0);
        let mut items = vec![you(seen, &place), Item::Line];
        items.extend(needs_you(seen));
        items.extend(unread(seen));
        match seen.headless {
            true => {
                items.push(Item::Row(row(t.says("Open…", "열기…"), Pick::Spotlight)));
                items.push(open_windows(seen.windows, t));
            }
            false => items.push(Item::Row(Row {
                key: "o",
                ..row(t.says("Open Ducktape", "Ducktape 열기"), Pick::Open)
            })),
        }
        items.push(do_not_disturb(seen.paused_until, now, t));
        items.push(Item::Line);
        items.push(Item::Row(Row {
            key: "q",
            ..row(t.says("Quit Ducktape", "Ducktape 종료"), Pick::Quit)
        }));
        Self {
            connected: session.connected,
            tooltip: place,
            title: seen.named.then_some(network),
            items,
        }
    }
}

fn you(seen: &Seen, place: &str) -> Item {
    use ducktape_host::session::{NetworkAction, Surface, networks_of};
    let session = seen.session;
    let t = seen.tongue;
    let standing = seen.account.standing();
    let label = match &standing {
        Standing::Account(_, name) => format!("{name} · {place}"),
        _ => place.to_owned(),
    };
    let mut items = vec![Item::Header(t.says("Networks", "네트워크"))];
    items.extend(networks_of(seen.known, session).into_iter().map(|network| {
        let pick = network
            .offers(Surface::Switcher, false)
            .into_iter()
            .find_map(|action| match action {
                NetworkAction::Switch(url) => Some(Pick::Switch(url)),
                _ => None,
            });
        Item::Row(Row {
            label: Words::as_is(network.label()),
            checked: network.current(),
            pick,
            ..Row::default()
        })
    }));
    items.push(Item::Row(row(
        t.says("Add a network…", "네트워크 추가…"),
        Pick::AddNetwork,
    )));
    items.push(Item::Row(row(
        t.says("Manage networks…", "네트워크 관리…"),
        Pick::ManageNetworks,
    )));
    items.push(Item::Line);
    if matches!(standing, Standing::Account(..)) {
        items.push(Item::Row(row(t.says("Account…", "계정…"), Pick::Account)));
    }
    items.push(Item::Row(Row {
        key: ",",
        ..row(t.says("Settings…", "설정…"), Pick::Settings)
    }));
    let unlocked = !seen.account.signer_key().is_empty();
    if unlocked {
        items.push(Item::Row(row(t.says("Lock", "잠그기"), Pick::Lock)));
    }
    Item::Menu(
        Row {
            label: clip(&label),
            tip: Words::as_is(label),
            ..Row::default()
        },
        items,
    )
}

fn needs_you(seen: &Seen) -> Vec<Item> {
    let t = seen.tongue;
    let now = u64::try_from(seen.now).unwrap_or(0);
    let mut ringing: Vec<&Entry> = (seen.rows()).filter(|entry| entry.ringing(now)).collect();
    ringing.sort_by_key(|entry| Reverse((entry.at, entry.id)));
    let mut waiting: Vec<&Entry> = seen.rows().filter(|entry| entry.waiting).collect();
    waiting.sort_by_key(|entry| (entry.at, entry.id));
    let calls = ringing.into_iter().map(|entry| (entry, entry.said(t).0));
    let asks = waiting.into_iter().map(|entry| (entry, entry.said(t).1));
    let needing: Vec<(&Entry, Words)> = calls.chain(asks).collect();
    if needing.is_empty() {
        return Vec::new();
    }
    let mut items = vec![Item::Header(t.says("Needs you", "확인이 필요한 것"))];
    items.extend(needing.iter().take(NEEDS_YOU_SHOWN).map(|(entry, what)| {
        Item::Row(Row {
            tip: said(entry, t),
            trailing: crate::clock::compact_notification_age(entry.at, seen.now, t),
            ..row(clip(what), Pick::Row(entry.id))
        })
    }));
    let more = needing.len().saturating_sub(NEEDS_YOU_SHOWN);
    if more > 0 {
        items.push(Item::Row(row(
            t.says(format!("{more} more…"), format!("{more}개 더…")),
            Pick::Notifications,
        )));
    }
    items.push(Item::Line);
    items
}

struct Place<'a> {
    label: String,
    newest: &'a Entry,
    count: u32,
}

fn room_of(tag: &str) -> &str {
    match tag.rsplit_once("/thread/") {
        Some((room, root)) if root.parse::<u64>().is_ok() => room,
        _ => tag,
    }
}

fn place_of(entry: &Entry, t: Tongue) -> (String, String) {
    let is_message = entry.program == MESSAGES && !entry.attention;
    match is_message {
        true => {
            let room = room_of(&entry.tag);
            (room.to_owned(), room.trim_start_matches('@').to_owned())
        }
        false => (format!("row/{}", entry.id), entry.said(t).0.into()),
    }
}

fn unread(seen: &Seen) -> Vec<Item> {
    let mut newest_first: Vec<&Entry> = (seen.rows())
        .filter(|entry| !entry.read && !entry.waiting && !entry.rings)
        .collect();
    newest_first.sort_by_key(|entry| Reverse((entry.at, entry.id)));
    let mut places: Vec<Place> = Vec::new();
    let mut at: HashMap<String, usize> = HashMap::new();
    for newest in newest_first {
        let (key, label) = place_of(newest, seen.tongue);
        let place = *at.entry(key).or_insert_with(|| {
            places.push(Place {
                label,
                newest,
                count: 0,
            });
            places.len() - 1
        });
        places[place].count += newest.count.max(1);
    }
    let mut items = Vec::new();
    if !places.is_empty() {
        items.push(Item::Header(seen.tongue.says("Unread", "읽지 않음")));
    }
    items.extend(places.iter().take(PLACES_SHOWN).map(|place| {
        Item::Row(Row {
            tip: said(place.newest, seen.tongue),
            trailing: Words::as_is(place.count.to_string()),
            ..row(clip(&place.label), Pick::Row(place.newest.id))
        })
    }));
    items.push(Item::Row(row(
        seen.tongue.says("All notifications…", "모든 알림…"),
        Pick::Notifications,
    )));
    items.push(Item::Line);
    items
}

fn open_windows(listed: &[(u64, Words)], t: Tongue) -> Item {
    let mut items: Vec<Item> = listed
        .iter()
        .map(|(key, label)| Item::Row(row(clip(label), Pick::Window(*key))))
        .collect();
    if items.is_empty() {
        items.push(Item::Row(Row {
            label: t.says("No windows open", "열린 창 없음"),
            ..Row::default()
        }));
    }
    Item::Menu(
        Row {
            label: t.says("Windows", "창"),
            ..Row::default()
        },
        items,
    )
}

fn do_not_disturb(paused_until: u64, now: u64, t: Tongue) -> Item {
    let off = paused_until <= now;
    let always = paused_until == u64::MAX;
    let trailing = match (off, always) {
        (true, _) => Words::default(),
        (false, true) => t.says("On", "켜짐"),
        (false, false) => i64::try_from(paused_until)
            .map(|until| {
                let at = crate::clock::time_of_day(until);
                t.says(format!("until {at}"), format!("{at}까지"))
            })
            .unwrap_or_default(),
    };
    let choice = |label: Words, pausing: Pausing, checked: bool| {
        Item::Row(Row {
            checked,
            ..row(label, Pick::Pause(pausing))
        })
    };
    Item::Menu(
        Row {
            label: t.says("Do Not Disturb", "방해 금지"),
            trailing,
            ..Row::default()
        },
        vec![
            choice(t.says("Off", "끄기"), Pausing::Resume, off),
            choice(t.says("For 1 hour", "1시간 동안"), Pausing::Hour, false),
            choice(
                t.says("Until tomorrow morning", "내일 아침까지"),
                Pausing::Morning,
                false,
            ),
            choice(
                t.says("Until I turn it off", "내가 끌 때까지"),
                Pausing::Always,
                always,
            ),
        ],
    )
}

pub(crate) fn picked(pick: Pick, tray: &Entity<Tray>, windows: &Entity<Windows>, cx: &mut App) {
    use ducktape_host::session::NetworkAction;
    let net = tray.read(cx).net.clone();
    match pick {
        Pick::Opening => tray.update(cx, |tray, cx| tray.follow(cx)),
        Pick::Open => windows.update(cx, |windows, cx| windows.raise_console(cx)),
        Pick::Quit => windows.update(cx, |windows, cx| windows.quit(cx)),
        Pick::Switch(url) => windows.update(cx, |windows, cx| {
            windows.act(NetworkAction::Switch(url), &net.session, cx)
        }),
        Pick::AddNetwork => windows.update(cx, |windows, cx| {
            windows.act(NetworkAction::Add, &net.session, cx)
        }),
        Pick::ManageNetworks => windows.update(cx, |windows, cx| {
            windows.act(NetworkAction::Manage, &net.session, cx)
        }),
        Pick::Account => windows.update(cx, |windows, cx| windows.show_account(cx)),
        Pick::Settings => windows.update(cx, |windows, cx| windows.open_settings(None, cx)),
        Pick::Lock => net.account.update(cx, |account, cx| account.lock(cx)),
        Pick::Spotlight => windows.update(cx, |windows, cx| {
            windows.show_spotlight(windows.front(), cx)
        }),
        Pick::Window(key) => windows.update(cx, |windows, cx| windows.raise(WindowKey(key), cx)),
        Pick::Notifications => windows.update(cx, |windows, cx| windows.show_notifications(cx)),
        Pick::Row(id) => {
            let entry = net
                .notifications
                .update(cx, |notifications, cx| notifications.open(id, cx));
            if let Some(entry) = entry {
                windows.update(cx, |windows, cx| {
                    windows.open_notice(&net, &entry, None, cx)
                });
            }
        }
        Pick::Pause(pausing) => {
            crate::runtime::notify::pause(pausing.until(crate::runtime::notify::wall()));
            tray.update(cx, |tray, cx| tray.follow(cx));
        }
    }
}

pub(crate) fn launcher_shortcut_refused(chord: &str) -> Option<ducktape_host::locale::Phrase> {
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    let refused = shortcut::parse(chord).is_err();
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    let refused = false;
    refused.then(|| {
        ducktape_host::locale::phrase(
            format!("{chord} is not a key the launcher can take: try one like Ctrl+Alt+Space."),
            format!(
                "{chord}은(는) 런처 단축키로 쓸 수 없습니다. Ctrl+Alt+Space 같은 키를 써 보세요."
            ),
        )
    })
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn unheld(chord: &str) -> ducktape_host::locale::Phrase {
    ducktape_host::locale::phrase(
        format!(
            "This computer did not give Ducktape the key {chord}, so it does not open the launcher. Choose another in Settings, Appearance."
        ),
        format!(
            "이 컴퓨터가 Ducktape에 {chord} 키를 내주지 않아 런처를 열지 못합니다. 설정의 모양에서 다른 키로 바꿔 주세요."
        ),
    )
}

#[derive(Default)]
pub(crate) struct Machine {
    #[cfg(target_os = "macos")]
    native: Option<native::StatusItem>,
    #[cfg(target_os = "linux")]
    linux: Option<linux::StatusItem>,
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    shortcut: Option<shortcut::Shortcut>,
    #[cfg(target_os = "macos")]
    docked: Option<bool>,
}

pub struct Tray {
    snapshot: Option<Snapshot>,
    #[cfg_attr(not(any(target_os = "macos", target_os = "linux")), allow(dead_code))]
    machine: Machine,
    net: Net,
    windows: Entity<Windows>,
    prefs: Entity<Slice<Prefs>>,
    known: Entity<Known>,
    #[cfg_attr(not(any(target_os = "macos", target_os = "linux")), allow(dead_code))]
    toast: Entity<ducktape_host::session::Toast>,
    named: bool,
    _follows: [Subscription; 3],
    _windows: Subscription,
    _prefs: Subscription,
    _known: Subscription,
    _languages: Subscription,
}

fn follows(net: &Net, cx: &mut Context<Tray>) -> [Subscription; 3] {
    [
        cx.observe(&net.session, |tray: &mut Tray, _, cx| tray.follow(cx)),
        cx.observe(&net.account, |tray: &mut Tray, _, cx| tray.follow(cx)),
        cx.observe(&net.notifications, |tray: &mut Tray, _, cx| tray.follow(cx)),
    ]
}

pub(crate) fn init(app: &Entities, cx: &mut App) -> (Entity<Tray>, UnboundedReceiver<String>) {
    let (send, receive) = unbounded();
    crate::runtime::notify::restore_pause();
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    let shortcut = match shortcut::Shortcut::new(send.clone()) {
        Ok(shortcut) => Some(shortcut),
        Err(error) => {
            tracing::warn!(target:"ducktape::app",reason="shortcut_init_failed",%error,"the Spotlight shortcut is unavailable");
            None
        }
    };
    #[cfg(target_os = "linux")]
    let linux = Some(linux::StatusItem::new(send.clone()));
    #[cfg(target_os = "macos")]
    let native = match native::StatusItem::new(send) {
        Ok(tray) => Some(tray),
        Err(error) => {
            tracing::warn!(target:"ducktape::app",reason="tray_init_failed",%error,"native status item unavailable");
            None
        }
    };
    #[cfg(not(target_os = "macos"))]
    drop(send);
    let machine = Machine {
        #[cfg(target_os = "macos")]
        native,
        #[cfg(target_os = "linux")]
        linux,
        #[cfg(any(target_os = "macos", target_os = "linux"))]
        shortcut,
        #[cfg(target_os = "macos")]
        docked: None,
    };
    (cx.new(|cx| Tray::new(app, machine, cx)), receive)
}

impl Tray {
    pub(crate) fn new(app: &Entities, machine: Machine, cx: &mut Context<Self>) -> Self {
        let net = app.windows.read(cx).home().clone();
        let mut tray = Self {
            snapshot: None,
            machine,
            _follows: follows(&net, cx),
            net,
            windows: app.windows.clone(),
            prefs: app.prefs.clone(),
            known: app.known.clone(),
            toast: app.toast.clone(),
            named: !crate::backend::config_is_default(),
            _windows: cx.observe(&app.windows, |tray: &mut Tray, windows, cx| {
                tray.console_moved(&windows, cx)
            }),
            _prefs: cx.observe(&app.prefs, |tray: &mut Tray, _, cx| tray.follow(cx)),
            _known: cx.observe(&app.known, |tray: &mut Tray, _, cx| tray.follow(cx)),
            _languages: cx.observe_global::<ducktape_host::locale::Languages>(
                |tray: &mut Tray, cx| tray.follow(cx),
            ),
        };
        tray.follow(cx);
        tray
    }

    fn console_moved(&mut self, windows: &Entity<Windows>, cx: &mut Context<Self>) {
        let home = windows.read(cx).home().clone();
        if home != self.net {
            self._follows = follows(&home, cx);
            self.net = home;
        }
        self.follow(cx);
    }

    pub(crate) fn follow(&mut self, cx: &mut Context<Self>) {
        crate::perf::count(crate::perf::Key::Shell, "tray.builds", 1);
        let notifications = self.net.notifications.read(cx);
        let entries = notifications.rows_where(|entry| !entry.read || entry.waiting);
        let paused_until = notifications.center().lock().paused_until;
        let prefs = self.prefs.read(cx).get();
        let headless = prefs.layout_or_default() == crate::backend::Layout::Headless;
        let held_shortcut =
            crate::shell::launcher_shortcut::held(prefs.launcher_shortcut.as_deref())
                .filter(|_| headless)
                .map(str::to_owned);
        let listed = self.windows.read(cx).titled(cx);
        let next = Snapshot::of(&Seen {
            session: self.net.session.read(cx).get(),
            known: self.known.read(cx).get(),
            account: self.net.account.read(cx).get(),
            entries: &entries,
            paused_until,
            now: crate::runtime::notify::wall(),
            named: self.named,
            headless,
            windows: &listed,
            tongue: Tongue::of(cx),
        });
        self.sync(next);
        self.hold_shortcut(held_shortcut.as_deref(), cx);
        #[cfg(target_os = "macos")]
        self.dock(headless, cx);
    }

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    fn hold_shortcut(&mut self, chord: Option<&str>, cx: &mut Context<Self>) {
        let held = (self.machine.shortcut.as_mut()).map(|shortcut| shortcut.hold(chord));
        let Some(Err(error)) = held else {
            return;
        };
        tracing::warn!(target:"ducktape::app",reason="shortcut_failed",%error,"the Spotlight shortcut was not held");
        if let Some(chord) = chord {
            let said = unheld(chord);
            self.toast.update(cx, |toast, cx| toast.failed(said, cx))
        }
    }

    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    fn hold_shortcut(&mut self, _: Option<&str>, _: &mut Context<Self>) {}

    #[cfg(target_os = "macos")]
    fn dock(&mut self, headless: bool, cx: &App) {
        let shown = !headless || !self.windows.read(cx).by_window().is_empty();
        if self.machine.docked != Some(shown) {
            native::dock(shown);
            self.machine.docked = Some(shown);
        }
    }

    #[cfg(test)]
    pub(crate) fn items(&self) -> &[Item] {
        self.snapshot.as_ref().map_or(&[], |shown| &shown.items)
    }

    fn sync(&mut self, next: Snapshot) {
        if self.snapshot.as_ref() == Some(&next) {
            return;
        }
        #[cfg(target_os = "macos")]
        if let Some(native) = &mut self.machine.native
            && let Err(error) = native.sync(self.snapshot.as_ref(), &next)
        {
            tracing::warn!(target:"ducktape::app",reason="tray_update_failed",%error,"native status item update refused");
            return;
        }
        #[cfg(target_os = "linux")]
        if let Some(linux) = &self.machine.linux {
            linux.sync(&next);
        }
        self.snapshot = Some(next);
    }
}
