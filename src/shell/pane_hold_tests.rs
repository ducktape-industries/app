//! The pane keyboard operations: ⌘⇧↩ fills, ⌘⇧M holds a window for the
//! arrows, Search offers both, and Shift+Return on a bar tab shows its
//! program in the window in front.
use super::entities::{Entities, Overlay, Popover, Spot};
use super::layers::tests::{run_spot, show};
use super::panes_tests::{console, draw, in_front, key, panes, settle};
use super::*;
use gpui_kit::{Entity, Keystroke, TestAppContext, VisualTestContext, Window};

type Setup = (Entities, WindowKey, Entity<WindowRoot>, VisualTestContext);

fn desk_of_two(cx: &mut TestAppContext) -> Setup {
    let (app, key, view, mut native) = console(cx);
    key_split(&mut native);
    settle(&mut native);
    (app, key, view, native)
}

pub(super) fn focus_control(id: &str, window: &mut Window, cx: &mut gpui_kit::App) {
    for _ in 0..64 {
        draw(window, cx);
        let held = super::layers::tests::holding(window, cx);
        if held.is_some_and(|held| held.borrow().id == id) {
            return;
        }
        window.focus_next(cx);
    }
    panic!("Tab never reached {id}");
}

fn key_split(native: &mut VisualTestContext) {
    key(native, "secondary-n");
}

fn frame(native: &mut VisualTestContext, view: &Entity<WindowRoot>, index: usize) -> layout::Frame {
    native.update(|_, cx| view.read(cx).layout(cx).panes[index].frame.unwrap())
}

fn held(native: &mut VisualTestContext, view: &Entity<WindowRoot>) -> bool {
    native.update(|_, cx| view.read(cx).layout(cx).held.is_some())
}

fn filled(native: &mut VisualTestContext, view: &Entity<WindowRoot>) -> bool {
    native.update(|_, cx| view.read(cx).layout(cx).filled)
}

fn focused(native: &mut VisualTestContext) -> Option<gpui_kit::FocusHandle> {
    native.update(|window, cx| window.focused(cx))
}

fn stroke(native: &mut VisualTestContext, stroke: &str) {
    key(native, stroke);
    settle(native);
}

fn has_keys(native: &mut VisualTestContext, id: &str) -> bool {
    native
        .update(draw)
        .as_array()
        .unwrap()
        .iter()
        .any(|node| node["id"] == id && node["keys"] == true)
}

#[gpui_kit::test]
fn the_fill_chord_fills_the_window_in_front_and_again_puts_it_back(cx: &mut TestAppContext) {
    let (_, _, view, mut native) = desk_of_two(cx);
    let before = frame(&mut native, &view, 1);
    stroke(&mut native, "secondary-shift-enter");
    assert!(filled(&mut native, &view));
    assert_eq!(frame(&mut native, &view, 1), before, "its frame kept");
    assert!(in_front(&mut native, &view), "the keys stay in the window");
    stroke(&mut native, "secondary-shift-enter");
    assert!(!filled(&mut native, &view));
    assert_eq!(frame(&mut native, &view, 1), before);
    assert_eq!(panes(&mut native, &view), (2, 1));
}

#[gpui_kit::test]
fn the_hold_chord_gives_the_arrows_to_the_window(cx: &mut TestAppContext) {
    let (_, _, view, mut native) = desk_of_two(cx);
    let start = frame(&mut native, &view, 1);
    let previous = focused(&mut native);
    stroke(&mut native, "secondary-shift-m");
    assert!(held(&mut native, &view));
    assert!(in_front(&mut native, &view));
    assert_ne!(focused(&mut native), previous, "the box has the keys");

    stroke(&mut native, "right");
    stroke(&mut native, "down");
    let moved = frame(&mut native, &view, 1);
    assert_eq!((moved.x, moved.y), (start.x + 8., start.y + 8.));
    assert_eq!(
        (moved.w, moved.h),
        (start.w, start.h),
        "moving does not size"
    );
    stroke(&mut native, "shift-left");
    stroke(&mut native, "shift-up");
    let moved = frame(&mut native, &view, 1);
    assert_eq!((moved.x, moved.y), (start.x - 24., start.y - 24.));

    stroke(&mut native, "alt-right");
    stroke(&mut native, "alt-shift-down");
    let sized = frame(&mut native, &view, 1);
    assert_eq!(
        (sized.x, sized.y),
        (moved.x, moved.y),
        "sizing does not move"
    );
    assert_eq!((sized.w, sized.h), (start.w + 8., start.h + 32.));
    stroke(&mut native, "alt-left");
    stroke(&mut native, "alt-up");
    let sized = frame(&mut native, &view, 1);
    assert_eq!((sized.w, sized.h), (start.w, start.h + 24.));
    assert!(held(&mut native, &view), "arrows do not end the hold");

    stroke(&mut native, "enter");
    assert!(!held(&mut native, &view));
    assert_eq!(frame(&mut native, &view, 1), sized);
    assert_eq!(focused(&mut native), previous, "the keys came back");
}

#[gpui_kit::test]
fn a_hold_stops_at_the_desk_and_at_the_smallest_window(cx: &mut TestAppContext) {
    let (_, _, view, mut native) = desk_of_two(cx);
    let desk = native.update(|_, cx| view.read(cx).layout(cx).desk());
    stroke(&mut native, "secondary-shift-m");
    for _ in 0..60 {
        key(&mut native, "shift-right");
    }
    settle(&mut native);
    let moved = frame(&mut native, &view, 1);
    assert_eq!(moved.x + moved.w, desk.0, "{moved:?} on {desk:?}");
    for _ in 0..60 {
        key(&mut native, "alt-shift-right");
    }
    settle(&mut native);
    assert_eq!(
        frame(&mut native, &view, 1),
        moved,
        "sizing at the desk's edge neither grows nor slides"
    );
    for _ in 0..60 {
        key(&mut native, "alt-shift-left");
        key(&mut native, "alt-shift-up");
    }
    settle(&mut native);
    let small = frame(&mut native, &view, 1);
    assert_eq!((small.w, small.h), (layout::MIN_WIDTH, layout::MIN_HEIGHT));
}

#[gpui_kit::test]
fn escape_puts_the_window_back_and_a_fill_with_it(cx: &mut TestAppContext) {
    let (_, _, view, mut native) = desk_of_two(cx);
    let previous = focused(&mut native);
    let start = frame(&mut native, &view, 1);
    stroke(&mut native, "secondary-shift-m");
    stroke(&mut native, "shift-right");
    stroke(&mut native, "alt-shift-down");
    stroke(&mut native, "escape");
    assert!(!held(&mut native, &view));
    assert_eq!(frame(&mut native, &view, 1), start);
    assert_eq!(focused(&mut native), previous);

    stroke(&mut native, "secondary-shift-enter");
    assert!(filled(&mut native, &view));
    stroke(&mut native, "secondary-shift-m");
    assert!(!filled(&mut native, &view), "the hold left fill");
    stroke(&mut native, "shift-left");
    assert_ne!(frame(&mut native, &view, 1), start);
    stroke(&mut native, "escape");
    assert!(filled(&mut native, &view));
    assert_eq!(frame(&mut native, &view, 1), start);
}

#[gpui_kit::test]
fn space_keeps_and_any_other_key_ends_the_hold_keeping_the_window(cx: &mut TestAppContext) {
    let (_, _, view, mut native) = desk_of_two(cx);
    let previous = focused(&mut native);
    for ending in ["space", "a", "tab", "secondary-shift-m"] {
        stroke(&mut native, "secondary-shift-m");
        assert!(held(&mut native, &view), "held before {ending}");
        stroke(&mut native, "shift-right");
        let kept = frame(&mut native, &view, 1);
        stroke(&mut native, ending);
        assert!(!held(&mut native, &view), "{ending} left the hold on");
        assert_eq!(frame(&mut native, &view, 1), kept, "{ending} kept it");
        if ending != "tab" {
            assert_eq!(
                focused(&mut native),
                previous,
                "{ending}: the keys came back"
            );
        }
    }
}

#[gpui_kit::test]
fn keys_moved_elsewhere_end_the_hold_and_stay_there(cx: &mut TestAppContext) {
    let (_, _, view, mut native) = desk_of_two(cx);
    stroke(&mut native, "secondary-shift-m");
    native.update(|window, cx| focus_control("rail-connection", window, cx));
    settle(&mut native);
    assert!(!held(&mut native, &view));
    assert!(has_keys(&mut native, "console:rail-connection"));
    stroke(&mut native, "secondary-shift-m");
    assert!(held(&mut native, &view));
    stroke(&mut native, "tab");
    assert!(!held(&mut native, &view));
    assert!(in_front(&mut native, &view), "Tab left them in the window");
}

#[gpui_kit::test]
fn after_an_overlay_the_keys_go_back_to_what_had_them_before_the_hold(cx: &mut TestAppContext) {
    let (_, _, view, mut native) = desk_of_two(cx);
    native.update(|window, cx| focus_control("rail-connection", window, cx));
    settle(&mut native);
    let previous = focused(&mut native);
    stroke(&mut native, "secondary-shift-m");
    assert!(held(&mut native, &view));
    stroke(&mut native, "secondary-k");
    assert!(!held(&mut native, &view));
    stroke(&mut native, "escape");
    assert_eq!(focused(&mut native), previous);
    assert!(has_keys(&mut native, "console:rail-connection"));
}

#[gpui_kit::test]
fn a_held_window_sent_back_remembers_what_had_its_keys(cx: &mut TestAppContext) {
    let (_, _, view, mut native) = desk_of_two(cx);
    let previous = focused(&mut native);
    let remembered = |native: &mut VisualTestContext| {
        native.update(|_, cx| {
            let view = view.read(cx);
            let instance = view.layout(cx).panes[1].instance;
            view.panes.read(cx).pane_keys[&instance].1.clone()
        })
    };
    stroke(&mut native, "secondary-shift-m");
    stroke(&mut native, "secondary-1");
    assert!(!held(&mut native, &view));
    assert_eq!(remembered(&mut native), previous);
    stroke(&mut native, "secondary-2");
    assert_eq!(focused(&mut native), previous);
}

#[gpui_kit::test]
fn a_press_or_the_window_losing_the_keys_ends_the_hold(cx: &mut TestAppContext) {
    let (_, _, view, mut native) = desk_of_two(cx);
    let previous = focused(&mut native);
    let title = frame(&mut native, &view, 1);
    stroke(&mut native, "secondary-shift-m");
    assert!(held(&mut native, &view));
    native.simulate_click(
        gpui_kit::point(
            gpui_kit::px(title.x + 100.),
            gpui_kit::px(title.y + layers::BAR + 12.),
        ),
        gpui_kit::Modifiers::none(),
    );
    settle(&mut native);
    assert!(!held(&mut native, &view), "a press");
    assert_eq!(focused(&mut native), previous, "the keys came back");
    stroke(&mut native, "secondary-shift-m");
    assert!(held(&mut native, &view));
    native.update(|window, _| window.activate_window());
    native.run_until_parked();
    assert!(held(&mut native, &view), "activation dropped the hold");
    native.deactivate_window();
    settle(&mut native);
    assert!(!held(&mut native, &view), "the window lost the keys");
}

#[gpui_kit::test]
fn the_chords_and_the_menu_do_nothing_under_an_overlay(cx: &mut TestAppContext) {
    let (_, _, view, mut native) = desk_of_two(cx);
    let before = frame(&mut native, &view, 1);
    show(&view, Some(Overlay::Menu(Popover::Node)), &mut native);
    stroke(&mut native, "secondary-shift-m");
    stroke(&mut native, "secondary-shift-enter");
    native.update(|window, cx| {
        window.dispatch_action(Box::new(keys::HoldPane), cx);
        window.dispatch_action(Box::new(keys::FillPane), cx);
    });
    settle(&mut native);
    assert!(!held(&mut native, &view));
    assert!(!filled(&mut native, &view));
    assert_eq!(frame(&mut native, &view, 1), before);
}

#[gpui_kit::test]
fn the_hold_is_told_in_words_once_while_it_lasts(cx: &mut TestAppContext) {
    let (_, _, _, mut native) = desk_of_two(cx);
    let count = |native: &mut VisualTestContext| {
        native
            .update(draw)
            .as_array()
            .unwrap()
            .iter()
            .filter(|node| {
                node["name"]
                    .as_str()
                    .is_some_and(|name| name.starts_with("Moving "))
            })
            .count()
    };
    assert_eq!(count(&mut native), 0);
    stroke(&mut native, "secondary-shift-m");
    assert_eq!(count(&mut native), 1, "one announcement while held");
    stroke(&mut native, "escape");
    assert_eq!(count(&mut native), 0);
}

#[test]
fn chords_with_shift_are_written_for_the_platform() {
    let (fill, hold) = (chord_label("⇧↩"), chord_label("⇧M"));
    match cfg!(target_os = "macos") {
        true => assert_eq!((fill.as_str(), hold.as_str()), ("⌘⇧↩", "⌘⇧M")),
        false => assert_eq!(
            (fill.as_str(), hold.as_str()),
            ("Ctrl Shift Enter", "Ctrl Shift M")
        ),
    }
    assert_eq!(chord_label("K").replace("Ctrl ", "⌘"), "⌘K");
}

#[gpui_kit::test]
fn shift_return_on_a_bar_tab_shows_it_in_this_window(cx: &mut TestAppContext) {
    let (app, _, view, mut native) = console(cx);
    let roster = crate::runtime::Roster::listing(&["hold-tab-a", "hold-tab-b"]);
    app.rail
        .update(&mut native, |rail, cx| rail.read_off(roster, cx));
    native.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.pane_message(PaneMessage::Open("hold-tab-a"), window, cx);
            view.pane_message(PaneMessage::Split("hold-tab-a"), window, cx);
        })
    });
    settle(&mut native);
    let front = |native: &mut VisualTestContext| {
        native.update(|_, cx| {
            let layout = view.read(cx).layout(cx);
            (layout.panes.len(), layout.panes[layout.focused()].program)
        })
    };
    assert_eq!(front(&mut native), (3, "hold-tab-a"));
    native.update(|window, cx| {
        focus_control("rail/hold-tab-a", window, cx);
        window.dispatch_keystroke(Keystroke::parse("right").unwrap(), cx);
    });
    settle(&mut native);
    native.update(|window, cx| {
        window.dispatch_keystroke(Keystroke::parse("shift-enter").unwrap(), cx)
    });
    settle(&mut native);
    assert_eq!(
        front(&mut native),
        (3, "hold-tab-b"),
        "shown in the window in front, no window added"
    );
}

#[gpui_kit::test]
fn search_offers_fill_and_hold_while_a_window_has_a_frame(cx: &mut TestAppContext) {
    let (_, _, view, mut native) = desk_of_two(cx);
    show(&view, Some(Overlay::Spotlight), &mut native);
    let nodes = native.update(draw);
    let titles: Vec<_> = nodes
        .as_array()
        .unwrap()
        .iter()
        .filter(|node| node["role"] == "ListBoxOption")
        .map(|node| node["name"].as_str().unwrap().to_owned())
        .collect();
    assert!(titles.contains(&"Fill window".to_owned()), "{titles:?}");
    assert!(
        titles.contains(&"Move or size window".to_owned()),
        "{titles:?}"
    );
}

#[gpui_kit::test]
fn a_hold_run_from_a_drawn_search_keeps_the_keys(cx: &mut TestAppContext) {
    let (_, _, view, mut native) = desk_of_two(cx);
    let before = frame(&mut native, &view, 1);
    show(&view, Some(Overlay::Spotlight), &mut native);
    settle(&mut native);
    run_spot(&view, Spot::HoldWindow, &mut native);
    settle(&mut native);
    assert!(held(&mut native, &view), "Search closing ended the hold");
    stroke(&mut native, "right");
    assert_eq!(frame(&mut native, &view, 1).x, before.x + 8.);
    stroke(&mut native, "escape");
    assert!(!held(&mut native, &view));
    assert!(
        in_front(&mut native, &view),
        "the keys went back to the window"
    );
}

#[gpui_kit::test]
fn a_fill_run_from_a_drawn_search_leaves_the_keys_in_front(cx: &mut TestAppContext) {
    let (_, _, view, mut native) = desk_of_two(cx);
    show(&view, Some(Overlay::Spotlight), &mut native);
    settle(&mut native);
    run_spot(&view, Spot::FillWindow, &mut native);
    settle(&mut native);
    assert!(filled(&mut native, &view));
    assert!(
        in_front(&mut native, &view),
        "the window in front has the keys"
    );
}

#[gpui_kit::test]
fn the_snap_chords_put_the_window_in_front_on_its_half_of_the_desk(cx: &mut TestAppContext) {
    use crate::ui::layout::{INSET, Side};
    let (_, _, view, mut native) = desk_of_two(cx);
    stroke(&mut native, "secondary-shift-enter");
    assert!(filled(&mut native, &view));
    let desk = native.update(|_, cx| view.read(cx).layout(cx).desk());
    for (chord, side) in super::keys::snap_keys() {
        stroke(&mut native, chord);
        let at = frame(&mut native, &view, 1);
        assert!(!filled(&mut native, &view), "{chord}");
        assert_eq!(panes(&mut native, &view), (2, 1), "{chord}");
        match side {
            Side::Left => assert_eq!((at.x, at.y, at.h), (INSET, INSET, desk.1 - 2. * INSET)),
            Side::Right => assert_eq!((at.x + at.w, at.y), (desk.0 - INSET, INSET)),
            Side::Top => assert_eq!((at.x, at.y, at.w), (INSET, INSET, desk.0 - 2. * INSET)),
            Side::Bottom => assert_eq!((at.y + at.h, at.x), (desk.1 - INSET, INSET)),
        }
    }
}

#[gpui_kit::test]
fn the_text_size_keys_size_the_window_in_front_alone(cx: &mut TestAppContext) {
    use ducktape_host::session::TextSize;
    let (app, _, view, mut native) = desk_of_two(cx);
    let sizes = |native: &mut VisualTestContext| {
        native.update(|_, cx| {
            let layout = view.read(cx).layout(cx);
            let own: Vec<Option<u64>> = (layout.panes.iter())
                .map(|pane| pane.text_size.map(TextSize::points))
                .collect();
            let seated: Vec<Option<u64>> = (layout.panes.iter())
                .filter_map(|pane| app.seats.read(cx).seat(pane.instance))
                .map(|seat| seat.read(cx).placed().text_size.map(TextSize::points))
                .collect();
            let every_window = app.prefs.read(cx).get().drawn_text_size().points();
            let kept = ducktape_host::backend::load_text_size();
            (own, seated, every_window, kept)
        })
    };
    let untouched = (vec![None, None], vec![None], 17, None);
    stroke(&mut native, "secondary-=");
    assert_eq!(sizes(&mut native), untouched, "an empty window has no view");
    native.update(|window, cx| {
        view.update(cx, |root, cx| {
            root.pane_message(layout::PaneMessage::Focus(0), window, cx)
        })
    });
    settle(&mut native);
    show(&view, Some(Overlay::Spotlight), &mut native);
    settle(&mut native);
    stroke(&mut native, "secondary-=");
    assert_eq!(sizes(&mut native), untouched, "nothing under an overlay");
    show(&view, None, &mut native);
    settle(&mut native);
    stroke(&mut native, "secondary-=");
    let sized = |points| (vec![Some(points), None], vec![Some(points)], 17, None);
    assert_eq!(sizes(&mut native), sized(19));
    stroke(&mut native, "secondary-+");
    assert_eq!(sizes(&mut native), sized(21));
    for _ in 0..4 {
        stroke(&mut native, "secondary--");
    }
    assert_eq!(sizes(&mut native), sized(15));
    stroke(&mut native, "secondary-0");
    assert_eq!(sizes(&mut native), untouched);
}
