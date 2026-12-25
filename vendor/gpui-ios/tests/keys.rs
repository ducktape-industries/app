//! A hardware keyboard's keys, by the names an app binds.
#[path = "../src/ios/keys.rs"]
mod keys;

use keys::{leaves_a_field, named, typing};

#[test]
fn a_key_is_called_as_on_a_mac() {
    let known = [
        (0x28, "enter"),
        (0x58, "enter"),
        (0x29, "escape"),
        (0x2B, "tab"),
        (0x2C, "space"),
        (0x3A, "f1"),
        (0x45, "f12"),
        (0x4F, "right"),
        (0x52, "up"),
    ];
    for (usage, name) in known {
        assert_eq!(named(usage), Some(name));
    }
    assert_eq!(named(0x04), None, "A types a letter");
}

#[test]
fn a_letter_keeps_its_shift_and_a_sign_is_what_shift_makes_of_it() {
    let called = |plain, typed, shift| typing(plain, typed, shift);
    assert_eq!(called("a", "a", false), Some(("a".into(), false)));
    assert_eq!(called("a", "A", true), Some(("a".into(), true)));
    assert_eq!(called("/", "?", true), Some(("?".into(), false)));
    assert_eq!(called("ㅂ", "ㅂ", false), Some(("ㅂ".into(), false)));
    assert_eq!(called("", "", true), None, "Shift by itself");
}

#[test]
fn a_field_keeps_every_key_but_the_two_that_lead_out() {
    for name in ["tab", "escape"] {
        assert!(leaves_a_field(name));
    }
    for name in ["enter", "backspace", "left", "space", "a"] {
        assert!(!leaves_a_field(name));
    }
}
