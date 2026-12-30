//! A press on the strip at a window's top, where the app draws it as on a Mac: under every screen that can
//! stand there it moves the window once it strays, unless something drawn there takes it.
use super::*;
use crate::shell::PaneMessage;
use crate::shell::layers::tests::{DESK_AT, WINDOW, draw_as, pane, pop_out, show};
use crate::shell::layers::{BAR, NETWORK_RAIL, TITLE};
use crate::shell::panes_tests::{
    bounds as box_of, carried, console, console_listing, let_go, moved, pane_box, place, programs,
    settle, side_by_side,
};
use crate::ui::layout::Side;
use ducktape_host::backend::KeySeat;
use ducktape_host::contract::testing::draws_the_title_bar_for_test;

type At = (f32, f32);

/// How often the window is asked to go along with a press at `at` that strays, and strays on.
fn moves(at: At, native: &mut VisualTestContext) -> usize {
    let before = native.window_moves_started();
    let [near, far] = [40., 60.].map(|by| (at.0 + by, at.1 + 3.));
    carried(native, at, near);
    moved(native, far);
    let_go(native, far);
    native.window_moves_started() - before
}

fn pressed_twice(at: At, native: &mut VisualTestContext) {
    native.simulate_event(gpui_kit::MouseDownEvent {
        position: gpui_kit::point(px(at.0), px(at.1)),
        click_count: 2,
        ..Default::default()
    });
    let_go(native, at);
}

fn middle_of(id: &str, native: &mut VisualTestContext) -> At {
    let [x0, y0, x1, y1] = box_of(native, id).map(|edge| edge as f32);
    ((x0 + x1) / 2., (y0 + y1) / 2.)
}

/// On the words of a name that has its strip to itself, and in the room it leaves.
fn on_and_beside_its_name(index: usize, native: &mut VisualTestContext) -> [At; 2] {
    let [x0, y0, x1, y1] = box_of(native, &format!("pane/{index}/title")).map(|edge| edge as f32);
    [x0 + 8., x1 - 8.].map(|x| (x, (y0 + y1) / 2.))
}

fn at(screen: Screen) -> Seed {
    let mut seed = Seed::boot();
    seed.screen = screen;
    seed
}

fn the_first_opening() -> Seed {
    let mut seed = Seed::boot();
    seed.prefs.intro_waits = true;
    seed
}

fn waits_on_its_key(layout: DrawnLayout) -> Seed {
    let mut seed = seeds::desk().drawn_as(layout);
    seed.account.account = None;
    seed.account.presumed_signed_in = true;
    seed.account.key = KeySeat::Opening;
    seed
}

const LONG: &str = "a-network-whose-name-is-longer-than-any-column-is-wide";

fn named_at_length() -> Seed {
    let mut seed = seeds::desk().drawn_as(DrawnLayout::Sidebar);
    seed.session.network = LONG.into();
    seed
}

fn says(what: &str) -> Seed {
    let mut seed = seeds::desk().drawn_as(DrawnLayout::Sidebar);
    seed.toast = Phrase::as_is(what.to_owned());
    seed
}

/// `x` lies clear of every control in the strip of the screen `seed` opens on, which draws `shows`.
fn its_top_moves_the_window((seed, shows, x): (Seed, &str, f32), cx: &mut TestAppContext) {
    draws_the_title_bar_for_test(true);
    let (_view, mut native) = open(seed, cx);
    let nodes = native.update(draw).to_string();
    assert!(nodes.contains(shows), "{shows} is not there: {nodes}");
    assert_eq!(moves((x, 16.), &mut native), 1, "over {shows}");
    assert_eq!(moves((x, 100.), &mut native), 0, "under the strip");
    native.update(|window, _| window.toggle_fullscreen());
    native.run_until_parked();
    assert_eq!(moves((x, 16.), &mut native), 0, "with the whole screen");
}

mod the_top_moves_the_window {
    use super::*;

    const COLUMN: f32 = NETWORK_RAIL + 110.;
    const DESK: f32 = DESK_AT.0 + 300.;

    each! { its_top_moves_the_window:
        connect => (at(Screen::Connect), "launcher.connect", 640.),
        sign_in => (at(Screen::Unlock { awaiting: false }), "launcher.sign-in", 640.),
        account => (
            at(Screen::Account { step: AccountStep::Name }),
            "launcher.account-step",
            640.,
        ),
        layout => (seeds::layout_step(), "launcher.layout-step", 640.),
        intro => (the_first_opening(), "intro-skip", 640.),
        key_over_the_desk => (
            waits_on_its_key(DrawnLayout::Sidebar),
            "Opening this device's key",
            DESK,
        ),
        key_in_separate_windows => (
            waits_on_its_key(DrawnLayout::Headless),
            "Opening this device's key",
            640.,
        ),
        bar => (seeds::desk().drawn_as(DrawnLayout::Bar), "shell:rail-search", 500.),
        column => (named_at_length(), LONG, DESK_AT.0 - 20.),
        separate_windows => (
            seeds::desk().drawn_as(DrawnLayout::Headless),
            "control-center",
            COLUMN,
        ),
        notice => (says("no route to host"), "no route to host", DESK),
    }
}

#[gpui_kit::test]
fn a_press_that_stays_or_is_a_controls_moves_no_window(cx: &mut TestAppContext) {
    draws_the_title_bar_for_test(true);
    let (_, _, _, mut native) = console(cx);
    let name = middle_of("pane/0/title", &mut native);
    let at = gpui_kit::point(px(name.0), px(name.1));
    native.simulate_click(at, gpui_kit::Modifiers::none());
    assert_eq!(native.window_moves_started(), 0, "a press that stays");
    for control in ["pane/0/more", "pane/0/close"] {
        let control = middle_of(control, &mut native);
        carried(&mut native, control, (control.0 - 40., control.1));
        let_go(&mut native, (control.0 - 40., control.1));
        assert_eq!(native.window_moves_started(), 0, "a control's");
    }
}

#[gpui_kit::test]
fn the_intros_skip_moves_no_window(cx: &mut TestAppContext) {
    draws_the_title_bar_for_test(true);
    let (_view, mut native) = open(the_first_opening(), cx);
    let [x0, y0, x1, _] = native.update(|window, cx| bounds(&draw(window, cx), "shell:intro-skip"));
    assert!(y0 + 6. < BAR, "it is in the strip");
    assert_eq!(moves(((x0 + x1) / 2., y0 + 6.), &mut native), 0);
}

#[gpui_kit::test]
fn a_tab_of_the_bar_moves_no_window(cx: &mut TestAppContext) {
    const ALONE: &str = "tests/tab-of-its-own";
    const GROUPED: &str = "tests/tab-in-a-group";
    draws_the_title_bar_for_test(true);
    let (app, _, view, mut native) = console_listing(&[ALONE, GROUPED], cx);
    crate::runtime::seat_grouped_for_test(&app.net.network, GROUPED, "Grouped", "Monitor");
    app.rail
        .update(&mut native, |rail, cx| _ = rail.refresh(cx));
    draw_as(&app, DrawnLayout::Bar, &mut native);
    settle(&mut native);
    let alone = middle_of(
        &format!("rail/{}", crate::runtime::slug(ALONE)),
        &mut native,
    );
    let group = middle_of("rail-group/Monitor", &mut native);
    show(&view, Some(Overlay::Approve), &mut native);
    for tab in [alone, group] {
        assert_eq!(moves(tab, &mut native), 0, "no hand takes it now");
    }
    show(&view, None, &mut native);
    for tab in [alone, group] {
        assert_eq!(moves(tab, &mut native), 0);
        pressed_twice(tab, &mut native);
        assert_eq!(native.titlebar_double_clicks(), 0);
    }
}

#[gpui_kit::test]
fn a_tab_is_carried_and_the_strip_beside_it_moves_the_window(cx: &mut TestAppContext) {
    const STAYS: &str = "tests/a-tab-stays";
    const GOES: &str = "tests/a-tab-goes";
    draws_the_title_bar_for_test(true);
    let (_, _, view, mut native) = console_listing(&[STAYS, GOES], cx);
    for program in [STAYS, GOES] {
        pane(&view, PaneMessage::Open(program), &mut native);
    }
    settle(&mut native);
    let tab = middle_of("pane/1/title", &mut native);
    let beside = (WINDOW.0 - 250., tab.1);
    assert_eq!(moves(beside, &mut native), 1);
    let right = (WINDOW.0 - 20., 400.);
    carried(&mut native, tab, right);
    assert!(place(&mut native).is_some(), "the tab is carried");
    let_go(&mut native, right);
    assert_eq!(programs(&mut native, &view), [STAYS, GOES]);
    assert_eq!(native.window_moves_started(), 1, "and the window stays");
}

#[gpui_kit::test]
fn a_lone_name_carries_its_pane_and_the_room_beside_it_the_window(cx: &mut TestAppContext) {
    draws_the_title_bar_for_test(true);
    let (_, _, view, mut native) = console(cx);
    let [name, _] = on_and_beside_its_name(0, &mut native);
    assert_eq!(moves(name, &mut native), 1, "the only pane goes nowhere");
    side_by_side(&view, &mut native);
    let [left, right] = [0, 1].map(|index| pane_box(&mut native, index));
    let [name, room] = on_and_beside_its_name(1, &mut native);
    assert_eq!(moves(room, &mut native), 1);
    assert_eq!(pane_box(&mut native, 1), right, "its pane stays");
    let over_the_other = (DESK_AT.0 + 20., 400.);
    carried(&mut native, name, over_the_other);
    let_go(&mut native, over_the_other);
    assert_eq!(pane_box(&mut native, 1), left);
    assert_eq!(native.window_moves_started(), 2, "and the window stays");
}

#[gpui_kit::test]
fn a_strip_under_another_pane_carries_by_all_of_it(cx: &mut TestAppContext) {
    draws_the_title_bar_for_test(true);
    let (_, _, view, mut native) = console(cx);
    side_by_side(&view, &mut native);
    pane(&view, PaneMessage::Carry(Side::Bottom), &mut native);
    let [_, top, ..] = pane_box(&mut native, 1);
    assert!(top > 0, "it is under the other");
    let [_, room] = on_and_beside_its_name(1, &mut native);
    let over_the_other = (room.0, 200.);
    carried(&mut native, room, over_the_other);
    assert!(place(&mut native).is_some());
    let_go(&mut native, over_the_other);
    assert_eq!(native.window_moves_started(), 0);
}

#[gpui_kit::test]
fn two_presses_show_a_pane_alone_or_ask_the_system_and_never_both(cx: &mut TestAppContext) {
    draws_the_title_bar_for_test(true);
    let (_, _, view, mut native) = console(cx);
    let [name, _] = on_and_beside_its_name(0, &mut native);
    pressed_twice(name, &mut native);
    assert_eq!(native.titlebar_double_clicks(), 1, "one pane has no other");
    side_by_side(&view, &mut native);
    let shown =
        |native: &mut VisualTestContext| view.read_with(native, |view, cx| view.layout(cx).shown());
    let [_, room] = on_and_beside_its_name(1, &mut native);
    pressed_twice(room, &mut native);
    assert_eq!(shown(&mut native), [1]);
    assert_eq!(
        native.titlebar_double_clicks(),
        1,
        "the system is not asked"
    );
    assert_eq!(native.window_moves_started(), 0);
}

#[gpui_kit::test]
fn a_pop_out_goes_by_its_name(cx: &mut TestAppContext) {
    draws_the_title_bar_for_test(true);
    let (app, key, view, mut native) = console(cx);
    side_by_side(&view, &mut native);
    let (_, handle, _) = pop_out(&app, key, &view, &mut native);
    let mut out = VisualTestContext::from_window(handle, cx);
    let [name, _] = on_and_beside_its_name(0, &mut out);
    assert_eq!(moves(name, &mut out), 1);
    assert_eq!(moves((name.0, TITLE + 20.), &mut out), 0, "its page");
    pressed_twice(name, &mut out);
    assert_eq!(out.titlebar_double_clicks(), 1);
}

#[gpui_kit::test]
fn where_the_system_draws_the_title_bar_nothing_here_moves_the_window(cx: &mut TestAppContext) {
    let (_, _, view, mut native) = console(cx);
    let [name, _] = on_and_beside_its_name(0, &mut native);
    let head = (NETWORK_RAIL + 110., 16.);
    for spot in [name, head] {
        assert_eq!(moves(spot, &mut native), 0);
        pressed_twice(spot, &mut native);
        assert_eq!(native.titlebar_double_clicks(), 0);
    }
    side_by_side(&view, &mut native);
    let [_, room] = on_and_beside_its_name(1, &mut native);
    carried(&mut native, room, (DESK_AT.0 + 20., 400.));
    assert!(place(&mut native).is_some(), "the whole strip carries it");
    let_go(&mut native, room);
}
