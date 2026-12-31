//! One press moves the screen once: what the shell brings is moved by the shell alone.
use super::*;
use ducktape_host::runtime::name_as_read;

#[gpui_kit::test]
fn a_page_brought_from_a_sheet_stands_where_the_sheet_goes_down(cx: &mut TestAppContext) {
    const LISTED: &str = "phone-one-move-listed";
    let (root, _, cx) = phone(cx);
    let shared = root.read_with(cx, |root, _| root.shared.clone());
    ducktape_host::runtime::seat_listed_for_test(&shared.net.network, LISTED, LISTED, false);
    pages::lists(&shared, &[LISTED], cx);
    root.update(cx, |root, cx| root.open(LISTED, cx));
    run_out(cx);
    root.update(cx, |root, cx| root.show(Sheet::Notifications(LISTED), cx));
    run_out(cx);
    let slides = |cx: &mut VisualTestContext| root.read_with(cx, |root, _| root.moving.is_some());
    root.update(cx, |root, cx| root.show_about(LISTED, cx));
    cx.run_until_parked();
    let page = root.read_with(cx, |root, cx| root.page(cx).unseated());
    assert_eq!(page, Page::About(LISTED));
    assert_eq!(sheet_up(&root, cx), (None, true), "the sheet goes down");
    assert!(!slides(cx), "the page slid in under it");
    run_out(cx);
    root.update(cx, |root, cx| root.back(cx));
    assert!(slides(cx), "a page left with no sheet over it slides off");
}

#[gpui_kit::test]
fn a_program_sent_to_a_place_from_another_screen_shows_nothing_of_the_one_it_left(
    cx: &mut TestAppContext,
) {
    const TALK: &str = "phone-one-move-talk";
    const OTHER: &str = "phone-one-move-other";
    let (root, _, cx) = phone(cx);
    let network = root.read_with(cx, |root, _| root.shared.net.network.clone());
    let unchanged = view_wire::Frame {
        unchanged: true,
        ..Default::default()
    };
    let frames = [page_frame("rooms", 0, false, false), unchanged];
    for program in [TALK, OTHER] {
        ducktape_host::runtime::seat_ticking_for_test(&network, program, 320, &frames);
        root.update(cx, |root, cx| root.open(program, cx));
        run_out(cx);
        run_out(cx);
    }
    let covered = |root: &Root, cx: &gpui_kit::App| {
        let seat = root.seat_on_screen(cx).expect("it was open before");
        seat.read(cx).standin().is_some()
    };
    let sent = |place: &str, cx: &mut VisualTestContext| {
        root.update(cx, |root, cx| {
            root.open_at(TALK, place, cx);
            covered(root, cx)
        })
    };
    assert!(sent("room/1", cx), "the screen before it slides in");
    run_out(cx);
    let stays = root.read_with(cx, |root, cx| covered(root, cx));
    assert!(!stays, "a view that hears no route is not waited for");
    assert!(
        !sent("room/2", cx),
        "on its own screen the view moves by itself"
    );
}

/// A sheet is up over the screen of `under`, so the one opened next stands there from its first draw, with
/// no slide.
fn under_a_sheet(root: &Entity<Root>, under: &'static str, cx: &mut VisualTestContext) {
    root.update(cx, |root, cx| root.open(under, cx));
    run_out(cx);
    root.update(cx, |root, cx| root.show(Sheet::Notifications(under), cx));
    run_out(cx);
}

/// Whether the shell's title row says `name`, `after` so many milliseconds more.
fn is_headed(name: &str, after: u64, cx: &mut VisualTestContext) -> bool {
    let time = std::time::Duration::from_millis(after);
    cx.executor().advance_clock(time);
    cx.update(ducktape_host::render::refresh_and_draw);
    let row = cx.debug_bounds("title-row/back").expect("the shell's row");
    cx.update(|window, _| {
        window.painted_words().any(|(words, place)| {
            let middle = place.center().y;
            **words == *name && row.top() < middle && middle < row.bottom()
        })
    })
}

#[gpui_kit::test]
fn an_open_page_waits_for_its_own_name(cx: &mut TestAppContext) {
    const PROGRAM: &str = "phone-unread-title";
    let (root, _, cx) = phone(cx);
    let shared = root.read_with(cx, |root, _| root.shared.clone());
    ducktape_host::runtime::seat_reading_for_test(&shared.net.network, PROGRAM, false);
    pages::lists(&shared, &[PROGRAM], cx);
    root.update(cx, |root, cx| root.open(PROGRAM, cx));
    run_out(cx);
    assert!(is_headed("Screen", 0, cx));
    ducktape_host::runtime::seat_listed_for_test(&shared.net.network, PROGRAM, "News", false);
    pages::lists(&shared, &[PROGRAM], cx);
    assert!(is_headed("News", 0, cx));
}

#[gpui_kit::test]
fn a_screen_sent_to_a_place_is_headed_by_its_program_only_once_that_is_a_wait(
    cx: &mut TestAppContext,
) {
    const UNDER: &str = "phone-one-move-under-both";
    const HOME: &str = "phone-one-move-home";
    const SENT: &str = "phone-one-move-sent";
    let (root, _, cx) = phone(cx);
    let network = root.read_with(cx, |root, _| root.shared.net.network.clone());
    for program in [UNDER, HOME, SENT] {
        ducktape_host::runtime::seat_listed_for_test(&network, program, program, false);
    }
    under_a_sheet(&root, UNDER, cx);
    root.update(cx, |root, cx| root.open(HOME, cx));
    let home = name_as_read(HOME);
    assert!(is_headed(&home, 0, cx), "at its home that is what it shows");
    under_a_sheet(&root, UNDER, cx);
    root.update(cx, |root, cx| root.open_at(SENT, "room/1", cx));
    let sent = name_as_read(SENT);
    for after in [0, 150] {
        assert!(!is_headed(&sent, after, cx), "its view names the place");
    }
    is_headed(&sent, 60, cx);
    assert!(is_headed(&sent, 100, cx), "a wait says what it waits for");
}

#[gpui_kit::test]
fn no_draw_of_a_screen_opened_at_a_place_says_its_program_first(cx: &mut TestAppContext) {
    const UNDER: &str = "phone-one-move-under";
    const SENT: &str = "phone-one-move-from-a-sheet";
    let (root, _, cx) = phone(cx);
    let shared = root.read_with(cx, |root, _| root.shared.clone());
    for program in [UNDER, SENT] {
        ducktape_host::runtime::seat_listed_for_test(&shared.net.network, program, program, false);
    }
    pages::lists(&shared, &[UNDER, SENT], cx);
    under_a_sheet(&root, UNDER, cx);
    let name = root.read_with(cx, |root, cx| {
        let row = home::row_of(root.drawn.rows(cx), SENT);
        home::name_in(row.as_ref(), SENT).english()
    });
    // each draw of the screen: whether it has a seat yet, and whether it says the program's name
    let draws = cx.update(|window, cx| {
        let (root, name) = (root.clone(), name.clone());
        cx.new(|cx: &mut Context<Vec<(bool, bool)>>| {
            cx.observe_window_draws(window, move |draws, window, cx| {
                let is_seated = root.read(cx).seat_on_screen(cx).is_some();
                let mut words = window.painted_words();
                draws.push((is_seated, words.any(|(words, _)| **words == *name)));
            })
            .detach();
            Vec::new()
        })
    });
    root.update(cx, |root, cx| root.open_at(SENT, "room/1", cx));
    is_headed(&name, 150, cx);
    let before = draws.read_with(cx, |draws, _| draws.clone());
    let unseated = before.iter().filter(|(is_seated, _)| !is_seated).count();
    assert!(unseated > 0, "it is drawn before it has a seat: {before:?}");
    assert!(before.iter().all(|(_, says_it)| !says_it), "{before:?}");
    is_headed(&name, 60, cx);
    assert!(is_headed(&name, 100, cx), "a wait says what it waits for");
}

#[gpui_kit::test]
fn a_view_whose_first_frame_is_still_out_is_headed_as_one_that_loads(cx: &mut TestAppContext) {
    use ducktape_host::contract::ViewRunner;
    use ducktape_host::runner::deferred::DeferredRunner;
    use ducktape_host::runtime::{declare_for_test, seat_ticking_on_for_test};
    const UNDER: &str = "phone-one-move-under-a-first-frame";
    const SENT: &str = "phone-one-move-first-frame-out";
    let (root, _, cx) = phone(cx);
    let network = root.read_with(cx, |root, _| root.shared.net.network.clone());
    ducktape_host::runtime::seat_listed_for_test(&network, UNDER, UNDER, false);
    under_a_sheet(&root, UNDER, cx);
    let runner = DeferredRunner::default();
    let pump = runner.pump.clone();
    let runner: Arc<dyn ViewRunner> = Arc::new(runner);
    let hears_routes = view_wire::Frame {
        requests: vec![view_wire::Request {
            id: 1,
            kind: "host.route".into(),
            payload: view_wire::encode(&()),
        }],
        ..page_frame("rooms", 0, false, false)
    };
    let frames = [hears_routes, page_frame("room", 0, false, false)];
    seat_ticking_on_for_test(&runner, &network, SENT, 320, &frames);
    declare_for_test(&network, SENT, &[view_wire::methods::Capability::Host]);
    pump.hold();
    root.update(cx, |root, cx| root.open_at(SENT, "room/1", cx));
    cx.run_until_parked();
    let draws = |cx: &mut VisualTestContext| {
        root.read_with(cx, |root, cx| {
            let seat = root.seat_on_screen(cx).expect("its seat").read(cx);
            (seat.standin().is_some(), seat.tree().is_some())
        })
    };
    assert_eq!(draws(cx), (false, false), "its first frame is out");
    let sent = name_as_read(SENT);
    for after in [0, 150] {
        assert!(!is_headed(&sent, after, cx), "its view names the place");
    }
    is_headed(&sent, 60, cx);
    assert!(is_headed(&sent, 100, cx), "a wait says what it waits for");
    assert!(pump.release_next(), "its home, which is not drawn");
    cx.run_until_parked();
    assert!(draws(cx).0, "the load stands there now");
    assert!(is_headed(&sent, 0, cx), "one wait, not a second one");
    pump.at_once();
    pump.release_all();
    run_out(cx);
}
