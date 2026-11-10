use objc2::rc::Retained;
use objc2_app_kit::{NSEvent, NSEventModifierFlags, NSEventType};
use objc2_foundation::{NSPoint, NSString};

use super::{Dispatched, native_key};

fn event(kind: NSEventType, code: u16, characters: &str, unmodified: &str) -> Retained<NSEvent> {
    NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
        kind,
        NSPoint::new(0., 0.),
        NSEventModifierFlags::empty(),
        0.,
        0,
        None,
        &NSString::from_str(characters),
        &NSString::from_str(unmodified),
        false,
        code,
    )
    .expect("a key event")
}

#[test]
fn a_key_reads_as_appkit_dispatches_it() {
    let minus = event(NSEventType::KeyDown, 0x1B, "-", "-");
    let key = native_key(&minus, Dispatched::Down).expect("a key down");
    assert_eq!(
        (key.code, key.character, key.unmodified),
        (0x1B, 0x2D, 0x2D)
    );
    assert!(native_key(&minus, Dispatched::Up).is_none());
    assert!(native_key(&minus, Dispatched::Flags).is_none());
}

#[test]
fn a_shifted_key_keeps_both_characters() {
    let f = event(NSEventType::KeyUp, 0x03, "F", "f");
    let key = native_key(&f, Dispatched::Up).expect("a key up");
    assert_eq!(
        (key.code, key.character, key.unmodified),
        (0x03, 0x46, 0x66)
    );
}

#[test]
fn a_modifier_reads_with_its_side_and_no_character() {
    let right_shift = event(NSEventType::FlagsChanged, 0x3C, "\0", "\0");
    let key = native_key(&right_shift, Dispatched::Flags).expect("a modifier");
    assert_eq!((key.code, key.character, key.unmodified), (0x3C, 0, 0));
    assert!(native_key(&right_shift, Dispatched::Down).is_none());
}
