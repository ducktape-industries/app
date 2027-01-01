//! What the page calls the ways to check and the devices, in one place for its sentences and its rows.
use super::stands::{Pick, Stage, Stands, is_a_passkey};
use crate::contract::CheckWay;
use crate::locale::{Tongue, Words};

pub(super) use crate::runtime::consent::passcode;

/// What its maker calls a device of this kind; where it says nothing, as in a browser, a device.
pub(super) fn kind(t: Tongue, device: &str) -> Words {
    match device {
        "" => say!(t, device_in_text),
        device => Words::as_is(device.to_owned()),
    }
}

/// What `device` asks for, as a sentence names it.
pub(super) fn check(t: Tongue, way: CheckWay, device: &str) -> Words {
    match (way.name(), way) {
        (Some(name), _) => Words::as_is(name),
        (None, CheckWay::Passkey) => say!(t, passkey_in_text),
        (None, _) => say!(t, the_passcode, passcode = passcode(t, device)),
    }
}

pub(super) fn way(t: Tongue, pick: Pick, device: &str) -> Words {
    match pick {
        Pick::By(CheckWay::Passkey) => say!(t, passkey),
        Pick::By(CheckWay::Passcode) => passcode(t, device),
        Pick::By(way) => check(t, way, device),
        Pick::Nothing => say!(t, no_check),
    }
}

/// What a pick means for whoever makes it, none where its name says all of it.
pub(super) fn about_way(t: Tongue, pick: Pick, stands: &Stands) -> Option<Words> {
    let device = kind(t, &stands.here.device);
    let has_a_passcode = stands.here.ways.contains(&CheckWay::Passcode);
    let falls_back = has_a_passcode && (stands.is_to_choose() || stands.passcode_approves());
    let passcode = passcode(t, device.as_str());
    Some(match pick {
        Pick::By(CheckWay::Face) if falls_back => say!(t, your_face_failing_asks_for, passcode),
        Pick::By(CheckWay::Finger) if falls_back => say!(t, your_finger_failing_asks_for, passcode),
        Pick::By(CheckWay::Passcode) => {
            let never = stands.by_the_body().map(|body| never_used(t, body));
            let approves = say!(t, whoever_knows_it_can_approve);
            Words::joined(never.into_iter().chain([approves]), " ")
        }
        Pick::By(_) => return None,
        Pick::Nothing => {
            // where other devices approve and this one doesn't, whoever holds it approves nothing either
            let approves = !matches!(stands.stage(), Some(Stage::Beside | Stage::Elsewhere));
            match stands.here.chosen.at_open {
                Some(_) if approves => say!(t, whoever_holds_it_opens_and_approves, device),
                Some(_) => say!(t, whoever_holds_it_opens, device),
                None if approves => say!(t, whoever_sits_at_it_approves, device),
                None => return None,
            }
        }
    })
}

/// That the face or the finger this device could check by stays out of it.
pub(super) fn never_used(t: Tongue, body: CheckWay) -> Words {
    match body {
        CheckWay::Finger => say!(t, your_fingerprint_is_never_used),
        _ => say!(t, your_face_is_never_used),
    }
}

/// What the account calls `key`, its place among the keys that approve where it says nothing. The app's own name of a
/// passkey is a word of the reader's language.
pub(super) fn device(t: Tongue, index: usize, key: &identity::Key) -> Words {
    let label = key.label.as_deref().map(str::trim);
    match label.filter(|label| !label.is_empty()) {
        Some(identity::PASSKEY_LABEL) if is_a_passkey(key) => say!(t, passkey),
        Some(label) => Words::as_is(label.to_owned()),
        None => say!(t, device_index, index = index + 1),
    }
}
