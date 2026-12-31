//! Settings' Text size on the phone: the number between a minus and a plus, pressed, stepped by the
//! arrows and taken back.
use super::*;
use ducktape_host::session::{DYNAMIC_TYPE_BODY, TextSize};
use gpui_kit::{Pixels, size};

const SMALLER: &str = "account/text-size/smaller";
const NUMBER: &str = "account/text-size";
const LARGER: &str = "account/text-size/larger";
const RESET: &str = "account/text-size/reset";

fn settings(cx: &mut TestAppContext) -> (Entity<Root>, &mut VisualTestContext) {
    let (root, _, cx) = phone(cx);
    cx.simulate_resize(size(px(390.), px(844.)));
    click("tab/account", cx);
    (root, cx)
}

fn drawn(root: &Entity<Root>, cx: &mut VisualTestContext) -> u64 {
    root.read_with(cx, |root, cx| {
        root.shared.prefs.read(cx).get().drawn_text_size().points()
    })
}

fn chooses(points: u64, root: &Entity<Root>, cx: &mut VisualTestContext) {
    root.update(cx, |root, cx| {
        let size = TextSize::at(points);
        (root.shared.prefs).update(cx, |prefs, cx| prefs.set_text_size(size, cx));
    });
    run_out(cx);
}

fn scrolls_the_number_to_the_middle(root: &Entity<Root>, cx: &mut VisualTestContext) {
    let number = cx.debug_bounds(NUMBER).expect(NUMBER);
    root.update(cx, |root, cx| {
        let mut offset = root.settings_scroll.offset();
        offset.y += px(300.) - number.center().y;
        root.settings_scroll.set_offset(offset);
        cx.notify();
    });
    run_out(cx);
}

fn each_press_where_it_stood_meets(
    button: &'static str,
    sizes: impl IntoIterator<Item = u64>,
    root: &Entity<Root>,
    cx: &mut VisualTestContext,
) {
    let pressed_at = cx.debug_bounds(button).expect(button).center();
    for points in sizes {
        cx.simulate_click(pressed_at, gpui_kit::Modifiers::none());
        cx.update(ducktape_host::render::draw_frame);
        assert_eq!(drawn(root, cx), points, "{button}");
        let stands_at = cx.debug_bounds(button).expect(button).center();
        let moved = stands_at - pressed_at;
        let stays = moved.x.abs() < px(1.) && moved.y.abs() < px(1.);
        assert!(stays, "at {points}, {button} moved by {moved:?}");
    }
}

#[gpui_kit::test]
fn the_plus_and_the_minus_are_pressed_again_where_they_were(cx: &mut TestAppContext) {
    let (root, cx) = settings(cx);
    let steps = DYNAMIC_TYPE_BODY.into_iter();
    for [width, height] in [[390., 844.], [375., 667.]] {
        cx.simulate_resize(size(px(width), px(height)));
        chooses(14, &root, cx);
        scrolls_the_number_to_the_middle(&root, cx);
        each_press_where_it_stood_meets(LARGER, steps.clone().skip(1), &root, cx);
        each_press_where_it_stood_meets(SMALLER, steps.clone().rev().skip(1), &root, cx);
    }
}

#[gpui_kit::test]
fn at_an_end_the_button_that_would_go_past_it_takes_no_press(cx: &mut TestAppContext) {
    let (root, cx) = settings(cx);
    let ends = [
        (14, [SMALLER, "Button Smaller text"], LARGER, 15),
        (53, [LARGER, "Button Larger text"], SMALLER, 47),
    ];
    for (end, [off, name], on, next) in ends {
        chooses(end, &root, cx);
        scrolls_the_number_to_the_middle(&root, cx);
        let is_said_to_be_off = told::told(cx).iter().any(|node| {
            let state = node["state"].as_array();
            let is_off = state.is_some_and(|state| state.iter().any(|state| state == "disabled"));
            is_off && told::said(node) == name
        });
        assert!(is_said_to_be_off, "{name} at {end}");
        click(off, cx);
        assert_eq!(drawn(&root, cx), end);
        click(on, cx);
        assert_eq!(drawn(&root, cx), next);
    }
}

#[gpui_kit::test]
fn the_arrows_step_the_number_and_reset_gives_it_the_keys_as_it_goes(cx: &mut TestAppContext) {
    let (root, cx) = settings(cx);
    told::tab_to("Slider Text size", cx);
    for (key, points) in [
        ("right", 19),
        ("up", 21),
        ("left", 19),
        ("down", 17),
        ("up", 19),
    ] {
        told::press(key, cx);
        assert_eq!(drawn(&root, cx), points, "{key}");
    }
    told::tab_to("Button Reset text size", cx);
    told::press("enter", cx);
    run_out(cx);
    let chosen = root.read_with(cx, |root, cx| root.shared.prefs.read(cx).get().text_size);
    assert_eq!(chosen, None);
    assert!(cx.debug_bounds(RESET).is_none());
    assert_eq!(told::with_the_keys(cx), "Slider Text size");
}

/// How tall the sample's words stand, and how tall a line of what is read here is.
fn sample_and_a_read_line(cx: &mut VisualTestContext) -> (Pixels, Pixels) {
    const SAMPLE: &str = "Rooms and pages read at this size.";
    cx.update(ducktape_host::render::draw_frame);
    cx.update(|window, cx| {
        let (_, at) = (window.painted_words())
            .find(|(words, _)| *words == SAMPLE)
            .expect(SAMPLE);
        (at.size.height, look::Letters::chosen(cx).line(look::BODY))
    })
}

#[gpui_kit::test]
fn the_sample_is_set_as_what_is_read_is(cx: &mut TestAppContext) {
    let (root, cx) = settings(cx);
    chooses(17, &root, cx);
    scrolls_the_number_to_the_middle(&root, cx);
    for points in [17, 19] {
        assert_eq!(drawn(&root, cx), points);
        let (sample, line) = sample_and_a_read_line(cx);
        let same = (sample - line).abs() < px(1.);
        assert!(same, "at {points}, {sample:?} for a line of {line:?}");
        click(LARGER, cx);
    }
}
