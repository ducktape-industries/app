//! The card where a device did not find its person: by what else it can, or where else they can go on.
use super::words::{Card, Way, passcode};
use crate::backend::guard::{Guard, Unsigned, asked_there, named_alone};
use crate::contract::{CheckWay, Unchecked};
use crate::locale::{InEach, Tongue, Words};

/// Where one of the card's ways goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::runtime) enum Goes {
    /// Asked again here, for this first.
    By(CheckWay),
    /// To the person's other devices.
    Elsewhere,
}

/// `guard` is what was to find them and `asked` what it asked for last. None where nothing is left but to say what went
/// wrong.
pub(in crate::runtime) fn another_way(
    guard: &Guard,
    asked: CheckWay,
    why: &Unchecked,
    can_go_elsewhere: bool,
) -> Option<(InEach<Card>, Vec<Goes>)> {
    let by_passcode = guard.way == CheckWay::Passcode || guard.others.contains(&CheckWay::Passcode);
    let by_body = [CheckWay::Face, CheckWay::Finger].contains(&guard.way);
    // a key that is gone opens by nothing, and a face is not looked at again before the passcode
    let (has_key, looks) = (
        *why != Unchecked::Gone,
        *why != Unchecked::LockedOut || !by_passcode,
    );
    let devices = asked_there(&guard.elsewhere);
    let elsewhere = can_go_elsewhere && !devices.is_empty();
    let goes: Vec<Goes> = [
        (has_key && by_passcode).then_some(Goes::By(CheckWay::Passcode)),
        (has_key && by_body && looks).then_some(Goes::By(guard.way)),
        elsewhere.then_some(Goes::Elsewhere),
    ]
    .into_iter()
    .flatten()
    .collect();
    if goes.is_empty() {
        return None;
    }
    let only_again = goes == [Goes::By(guard.way)];
    let card = InEach::made(|t| {
        let ways = goes.iter().map(|goes| way(t, *goes, guard, &devices));
        let went = went(t, asked, why);
        let (head, body) = match only_again {
            true => (went, say!(t, no_other_device_can_approve_now)),
            false => {
                let body = Words::joined([went, say!(t, nothing_is_approved_yet)], " ");
                (say!(t, check_another_way), body)
            }
        };
        Card {
            head,
            body,
            ways: ways.collect(),
            refuse: Some(say!(t, close)),
            ..Card::default()
        }
    });
    Some((card, goes))
}

fn way(t: Tongue, goes: Goes, guard: &Guard, devices: &[&String]) -> Way {
    let (icon, name, about) = match goes {
        Goes::By(CheckWay::Face) => ("icons/scan-face.svg", say!(t, try_face_id_again), None),
        Goes::By(CheckWay::Finger) => (
            "icons/fingerprint-pattern.svg",
            say!(t, try_touch_id_again),
            None,
        ),
        Goes::By(CheckWay::Passcode | CheckWay::Passkey) => {
            let passcode = passcode(t, &guard.device);
            (
                "icons/lock-keyhole.svg",
                say!(t, enter_the_passcode, passcode),
                None,
            )
        }
        Goes::Elsewhere => {
            let (name, about) = match named_alone(devices) {
                Some(device) => (
                    say!(t, approve_on_device, device),
                    say!(t, this_request_goes_there),
                ),
                None => {
                    let names = devices.iter().map(|device| Words::as_is((*device).clone()));
                    (
                        say!(t, approve_on_another_device),
                        Words::joined(names, ", "),
                    )
                }
            };
            ("icons/laptop.svg", name, Some(about))
        }
    };
    Way { icon, name, about }
}

/// What came of asking them, in one sentence.
fn went(t: Tongue, asked: CheckWay, why: &Unchecked) -> Words {
    match (why, asked) {
        (Unchecked::Refused, CheckWay::Face) => say!(t, your_face_was_not_recognized),
        (Unchecked::Refused, CheckWay::Finger) => say!(t, your_fingerprint_was_not_recognized),
        (Unchecked::Refused | Unchecked::LetBe | Unchecked::CutShort, _) => {
            say!(t, you_were_not_checked)
        }
        _ => Unsigned::Unfound(why.clone()).said().said(t),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn guard(way: CheckWay, others: &[CheckWay], elsewhere: &[&str]) -> Guard {
        let mut guard = Guard::for_test(way, &[1]);
        guard.others = others.to_vec();
        guard.elsewhere = elsewhere.iter().map(|name| (*name).to_owned()).collect();
        guard
    }

    fn said(card: &InEach<Card>) -> (String, String, Vec<String>) {
        let card = card.said(Tongue::ENGLISH);
        let ways = card.ways.iter().map(|way| way.name.to_string());
        (card.head.to_string(), card.body.to_string(), ways.collect())
    }

    #[test]
    fn a_face_that_is_not_known_leaves_the_passcode_the_face_and_the_other_device() {
        let guard = guard(CheckWay::Face, &[CheckWay::Passcode], &["MacBook Pro"]);
        let ways = another_way(&guard, CheckWay::Face, &Unchecked::Refused, true);
        let (card, goes) = ways.unwrap();
        assert_eq!(
            goes,
            [
                Goes::By(CheckWay::Passcode),
                Goes::By(CheckWay::Face),
                Goes::Elsewhere
            ]
        );
        let (head, body, ways) = said(&card);
        assert_eq!(head, "Check another way");
        assert_eq!(
            body,
            "Your face wasn’t recognized. Nothing is approved yet."
        );
        assert_eq!(
            ways,
            [
                "Enter the iPhone passcode",
                "Try Face ID again",
                "Approve on MacBook Pro"
            ]
        );
    }

    #[test]
    fn recovery_words_are_no_device_to_approve_on() {
        let guard = guard(CheckWay::Face, &[], &[identity::RECOVERY_KEY_LABEL]);
        let ways = another_way(&guard, CheckWay::Face, &Unchecked::Refused, true);
        let (card, goes) = ways.unwrap();
        assert_eq!(goes, [Goes::By(CheckWay::Face)]);
        let (head, body, _) = said(&card);
        assert_eq!(head, "Your face wasn’t recognized.");
        assert_eq!(body, "No other device can approve it right now.");
    }

    #[test]
    fn whoever_chose_the_passcode_is_offered_no_face() {
        let guard = guard(CheckWay::Passcode, &[], &[]);
        let asked = CheckWay::Passcode;
        let (_, goes) = another_way(&guard, asked, &Unchecked::LetBe, false).unwrap();
        assert_eq!(goes, [Goes::By(CheckWay::Passcode)]);
    }

    #[test]
    fn a_key_the_chip_has_no_more_is_asked_nothing_here() {
        let guard = guard(CheckWay::Face, &[], &["Mac", "iPad"]);
        let gone = &Unchecked::Gone;
        let (_, goes) = another_way(&guard, CheckWay::Face, gone, true).unwrap();
        assert_eq!(goes, [Goes::Elsewhere]);
        assert!(another_way(&guard, CheckWay::Face, gone, false).is_none());
    }
}
