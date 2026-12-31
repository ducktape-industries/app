//! Fast taps on a phone: on what a press opens each is a press, on words to read two select one.
use super::axis_lock::finger;
use super::long_press::{heard, hearing, hold, mentioned, on_phone};
use super::*;
use gpui_kit::Role;

fn tap(native: &mut gpui_kit::VisualTestContext, at: gpui_kit::Point<gpui_kit::Pixels>) {
    finger(native, gpui_kit::TouchPhase::Started, at);
    finger(native, gpui_kit::TouchPhase::Ended, at);
}

fn selected(native: &mut gpui_kit::VisualTestContext) -> String {
    native.update(|window, cx| gpui_kit::base::TextSelection::selected_text(window, cx).to_string())
}

fn row(role: Role, click: Option<u32>, aux: Option<u32>) -> wire::Node {
    let words = super::selection::paragraph("title", "alpha");
    let row = container_with_style("row", div().size_full().style().clone(), [words]);
    let mut row = hearing(row, click, aux);
    if let wire::Node::Container(view_wire::ContainerNode { interactivity, .. }) = &mut row {
        interactivity.get_or_insert_default().role = Some(role);
    }
    row
}

const ON_THE_WORDS: gpui_kit::Point<gpui_kit::Pixels> = point(px(5.), px(10.));

#[gpui_kit::test]
fn fast_taps_on_a_row_whose_view_answers_none_are_its_presses_and_select_no_word(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(gpui_kit::init);
    for role in [Role::TreeItem, Role::ListBoxOption, Role::Link] {
        let (mut native, tree) = on_phone(row(role, Some(71), Some(72)), 0, cx);
        let (events, _subscription) = emitted(&tree, &mut native);
        native.update(crate::render::draw_frame);
        for taps in 1..=3 {
            tap(&mut native, ON_THE_WORDS);
            assert_eq!(heard(&events), vec!["click 71"; taps], "{role:?}");
            assert_eq!(selected(&mut native), "", "{role:?} after {taps} taps");
        }
    }
}

#[gpui_kit::test]
fn fast_taps_on_a_link_in_a_text_select_no_word(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let (mut native, _) = on_phone(mentioned(71), 71, cx);
    native.update(crate::render::draw_frame);
    tap(&mut native, ON_THE_WORDS);
    tap(&mut native, ON_THE_WORDS);
    assert_eq!(selected(&mut native), "");
}

/// A chat message hears clicks for its Enter alone and answers a held finger with its menu.
#[gpui_kit::test]
fn a_double_tap_on_a_messages_words_selects_one(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let message = row(Role::Article, Some(71), Some(72));
    let (mut native, _) = on_phone(message, 0, cx);
    native.update(crate::render::draw_frame);
    tap(&mut native, ON_THE_WORDS);
    tap(&mut native, ON_THE_WORDS);
    assert_eq!(selected(&mut native), "alpha");
}

#[gpui_kit::test]
fn a_finger_held_on_the_words_of_a_row_without_a_menu_selects_one(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(gpui_kit::init);
    let (mut native, _) = on_phone(row(Role::TreeItem, Some(71), None), 0, cx);
    native.update(crate::render::draw_frame);
    hold(&mut native, ON_THE_WORDS);
    assert_eq!(selected(&mut native), "alpha");
}
