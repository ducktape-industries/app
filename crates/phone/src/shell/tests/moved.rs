//! A phone that moves from one network to another: the one it left goes, and a notice is told, listed, counted
//! and opened on the network it came from, whichever is on screen. That it goes is asked in a process of its own:
//! another test's walk over every open network (`runtime::roster::networks`) holds each one while it reads it.
use super::*;
use crate::os::{BANNERED, OsNotice, PhoneBanners};
use ducktape_host::contract::Banners as _;
use ducktape_host::runtime::notify::{CenterHandle, Click, Notice, Settings};
use ducktape_host::session::SessionState;
use view_wire::methods::Notification;

const HERE: (&str, &str) = ("testkit", "http://127.0.0.1:2");
const FAR: (&str, &str) = ("far", "http://127.0.0.1:4");

/// What the Notifications tab shows: whose it says it is, its rows, and how many are unread, on it and on its tab.
#[derive(Debug, PartialEq)]
struct Listed {
    network: String,
    rows: Vec<String>,
    unread: usize,
    dot: bool,
}

fn listed(network: &str, rows: &[&str], unread: usize) -> Listed {
    Listed {
        network: network.into(),
        rows: rows.iter().map(|row| (*row).to_owned()).collect(),
        unread,
        dot: unread > 0,
    }
}

struct Moving {
    root: Entity<Root>,
    center: CenterHandle,
}

impl Moving {
    fn on_here(
        kept: &std::path::Path,
        cx: &mut TestAppContext,
    ) -> (Self, gpui_kit::AnyWindowHandle) {
        let (root, shared, window) = on_testkit(kept, HERE.1, FAR.1, cx);
        cx.update(|cx| log_on_connect(&shared, cx));
        BANNERED.with(|bannered| bannered.borrow_mut().clear());
        let center = (shared.notifications).read_with(cx, |it, _| it.center().clone());
        (Self { root, center }, window)
    }

    /// A program's notifier on `network` posts `said`: the banner this phone is to raise of it.
    fn posts(&self, (network, _): (&str, &str), said: &str, at: i64) -> (Notice, Click) {
        let settings = Settings {
            banners: true,
            in_front: false,
            views: Default::default(),
            other_network: Default::default(),
            unasked: Some(Permission::Allow),
        };
        let chain = chain_of(network);
        let post = Notification {
            title: said.into(),
            body: "said".into(),
            tag: said.into(),
            link: ducklink::mint(&chain, PROGRAM, &["room", said]).expect("a link"),
            ..Default::default()
        };
        let mut center = self.center.lock();
        let (_, raised) = center.post(&chain, &settings, PROGRAM, "Test", post, at);
        let row = center.logged(&chain).expect("the row logged");
        let click = Click::Row {
            chain,
            row,
            opens_in: None,
        };
        (raised.expect("a banner"), click)
    }

    fn in_hand(&self, cx: &mut VisualTestContext) -> Shared {
        cx.update(|_, cx| cx.global::<Phone>().shared.clone())
    }

    fn leaves_for(&self, (network, origin): (&str, &str), cx: &mut VisualTestContext) {
        let left = self.in_hand(cx);
        left.session.update(cx, |_, cx| {
            cx.emit(Elsewhere {
                origin: origin.into(),
                chain: chain_of(network),
                answered: None,
            })
        });
        run_out(cx);
        let there = self.in_hand(cx);
        assert_ne!(there.session, left.session, "the phone stayed");
    }

    fn lands_on(&self, (network, origin): (&str, &str), cx: &mut VisualTestContext) {
        let there = self.in_hand(cx);
        let landed = SessionState {
            connected: true,
            connected_rpc: origin.into(),
            network: network.into(),
            chain: chain_of(network),
            ..SessionState::default()
        };
        there.net.network.bind_for_test(&landed.chain);
        there.session.update(cx, |session, cx| {
            session.seed(landed, cx);
            cx.emit(SessionEvent::Connected {
                origin: origin.into(),
            });
        });
        run_out(cx);
    }

    /// The OS hands its list over, as it does each time the app comes to the front.
    fn comes_to_the_front(&self, cx: &mut VisualTestContext) {
        let listed = BANNERED.with(|bannered| bannered.borrow().clone());
        for payload in listed {
            let notice = OsNotice::of(&payload, 1, false, false).expect("a notice");
            cx.update(|_, cx| os_notice(notice, cx));
        }
        run_out(cx);
    }

    fn shows(&self, cx: &mut VisualTestContext) -> Listed {
        let screen = self.in_hand(cx).screen;
        screen.update(cx, |screen, cx| screen.set(Screen::Desk, cx));
        run_out(cx);
        click("tab/notifications", cx);
        let logged: Vec<_> = {
            let center = self.center.lock();
            let chains = [HERE, FAR].map(|(network, _)| chain_of(network));
            (chains.iter())
                .flat_map(|chain| center.entries(chain).cloned())
                .collect()
        };
        let rows = (logged.iter())
            .filter(|row| {
                let drawn = format!("notifications/{}", row.id).leak();
                cx.debug_bounds(drawn).is_some()
            })
            .map(|row| row.title.clone())
            .collect();
        let (network, unread) = self.root.read_with(cx, |root, cx| {
            (
                root.drawn.heading(cx).network.clone(),
                root.drawn.unread(cx),
            )
        });
        Listed {
            network,
            rows,
            unread,
            dot: cx.debug_bounds("tab/notifications/dot").is_some(),
        }
    }
}

fn raise((notice, click): (Notice, Click)) {
    PhoneBanners.post(&notice, Some(click));
}

#[gpui_kit::test]
fn a_notice_is_listed_on_the_network_it_came_from_alone(cx: &mut TestAppContext) {
    let kept = tempfile::tempdir().expect("a folder");
    let (phone, window) = Moving::on_here(kept.path(), cx);
    let cx = &mut VisualTestContext::from_window(window, cx);
    raise(phone.posts(HERE, "before", 100));
    let while_leaving = phone.posts(HERE, "while-leaving", 110);
    let once_landed = phone.posts(HERE, "once-landed", 120);

    phone.leaves_for(FAR, cx);
    raise(while_leaving);
    phone.comes_to_the_front(cx);
    assert_eq!(phone.shows(cx), listed("far", &[], 0));

    phone.lands_on(FAR, cx);
    raise(once_landed);
    raise(phone.posts(HERE, "after", 130));
    raise(phone.posts(FAR, "there", 140));
    phone.comes_to_the_front(cx);
    assert_eq!(phone.shows(cx), listed("far", &["there"], 1));

    phone.leaves_for(HERE, cx);
    phone.lands_on(HERE, cx);
    phone.comes_to_the_front(cx);
    let said = ["after", "once-landed", "while-leaving", "before"];
    assert_eq!(phone.shows(cx), listed("testkit", &said, 4));
}

#[gpui_kit::test]
fn a_move_no_node_answers_lists_nothing_of_the_network_left(cx: &mut TestAppContext) {
    let kept = tempfile::tempdir().expect("a folder");
    let (phone, window) = Moving::on_here(kept.path(), cx);
    let cx = &mut VisualTestContext::from_window(window, cx);
    raise(phone.posts(HERE, "before", 100));
    phone.leaves_for(FAR, cx);
    phone.in_hand(cx).session.update(cx, |_, cx| {
        cx.emit(SessionEvent::NotReached {
            origin: FAR.1.into(),
            said: Phrase::as_is("Nothing answered"),
        })
    });
    raise(phone.posts(HERE, "after", 110));
    phone.comes_to_the_front(cx);
    assert_eq!(phone.shows(cx), listed("far", &[], 0));

    phone.leaves_for(HERE, cx);
    phone.lands_on(HERE, cx);
    phone.comes_to_the_front(cx);
    assert_eq!(phone.shows(cx), listed("testkit", &["after", "before"], 2));
}

#[gpui_kit::test]
fn a_push_opened_on_another_network_is_read_on_its_own(cx: &mut TestAppContext) {
    let kept = tempfile::tempdir().expect("a folder");
    let (phone, window) = Moving::on_here(kept.path(), cx);
    let cx = &mut VisualTestContext::from_window(window, cx);
    phone.leaves_for(FAR, cx);
    phone.lands_on(FAR, cx);
    let chain = chain_of(HERE.0);
    for (at, (said, opened)) in (100..).zip([("left", false), ("opened", true)]) {
        let payload = serde_json::json!({
            "kind": "notice", "chain": chain, "program": PROGRAM, "tag": format!("{PROGRAM}/{said}"),
            "id": format!("{chain}/{at}"), "title": said, "body": "said",
            "link": ducklink::mint(&chain, PROGRAM, &["room", said]).expect("a link"),
        });
        let notice = OsNotice::of(&payload.to_string(), at, false, opened).expect("a notice");
        cx.update(|_, cx| os_notice(notice, cx));
    }
    run_out(cx);
    assert_eq!(phone.shows(cx), listed("far", &[], 0));

    phone.leaves_for(HERE, cx);
    phone.lands_on(HERE, cx);
    assert_eq!(phone.shows(cx), listed("testkit", &["opened", "left"], 1));
}

#[gpui_kit::test]
fn the_network_in_hand_alone_hears_the_app_go_behind_and_come_back(cx: &mut TestAppContext) {
    use ducktape_host::session::tests::source;
    use gpui_kit::AppLifecyclePhase::{Background, Foreground};
    let kept = tempfile::tempdir().expect("a folder");
    let (phone, window) = Moving::on_here(kept.path(), cx);
    let cx = &mut VisualTestContext::from_window(window, cx);
    let unanswered = || noded_client::Error::Unreachable(Phrase::as_is("no answer"));
    let connected = |cx: &mut VisualTestContext| {
        let (source, asked) = source(move |_| Err(unanswered()));
        phone.in_hand(cx).session.update(cx, |session, cx| {
            let landed = session.get().clone();
            session.seed_connected(landed, source, cx)
        });
        asked
    };
    let left = phone.in_hand(cx);
    let asked_of_the_left = connected(cx);
    phone.leaves_for(FAR, cx);
    phone.lands_on(FAR, cx);
    let asked = connected(cx);
    for phase in [Background, Foreground] {
        cx.update(|_, cx| handed_on(Signal::Lifecycle(phase), cx));
    }
    run_out(cx);
    assert_eq!((asked.get(), asked_of_the_left.get()), (1, 0));
    assert!(
        !left
            .session
            .read_with(cx, |session, _| session.get().connected)
    );
}

#[gpui_kit::test]
fn a_network_the_phone_left_is_let_go(cx: &mut TestAppContext) {
    const ALONE: &str = "DUCKTAPE_TEST_LEFT_NETWORK";
    if std::env::var_os(ALONE).is_none() {
        let (_, module) = module_path!().split_once("::").expect("a module");
        let test = format!("{module}::a_network_the_phone_left_is_let_go");
        let alone = std::process::Command::new(std::env::current_exe().expect("these tests"))
            .args(["--exact", &test])
            .env(ALONE, "1")
            .output()
            .expect("these tests run");
        let said = String::from_utf8_lossy(&alone.stdout);
        let passed = alone.status.success() && said.contains("1 passed");
        assert!(passed, "{}: {said}", alone.status);
        return;
    }
    let kept = tempfile::tempdir().expect("a folder");
    let (phone, window) = Moving::on_here(kept.path(), cx);
    let cx = &mut VisualTestContext::from_window(window, cx);
    let shared = phone.in_hand(cx);
    ducktape_host::runtime::seat_for_test(&shared.net.network, PROGRAM, 320);
    phone.root.update(cx, |root, cx| root.open(PROGRAM, cx));
    run_out(cx);
    let network = Arc::downgrade(&shared.net.network);
    let session = shared.session.downgrade();
    let notifications = shared.notifications.downgrade();
    let seats = shared.seats.downgrade();
    let rail = shared.rail.downgrade();
    let account = shared.account.downgrade();
    drop(shared);
    phone.leaves_for(FAR, cx);
    run_out(cx);
    let left = [
        ("network", network.upgrade().is_some()),
        ("session", session.upgrade().is_some()),
        ("notifications", notifications.upgrade().is_some()),
        ("seats", seats.upgrade().is_some()),
        ("rail", rail.upgrade().is_some()),
        ("account", account.upgrade().is_some()),
    ];
    assert_eq!(left.map(|(_, held)| held), [false; 6], "{left:?}");
}
