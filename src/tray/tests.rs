use super::*;
use crate::shell::entities::{AccountState, SessionState};
use view_wire::methods::NoticeMenuPart;

fn picks(opens: Option<u64>, words: &str) -> NoticeMenuRow {
    NoticeMenuRow {
        opens,
        words: words.into(),
        ..NoticeMenuRow::default()
    }
}

fn menu(parts: Vec<(&str, Vec<NoticeMenuRow>)>) -> NoticeMenu {
    let part = |(title, rows): (&str, _)| NoticeMenuPart {
        title: title.into(),
        rows,
    };
    NoticeMenu {
        parts: parts.into_iter().map(part).collect(),
    }
}

fn snapshot_as(
    account: &AccountState,
    (menu, unread): (&NoticeMenu, usize),
    paused_until: u64,
) -> Snapshot {
    let session = SessionState {
        network: "dognet".into(),
        ..SessionState::default()
    };
    Snapshot::of(&Seen {
        session: &session,
        known: &crate::shell::entities::KnownState::default(),
        account,
        menu,
        unread,
        paused_until,
        now: 100,
        named: false,
        headless: false,
        windows: &[],
        tongue: ducktape_host::locale::Tongue::ENGLISH,
    })
}

fn snapshot(menu: &NoticeMenu, unread: usize) -> Snapshot {
    snapshot_as(&AccountState::default(), (menu, unread), 0)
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
fn the_picked_rows_stand_part_by_part_over_the_way_to_all_of_them() {
    let ask = NoticeMenuRow {
        tip: "chief asks you in #j-779: Merge #2 now?".into(),
        since: Some(40),
        ..picks(Some(2), "Merge #2 now?")
    };
    let room = NoticeMenuRow {
        count: 3,
        ..picks(Some(5), "dm-kevin")
    };
    let parts = vec![
        ("Needs you", vec![ask, picks(None, "3 more…")]),
        ("Unread", vec![room]),
    ];
    let menu = snapshot(&menu(parts), 9);
    assert_eq!(
        after(&menu.items, "Needs you", 7),
        [
            "Merge #2 now?",
            "3 more…",
            "—",
            "Unread",
            "dm-kevin",
            "All notifications…",
            "—"
        ]
    );
    let ask = row_of(&menu.items, "Merge #2 now?");
    assert_eq!(ask.pick, Some(Pick::Row(2)));
    assert_eq!(ask.tip, "chief asks you in #j-779: Merge #2 now?");
    assert_eq!(ask.trailing, "1m", "how long since, as the menu opens");
    let more = row_of(&menu.items, "3 more…");
    assert_eq!(more.pick, Some(Pick::Notifications));
    assert_eq!(more.trailing, "");
    assert_eq!(row_of(&menu.items, "dm-kevin").trailing, "3");
    assert_eq!(row_of(&menu.items, "All notifications…").trailing, "");
}

#[test]
fn an_age_reads_short() {
    let now = crate::clock::local_midnight(1_790_121_600) + 12 * 3_600;
    for (ago, english, korean) in [
        (5, "now", "방금"),
        (14 * 60, "14m", "14분"),
        (2 * 3_600, "2h", "2시간"),
        (20 * 3_600, "Yesterday", "어제"),
        (4 * 86_400, "4d", "4일"),
    ] {
        assert_eq!(age(now - ago, now, Tongue::ENGLISH), english);
        assert_eq!(age(now - ago, now, Tongue::brought("ko")), korean);
    }
}

#[test]
fn a_part_of_no_title_has_no_heading() {
    let parts = vec![
        ("Needs you", vec![picks(Some(1), "Merge now?")]),
        ("", vec![]),
    ];
    let menu = snapshot(&menu(parts), 1);
    assert_eq!(
        after(&menu.items, "Needs you", 3),
        ["Merge now?", "—", "All notifications…"]
    );
}

#[test]
fn where_no_row_is_picked_the_way_to_all_of_them_says_how_many_are_unread() {
    let none = NoticeMenu::default();
    let menu = snapshot(&none, 12);
    let shown = labels(&menu.items);
    assert_eq!(shown[1..4], ["—", "All notifications…", "—"]);
    assert_eq!(row_of(&menu.items, "All notifications…").trailing, "12");
    let quiet = snapshot(&none, 0);
    assert_eq!(row_of(&quiet.items, "All notifications…").trailing, "");
}

#[test]
fn a_long_label_is_clipped_to_one_line() {
    let long = "a question that runs on well past the width of any status menu row";
    let parts = vec![("Needs you", vec![picks(Some(1), long)])];
    let menu = snapshot(&menu(parts), 1);
    let shown = after(&menu.items, "Needs you", 1)[0];
    assert_eq!(shown.chars().count(), WIDTH);
    assert!(shown.ends_with('…'));
}

#[test]
fn do_not_disturb_checks_the_pause() {
    let checked = |paused_until: u64| -> (String, Vec<String>) {
        let none = (&NoticeMenu::default(), 0);
        let menu = snapshot_as(&AccountState::default(), none, paused_until);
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
    let menu = snapshot_as(&eddy, (&NoticeMenu::default(), 0), 0);
    let Item::Menu(head, inside) = &menu.items[0] else {
        panic!("a menu")
    };
    assert_eq!(head.label, "eddy · dognet — Not connected");
    assert_eq!(
        labels(inside),
        [
            "Workspaces",
            "Add a workspace…",
            "Manage workspaces…",
            "—",
            "Account…",
            "Settings…",
            "Lock"
        ]
    );
    let locked = snapshot(&NoticeMenu::default(), 0);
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
        menu: &NoticeMenu::default(),
        unread: 0,
        paused_until: 0,
        now: 100,
        named: false,
        headless: true,
        windows: &windows,
        tongue: ducktape_host::locale::Tongue::ENGLISH,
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
        menu: &NoticeMenu::default(),
        unread: 0,
        paused_until: 0,
        now: 100,
        named: false,
        headless: false,
        windows: &[],
        tongue: ducktape_host::locale::Tongue::brought("ko"),
    });
    let shown = labels(&menu.items);
    assert!(shown.contains(&"Ducktape 종료"), "{shown:?}");
    assert!(!shown.contains(&"Quit Ducktape"), "{shown:?}");
    assert_eq!(menu.tooltip, "워크스페이스 없음 — 연결 안 됨");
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
    let said = app
        .toast
        .read_with(cx, |toast, _| toast.standing().english().to_string());
    assert!(said.contains("Ctrl+Nowhere"), "{said:?}");
}
