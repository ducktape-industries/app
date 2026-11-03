use super::*;
use gpui_kit::{TouchEvent, TouchId, TouchPhase};

fn touch(native: &mut gpui_kit::VisualTestContext, phase: TouchPhase, y: f32) {
    native.simulate_event(TouchEvent {
        id: TouchId(1),
        phase,
        position: point(px(195.), px(y)),
        predicted_position: None,
        force: None,
    });
    native.update(crate::render::draw_frame);
}

fn top(native: &mut gpui_kit::VisualTestContext) -> Pixels {
    native.update(|window, _| window.find(crate::render::view_id("rows")).bounds().top())
}

#[gpui_kit::test]
fn a_finger_drag_tracks_the_handle_and_dismisses(cx: &mut gpui_kit::TestAppContext) {
    let (_tree, mut native, events, _subscription) = open(cx, 390., 844.);
    let before = top(&mut native);
    touch(&mut native, TouchPhase::Started, 432.);
    touch(&mut native, TouchPhase::Moved, 600.);
    assert_eq!(top(&mut native), before + px(168.));
    assert_eq!(dismissals(&events), 0);
    touch(&mut native, TouchPhase::Ended, 800.);
    assert_eq!(dismissals(&events), 1);
}

#[gpui_kit::test]
fn a_finger_drag_rests_at_the_existing_detents(cx: &mut gpui_kit::TestAppContext) {
    let (tree, mut native, events, _subscription) = open(cx, 390., 844.);
    touch(&mut native, TouchPhase::Started, 432.);
    touch(&mut native, TouchPhase::Moved, 40.);
    touch(&mut native, TouchPhase::Ended, 40.);
    assert_eq!(rest(&tree, &native), Some(1));
    touch(&mut native, TouchPhase::Started, 10.);
    touch(&mut native, TouchPhase::Moved, 500.);
    touch(&mut native, TouchPhase::Ended, 500.);
    assert_eq!(rest(&tree, &native), Some(0));
    assert_eq!(dismissals(&events), 0);
}

#[gpui_kit::test]
fn a_cancelled_finger_drag_returns_without_dismissal(cx: &mut gpui_kit::TestAppContext) {
    let (tree, mut native, events, _subscription) = open(cx, 390., 844.);
    let before = top(&mut native);
    touch(&mut native, TouchPhase::Started, 432.);
    touch(&mut native, TouchPhase::Moved, 800.);
    assert!(top(&mut native) > before);
    touch(&mut native, TouchPhase::Cancelled, 800.);
    assert_eq!(dismissals(&events), 0);
    assert_eq!(rest(&tree, &native), Some(0));
    assert_eq!(top(&mut native), before);
    touch(&mut native, TouchPhase::Started, 432.);
    touch(&mut native, TouchPhase::Ended, 800.);
    assert_eq!(dismissals(&events), 1);
}

#[gpui_kit::test]
fn a_body_pan_or_handle_tap_does_not_dismiss(cx: &mut gpui_kit::TestAppContext) {
    let (_tree, mut native, events, _subscription) = open(cx, 390., 844.);
    let before = top(&mut native);
    touch(&mut native, TouchPhase::Started, 600.);
    touch(&mut native, TouchPhase::Moved, 800.);
    touch(&mut native, TouchPhase::Ended, 800.);
    assert_eq!(top(&mut native), before);
    touch(&mut native, TouchPhase::Started, 432.);
    touch(&mut native, TouchPhase::Ended, 432.);
    assert_eq!(top(&mut native), before);
    assert_eq!(dismissals(&events), 0);
}
