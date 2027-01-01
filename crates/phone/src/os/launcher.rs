//! What the iOS launcher says itself (`phone/ios/App.swift`, `Artifact.swift`, `Lock.swift`: its pickers, its pages and
//! its lock): each sentence by the name the Swift asks for it by (`Spoken.says`), all of them handed to it whenever the
//! app's language is told.

use std::collections::BTreeMap;

use ducktape_host::locale::{Phrase, Tongue, Words};

macro_rules! asked {
    ($($name:ident),+ $(,)?) => { &[$((stringify!($name), phrase!($name))),+] };
}

const ASKED: &[(&str, Phrase)] = asked![
    back,
    cancel,
    ducktape_is_locked,
    files,
    ios_stopped_this_page,
    no_window_to_pick_files_in,
    no_window_to_show_the_file_in,
    no_window_to_show_the_files_in,
    nobody_was_recognized,
    open_with_the_passcode,
    photo_library,
    reply,
    selected_preview_file_is_absent,
    send,
    this_pages_fence_did_not_compile,
    try_face_id_again,
    try_touch_id_again,
    unlock,
    unlock_ducktape,
];

/// Every sentence it asks for, in one language, as a JSON object.
pub(super) fn words(t: Tongue) -> String {
    let said = ASKED.iter().map(|(name, said)| (*name, said.said(t)));
    serde_json::to_string(&said.collect::<BTreeMap<&str, Words>>()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};

    use ducktape_host::locale::Tongue;

    #[test]
    fn the_launcher_asks_for_each_of_its_sentences_by_a_name_it_was_handed() {
        let swift = [
            include_str!("../../../../phone/ios/App.swift"),
            include_str!("../../../../phone/ios/Artifact.swift"),
            include_str!("../../../../phone/ios/Lock.swift"),
        ];
        let asks = |swift: &'static str| swift.split("Spoken.says(\"").skip(1);
        let asked: BTreeSet<&str> = swift
            .into_iter()
            .flat_map(asks)
            .filter_map(|rest| rest.split('"').next())
            .collect();
        let handed = super::words(Tongue::ENGLISH);
        let handed: BTreeMap<&str, String> = serde_json::from_str(&handed).unwrap();
        assert_eq!(asked, handed.into_keys().collect());
    }
}
