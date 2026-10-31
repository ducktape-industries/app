//! The status item (macOS): the network, the asks waiting longest with their answers, the latest
//! notifications, mentions and DMs, Open, Pause notifications and Quit. Elsewhere a no-op that
//! still answers the shell.

use crate::runtime::notify::Entry;
use crate::shell::entities::{Chain, Entities, Net, SessionState, Windows};
use ducktape_host::session::Link;
use futures::channel::mpsc::{UnboundedReceiver, unbounded};
use gpui_kit::{App, AppContext as _, Context, Entity, Subscription};

#[cfg(target_os = "macos")]
mod native;
#[cfg(test)]
mod tests;

const ASKS: usize = 3;
const NOTICES: usize = 3;
const MESSAGES: &str = "chat";
const WIDTH: usize = 60;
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
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Item {
    Row { label: String, pick: Option<Pick> },
    Menu { label: String, items: Vec<Item> },
    Line,
}

fn row(label: impl Into<String>, pick: Pick) -> Item {
    Item::Row {
        label: label.into(),
        pick: Some(pick),
    }
}

fn said(label: impl Into<String>) -> Item {
    Item::Row {
        label: label.into(),
        pick: None,
    }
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
        let mut items = vec![network_row(&network, &status, session), Item::Line];
        items.extend(asks(seen.entries));
        items.extend(notices(seen));
        items.push(row("Open Ducktape", Pick::Open));
        items.push(pause_row(seen.paused_until, seen.now));
        items.push(Item::Line);
        items.push(row("Quit Ducktape", Pick::Quit));
        Self {
            connected: session.connected,
            tooltip: format!("{network} — {status}"),
            title: seen.named.then_some(network),
            items,
        }
    }
}

fn network_row(network: &str, status: &str, session: &SessionState) -> Item {
    let mut items: Vec<Item> = session
        .recent_endpoints
        .iter()
        .map(|entry| match entry.url == session.connected_rpc {
            true => said(format!("✓ {}", entry.label())),
            false => row(entry.label(), Pick::Switch(entry.url.clone())),
        })
        .collect();
    if items.is_empty() {
        items.push(said("No networks yet"));
    }
    Item::Menu {
        label: format!("{network} · {status}"),
        items,
    }
}

fn ask(entry: &Entry) -> Item {
    let who = entry.title.split(" asks you").next().unwrap_or_default();
    let mut items = vec![said(entry.title.clone())];
    items.extend(wrapped(&entry.body));
    items.push(Item::Line);
    for (answer, offered) in entry.answers.iter().enumerate() {
        items.push(row(
            offered.label.clone(),
            Pick::Answer {
                row: entry.id,
                answer,
            },
        ));
    }
    items.push(Item::Line);
    items.push(row("Open thread", Pick::Row(entry.id)));
    Item::Menu {
        label: clip(&format!("{who}: {}", entry.body)),
        items,
    }
}

fn asks(entries: &[Entry]) -> Vec<Item> {
    let mut waiting: Vec<&Entry> = entries.iter().filter(|entry| entry.waiting).collect();
    if waiting.is_empty() {
        return Vec::new();
    }
    waiting.sort_by_key(|entry| (entry.at, entry.id));
    let mut items = vec![said(format!("Asks · {}", waiting.len()))];
    items.extend(waiting.iter().take(ASKS).map(|entry| ask(entry)));
    if waiting.len() > ASKS {
        let rest = waiting[ASKS..].iter().map(|entry| ask(entry)).collect();
        items.push(Item::Menu {
            label: format!("{} more", waiting.len() - ASKS),
            items: rest,
        });
    }
    items.push(Item::Line);
    items
}

fn notices(seen: &Seen) -> Vec<Item> {
    let message = |entry: &&Entry| entry.program == MESSAGES && !entry.attention && !entry.read;
    let mut latest: Vec<&Entry> = seen
        .entries
        .iter()
        .filter(|entry| !entry.waiting && (entry.program != MESSAGES || entry.attention))
        .collect();
    latest.sort_by_key(|entry| (!entry.attention || entry.read, -entry.at));
    let mut items = vec![said("Notifications")];
    for entry in latest.iter().take(NOTICES) {
        let dot = if entry.read { "" } else { "● " };
        let age = crate::clock::compact_notification_age(entry.at, seen.now);
        items.push(row(
            format!("{dot}{}  {age}", clip(&entry.title)),
            Pick::Row(entry.id),
        ));
    }
    let messages: Vec<&Entry> = seen.entries.iter().filter(message).collect();
    if let Some(newest) = messages.iter().max_by_key(|entry| (entry.at, entry.id)) {
        let direct = messages
            .iter()
            .filter(|entry| entry.tag.starts_with('@'))
            .count();
        let said = [(messages.len() - direct, "mention"), (direct, "DM")]
            .into_iter()
            .filter(|(count, _)| *count > 0)
            .map(|(count, word)| format!("{count} {word}{}", if count == 1 { "" } else { "s" }))
            .collect::<Vec<_>>()
            .join(" · ");
        items.push(row(said, Pick::Row(newest.id)));
    }
    items.push(row(
        match seen.unread {
            0 => "All notifications…".to_owned(),
            unread => format!("All notifications ({unread})…"),
        },
        Pick::Notifications,
    ));
    items.push(Item::Line);
    items
}

fn pause_row(paused_until: u64, now: i64) -> Item {
    let paused = paused_until > u64::try_from(now).unwrap_or(0);
    if !paused {
        return Item::Menu {
            label: "Pause notifications".into(),
            items: vec![
                row("For 1 hour", Pick::Pause(Pausing::Hour)),
                row("Until tomorrow morning", Pick::Pause(Pausing::Morning)),
                row("Until I turn them back on", Pick::Pause(Pausing::Always)),
            ],
        };
    }
    let label = match i64::try_from(paused_until) {
        Ok(until) => format!(
            "Notifications paused until {}",
            crate::clock::time_of_day(until)
        ),
        Err(_) => "Notifications paused".to_owned(),
    };
    Item::Menu {
        label,
        items: vec![row("Resume notifications", Pick::Pause(Pausing::Resume))],
    }
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) struct Typing {
    title: String,
    question: String,
    label: String,
}

fn row_of(net: &Net, id: u64, cx: &App) -> Option<Entry> {
    let entries = net.notifications.read(cx).entries();
    entries.into_iter().find(|entry| entry.id == id)
}

pub(crate) fn typing(pick: &Pick, tray: &Entity<Tray>, cx: &App) -> Option<Typing> {
    let Pick::Answer { row, answer } = pick else {
        return None;
    };
    let entry = row_of(&tray.read(cx).net, *row, cx)?;
    let offered = entry.answers.get(*answer).filter(|offered| offered.typed)?;
    Some(Typing {
        title: entry.title.clone(),
        question: entry.body.clone(),
        label: offered.label.clone(),
    })
}

pub(crate) fn typed(typing: &Typing) -> Option<String> {
    #[cfg(target_os = "macos")]
    return native::typed(&typing.title, &typing.question, &typing.label);
    #[cfg(not(target_os = "macos"))]
    return {
        let _ = typing;
        None
    };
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

pub(crate) fn init(app: &Entities, cx: &mut App) -> (Entity<Tray>, UnboundedReceiver<String>) {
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
