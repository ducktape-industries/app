//! What stands on the page in each case and which keys a press changes, and the question as whoever has not chosen meets
//! it. What a press sends to the network is `backend::guard::changing`'s.
use std::cell::RefCell;
use std::rc::Rc;

use gpui_kit::{AppContext as _, TestAppContext};
use identity::{Key, PASSKEY_LABEL, RECOVERY_KEY_LABEL};

use super::drawn::drawn;
use super::stands::Stage;
use super::*;
use crate::contract::testing::TestPerson;
use crate::contract::{CheckWay, CheckedKey, Unchecked};

const MINE: &[u8] = &[0xfa, 0xce];
const MACBOOK: &[u8] = &[0x6d];
const WORDS: &[u8] = &[0x0d];
const PASSKEY: &[u8] = &[0x9a];

fn key(key: &[u8], label: &str) -> Key {
    Key {
        scheme: abi::Scheme::MlDsa65,
        key: key.to_vec(),
        label: Some(label.into()),
        added_at: 1,
    }
}

fn everyday() -> Key {
    key(&[0x01], "Phone")
}

fn mine() -> Key {
    key(MINE, "iPhone")
}

fn macbook() -> Key {
    key(MACBOOK, "MacBook Pro")
}

fn words() -> Key {
    key(WORDS, RECOVERY_KEY_LABEL)
}

fn passkey() -> Key {
    Key {
        scheme: abi::Scheme::Secp256r1,
        ..key(PASSKEY, PASSKEY_LABEL)
    }
}

/// An iPhone as it comes: it asks for a face as it is opened, and nobody chose that.
fn untouched() -> CheckHere {
    CheckHere {
        ways: vec![CheckWay::Face, CheckWay::Passcode],
        device: "iPhone".into(),
        chosen: CheckChosen {
            way: CheckWay::Face,
            passcode_approves: true,
            at_open: Some(true),
        },
        ..CheckHere::default()
    }
}

/// The same once its person chose `way`.
fn by(way: CheckWay) -> CheckHere {
    let chosen = CheckChosen {
        way,
        ..untouched().chosen
    };
    CheckHere {
        chosen,
        is_chosen: true,
        ..untouched()
    }
}

/// The same with a key of its own, which the passcode opens or not.
fn having(here: CheckHere, by_passcode: bool) -> CheckHere {
    let opens = by_passcode || here.ways.iter().any(|way| *way != CheckWay::Passcode);
    let key = CheckedKey {
        key: MINE.to_vec(),
        by_passcode,
        opens,
    };
    CheckHere {
        keys: vec![key],
        ..here
    }
}

/// A Mac, whose app has no lock of its own.
fn mac() -> CheckHere {
    CheckHere {
        ways: vec![CheckWay::Finger, CheckWay::Passcode],
        device: "Mac".into(),
        chosen: CheckChosen {
            way: CheckWay::Finger,
            passcode_approves: true,
            at_open: None,
        },
        is_chosen: true,
        ..CheckHere::default()
    }
}

fn browser() -> CheckHere {
    CheckHere {
        ways: vec![CheckWay::Passkey],
        chosen: CheckChosen {
            way: CheckWay::Passkey,
            ..CheckChosen::default()
        },
        is_chosen: true,
        ..CheckHere::default()
    }
}

/// `here` on an account of these `keys`, `guards` among them. Words hold [`WORDS`].
fn on(here: CheckHere, keys: &[Key], guards: &[Key]) -> Stands {
    let keys = AccountKeys {
        all: keys.to_vec(),
        guards: Some(guards.to_vec()),
        words: vec![WORDS.to_vec()],
        a_computer_votes: false,
    };
    let mut stands = Stands {
        has_account: true,
        ..Stands::default()
    };
    stands.takes(here, Ok(Some(keys)));
    stands
}

/// What stands on the page, in the order it does: each row, way and button by its id.
fn ids(stands: &Stands) -> Vec<String> {
    let drawn = drawn(stands, Tongue::ENGLISH);
    let pieces = drawn.pieces.iter().flat_map(|piece| match piece {
        Piece::Ways(ways) => ways.ways.iter().map(|way| way.id.to_owned()).collect(),
        Piece::Row(row) => vec![row.id.clone()],
        _ => Vec::new(),
    });
    let foot = drawn.foot.iter().map(|button| button.id.to_owned());
    let ids: Vec<String> = pieces.chain(foot).collect();
    let mut each = ids.clone();
    each.sort();
    each.dedup();
    assert_eq!(each.len(), ids.len(), "two of one id: {ids:?}");
    ids
}

fn says(stands: &Stands, said: &str) -> bool {
    format!("{:?}", drawn(stands, Tongue::ENGLISH)).contains(said)
}

/// What a press on `id` asks for, none where it is off or only says something.
fn press(stands: &Stands, id: &str) -> Option<Press> {
    let drawn = drawn(stands, Tongue::ENGLISH);
    let in_pieces = drawn.pieces.iter().find_map(|piece| match piece {
        Piece::Ways(ways) => ways.ways.iter().find(|way| way.id == id)?.press,
        Piece::Row(row) if row.id == id => match row.does {
            Does::Switches { press, .. } => press,
            Does::Leads(press) => Some(press),
            Does::Nothing | Does::Says(_) => None,
        },
        _ => None,
    });
    let in_the_foot = drawn.foot.iter().find(|button| button.id == id);
    in_pieces.or_else(|| in_the_foot?.press)
}

fn is_on(stands: &Stands) -> Vec<&'static str> {
    let drawn = drawn(stands, Tongue::ENGLISH);
    let ways = drawn.pieces.into_iter().find_map(|piece| match piece {
        Piece::Ways(ways) => Some(ways.ways),
        _ => None,
    });
    let ways = ways.unwrap_or_default().into_iter();
    ways.filter(|way| way.is_on).map(|way| way.id).collect()
}

fn joins(beside: &[&[u8]]) -> Change {
    Change::Joins {
        beside: beside.iter().map(|key| key.to_vec()).collect(),
    }
}

#[test]
fn whoever_has_not_chosen_is_asked_one_thing_with_every_way_there_is() {
    let mut stands = on(untouched(), &[everyday()], &[]);
    assert!(says(&stands, "How should Ducktape check that it’s you?"));
    assert_eq!(ids(&stands), ["face", "passcode", "nothing", "go-on"]);
    assert_eq!(is_on(&stands), ["face"], "what it does by itself");
    stands.picked = Some(Pick::Nothing);
    assert_eq!(is_on(&stands), ["nothing"]);
    let (chosen, keys) = stands.by(CheckWay::Passcode);
    assert_eq!(
        (chosen.way, chosen.at_open),
        (CheckWay::Passcode, Some(true))
    );
    assert_eq!(keys, Change::Nothing, "no way back yet, so no key asks");
    let (chosen, keys) = stands.ending(true);
    assert_eq!((chosen.at_open, keys), (Some(false), Change::Nothing));
}

/// With a way back there already, what the question says, that it checks as they approve, is so at once.
#[test]
fn with_recovery_words_the_first_answer_counts_as_they_approve_too() {
    let keys = [everyday(), words(), passkey()];
    let mut stands = on(untouched(), &keys, &[]);
    let (_, keys) = stands.by(CheckWay::Passcode);
    assert_eq!(keys, joins(&[WORDS, PASSKEY]));
    stands.keys.as_mut().unwrap().a_computer_votes = true;
    let stops = "Your computers can approve changes";
    assert!(says(&stands, stops), "read before the press");
    stands.picked = Some(Pick::Nothing);
    assert!(!says(&stands, stops), "no check ends nothing");
}

/// The app before this one made a key that a face alone opens, which is where its people could not go on.
#[test]
fn the_first_answer_has_the_passcode_open_a_key_that_a_face_alone_opened() {
    let guards = [mine(), words()];
    for way in [CheckWay::Face, CheckWay::Passcode] {
        let stands = on(having(untouched(), false), &guards, &guards);
        let (chosen, keys) = stands.by(way);
        assert!(chosen.passcode_approves);
        assert_eq!(keys, Change::Swaps);
    }
}

#[test]
fn recovery_words_come_before_the_check_counts_as_they_approve() {
    let mut stands = on(by(CheckWay::Face), &[everyday()], &[]);
    stands.goes_on = Some(Then::Leaves);
    assert_eq!(ids(&stands), ["make-words", "later"]);
    assert_eq!(press(&stands, "make-words"), Some(Press::MakesWords));
    assert!(says(
        &stands,
        "Until then it checks only when you open Ducktape."
    ));

    let mut stands = on(by(CheckWay::Face), &[everyday(), words()], &[]);
    stands.goes_on = Some(Then::Leaves);
    assert!(says(&stands, "Check as you approve, too?"));
    assert_eq!(press(&stands, "turn-on"), Some(Press::Approving(true)));
    assert_eq!(stands.joins(), joins(&[WORDS]));
}

#[test]
fn in_the_settings_the_switch_waits_for_the_words_and_says_so() {
    let stands = on(by(CheckWay::Face), &[everyday()], &[]);
    let rows = [
        "face",
        "passcode",
        "nothing",
        "at-open",
        "approving",
        "make-words",
    ];
    assert_eq!(ids(&stands), rows);
    assert_eq!(press(&stands, "approving"), None);
    let named_so = key(&[0x77], RECOVERY_KEY_LABEL);
    let stands = on(by(CheckWay::Face), &[everyday(), named_so], &[]);
    assert_eq!(
        press(&stands, "approving"),
        None,
        "a name alone is no way back"
    );
    let stands = on(by(CheckWay::Face), &[everyday(), words()], &[]);
    assert_eq!(press(&stands, "approving"), Some(Press::Approving(true)));
}

#[test]
fn a_device_beside_others_that_approve_is_let_in_by_one_of_them() {
    let guards = [macbook(), words()];
    let mut stands = on(by(CheckWay::Face), &guards, &guards);
    assert_eq!(stands.stage(), Some(Stage::Beside));
    stands.goes_on = Some(Then::Leaves);
    assert_eq!(ids(&stands), ["asks-there", "type-words", "later"]);
    assert!(says(&stands, "Allow on MacBook Pro"));
    stands.is_asked = true;
    assert_eq!(press(&stands, "asks-there"), None, "asked once");
    assert!(says(&stands, "Approve the request there."));

    let stands = on(by(CheckWay::Face), &guards, &guards[..1]);
    assert_eq!(
        press(&stands, "type-words"),
        None,
        "words made later let nobody in"
    );
    let mut off = by(CheckWay::Face);
    off.chosen.at_open = Some(false);
    let stands = on(off, &guards, &guards);
    assert_eq!(is_on(&stands), ["nothing"]);
    assert_eq!(press(&stands, "asks-there"), Some(Press::AsksThere));
    assert!(
        !says(&stands, "and approve as you"),
        "whoever holds it approves nothing"
    );
}

#[test]
fn the_passcode_approves_or_not_by_which_key_signs() {
    let guards = [mine(), words()];
    let stands = on(having(by(CheckWay::Face), true), &guards, &guards);
    assert!(says(
        &stands,
        "If your face isn’t recognized, it asks for the iPhone passcode."
    ));
    assert_eq!(
        press(&stands, "passcode-too"),
        Some(Press::PasscodeToo(false))
    );
    assert_eq!(stands.opened_by(false), Change::Swaps);
    assert_eq!(stands.opened_by(true), Change::Nothing);
    let (chosen, keys) = stands.by(CheckWay::Passcode);
    assert!(chosen.passcode_approves);
    assert_eq!(keys, Change::Nothing, "the key there is takes it already");

    let stands = on(having(by(CheckWay::Passcode), false), &guards, &guards);
    assert_eq!(is_on(&stands), ["face"], "the key's word counts");
    assert_eq!(
        press(&stands, "passcode-too"),
        Some(Press::PasscodeToo(true))
    );
    assert_eq!(stands.by(CheckWay::Passcode).1, Change::Swaps);
}

/// Face ID taken off the iPhone, or the app kept from it, after a face alone was to approve.
#[test]
fn a_key_that_nothing_here_opens_any_more_leaves_the_words_to_let_the_device_in() {
    let guards = [mine(), words()];
    let mut here = by(CheckWay::Passcode);
    here.ways = vec![CheckWay::Passcode];
    let stands = on(having(here, false), &guards, &guards);
    assert_eq!(stands.stage(), Some(Stage::Beside));
    assert_eq!(press(&stands, "type-words"), Some(Press::TypesWords));
    assert!(says(&stands, "Type your recovery words once"));
    assert_eq!(
        press(&stands, "asks-there"),
        None,
        "its own key is on no other device"
    );
}

#[test]
fn no_check_ends_it_here_or_everywhere_where_another_device_has_one() {
    let guards = [mine(), words()];
    let stands = on(having(by(CheckWay::Face), true), &guards, &guards);
    assert!(!stands.ends_elsewhere_too(), "words are no device");
    let all = Change::Ends(vec![MINE.to_vec(), WORDS.to_vec()]);
    assert_eq!(stands.ending(true).1, all);

    let guards = [mine(), macbook(), words()];
    let mut stands = on(having(by(CheckWay::Face), true), &guards, &guards);
    assert!(stands.ends_elsewhere_too());
    stands.ends = true;
    assert_eq!(ids(&stands), ["ends-everywhere", "ends-here", "keep"]);
    assert!(says(&stands, "MacBook Pro checks, too."));
    assert_eq!(stands.ending(false).1, Change::Ends(vec![MINE.to_vec()]));
    let (chosen, _) = stands.ending(false);
    assert_eq!(chosen.at_open, Some(false));

    let left = AccountKeys {
        guards: Some(Vec::new()),
        ..stands.keys.clone().unwrap()
    };
    stands.takes(stands.here.clone(), Ok(Some(left)));
    assert_eq!(stands.shows(), Shows::Settings, "it ended there meanwhile");
}

#[test]
fn a_mac_has_no_lock_and_a_password() {
    let guards = [mine(), words()];
    let stands = on(having(mac(), true), &guards, &guards);
    let [mine, words] = [MINE, WORDS].map(abi::hex);
    let rows = ["finger", "passcode", "nothing", "approving", "passcode-too"];
    assert_eq!(ids(&stands), [&rows[..], &[&*mine, &*words]].concat());
    assert!(says(&stands, "Approve with the password, too"));
    assert_eq!(stands.by(CheckWay::Finger).0.at_open, None);
}

/// A Mac checks as they approve and at no other time, so where nothing can ask for it there is nothing to choose.
#[test]
fn a_mac_offers_no_way_that_would_count_for_nothing() {
    let mut stands = on(mac(), &[everyday()], &[]);
    assert_eq!(
        press(&stands, "finger"),
        Some(Press::Picks(Pick::By(CheckWay::Finger)))
    );
    let knows_of_none = AccountKeys {
        guards: None,
        ..stands.keys.clone().unwrap()
    };
    stands.takes(mac(), Ok(Some(knows_of_none)));
    assert!(ids(&stands).is_empty());
    assert!(says(&stands, "This workspace can’t ask for a check"));

    let nobodys = Stands {
        here: mac(),
        is_read: true,
        ..Stands::default()
    };
    assert!(ids(&nobodys).is_empty());
    assert!(says(&nobodys, "Open a workspace you have an account on"));
}

#[test]
fn a_browser_checks_by_a_passkey_of_the_account_and_by_nothing_else() {
    let stands = on(browser(), &[everyday(), words()], &[]);
    assert!(ids(&stands).is_empty());
    assert!(says(&stands, "on an iPhone or a Mac"));
    let alone = on(browser(), &[everyday(), passkey()], &[]);
    assert_eq!(
        alone.joins(),
        Change::Nothing,
        "it is no way back from itself"
    );
    let stands = on(browser(), &[everyday(), words(), passkey()], &[]);
    assert_eq!(ids(&stands), ["passkey", "nothing"]);
    assert_eq!(stands.by(CheckWay::Passkey).1, joins(&[WORDS, PASSKEY]));
    let guards = [words(), passkey()];
    let stands = on(browser(), &guards, &guards);
    assert_eq!(is_on(&stands), ["passkey"]);
}

#[test]
fn where_nothing_checks_its_person_the_page_says_what_does() {
    let none = CheckHere::default();
    let stands = on(none.clone(), &[everyday()], &[]);
    assert!(says(&stands, "on an iPhone or a Mac"));
    let stands = on(none.clone(), &[everyday(), mine()], &[mine()]);
    assert_eq!(stands.stage(), Some(Stage::Elsewhere));
    assert!(says(&stands, "Approve on one of these."));
    assert_eq!(ids(&stands), [abi::hex(MINE)]);
    let phone = CheckHere {
        wants_passcode: true,
        device: "iPhone".into(),
        ..none
    };
    let stands = on(phone, &[everyday()], &[]);
    assert!(says(&stands, "This iPhone has no passcode"));
}

#[test]
fn a_network_that_says_nothing_of_such_keys_leaves_the_lock_to_choose() {
    let mut stands = on(by(CheckWay::Face), &[everyday()], &[]);
    stands.keys.as_mut().unwrap().guards = None;
    assert!(says(&stands, "This workspace can’t ask for a check"));
    assert_eq!(press(&stands, "at-open"), Some(Press::AtOpen(false)));
    assert_eq!(stands.by(CheckWay::Passcode).1, Change::Nothing);
}

#[test]
fn keys_that_could_not_be_read_say_why_and_change_only_where_none_is_kept() {
    let away = || Err(Phrase::as_is("the network is away"));
    let read = |here| {
        let mut stands = Stands {
            has_account: true,
            ..Stands::default()
        };
        stands.takes(here, away());
        stands
    };
    let kept = read(having(by(CheckWay::Face), true));
    assert!(says(&kept, "the network is away"));
    assert_eq!(press(&kept, "passcode"), None);
    let has_none = read(by(CheckWay::Face));
    let passcode = Some(Press::Picks(Pick::By(CheckWay::Passcode)));
    assert_eq!(press(&has_none, "passcode"), passcode);

    let guards = [mine(), words()];
    let here = having(by(CheckWay::Face), true);
    let mut stands = on(here.clone(), &guards, &guards);
    stands.takes(here, away());
    assert_eq!(stands.stage(), Some(Stage::On), "what was read stands");
    assert!(!says(&stands, "the network is away"));
}

/// The page where nobody has an account yet, and what it told whoever shows it.
fn opened(cx: &mut TestAppContext) -> (Entity<Checks>, Rc<RefCell<usize>>, Subscription) {
    let session = cx.update(crate::session::tests::session);
    let (_, account, _) = session.read_with(cx, |session, _| session.parts());
    let checks = cx.new(|cx| Checks::new(account, cx));
    let left = Rc::new(RefCell::new(0));
    let tells = left.clone();
    let hears = cx.update(|cx| {
        cx.subscribe(&checks, move |_, event, _| match event {
            ChecksEvent::Leaves => *tells.borrow_mut() += 1,
            ChecksEvent::Opens(page) => panic!("{page} was not asked for"),
        })
    });
    cx.run_until_parked();
    (checks, left, hears)
}

fn presses(checks: &Entity<Checks>, press: Press, cx: &mut TestAppContext) {
    checks.update(cx, |checks, cx| checks.press(press, cx));
    cx.run_until_parked();
}

#[gpui_kit::test]
fn the_question_is_answered_by_one_press_and_leaves(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let person = TestPerson::checked_by(CheckWay::Face);
    let (checks, left, _hears) = opened(cx);
    presses(&checks, Press::Picks(Pick::By(CheckWay::Passcode)), cx);
    let as_it_comes = Some(untouched().chosen);
    assert_eq!(person.chosen(), as_it_comes, "picked and not yet said");
    presses(&checks, Press::GoesOn, cx);
    let chosen = person.chosen().expect("chosen");
    assert_eq!(
        (chosen.way, chosen.at_open),
        (CheckWay::Passcode, Some(true))
    );
    assert!(person.asked().is_empty(), "nobody was ever found here");
    assert_eq!(*left.borrow(), 1);
}

/// The lock is on by itself, so somebody else may hold the open phone before its person ever chose.
#[gpui_kit::test]
fn whom_the_lock_found_once_is_checked_before_it_is_turned_off(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let person = TestPerson::checked_by(CheckWay::Face);
    person.was_found_long_ago();
    let (checks, left, _hears) = opened(cx);
    person.ends_first([Err(Unchecked::Refused)]);
    presses(&checks, Press::Picks(Pick::Nothing), cx);
    presses(&checks, Press::GoesOn, cx);
    assert_eq!(person.asked().len(), 1);
    assert_eq!(person.chosen(), Some(untouched().chosen));
    assert_eq!(*left.borrow(), 0);

    presses(&checks, Press::GoesOn, cx);
    let chosen = person.chosen().expect("chosen");
    assert_eq!(chosen.at_open, Some(false));
    assert_eq!(*left.borrow(), 1);
}

#[gpui_kit::test]
fn whom_the_lock_found_just_now_is_not_asked_again_to_choose(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let person = TestPerson::checked_by(CheckWay::Face);
    person.opens_the_app();
    let (checks, left, _hears) = opened(cx);
    presses(&checks, Press::Picks(Pick::Nothing), cx);
    presses(&checks, Press::GoesOn, cx);
    assert!(person.asked().is_empty());
    assert_eq!(*left.borrow(), 1);
}

#[gpui_kit::test]
fn a_change_its_person_turned_down_leaves_the_choice_and_says_why(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let person = TestPerson::checked_by(CheckWay::Face);
    person.chose(untouched().chosen);
    person.opens_the_app();
    let (checks, left, _hears) = opened(cx);
    person.ends_first([Err(Unchecked::LetBe)]);
    presses(&checks, Press::Picks(Pick::Nothing), cx);
    assert_eq!(person.asked().len(), 1, "whoever turns it off is them");
    assert_eq!(person.chosen(), Some(untouched().chosen));
    let drawn = checks.read_with(cx, |checks, _| checks.drawn(Tongue::ENGLISH));
    let says_why = |piece: &Piece| matches!(piece, Piece::Wrong(_));
    assert!(drawn.pieces.iter().any(says_why));

    presses(&checks, Press::Picks(Pick::Nothing), cx);
    let chosen = person.chosen().expect("chosen");
    assert_eq!(chosen.at_open, Some(false));
    assert_eq!(*left.borrow(), 0, "on the page whose row they pressed");
}

#[test]
fn the_apps_own_names_of_words_and_a_passkey_are_said_in_the_readers_language() {
    let guards = [words(), passkey(), macbook()];
    let stands = on(browser(), &guards, &guards);
    let pieces = drawn(&stands, Tongue::brought("ko")).pieces;
    let named = pieces.into_iter().filter_map(|piece| match piece {
        Piece::Row(row) if guards.iter().any(|guard| row.id == abi::hex(&guard.key)) => {
            Some(row.title.to_string())
        }
        _ => None,
    });
    let named: Vec<String> = named.collect();
    assert_eq!(named, ["복구 단어", "패스키", "MacBook Pro"]);

    let guards = [mine(), passkey()];
    let others =
        on(having(by(CheckWay::Face), true), &guards, &guards).others(Tongue::brought("ko"));
    let others: Vec<String> = others.iter().map(ToString::to_string).collect();
    assert_eq!(
        others,
        ["패스키"],
        "in what the page says of the others, too"
    );
}
