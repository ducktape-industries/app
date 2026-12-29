use super::*;
use crate::runtime::notify::center::About;

const LINK: &str = "duck://duckpond-725bcad1/@ducktape-industries/conversations/chat/room/r1/8";

fn push(center: &mut Center, opened: bool) -> bool {
    center.carried(
        &settings(Some(Permission::Allow)),
        &Notice {
            chain: POND.into(),
            ..pushed(61, "message", "message/m", LINK)
        },
        120,
        opened,
    )
}

fn file(center: &mut Center, thread: Option<u64>) -> Option<Notice> {
    file_made_at(center, thread, None)
}

fn file_made_at(center: &mut Center, thread: Option<u64>, at: Option<i64>) -> Option<Notice> {
    center
        .post_about(
            POND,
            &settings(Some(Permission::Allow)),
            "chat",
            "Sidebar",
            Notification {
                link: LINK.into(),
                ..post("message", "message/m")
            },
            About {
                item: "r1".into(),
                title: "room".into(),
                thread,
                change: Some(61),
                at,
                ..About::default()
            },
            100,
        )
        .1
}

fn read(center: &mut Center, threads: Vec<(u64, u64)>) {
    center.shown(
        POND,
        &methods::ReadPlace {
            conversation: "chat/room/r1".into(),
            read_to: 10,
            threads,
            ..methods::ReadPlace::default()
        },
    );
}

#[test]
fn a_push_with_no_thread_information_is_not_a_timeline_message() {
    let mut center = unsaved(POND);
    assert!(push(&mut center, false));
    let id = center.entries(POND).next().unwrap().id;
    read(&mut center, vec![(3, 9)]);
    assert_eq!(center.unread(POND), 1);
    assert!(center.unread_items(POND).is_empty());
    assert!(center.counts(POND, "chat", None).0.is_empty());
    assert!(file(&mut center, Some(2)).is_none());
    assert_eq!(rows_in(&center, POND), [("message".into(), 1, false, 120)]);
    assert_eq!(center.logged(POND), Some(id));
    assert_eq!(center.unread_items(POND)[0].item, "r1");
    assert_eq!(center.counts(POND, "chat", None).0[0].unread, 1);
    read(&mut center, vec![(2, 8)]);
    assert_eq!(center.unread(POND), 0);
    assert!(center.unread_items(POND).is_empty());
}

#[test]
fn confirming_a_push_uses_its_own_place_and_keeps_an_explicit_open() {
    for (thread, opened, shown) in [
        (None, false, vec![]),
        (Some(2), false, vec![(2, 8)]),
        (Some(2), true, vec![]),
    ] {
        let mut center = unsaved(POND);
        read(&mut center, shown);
        assert!(push(&mut center, opened));
        assert!(file(&mut center, thread).is_none());
        assert_eq!(rows_in(&center, POND), [("message".into(), 1, true, 120)]);
        assert!(center.unread_items(POND).is_empty());
    }
}

#[test]
fn a_pushed_row_takes_the_time_its_notice_was_made_and_keeps_it_through_a_restart() {
    let _off = crate::perf::off_for_test();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("pond.jsonl");
    let mut center = Center::default();
    center.open_log(POND, Some(path.clone()));
    let allowed = settings(Some(Permission::Allow));
    let asked = Notice {
        chain: POND.into(),
        ..pushed(62, "asked", "ask/1", "")
    };
    assert!(center.carried(&allowed, &asked, 130, false));
    assert!(push(&mut center, false));
    flushed(&mut center, &path);
    assert!(file_made_at(&mut center, None, Some(90)).is_none());
    let about = About {
        change: Some(62),
        at: Some(95),
        ..About::default()
    };
    let words = post("asked", "ask/1");
    let (_, raised) = center.post_about(POND, &allowed, "chat", "Sidebar", words, about, 140);
    assert!(raised.is_none());
    flushed(&mut center, &path);
    let made = [
        ("asked".into(), 1, false, 95),
        ("message".into(), 1, false, 90),
    ];
    assert_eq!(rows_in(&center, POND), made);

    let mut reopened = Center::default();
    reopened.open_log(POND, Some(path));
    assert_eq!(rows_in(&reopened, POND), made);
}

#[test]
fn a_later_push_neither_replaces_a_confirmed_reply_nor_revives_it() {
    let mut center = unsaved(POND);
    file(&mut center, Some(2));
    assert!(!push(&mut center, false));
    read(&mut center, vec![]);
    assert_eq!(center.unread_items(POND)[0].unread, 1);
    assert!(push(&mut center, true));
    assert!(!push(&mut center, false));
    assert_eq!(rows_in(&center, POND), [("message".into(), 1, true, 100)]);
    assert!(center.unread_items(POND).is_empty());
}

#[test]
fn posted_acknowledgements_and_same_tag_folds_cannot_claim_a_pending_reply() {
    let silent = settings(Some(Permission::Silent));
    for pushed_first in [true, false] {
        let mut center = unsaved(POND);
        if pushed_first {
            assert!(push(&mut center, false));
            assert!(!center.read_tag(POND, "chat", "message/m"));
            assert!(center.read_posted(POND, "chat").is_empty());
        }
        let plain = Notification {
            link: LINK.into(),
            ..post("message", "message/m")
        };
        center.post(POND, &silent, "chat", "Chat", plain, 150);
        if !pushed_first {
            assert!(push(&mut center, false));
        }
        assert_eq!(center.unread(POND), 2);
        assert_eq!(center.read_posted(POND, "chat"), ["message/m"]);
        center.post(
            POND,
            &silent,
            "chat",
            "Chat",
            post("other", "message/m"),
            160,
        );
        assert!(center.read_tag(POND, "chat", "message/m"));
        assert_eq!(center.unread(POND), 1);
        assert!(file(&mut center, Some(2)).is_none());
        assert_eq!(center.entries(POND).count(), 2);
        assert_eq!(center.unread_items(POND)[0].unread, 1);
        assert!(center.read_posted(POND, "chat").is_empty());
        assert!(!center.read_tag(POND, "chat", "message/m"));
        assert_eq!(
            center.read_change(POND, "message/m"),
            (vec!["chat".to_owned()], true)
        );
        assert_eq!(center.unread(POND), 0);
    }
}
