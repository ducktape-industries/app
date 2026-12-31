//! A long press in a text field on a touch-first device: where the engine owns touch editing the
//! host shuts the kit's drawn menu and draws a growing field's handles; where the OS owns it, the
//! host only focuses and picks reach the focus.
use super::*;
use crate::contract::testing::{
    edit_picked_for_test, keyboards_asked_for_test, os_edits_touched_text_for_test,
    touch_first_for_test,
};
use crate::contract::{EditAction, Keyboard, SoftKeyboard};
use crate::render::inputs::Engine;

const VALUE: &str = "quick select value";

fn on_the_word() -> gpui_kit::Point<gpui_kit::Pixels> {
    point(px(60.), px(12.))
}

fn line() -> wire::Node {
    let mut field = input("Name", false, false);
    if let wire::Node::Field { value, cursor, .. } = &mut field {
        *value = VALUE.into();
        *cursor = wire::TextRange::caret(VALUE.len());
    }
    field
}

fn composer() -> wire::Node {
    area(
        "composer",
        Some("Message"),
        VALUE,
        sized_style(Some(fixed(300.)), Some(fixed(40.))),
    )
}

fn claiming_paste(mut field: wire::Node) -> wire::Node {
    if let wire::Node::Field { claims, .. } = &mut field {
        *claims = Box::new([view_wire::KeyClaim {
            key: view_wire::keyboard::Key::Character("v".into()),
            modifiers: Default::default(),
            command: true,
        }]);
    }
    field
}

fn only_read(mut field: wire::Node) -> wire::Node {
    if let wire::Node::Field { options, .. } = &mut field {
        options.read_only = true;
    }
    field
}

fn rooted(field: wire::Node) -> wire::Node {
    container_with_style("root", div().size_full().style().clone(), [field])
}

fn mounted_under(
    touch: bool,
    field: wire::Node,
    cx: &mut gpui_kit::TestAppContext,
) -> (Entity<ViewTree>, gpui_kit::VisualTestContext) {
    touch_first_for_test(touch);
    cx.update(gpui_kit::init);
    let window = cx.open_window(size(px(320.), px(80.)), |_, _| ViewTree::new(rooted(field)));
    let tree = window.root(cx).unwrap();
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    drawn(&mut native);
    (tree, native)
}

fn drawn(native: &mut gpui_kit::VisualTestContext) {
    native.run_until_parked();
    native.update(crate::render::draw_frame);
    native.run_until_parked();
}

fn finger(
    native: &mut gpui_kit::VisualTestContext,
    phase: gpui_kit::TouchPhase,
    at: gpui_kit::Point<gpui_kit::Pixels>,
) {
    let touch = gpui_kit::TouchEvent {
        id: gpui_kit::TouchId(1),
        phase,
        position: at,
        predicted_position: None,
        force: None,
        ..Default::default()
    };
    native.update(|window, cx| {
        let _ = window.dispatch_event(touch.to_platform_input(), cx);
    });
    drawn(native);
}

fn long_press(native: &mut gpui_kit::VisualTestContext, at: gpui_kit::Point<gpui_kit::Pixels>) {
    finger(native, gpui_kit::TouchPhase::Started, at);
    let held = gpui_kit::GestureTuning::default().long_press_duration;
    native
        .executor()
        .advance_clock(held + std::time::Duration::from_millis(1));
    drawn(native);
    finger(native, gpui_kit::TouchPhase::Ended, at);
}

fn pick(native: &mut gpui_kit::VisualTestContext, action: EditAction) {
    native.cx.update(|cx| edit_picked_for_test(action, cx));
    drawn(native);
}

fn engine(tree: &Entity<ViewTree>, native: &mut gpui_kit::VisualTestContext) -> Engine {
    native.update(|_, cx| {
        tree.read(cx)
            .fields
            .values()
            .next()
            .expect("a field")
            .engine
            .clone()
    })
}

fn live(
    tree: &Entity<ViewTree>,
    native: &mut gpui_kit::VisualTestContext,
) -> Option<gpui_base::TouchSelectionSnapshot> {
    let engine = engine(tree, native);
    native.update(|_, cx| match &engine {
        Engine::Line(state) => state.read(cx).touch_selection(),
        Engine::Area(state) => state.read(cx).touch_selection(),
    })
}

fn shown(tree: &Entity<ViewTree>, native: &mut gpui_kit::VisualTestContext) -> (String, String) {
    native.update(|_, cx| {
        let tree = tree.read(cx);
        let field = tree.fields.values().next().expect("a field");
        let value = field.value(cx);
        (value[field.selection(cx)].to_owned(), value)
    })
}

#[gpui_kit::test]
fn a_selection_a_view_opens_on_gets_handles_only_where_the_engine_owns_touch(
    cx: &mut gpui_kit::TestAppContext,
) {
    for (touch, os, handles) in [
        (true, false, true),
        (true, true, false),
        (false, false, false),
    ] {
        os_edits_touched_text_for_test(os);
        for (id, mut field) in [
            ("i", only_read(line())),
            ("composer", only_read(composer())),
        ] {
            if let wire::Node::Field { cursor, .. } = &mut field {
                *cursor = wire::TextRange::from(0..VALUE.len());
            }
            let (tree, mut native) = mounted_under(touch, field, cx);
            native.update(|window, _| window.activate_window());
            super::consumed_keys::focus(&tree, &["root", id], &mut native);
            drawn(&mut native);
            assert_eq!(shown(&tree, &mut native).0, VALUE);
            let held = live(&tree, &mut native);
            assert_eq!(held.is_some(), handles, "{id}: touch={touch}, os={os}");
            assert!(!held.is_some_and(|held| held.is_menu_open()));
        }
    }
}

#[gpui_kit::test]
fn under_touch_a_long_press_in_a_field_takes_the_word_and_shows_no_menu(
    cx: &mut gpui_kit::TestAppContext,
) {
    for (kind, field) in [("line", line()), ("area", composer())] {
        let (tree, mut native) = mounted_under(true, field, cx);
        long_press(&mut native, on_the_word());
        assert_eq!(
            shown(&tree, &mut native).0,
            "select",
            "{kind}: the long press took the word"
        );
        let held = live(&tree, &mut native).expect("a live touch selection");
        assert!(!held.is_menu_open(), "{kind}: the kit's menu was left open");
        native.simulate_click(point(px(30.), px(12.)), gpui_kit::Modifiers::none());
        drawn(&mut native);
        assert_eq!(
            live(&tree, &mut native),
            None,
            "{kind}: the tap left the word"
        );
    }
    touch_first_for_test(false);
}

#[gpui_kit::test]
fn the_composers_end_handle_drags_the_end_of_the_selection(cx: &mut gpui_kit::TestAppContext) {
    let (tree, mut native) = mounted_under(true, composer(), cx);
    long_press(&mut native, on_the_word());
    let end = live(&tree, &mut native).expect("a touch selection").end();
    let grab = point(end.left(), end.bottom() + px(4.));
    native.simulate_mouse_move(
        grab,
        None::<gpui_kit::MouseButton>,
        gpui_kit::Modifiers::none(),
    );
    native.simulate_mouse_down(
        grab,
        gpui_kit::MouseButton::Left,
        gpui_kit::Modifiers::none(),
    );
    drawn(&mut native);
    let far = point(px(290.), grab.y);
    native.simulate_mouse_move(
        far,
        gpui_kit::MouseButton::Left,
        gpui_kit::Modifiers::none(),
    );
    drawn(&mut native);
    native.simulate_mouse_up(
        far,
        gpui_kit::MouseButton::Left,
        gpui_kit::Modifiers::none(),
    );
    drawn(&mut native);
    assert_eq!(shown(&tree, &mut native).0, "select value");
    let dragged = live(&tree, &mut native).expect("still a touch selection");
    assert!(dragged.dragging().is_none());
    touch_first_for_test(false);
}

#[gpui_kit::test]
fn off_touch_the_kit_keeps_its_menu(cx: &mut gpui_kit::TestAppContext) {
    let (tree, mut native) = mounted_under(false, line(), cx);
    long_press(&mut native, on_the_word());
    assert_eq!(shown(&tree, &mut native).0, "select");
    let held = live(&tree, &mut native).expect("a live touch selection");
    assert!(held.is_menu_open(), "the kit's own menu is the desktop's");
}

#[gpui_kit::test]
fn where_the_os_owns_touch_editing_the_host_only_focuses_and_picks_reach_the_focus(
    cx: &mut gpui_kit::TestAppContext,
) {
    for (kind, field) in [("line", line()), ("area", composer())] {
        os_edits_touched_text_for_test(true);
        let (tree, mut native) = mounted_under(true, field, cx);
        native.update(|window, _| window.activate_window());
        long_press(&mut native, on_the_word());
        let focused = native.update(|window, cx| {
            let tree = tree.read(cx);
            let field = tree.fields.values().next().expect("a field");
            field.is_focused(window)
        });
        assert!(focused, "{kind}: the long press focused the field");
        assert_eq!(
            shown(&tree, &mut native).0,
            "",
            "{kind}: the long press took a word the OS owns"
        );
        assert_eq!(
            live(&tree, &mut native),
            None,
            "{kind}: the kit kept a touch selection"
        );
        native
            .cx
            .write_to_clipboard(gpui_kit::ClipboardItem::new_string(" again".to_owned()));
        pick(&mut native, EditAction::Paste);
        assert!(
            shown(&tree, &mut native).1.contains(" again"),
            "{kind}: the OS's paste missed the focused field"
        );
    }
    os_edits_touched_text_for_test(false);
    touch_first_for_test(false);
}

#[gpui_kit::test]
fn a_disabled_area_offers_no_document_to_the_os(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::EntityInputHandler as _;

    let mut field = composer();
    if let wire::Node::Field { options, .. } = &mut field {
        options.disabled = true;
    }
    let (tree, mut native) = mounted_under(true, field, cx);
    let Engine::Area(state) = engine(&tree, &mut native) else {
        panic!("a multi-line field");
    };
    native.update(|window, cx| {
        state.update(cx, |state, cx| {
            assert_eq!(state.text_length_utf16(window, cx), None);
            assert_eq!(state.text_input_editable_range(window, cx), None);
        });
    });
    touch_first_for_test(false);
}

#[gpui_kit::test]
fn a_part_chosen_by_the_os_in_a_field_that_is_only_read_reaches_its_view(
    cx: &mut gpui_kit::TestAppContext,
) {
    os_edits_touched_text_for_test(true);
    let (tree, mut native) = mounted_under(true, only_read(composer()), cx);
    native.update(|window, _| window.activate_window());
    long_press(&mut native, on_the_word());
    let (events, _heard) = emitted(&tree, &mut native);
    let asked = native.with_input_handler(|field| {
        field.set_selected_text_range(6..12);
        field.replace_text_in_range(None, "typed");
        (field.text_length_utf16(), field.text_input_editable_range())
    });
    assert_eq!(asked, Some((Some(VALUE.len()), None)));
    drawn(&mut native);
    assert_eq!(
        shown(&tree, &mut native),
        ("select".to_owned(), VALUE.to_owned())
    );
    let events = events.borrow();
    let told = events.iter().rev().find_map(|event| match event {
        wire::Event::Text { change, .. } => Some((change.cursor, change.text.as_str())),
        _ => None,
    });
    assert_eq!(told, Some((wire::TextRange::from(6..12), VALUE)));
    os_edits_touched_text_for_test(false);
    touch_first_for_test(false);
}

#[gpui_kit::test]
fn a_paste_the_view_claims_is_its_key_and_offers_a_picture(cx: &mut gpui_kit::TestAppContext) {
    os_edits_touched_text_for_test(true);
    let (tree, mut native) = mounted_under(true, claiming_paste(composer()), cx);
    native.update(|window, _| window.activate_window());
    let (events, _heard) = emitted(&tree, &mut native);
    let offers_a_picture = || match keyboards_asked_for_test().last() {
        Some(SoftKeyboard::Show(Keyboard { takes_pictures, .. })) => Some(*takes_pictures),
        _ => None,
    };
    offers_a_picture();
    long_press(&mut native, on_the_word());
    assert_eq!(offers_a_picture(), Some(true));
    let pasted = || {
        let of_paste = |event: &wire::Event| match event {
            wire::Event::KeyDown { event, .. } => {
                event.state.key == view_wire::keyboard::Key::Character("v".into())
            }
            _ => false,
        };
        let mut events = events.borrow_mut();
        std::mem::take(&mut *events)
            .iter()
            .filter(|event| of_paste(event))
            .count()
    };
    pasted();
    tree.read_with(&native, |tree, _| tree.take_activation());
    native
        .cx
        .write_to_clipboard(gpui_kit::ClipboardItem::new_string(" again".to_owned()));
    pick(&mut native, EditAction::Paste);
    assert_eq!(pasted(), 1, "the view did not hear the paste it claims");
    native
        .cx
        .write_to_clipboard(gpui_kit::ClipboardItem::new_string("later".into()));
    let took = tree
        .read_with(&native, |tree, _| tree.take_gives().paste)
        .expect("the field claimed the paste");
    let item = futures::FutureExt::now_or_never(took)
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(item.text().as_deref(), Some(" again"));
    native
        .cx
        .write_to_clipboard(gpui_kit::ClipboardItem::new_string(" again".into()));
    assert_eq!(shown(&tree, &mut native).1, VALUE, "the field pasted too");
    let pressed = tree.read_with(&native, |tree, _| tree.take_activation());
    assert!(
        pressed.is_some(),
        "a paste picked is no press of the person's"
    );
    native.update(|_, cx| {
        tree.update(cx, |tree, cx| tree.replace(rooted(composer()), &[], cx));
    });
    drawn(&mut native);
    assert_eq!(
        offers_a_picture(),
        Some(false),
        "the claim went and the offer stayed"
    );
    pick(&mut native, EditAction::Paste);
    assert_eq!(pasted(), 0);
    assert!(tree.read_with(&native, |tree, _| tree.take_gives().paste.is_none()));
    assert!(shown(&tree, &mut native).1.contains(" again"));
    os_edits_touched_text_for_test(false);
    touch_first_for_test(false);
}
