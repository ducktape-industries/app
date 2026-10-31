//! The status item (macOS): a switch for notifications, the network, what needs you (a ringing
//! call, the asks and review requests waiting longest), what's new and unread, DMs and mentions by
//! who and where, Open, Pause for and Quit. Elsewhere a no-op that still answers the shell.

use crate::runtime::notify::Entry;
use crate::shell::entities::{Chain, Entities, Net, SessionState, Windows};
use ducktape_host::session::Link;
use futures::channel::mpsc::{UnboundedReceiver, unbounded};
use gpui_kit::{App, AppContext as _, Context, Entity, Subscription};
use std::cmp::Reverse;

#[cfg(target_os = "macos")]
mod native;
#[cfg(test)]
mod tests;

const SHOWN: usize = 3;
const NAMED: usize = 3;
const MESSAGES: &str = "chat";
const WIDTH: usize = 48;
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
    Open,
    Quit,
    Switch(String),
    Answer { row: u64, answer: usize },
    Row(u64),
    Notifications,
    Pause(Pausing),
}

impl Pick {
    #[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
    pub(crate) fn id(&self) -> String {
        match self {
            Pick::Open => "open".into(),
            Pick::Quit => "quit".into(),
            Pick::Switch(url) => format!("switch/{url}"),
            Pick::Answer { row, answer } => format!("answer/{row}/{answer}"),
            Pick::Row(row) => format!("row/{row}"),
            Pick::Notifications => "notifications".into(),
            Pick::Pause(pausing) => format!("pause/{}", pausing.word()),
        }
    }

    pub(crate) fn of(id: &str) -> Option<Self> {
        let (kind, rest) = id.split_once('/').unwrap_or((id, ""));
        match kind {
            "open" => Some(Pick::Open),
            "quit" => Some(Pick::Quit),
            "notifications" => Some(Pick::Notifications),
            "switch" => Some(Pick::Switch(rest.to_owned())),
            "row" => rest.parse().ok().map(Pick::Row),
            "answer" => {
                let (row, answer) = rest.split_once('/')?;
                Some(Pick::Answer {
                    row: row.parse().ok()?,
                    answer: answer.parse().ok()?,
                })
            }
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
    pub(crate) label: String,
    pub(crate) detail: String,
    pub(crate) symbol: &'static str,
    pub(crate) trailing: String,
    pub(crate) key: &'static str,
    pub(crate) pick: Option<Pick>,
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Item {
    Switch {
        label: String,
        detail: String,
        on: bool,
    },
    Header(String),
    Row(Row),
    Menu(Row, Vec<Item>),
    Field {
        placeholder: String,
        pick: Pick,
    },
    Line,
}

fn row(label: impl Into<String>, pick: Pick) -> Row {
    Row {
        label: label.into(),
        pick: Some(pick),
        ..Row::default()
    }
}

fn said(label: impl Into<String>) -> Item {
    Item::Row(Row {
        label: label.into(),
        ..Row::default()
    })
}

fn clip(text: &str) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match line.chars().count() > WIDTH {
        true => format!("{}…", line.chars().take(WIDTH - 1).collect::<String>()),
        false => line,
    }
}

fn wrapped(text: &str) -> Vec<Item> {
    let mut lines: Vec<String> = Vec::new();
    for word in text.split_whitespace() {
        match lines.last_mut() {
            Some(line) if line.chars().count() + 1 + word.chars().count() <= WIDTH => {
                line.push(' ');
                line.push_str(word);
            }
            _ => lines.push(word.to_owned()),
        }
    }
    lines.into_iter().map(said).collect()
}

pub(crate) struct Seen<'a> {
    pub(crate) session: &'a SessionState,
    pub(crate) chain: &'a Chain,
    pub(crate) entries: &'a [Entry],
    pub(crate) unread: usize,
    pub(crate) paused_until: u64,
    pub(crate) now: i64,
    pub(crate) named: bool,
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Snapshot {
    pub(crate) connected: bool,
    pub(crate) tooltip: String,
    pub(crate) title: Option<String>,
    pub(crate) items: Vec<Item>,
}

impl Snapshot {
    pub(crate) fn of(seen: &Seen) -> Self {
        let session = seen.session;
        let network = match session.network.is_empty() {
            true => "No network".to_owned(),
            false => session.network.clone(),
        };
        let status = match (session.connecting, session.connected, &session.link) {
            (true, _, _) => format!("Reaching {}…", session.reaching),
            (false, false, _) => "Not connected".into(),
            (false, true, Link::Reconnecting) => "Reconnecting…".into(),
            (false, true, Link::Disconnected(_)) => "Disconnected".into(),
            (false, true, Link::Connected) => format!("block {}", seen.chain.height),
        };
        let now = u64::try_from(seen.now).unwrap_or(0);
        let mut items = vec![
            switch(seen.paused_until, now),
            Item::Line,
            network_row(&network, &status, session),
            Item::Line,
        ];
        items.extend(needs_you(seen));
        items.extend(news(seen));
        items.push(Item::Row(Row {
            key: "o",
            ..row("Open Ducktape", Pick::Open)
        }));
        items.push(Item::Menu(
            Row {
                label: "Pause for".into(),
                ..Row::default()
            },
            vec![
                Item::Row(row("1 hour", Pick::Pause(Pausing::Hour))),
                Item::Row(row("Until tomorrow morning", Pick::Pause(Pausing::Morning))),
            ],
        ));
        items.push(Item::Line);
        items.push(Item::Row(Row {
            key: "q",
            ..row("Quit Ducktape", Pick::Quit)
        }));
        Self {
            connected: session.connected,
            tooltip: format!("{network} — {status}"),
            title: seen.named.then_some(network),
            items,
        }
    }
}

fn switch(paused_until: u64, now: u64) -> Item {
    let detail = match paused_until {
        until if until <= now => "Notifications on".to_owned(),
        u64::MAX => "Notifications off".to_owned(),
        until => match i64::try_from(until) {
            Ok(until) => format!(
                "Notifications paused until {}",
                crate::clock::time_of_day(until)
            ),
            Err(_) => "Notifications off".to_owned(),
        },
    };
    Item::Switch {
        label: "Ducktape".into(),
        detail,
        on: paused_until <= now,
    }
}

fn network_row(network: &str, status: &str, session: &SessionState) -> Item {
    let mut items: Vec<Item> = session
        .recent_endpoints
        .iter()
        .map(|entry| match entry.url == session.connected_rpc {
            true => said(format!("✓ {}", entry.label())),
            false => Item::Row(row(entry.label(), Pick::Switch(entry.url.clone()))),
        })
        .collect();
    if items.is_empty() {
        items.push(said("No networks yet"));
    }
    Item::Menu(
        Row {
            label: network.to_owned(),
            detail: status.to_owned(),
            symbol: "network",
            ..Row::default()
        },
        items,
    )
}

fn needs_you(seen: &Seen) -> Vec<Item> {
    let now = u64::try_from(seen.now).unwrap_or(0);
    let mut ringing: Vec<&Entry> = seen
        .entries
        .iter()
        .filter(|entry| !entry.read && entry.ring_until > now)
        .collect();
    ringing.sort_by_key(|entry| Reverse((entry.at, entry.id)));
    let mut waiting: Vec<&Entry> = seen.entries.iter().filter(|entry| entry.waiting).collect();
    waiting.sort_by_key(|entry| (entry.at, entry.id));
    let mut rows = ringing
        .into_iter()
        .map(|entry| call(entry, seen.now))
        .chain(waiting.into_iter().map(|entry| waits(entry, seen.now)))
        .peekable();
    if rows.peek().is_none() {
        return Vec::new();
    }
    let mut items = vec![Item::Header("Needs you".into())];
    items.extend(rows.by_ref().take(SHOWN));
    let rest: Vec<Item> = rows.collect();
    if !rest.is_empty() {
        items.push(Item::Menu(
            Row {
                label: format!("{} more", rest.len()),
                ..Row::default()
            },
            rest,
        ));
    }
    items.push(Item::Line);
    items
}

fn call(entry: &Entry, now: i64) -> Item {
    let age = crate::clock::compact_notification_age(entry.at, now);
    let detail = match entry.body.trim().is_empty() {
        true => age,
        false => clip(&format!("{} · {age}", entry.body)),
    };
    Item::Row(Row {
        detail,
        symbol: "phone.fill",
        ..row(clip(&entry.title), Pick::Row(entry.id))
    })
}

fn waits(entry: &Entry, now: i64) -> Item {
    let age = crate::clock::compact_notification_age(entry.at, now);
    let head = Row {
        detail: clip(&format!("{} · {age}", entry.title)),
        ..row(clip(&entry.body), Pick::Row(entry.id))
    };
    if entry.answers.is_empty() {
        return Item::Row(Row {
            symbol: "exclamationmark.bubble",
            ..head
        });
    }
    let mut items = vec![said(entry.title.clone())];
    items.extend(wrapped(&entry.body));
    items.push(Item::Line);
    for (answer, offered) in entry.answers.iter().enumerate() {
        let pick = Pick::Answer {
            row: entry.id,
            answer,
        };
        items.push(match offered.typed {
            true => Item::Field {
                placeholder: offered.label.clone(),
                pick,
            },
            false => Item::Row(row(offered.label.clone(), pick)),
        });
    }
    items.push(Item::Line);
    items.push(Item::Row(row("Open thread", Pick::Row(entry.id))));
    Item::Menu(
        Row {
            symbol: "questionmark.bubble",
            pick: None,
            ..head
        },
        items,
    )
}

fn news(seen: &Seen) -> Vec<Item> {
    let message = |entry: &Entry| entry.program == MESSAGES && !entry.attention;
    let mut latest: Vec<&Entry> = seen
        .entries
        .iter()
        .filter(|entry| !entry.read && !entry.waiting && entry.ring_until == 0 && !message(entry))
        .collect();
    latest.sort_by_key(|entry| (!entry.attention, Reverse((entry.at, entry.id))));
    let mut rows: Vec<Item> = latest
        .into_iter()
        .take(SHOWN)
        .map(|entry| {
            Item::Row(Row {
                trailing: crate::clock::compact_notification_age(entry.at, seen.now),
                ..row(clip(&entry.title), Pick::Row(entry.id))
            })
        })
        .collect();
    let messages: Vec<&Entry> = seen
        .entries
        .iter()
        .filter(|entry| !entry.read && message(entry))
        .collect();
    rows.extend(places(&messages, '@', "DMs from", "bubble.left"));
    rows.extend(places(&messages, '#', "Mentions in", "at"));
    let mut items = Vec::new();
    if !rows.is_empty() {
        items.push(Item::Header("New".into()));
        items.extend(rows);
    }
    items.push(Item::Row(row(
        match seen.unread {
            0 => "All notifications…".to_owned(),
            unread => format!("All notifications ({unread})…"),
        },
        Pick::Notifications,
    )));
    items.push(Item::Line);
    items
}

fn places(messages: &[&Entry], sigil: char, lead: &str, symbol: &'static str) -> Option<Item> {
    let mut newest: Vec<&Entry> = messages
        .iter()
        .copied()
        .filter(|entry| entry.tag.starts_with(sigil))
        .collect();
    newest.sort_by_key(|entry| Reverse((entry.at, entry.id)));
    let mut places: Vec<&Entry> = Vec::new();
    for entry in newest {
        if !places.iter().any(|place| place.tag == entry.tag) {
            places.push(entry);
        }
    }
    if places.is_empty() {
        return None;
    }
    let name = |entry: &Entry| entry.tag.trim_start_matches('@').to_owned();
    let mut label = format!(
        "{lead} {}",
        places
            .iter()
            .take(NAMED)
            .map(|entry| name(entry))
            .collect::<Vec<_>>()
            .join(", ")
    );
    if places.len() > NAMED {
        label.push_str(&format!(" and {} more", places.len() - NAMED));
    }
    let items = places
        .iter()
        .map(|entry| {
            Item::Row(Row {
                detail: clip(&format!("{}: {}", entry.title, entry.body)),
                ..row(name(entry), Pick::Row(entry.id))
            })
        })
        .collect();
    Some(Item::Menu(
        Row {
            label,
            symbol,
            ..Row::default()
        },
        items,
    ))
}

fn row_of(net: &Net, id: u64, cx: &App) -> Option<Entry> {
    let entries = net.notifications.read(cx).entries();
    entries.into_iter().find(|entry| entry.id == id)
}

pub(crate) fn picked(
    pick: Pick,
    words: String,
    tray: &Entity<Tray>,
    windows: &Entity<Windows>,
    cx: &mut App,
) {
    let net = tray.read(cx).net.clone();
    match pick {
        Pick::Open => windows.update(cx, |windows, cx| windows.raise_console(cx)),
        Pick::Quit => windows.update(cx, |windows, cx| windows.quit(cx)),
        Pick::Switch(url) => windows.update(cx, |windows, cx| windows.switch(url, cx)),
        Pick::Notifications => windows.update(cx, |windows, cx| windows.show_notifications(cx)),
        Pick::Row(id) => {
            let entry = net
                .notifications
                .update(cx, |notifications, cx| notifications.open(id, cx));
            if let Some(entry) = entry {
                windows.update(cx, |windows, cx| windows.open_notice(&entry, cx));
            }
        }
        Pick::Answer { row, answer } => {
            let Some(entry) = row_of(&net, row, cx) else {
                return;
            };
            let Some(offered) = entry.answers.get(answer) else {
                return;
            };
            if offered.typed && words.trim().is_empty() {
                return;
            }
            let key = offered.key.clone();
            windows.update(cx, |windows, cx| {
                windows.answer_notice(&entry, key, words, cx)
            });
        }
        Pick::Pause(pausing) => {
            crate::runtime::notify::pause(pausing.until(crate::runtime::notify::wall()));
            tray.update(cx, |tray, cx| tray.follow(cx));
        }
    }
}

pub struct Tray {
    snapshot: Option<Snapshot>,
    #[cfg(target_os = "macos")]
    native: Option<native::StatusItem>,
    net: Net,
    named: bool,
    _follows: [Subscription; 3],
    _windows: Subscription,
}

fn follows(net: &Net, cx: &mut Context<Tray>) -> [Subscription; 3] {
    [
        cx.observe(&net.session, |tray: &mut Tray, _, cx| tray.follow(cx)),
        cx.observe(&net.chain, |tray: &mut Tray, _, cx| tray.follow(cx)),
        cx.observe(&net.notifications, |tray: &mut Tray, _, cx| tray.follow(cx)),
    ]
}

pub(crate) fn init(
    app: &Entities,
    cx: &mut App,
) -> (Entity<Tray>, UnboundedReceiver<(String, String)>) {
    let (send, receive) = unbounded();
    crate::runtime::notify::restore_pause();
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
    let net = app.windows.read(cx).home().clone();
    let tray = cx.new(|cx| {
        let mut tray = Tray {
            snapshot: None,
            #[cfg(target_os = "macos")]
            native,
            _follows: follows(&net, cx),
            net,
            named: !crate::backend::config_is_default(),
            _windows: cx.observe(&app.windows, |tray: &mut Tray, windows, cx| {
                tray.console_moved(&windows, cx)
            }),
        };
        tray.follow(cx);
        tray
    });
    (tray, receive)
}

impl Tray {
    fn console_moved(&mut self, windows: &Entity<Windows>, cx: &mut Context<Self>) {
        let home = windows.read(cx).home().clone();
        if home == self.net {
            return;
        }
        self._follows = follows(&home, cx);
        self.net = home;
        self.follow(cx);
    }

    pub(crate) fn follow(&mut self, cx: &mut Context<Self>) {
        let notifications = self.net.notifications.read(cx);
        let entries = notifications.entries();
        let paused_until = notifications.center().lock().paused_until;
        let next = Snapshot::of(&Seen {
            session: self.net.session.read(cx).get(),
            chain: self.net.chain.read(cx),
            entries: &entries,
            unread: notifications.unread(),
            paused_until,
            now: crate::runtime::notify::wall(),
            named: self.named,
        });
        self.sync(next);
    }

    fn sync(&mut self, next: Snapshot) {
        if self.snapshot.as_ref() == Some(&next) {
            return;
        }
        #[cfg(target_os = "macos")]
        if let Some(native) = &mut self.native
            && let Err(error) = native.sync(self.snapshot.as_ref(), &next)
        {
            tracing::warn!(target:"ducktape::app",reason="tray_update_failed",%error,"native status item update refused");
            return;
        }
        self.snapshot = Some(next);
    }
}
