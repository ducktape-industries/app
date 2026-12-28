//! How far the reader read, across two of their devices: each a centre over a journal of its own,
//! with the account's record between them played as the marks the first owes.
use super::*;
use crate::runtime::notify::center::About;
use crate::runtime::notify::{Entry, center, session_moved};
use methods::{ReadMark, ReadPlace, ReadsTaken, SlotItem};
use std::collections::BTreeSet;
use std::sync::Arc;

const READER: u64 = 7;
const PAGE: usize = 100;
const ROOM: &str = "chat/room/r1";

struct Device {
    center: Center,
    path: std::path::PathBuf,
    _dir: tempfile::TempDir,
}

impl Device {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("dev.jsonl");
        let mut device = Self {
            center: Center::default(),
            path,
            _dir: dir,
        };
        device.starts_again();
        device
    }

    fn starts_again(&mut self) {
        flushed(&mut self.center, &self.path);
        self.center = Center::default();
        self.center.open_log(DEV, Some(self.path.clone()));
        self.center.follow_reads(DEV, READER);
    }

    fn files(&mut self, notices: &[Filed]) {
        for notice in notices {
            self.file(notice, About::default());
        }
    }

    fn file(&mut self, notice: &Filed, about: About) -> (Delivery, Option<Notice>) {
        let (program, item, tag, link, thread, change) = *notice;
        let post = Notification {
            link: link.into(),
            attention: true,
            ..post("hi", tag)
        };
        let about = About {
            item: item.into(),
            thread,
            change: Some(change),
            ..about
        };
        let allowed = Settings {
            views: [(
                DEV.to_owned(),
                [(program.to_owned(), Permission::Allow)].into(),
            )]
            .into(),
            ..settings(None)
        };
        self.center
            .post_about(DEV, &allowed, program, "Sidebar", post, about, 100)
    }

    fn unread(&self) -> usize {
        self.center.unread(DEV)
    }

    fn owed(&self) -> Vec<ReadMark> {
        let owed = self.center.reads_owed(DEV, READER, PAGE);
        owed.expect("it follows the reader").marks
    }

    fn takes(&mut self, through: u64, marks: Vec<ReadMark>) -> BTreeSet<(String, String)> {
        let taken = ReadsTaken { through, marks };
        let taken = self.center.take_reads(DEV, READER, &taken);
        taken.expect("it follows the reader")
    }

    fn alerts_seen(&self) -> Vec<u64> {
        self.center.alerts_seen(DEV, PAGE)
    }

    fn waiting(&self) -> usize {
        self.center.entries(DEV).filter(|row| row.waiting).count()
    }
}

type Filed = (
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    Option<u64>,
    u64,
);

const MESSAGE: Filed = (
    "chat",
    "r1",
    "message/a",
    "duck://test-12345678/@ducktape-industries/conversations/chat/room/r1/8",
    None,
    61,
);
const REPLY: Filed = (
    "chat",
    "r1",
    "message/b",
    "duck://test-12345678/@ducktape-industries/conversations/chat/room/r1/9",
    Some(8),
    62,
);
const REVIEW: Filed = (
    "forge",
    "app/change/7",
    "change/app/7",
    "duck://test-12345678/forge/app/change/7",
    None,
    63,
);
const RELEASE: Filed = (
    "release",
    "",
    "arrival/12",
    "duck://test-12345678/release/12",
    None,
    64,
);
const ALL: [Filed; 4] = [MESSAGE, REPLY, REVIEW, RELEASE];

fn room(read_to: u64, threads: Vec<(u64, u64)>) -> ReadPlace {
    ReadPlace {
        conversation: ROOM.into(),
        read_to,
        threads,
        since: 0,
    }
}

fn row(device: &Device, change: u64) -> u64 {
    let mut rows = device.center.entries(DEV);
    rows.find(|row| row.change == Some(change)).unwrap().id
}

fn looks_at(device: &mut Device, program: &'static str, item: &str) {
    let window = WindowKey(1);
    device
        .center
        .set_front(window, true, DEV, program, Some(item.into()));
    device.center.set_front(window, false, DEV, program, None);
}

#[test]
fn what_one_device_read_is_read_on_one_that_was_closed_as_it_opens() {
    let (mut laptop, mut phone) = (Device::new(), Device::new());
    laptop.files(&ALL);
    phone.files(&ALL);
    assert_eq!((laptop.unread(), phone.unread()), (4, 4));

    let here = laptop.center.shown(DEV, &room(8, Vec::new())).unwrap();
    let (program, _, tag, ..) = MESSAGE;
    assert_eq!(here, [(program.to_owned(), tag.to_owned())].into());
    looks_at(&mut laptop, "forge", "app/change/7");
    let release = row(&laptop, 64);
    laptop.center.open(DEV, release);
    assert_eq!(
        laptop.unread(),
        1,
        "the reply in the thread is still to read"
    );
    let record = laptop.owed();

    phone.starts_again();
    assert_eq!(phone.unread(), 4);
    let down = phone.takes(3, record.clone());
    assert_eq!(phone.unread(), 1);
    let read = [MESSAGE, REVIEW, RELEASE];
    let theirs = read.map(|(program, _, tag, ..)| (program.to_owned(), tag.to_owned()));
    assert_eq!(down, theirs.into(), "and no banner of the reply's");
    assert_eq!(phone.center.counts(DEV, "chat", None).0[0].unread, 1);
    assert_eq!(
        phone.center.places(DEV, "chat", None).0,
        [room(8, Vec::new())]
    );
    let in_forge = |item: &super::super::UnreadItem| item.program == "forge";
    assert!(!phone.center.unread_items(DEV).iter().any(in_forge));
    let item = SlotItem {
        program: "chat".into(),
        item: "r1".into(),
    };
    assert_eq!(
        phone.center.oldest_unread(DEV, &item).as_deref(),
        Some(REPLY.3)
    );
    assert!(phone.owed().is_empty(), "what it was told it does not tell");

    let mut new = Device::new();
    new.takes(3, record);
    new.files(&ALL);
    assert_eq!(new.unread(), 1, "nor is it unread where it comes later");
}

#[test]
fn all_marked_read_and_an_item_closed_reach_the_other_device_and_no_later_notice() {
    let (mut laptop, mut phone) = (Device::new(), Device::new());
    laptop.files(&ALL);
    phone.files(&ALL);
    laptop.center.read_all_of(DEV, "chat", "r1");
    phone.takes(1, laptop.owed());
    assert_eq!((phone.unread(), phone.waiting()), (2, 2));

    laptop.center.mark_all_read(DEV);
    phone.takes(2, laptop.owed());
    assert_eq!((phone.unread(), phone.waiting()), (0, 2));

    let (program, item, tag, link, thread, _) = REVIEW;
    phone.files(&[(program, item, tag, link, thread, 70)]);
    assert_eq!(phone.unread(), 1);
}

#[test]
fn what_was_read_here_stays_owed_until_the_record_holds_it_and_through_a_restart() {
    let mut laptop = Device::new();
    laptop.center.shown(DEV, &room(5, Vec::new()));
    laptop.starts_again();
    let owed = [ReadMark::Conversation(room(5, Vec::new()))];
    assert_eq!(laptop.owed(), owed);

    laptop.takes(1, vec![ReadMark::Conversation(room(3, vec![(2, 9)]))]);
    let both = ReadMark::Conversation(room(5, vec![(2, 9)]));
    assert_eq!(
        laptop.owed(),
        std::slice::from_ref(&both),
        "each read further somewhere"
    );

    laptop
        .center
        .recorded(DEV, READER, std::slice::from_ref(&both));
    laptop.starts_again();
    assert!(laptop.owed().is_empty());
    let taken = laptop.center.reads_owed(DEV, READER, PAGE).unwrap().taken;
    assert_eq!(taken, 1, "it goes on from the last read it took in");

    laptop.center.shown(DEV, &room(6, Vec::new()));
    laptop.center.recorded(DEV, READER, &[both]);
    let further = ReadMark::Conversation(room(6, vec![(2, 9)]));
    assert_eq!(laptop.owed(), [further], "read on while it was told");
}

#[test]
fn places_read_before_any_record_was_kept_are_told_to_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("dev.jsonl");
    let old = r#"{"place":{"conversation":"chat/room/r1","position":{"since":0,"timeline":5,"threads":{}}}}"#;
    std::fs::write(&path, format!("{old}\n")).unwrap();
    let mut center = Center::default();
    center.open_log(DEV, Some(path));
    center.follow_reads(DEV, READER);
    let owed = center.reads_owed(DEV, READER, PAGE).unwrap();
    assert_eq!(owed.taken, 0);
    assert_eq!(owed.marks, [ReadMark::Conversation(room(5, Vec::new()))]);
}

#[test]
fn nothing_one_account_read_is_told_as_anothers() {
    let mut device = Device::new();
    device.center.shown(DEV, &room(5, Vec::new()));
    assert!(!device.center.follow_reads(DEV, READER));
    assert!(device.center.follow_reads(DEV, 8));
    assert!(device.center.reads_owed(DEV, READER, PAGE).is_none());
    let nothing = |center: &Center| {
        let owed = center.reads_owed(DEV, 8, PAGE).unwrap();
        assert!(owed.marks.is_empty());
        assert!(center.places(DEV, "chat", None).0.is_empty());
    };
    nothing(&device.center);
    let marks = vec![ReadMark::Everything { through: 90 }];
    let taken = ReadsTaken { through: 1, marks };
    assert!(device.center.take_reads(DEV, READER, &taken).is_none());

    flushed(&mut device.center, &device.path);
    let mut again = Center::default();
    again.open_log(DEV, Some(device.path.clone()));
    again.follow_reads(DEV, 8);
    nothing(&again);
    let (_, moves) = again.places(DEV, "chat", None);
    again.follow_reads(DEV, READER);
    let theirs = room(5, Vec::new());
    let moved = again.places(DEV, "chat", Some(moves)).0;
    assert_eq!(
        moved,
        std::slice::from_ref(&theirs),
        "theirs again as they are back"
    );
    let owed = again.reads_owed(DEV, READER, PAGE).unwrap();
    assert_eq!(owed.marks, [ReadMark::Conversation(theirs)]);
}

#[test]
fn two_instances_over_one_journal_keep_what_each_read_and_whose_it_is() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("dev.jsonl");
    let open = |reader| {
        let mut center = an_instance(&path);
        center.follow_reads(DEV, reader);
        center
    };
    let shows = |center: &mut Center, place: ReadPlace| {
        center.shown(DEV, &place);
        flushed(center, &path);
    };
    let owed = |reader| open(reader).reads_owed(DEV, reader, PAGE).unwrap();

    let (mut first, mut second) = (open(READER), open(READER));
    shows(&mut first, room(5, Vec::new()));
    shows(&mut second, room(3, vec![(2, 9)]));
    let both = [ReadMark::Conversation(room(5, vec![(2, 9)]))];
    assert_eq!(owed(READER).marks, both);
    let mut third = open(READER);
    third.recorded(DEV, READER, &both);
    flushed(&mut third, &path);
    assert!(owed(READER).marks.is_empty());

    first.follow_reads(DEV, 8);
    let elsewhere = vec![
        ReadMark::Everything { through: 50 },
        ReadMark::Conversation(room(1, vec![(6, 7)])),
    ];
    let taken = ReadsTaken {
        through: 50,
        marks: elsewhere,
    };
    first.take_reads(DEV, 8, &taken).unwrap();
    shows(&mut first, room(2, Vec::new()));
    shows(&mut second, room(9, Vec::new()));
    let another_room = ReadPlace {
        conversation: "chat/room/r2".into(),
        ..room(4, Vec::new())
    };
    shows(&mut first, another_room.clone());

    let holds_what_each_read = || {
        let by_8 = [room(2, vec![(6, 7)]), another_room.clone()];
        let theirs = owed(8);
        assert_eq!(theirs.taken, 50);
        assert_eq!(theirs.marks, by_8.map(ReadMark::Conversation));
        let ours = owed(READER);
        assert_eq!(ours.taken, 0);
        let by_7 = room(9, vec![(2, 9)]);
        assert_eq!(ours.marks, [ReadMark::Conversation(by_7)]);
        let mut again = open(8);
        let taken_in = About {
            change: Some(50),
            ..About::default()
        };
        let post = post("hi", "arrival/12");
        again.post_about(
            DEV,
            &settings(None),
            "release",
            "Release",
            post,
            taken_in,
            100,
        );
        assert_eq!(again.unread(DEV), 0, "a read taken in is not lost");
    };
    holds_what_each_read();
    let mut cut_short = std::fs::read(&path).unwrap();
    cut_short.extend(b"{\"place");
    std::fs::write(&path, cut_short).unwrap();
    shows(&mut open(READER), room(9, Vec::new()));
    let whole = std::fs::read_to_string(&path).unwrap();
    assert!(!whole.contains("{\"place\n"), "written whole");
    holds_what_each_read();
}

#[test]
fn a_session_says_who_reads_on_its_chain_only_while_its_log_is_held() {
    const CHAIN: &str = "reads-session-net#00000000";
    let session = |account| crate::runtime::props(true, CHAIN, "ab", Some(account), "");
    let reads = |reader| {
        let center = center().lock();
        center.reads_owed(CHAIN, reader, PAGE).is_some()
    };
    session_moved(CHAIN, &session(Some(READER)));
    assert!(!center().lock().holds(CHAIN), "a network left stays let go");

    center().lock().open_log(CHAIN, None);
    session_moved(CHAIN, &session(None));
    session_moved("another-net#00000000", &session(Some(READER)));
    assert!(!reads(READER));
    session_moved(CHAIN, &session(Some(READER)));
    assert!(reads(READER));
    session_moved(CHAIN, &session(Some(8)));
    assert_eq!((reads(READER), reads(8)), (false, true));
}

#[test]
fn a_notice_another_device_received_is_unread_and_raises_nothing() {
    let mut phone = Device::new();
    let (posted, banner) = phone.file(&REVIEW, About::default());
    assert_eq!((posted, banner.is_some()), (Delivery::Banner, true));
    let heard = About {
        heard: true,
        ..About::default()
    };
    let (posted, banner) = phone.file(&RELEASE, heard);
    assert_eq!((posted, banner), (Delivery::Logged, None));
    assert_eq!(phone.unread(), 2);
}

#[test]
fn only_what_the_person_did_is_owed() {
    let mut device = Device::new();
    let past = About {
        read: true,
        ..About::default()
    };
    device.file(&RELEASE, past);
    device.files(&[REVIEW]);
    device.center.read_change(DEV, REVIEW.2);
    device.center.declined(DEV, "forge/change/app/7");
    assert_eq!(device.unread(), 0);
    assert!(device.owed().is_empty());

    device
        .center
        .set_front(WindowKey(1), true, DEV, "forge", Some(REVIEW.1.into()));
    let (program, item, tag, link, thread, _) = REVIEW;
    device.files(&[(program, item, tag, link, thread, 70)]);
    assert_eq!(device.unread(), 0);
    let seen = ReadMark::Item {
        program: "forge".into(),
        item: REVIEW.1.into(),
        seen: 70,
        closed: 0,
    };
    assert_eq!(device.owed(), [seen], "it came while they looked at it");
}

#[test]
fn a_pushed_notice_opened_before_its_change_was_filed_is_told_once_it_is() {
    let mut phone = Device::new();
    let (program, _, tag, link, _, change) = RELEASE;
    let pushed = Notice {
        tag: format!("{program}/{tag}"),
        program: program.into(),
        chain: DEV.into(),
        ..carried("hi", "", link)
    };
    assert!(phone.center.carried(&settings(None), &pushed, 90, true));
    assert!(phone.owed().is_empty());
    phone.files(&[RELEASE]);
    assert_eq!(phone.unread(), 0);
    assert_eq!(phone.alerts_seen(), [change]);
    let opened = ReadMark::Notice {
        program: program.into(),
        tag: tag.into(),
        seen: change,
    };
    assert_eq!(phone.owed(), [opened]);
}

#[test]
fn a_notice_opened_before_its_networks_log_is_held_is_told_to_the_record() {
    const PRESSED: &str = "told-at-launch#0c0c0c0c";
    let _off = crate::perf::off_for_test();
    let (program, _, tag, link, _, change) = RELEASE;
    let post = Notification {
        link: link.into(),
        ..post("hi", tag)
    };
    let about = About {
        change: Some(change),
        ..About::default()
    };
    let mut last_launch = Center::default();
    last_launch.follow_reads(PRESSED, READER);
    last_launch.post_about(
        PRESSED,
        &settings(None),
        program,
        "Sidebar",
        post,
        about,
        100,
    );
    let row = (last_launch.entries(PRESSED).next()).expect("logged").id;
    flushed(&mut last_launch, &log_path(PRESSED).unwrap());

    let mut launched = Center::default();
    launched.open(PRESSED, row).expect("its row, off the disk");
    launched.follow_reads(PRESSED, READER);
    let opened = ReadMark::Notice {
        program: program.into(),
        tag: tag.into(),
        seen: change,
    };
    let owed = launched.reads_owed(PRESSED, READER, PAGE).unwrap();
    assert_eq!(owed.marks, [opened]);
}

fn review_of(change: u64) -> Filed {
    let (program, item, tag, link, thread, _) = REVIEW;
    (program, item, tag, link, thread, change)
}

#[test]
fn an_alert_is_seen_once_its_person_read_it_on_any_device_and_stays_to_be_told_until_it_is() {
    let mut laptop = Device::new();
    laptop.files(&ALL);
    assert!(laptop.alerts_seen().is_empty());
    laptop.center.shown(DEV, &room(8, Vec::new()));
    assert_eq!(laptop.alerts_seen(), [61]);
    let in_the_thread = ReadMark::Conversation(room(8, vec![(8, 9)]));
    laptop.takes(1, vec![in_the_thread]);
    assert_eq!(laptop.alerts_seen(), [61, 62], "read on another device");
    laptop.center.read_all_of(DEV, "forge", REVIEW.1);
    laptop.center.mark_all_read(DEV);
    assert_eq!(laptop.alerts_seen(), [61, 62, 63, 64]);

    clears_read(&mut laptop.center, DEV);
    laptop.starts_again();
    assert_eq!(laptop.alerts_seen(), [61, 62, 63, 64]);
    laptop.center.alerts_told(DEV, &[61, 62, 64]);
    laptop.starts_again();
    assert_eq!(laptop.alerts_seen(), [63]);
}

#[test]
fn every_alert_in_one_row_is_seen_with_it_and_a_later_one_waits_to_be() {
    let mut laptop = Device::new();
    laptop.files(&[REVIEW, review_of(70)]);
    looks_at(&mut laptop, "forge", REVIEW.1);
    laptop.files(&[review_of(71)]);
    assert_eq!((laptop.unread(), laptop.alerts_seen()), (1, vec![63, 70]));
    laptop.starts_again();
    looks_at(&mut laptop, "forge", REVIEW.1);
    assert_eq!(laptop.alerts_seen(), [63, 70, 71]);
}

#[test]
fn an_alert_that_came_while_its_person_looked_is_seen() {
    let mut laptop = Device::new();
    laptop.center.shown(DEV, &room(8, Vec::new()));
    (laptop.center).set_front(WindowKey(1), true, DEV, "forge", Some(REVIEW.1.into()));
    laptop.files(&ALL);
    assert_eq!(laptop.alerts_seen(), [61, 63]);
}

#[test]
fn an_alert_nobody_looked_at_is_not_seen_though_its_row_is_read() {
    let mut device = Device::new();
    let over = About {
        read: true,
        ..About::default()
    };
    device.file(&RELEASE, over.clone());
    device.files(&[REVIEW]);
    device.center.read_change(DEV, REVIEW.2);
    device.files(&[review_of(70)]);
    device.file(&review_of(71), over);
    assert_eq!(device.unread(), 0);
    looks_at(&mut device, "forge", REVIEW.1);
    device.center.mark_all_read(DEV);
    assert!(device.alerts_seen().is_empty());
}

#[test]
fn an_alert_one_instance_read_is_not_left_unread_by_what_another_wrote_later() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("dev.jsonl");
    let device = |path: &std::path::Path| Device {
        center: an_instance(path),
        path: path.to_owned(),
        _dir: tempfile::tempdir().unwrap(),
    };
    let (mut first, mut second) = (device(&path), device(&path));
    second.files(&[RELEASE]);
    second.center.mark_all_read(DEV);
    second.center.alerts_told(DEV, &[RELEASE.5]);
    flushed(&mut second.center, &path);
    first.files(&[RELEASE]);
    flushed(&mut first.center, &path);
    assert_eq!(device(&path).alerts_seen(), [RELEASE.5], "told once more");
}

fn drawn(device: &Device) -> Vec<Arc<Entry>> {
    device.center.entries(DEV).cloned().collect()
}

#[test]
fn a_row_read_moves_alone_and_leaves_what_a_screen_holds_as_it_was() {
    let mut device = Device::new();
    device.files(&ALL);
    let held = drawn(&device);
    device.center.open(DEV, row(&device, 63));
    let now = drawn(&device);
    let moved = now
        .iter()
        .zip(&held)
        .filter(|(now, held)| !Arc::ptr_eq(now, held));
    let moved: Vec<_> = moved
        .map(|(now, held)| (now.change, now.read, held.read))
        .collect();
    assert_eq!(moved, [(Some(63), true, false)]);
}

#[test]
fn mark_all_read_hands_back_what_it_read_and_nothing_twice() {
    let mut device = Device::new();
    device.files(&ALL);
    device.center.open(DEV, row(&device, 63));
    let read = device.center.mark_all_read(DEV);
    let changes: BTreeSet<_> = read.iter().filter_map(|entry| entry.change).collect();
    assert_eq!(changes, [61, 62, 64].into());
    assert_eq!(device.unread(), 0);
    assert!(device.center.mark_all_read(DEV).is_empty());
}
