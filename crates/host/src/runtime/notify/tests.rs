use std::time::{Duration, Instant};

use std::path::Path;
use std::sync::atomic::Ordering;

use super::center::{Center, CenterHandle, HOST, Notice, NoticeKind, UnreadTalk, read_log};
use super::chain_log::{READ_KEPT_FOR, log_path, stored_rows};
use super::settings::{FRONT_PREF, NOTIFY_PREF, OTHER_NETWORK_PREF, OpensIn, Permission, Settings};
use super::{checked, in_order};
use crate::contract::OsFacts;
use crate::runtime::WindowKey;
use ducktape_locale::Phrase;
use view_wire::{
    self as wire,
    methods::{self, Delivery, Notification},
};

mod pushed_messages;
mod pushed_notices;
mod read_parts;
mod reads;

const CHAIN: &str = "";
const DEV: &str = "test#12345678";
const POND: &str = "duckpond#725bcad1";
const POND_MESSAGE: &str =
    "duck://duckpond-725bcad1/@ducktape-industries/conversations/chat/room/r1/7";

fn unsaved(chain: &str) -> Center {
    let mut center = Center::default();
    center.open_log(chain, None);
    center
}

fn post(title: &str, tag: &str) -> Notification {
    Notification {
        title: title.into(),
        body: "b".into(),
        tag: tag.into(),
        link: String::new(),
        ..Default::default()
    }
}

/// The person is done with every read row that needs them no more.
fn clears_read(center: &mut Center, chain: &str) {
    let done: Vec<u64> = (center.entries(chain))
        .filter(|entry| entry.read && !entry.waiting)
        .map(|entry| entry.id)
        .collect();
    center.let_go(chain, &done);
}

fn asks(center: &Center, program: &str) -> bool {
    center
        .asking
        .contains(&super::settings::asked(CHAIN, program))
}

fn settings(permission: Option<Permission>) -> Settings {
    Settings {
        banners: true,
        in_front: false,
        views: (permission.into_iter())
            .flat_map(|permission| {
                let words = std::collections::BTreeMap::from([("chat".to_owned(), permission)]);
                [CHAIN, DEV, POND].map(|chain| (chain.to_owned(), words.clone()))
            })
            .collect(),
        other_network: Default::default(),
        unasked: None,
    }
}

#[test]
fn a_views_permission_decides_log_bar_or_banner() {
    let mut center = Center::default();
    let (posted, banner) = center.post(CHAIN, &settings(None), "chat", "Chat", post("a", ""), 0);
    assert_eq!((posted, banner.is_none()), (Delivery::Logged, true));
    assert!(asks(&center, "chat") && center.entries(CHAIN).count() == 1);

    let blocked = settings(Some(Permission::Block));
    let (posted, banner) = center.post(CHAIN, &blocked, "chat", "Chat", post("b", ""), 0);
    assert_eq!((posted, banner), (Delivery::Blocked, None));
    assert_eq!(
        center.entries(CHAIN).count(),
        1,
        "a blocked notice is not logged"
    );

    let silent = settings(Some(Permission::Silent));
    let (posted, banner) = center.post(CHAIN, &silent, "chat", "Chat", post("c", ""), 0);
    assert_eq!((posted, banner), (Delivery::Logged, None));

    let allowed = settings(Some(Permission::Allow));
    let (posted, banner) = center.post(CHAIN, &allowed, "chat", "Chat", post("d", "#room"), 0);
    assert_eq!(posted, Delivery::Banner);
    assert_eq!(
        banner.unwrap().tag,
        "chat/#room",
        "a view's tags are its own"
    );
    assert_eq!(center.unread(CHAIN), 3);

    let mut off = allowed.clone();
    off.banners = false;
    assert_eq!(
        center.post(CHAIN, &off, "chat", "Chat", post("e", ""), 0).0,
        Delivery::Logged
    );

    center.asking.clear();
    center.not_now.insert(super::settings::asked(CHAIN, "chat"));
    center.post(CHAIN, &settings(None), "chat", "Chat", post("f", ""), 0);
    assert!(!asks(&center, "chat"));
}

#[test]
fn an_ask_waits_until_its_program_says_seen_and_outlives_clearing_read() {
    let mut center = Center::default();
    let allowed = settings(Some(Permission::Allow));
    let ask = Notification {
        attention: true,
        ..post("ada asks you", "ask/r/1")
    };
    center.post(CHAIN, &allowed, "chat", "Chat", ask, 100);
    center.post(CHAIN, &allowed, "chat", "Chat", post("fyi", "#room"), 100);
    let waiting = |center: &Center| {
        center
            .entries(CHAIN)
            .filter(|entry| entry.waiting)
            .map(|entry| entry.tag.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(waiting(&center), ["ask/r/1"]);
    center.mark_all_read(CHAIN);
    clears_read(&mut center, CHAIN);
    assert_eq!(waiting(&center), ["ask/r/1"], "reading is not answering");
    assert_eq!(center.entries(CHAIN).count(), 1);
    assert!(center.read_tag(CHAIN, "chat", "ask/r/1"));
    assert!(waiting(&center).is_empty());
}

#[test]
fn a_pause_holds_every_banner_but_a_call_until_it_ends() {
    let mut center = Center::default();
    let allowed = settings(Some(Permission::Allow));
    center.paused_until = 200;
    let (held, banner) = center.post(CHAIN, &allowed, "chat", "Chat", post("a", "#a"), 100);
    assert_eq!((held, banner), (Delivery::Logged, None));
    let call = Notification {
        kind: NoticeKind::Call,
        until: 1_000,
        ..post("ringing", "call/1")
    };
    let (rang, _) = center.post(CHAIN, &allowed, "chat", "Chat", call, 100);
    assert_eq!(rang, Delivery::Banner, "a call rings through a pause");
    let (after, _) = center.post(CHAIN, &allowed, "chat", "Chat", post("b", "#b"), 200);
    assert_eq!(after, Delivery::Banner, "the pause ended");
    assert_eq!(
        center.entries(CHAIN).count(),
        3,
        "a paused notice is still logged"
    );
}

#[test]
fn the_focused_view_is_not_bannered_unless_show_is_set() {
    let mut center = Center::default();
    let window = WindowKey::unique();
    let mut allowed = settings(Some(Permission::Allow));
    center.set_front(window, true, CHAIN, "chat", None);
    assert_eq!(
        center.post(CHAIN, &allowed, "chat", "Chat", post("a", ""), 0),
        (Delivery::Logged, None)
    );
    allowed.in_front = true;
    assert_eq!(
        center
            .post(CHAIN, &allowed, "chat", "Chat", post("b", ""), 0)
            .0,
        Delivery::Banner
    );
    allowed.in_front = false;
    center.set_front(WindowKey::unique(), false, CHAIN, "", None);
    assert!(center.front.is_some());
    center.set_front(window, false, CHAIN, "", None);
    assert_eq!(
        center
            .post(CHAIN, &allowed, "chat", "Chat", post("c", ""), 0)
            .0,
        Delivery::Banner
    );
}

#[test]
fn every_notice_raises_its_banner_and_a_tag_folds_its_rows() {
    let mut center = Center::default();
    let unasked = Settings {
        unasked: Some(Permission::Allow),
        ..settings(None)
    };
    let raised: Vec<_> = (0..20)
        .filter_map(|nth| {
            let room = ["#general", "@ada"][nth as usize % 2];
            let post = post(&format!("mention {nth}"), room);
            center.post(CHAIN, &unasked, "chat", "Chat", post, nth).1
        })
        .collect();
    assert_eq!(raised.len(), 20, "no cap on a view's banners");
    let tags: std::collections::BTreeSet<_> = raised.iter().map(|it| it.tag.as_str()).collect();
    assert_eq!(
        tags,
        ["chat/#general", "chat/@ada"].into(),
        "the rooms' own only"
    );
    assert_eq!(center.entries(CHAIN).count(), 2, "one row per room");
    assert_eq!(center.entries(CHAIN).map(|row| row.count).sum::<u32>(), 20);
    assert!(center.asking.is_empty(), "no one to ask");
}

#[test]
fn notices_under_one_tag_fold_into_one_row() {
    let mut center = Center::default();
    let silent = settings(Some(Permission::Silent));
    center.post(CHAIN, &silent, "chat", "Chat", post("first", "#room"), 1);
    center.post(CHAIN, &silent, "chat", "Chat", post("other", ""), 2);
    let id = center.entries(CHAIN).last().unwrap().id;
    center.open(CHAIN, id);
    center.post(CHAIN, &silent, "chat", "Chat", post("second", "#room"), 3);
    center.post(CHAIN, &silent, "forge", "Forge", post("theirs", "#room"), 4);
    let rows: Vec<_> = center
        .entries(CHAIN)
        .map(|entry| (entry.title.as_str(), entry.count, entry.read))
        .collect();
    assert_eq!(
        rows,
        [
            ("theirs", 1, false),
            ("second", 2, false),
            ("other", 1, false)
        ]
    );
    center.mark_all_read(CHAIN);
    assert_eq!(center.unread(CHAIN), 0);
    center.post(CHAIN, &silent, "chat", "Chat", post("new", ""), 5);
    clears_read(&mut center, CHAIN);
    assert_eq!(center.entries(CHAIN).count(), 1);
}

#[test]
fn reading_a_tag_reads_only_the_views_own_rows_under_it() {
    let mut center = Center::default();
    let silent = settings(Some(Permission::Silent));
    center.post(CHAIN, &silent, "chat", "Chat", post("a", "#design"), 1);
    center.post(CHAIN, &silent, "chat", "Chat", post("b", "#design"), 2);
    center.post(CHAIN, &silent, "chat", "Chat", post("c", "@alice"), 3);
    center.post(CHAIN, &silent, "chat", "Chat", post("d", ""), 4);
    center.post(
        CHAIN,
        &silent,
        "forge",
        "Forge",
        post("theirs", "#design"),
        5,
    );
    assert!(center.read_tag(CHAIN, "chat", "#design"));
    let unread: Vec<_> = center
        .entries(CHAIN)
        .filter(|entry| !entry.read)
        .map(|entry| entry.title.as_str())
        .collect();
    assert_eq!(unread, ["theirs", "d", "c"]);
    assert!(
        !center.read_tag(CHAIN, "chat", "#design"),
        "nothing left to read"
    );
    assert!(
        !center.read_tag(CHAIN, "chat", ""),
        "an empty tag reads nothing"
    );
    assert_eq!(center.unread(CHAIN), 3);
}

#[test]
fn the_log_keeps_every_row_until_cleared() {
    let mut center = Center::default();
    let silent = settings(Some(Permission::Silent));
    for nth in 0..600 {
        center.post(
            CHAIN,
            &silent,
            "chat",
            "Chat",
            post(&nth.to_string(), ""),
            nth,
        );
    }
    center.post(CHAIN, &silent, "chat", "Chat", post("late", ""), 1 << 40);
    assert_eq!(center.entries(CHAIN).count(), 601);
    assert_eq!(center.entries(CHAIN).last().unwrap().title, "0");
}

#[test]
fn prefs_read_back_as_settings() {
    let device = |os_asks_notices, notices_show_in_front| OsFacts {
        os_asks_notices,
        notices_show_in_front,
        ..crate::contract::os().facts()
    };
    let [linux, mac, phone] = [device(false, true), device(true, true), device(true, false)];
    let read = Settings::of(&serde_json::json!({}), &linux);
    assert_eq!((read.banners, read.in_front), (true, true));
    assert_eq!(read.other_network, OpensIn::ThisWindow);
    assert_eq!(
        read.unasked, None,
        "Linux asks nobody, so the app asks per program"
    );
    let read = Settings::of(
        &serde_json::json!({
            NOTIFY_PREF: false, FRONT_PREF: "show", OTHER_NETWORK_PREF: "new_window",
            "networks": [{
                "network": "home", "genesis": "01".repeat(32), "nodes": [{ "url": "http://a" }],
                "notices": { "chat": "Silent", "forge": "nonsense" },
            }],
        }),
        &linux,
    );
    assert_eq!((read.banners, read.in_front), (false, true));
    assert_eq!(read.other_network, OpensIn::NewWindow);
    let here = crate::runtime::chain_named("home", &[1; 32]);
    assert_eq!(read.word(&here, "chat"), Some(Permission::Silent));
    assert_eq!(read.word(&here, "forge"), None);
    let hidden = Settings::of(&serde_json::json!({ FRONT_PREF: "hide" }), &linux);
    assert!(!hidden.in_front);
    let invalid = Settings::of(&serde_json::json!({ FRONT_PREF: null }), &linux);
    assert!(!invalid.in_front);
    assert!(!Settings::of(&serde_json::Value::Null, &linux).in_front);
    let shown = serde_json::json!({ FRONT_PREF: "show" });
    assert!(Settings::of(&shown, &phone).in_front);
    for (device, in_front) in [(mac, true), (phone, false)] {
        let read = Settings::of(&serde_json::json!({}), &device);
        assert_eq!(read.in_front, in_front);
        assert_eq!(
            read.unasked,
            Some(Permission::Allow),
            "the OS asked for the whole app, and a program unasked here was held back"
        );
    }
}

#[test]
fn a_post_is_words_a_tag_and_a_duck_link() {
    let full = Notification {
        title: "a".into(),
        body: "b".into(),
        tag: "t".into(),
        link: "duck://chat/room".into(),
        ..Default::default()
    };
    let mut bytes = wire::encode(&full);
    assert_eq!(wire::decode::<Notification>(&bytes).unwrap(), full);
    bytes.extend_from_slice(b"icon");
    assert!(wire::decode::<Notification>(&bytes).is_err());
    assert!(checked(Notification::default()).is_err());
    assert!(
        checked(Notification {
            link: "https://example.com".into(),
            ..full.clone()
        })
        .is_err()
    );
    assert!(
        checked(Notification {
            end_link: "https://example.com/leave".into(),
            ..full.clone()
        })
        .is_err()
    );
    let long = Notification {
        title: "가".repeat(4096),
        body: "b".repeat(1 << 16),
        link: format!("duck://{}", "x".repeat(4096)),
        ..full
    };
    assert_eq!(checked(long.clone()).unwrap(), long);
}

#[test]
fn a_views_banners_leave_in_order() {
    let (tell, told) = std::sync::mpsc::channel();
    let (open, gate) = std::sync::mpsc::channel::<()>();
    let mut gate = Some(gate);
    for nth in 0..10u64 {
        let tell = tell.clone();
        let gate = gate.take();
        in_order("order-test", move || {
            if let Some(gate) = gate {
                let _ = gate.recv();
            }
            tell.send(nth).unwrap();
        });
    }
    drop(open);
    drop(tell);
    assert_eq!(told.iter().collect::<Vec<_>>(), (0..10).collect::<Vec<_>>());
}

#[test]
fn a_log_cut_short_keeps_every_whole_record_and_is_written_whole_next() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("dev.jsonl");
    let silent = settings(Some(Permission::Silent));
    let _off = crate::perf::off_for_test();
    let mut center = Center::default();
    center.open_log(DEV, Some(path.clone()));
    center.post(DEV, &silent, "chat", "Chat", post("old", ""), 1);
    flushed(&mut center, &path);
    center.post(DEV, &silent, "chat", "Chat", post("torn", ""), 2);
    flushed(&mut center, &path);
    let whole = std::fs::read(&path).unwrap();
    std::fs::write(&path, &whole[..whole.len() - 3]).unwrap();
    let titles = |rows: Vec<super::Entry>| {
        rows.into_iter()
            .map(|entry| entry.title)
            .collect::<Vec<_>>()
    };
    assert_eq!(titles(stored_rows(&path)), ["old"]);

    let mut reopened = Center::default();
    reopened.open_log(DEV, Some(path.clone()));
    reopened.post(DEV, &silent, "chat", "Chat", post("new", ""), 3);
    flushed(&mut reopened, &path);
    assert_eq!(titles(stored_rows(&path)), ["old", "new"]);
    let kept = std::fs::read(&path).unwrap();
    assert_eq!(
        kept.iter().filter(|byte| **byte == b'\n').count(),
        2,
        "written whole, the torn record gone"
    );
}

#[test]
fn an_unreadable_log_is_not_saved_over() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("dev.jsonl");
    let silent = settings(Some(Permission::Silent));
    let _off = crate::perf::off_for_test();
    let mut center = Center::default();
    center.open_log(DEV, Some(path.clone()));
    center.post(DEV, &silent, "chat", "Chat", post("old", ""), 1);
    flushed(&mut center, &path);
    if !crate::backend::unreadable_for_test(&path) {
        return;
    }

    let mut reopened = Center::default();
    reopened.open_log(DEV, Some(path.clone()));
    reopened.post(DEV, &silent, "chat", "Chat", post("new", ""), 2);
    flushed(&mut reopened, &path);
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();

    assert_eq!(reopened.entries(DEV).count(), 1);
    let kept = stored_rows(&path);
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].title, "old");
}

fn flushed(center: &mut Center, path: &Path) {
    center.flush();
    settled(path);
}

fn settled(path: &Path) {
    let (tell, told) = std::sync::mpsc::channel();
    in_order(&path.to_string_lossy(), move || tell.send(()).unwrap());
    told.recv().unwrap();
}

#[test]
fn the_quit_drain_waits_for_a_queued_log_write() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("dev.jsonl");
    let _off = crate::perf::off_for_test();
    let mut center = Center::default();
    center.open_log(DEV, Some(path.clone()));
    let release = crate::runtime::kernel::tests::held(&path.to_string_lossy());
    let silent = settings(Some(Permission::Silent));
    center.post(DEV, &silent, "chat", "Chat", post("last", ""), 1);
    center.flush();
    assert!(!path.exists(), "the write waits behind the held job");

    let mut drained = std::pin::pin!(crate::runtime::kernel::drain());
    assert!(
        crate::runtime::kernel::tests::waiting(drained.as_mut()),
        "the drain is done while the log write is still queued"
    );
    release.send(()).unwrap();
    futures::executor::block_on(drained);
    let kept = stored_rows(&path);
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].title, "last");
}

#[test]
fn quitting_hands_the_log_over_before_it_drains() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("dev.jsonl");
    let _off = crate::perf::off_for_test();
    let center = CenterHandle::default();
    center.lock().open_log(DEV, Some(path.clone()));
    let silent = settings(Some(Permission::Silent));
    center
        .lock()
        .post(DEV, &silent, "chat", "Chat", post("last", ""), 1);
    let release = crate::runtime::kernel::tests::held(&path.to_string_lossy());

    let mut drained = std::pin::pin!(crate::runtime::quitting_among(
        Vec::new(),
        &center,
        Vec::new(),
        ()
    ));
    assert!(crate::runtime::kernel::tests::waiting(drained.as_mut()));
    release.send(()).unwrap();
    futures::executor::block_on(drained);
    let kept = stored_rows(&path);
    assert_eq!(kept.len(), 1, "the redraw's row is on disk when quit ends");
    assert_eq!(kept[0].title, "last");
}

#[test]
fn one_views_flood_leaves_the_other_views_rows() {
    let mut center = Center::default();
    let mut answered = settings(Some(Permission::Silent));
    (answered.views.entry(CHAIN.into()).or_default()).insert("forge".into(), Permission::Allow);
    for nth in 0..3 {
        center.post(
            CHAIN,
            &answered,
            "forge",
            "Forge",
            post(&format!("forge {nth}"), ""),
            nth,
        );
    }
    for nth in 0..600 {
        center.post(
            CHAIN,
            &answered,
            "chat",
            "Chat",
            post(&nth.to_string(), ""),
            10 + nth,
        );
    }
    let rows = |center: &Center, program: &str| {
        center
            .entries(CHAIN)
            .filter(|entry| entry.program == program)
            .map(|entry| entry.title.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(rows(&center, "forge"), ["forge 2", "forge 1", "forge 0"]);
    assert_eq!(rows(&center, "chat").len(), 600);
    let unanswered = settings(None);
    for nth in 0..600 {
        center.post(
            CHAIN,
            &unanswered,
            "spam",
            "Spam",
            post(&nth.to_string(), ""),
            700 + nth,
        );
    }
    assert!(asks(&center, "spam"), "the bar still asks");
    assert_eq!(rows(&center, "spam").len(), 600);
    assert_eq!(rows(&center, "forge").len(), 3);
}

#[test]
fn a_redraws_posts_read_the_prefs_once_and_write_the_log_once() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("dev.jsonl");
    let center = CenterHandle::default();
    crate::backend::note_endpoint(
        crate::backend::RecentEndpoint {
            url: "http://dev".into(),
            network: "dev".into(),
            genesis: Some([0xde; 32]),
            ..Default::default()
        },
        None,
    );
    let chain = crate::runtime::chain_named("dev", &[0xde; 32]);
    crate::backend::save_notices(&chain, |words| {
        words.insert("request-test".into(), "Silent".into());
    });
    center.lock().open_log(&chain, Some(path.clone()));
    let mut view = crate::runtime::kernel::tests::view();
    view.connection.chain = chain;
    let reads = crate::backend::prefs_reads();
    for id in 0..256 {
        let notice = wire::encode(&post(&id.to_string(), ""));
        super::post(&mut view, &center, id, &notice);
    }
    assert_eq!(
        crate::backend::prefs_reads() - reads,
        1,
        "prefs read per post"
    );
    assert!(
        !path.exists(),
        "the log was written before the redraw ended"
    );
    center.lock().flush();
    settled(&path);
    // Another center's worker also saves while this redraw is measured.
    let other_path = dir.path().join("@device.json");
    let mut other = Center::default();
    other.open_device_log(other_path.clone());
    other.post_host(Phrase::as_is("unrelated"), Phrase::default(), "", 0);
    settled(&other_path);
    assert_eq!(
        center.lock().saves.load(Ordering::Relaxed),
        1,
        "one write for the redraw's posts"
    );
    let kept = stored_rows(&path);
    assert_eq!(kept.len(), 256);
    assert_eq!(kept.last().unwrap().title, "255");
}

#[test]
fn request_ids_differ_within_and_across_processes() {
    let (first, second) = (super::request_id(), super::request_id());
    assert_ne!(first, second);
    let token = |id: &str| id.rsplit_once('-').unwrap().0.to_owned();
    assert_eq!(token(&first), token(&second), "one process, one token");
    assert_ne!(token(&first), "ducktape", "a token, not a bare count");
    let at = std::time::UNIX_EPOCH + Duration::from_secs(1_800_000_000);
    let token_of = super::process_token;
    assert_ne!(token_of(7, at), token_of(7, at + Duration::from_millis(1)));
    assert_ne!(token_of(7, at), token_of(8, at));
}

fn call(tag: &str, until: u64) -> Notification {
    Notification {
        kind: NoticeKind::Call,
        until,
        end_link: format!("duck://chat/{tag}/leave"),
        ..post("Ada is calling", tag)
    }
}

#[test]
fn a_wire_call_rings_as_a_call_and_is_over_at_its_until() {
    let mut center = Center::default();
    let allowed = settings(Some(Permission::Allow));
    let payload = wire::encode(&call("call/1", 100));
    let wire = wire::decode_asked::<Notification>(&payload).unwrap();
    let (posted, banner) = center.post(CHAIN, &allowed, "chat", "Chat", wire, 3);
    let banner = banner.unwrap();
    assert_eq!(posted, Delivery::Banner);
    assert_eq!(
        (banner.kind, banner.until, banner.tag.as_str()),
        (NoticeKind::Call, 100, "chat/call/1")
    );
    assert_eq!(banner.end_link, "duck://chat/call/1/leave");
    assert!(center.ring_over(CHAIN, "chat/call/1", 100));
}

#[test]
fn a_call_rings_allowed_and_every_time_before_the_persons_word() {
    let mut center = Center::default();
    let allowed = settings(Some(Permission::Allow));
    let (posted, banner) = center.post(CHAIN, &allowed, "chat", "Chat", call("call/1", 100), 4);
    let banner = banner.unwrap();
    assert_eq!(posted, Delivery::Banner);
    assert_eq!(
        (banner.kind, banner.tag.as_str()),
        (NoticeKind::Call, "chat/call/1")
    );

    let unasked = settings(None);
    let mut center = Center::default();
    let (posted, banner) = center.post(CHAIN, &unasked, "chat", "Chat", call("call/1", 100), 0);
    assert_eq!(
        (posted, banner.map(|notice| notice.kind)),
        (Delivery::Banner, Some(NoticeKind::Call))
    );
    assert!(asks(&center, "chat"), "the bar asks too");
    let (posted, banner) = center.post(CHAIN, &unasked, "chat", "Chat", call("call/1b", 100), 50);
    assert_eq!((posted, banner), (Delivery::Logged, None));
    let (posted, banner) = center.post(CHAIN, &unasked, "chat", "Chat", call("call/2", 200), 101);
    assert_eq!(
        (posted, banner.map(|notice| notice.tag)),
        (Delivery::Banner, Some("chat/call/2".to_owned())),
        "a second call rang unasked"
    );
    assert!(asks(&center, "chat"));
    super::settings::not_now(&mut center, CHAIN, "chat");
    let (posted, _) = center.post(CHAIN, &unasked, "chat", "Chat", call("call/2b", 300), 201);
    assert_eq!(posted, Delivery::Banner);
    assert!(!asks(&center, "chat"));
    let (posted, banner) = center.post(CHAIN, &unasked, "chat", "Chat", post("m", ""), 102);
    assert_eq!((posted, banner), (Delivery::Logged, None));
    let (posted, banner) = center.post(CHAIN, &unasked, "forge", "Forge", call("call/3", 100), 2);
    assert_eq!(posted, Delivery::Banner, "another view rings its own");
    assert!(banner.is_some());
    let silent = settings(Some(Permission::Silent));
    assert_eq!(
        center
            .post(CHAIN, &silent, "chat", "Chat", call("call/4", 100), 3)
            .0,
        Delivery::Logged
    );
    let blocked = settings(Some(Permission::Block));
    assert_eq!(
        center
            .post(CHAIN, &blocked, "chat", "Chat", call("call/5", 100), 4)
            .0,
        Delivery::Blocked
    );
}

#[test]
fn a_notice_past_its_until_is_logged_only() {
    let mut center = Center::default();
    let allowed = settings(Some(Permission::Allow));
    let (posted, banner) = center.post(CHAIN, &allowed, "chat", "Chat", call("call/1", 100), 100);
    assert_eq!((posted, banner), (Delivery::Logged, None));
    assert_eq!(center.entries(CHAIN).count(), 1, "still logged");
    let (posted, banner) = center.post(CHAIN, &allowed, "chat", "Chat", call("call/1", 101), 100);
    assert_eq!(posted, Delivery::Banner);
    assert_eq!(banner.unwrap().until, 101);
}

#[test]
fn a_banner_is_over_at_its_until_unless_its_tag_moved_on() {
    let mut center = Center::default();
    let allowed = settings(Some(Permission::Allow));
    center.post(CHAIN, &allowed, "chat", "Chat", call("call/1", 100), 0);
    assert!(center.ring_over(CHAIN, "chat/call/1", 100));
    assert!(!center.ring_over(CHAIN, "chat/call/1", 100), "over twice");

    center.post(CHAIN, &allowed, "chat", "Chat", call("call/1", 100), 0);
    center.post(CHAIN, &allowed, "chat", "Chat", call("call/1", 160), 100);
    assert!(
        !center.ring_over(CHAIN, "chat/call/1", 100),
        "the first ring's timer took the second down"
    );
    assert!(center.ring_over(CHAIN, "chat/call/1", 160));

    center.post(CHAIN, &allowed, "chat", "Chat", call("call/2", 100), 0);
    center.read_tag(CHAIN, "chat", "call/2");
    assert!(
        !center.ring_over(CHAIN, "chat/call/2", 100),
        "seen, it is down already"
    );

    center.post(CHAIN, &allowed, "chat", "Chat", call("call/3", 100), 0);
    center.post(CHAIN, &allowed, "chat", "Chat", post("plain", "call/3"), 0);
    assert!(
        !center.ring_over(CHAIN, "chat/call/3", 100),
        "a plain notice took the tag"
    );
}

#[test]
fn a_program_rings_one_call_at_a_time() {
    let mut center = Center::default();
    let allowed = settings(Some(Permission::Allow));
    let mut ring = |program: &str, tag: &str, until: u64, wall: i64| {
        center.post(CHAIN, &allowed, program, program, call(tag, until), wall)
    };
    assert_eq!(ring("chat", "call/1", 100, 0).0, Delivery::Banner);
    assert_eq!(
        ring("chat", "call/2", 100, 1),
        (Delivery::Logged, None),
        "a second call rang over the first"
    );
    assert_eq!(
        ring("chat", "call/1", 160, 2),
        (Delivery::Logged, None),
        "the standing call rang again"
    );
    assert_eq!(
        ring("forge", "call/1", 100, 3).0,
        Delivery::Banner,
        "another program's call"
    );
    center.read_tag(CHAIN, "chat", "call/1");
    let mut ring = |program: &str, tag: &str, until: u64, wall: i64| {
        center.post(CHAIN, &allowed, program, program, call(tag, until), wall)
    };
    assert_eq!(
        ring("chat", "call/2", 100, 4).0,
        Delivery::Banner,
        "seen, the next rings"
    );
    assert_eq!(
        ring("chat", "call/3", 200, 100).0,
        Delivery::Banner,
        "past its until, the next rings"
    );
    let plain = |(_, banner): (Delivery, Option<Notice>)| banner.map(|notice| notice.kind);
    assert_eq!(plain(ring("chat", "", 300, 101)), Some(NoticeKind::Notice));
}

#[test]
fn a_call_with_no_until_rings_alone_until_its_change_is_over_or_it_is_declined() {
    let mut center = Center::default();
    let allowed = settings(Some(Permission::Allow));
    let ring = |center: &mut Center, tag: &str, wall: i64| {
        let filed = super::center::About {
            change: Some(61),
            ..super::center::About::default()
        };
        let ask = call(tag, 0);
        let (posted, banner) =
            center.post_about(CHAIN, &allowed, "huddle", "Huddle", ask, filed, wall);
        (posted, banner.map(|notice| (notice.kind, notice.until)))
    };
    let rings = (Delivery::Banner, Some((NoticeKind::Call, 0)));
    let logged = (Delivery::Logged, None);
    assert_eq!(ring(&mut center, "ask/1", 0), rings);
    assert_eq!(
        ring(&mut center, "ask/2", 1_000_000),
        logged,
        "however long the first rang, a second call rang over it"
    );
    assert_eq!(
        center.read_change(CHAIN, "ask/1"),
        (vec!["huddle".to_owned()], true),
        "the caller hung up, or the ring ran out"
    );
    assert_eq!(ring(&mut center, "ask/2", 1_000_001), rings);
    center.declined(CHAIN, "huddle/ask/2");
    assert_eq!(ring(&mut center, "ask/3", 1_000_002), rings);
}

#[test]
fn a_declined_call_lets_its_program_ring_again() {
    const HUDDLE: &str = "ducktape-industries/huddle";
    let mut center = Center::default();
    let allowed = settings(Some(Permission::Allow));
    center.post(CHAIN, &allowed, HUDDLE, "Huddle", call("call/1", 100), 0);
    assert_eq!(
        center
            .post(CHAIN, &allowed, HUDDLE, "Huddle", call("call/2", 100), 1)
            .0,
        Delivery::Logged
    );
    center.declined(CHAIN, "ducktape-industries/huddle/call/1");
    assert_eq!(
        center
            .post(CHAIN, &allowed, HUDDLE, "Huddle", call("call/2", 100), 2)
            .0,
        Delivery::Banner,
        "the declined call still held its program"
    );
    assert!(
        !center.ring_over(CHAIN, "ducktape-industries/huddle/call/1", 100),
        "declined, it is down"
    );
}

#[test]
fn an_until_past_the_clock_sets_no_timer() {
    let timer = super::withdraw_at(
        CenterHandle::default(),
        "chat",
        (String::new(), "chat/call/1".into()),
        u64::MAX,
    );
    crate::runtime::kernel::handle()
        .block_on(timer)
        .expect("the timer panicked");
}

#[test]
fn a_calls_banner_is_withdrawn_at_its_until() {
    let center = CenterHandle::default();
    let allowed = settings(Some(Permission::Allow));
    let until = super::wall() as u64 + 2;
    let (_, banner) = center
        .lock()
        .post(CHAIN, &allowed, "chat", "Chat", call("call/1", until), 0);
    let banner = banner.unwrap();
    let timer = super::withdraw_at(
        center.clone(),
        "chat",
        (banner.chain.clone(), banner.tag.clone()),
        until,
    );
    let started = Instant::now();
    crate::runtime::kernel::handle().block_on(timer).unwrap();
    assert!(
        started.elapsed() > Duration::from_millis(50),
        "taken down before its until"
    );
    assert!(
        !center.lock().ring_over(CHAIN, &banner.tag, until),
        "the timer left it standing"
    );
}

fn pushed(change: u64, title: &str, tag: &str, link: &str) -> Notice {
    Notice {
        title: title.into(),
        body: "b".into(),
        tag: match tag.is_empty() {
            true => String::new(),
            false => format!("chat/{tag}"),
        },
        program: "chat".into(),
        link: link.into(),
        change: Some(change),
        ..Notice::default()
    }
}

fn filed(
    center: &mut Center,
    chain: &str,
    settings: &Settings,
    change: u64,
    notice: Notification,
) -> (Delivery, Option<Notice>) {
    let about = super::center::About {
        change: Some(change),
        ..super::center::About::default()
    };
    center.post_about(chain, settings, "chat", "Sidebar", notice, about, 160)
}

fn on_the_chain() -> super::Posting {
    super::Posting {
        stale: false,
        chain: CHAIN.into(),
    }
}

/// Hands `center` a notice of the `change` as a view's is. Done once its banner went to the OS, or is to go no more.
fn handed(center: &CenterHandle, title: &str, tag: &str, change: u64) -> impl Future<Output = ()> {
    let allowed = settings(Some(Permission::Allow));
    let about = super::center::About {
        change: Some(change),
        ..super::center::About::default()
    };
    let parts = ("chat", "Chat");
    let handed = super::deliver(
        &on_the_chain(),
        center,
        &allowed,
        parts,
        post(title, tag),
        about,
    );
    let (posted, raised) = handed.unwrap();
    assert_eq!(posted, Delivery::Banner);
    async move {
        super::delivered(posted, raised).await;
    }
}

fn asked_of(titles: [&str; 2]) -> Vec<String> {
    let asked = crate::contract::testing::banners_asked().into_iter();
    let asked = asked.map(|notice| notice.title);
    asked
        .filter(|title| titles.contains(&title.as_str()))
        .collect()
}

#[test]
fn a_banner_that_reads_first_holds_up_none_after_it_and_no_taking_down() {
    let (center, waits) = (CenterHandle::default(), crate::runtime::kernel::handle());
    let titles = ["reads its photo", "reads nothing"];
    let reads = crate::contract::testing::banner_reads(titles[0]);
    let photo = handed(&center, titles[0], "first/1", 1);
    waits.block_on(handed(&center, titles[1], "first/2", 2));
    assert_eq!(asked_of(titles), [titles[1]]);

    super::take_down(&on_the_chain(), [("chat".to_owned(), "first/2".to_owned())]);
    let (tell, told) = std::sync::mpsc::channel();
    in_order(&super::queue_of("chat"), move || tell.send(()).unwrap());
    told.recv().unwrap();
    let down = (CHAIN.to_owned(), "chat/first/2".to_owned());
    assert!(crate::contract::testing::banners_withdrawn().contains(&down));

    drop(reads);
    waits.block_on(photo);
    assert_eq!(asked_of(titles), [titles[1], titles[0]]);
}

#[test]
fn a_banner_goes_up_no_more_once_its_notice_was_read_meanwhile() {
    let (center, waits) = (CenterHandle::default(), crate::runtime::kernel::handle());
    let titles = ["read while it reads", "unread while it reads"];
    let reads = titles.map(crate::contract::testing::banner_reads);
    let read = handed(&center, titles[0], "meanwhile/1", 1);
    let unread = handed(&center, titles[1], "meanwhile/2", 2);
    assert!(center.lock().read_change(CHAIN, "meanwhile/1").1);
    drop(reads);
    waits.block_on(read);
    waits.block_on(unread);
    assert_eq!(asked_of(titles), [titles[1]]);
}

#[test]
fn a_notice_is_still_to_be_told_while_its_row_tells_it_unread_and_it_is_not_stale() {
    let allowed = settings(Some(Permission::Allow));
    let mut center = Center::default();
    let asks = |center: &mut Center, change: u64, until: u64| {
        let notice = Notification {
            until,
            ..post("ada asks", "ask/1")
        };
        let (_, banner) = filed(center, CHAIN, &allowed, change, notice);
        (center.logged(CHAIN).unwrap(), banner.unwrap())
    };
    let (row, first) = asks(&mut center, 1, 200);
    assert!(center.still_tells(row, &first, 199));
    assert!(!center.still_tells(row, &first, 200), "stale");

    let (later, second) = asks(&mut center, 2, 0);
    assert!(
        !center.still_tells(row, &first, 199),
        "a later one took its place"
    );
    assert!(center.still_tells(later, &second, 199));
    center.read_change(CHAIN, "ask/1");
    assert!(!center.still_tells(later, &second, 199), "read");

    let (row, third) = asks(&mut center, 3, 0);
    center.let_go(CHAIN, &[row]);
    assert!(!center.still_tells(row, &third, 199), "let go of");
}

fn rows(center: &Center) -> Vec<(String, u32, bool, i64)> {
    rows_in(center, CHAIN)
}

fn rows_in(center: &Center, chain: &str) -> Vec<(String, u32, bool, i64)> {
    center
        .entries(chain)
        .map(|entry| (entry.title.clone(), entry.count, entry.read, entry.at))
        .collect()
}

#[test]
fn a_pushed_notice_is_one_row_whoever_logs_it_again() {
    let silent = settings(Some(Permission::Silent));
    let mut center = Center::default();
    let notice = pushed(7, "ada asks", "ask/1", "duck://c/chat/room/7");
    assert!(center.carried(&silent, &notice, 100, false));
    let entry = center.entries(CHAIN).next().unwrap().clone();
    assert_eq!(
        (entry.program.as_str(), entry.tag.as_str()),
        ("chat", "ask/1"),
        "the row is under the view's own tag"
    );
    let asks = [("ada asks".into(), 1, false, 100)];
    assert!(
        !center.carried(&silent, &notice, 100, false),
        "read again, logged again"
    );
    assert_eq!(rows(&center), asks);

    let words = || post("ada asks", "ask/1");
    filed(&mut center, CHAIN, &silent, 7, words());
    assert_eq!(rows(&center), asks);
    assert!(
        !center.carried(&silent, &notice, 100, false),
        "read again once it was filed, logged again"
    );
    assert_eq!(rows(&center), asks);
    center.mark_all_read(CHAIN);
    assert!(
        !center.carried(&silent, &notice, 100, false),
        "read, then unread again"
    );

    let opened = pushed(8, "bob asks", "ask/2", "");
    assert!(center.carried(&silent, &opened, 120, true));
    filed(&mut center, CHAIN, &silent, 8, post("bob asks", "ask/2"));
    assert_eq!(
        rows(&center)[0],
        ("bob asks".into(), 1, true, 120),
        "opened, then unread again"
    );

    filed(&mut center, CHAIN, &silent, 9, words());
    assert_eq!(
        rows(&center)[0],
        ("ada asks".into(), 2, false, 160),
        "a later notice in the same words was taken for the one before"
    );
}

#[test]
fn a_pushed_notice_raises_no_second_banner() {
    let allow = settings(Some(Permission::Allow));
    let mut center = Center::default();
    let words = || post("ada asks", "ask/1");
    assert!(center.carried(&allow, &pushed(7, "ada asks", "ask/1", ""), 100, false));
    let (posted, banner) = filed(&mut center, CHAIN, &allow, 7, words());
    assert_eq!((posted, banner), (Delivery::Logged, None), "bannered twice");
    let (posted, banner) = filed(&mut center, CHAIN, &allow, 8, words());
    assert_eq!((posted, banner.is_some()), (Delivery::Banner, true));
}

#[test]
fn a_banner_of_what_a_program_posted_opens_its_row_and_logs_none() {
    let allow = settings(Some(Permission::Allow));
    let mut center = Center::default();
    let (_, banner) = center.post(CHAIN, &allow, "chat", "Chat", post("first", "#room"), 100);
    let banner = banner.expect("bannered");
    assert!(!center.carried(&allow, &banner, 101, false));
    assert_eq!(rows(&center), [("first".into(), 1, false, 100)]);
    assert!(center.carried(&allow, &banner, 101, true));
    assert_eq!(rows(&center), [("first".into(), 1, true, 100)]);

    let row = center.logged(CHAIN).unwrap();
    center.let_go(CHAIN, &[row]);
    for opened in [false, true] {
        assert!(!center.carried(&allow, &banner, 101, opened));
    }
    assert_eq!(rows(&center), []);
}

#[test]
fn what_the_os_lists_and_no_program_told_is_not_logged() {
    let silent = settings(Some(Permission::Silent));
    let blocked = settings(Some(Permission::Block));
    let mut center = Center::default();
    assert!(!center.carried(&blocked, &pushed(7, "no", "#x", ""), 300, false));
    let elsewhere = pushed(8, "no", "#y", "https://example.com");
    assert!(!center.carried(&silent, &elsewhere, 300, false));
    let more = Notice {
        tag: "more/chat".into(),
        ..pushed(9, "3 more from Chat", "", "")
    };
    assert!(!center.carried(&silent, &more, 300, false));
    assert_eq!(rows(&center), []);
}

#[test]
fn a_log_coming_in_and_another_chain_each_move_the_entries_rev() {
    const KEPT: &str = "kept-rows#1";
    let _off = crate::perf::off_for_test();
    let silent = settings(Some(Permission::Silent));
    let mut last_launch = Center::default();
    last_launch.post(KEPT, &silent, "chat", "Chat", post("kept", ""), 1);
    flushed(&mut last_launch, &log_path(KEPT).unwrap());

    let mut center = Center::default();
    let mut heard = center.heard();
    let before = center.entries_rev(KEPT);
    assert_eq!(center.entries(KEPT).count(), 0);
    center.hold(KEPT);
    assert_eq!(center.entries(KEPT).count(), 1);
    let held = center.entries_rev(KEPT);
    assert_ne!(held, before, "a log came in and the centre said nothing");
    assert!(heard.has_changed().unwrap(), "nobody following heard it");
    heard.mark_unchanged();
    center.hold(KEPT);
    assert_eq!(center.entries_rev(KEPT), held, "held already, and it moved");
    assert!(!heard.has_changed().unwrap());

    assert_ne!(
        center.entries_rev(CHAIN),
        held,
        "another chain's rows under the same rev"
    );
}

#[test]
fn a_pushed_notice_is_on_disk_for_the_next_launch() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("dev.jsonl");
    let _off = crate::perf::off_for_test();
    let mut center = Center::default();
    center.open_log(DEV, Some(path.clone()));
    let silent = settings(Some(Permission::Silent));
    let kept = Notice {
        chain: DEV.into(),
        ..pushed(7, "kept", "ask/1", "")
    };
    center.carried(&silent, &kept, 100, true);
    settled(&path);
    let mut relaunched = Center::default();
    relaunched.open_log(DEV, Some(path.clone()));
    assert_eq!(rows_in(&relaunched, DEV), [("kept".into(), 1, true, 100)]);
    filed(&mut relaunched, DEV, &silent, 7, post("kept", "ask/1"));
    assert_eq!(
        rows_in(&relaunched, DEV),
        [("kept".into(), 1, true, 100)],
        "opened from the OS, then unread again after a relaunch"
    );
    flushed(&mut relaunched, &path);
    let mut again = Center::default();
    again.open_log(DEV, Some(path));
    filed(&mut again, DEV, &silent, 8, post("kept", "ask/1"));
    assert_eq!(rows_in(&again, DEV), [("kept".into(), 2, false, 160)]);
}

#[test]
fn a_carried_notice_goes_in_the_log_of_its_links_network_alone() {
    let silent = settings(Some(Permission::Silent));
    let mut center = Center::default();
    for chain in [DEV, POND] {
        center.open_log(chain, None);
    }
    let mislabelled = Notice {
        chain: DEV.into(),
        ..pushed(7, "ada mentioned you", "#room", POND_MESSAGE)
    };
    for opened in [false, true] {
        assert!(!center.carried(&silent, &mislabelled, 100, opened));
    }
    assert_eq!(rows_in(&center, DEV), []);
    let labelled = Notice {
        chain: POND.into(),
        ..mislabelled
    };
    assert!(center.carried(&silent, &labelled, 100, false));
    let ada = |at| ("ada mentioned you".to_owned(), 1, false, at);
    assert_eq!(rows_in(&center, POND), [ada(100)]);

    let elsewhere = Notification {
        link: POND_MESSAGE.into(),
        ..post("ada mentioned you", "#room")
    };
    center.post(DEV, &silent, "chat", "Chat", elsewhere, 160);
    assert_eq!(
        rows_in(&center, DEV),
        [ada(160)],
        "a program's own notice links to any network"
    );
}

#[test]
fn a_log_opens_without_another_networks_notices_an_older_build_carried_into_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("dev.jsonl");
    let _off = crate::perf::off_for_test();
    let silent = settings(Some(Permission::Silent));
    let mut older = Center::default();
    older.open_log(POND, Some(path.clone()));
    for (change, title, link, at) in [(7, "ada", POND_MESSAGE, 100), (8, "bob", "", 110)] {
        let notice = Notice {
            chain: POND.into(),
            ..pushed(change, title, title, link)
        };
        assert!(older.carried(&silent, &notice, at, false));
    }
    let elsewhere = Notification {
        link: format!("{POND_MESSAGE}0"),
        ..post("cy", "cy")
    };
    older.post(POND, &silent, "chat", "Chat", elsewhere, 120);
    flushed(&mut older, &path);

    let kept = [("cy".into(), 1, false, 120), ("bob".into(), 1, false, 110)];
    let mut updated = Center::default();
    updated.open_log(DEV, Some(path.clone()));
    assert_eq!(rows_in(&updated, DEV), kept);
    assert_eq!(updated.unread(DEV), 2);
    flushed(&mut updated, &path);
    let mut on_disk = Center::default();
    on_disk.open_log(POND, Some(path));
    assert_eq!(rows_in(&on_disk, POND), kept, "the drop is on disk");
}

#[test]
fn the_pushes_remembered_until_they_are_filed_are_bounded() {
    let silent = settings(Some(Permission::Silent));
    let mut center = Center::default();
    let last = super::center::CARRIED_KEPT as u64;
    let name = |nth: u64| (format!("n{nth}"), format!("ask/{nth}"));
    for nth in 0..=last {
        let (title, tag) = name(nth);
        center.carried(&silent, &pushed(nth, &title, &tag, ""), 100, false);
    }
    let every: Vec<u64> = center.entries(CHAIN).map(|row| row.id).collect();
    center.let_go(CHAIN, &every);
    for nth in [0, last] {
        let (title, tag) = name(nth);
        filed(&mut center, CHAIN, &silent, nth, post(&title, &tag));
    }
    assert_eq!(
        rows(&center),
        [("n0".into(), 1, true, 160)],
        "the oldest outlived the bound, or one let go of came back"
    );
}

#[test]
fn the_hosts_rows_stand_beside_every_chains_in_a_file_of_their_own() {
    let dir = tempfile::tempdir().unwrap();
    let (device, chain) = (
        dir.path().join("@device.json"),
        dir.path().join("dev.jsonl"),
    );
    let _off = crate::perf::off_for_test();
    let titles = |center: &Center, chain: &str| {
        center
            .entries(chain)
            .map(|entry| entry.title.clone())
            .collect::<Vec<_>>()
    };
    let mut center = Center::default();
    center.open_device_log(device.clone());
    center.post_host(
        Phrase::as_is("Ducktape 2 is ready."),
        Phrase::as_is("Restart to update."),
        "update/ready",
        10,
    );
    assert_eq!(
        titles(&center, DEV),
        ["Ducktape 2 is ready."],
        "before any network"
    );
    let host = center.entries(DEV).next().unwrap().clone();
    assert!(host.host());
    assert_eq!(
        (host.program.as_str(), host.tag.as_str()),
        (HOST, "update/ready")
    );

    center.open_log(DEV, Some(chain.clone()));
    let silent = settings(Some(Permission::Silent));
    center.post(DEV, &silent, "chat", "Chat", post("hi", ""), 20);
    assert_eq!(titles(&center, DEV), ["hi", "Ducktape 2 is ready."]);
    center.post_host(
        Phrase::as_is("Ducktape 3 is ready."),
        Phrase::as_is("Restart to update."),
        "update/ready",
        30,
    );
    assert_eq!(titles(&center, DEV), ["Ducktape 3 is ready.", "hi"]);
    let rows: Vec<_> = center.entries(DEV).cloned().collect();
    assert_eq!(
        (rows[0].id, rows[0].count),
        (host.id, 1),
        "in the row's place"
    );
    assert_ne!(rows[0].id, rows[1].id);
    assert!(!rows[1].host());
    assert_eq!(center.unread(DEV), 2);
    assert_eq!(
        center.open(DEV, host.id).map(|entry| entry.title),
        Some("Ducktape 3 is ready.".into())
    );
    assert_eq!(center.unread(DEV), 1, "the chain's row is still unread");

    flushed(&mut center, &device);
    settled(&chain);
    let kept = |path: &Path| {
        read_log(path)
            .unwrap()
            .iter()
            .map(|entry| entry.title.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(kept(&device), ["Ducktape 3 is ready."]);
    let stored = stored_rows(&chain).into_iter().map(|entry| entry.title);
    assert_eq!(stored.collect::<Vec<_>>(), ["hi"]);
    center.open_log("other", None);
    assert_eq!(
        titles(&center, "other"),
        ["Ducktape 3 is ready."],
        "another network"
    );
    let mut next = Center::default();
    next.open_device_log(device.clone());
    assert_eq!(
        next.entries(DEV)
            .map(|entry| entry.read)
            .collect::<Vec<_>>(),
        [true],
        "the next start reads them back"
    );

    center.withdraw_host("update/ready");
    assert_eq!(titles(&center, DEV), ["hi"], "the chain's row stays");
    flushed(&mut center, &device);
    assert_eq!(kept(&device), Vec::<String>::new());
}

#[test]
fn a_post_from_a_view_its_network_moved_past_is_refused() {
    let chain = "held-net#1";
    let center = CenterHandle::of(chain);
    let mut view = crate::runtime::kernel::tests::view();
    view.program = "chat";
    view.connection.chain = chain.into();
    let payload = wire::encode(&post("ada", "#general"));
    let network = crate::runtime::kernel::tests::own_network();
    network.connection.lock().unwrap().rev += 1;
    super::post(&mut view, &center, 1, &payload);
    match view.pending.pop() {
        Some(view_wire::Event::Response {
            id: 1,
            result: Err(refusal),
            ..
        }) => assert_eq!(refusal.code, methods::refusal::STALE_CONNECTION),
        other => panic!("{other:?}"),
    }
    assert_eq!(center.lock().entries(chain).count(), 0, "logged anyway");
    view.connection.rev = network.connection.lock().unwrap().rev;
    super::post(&mut view, &center, 2, &payload);
    assert_eq!(center.lock().entries(chain).count(), 1);
}

#[test]
fn a_rows_click_opens_its_link_on_its_chains_network() {
    let chain = "row-click-chain#0a0b0c0d";
    let row = {
        let mut center = super::center().lock();
        let linkless = post("a", "");
        center.post(chain, &settings(None), "acme/notes", "Notes", linkless, 0);
        center.entries(chain).last().expect("logged").id
    };
    for place in [None, Some(OpensIn::ThisWindow), Some(OpensIn::NewWindow)] {
        let opened = super::opened(super::Click::Row {
            chain: chain.into(),
            row,
            opens_in: place,
        });
        let Some(super::Opened::Link {
            chain: shows,
            link,
            opens_in,
        }) = opened
        else {
            panic!("the row opens no link");
        };
        assert_eq!(
            (shows.as_deref(), link.as_str(), opens_in),
            (
                Some(chain),
                "duck://row-click-chain-0a0b0c0d/@acme/notes",
                place
            ),
            "not opened on its chain's network, in the place pressed"
        );
    }
    let gone = super::opened(super::Click::Row {
        chain: String::new(),
        row: u64::MAX,
        opens_in: None,
    });
    assert!(gone.is_none(), "a row no log holds");
}

#[test]
fn a_banner_pressed_before_its_networks_log_is_held_opens_its_row() {
    const PRESSED: &str = "pressed-at-launch#0b0b0b0b";
    let _off = crate::perf::off_for_test();
    let silent = settings(Some(Permission::Silent));
    let mut last_launch = Center::default();
    last_launch.post(PRESSED, &silent, "chat", "Chat", post("kept", ""), 100);
    let row = (last_launch.entries(PRESSED).next()).expect("logged").id;
    flushed(&mut last_launch, &log_path(PRESSED).unwrap());
    let mut launched = Center::default();
    assert!(!launched.holds(PRESSED));
    let opened = launched.open(PRESSED, row).expect("its row, off the disk");
    assert_eq!((opened.title.as_str(), opened.read), ("kept", true));
}

fn offered(center: &mut Center, settings: &Settings, post: Notification) -> Option<OpensIn> {
    let raised = center.post(CHAIN, settings, "chat", "Chat", post, 0).1;
    raised.expect("a banner").opens_in
}

#[test]
fn a_banner_of_a_network_the_console_does_not_show_has_a_button_for_the_other_place() {
    let mut center = Center::default();
    let here = settings(Some(Permission::Allow));
    let apart = Settings {
        other_network: OpensIn::NewWindow,
        ..here.clone()
    };
    let untold = offered(&mut center, &here, post("a", ""));
    assert_eq!(untold, None, "no console told of");
    center.console = Some(DEV.into());
    let button = offered(&mut center, &here, post("b", ""));
    assert_eq!(button, Some(OpensIn::NewWindow));
    let button = offered(&mut center, &apart, post("c", ""));
    assert_eq!(button, Some(OpensIn::ThisWindow));
    let ringing = offered(&mut center, &here, call("call/1", 100));
    assert_eq!(ringing, None, "a call has its own two buttons");
    center.console = Some(CHAIN.into());
    let shown = offered(&mut center, &here, post("d", ""));
    assert_eq!(shown, None, "the console shows it already");
}

fn words(said: &[(&str, &str)]) -> std::collections::BTreeMap<String, String> {
    (said.iter())
        .map(|(program, word)| ((*program).to_owned(), (*word).to_owned()))
        .collect()
}

#[test]
fn a_renamed_program_takes_its_old_ids_word_unless_it_has_one() {
    let mut said = words(&[
        ("chat", "Block"),
        ("forge", "Silent"),
        ("owner/forge", "Allow"),
    ]);
    let renames = [
        ("chat".to_owned(), "owner/chat".to_owned()),
        ("forge".to_owned(), "owner/forge".to_owned()),
        ("files".to_owned(), "owner/files".to_owned()),
    ];
    let after = words(&[
        ("chat", "Block"),
        ("owner/chat", "Block"),
        ("forge", "Silent"),
        ("owner/forge", "Allow"),
    ]);
    super::settings::carried(&mut said, &renames);
    assert_eq!(said, after);
    super::settings::carried(&mut said, &renames);
    assert_eq!(said, after, "once");
}

#[test]
fn a_program_renamed_twice_takes_its_newest_old_ids_word() {
    let mut said = words(&[("first", "Allow"), ("owner/second", "Block")]);
    let renames = [
        ("first".to_owned(), "owner/third".to_owned()),
        ("owner/second".to_owned(), "owner/third".to_owned()),
    ];
    super::settings::carried(&mut said, &renames);
    assert_eq!(said["owner/third"], "Block");
}

#[test]
fn a_call_row_rings_until_a_decline_whatever_its_until() {
    let mut center = Center::default();
    let allowed = settings(Some(Permission::Allow));
    center.post(CHAIN, &allowed, "chat", "Chat", call("call/1", 0), 3);
    center.post(CHAIN, &allowed, "chat", "Chat", post("m", "#room"), 4);
    let rung = |center: &Center| {
        center
            .entries(CHAIN)
            .map(|entry| (entry.tag.clone(), entry.rings, entry.read))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        rung(&center),
        [
            ("#room".to_owned(), false, false),
            ("call/1".to_owned(), true, false)
        ]
    );
    center.declined(CHAIN, "chat/call/1");
    assert_eq!(
        rung(&center),
        [
            ("#room".to_owned(), false, false),
            ("call/1".to_owned(), false, true)
        ]
    );
}

#[test]
fn a_banner_names_its_network_beside_its_title_and_folds_into_the_programs_row() {
    let allow = settings(Some(Permission::Allow));
    let mut center = Center::default();
    let chain = POND;
    center.open_log(chain, None);
    center.calls([(chain.to_owned(), "duckpond".to_owned())].into());
    let (posted, banner) = center.post(
        chain,
        &allow,
        "chat",
        "Chat",
        post("chief mentioned you", ""),
        100,
    );
    assert_eq!(posted, Delivery::Banner);
    let banner = banner.unwrap();
    assert_eq!(
        (banner.title.as_str(), banner.network.as_str()),
        ("chief mentioned you", "duckpond")
    );
    assert_eq!(banner.headline(), "chief mentioned you (duckpond)");
    assert!(
        !center.carried(&allow, &banner, 100, false),
        "its copy logged twice"
    );
    assert!(center.carried(&allow, &banner, 200, true));
    let rows: Vec<_> = center
        .entries(chain)
        .map(|entry| (entry.title.clone(), entry.read))
        .collect();
    assert_eq!(rows, [("chief mentioned you".to_owned(), true)]);
}

#[test]
fn a_banner_of_a_network_the_device_does_not_tell_apart_names_none() {
    let allow = settings(Some(Permission::Allow));
    let mut center = Center::default();
    center.open_log(POND, None);
    center.calls([("garage#1".to_owned(), "garage".to_owned())].into());
    let mut raised = |title: &str| {
        let post = post(title, title);
        let (_, banner) = center.post(POND, &allow, "chat", "Chat", post, 100);
        banner.unwrap()
    };
    let banner = raised("ada");
    assert_eq!(
        (banner.network.as_str(), banner.headline()),
        ("", "ada".into())
    );
    let untitled = Notice {
        network: "garage".into(),
        ..raised("")
    };
    assert_eq!(untitled.headline(), "garage");
}

#[test]
fn a_shown_place_reads_its_conversations_rows_up_to_it_and_never_goes_back() {
    let mut center = Center::default();
    let silent = settings(Some(Permission::Silent));
    let about = |room: &str, seq: u64| Notification {
        link: format!(
            "duck://duckpond-725bcad1/@ducktape-industries/conversations/chat/room/{room}/{seq}"
        ),
        ..post("m", &format!("message/{room}-{seq}"))
    };
    for (room, seq) in [("r1", 3), ("r1", 7), ("r2", 4)] {
        center.post(CHAIN, &silent, "chat", "Chat", about(room, seq), 0);
    }
    let shown = |read_to: u64, threads: Vec<(u64, u64)>, since: u64| methods::ReadPlace {
        conversation: "chat/room/r1".into(),
        read_to,
        threads,
        since,
        ..methods::ReadPlace::default()
    };
    assert_eq!(center.unread(CHAIN), 3);
    assert!(center.shown(CHAIN, &shown(5, Vec::new(), 0)).is_some());
    assert_eq!(
        center.unread(CHAIN),
        2,
        "only r1's row at or below 5 is read"
    );
    assert!(
        center.shown(CHAIN, &shown(4, Vec::new(), 0)).is_none(),
        "a place never goes back"
    );
    assert!(
        center
            .shown(CHAIN, &shown(5, vec![(2, 9), (6, 12)], 7))
            .is_some()
    );
    assert_eq!(
        center.unread(CHAIN),
        1,
        "since reads r1's row at 7; r2's stays unread"
    );
    assert_eq!(
        center.places(CHAIN, "chat", None).0,
        [shown(7, vec![(2, 9), (6, 12)], 7)],
        "thread cursors above since stay"
    );
    assert!(center.shown(CHAIN, &shown(7, Vec::new(), 10)).is_some());
    assert_eq!(
        center.places(CHAIN, "chat", None).0,
        [shown(10, vec![(6, 12)], 10)]
    );
}

#[test]
fn a_reply_is_read_by_its_thread_and_a_notice_already_read_lands_read() {
    let mut center = Center::default();
    let allow = settings(Some(Permission::Allow));
    let reply = |seq: u64| Notification {
        link: format!(
            "duck://duckpond-725bcad1/@ducktape-industries/conversations/chat/room/r1/{seq}"
        ),
        ..post("m", &format!("message/m{seq}"))
    };
    let in_thread = super::center::About {
        thread: Some(2),
        change: Some(61),
        ..super::center::About::default()
    };
    let place = |read_to: u64, threads: Vec<(u64, u64)>| methods::ReadPlace {
        conversation: "chat/room/r1".into(),
        read_to,
        threads,
        ..methods::ReadPlace::default()
    };
    center.post_about(
        CHAIN,
        &allow,
        "chat",
        "Sidebar",
        reply(8),
        in_thread.clone(),
        0,
    );
    assert_eq!(
        center.counts(CHAIN, "chat", None).0,
        [methods::NoticeCount {
            conversation: "chat/room/r1".into(),
            unread: 1,
        }],
        "a reply counts under its room's conversation"
    );
    center.shown(CHAIN, &place(9, Vec::new()));
    assert_eq!(
        center.unread(CHAIN),
        1,
        "the timeline past it leaves the reply unread"
    );
    center.shown(CHAIN, &place(9, vec![(2, 8)]));
    assert_eq!(center.unread(CHAIN), 0, "its thread read to it reads it");

    let (delivery, banner) =
        center.post_about(CHAIN, &allow, "chat", "Sidebar", reply(6), in_thread, 0);
    assert_eq!(
        (delivery, banner.is_none()),
        (methods::Delivery::Logged, true)
    );
    assert_eq!(
        center.unread(CHAIN),
        0,
        "a reply its thread already passed lands read"
    );

    let heard = super::center::About {
        change: Some(61),
        read: true,
        ..super::center::About::default()
    };
    let task = post("t", "task/1169");
    let (delivery, banner) = center.post_about(CHAIN, &allow, "task", "Sidebar", task, heard, 0);
    assert_eq!(
        (delivery, banner.is_none()),
        (methods::Delivery::Logged, true)
    );
    assert_eq!(
        center.unread(CHAIN),
        0,
        "a change the person heard of lands read"
    );
}

#[test]
fn rows_filed_from_changes_are_no_views_and_a_withdrawal_reads_them_anywhere() {
    let mut center = Center::default();
    let silent = settings(Some(Permission::Silent));
    let filed = super::center::About {
        change: Some(61),
        ..super::center::About::default()
    };
    let mention = post("m", "message/m5");
    center.post_about(CHAIN, &silent, "chat", "Sidebar", mention, filed.clone(), 0);
    let task = post("t", "task/1169");
    center.post_about(CHAIN, &silent, "task", "Sidebar", task, filed, 0);
    center.post(CHAIN, &silent, "chat", "Chat", post("g", "#general"), 0);
    assert_eq!(center.unread(CHAIN), 3);
    assert!(
        !center.read_tag(CHAIN, "chat", "message/m5"),
        "a view's seen never reads a row filed from a change"
    );
    assert_eq!(
        center.read_change(CHAIN, "message/m5"),
        (vec!["chat".to_owned()], true)
    );
    assert_eq!(center.unread(CHAIN), 2);
    assert_eq!(center.read_posted(CHAIN, "chat"), ["#general"]);
    assert_eq!(
        center.unread(CHAIN),
        1,
        "the task row filed from a change stays"
    );
}

#[test]
fn notice_counts_are_kept_as_rows_land_and_are_read_and_answer_only_what_moved() {
    let mut center = Center::default();
    let allow = settings(Some(Permission::Allow));
    let filed = super::center::About {
        change: Some(61),
        ..super::center::About::default()
    };
    let mention = |room: &str, seq: u64| Notification {
        link: format!(
            "duck://duckpond-725bcad1/@ducktape-industries/conversations/chat/room/{room}/{seq}"
        ),
        ..post("m", &format!("message/{room}-{seq}"))
    };
    let count = |conversation: &str, unread: u32| methods::NoticeCount {
        conversation: conversation.into(),
        unread,
    };
    let read_to = |read_to: u64| methods::ReadPlace {
        conversation: "chat/room/r1".into(),
        read_to,
        ..methods::ReadPlace::default()
    };
    for (room, seq) in [("r1", 3), ("r1", 4), ("r2", 2)] {
        let mention = mention(room, seq);
        center.post_about(CHAIN, &allow, "chat", "Sidebar", mention, filed.clone(), 0);
    }
    center.post(CHAIN, &allow, "task", "Task", post("t", "task/1"), 0);
    assert_eq!(center.unread(CHAIN), 4);
    let (every, moves) = center.counts(CHAIN, "chat", None);
    assert_eq!(every, [count("chat/room/r1", 2), count("chat/room/r2", 1)]);
    assert!(center.counts(CHAIN, "chat", Some(moves)).0.is_empty());
    assert!(
        center.counts(CHAIN, "task", None).0.is_empty(),
        "a row linking no conversation counts in none"
    );
    center.shown(CHAIN, &read_to(3));
    let (moved, moves) = center.counts(CHAIN, "chat", Some(moves));
    assert_eq!(moved, [count("chat/room/r1", 1)]);
    center.shown(CHAIN, &read_to(4));
    assert_eq!(
        center.counts(CHAIN, "chat", Some(moves)).0,
        [count("chat/room/r1", 0)],
        "an emptied count is told as 0"
    );
    assert_eq!(
        center.counts(CHAIN, "chat", None).0,
        [count("chat/room/r2", 1)]
    );
    assert_eq!(center.unread(CHAIN), 2);
}

#[test]
fn what_is_unread_stands_by_each_conversations_newest_notice_beside_the_newest_of_all() {
    let mut center = Center::default();
    let allow = settings(Some(Permission::Allow));
    assert_eq!(center.unread_talks(CHAIN), None, "its log is not held");
    let told = |center: &mut Center, room: &str, seq: u64, change: u64| {
        let mention = Notification {
            link: format!(
                "duck://duckpond-725bcad1/@ducktape-industries/conversations/chat/room/{room}/{seq}"
            ),
            ..post("m", &format!("message/{room}-{seq}"))
        };
        let about = super::center::About {
            change: Some(change),
            ..super::center::About::default()
        };
        center.post_about(CHAIN, &allow, "chat", "Chat", mention, about, change as i64);
    };
    let talk = |room: &str, change: u64| UnreadTalk {
        program: "chat".into(),
        conversation: format!("chat/room/{room}"),
        change,
        at: change as i64,
    };
    told(&mut center, "r1", 3, 61);
    told(&mut center, "r2", 2, 62);
    told(&mut center, "r1", 4, 63);
    let both = vec![talk("r2", 62), talk("r1", 63)];
    assert_eq!(center.unread_talks(CHAIN), Some((63, both)));
    let read = methods::ReadPlace {
        conversation: "chat/room/r1".into(),
        read_to: 4,
        ..methods::ReadPlace::default()
    };
    center.shown(CHAIN, &read);
    let one = vec![talk("r2", 62)];
    assert_eq!(center.unread_talks(CHAIN), Some((63, one)));
}

#[test]
fn read_places_answer_one_programs_conversations_then_only_what_moved() {
    let mut center = Center::default();
    let place = |conversation: &str, read_to: u64| methods::ReadPlace {
        conversation: conversation.into(),
        read_to,
        ..methods::ReadPlace::default()
    };
    center.shown(CHAIN, &place("chat/room/r1", 3));
    center.shown(CHAIN, &place("chat/room/r2", 4));
    center.shown(CHAIN, &place("@ducktape-industries/pages/page/p1", 5));
    let (every, moves) = center.places(CHAIN, "chat", None);
    assert_eq!(every, [place("chat/room/r1", 3), place("chat/room/r2", 4)]);
    assert!(center.places(CHAIN, "chat", Some(moves)).0.is_empty());
    center.shown(CHAIN, &place("chat/room/r2", 6));
    center.shown(CHAIN, &place("@ducktape-industries/pages/page/p1", 7));
    assert_eq!(
        center.places(CHAIN, "chat", Some(moves)).0,
        [place("chat/room/r2", 6)]
    );
    assert_eq!(
        center.places(CHAIN, "ducktape-industries/pages", None).0,
        [place("@ducktape-industries/pages/page/p1", 7)]
    );
    assert!(
        center.places("other", "chat", None).0.is_empty(),
        "another network's centre log keeps its own places"
    );
}

#[test]
fn a_store_of_thousands_saves_one_notice_without_writing_the_rest_again() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("dev.jsonl");
    let silent = settings(Some(Permission::Silent));
    let _off = crate::perf::off_for_test();
    let mut center = Center::default();
    center.open_log(DEV, Some(path.clone()));
    for nth in 0..3000 {
        center.post(
            DEV,
            &silent,
            "chat",
            "Chat",
            post(&format!("n{nth}"), ""),
            nth,
        );
    }
    flushed(&mut center, &path);
    let before = std::fs::read(&path).unwrap();

    center.post(DEV, &silent, "chat", "Chat", post("one more", ""), 3000);
    flushed(&mut center, &path);
    let after = std::fs::read(&path).unwrap();
    assert!(
        after.starts_with(&before),
        "the rows already kept are not written again"
    );
    let added = &after[before.len()..];
    assert_eq!(added.iter().filter(|byte| **byte == b'\n').count(), 1);
    let kept = stored_rows(&path);
    assert_eq!(kept.len(), 3001);
    assert_eq!(kept.last().unwrap().title, "one more");
}

#[test]
fn a_read_place_writes_only_its_conversations_rows() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("dev.jsonl");
    let silent = settings(Some(Permission::Silent));
    let _off = crate::perf::off_for_test();
    let link = |room: u32, seq: u64| {
        format!(
            "duck://duckpond-725bcad1/@ducktape-industries/conversations/chat/room/r{room}/{seq}"
        )
    };
    let mut center = Center::default();
    center.open_log(DEV, Some(path.clone()));
    for room in 0..500 {
        for seq in [3, 7] {
            let notice = Notification {
                link: link(room, seq),
                ..post("m", &format!("message/r{room}-{seq}"))
            };
            center.post(DEV, &silent, "chat", "Chat", notice, 0);
        }
    }
    flushed(&mut center, &path);
    let before = std::fs::read(&path).unwrap().len();

    let place = methods::ReadPlace {
        conversation: "chat/room/r42".into(),
        read_to: 5,
        ..methods::ReadPlace::default()
    };
    assert!(center.shown(DEV, &place).is_some());
    flushed(&mut center, &path);
    let after = std::fs::read(&path).unwrap();
    let records: Vec<serde_json::Value> = after[before..]
        .split(|byte| *byte == b'\n')
        .filter(|line| !line.is_empty())
        .map(|line| serde_json::from_slice(line).unwrap())
        .collect();
    let rows: Vec<&str> = (records.iter())
        .filter_map(|record| record["row"]["entry"]["link"].as_str())
        .collect();
    let places: Vec<&str> = (records.iter())
        .filter_map(|record| record["place"]["conversation"].as_str())
        .collect();
    assert_eq!(rows, [link(42, 3)]);
    assert_eq!(places, ["chat/room/r42"]);
    assert_eq!(records.len(), 2);
    assert_eq!(center.unread(DEV), 999);
}

fn an_instance(path: &Path) -> Center {
    let mut center = Center::default();
    center.open_log(DEV, Some(path.to_owned()));
    center
}

fn logs(center: &mut Center, path: &Path, title: &str, tag: &str, at: i64) {
    let silent = settings(Some(Permission::Silent));
    center.post(DEV, &silent, "chat", "Chat", post(title, tag), at);
    flushed(center, path);
}

#[test]
fn two_instances_log_two_notices_as_two_rows_and_one_as_one() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("dev.jsonl");
    let _off = crate::perf::off_for_test();
    let (mut first, mut second) = (an_instance(&path), an_instance(&path));
    logs(&mut first, &path, "both heard", "#room", 100);
    logs(&mut second, &path, "both heard", "#room", 101);
    logs(&mut first, &path, "both heard, no tag", "", 102);
    logs(&mut second, &path, "both heard, no tag", "", 102);
    logs(&mut first, &path, "the first alone", "", 103);
    logs(&mut second, &path, "the second alone", "", 104);
    logs(&mut second, &path, "the second alone", "", 105);
    let row = |title: &str, at: i64| (title.to_owned(), 1, false, at);
    assert_eq!(
        rows_in(&an_instance(&path), DEV),
        [
            row("the second alone", 105),
            row("the second alone", 104),
            row("the first alone", 103),
            row("both heard, no tag", 102),
            row("both heard", 101),
        ]
    );
}

#[test]
fn what_one_instance_reads_stays_read_and_what_it_clears_takes_nothing_newer() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("dev.jsonl");
    let _off = crate::perf::off_for_test();
    let (mut first, mut second) = (an_instance(&path), an_instance(&path));
    logs(&mut first, &path, "ada", "#room", 100);
    logs(&mut second, &path, "ada", "#room", 101);
    first.mark_all_read(DEV);
    flushed(&mut first, &path);
    logs(&mut second, &path, "elsewhere", "#other", 102);
    let read = |title: &str| {
        let kept = rows_in(&an_instance(&path), DEV);
        kept.into_iter()
            .find(|row| row.0 == title)
            .map(|row| (row.1, row.2))
    };
    assert_eq!(read("ada"), Some((1, true)), "read, then unread again");

    logs(&mut second, &path, "bob", "#room", 200);
    clears_read(&mut first, DEV);
    flushed(&mut first, &path);
    assert_eq!(read("bob"), Some((2, false)), "cleared with an older one");
    second.mark_all_read(DEV);
    clears_read(&mut second, DEV);
    flushed(&mut second, &path);
    assert_eq!(read("bob"), None);
}

#[test]
fn a_notice_under_the_tag_of_one_dropped_in_the_same_save_lands_unread() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("dev.jsonl");
    let _off = crate::perf::off_for_test();
    let mut center = an_instance(&path);
    logs(&mut center, &path, "old", "#room", 1);
    center.mark_all_read(DEV);
    flushed(&mut center, &path);
    logs(&mut center, &path, "new", "#room", 2 + READ_KEPT_FOR);
    let new = ("new".to_owned(), 1, false, 2 + READ_KEPT_FOR);
    assert_eq!(rows_in(&an_instance(&path), DEV), [new]);
}

#[test]
fn records_kept_twice_read_as_kept_once() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("dev.jsonl");
    let _off = crate::perf::off_for_test();
    let mut center = an_instance(&path);
    logs(&mut center, &path, "ada", "#room", 1);
    logs(&mut center, &path, "cy", "", 2);
    center.mark_all_read(DEV);
    clears_read(&mut center, DEV);
    flushed(&mut center, &path);
    logs(&mut center, &path, "bob", "#room", 3);
    let once = rows_in(&an_instance(&path), DEV);
    assert_eq!(once, [("bob".to_owned(), 1, false, 3)]);
    let kept = std::fs::read(&path).unwrap();
    std::fs::write(&path, [&kept[..], &kept].concat()).unwrap();
    assert_eq!(rows_in(&an_instance(&path), DEV), once);
}

#[test]
fn a_notice_drops_the_read_rows_awaiting_no_reply_older_than_a_week() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("dev.jsonl");
    let silent = settings(Some(Permission::Silent));
    let _off = crate::perf::off_for_test();
    let mut center = Center::default();
    center.open_log(DEV, Some(path.clone()));
    let now = 10 * READ_KEPT_FOR;
    let past = now - READ_KEPT_FOR;
    let read = || super::center::About {
        read: true,
        ..super::center::About::default()
    };
    let unread = super::center::About::default;
    let ask = |title: &str| Notification {
        attention: true,
        ..post(title, "")
    };
    let rows = [
        (post("read, past a week", ""), read(), past - 1),
        (post("unread, past a week", ""), unread(), past - 1),
        (ask("read, awaiting a reply"), read(), past - 1),
        (post("read a week ago to the second", ""), read(), past),
        (post("read today", ""), read(), now - 1),
        (post("new", ""), unread(), now),
    ];
    for (notice, about, at) in rows {
        center.post_about(DEV, &silent, "chat", "Chat", notice, about, at);
    }
    let kept = [
        "new",
        "read today",
        "read a week ago to the second",
        "read, awaiting a reply",
        "unread, past a week",
    ];
    let titles = |center: &Center| {
        (center.entries(DEV))
            .map(|entry| entry.title.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(titles(&center), kept);
    flushed(&mut center, &path);
    let mut reopened = Center::default();
    reopened.open_log(DEV, Some(path));
    assert_eq!(titles(&reopened), kept, "the drop is on disk");
}

#[test]
fn a_banners_row_is_the_one_its_post_wrote_whatever_came_later_from_other_clocks() {
    let mut center = Center::default();
    let allowed = settings(Some(Permission::Allow));
    let silent = settings(Some(Permission::Silent));
    center.carried(
        &silent,
        &pushed(7, "from the push host", "#ahead", ""),
        500,
        false,
    );
    let (posted, banner) = center.post(CHAIN, &allowed, "chat", "Chat", post("here", "#now"), 100);
    assert_eq!((posted, banner.is_some()), (Delivery::Banner, true));
    let row = center.logged(CHAIN).expect("the post logged a row");
    assert_eq!(
        center.open(CHAIN, row).map(|entry| entry.title),
        Some("here".into()),
        "the banner opens its own notice, not the carried row timed after it"
    );
}

#[test]
fn a_notice_into_a_conversation_alerts_under_the_conversation() {
    let notice = |link: &str, kind| Notice {
        program: "chat".into(),
        tag: "chat/message/m7".into(),
        link: link.into(),
        kind,
        ..Notice::default()
    };
    let message = "duck://duckpond-725bcad1/@ducktape-industries/conversations/chat/room/r1/7";
    assert_eq!(
        notice(message, NoticeKind::Notice).group(),
        "chat/chat/room/r1"
    );
    assert_eq!(
        notice(message, NoticeKind::Call).group(),
        "chat/message/m7",
        "a call rings under its own tag"
    );
    let change = "duck://duckpond-725bcad1/forge/app/change/7";
    assert_eq!(
        notice(change, NoticeKind::Notice).group(),
        "chat/message/m7"
    );
}

#[test]
fn what_is_unread_everywhere_is_every_networks_and_the_devices_own_once() {
    let mut center = unsaved("away#0b0b0b0b");
    let silent = settings(Some(Permission::Silent));
    for (chain, tag) in [(CHAIN, "a"), (CHAIN, "b"), ("away#0b0b0b0b", "a")] {
        let about = super::center::About::default();
        center.post_about(chain, &silent, "task", "Task", post("n", tag), about, 5);
    }
    center.post_host(Phrase::as_is("a file was saved"), Phrase::default(), "", 6);
    assert_eq!(center.unread(CHAIN), 3);
    assert_eq!(center.unread("away#0b0b0b0b"), 2);
    assert_eq!(center.unread_everywhere(), 4);
    center.mark_all_read(CHAIN);
    let device = center.unread(CHAIN);
    assert_eq!(center.unread_everywhere(), 1 + device);

    let mut one_key = |chain: &str| {
        let tag = format!("{}{chain}", super::ONLY_KEY);
        center.post_host(Phrase::as_is("one key"), Phrase::default(), &tag, 7);
        center.unread_everywhere()
    };
    assert_eq!(one_key("far#0c0c0c0c"), 1 + device, "no list here shows it");
    assert_eq!(one_key("away#0b0b0b0b"), 2 + device);
}

#[test]
fn an_items_unread_notices_are_kept_and_its_focused_view_reads_its_own() {
    let mut center = Center::default();
    let silent = settings(Some(Permission::Silent));
    let about = super::center::About {
        item: "1169".into(),
        title: "Notifications".into(),
        ..super::center::About::default()
    };
    let notice = |tag: &str, link: &str| Notification {
        link: link.into(),
        ..post("n", tag)
    };
    let task = "duck://duckpond-725bcad1/@ducktape-industries/task/1169";
    let message = "duck://duckpond-725bcad1/@ducktape-industries/conversations/task/task/1169/3";
    center.post_about(
        CHAIN,
        &silent,
        "task",
        "Task",
        notice("a", task),
        about.clone(),
        5,
    );
    center.post_about(
        CHAIN,
        &silent,
        "task",
        "Task",
        notice("m3", message),
        about.clone(),
        7,
    );
    assert_eq!(
        center.unread_items(CHAIN),
        [super::center::UnreadItem {
            program: "task".into(),
            item: "1169".into(),
            title: "Notifications".into(),
            unread: 2,
            posted: 7,
        }]
    );
    let window = WindowKey::unique();
    assert!(center.set_front(window, true, CHAIN, "task", Some("1169".into())));
    assert_eq!(
        center.unread_items(CHAIN)[0].unread,
        1,
        "the focused item reads its own notice, not its conversation's"
    );
    center.post_about(
        CHAIN,
        &silent,
        "task",
        "Task",
        notice("b", task),
        about.clone(),
        9,
    );
    assert_eq!(
        center.unread_items(CHAIN)[0].unread,
        1,
        "a notice of the item in front lands read"
    );
    let place = methods::ReadPlace {
        conversation: "task/task/1169".into(),
        read_to: 3,
        ..methods::ReadPlace::default()
    };
    center.shown(CHAIN, &place);
    assert!(center.unread_items(CHAIN).is_empty());
    assert!(
        !center.set_front(window, true, CHAIN, "task", Some("1169".into())),
        "nothing was left to read"
    );
}

#[test]
fn closing_an_item_reads_every_notice_about_it_and_names_the_banners_to_take_down() {
    let mut center = Center::default();
    let silent = settings(Some(Permission::Silent));
    let about = |item: &str| super::center::About {
        item: item.into(),
        ..super::center::About::default()
    };
    let notice = |tag: &str, link: &str| Notification {
        link: link.into(),
        ..post("n", tag)
    };
    let room = "duck://duckpond-725bcad1/@ducktape-industries/conversations/chat/room/r1/3";
    center.post_about(
        CHAIN,
        &silent,
        "chat",
        "Chat",
        notice("message/m3", room),
        about("r1"),
        1,
    );
    center.post_about(
        CHAIN,
        &silent,
        "chat",
        "Chat",
        notice("pin", ""),
        about("r1"),
        2,
    );
    center.post_about(
        CHAIN,
        &silent,
        "chat",
        "Chat",
        notice("other", ""),
        about("r2"),
        3,
    );
    let taken = center.read_all_of(CHAIN, "chat", "r1");
    assert_eq!(
        taken,
        [
            ("chat".to_owned(), "chat/room/r1".to_owned()),
            ("chat".to_owned(), "message/m3".to_owned()),
            ("chat".to_owned(), "pin".to_owned()),
        ]
    );
    let left: Vec<String> = (center.unread_items(CHAIN).into_iter())
        .map(|item| item.item)
        .collect();
    assert_eq!(left, ["r2"], "another item's notice stays unread");
    assert!(
        center.read_all_of(CHAIN, "chat", "r1").is_empty(),
        "nothing is left to read"
    );
}

#[test]
fn a_word_and_a_rename_on_one_network_are_none_on_another_of_its_name() {
    let [here, there] = [[1; 32], [2; 32]].map(|genesis| {
        crate::backend::note_endpoint(
            crate::backend::RecentEndpoint {
                url: format!("http://node{}", genesis[0]),
                network: "home".into(),
                genesis: Some(genesis),
                ..Default::default()
            },
            None,
        );
        crate::runtime::chain_named("home", &genesis)
    });
    let mut center = Center::default();
    let on = |center: &mut Center, chain: &str, program: &'static str| {
        let now = Settings::kept();
        center
            .post(chain, &now, program, "Chat", post("a", ""), 0)
            .0
    };
    assert_eq!(on(&mut center, &here, "chat"), Delivery::Logged);
    assert_eq!(on(&mut center, &there, "chat"), Delivery::Logged);
    super::settings::set_permission(&mut center, &here, "chat", Permission::Allow);
    assert_eq!(center.asking.len(), 1, "the other network's bar went too");
    assert_eq!(on(&mut center, &here, "chat"), Delivery::Banner);
    assert_eq!(on(&mut center, &there, "chat"), Delivery::Logged);

    let renames = [("chat".to_owned(), "owner/chat".to_owned())];
    super::settings::carry_permissions(&there, &renames);
    assert_eq!(on(&mut center, &here, "owner/chat"), Delivery::Logged);
    super::settings::carry_permissions(&here, &renames);
    assert_eq!(on(&mut center, &here, "owner/chat"), Delivery::Banner);
    assert_eq!(on(&mut center, &there, "owner/chat"), Delivery::Logged);
}
