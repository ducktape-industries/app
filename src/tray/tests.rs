use super::*;
use crate::runtime::notify::NoticeAnswer;
use crate::shell::entities::SessionState;

fn entry(id: u64, program: &str, tag: &str, at: i64) -> Entry {
    Entry {
        id,
        program: program.into(),
        title: format!("row {id}"),
        body: format!("body {id}"),
        tag: tag.into(),
        at,
        ..Entry::default()
    }
}

fn asked(id: u64, at: i64) -> Entry {
    Entry {
        title: "chief asks you in #j-779".into(),
        body: format!("Merge #{id} now?"),
        attention: true,
        waiting: true,
        answers: ["Yes", "No", "Answer…"]
            .map(|label| NoticeAnswer {
                key: label.into(),
                label: label.into(),
                typed: label.ends_with('…'),
            })
            .into(),
        ..entry(id, "chat", &format!("ask/r/{id}"), at)
    }
}

fn ringing(id: u64, at: i64, ring_until: u64) -> Entry {
    Entry {
        title: "orthory is calling".into(),
        body: "Huddle".into(),
        ring_until,
        ..entry(id, "chat", &format!("call/{id}"), at)
    }
}

fn snapshot(entries: &[Entry], unread: usize, paused_until: u64, now: i64) -> Snapshot {
    let session = SessionState {
        network: "dognet".into(),
        ..SessionState::default()
    };
    Snapshot::of(&Seen {
        session: &session,
        chain: &Chain::default(),
        entries,
        unread,
        paused_until,
        now,
        named: false,
    })
}

fn label(item: &Item) -> &str {
    match item {
        Item::Row(row) | Item::Menu(row, _) => &row.label,
        Item::Header(title) => title,
        Item::Switch { detail, .. } => detail,
        Item::Field { placeholder, .. } => placeholder,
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

#[test]
fn every_pick_reads_back_from_its_id() {
    for pick in [
        Pick::Open,
        Pick::Quit,
        Pick::Switch("https://node.example/x".into()),
        Pick::Answer { row: 7, answer: 2 },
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
fn a_ringing_call_leads_needs_you_then_the_longest_waiting() {
    let entries: Vec<Entry> = [(1, 50), (2, 10), (3, 40), (4, 20), (5, 30)]
        .map(|(id, at)| asked(id, at))
        .into_iter()
        .chain([ringing(7, 60, 200), entry(6, "forge", "", 5)])
        .collect();
    let menu = snapshot(&entries, 0, 0, 100);
    assert_eq!(
        after(&menu.items, "Needs you", 4),
        [
            "orthory is calling",
            "Merge #2 now?",
            "Merge #4 now?",
            "3 more"
        ]
    );
    let Item::Menu(_, more) = picked(&menu.items, "3 more") else {
        panic!("a menu")
    };
    assert_eq!(
        labels(more),
        ["Merge #5 now?", "Merge #3 now?", "Merge #1 now?"]
    );
    let Item::Menu(head, _) = picked(&menu.items, "Merge #2 now?") else {
        panic!("a menu")
    };
    assert_eq!(head.detail, "chief asks you in #j-779 · 1m");
}

#[test]
fn a_call_leaves_the_menu_once_its_ring_is_over() {
    let entries = [ringing(7, 60, 200)];
    let over = snapshot(&entries, 1, 0, 300);
    assert!(!labels(&over.items).contains(&"Needs you"));
    assert!(!labels(&over.items).contains(&"orthory is calling"));
    let answered = [Entry {
        read: true,
        ..ringing(7, 60, 200)
    }];
    assert!(!labels(&snapshot(&answered, 0, 0, 100).items).contains(&"Needs you"));
    let declined = [Entry {
        read: true,
        ring_until: 0,
        ..ringing(7, 60, 200)
    }];
    let shown = labels(&snapshot(&declined, 0, 0, 100).items).join("|");
    assert!(!shown.contains("orthory is calling"), "{shown}");
    let menu = snapshot(&[ringing(7, 60, 200)], 1, 0, 100);
    let Item::Row(call) = picked(&menu.items, "orthory is calling") else {
        panic!("a row")
    };
    assert_eq!(call.detail, "Huddle · now");
}

#[test]
fn an_ask_answers_in_place_and_types_in_its_own_field() {
    let menu = snapshot(&[asked(2, 10)], 0, 0, 100);
    let Item::Menu(_, one) = picked(&menu.items, "Merge #2 now?") else {
        panic!("a menu")
    };
    assert_eq!(
        labels(one),
        [
            "chief asks you in #j-779",
            "Merge #2 now?",
            "—",
            "Yes",
            "No",
            "Answer…",
            "—",
            "Open thread"
        ]
    );
    assert_eq!(
        one[5],
        Item::Field {
            placeholder: "Answer…".into(),
            pick: Pick::Answer { row: 2, answer: 2 },
        }
    );
}

#[test]
fn new_lists_only_what_is_unread() {
    let read = Entry {
        read: true,
        ..entry(1, "forge", "", 90)
    };
    let entries = [
        read,
        entry(2, "actions", "", 10),
        entry(3, "actions", "", 30),
        entry(4, "actions", "", 20),
        entry(5, "actions", "", 5),
    ];
    let menu = snapshot(&entries, 4, 0, 100);
    assert_eq!(
        after(&menu.items, "New", 4),
        ["row 3", "row 4", "row 2", "All notifications (4)…"]
    );
    let quiet = snapshot(&[], 0, 0, 100);
    assert!(!labels(&quiet.items).contains(&"New"));
    assert!(labels(&quiet.items).contains(&"All notifications…"));
}

#[test]
fn dms_and_mentions_name_who_and_where_while_unread() {
    let old = Entry {
        read: true,
        ..entry(5, "chat", "#old", 90)
    };
    let entries = [
        entry(1, "chat", "@orthory", 40),
        entry(2, "chat", "@kevin", 30),
        entry(3, "chat", "#engineering", 20),
        entry(4, "chat", "#j-738", 50),
        old,
    ];
    let menu = snapshot(&entries, 4, 0, 100);
    let shown = labels(&menu.items);
    assert!(shown.contains(&"DMs from orthory, kevin"));
    assert!(shown.contains(&"Mentions in #j-738, #engineering"));
    let Item::Menu(_, dms) = picked(&menu.items, "DMs from orthory, kevin") else {
        panic!("a menu")
    };
    assert_eq!(labels(dms), ["orthory", "kevin"]);
    let Item::Row(first) = &dms[0] else {
        panic!("a row")
    };
    assert_eq!(
        (first.detail.as_str(), &first.pick),
        ("row 1: body 1", &Some(Pick::Row(1)))
    );
    let read: Vec<Entry> = entries
        .into_iter()
        .map(|entry| Entry {
            read: true,
            ..entry
        })
        .collect();
    let quiet = labels(&snapshot(&read, 0, 0, 100).items).join("|");
    assert!(!quiet.contains("DMs") && !quiet.contains("Mentions"));
}

#[test]
fn the_switch_reads_the_pause() {
    let on = |paused_until| match snapshot(&[], 0, paused_until, 100).items[0] {
        Item::Switch { on, .. } => on,
        _ => panic!("the switch leads"),
    };
    assert!(on(0));
    assert!(on(100));
    assert!(!on(u64::MAX));
    assert!(!on(200));
    assert_eq!(
        label(&snapshot(&[], 0, u64::MAX, 100).items[0]),
        "Notifications off"
    );
    assert_eq!(Pausing::Hour.until(100), 3_700);
    assert_eq!(Pausing::Always.until(100), u64::MAX);
    assert_eq!(Pausing::Resume.until(100), 0);
}
