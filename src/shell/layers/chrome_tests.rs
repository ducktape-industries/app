//! What draws the bar and the pane strips, counted: the chrome re-renders for what its slice
//! draws (the rail, an open menu's clock) and stays cached under everything else (a block, a
//! keystroke in Spotlight, a drag), and its dot goes with the button it is in (docs/perf/shell.md).
use crate::runtime::Roster;
use crate::shell::PaneMessage;
use crate::shell::entities::Entities;
use crate::shell::entities::tests::status;
use crate::shell::layers::tests::{
    draw_as, drawn, frame, line, named, open_help, pane, polled, pop_out, press, set_motion,
    tree_renders,
};
use crate::shell::layouts::DrawnLayout;
use crate::shell::panes_tests::{console, draw, ids, window_count};
use ducktape_host::locale::Phrase;
use ducktape_host::session::{Down, Link, SessionState, Silence};
use gpui_kit::{TestAppContext, VisualTestContext, px, size};

/// A block landing moves nothing the window draws: the root, the chrome and every pane's view
/// tree stay as they were.
#[gpui_kit::test]
fn a_block_draws_nothing(cx: &mut TestAppContext) {
    const PROGRAM: &str = "chrome-height-view";
    let _on = crate::perf::on_for_test();
    let (app, key, view, mut native) = console(cx);
    crate::runtime::seat_drawing_for_test(&app.net.network, PROGRAM, 400, line("a line"));
    set_motion(&app, false, &mut native);
    pane(&view, PaneMessage::Select(PROGRAM), &mut native);
    polled(&app, status(7), &mut native);
    for _ in 0..8 {
        frame(&mut native);
    }
    let (root, chrome, tree) = (
        window_count(key, "renders"),
        window_count(key, "renders.chrome"),
        tree_renders(PROGRAM),
    );
    assert!(chrome > 0, "the bar drew");
    assert!(tree > 0, "the tree drew");
    polled(&app, status(8), &mut native);
    for _ in 0..3 {
        frame(&mut native);
    }
    assert_eq!(window_count(key, "renders"), root, "a block drew the root");
    assert_eq!(
        window_count(key, "renders.chrome"),
        chrome,
        "a block drew the chrome"
    );
    assert_eq!(tree_renders(PROGRAM), tree, "a block drew a tree");
}

/// The rail's rows moving (a loader thread's word, no clock) draw the
/// chrome once, with nothing dispatched.
#[gpui_kit::test]
fn a_roster_change_re_renders_the_chrome_without_a_beat(cx: &mut TestAppContext) {
    let _on = crate::perf::on_for_test();
    let (app, key, _, mut native) = console(cx);
    draw_as(&app, DrawnLayout::Bar, &mut native);
    let chrome = window_count(key, "renders.chrome");
    assert!(chrome > 0, "the bar never drew");
    // the rail is refreshed by hand: no loader thread reaches a test's
    // scheduler (the drain itself is `entities::rail`'s own test)
    let roster = crate::runtime::Roster::listing(&["chrome-roster-alpha"]);
    app.rail
        .update(&mut native, |rail, cx| rail.read_off(roster, cx));
    native.run_until_parked();
    assert_eq!(
        window_count(key, "renders.chrome"),
        chrome + 1,
        "the rail moved and the chrome drew other than once"
    );
}

fn listed(app: &Entities, roster: Roster, native: &mut VisualTestContext) {
    app.rail
        .update(native, |rail, cx| rail.read_off(roster, cx));
    native.run_until_parked();
}

fn linked(app: &Entities, link: Link, native: &mut VisualTestContext) {
    app.session.update(native, |session, cx| {
        let state = session.get().clone();
        session.seed(SessionState { link, ..state }, cx)
    });
    native.run_until_parked();
}

fn times_away_is_said(native: &mut VisualTestContext) -> usize {
    times_said("Can't connect to", native)
}

fn times_said(words: &str, native: &mut VisualTestContext) -> usize {
    let shown = drawn(native);
    let said = shown.iter().filter(|(_, name, _)| name.contains(words));
    said.count()
}

fn row_over_the_page(native: &mut VisualTestContext) -> bool {
    ids(&native.update(draw))
        .iter()
        .any(|id| id.ends_with("disconnected"))
}

fn moves(app: &Entities, native: &mut VisualTestContext) -> bool {
    native.update(|_, cx| cx.set_reduce_motion(false));
    native.update(|window, _| window.activate_window());
    set_motion(app, true, native);
    frame(native);
    let clock = native.executor().clone();
    clock.advance_clock(std::time::Duration::from_millis(300));
    native.update(|window, cx| window.simulate_motion(cx))
}

fn drawn_pane(index: usize, native: &mut VisualTestContext) -> bool {
    let close = format!("console:pane/{index}/close");
    ids(&native.update(draw)).contains(&close)
}

#[gpui_kit::test]
fn a_desk_whose_programs_were_not_read_says_why_once_and_its_panes_come_back(
    cx: &mut TestAppContext,
) {
    let (app, _, view, mut native) = console(cx);
    assert!(drawn_pane(0, &mut native));
    listed(&app, Roster::unlisted("no route"), &mut native);
    let shown = drawn(&mut native);
    assert!(
        !shown.iter().any(|(_, name, _)| name.contains("no route")),
        "the transport's words are the log's: {shown:?}"
    );
    assert_eq!(times_away_is_said(&mut native), 1);
    assert!(!drawn_pane(0, &mut native), "a frame with nothing in it");
    let closes = native.update(|_, cx| view.read(cx).command_w_pane(cx));
    assert_eq!(closes, None, "a pane nobody sees would be closed");
    listed(&app, Roster::listing(&["chrome-read"]), &mut native);
    assert_eq!(times_away_is_said(&mut native), 0);
    assert!(drawn_pane(0, &mut native), "the desk lost its pane");
    assert!(native.debug_bounds("app-mark").is_none());
}

#[gpui_kit::test]
fn a_press_on_try_again_leaves_the_mark_alone_until_it_failed_again(cx: &mut TestAppContext) {
    let (app, _, _, mut native) = console(cx);
    listed(&app, Roster::unlisted("no route"), &mut native);
    app.net.network.deployments_checked();
    (app.rail).update(&mut native, |rail, cx| _ = rail.refresh(cx));
    assert!(
        named(&drawn(&mut native), "Try again"),
        "the app's own read took the words away"
    );
    let (asked, mark) = (app.net.network.checked(), native.debug_bounds("app-mark"));
    press("Try again", &mut native);
    assert_eq!(app.net.network.checked(), asked + 1);
    let shown = drawn(&mut native);
    assert_eq!(times_away_is_said(&mut native), 0, "{shown:?}");
    assert!(!named(&shown, "Try again"), "{shown:?}");
    assert!(named(&shown, "Connecting"), "{shown:?}");
    assert!(
        moves(&app, &mut native),
        "the dot is still while it is tried"
    );
    assert_eq!(native.debug_bounds("app-mark"), mark, "the mark moved");
    assert!(!drawn_pane(0, &mut native), "a frame with nothing in it");
    listed(&app, Roster::unlisted("no route"), &mut native);
    assert_eq!(times_away_is_said(&mut native), 1, "it failed in silence");
}

#[gpui_kit::test]
fn the_dot_says_what_stands_on_the_desk(cx: &mut TestAppContext) {
    let (app, _, _, mut native) = console(cx);
    listed(&app, Roster::unlisted("no route"), &mut native);
    let refused = Link::Disconnected(Phrase::as_is("node answered 403: forbidden"));
    linked(&app, refused, &mut native);
    let shown = drawn(&mut native);
    assert!(named(&shown, "Computer: disconnected"), "{shown:?}");
    assert!(!moves(&app, &mut native), "nothing reaches for it");
    for (silence, said) in [
        (Silence::Unexplained, "Computer: reconnecting"),
        (Silence::Barred, "Computer: the link is blocked"),
    ] {
        linked(&app, Link::Away(silence), &mut native);
        let shown = drawn(&mut native);
        assert!(named(&shown, said), "{said}: {shown:?}");
        assert!(moves(&app, &mut native), "{said}: the dot is still");
    }
    linked(&app, Link::Connected, &mut native);
    let shown = drawn(&mut native);
    assert!(named(&shown, "Computer: reconnecting"), "{shown:?}");
    press("Try again", &mut native);
    let shown = drawn(&mut native);
    assert!(named(&shown, "Computer: reconnecting"), "{shown:?}");
}

#[gpui_kit::test]
fn a_node_of_this_computer_that_is_down_is_said_with_the_press_that_brings_it_back(
    cx: &mut TestAppContext,
) {
    let (app, _, _, mut native) = console(cx);
    listed(&app, Roster::unlisted("no route"), &mut native);
    linked(&app, Link::Down(Down::Stopped), &mut native);
    let shown = drawn(&mut native);
    assert!(named(&shown, "Computer: not running"), "{shown:?}");
    assert!(!named(&shown, "Try again"), "{shown:?}");
    let asked = app.net.network.checked();
    press("Start", &mut native);
    let asked_again = app.net.network.checked();
    assert_eq!(asked_again, asked, "a node that is down was asked");
    linked(&app, Link::Down(Down::ComingUp(None)), &mut native);
    let shown = drawn(&mut native);
    for said in ["Computer: starting", "Update and start"] {
        assert!(named(&shown, said), "{said}: {shown:?}");
    }
    linked(&app, Link::Down(Down::Renewing(42)), &mut native);
    let shown = drawn(&mut native);
    assert!(named(&shown, "Computer: updating"), "{shown:?}");
    for press in ["Start", "Try again", "Update and start"] {
        assert!(!named(&shown, press), "{press}: {shown:?}");
    }
}

#[gpui_kit::test]
fn a_network_that_opens_is_in_sync_only_once_its_node_answered(cx: &mut TestAppContext) {
    let (app, key, _, mut native) = console(cx);
    listed(&app, Roster::listing(&["chrome-unheard"]), &mut native);
    app.session.update(&mut native, |session, cx| {
        let state = session.get().clone();
        let opening = SessionState {
            connected: true,
            connecting: true,
            reaching: state.connected_rpc.clone(),
            ..state
        };
        session.seed(opening, cx)
    });
    let dot = |native: &mut VisualTestContext| {
        native.update(|_, cx| {
            let own = app.windows.read(cx).own(key).unwrap();
            own.dot_drawn.read(cx).get().link.clone()
        })
    };
    let comes_up = Link::Down(Down::ComingUp(None));
    for layout in [DrawnLayout::Bar, DrawnLayout::Sidebar] {
        draw_as(&app, layout, &mut native);
        for (link, said) in [
            (Link::Unheard, "Computer: connecting"),
            (comes_up.clone(), "Computer: starting"),
            (Link::Connected, "Computer: in sync"),
        ] {
            linked(&app, link.clone(), &mut native);
            let shown = drawn(&mut native);
            assert!(named(&shown, said), "{layout:?}: {said}: {shown:?}");
            assert_eq!(dot(&mut native), link, "{layout:?}: another dot");
            let starts = named(&shown, "Starting");
            assert_eq!(starts, link == comes_up, "{layout:?}: {shown:?}");
        }
    }
}

#[gpui_kit::test]
fn a_bare_desk_waits_for_its_programs_with_the_mark_alone(cx: &mut TestAppContext) {
    let (app, _, view, mut native) = console(cx);
    pane(&view, PaneMessage::Close(0), &mut native);
    assert!(native.debug_bounds("app-mark").is_some());
    let shown = drawn(&mut native);
    assert!(!named(&shown, "New tab"), "{shown:?}");
    listed(&app, Roster::listing(&["chrome-bare"]), &mut native);
    assert!(native.debug_bounds("app-mark").is_none());
    let shown = drawn(&mut native);
    assert!(named(&shown, "New tab"), "{shown:?}");
}

#[gpui_kit::test]
fn the_apps_own_window_stays_over_why_no_program_is_read(cx: &mut TestAppContext) {
    let (app, _, view, mut native) = console(cx);
    listed(&app, Roster::unlisted("no route"), &mut native);
    open_help(&app, &mut native);
    assert!(drawn_pane(1, &mut native), "Help needs no network");
    assert!(!drawn_pane(0, &mut native));
    assert_eq!(times_away_is_said(&mut native), 1);
    let closes = native.update(|_, cx| view.read(cx).command_w_pane(cx));
    assert_eq!(closes, Some(1), "Help is the window in front");
}

#[gpui_kit::test]
fn the_apps_own_window_behind_a_program_is_shown_while_no_program_is_read(cx: &mut TestAppContext) {
    let (app, _, view, mut native) = console(cx);
    open_help(&app, &mut native);
    pane(&view, PaneMessage::Focus(0), &mut native);
    assert!(!drawn_pane(1, &mut native), "the program fills the desk");
    listed(&app, Roster::unlisted("no route"), &mut native);
    assert!(drawn_pane(1, &mut native), "a pane nobody sees covers Help");
    let closes = native.update(|_, cx| view.read(cx).command_w_pane(cx));
    assert_eq!(closes, Some(1), "the window the person looks at");
    listed(&app, Roster::listing(&["chrome-behind"]), &mut native);
    assert!(drawn_pane(0, &mut native) && !drawn_pane(1, &mut native));
}

#[gpui_kit::test]
fn a_refusal_is_said_on_the_desk_or_in_the_chrome_and_never_on_both(cx: &mut TestAppContext) {
    let (app, _, _, mut native) = console(cx);
    native.update(|_, cx| cx.set_reduce_motion(true));
    let refused = Link::Disconnected(Phrase::as_is("node answered 403: forbidden"));
    listed(&app, Roster::unlisted("no route"), &mut native);
    for (lost, why) in [
        (Link::Away(Silence::Offline), "This computer is offline"),
        (refused, "Can't connect to"),
    ] {
        linked(&app, lost, &mut native);
        let shown = drawn(&mut native);
        assert!(named(&shown, "Try again"), "{shown:?}");
        assert!(!row_over_the_page(&mut native));
        assert_eq!(times_said(why, &mut native), 1, "{shown:?}");
    }
    listed(&app, Roster::listing(&["chrome-lost"]), &mut native);
    for layout in [DrawnLayout::Bar, DrawnLayout::Sidebar] {
        draw_as(&app, layout, &mut native);
        let shown = drawn(&mut native);
        assert!(named(&shown, "Try again"), "{layout:?}: {shown:?}");
        assert!(!row_over_the_page(&mut native), "{layout:?}: windows move");
        assert_eq!(times_away_is_said(&mut native), 1, "{layout:?}: {shown:?}");
        assert!(
            !shown.iter().any(|(_, name, _)| name.contains("403")),
            "the transport's words are the log's: {shown:?}"
        );
    }
}

#[gpui_kit::test]
fn a_window_with_no_chrome_says_a_refusal_over_its_page(cx: &mut TestAppContext) {
    let (app, key, view, mut native) = console(cx);
    listed(&app, Roster::listing(&["chrome-apart"]), &mut native);
    let (_, popped, _) = pop_out(&app, key, &view, &mut native);
    let refused = Link::Disconnected(Phrase::as_is("node answered 403: forbidden"));
    linked(&app, refused, &mut native);
    let nodes = gpui_kit::AppContext::update_window(&mut native, popped, |_, window, cx| {
        window.simulate_next_frame(cx);
        draw(window, cx)
    })
    .unwrap();
    let over_the_page = ids(&nodes).iter().any(|id| id.ends_with("disconnected"));
    assert!(over_the_page, "nothing says why it stopped: {nodes}");
    assert!(!row_over_the_page(&mut native), "the console says it twice");
}

#[gpui_kit::test]
fn what_the_app_leaves_by_itself_moves_no_window_and_is_said_beside_the_dot(
    cx: &mut TestAppContext,
) {
    let (app, _, _, mut native) = console(cx);
    listed(&app, Roster::listing(&["chrome-offline"]), &mut native);
    for (away, said) in [
        (Silence::Unexplained, "Computer: reconnecting"),
        (Silence::Offline, "Computer: this computer is offline"),
    ] {
        linked(&app, Link::Away(away.clone()), &mut native);
        let shown = drawn(&mut native);
        assert!(named(&shown, said), "{away:?}: {shown:?}");
        assert!(!row_over_the_page(&mut native), "{away:?}: {shown:?}");
        assert!(drawn_pane(0, &mut native), "{away:?}");
        assert!(moves(&app, &mut native), "{away:?}: the dot is still");
        linked(&app, Link::Connected, &mut native);
        let shown = drawn(&mut native);
        assert!(named(&shown, "Computer: in sync"), "{shown:?}");
    }
}

#[gpui_kit::test]
fn a_network_asked_again_in_vain_brings_nothing_up_and_opens_over_the_rows_when_pressed(
    cx: &mut TestAppContext,
) {
    let (app, _, _, mut native) = console(cx);
    listed(&app, Roster::listing(&["chrome-silent"]), &mut native);
    app.session.update(&mut native, |session, cx| {
        let on_it = SessionState {
            connected: true,
            network: "shop".into(),
            ..session.get().clone()
        };
        session.seed(on_it, cx);
    });
    let answers = |height: u64, native: &mut VisualTestContext| {
        polled(&app, status(height), native);
        draw_as(&app, DrawnLayout::Sidebar, native);
    };
    answers(7, &mut native);
    let place = |what: &'static str, native: &mut VisualTestContext| {
        native.update(draw);
        native.debug_bounds(what)
    };
    let lost = |native: &mut VisualTestContext| {
        app.session.update(native, |session, cx| {
            let lost = noded_client::Error::Unreachable(noded_client::words::own("lost"));
            session.status_answered(Err(lost), cx);
        });
        native.run_until_parked();
    };
    let press_the_words = |native: &mut VisualTestContext| {
        let words = place("sidebar/silence/words", native).expect("nothing to press");
        native.simulate_click(words.center(), gpui_kit::Modifiers::none());
        native.run_until_parked();
    };
    let rows = place("sidebar-slot", &mut native).unwrap();
    lost(&mut native);
    lost(&mut native);
    let note = place("sidebar/silence", &mut native);
    assert_eq!(note, None, "a restart brings it up");
    press_the_words(&mut native);
    let note = place("sidebar/silence", &mut native).unwrap();
    assert_eq!(
        place("sidebar-slot", &mut native),
        Some(rows),
        "it moves the rows"
    );
    assert_eq!(note.bottom(), rows.bottom());
    assert_eq!(
        times_said("Unsent changes stay on this device", &mut native),
        1
    );
    press("Dismiss", &mut native);
    lost(&mut native);
    assert_eq!(place("sidebar/silence", &mut native), None, "it came back");
    press_the_words(&mut native);
    assert!(place("sidebar/silence", &mut native).is_some());
    answers(8, &mut native);
    assert_eq!(place("sidebar/silence", &mut native), None);
    lost(&mut native);
    lost(&mut native);
    let note = place("sidebar/silence", &mut native);
    assert_eq!(note, None, "a press outlives its silence");
}

#[gpui_kit::test]
fn a_node_away_is_said_in_words_and_only_where_the_desk_does_not_say_it(cx: &mut TestAppContext) {
    let (app, _, _, mut native) = console(cx);
    let in_words = |native: &mut VisualTestContext| {
        let shown = ids(&native.update(draw));
        let says = |id: &String| {
            ["rail-away", "sidebar/silence"]
                .iter()
                .any(|at| id.ends_with(at))
        };
        shown.iter().any(says)
    };
    for layout in [DrawnLayout::Bar, DrawnLayout::Sidebar] {
        draw_as(&app, layout, &mut native);
        listed(&app, Roster::listing(&["chrome-away"]), &mut native);
        linked(&app, Link::Connected, &mut native);
        assert!(!in_words(&mut native), "{layout:?}");
        for away in [Silence::Barred, Silence::Unexplained].map(Link::Away) {
            linked(&app, away.clone(), &mut native);
            assert!(
                in_words(&mut native),
                "{layout:?}: only the dot's colour says that the node is away: {away:?}"
            );
        }
        listed(&app, Roster::unlisted("no route"), &mut native);
        assert_eq!(times_away_is_said(&mut native), 1, "{layout:?}");
        assert!(!in_words(&mut native), "{layout:?} says it twice");
    }
    draw_as(&app, DrawnLayout::Sidebar, &mut native);
    listed(&app, Roster::listing(&["chrome-away"]), &mut native);
    linked(&app, Link::Away(Silence::Barred), &mut native);
    let shown = ids(&native.update(draw));
    let beside_the_name = shown.iter().any(|id| id.ends_with("rail-away"));
    assert!(!beside_the_name, "the name is squeezed out: {shown:?}");
}

/// The line between two panes moves the desk (`Desk::move_line`, one notify)
/// as the pointer pulls it, and nothing the chrome reads, so the bar stays
/// cached. The press draws the chrome once (gpui's `div` calls
/// `window.refresh()` for a pending click, and again on the release that
/// clears its active state); the frames between them are the drag's, and the
/// move is measured alone.
#[gpui_kit::test]
fn a_line_pulled_moves_the_desk_once_and_leaves_the_chrome_cached(cx: &mut TestAppContext) {
    use crate::shell::layers;
    use gpui_kit::{MouseButton, MouseDownEvent, MouseMoveEvent, PlatformInput};
    const PROGRAM: &str = "chrome-drag-view";
    let _on = crate::perf::on_for_test();
    let (app, key, view, mut native) = console(cx);
    crate::runtime::seat_for_test(&app.net.network, PROGRAM, 400);
    pane(&view, PaneMessage::Select(PROGRAM), &mut native);
    pane(&view, PaneMessage::Another(PROGRAM.into()), &mut native);
    pane(
        &view,
        PaneMessage::Carry(crate::ui::layout::Side::Right),
        &mut native,
    );
    for _ in 0..3 {
        frame(&mut native);
    }
    let line = |native: &mut VisualTestContext| {
        native.update(|_, cx| view.read(cx).layout(cx).lines()[0].at)
    };
    let stood = line(&mut native);
    let taken = gpui_kit::point(
        px(layers::tests::DESK_AT.0 + stood.x),
        px(layers::tests::DESK_AT.1 + stood.h / 2.),
    );
    let to = gpui_kit::point(taken.x + px(40.), taken.y + px(30.));
    let desk = native.update(|_, cx| view.read(cx).desk.clone());
    native.update(|window, cx| {
        window.dispatch_event(
            PlatformInput::MouseDown(MouseDownEvent {
                position: taken,
                button: MouseButton::Left,
                modifiers: Default::default(),
                click_count: 1,
                first_mouse: false,
            }),
            cx,
        )
    });
    native.run_until_parked();
    frame(&mut native);
    let chrome = window_count(key, "renders.chrome");
    let (told, _told) = crate::shell::entities::tests::notifies(&desk, &mut native);
    native.update(|window, cx| {
        window.dispatch_event(
            PlatformInput::MouseMove(MouseMoveEvent {
                position: to,
                pressed_button: Some(MouseButton::Left),
                modifiers: Default::default(),
            }),
            cx,
        )
    });
    native.run_until_parked();
    frame(&mut native);
    assert_eq!(
        line(&mut native).x,
        stood.x + 40.,
        "the line never followed the pointer"
    );
    assert_eq!(told.get(), 1, "the desk notified other than once");
    assert_eq!(
        window_count(key, "renders.chrome"),
        chrome,
        "a pulled line drew the chrome"
    );
}

#[gpui_kit::test]
fn the_dot_goes_with_its_button_where_the_foot_is_drawn_alone(cx: &mut TestAppContext) {
    let _on = crate::perf::on_for_test();
    let (app, key, _, mut native) = console(cx);
    set_motion(&app, false, &mut native);
    draw_as(&app, DrawnLayout::Sidebar, &mut native);
    let dot = |native: &mut VisualTestContext| {
        native.update(|window, _| {
            let scale = window.scale_factor();
            let quads = window.painted_quads();
            let mut dots = quads.iter().filter(|quad| {
                let (low, wide) = (quad.bounds.origin.y.0, quad.bounds.size.width.0);
                low / scale > 760. && (wide / scale - 8.).abs() < 1.
            });
            let dot = dots.next().expect("the foot has its dot");
            dot.bounds.origin.x.0 / scale
        })
    };
    native.update(ducktape_host::render::refresh_and_draw);
    let stood = dot(&mut native);
    let whole = window_count(key, "renders");
    native.update(|_, cx| {
        let notifications = app.notifications.read(cx);
        let mut center = notifications.center().lock();
        let (title, body) = (Phrase::as_is("A notice."), Phrase::as_is("Read it."));
        center.post_host(title, body, "notice", crate::runtime::notify::wall());
    });
    app.notifications.update(&mut native, |notifications, cx| {
        _ = notifications.refresh(cx)
    });
    native.run_until_parked();
    let moved = dot(&mut native);
    assert!(moved > stood + 10., "the bell with a count is wider");
    assert_eq!(window_count(key, "renders"), whole, "the foot alone");
    native.update(ducktape_host::render::refresh_and_draw);
    assert_eq!(dot(&mut native), moved, "as a whole frame has it");
}

/// An open menu draws when a word in it is due to change and not before: when a lost node was last
/// heard each second while that is seconds ago; and nothing while the menu is shut or its window is
/// not the one in front.
#[gpui_kit::test]
fn an_open_menu_draws_when_its_words_are_due_to_change(cx: &mut TestAppContext) {
    use crate::shell::entities::{Overlay, Popover};
    use std::time::Duration;
    let _on = crate::perf::on_for_test();
    let (app, key, view, mut native) = console(cx);
    let overlays = native.update(|_, cx| view.read(cx).overlays());
    let drawn_over = |seconds: u64, native: &mut VisualTestContext| {
        let before = window_count(key, "renders.chrome");
        for _ in 0..seconds {
            native.executor().advance_clock(Duration::from_secs(1));
            native.run_until_parked();
        }
        window_count(key, "renders.chrome") - before
    };
    let open = |menu: Popover, native: &mut VisualTestContext| {
        overlays.update(native, |it, cx| it.open(Overlay::Menu(menu), cx));
        native.run_until_parked();
        frame(native);
    };
    let shut = |menu: Popover, native: &mut VisualTestContext| {
        overlays.update(native, |it, cx| it.close(Overlay::Menu(menu), cx));
        native.run_until_parked();
        frame(native);
    };
    native.update(|window, _| window.activate_window());
    set_motion(&app, false, &mut native);
    polled(&app, status(7), &mut native);
    // the first seconds after a status settle the bar
    drawn_over(2, &mut native);
    assert_eq!(drawn_over(61, &mut native), 0, "every menu is shut");

    open(Popover::Node, &mut native);
    assert_eq!(drawn_over(3, &mut native), 0, "a node that answers");
    linked(&app, Link::Away(Silence::Unexplained), &mut native);
    frame(&mut native);
    assert_eq!(drawn_over(3, &mut native), 3, "seconds, each second");
    native.deactivate_window();
    native.run_until_parked();
    frame(&mut native);
    assert_eq!(
        drawn_over(3, &mut native),
        0,
        "the menu ages in a window behind another"
    );
    native.update(|window, _| window.activate_window());
    native.run_until_parked();
    open(Popover::Node, &mut native);
    assert_eq!(
        drawn_over(3, &mut native),
        3,
        "in front again, its words stand still"
    );
    shut(Popover::Node, &mut native);

    assert_eq!(
        drawn_over(61, &mut native),
        0,
        "the menu shut and its clock kept drawing"
    );
}

/// A pane's strip names its program from the rail: a row still Loading
/// that becomes Ready under its view's name draws the strip once, on no clock.
#[gpui_kit::test]
fn the_strip_title_follows_the_rail(cx: &mut TestAppContext) {
    const PROGRAM: &str = "chrome-strip-view";
    let _on = crate::perf::on_for_test();
    let (app, key, view, mut native) = console(cx);
    // listed, not yet seated: a Loading row
    let roster = crate::runtime::Roster::listing(&[PROGRAM]);
    app.rail
        .update(&mut native, |rail, cx| rail.read_off(roster, cx));
    pane(&view, PaneMessage::Select(PROGRAM), &mut native);
    for _ in 0..3 {
        frame(&mut native);
    }
    let rows =
        |native: &mut VisualTestContext| app.rail.read_with(native, |rail, _| rail.rows().to_vec());
    assert_eq!(
        rows(&mut native)[0].note,
        Some(crate::runtime::Note::Loading)
    );
    let strip = window_count(key, "renders.strip.0");
    assert!(strip > 0, "the strip never drew");
    // the seat lands; the rail hears it (by hand: no loader thread reaches
    // a test's scheduler) and the strip follows
    crate::runtime::seat_compiled_for_test(&app.net.network, PROGRAM, "Strip view", "");
    app.rail.update(&mut native, |rail, cx| {
        rail.refresh(cx);
    });
    native.run_until_parked();
    assert_eq!(rows(&mut native)[0].note, None, "the row is still Loading");
    assert_eq!(
        rows(&mut native)[0].label,
        Phrase::as_is("Strip view"),
        "the row kept its name"
    );
    assert_eq!(
        window_count(key, "renders.strip.0"),
        strip + 1,
        "the rail moved and the strip drew other than once"
    );
}

#[gpui_kit::test]
fn a_pane_titled_as_its_program_is_named_once(cx: &mut TestAppContext) {
    const PROGRAM: &str = "chrome-named-once";
    let (app, key, view, mut native) = console(cx);
    crate::runtime::seat_compiled_for_test(&app.net.network, PROGRAM, "Now", "");
    let roster = Roster::listing(&[PROGRAM]);
    app.rail
        .update(&mut native, |rail, cx| rail.read_off(roster, cx));
    pane(&view, PaneMessage::Select(PROGRAM), &mut native);
    let (desk, panes) = app.windows.read_with(&native, |windows, _| {
        let own = windows.own(key).expect("its window");
        (own.desk.clone(), own.panes.clone())
    });
    let instance = desk.read_with(&native, |desk, _| desk.get().panes[0].instance);
    let slices = panes.update(&mut native, |panes, cx| panes.of(instance, cx));
    let mut named = |title: &str| {
        desk.update(&mut native, |desk, cx| {
            desk.say_title(instance, title.into(), cx);
            desk.turned(instance, cx);
        });
        native.run_until_parked();
        let strip = (slices.strip).read_with(&native, |strip, _| strip.get().title.clone());
        let pane = (slices.pane).read_with(&native, |pane, _| pane.get().title.clone());
        (strip, pane)
    };
    assert_eq!(named("Now"), (None, None));
    let item = Some("#general".to_owned());
    assert_eq!(named("#general"), (item.clone(), item));
}

/// A folded tab whose view declares an icon the app has no file for is its
/// name's initial, as the tab of a view that declares none: a test's app
/// bundles no file, so the rail lists both with no icon and neither tab is
/// an icon's 16px box. (The tab that draws its icon is `chrome::tests`': no
/// test's app has a file to draw.)
#[gpui_kit::test]
fn a_folded_tab_with_no_icon_to_draw_is_its_initial(cx: &mut TestAppContext) {
    const DECLARED: &str = "chrome-fold-declared";
    const PLAIN: &str = "chrome-fold-plain";
    let (app, _, _, mut native) = console(cx);
    draw_as(&app, DrawnLayout::Bar, &mut native);
    crate::runtime::seat_compiled_for_test(
        &app.net.network,
        DECLARED,
        "Folded",
        "icons/hammer.svg",
    );
    crate::runtime::seat_compiled_for_test(&app.net.network, PLAIN, "Folded", "");
    let roster = crate::runtime::Roster::listing(&[DECLARED, PLAIN]);
    app.rail
        .update(&mut native, |rail, cx| rail.read_off(roster, cx));
    // how wide the door's tree has each tab, once the bar has measured itself
    let widths = |native: &mut VisualTestContext| {
        for _ in 0..4 {
            frame(native);
        }
        let nodes = native.update(|window, cx| {
            ducktape_host::render::draw_frame(window, cx);
            crate::shell::layers::tests::natives("console", window, cx)
        });
        let nodes = nodes.as_array().unwrap();
        [DECLARED, PLAIN].map(|program| {
            let id = format!("console:rail/{program}");
            let tab = nodes.iter().find(|node| node["id"] == id);
            let tab = tab.unwrap_or_else(|| panic!("no {id}: {nodes:?}"));
            assert_eq!(tab["name"], "Folded", "a folded tab keeps its whole name");
            tab["bounds"][2].as_i64().unwrap() - tab["bounds"][0].as_i64().unwrap()
        })
    };
    let whole = widths(&mut native);
    native.simulate_resize(size(px(400.), px(800.)));
    native.run_until_parked();
    let folded = widths(&mut native);
    assert!(folded[1] < whole[1], "the bar did not fold: {folded:?}");
    assert_eq!(
        folded[0], folded[1],
        "a tab with no icon to draw is not its initial"
    );
}

const CACHED: [&str; 2] = ["renders.chrome", "renders.overlays"];

/// A failure in another's place, as tall, is drawn, and no cached layer is.
#[gpui_kit::test]
fn a_notice_draws_no_cached_layer(cx: &mut TestAppContext) {
    let _on = crate::perf::on_for_test();
    let (app, key, _, mut native) = console(cx);
    super::tests::toast(&app, "one notice", &mut native);
    for _ in 0..4 {
        frame(&mut native);
    }
    let (toast, cached) = (
        window_count(key, "renders.toast"),
        CACHED.map(|layer| window_count(key, layer)),
    );
    super::tests::toast(&app, "two notice", &mut native);
    assert_eq!(
        window_count(key, "renders.toast"),
        toast + 1,
        "the notice was drawn other than once"
    );
    assert_eq!(
        CACHED.map(|layer| window_count(key, layer)),
        cached,
        "a notice drew a cached layer that does not draw it"
    );
}

/// A pref no layer draws (the launcher's shortcut) draws nothing in the window.
#[gpui_kit::test]
fn a_pref_no_layer_draws_draws_nothing(cx: &mut TestAppContext) {
    let _on = crate::perf::on_for_test();
    let (app, key, _, mut native) = console(cx);
    native.run_until_parked();
    let root = window_count(key, "renders");
    app.prefs.update(&mut native, |prefs, cx| {
        prefs.set_launcher_shortcut(Some("ctrl-alt-space".to_owned()), cx)
    });
    native.run_until_parked();
    assert_eq!(
        window_count(key, "renders"),
        root,
        "a pref no layer draws drew the window"
    );
}

#[gpui_kit::test]
fn programs_and_groups_are_named_in_the_readers_language(cx: &mut TestAppContext) {
    use crate::runtime::{says_for_test, seat_started_for_test, slot};
    const FILES: &str = "chrome-names-files";
    const TASKS: &str = "chrome-names-tasks";
    const CHAIN: &str = "chrome-names#1";
    let (app, _, view, mut native) = console(cx);
    let says = says_for_test(&[
        ("Files", "파일"),
        ("Tasks", "할 일"),
        ("Monitor", "모니터링"),
    ]);
    let files = [
        ("name", "Files"),
        ("group", "Monitor"),
        ("says", says.as_str()),
    ];
    let tasks = [("name", "Tasks"), ("says", says.as_str())];
    seat_started_for_test(&app.net.network, FILES, &files);
    seat_started_for_test(&app.net.network, TASKS, &tasks);
    draw_as(&app, DrawnLayout::Bar, &mut native);
    app.session.update(&mut native, |session, cx| {
        let state = SessionState {
            chain: CHAIN.into(),
            ..session.get().clone()
        };
        session.seed(state, cx);
    });
    listed(&app, Roster::listing(&[FILES, TASKS]), &mut native);
    pane(&view, PaneMessage::Select(TASKS), &mut native);
    let korean = ["할 일", "모니터링"];
    let english = ["Tasks", "Monitor"];
    let mut drawn_in = |language: &str, own: [&str; 2], other: [&str; 2]| {
        native.update(|_, cx| ducktape_host::locale::choose(Some(language), cx));
        native.run_until_parked();
        let shown = drawn(&mut native);
        assert!(own.iter().all(|name| named(&shown, name)), "{shown:?}");
        let painted: Vec<String> = native.update(|window, _| {
            let words = window.painted_words().map(|(words, _)| words.to_string());
            words.collect()
        });
        let left = |names: [&str; 2]| painted.iter().any(|words| names.contains(&words.as_str()));
        assert!(!left(other), "{language}: {painted:?}");
        let rail = slot::rail_for_test(CHAIN).rows;
        let grouped = rail.into_iter().find(|row| row.program == FILES);
        let grouped = grouped.expect("the slot is told of it");
        (grouped.label, grouped.group, grouped.group_said)
    };
    let monitor = Some("Monitor".to_owned());
    let told = ("파일".into(), monitor.clone(), Some("모니터링".into()));
    assert_eq!(drawn_in("ko", korean, english), told);
    let told = ("Files".into(), monitor, None);
    assert_eq!(drawn_in("en", english, korean), told);
}
