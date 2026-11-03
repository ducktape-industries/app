//! The launcher's global shortcut as the shell takes it: prefs.json keeps only what the person
//! chose (`Prefs::launcher_shortcut`, `""` for none); unchosen, ⌥Space on macOS and none elsewhere.

const UNCHOSEN: Option<&str> = match cfg!(target_os = "macos") {
    true => Some("Alt+Space"),
    false => None,
};

pub(crate) fn held(chosen: Option<&str>) -> Option<&str> {
    match chosen {
        None => UNCHOSEN,
        Some("") => None,
        Some(chord) => Some(chord),
    }
}

pub(crate) fn chosen(chord: Option<&str>) -> Option<String> {
    match chord == UNCHOSEN {
        true => None,
        false => Some(chord.unwrap_or_default().to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::{UNCHOSEN, chosen, held};

    #[test]
    fn the_platforms_key_holds_until_chosen_and_choosing_it_again_stores_nothing() {
        assert_eq!(held(None), UNCHOSEN);
        assert_eq!(held(Some("")), None);
        assert_eq!(held(Some("Ctrl+Alt+K")), Some("Ctrl+Alt+K"));
        assert_eq!(chosen(UNCHOSEN), None);
        assert_eq!(chosen(Some("Ctrl+Alt+K")).as_deref(), Some("Ctrl+Alt+K"));
        for chord in [None, Some("Ctrl+Alt+K")] {
            assert_eq!(held(chosen(chord).as_deref()), chord);
        }
    }
}
