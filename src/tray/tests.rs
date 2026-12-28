use super::*;
use crate::shell::entities::{AccountState, SessionState};

fn entry(id: u64, program: &str, tag: &str, at: i64) -> Entry {
    Entry {
        id,
        program: program.into(),
        title: format!("row {id}"),
        body: format!("body {id}"),
        tag: tag.into(),
        at,
        count: 1,
        ..Entry::default()
    }
}

fn asked(id: u64, at: i64) -> Entry {
    Entry {
        title: "chief asks you in #j-779".into(),
        body: format!("Merge #{id} now?"),
        attention: true,
        waiting: true,
        ..entry(id, "chat", &format!("ask/r/{id}"), at)
    }
}

fn ringing(id: u64, at: i64, until: u64) -> Entry {
    Entry {
        title: "orthory is calling".into(),
        body: "Huddle".into(),
        rings: true,
        until,
        ..entry(id, "chat", &format!("call/{id}"), at)
    }
}

fn said_in(id: u64, item: &str, at: i64) -> Entry {
    Entry {
        title: "kevin".into(),
        body: format!("message {id}"),
        item: item.into(),
        item_title: format!("Room {item}"),
        ..entry(id, "chat", &format!("message/{id}"), at)
    }
}

fn snapshot_as(account: &AccountState, entries: &[Entry], paused_until: u64, now: i64) -> Snapshot {
    let session = SessionState {
        network: "dognet".into(),
        ..SessionState::default()
    };
    let entries: Vec<Arc<Entry>> = entries.iter().cloned().map(Arc::new).collect();
    Snapshot::of(&Seen {
        session: &session,
        known: &crate::shell::entities::KnownState::default(),
        account,
        entries: &entries,
        paused_until,
        now,
        named: false,
        headless: false,
        windows: &[],
        tongue: ducktape_host::locale::Tongue::English,
    })
}

fn snapshot(entries: &[Entry], paused_until: u64, now: i64) -> Snapshot {
    snapshot_as(&AccountState::default(), entries, paused_until, now)
}

fn label(item: &Item) -> &str {
    match item {
        Item::Row(row) | Item::Menu(row, _) => &row.label,
        Item::Header(title) => title,
        Item::Line => "—",
    }
}

fn labels(items: &[Item]) -> Vec<&str> {
    items.iter().map(label).collect()
}

fn picked<'a>(items: &'a [Item], wanted: &str) -> &'a Item {
    items
        .iter()
        .find(|item| label(item) == wanted)
        .expect(wanted)
}

fn after<'a>(items: &'a [Item], head: &str, rows: usize) -> Vec<&'a str> {
    let shown = labels(items);
    let at = shown.iter().position(|label| *label == head).expect(head);
    shown[at + 1..at + 1 + rows].to_vec()
}

fn row_of<'a>(items: &'a [Item], wanted: &str) -> &'a Row {
    match picked(items, wanted) {
        Item::Row(row) => row,
        other => panic!("{wanted} is not a plain row: {other:?}"),
    }
}

#[test]
fn every_pick_reads_back_from_its_id() {
    for pick in [
        Pick::Opening,
        Pick::Open,
        Pick::Quit,
        Pick::Switch("https://node.example/x".into()),
        Pick::AddNetwork,
        Pick::ManageNetworks,
        Pick::Account,
        Pick::Settings,
        Pick::Lock,
        Pick::Spotlight,
        Pick::Window(4),
        Pick::Row(9),
        Pick::Notifications,
        Pick::Pause(Pausing::Hour),
        Pick::Pause(Pausing::Morning),
        Pick::Pause(Pausing::Always),
        Pick::Pause(Pausing::Resume),
    ] {
        assert_eq!(Pick::of(&pick.id()), Some(pick));
    }
    assert_eq!(Pick::of("appearance/dark"), None);
}

#[test]
fn needs_you_shows_a_ringing_call_then_the_three_waiting_longest_one_line_each() {
    let entries: Vec<Entry> = [(1, 50), (2, 10), (3, 40), (4, 20), (5, 30)]
        .map(|(id, at)| asked(id, at))
        .into_iter()
        .chain([ringing(7, 60, 200), entry(6, "forge", "", 5)])
        .collect();
    let menu = snapshot(&entries, 0, 100);
    assert_eq!(
        after(&menu.items, "Needs you", 5),
        [
            "orthory is calling",
            "Merge #2 now?",
            "Merge #4 now?",
            "3 more…",
            "—"
        ]
    );
    assert_eq!(
        row_of(&menu.items, "3 more…").pick,
        Some(Pick::Notifications)
    );
    let ask = row_of(&menu.items, "Merge #2 now?");
    assert_eq!(ask.pick, Some(Pick::Row(2)), "an ask opens its thread");
    assert_eq!(ask.tip, "chief asks you in #j-779: Merge #2 now?");
    assert_eq!(ask.trailing, "1m");
    let call = row_of(&menu.items, "orthory is calling");
    assert_eq!(call.tip, "orthory is calling: Huddle");
}

#[test]
fn a_call_leaves_the_menu_once_its_ring_is_over() {
    let entries = [ringing(7, 60, 200)];
    let over = labels(&snapshot(&entries, 0, 300).items).join("|");
    assert!(!over.contains("Needs you"), "{over}");
    assert!(!over.contains("orthory is calling"), "{over}");
    let answered = [Entry {
        read: true,
        ..ringing(7, 60, 200)
    }];
    assert!(!labels(&snapshot(&answered, 0, 100).items).contains(&"Needs you"));
}

#[test]
fn a_call_with_no_until_stays_in_the_menu_until_it_is_read_or_declined() {
    let needs_you = |call: Entry| {
        labels(&snapshot(&[call], 0, 1_000_000).items).contains(&"orthory is calling")
    };
    let standing = ringing(7, 60, 0);
    assert!(needs_you(standing.clone()));
    let read = Entry {
        read: true,
        ..standing.clone()
    };
    assert!(!needs_you(read));
    let declined = Entry {
        rings: false,
        read: true,
        ..standing
    };
    assert!(!needs_you(declined));
}

#[test]
fn unread_names_each_item_once_newest_first() {
    let entries = [
        said_in(1, "j-738", 10),
        said_in(2, "engineering", 20),
        said_in(3, "engineering", 30),
        Entry {
            count: 2,
            ..said_in(4, "dm-kevin", 40)
        },
        said_in(5, "dm-kevin", 50),
        entry(6, "forge", "", 45),
        said_in(7, "quiet", 5),
        Entry {
            read: true,
            ..said_in(8, "read", 60)
        },
    ];
    let menu = snapshot(&entries, 0, 100);
    assert_eq!(
        after(&menu.items, "Unread", 5),
        [
            "Room dm-kevin",
            "row 6",
            "Room engineering",
            "Room j-738",
            "All notifications…"
        ]
    );
    let kevin = row_of(&menu.items, "Room dm-kevin");
    assert_eq!(kevin.trailing, "3");
    assert_eq!(kevin.pick, Some(Pick::Row(5)), "the place opens its newest");
    assert_eq!(kevin.tip, "kevin: message 5");
    assert_eq!(row_of(&menu.items, "Room engineering").trailing, "2");
}

#[test]
fn nothing_unread_leaves_only_all_notifications() {
    let menu = snapshot(&[], 0, 100);
    let shown = labels(&menu.items);
    assert!(!shown.contains(&"Unread"));
    assert!(!shown.contains(&"Needs you"));
    assert!(shown.contains(&"All notifications…"));
}

#[test]
fn a_long_label_is_clipped_to_one_line() {
    let long = Entry {
        title: "someone".into(),
        body: "a question that runs on well past the width of any status menu row".into(),
        attention: true,
        waiting: true,
        ..entry(1, "chat", "ask/r/1", 10)
    };
    let menu = snapshot(&[long], 0, 100);
    let shown = after(&menu.items, "Needs you", 1)[0];
    assert_eq!(shown.chars().count(), WIDTH);
    assert!(shown.ends_with('…'));
}

#[test]
fn do_not_disturb_checks_the_pause() {
    let checked = |paused_until: u64| -> (String, Vec<String>) {
        let menu = snapshot(&[], paused_until, 100);
        let Item::Menu(head, choices) = picked(&menu.items, "Do Not Disturb") else {
            panic!("a menu")
        };
        let on = choices
            .iter()
            .filter_map(|choice| match choice {
                Item::Row(row) if row.checked => Some(row.label.to_string()),
                _ => None,
            })
            .collect();
        (head.trailing.to_string(), on)
    };
    assert_eq!(checked(0), (String::new(), vec!["Off".to_owned()]));
    assert_eq!(
        checked(u64::MAX),
        ("On".to_owned(), vec!["Until I turn it off".to_owned()])
    );
    let (trailing, on) = checked(5_000);
    assert!(trailing.starts_with("until "), "{trailing}");
    assert!(on.is_empty());
}

#[test]
fn the_first_row_is_you_on_your_network_and_holds_the_account() {
    let eddy = AccountState {
        account: Some(Some((18, "eddy".into()))),
        key: ducktape_host::backend::KeySeat::Open("ab".into()),
        ..AccountState::default()
    };
    let menu = snapshot_as(&eddy, &[], 0, 100);
    let Item::Menu(head, inside) = &menu.items[0] else {
        panic!("a menu")
    };
    assert_eq!(head.label, "eddy · dognet — Not connected");
    assert_eq!(
        labels(inside),
        [
            "Networks",
            "Add a network…",
            "Manage networks…",
            "—",
            "Account…",
            "Settings…",
            "Lock"
        ]
    );
    let locked = snapshot(&[], 0, 100);
    let Item::Menu(head, inside) = &locked.items[0] else {
        panic!("a menu")
    };
    assert_eq!(head.label, "dognet — Not connected");
    assert!(!labels(inside).contains(&"Lock"));
    assert!(!labels(inside).contains(&"Account…"));
}

#[test]
fn headless_offers_open_and_the_open_windows_beside_open_ducktape() {
    let session = SessionState {
        network: "dognet".into(),
        ..SessionState::default()
    };
    let windows = [(4, Words::as_is("Chat"))];
    let menu = Snapshot::of(&Seen {
        session: &session,
        known: &crate::shell::entities::KnownState::default(),
        account: &AccountState::default(),
        entries: &[],
        paused_until: 0,
        now: 100,
        named: false,
        headless: true,
        windows: &windows,
        tongue: ducktape_host::locale::Tongue::English,
    });
    assert_eq!(row_of(&menu.items, "Open Ducktape").pick, Some(Pick::Open));
    assert_eq!(row_of(&menu.items, "Open…").pick, Some(Pick::Spotlight));
    let Item::Menu(_, open) = picked(&menu.items, "Windows") else {
        panic!("a menu")
    };
    assert_eq!(labels(open), ["Chat"]);
    let Item::Row(chat) = &open[0] else {
        panic!("a row")
    };
    assert_eq!(chat.pick, Some(Pick::Window(4)));
}

#[test]
fn the_menu_speaks_korean_once_korean_is_chosen() {
    let session = SessionState::default();
    let menu = Snapshot::of(&Seen {
        session: &session,
        known: &crate::shell::entities::KnownState::default(),
        account: &AccountState::default(),
        entries: &[],
        paused_until: 0,
        now: 100,
        named: false,
        headless: false,
        windows: &[],
        tongue: ducktape_host::locale::Tongue::Korean,
    });
    let shown = labels(&menu.items);
    assert!(shown.contains(&"Ducktape 종료"), "{shown:?}");
    assert!(!shown.contains(&"Quit Ducktape"), "{shown:?}");
    assert_eq!(menu.tooltip, "네트워크 없음 — 연결 안 됨");
}

#[cfg(target_os = "linux")]
#[gpui_kit::test]
fn a_launcher_shortcut_the_computer_does_not_give_is_said(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::AppContext as _;
    let app = cx.update(|cx| {
        gpui_kit::init(cx);
        Entities::for_test(Default::default(), Default::default(), cx)
    });
    app.prefs.update(cx, |prefs, cx| {
        prefs.set_layout(crate::backend::Layout::Headless, cx);
        prefs.set_launcher_shortcut(Some("Ctrl+Nowhere".to_owned()), cx)
    });
    let machine = Machine {
        shortcut: Some(shortcut::Shortcut::portal(unbounded().0)),
        ..Default::default()
    };
    let _tray = cx.update(|cx| cx.new(|cx| Tray::new(&app, machine, cx)));
    let said = app.toast.read_with(cx, |toast, _| {
        toast.standing().of(Tongue::English).to_string()
    });
    assert!(said.contains("Ctrl+Nowhere"), "{said:?}");
}
