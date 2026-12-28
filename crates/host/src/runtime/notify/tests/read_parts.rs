use super::*;
use crate::runtime::notify::center::About;
use methods::{PartRead, ReadPart, ReadPlace, ReadStart, SlotItem};

const ROOM: &str = "chat/room/r1";

fn link(seq: u64) -> String {
    format!("duck://test-12345678/@ducktape-industries/conversations/{ROOM}/{seq}")
}

fn add(center: &mut Center, seq: u64, thread: Option<u64>, at: i64) {
    center.post_about(
        DEV,
        &settings(Some(Permission::Silent)),
        "chat",
        "Sidebar",
        Notification {
            link: link(seq),
            ..post("hi", &format!("message/{seq}"))
        },
        About {
            item: "r1".into(),
            thread,
            change: Some(61),
            ..About::default()
        },
        at,
    );
}

fn item() -> SlotItem {
    SlotItem {
        program: "chat".into(),
        item: "r1".into(),
    }
}

fn part(thread: Option<u64>) -> ReadPart {
    ReadPart {
        conversation: ROOM.into(),
        thread,
    }
}

fn start(center: &mut Center, display_after: u64) {
    center.start_display(
        DEV,
        vec![ReadStart {
            conversation: ROOM.into(),
            display_after,
        }],
    );
}

#[test]
fn origins_survive_reopening_without_acknowledging_or_masking_notices() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("dev.jsonl");
    let mut center = Center::default();
    center.open_log(DEV, Some(path.clone()));
    let asked = [part(Some(2)), part(None)];
    let rev = center.entries_rev(DEV);
    assert_eq!(center.read_parts(DEV, &asked), vec![PartRead::default(); 2]);
    assert_eq!(center.entries_rev(DEV), rev);
    add(&mut center, 8, Some(2), 100);
    start(&mut center, 10);
    flushed(&mut center, &path);
    let mut reopened = Center::default();
    reopened.open_log(DEV, Some(path));
    start(&mut reopened, 15);
    let expected = PartRead {
        read_to: None,
        display_after: Some(10),
        ..PartRead::default()
    };
    assert_eq!(
        reopened.read_parts(DEV, &asked),
        [
            PartRead {
                unread_notices: 1,
                unseen_notices: 1,
                ..expected.clone()
            },
            expected
        ]
    );
    assert_eq!(reopened.oldest_unread(DEV, &item()), Some(link(8)));
    assert!(reopened.places(DEV, "chat", None).0.is_empty());
}

#[test]
fn each_click_finds_the_oldest_remaining_original_and_only_a_read_consumes_it() {
    let mut center = Center::default();
    center.open_log(DEV, None);
    add(&mut center, 12, Some(3), 102);
    add(&mut center, 11, Some(2), 101);
    add(&mut center, 10, None, 101);
    let rev = center.entries_rev(DEV);
    assert_eq!(center.oldest_unread(DEV, &item()), Some(link(11)));
    assert_eq!(center.oldest_unread(DEV, &item()), Some(link(11)));
    assert_eq!(center.oldest_unread(CHAIN, &item()), None);
    assert_eq!(center.entries_rev(DEV), rev);
    let mut shown = ReadPlace {
        conversation: ROOM.into(),
        read_to: 10,
        threads: vec![(3, 12)],
        ..ReadPlace::default()
    };
    center.shown(DEV, &shown);
    assert_eq!(center.oldest_unread(DEV, &item()), Some(link(11)));
    assert_eq!(center.unread_items(DEV)[0].unread, 1);
    assert_eq!(
        center.read_parts(DEV, &[part(Some(3))])[0].read_to,
        Some(12)
    );
    shown.threads = vec![(2, 11)];
    center.shown(DEV, &shown);
    assert_eq!(center.oldest_unread(DEV, &item()), None);
    assert!(center.unread_items(DEV).is_empty());
}
