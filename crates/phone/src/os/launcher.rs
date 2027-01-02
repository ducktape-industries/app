//! What the iOS launcher says itself (`phone/ios/App.swift`, `Artifact.swift`, `Lock.swift`: its pickers, its pages and
//! its lock): each sentence by the name the Swift asks for it by (`Spoken.says`), all of them handed to it whenever the
//! app's language is told.

use std::collections::BTreeMap;

use ducktape_host::locale::{InEach, Phrase, Tongue, Words};
use ducktape_host::runtime::consent;
use ducktape_host::runtime::devices::Device;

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

pub(super) fn page_asks(address: &str, camera: bool, microphone: bool, t: Tongue) -> String {
    let wished = [(Device::Camera, camera), (Device::Microphone, microphone)];
    let wished = wished.into_iter().filter(|(_, wishes)| *wishes);
    let devices = wished.map(|(device, _)| device).collect();
    let card = consent::for_document_in_no_view(
        address,
        &InEach::made(|t| consent::names_of(&devices, t)),
    );
    let card = card.said(t);
    let page = card.facts.iter().map(|fact| fact.value.clone());
    serde_json::json!({
        "head": card.head,
        "body": Words::joined(page.chain([card.body.clone()]), "\n\n"),
        "refuse": card.refuse,
        "allow": card.verb,
    })
    .to_string()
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

    #[test]
    fn a_page_that_asks_for_the_camera_is_named_by_its_address() {
        let address = "duck://pond-1a2b3c4d/@fay/files/shared/%EB%B0%A9%EB%AC%B8.html?v=2#top";
        let asked = |camera, microphone, t| {
            let asked = super::page_asks(address, camera, microphone, t);
            serde_json::from_str::<BTreeMap<String, String>>(&asked).unwrap()
        };
        let both = asked(true, true, Tongue::ENGLISH);
        assert_eq!(
            both["head"],
            "Let this page use your camera and microphone?"
        );
        assert_eq!(
            both["body"],
            "duck://pond-1a2b3c4d/@fay/files/shared/방문.html\n\nYour yes is for this page alone and ends when you leave or close it."
        );
        assert_eq!([&both["refuse"], &both["allow"]], ["Don't allow", "Allow"]);
        let camera = asked(true, false, Tongue::ENGLISH);
        assert_eq!(camera["head"], "Let this page use your camera?");
        let microphone = asked(false, true, Tongue::brought("ko"));
        assert_eq!(
            microphone["head"],
            "이 페이지에서 마이크 사용을 허용할까요?"
        );
    }
}
