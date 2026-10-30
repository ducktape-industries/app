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
        Item::Row { label, .. } | Item::Menu { label, .. } => label,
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
fn the_three_longest_waiting_asks_show_and_the_rest_fold_under_more() {
    let entries: Vec<Entry> = [(1, 50), (2, 10), (3, 40), (4, 20), (5, 30)]
        .map(|(id, at)| asked(id, at))
        .into_iter()
        .chain([entry(6, "forge", "", 5)])
        .collect();
    let menu = snapshot(&entries, 0, 0, 100);
    let shown = labels(&menu.items);
    let at = shown
        .iter()
        .position(|label| *label == "Asks · 5")
        .expect("the asks' head");
    assert_eq!(
        shown[at + 1..at + 5],
        [
            "chief: Merge #2 now?",
            "chief: Merge #4 now?",
            "chief: Merge #5 now?",
            "2 more"
        ]
    );
    let Item::Menu { items: more, .. } = picked(&menu.items, "2 more") else {
        panic!("a menu")
    };
    assert_eq!(
        labels(more),
        ["chief: Merge #3 now?", "chief: Merge #1 now?"]
    );
    let Item::Menu { items: one, .. } = picked(&menu.items, "chief: Merge #2 now?") else {
        panic!("a menu")
    };
    let picks: Vec<_> = one
        .iter()
        .filter_map(|item| match item {
            Item::Row {
                pick: Some(pick), ..
            } => Some(pick.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(
        picks,
        [
            Pick::Answer { row: 2, answer: 0 },
            Pick::Answer { row: 2, answer: 1 },
            Pick::Answer { row: 2, answer: 2 },
            Pick::Row(2),
        ]
    );
    assert_eq!(
        labels(one)[..2],
        ["chief asks you in #j-779", "Merge #2 now?"]
    );
}

#[test]
fn needs_action_comes_first_and_mentions_and_dms_are_one_line() {
    let mut failed = entry(1, "actions", "run/1", 10);
    failed.attention = true;
    let mut passed = entry(2, "actions", "run/2", 50);
    passed.read = true;
    let done = entry(3, "board", "j/1", 60);
    let older = entry(4, "forge", "c/1", 20);
    let dm = entry(5, "chat", "@ada", 70);
    let mention = entry(6, "chat", "#general", 80);
    let mut read_mention = entry(7, "chat", "#general", 5);
    read_mention.read = true;
    let entries = [failed, passed, done, older, dm, mention, read_mention];
    let menu = snapshot(&entries, 5, 0, 100);
    let shown = labels(&menu.items);
    let at = shown
        .iter()
        .position(|label| *label == "Notifications")
        .expect("the head");
    assert_eq!(
        shown[at + 1..at + 6],
        [
            "● row 1  1m",
            "● row 3  now",
            "row 2  now",
            "1 mention · 1 DM",
            "All notifications (5)…",
        ]
    );
    let Item::Row { pick, .. } = picked(&menu.items, "1 mention · 1 DM") else {
        panic!("a row")
    };
    assert_eq!(pick, &Some(Pick::Row(6)), "the newest message opens");
    let quiet = snapshot(&[], 0, 0, 100);
    assert!(labels(&quiet.items).contains(&"All notifications…"));
    assert!(
        !labels(&quiet.items)
            .iter()
            .any(|label| label.starts_with("Asks"))
    );
}

#[test]
fn a_pause_reads_until_when_it_ends_and_offers_resume() {
    let now = crate::clock::local_midnight(1_790_121_600) + 12 * 3_600;
    let until = Pausing::Hour.until(now);
    assert_eq!(until, u64::try_from(now + 3_600).unwrap());
    let morning = Pausing::Morning.until(now);
    assert_eq!(
        morning,
        u64::try_from(crate::clock::local_midnight(now + 86_400) + 8 * 3_600).unwrap()
    );
    assert_eq!(Pausing::Always.until(now), u64::MAX);
    assert_eq!(Pausing::Resume.until(now), 0);
    let paused = snapshot(&[], 0, until, now);
    let Item::Menu { items, .. } = picked(&paused.items, "Notifications paused until 13:00") else {
        panic!("a menu")
    };
    assert_eq!(
        items,
        &[row("Resume notifications", Pick::Pause(Pausing::Resume))]
    );
    let always = snapshot(&[], 0, u64::MAX, now);
    picked(&always.items, "Notifications paused");
    let over = snapshot(&[], 0, until, now + 3_600);
    picked(&over.items, "Pause notifications");
}

#[test]
fn the_network_row_lists_the_networks_and_switches_to_another() {
    let menu = snapshot(&[], 0, 0, 100);
    let Item::Menu { label, items } = &menu.items[0] else {
        panic!("a menu")
    };
    assert_eq!(label, "dognet · Not connected");
    assert_eq!(labels(items), ["No networks yet"]);
    assert!(!menu.connected);
    assert_eq!(menu.title, None, "the default profile's item has no title");
    assert!(!labels(&menu.items).contains(&"Appearance"));
}

#[gpui_kit::test]
fn the_tray_follows_the_session_and_the_chain(cx: &mut gpui_kit::TestAppContext) {
    let app = cx.update(|cx| {
        gpui_kit::init(cx);
        crate::shell::entities::tests::entities(cx)
    });
    let (tray, _) = cx.update(|cx| init(&app, cx));
    let network = |cx: &mut gpui_kit::TestAppContext| {
        tray.read_with(cx, |tray, _| {
            label(&tray.snapshot.clone().expect("drawn at start").items[0]).to_owned()
        })
    };
    assert_eq!(network(cx), "No network · Not connected");
    app.session.update(cx, |session, cx| {
        session.seed(
            SessionState {
                network: "dognet".into(),
                connected: true,
                ..SessionState::default()
            },
            cx,
        )
    });
    cx.run_until_parked();
    assert_eq!(
        network(cx),
        format!("dognet · block {}", Chain::default().height),
        "the session moved"
    );
    app.chain.update(cx, |chain, cx| {
        chain.set(
            Chain {
                height: 7,
                ..Chain::default()
            },
            cx,
        )
    });
    cx.run_until_parked();
    assert_eq!(network(cx), "dognet · block 7", "the chain moved");
}
