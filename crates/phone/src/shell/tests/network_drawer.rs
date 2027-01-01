use super::told::press;
use super::*;
use ducktape_host::backend::RecentEndpoint;
use ducktape_host::locale::Phrase;
use ducktape_host::session::{KnownState, SessionState, TextSize, Wearer};

const NORTH: &str = "https://north.example";
const OTHER_NORTH: &str = "https://second-north.example";
const SOUTH: &str = "https://south.example";

fn seeded(root: &Entity<Root>, cx: &mut VisualTestContext) -> Shared {
    let shared = root.read_with(cx, |root, _| root.shared.clone());
    let node = |url: &str, genesis| RecentEndpoint {
        network: "lab".into(),
        url: url.into(),
        genesis: Some([genesis; 32]),
        ..Default::default()
    };
    let known = KnownState::reached(vec![node(OTHER_NORTH, 1), node(NORTH, 1), node(SOUTH, 2)]);
    let connected = SessionState {
        connected: true,
        connected_rpc: NORTH.into(),
        network: "lab".into(),
        ..SessionState::default()
    };
    shared.known.update(cx, |knowns, cx| knowns.seed(known, cx));
    shared
        .session
        .update(cx, |session, cx| session.seed(connected, cx));
    frames(cx);
    shared
}

fn tap(id: &'static str, cx: &mut VisualTestContext) {
    cx.update(ducktape_host::render::draw_frame);
    let bounds = cx
        .debug_bounds(id)
        .unwrap_or_else(|| panic!("missing {id}"));
    cx.simulate_click(bounds.center(), gpui_kit::Modifiers::none());
    run_out(cx);
}

#[gpui_kit::test]
fn the_current_row_still_tells_namesakes_apart_when_it_opens_settings(cx: &mut TestAppContext) {
    let (root, _, cx) = phone(cx);
    let shared = seeded(&root, cx);
    tap("home/networks", cx);
    cx.update(ducktape_host::render::draw_frame);
    let rows: Vec<_> = told::told(cx).iter().map(told::said).collect();
    for row in [
        "Button lab#01010101, Manage workspaces…, current",
        "Button lab, lab#02020202 · south.example",
    ] {
        assert!(
            rows.iter().any(|heard| heard == row),
            "{row} missing from {rows:?}"
        );
    }
    tap("networks/https://north.example/label", cx);
    assert!(!shared.session.read_with(cx, |it, _| it.get().connecting));
    assert_eq!(
        root.read_with(cx, |root, cx| root.page(cx)),
        Page::Root(Tab::Account)
    );
}

#[gpui_kit::test]
fn the_row_shows_and_sends_the_address_in_hand_even_during_a_switch(cx: &mut TestAppContext) {
    let (root, _, cx) = phone(cx);
    let shared = seeded(&root, cx);
    let session =
        |cx: &mut VisualTestContext| shared.session.read_with(cx, |it, _| it.get().clone());
    tap("home/networks", cx);
    tap("networks/https://south.example/mark", cx);
    assert_eq!(session(cx).reaching, SOUTH);
    assert_eq!(session(cx).connected_rpc, NORTH);
    assert!(root.read_with(cx, |root, _| root.drawer.is_none()));
    tap("home/networks", cx);
    tap("networks/close", cx);
    assert_eq!(session(cx).reaching, SOUTH);
    tap("home/networks", cx);
    tap("networks/https://north.example/mark", cx);
    assert_eq!(session(cx).reaching, NORTH);
    assert_eq!(session(cx).connected_rpc, NORTH);
}

#[gpui_kit::test]
fn home_whose_programs_were_not_read_says_so_and_reads_them_again(cx: &mut TestAppContext) {
    let (root, _, cx) = phone(cx);
    let shared = seeded(&root, cx);
    shared.rail.update(cx, |rail, cx| {
        rail.read_off(Roster::unlisted("no route"), cx)
    });
    run_out(cx);
    let at = |what: &'static str, cx: &mut VisualTestContext| {
        cx.update(ducktape_host::render::draw_frame);
        cx.debug_bounds(what)
    };
    let moves = |cx: &mut VisualTestContext| {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(300));
        cx.update(|window, cx| window.simulate_motion(cx))
    };
    assert!(
        at("app-mark/place", cx).is_some(),
        "the network's mark twice"
    );
    assert!(!moves(cx), "the mark moves over why it cannot connect");
    let asked = shared.net.network.checked();
    shared.net.network.deployments_checked();
    shared.rail.update(cx, |rail, cx| _ = rail.refresh(cx));
    run_out(cx);
    assert!(
        at("home/again", cx).is_some(),
        "the app's own read took the words away"
    );
    let mark = at("app-mark", cx);
    tap("home/again", cx);
    assert_eq!(shared.net.network.checked(), asked + 2);
    assert!(at("home/again", cx).is_none(), "the press shows nothing");
    assert!(!moves(cx), "the mark moves while it is tried");
    assert_eq!(at("app-mark", cx), mark, "the mark moved as the words went");
    shared.rail.update(cx, |rail, cx| {
        rail.read_off(Roster::unlisted("no route"), cx)
    });
    run_out(cx);
    assert!(
        at("home/again", cx).is_some(),
        "it failed and nothing says so"
    );
    shared.rail.update(cx, |rail, cx| {
        rail.read_off(Roster::listing(&["home-read"]), cx)
    });
    run_out(cx);
    assert!(at("home/again", cx).is_none());
}

#[gpui_kit::test]
fn the_app_opens_with_the_logo_it_kept_of_its_network_and_asks_no_node_for_it(
    cx: &mut TestAppContext,
) {
    use ducktape_host::render::{KeptPicture, opens_covered};
    use ducktape_host::session::read_once;
    let (root, _, cx) = phone(cx);
    cx.update(|_, cx| cx.set_reduce_motion(false));
    let shared = seeded(&root, cx);
    let node = shared.chain.read_with(cx, |chain, _| chain.node.is_some());
    assert!(!node, "no node has answered");
    let wears = |logo: Option<u8>, cx: &mut VisualTestContext| {
        shared.known.update(cx, |known, cx| {
            let mut state = known.get().clone();
            state.unread = (logo.is_none())
                .then_some(Wearer::Network([1; 32]))
                .into_iter()
                .collect();
            state.pictures = (logo.into_iter())
                .map(|shade| {
                    let logo = KeptPicture::of_shade(shade);
                    (Wearer::Network([1; 32]), logo)
                })
                .collect();
            known.seed(state, cx);
        });
    };
    let logos = |cx: &mut VisualTestContext| -> Vec<f32> {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(100));
        frames(cx);
        cx.update(|window, cx| {
            ducktape_host::render::draw_frame(window, cx);
            let scale = window.scale_factor();
            (window.painted_images().iter())
                .map(|image| (image.bounds.size.width.as_f32() / scale).round())
                .collect()
        })
    };
    wears(None, cx);
    shared.session.update(cx, |session, cx| {
        let on_it = SessionState {
            genesis: Some([1; 32]),
            ..session.get().clone()
        };
        session.seed(on_it, cx);
    });
    root.update(cx, |root, cx| {
        root.opening = Some(OpeningMark::new(root.landing.clone()));
        cx.notify();
    });
    let is_covered = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| read_once(|reads| opens_covered(&shared, reads), cx))
    };
    assert!(logos(cx).is_empty(), "it is still read");
    assert!(is_covered(cx), "by nothing yet");
    wears(Some(1), cx);
    assert!(logos(cx).contains(&88.), "over the window");
    assert!(is_covered(cx));

    shared.rail.update(cx, |rail, cx| {
        rail.read_off(Roster::unlisted("no route"), cx)
    });
    assert!(!is_covered(cx), "its screen shows from here on");
    for _ in 0..12 {
        assert!(!logos(cx).is_empty(), "on its way to the middle");
    }
    assert_eq!(logos(cx), [84.], "in the middle");
    wears(Some(2), cx);
    assert_eq!(logos(cx), [84.], "the network's new one");

    let listed = |cx: &mut VisualTestContext| {
        shared.rail.update(cx, |rail, cx| {
            rail.read_off(Roster::listing(&["home-logo"]), cx)
        });
    };
    listed(cx);
    for _ in 0..12 {
        assert!(logos(cx).contains(&84.), "no program has its tile yet");
    }
    assert!(root.read_with(cx, |root, _| root.opening.is_some()));

    ducktape_host::runtime::seat_compiled_for_test(&shared.net.network, "home-logo", "Logo", "");
    listed(cx);
    for _ in 0..12 {
        assert!(!logos(cx).is_empty(), "on its way to its place");
    }
    assert_eq!(logos(cx), [look::SMALL_BUTTON], "in its place");
    assert!(root.read_with(cx, |root, _| root.opening.is_none()));
}

#[gpui_kit::test]
fn a_node_that_refused_in_use_is_asked_again_from_home(cx: &mut TestAppContext) {
    use ducktape_host::session::{Link, Silence};
    let (root, _, cx) = phone(cx);
    let shared = seeded(&root, cx);
    shared.rail.update(cx, |rail, cx| {
        rail.read_off(Roster::listing(&["home-refused"]), cx)
    });
    shared.session.update(cx, |session, cx| {
        let refused = SessionState {
            link: Link::Disconnected(Phrase::as_is("node answered 403: forbidden")),
            ..session.get().clone()
        };
        session.seed(refused, cx)
    });
    run_out(cx);
    let starts_at = |points: Option<u64>, cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            cx.set_global(TextSize::of_points(points));
            window.refresh();
            ducktape_host::render::draw_frame(window, cx);
        });
        cx.debug_bounds("home/again")
            .expect("no way to ask again")
            .left()
    };
    assert_eq!(starts_at(Some(53), cx), px(look::GUTTER), "beside words");
    assert!(starts_at(None, cx) > px(look::GUTTER), "under words");
    tap("home/again", cx);
    let link = shared
        .session
        .read_with(cx, |session, _| session.get().link.clone());
    assert_eq!(link, Link::Away(Silence::Unexplained));
    cx.update(ducktape_host::render::draw_frame);
    assert!(
        cx.debug_bounds("home/again").is_none(),
        "pressed, it stayed"
    );
}

#[gpui_kit::test]
fn the_main_screens_title_opens_the_networks(cx: &mut TestAppContext) {
    let (root, stack, cx) = phone(cx);
    let shared = seeded(&root, cx);
    sidebar_with_places(&shared, "phone-main-networks", cx);
    assert_eq!(stack.read_with(cx, |stack, _| stack.tab()), Tab::Main);
    tap("home/networks", cx);
    assert!(root.read_with(cx, |root, _| matches!(
        root.drawer,
        Some(networks::Drawer::Open)
    )));
    tap("networks/https://south.example/mark", cx);
    let reaching = |cx: &mut VisualTestContext| {
        (shared.session).read_with(cx, |session, _| session.get().reaching.clone())
    };
    assert_eq!(reaching(cx), SOUTH);
}

#[gpui_kit::test]
fn the_title_opens_by_key_and_escape_restores_it_without_choosing(cx: &mut TestAppContext) {
    let (root, _, cx) = phone(cx);
    let shared = seeded(&root, cx);
    let title = root.read_with(cx, |root, _| root.network_keys.title.clone());
    assert!(cx.update(|window, _| title.is_focused(window)));
    press("enter", cx);
    run_out(cx);
    assert!(root.read_with(cx, |root, _| matches!(
        root.drawer,
        Some(networks::Drawer::Open)
    )));
    press("tab", cx);
    press("escape", cx);
    run_out(cx);
    assert!(cx.update(|window, _| title.is_focused(window)));
    assert!(root.read_with(cx, |root, _| root.drawer.is_none()));
    assert!(
        !shared
            .session
            .read_with(cx, |session, _| session.get().connecting)
    );
    press("enter", cx);
    run_out(cx);
    press("tab", cx);
    press("tab", cx);
    press("enter", cx);
    run_out(cx);
    assert_eq!(
        shared
            .session
            .read_with(cx, |it, _| it.get().reaching.clone()),
        SOUTH
    );
}

#[gpui_kit::test]
fn the_networks_pulled_open_and_pushed_shut_are_each_felt_once(cx: &mut TestAppContext) {
    use ducktape_host::contract::testing::haptics_played_for_test as felt;
    let (root, _, cx) = phone(cx);
    let shared = seeded(&root, cx);
    let first = ducktape_host::haptics::Haptics::default();
    (shared.prefs).update(cx, |prefs, cx| prefs.set_haptics(first, cx));
    run_out(cx);
    felt();
    let mut pulled = |share: f32| {
        let width = root.read_with(cx, |root, _| root.width);
        root.update(cx, |root, cx| root.drag(width * share, 0., cx));
        cx.run_until_parked();
        let_go(&root, cx);
        run_out(cx);
        root.read_with(cx, |root, _| root.drawer.is_some())
    };
    assert!(!pulled(0.1));
    assert!(felt().is_empty(), "it sprang back");
    assert!(pulled(0.75));
    assert_eq!(felt(), [Haptic::Touch]);
    assert!(!pulled(-0.75));
    assert_eq!(felt(), [Haptic::Touch]);
}
