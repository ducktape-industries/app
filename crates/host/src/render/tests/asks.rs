//! What each draw of a view's tree is said to be for.

use super::alone::{display_frames, page, painted, seated};
use super::*;
use crate::perf::draws::told::{drawn_for, listen};
use gpui_kit::{ScrollDelta, ScrollEvent};

const LIT: u32 = 0x778899;

fn page_with_a_button(answer: &str) -> wire::Node {
    let look = div().w_full().h(px(20.)).flex_none();
    let mut button = container_with_style("button", look.bg(rgb(LIT)).style().clone(), []);
    let mut page = page(answer);
    if let wire::Node::Container(button) = &mut button {
        button.interactivity = Some(Box::new(wire::Interactivity {
            hover: Some(crate::render::test_style(
                div().bg(rgb(0xffffff)).style().clone(),
            )),
            ..Default::default()
        }));
    }
    if let wire::Node::Container(page) = &mut page {
        page.children.insert(0, button);
    }
    page
}

#[gpui_kit::test]
fn a_draw_is_for_the_pointer_the_wheel_or_the_program_that_asked(
    cx: &mut gpui_kit::TestAppContext,
) {
    let answer = "one two ".repeat(60);
    let (tree, mut native) = seated(page_with_a_button(&answer), cx);
    native.update(|_, cx| listen(cx));
    let list = point(px(20.), px(80.));
    native.simulate_mouse_move(list, None, Default::default());
    display_frames(2, &native);
    let button = painted(&mut native, LIT).center();
    drawn_for("mouse_move");

    native.simulate_mouse_move(button, None, Default::default());
    display_frames(2, &native);
    let hovered = drawn_for("mouse_move");
    assert!(!hovered.is_empty(), "the button lights up");
    assert!(hovered.iter().all(Option::is_none), "{hovered:?}");

    native.simulate_event(ScrollEvent {
        position: list,
        delta: ScrollDelta::Pixels(point(px(0.), px(-40.))),
        ..Default::default()
    });
    display_frames(2, &native);
    assert!(!drawn_for("scroll").is_empty(), "the list scrolls");

    let longer = page_with_a_button(&format!("{answer}three"));
    native.update(|_, cx| {
        let _asking = gpui_kit::asking("program");
        tree.update(cx, |tree, cx| tree.replace(longer, &[], cx))
    });
    display_frames(2, &native);
    assert!(!drawn_for("program").is_empty(), "the answer grows");

    native.update(|window, _| window.refresh());
    display_frames(2, &native);
    let refreshed = drawn_for("app");
    assert!(
        (refreshed.iter()).any(|whole| matches!(whole, Some(gpui_kit::Whole::Refreshed(_)))),
        "{refreshed:?}"
    );
}

#[gpui_kit::test]
fn a_window_told_of_its_bounds_is_drawn_whole_only_at_another_size(
    cx: &mut gpui_kit::TestAppContext,
) {
    let (_tree, mut native) = seated(page_with_a_button("why"), cx);
    native.update(|_, cx| listen(cx));
    let as_large = native.update(|window, _| window.viewport_size());

    native.simulate_resize(as_large);
    display_frames(2, &native);
    let drawn = drawn_for("window");
    assert!(drawn.is_empty(), "{drawn:?}");

    native.simulate_resize(size(as_large.width + px(40.), as_large.height));
    display_frames(2, &native);
    let drawn = drawn_for("window");
    assert!(drawn.iter().any(Option::is_some), "{drawn:?}");
}
