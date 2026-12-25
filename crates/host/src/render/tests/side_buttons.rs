//! A mouse's side button is a stroke of the key table (`vendor/gpui`): the view under the pointer hears
//! nothing of a press a binding takes, and all of one no binding has.
use super::*;
use gpui_kit::{KeyBinding, MouseUpEvent, NavigationDirection, PlatformInput, VisualTestContext};
use std::cell::Cell;

gpui_kit::actions!(side_buttons_test, [Bound]);

fn listening() -> wire::Node {
    wire::Node::Container(view_wire::ContainerNode {
        id: Some(named_id("page")),
        style: crate::render::test_style(div().size_full().style().clone()),
        interactivity: Some(Box::new(wire::Interactivity {
            on_mouse_down: Some(1),
            capture_mouse_down: Some(2),
            on_mouse_up: Some(3),
            capture_mouse_up: Some(4),
            on_mouse_move: Some(5),
            ..Default::default()
        })),
        children: Vec::new(),
    })
}

fn down(button: MouseButton) -> PlatformInput {
    let press = MouseDownEvent {
        button,
        position: point(px(20.), px(20.)),
        ..Default::default()
    };
    press.to_platform_input()
}

fn up(button: MouseButton) -> PlatformInput {
    let release = MouseUpEvent {
        button,
        position: point(px(20.), px(20.)),
        ..Default::default()
    };
    release.to_platform_input()
}

fn moved(button: MouseButton) -> PlatformInput {
    let moved = MouseMoveEvent {
        pressed_button: Some(button),
        position: point(px(24.), px(20.)),
        ..Default::default()
    };
    moved.to_platform_input()
}

fn is_of_a_button(event: &wire::Event) -> bool {
    match event {
        wire::Event::MouseDown { .. } | wire::Event::MouseUp { .. } => true,
        wire::Event::MouseMove { event, .. } => event.pressed_button.is_some(),
        _ => false,
    }
}

#[gpui_kit::test]
fn a_side_press_a_binding_takes_reaches_no_listener_and_another_reaches_every_one(
    cx: &mut gpui_kit::TestAppContext,
) {
    let back = MouseButton::Navigate(NavigationDirection::Back);
    let forward = MouseButton::Navigate(NavigationDirection::Forward);
    let taken = Rc::new(Cell::new(0));
    let counted = taken.clone();
    cx.update(|cx| {
        gpui_kit::init(cx);
        cx.bind_keys([KeyBinding::new("mouseback", Bound, None)]);
        cx.on_action(move |_: &Bound, _| counted.set(counted.get() + 1));
    });
    let window = cx.open_window(size(px(200.), px(100.)), |_, _| ViewTree::new(listening()));
    let tree = window.root(cx).unwrap();
    let mut native = VisualTestContext::from_window(window.into(), cx);
    let (events, _subscription) = emitted(&tree, &mut native);
    native.update(crate::render::draw_frame);
    let mut hears = |inputs: &[PlatformInput]| {
        events.borrow_mut().clear();
        native.update(|window, cx| {
            for input in inputs {
                window.dispatch_event(input.clone(), cx);
            }
        });
        native.run_until_parked();
        let heard = events
            .borrow()
            .iter()
            .filter(|it| is_of_a_button(it))
            .count();
        (taken.get(), heard)
    };

    let whole_press = [down(back), moved(back), up(back)];
    assert_eq!(hears(&whole_press), (1, 0), "bound");
    let twice_and_no_release = [down(back), down(back)];
    assert_eq!(hears(&twice_and_no_release), (3, 0), "a Mac's swipe");
    let unbound = [down(forward), moved(forward), up(forward)];
    assert_eq!(hears(&unbound), (3, 5), "no binding has it");
    let with_alt = PlatformInput::MouseDown(MouseDownEvent {
        button: back,
        modifiers: gpui_kit::Modifiers::alt(),
        position: point(px(20.), px(20.)),
        ..Default::default()
    });
    assert_eq!(hears(&[with_alt, up(back)]), (3, 4), "another stroke");
}
