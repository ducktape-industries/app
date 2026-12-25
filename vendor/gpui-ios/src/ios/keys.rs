//! What a hardware keyboard's keys are called: the names gpui gives them on a Mac.

/// The name of a key, by its HID usage, that stands for itself and no letter or sign.
pub(crate) fn named(usage: isize) -> Option<&'static str> {
    const FUNCTIONS: [&str; 12] = [
        "f1", "f2", "f3", "f4", "f5", "f6", "f7", "f8", "f9", "f10", "f11", "f12",
    ];
    Some(match usage {
        0x28 | 0x58 => "enter",
        0x29 => "escape",
        0x2A => "backspace",
        0x2B => "tab",
        0x2C => "space",
        0x3A..=0x45 => FUNCTIONS[(usage - 0x3A) as usize],
        0x49 => "insert",
        0x4A => "home",
        0x4B => "pageup",
        0x4C => "delete",
        0x4D => "end",
        0x4E => "pagedown",
        0x4F => "right",
        0x50 => "left",
        0x51 => "down",
        0x52 => "up",
        _ => return None,
    })
}

/// The name of a key that types, and whether Shift is held beside it: a letter keeps its Shift, a sign
/// is named by what Shift makes of it. `plain` is what the key types alone, `typed` what it types now.
/// None for a key that types nothing, as Shift by itself.
pub(crate) fn typing(plain: &str, typed: &str, shift: bool) -> Option<(String, bool)> {
    let plain = plain.to_lowercase();
    let letter = plain.chars().all(|sign| sign.is_ascii_lowercase());
    if plain.is_empty() {
        return None;
    }
    Some(match shift && !letter && !typed.is_empty() {
        true => (typed.to_owned(), false),
        false => (plain, shift),
    })
}

/// A field that has the keyboard gives the window these two first: they type nothing and lead out of it.
pub(crate) fn leaves_a_field(name: &str) -> bool {
    matches!(name, "tab" | "escape")
}
