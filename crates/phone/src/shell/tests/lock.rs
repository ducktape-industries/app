//! The page of how this phone checks that it is its person, in the shell: it opens by itself once, never over the lock,
//! stands in Settings as a row, and goes away once its question is answered.
use super::*;
use crate::os::lock_closes;
use ducktape_host::backend::KeySeat;
use ducktape_host::contract::testing::TestPerson;
use ducktape_host::contract::{CheckChosen, CheckWay};

fn has_an_account(root: &Entity<Root>, cx: &mut VisualTestContext) {
    let shared = root.read_with(cx, |root, _| root.shared.clone());
    let signed_in = AccountState {
        key: KeySeat::Open("07".repeat(32)),
        account: Some(Some((9, "ada".into()))),
        ..AccountState::default()
    };
    (shared.account).update(cx, |it, cx| it.seed(signed_in, None, None, cx));
    run_out(cx);
}

fn covers(is_closed: bool, cx: &mut VisualTestContext) {
    lock_closes(is_closed);
    run_out(cx);
}

fn is_at_the_page(root: &Entity<Root>, cx: &mut VisualTestContext) -> bool {
    root.read_with(cx, |root, cx| root.page(cx) == Page::Check)
}

#[gpui_kit::test]
fn how_this_phone_checks_its_person_is_asked_once_and_never_over_the_lock(cx: &mut TestAppContext) {
    let _person = TestPerson::checked_by(CheckWay::Face);
    let (root, _, cx) = phone(cx);
    assert!(!is_at_the_page(&root, cx), "nobody has an account yet");
    covers(true, cx);
    has_an_account(&root, cx);
    assert!(!is_at_the_page(&root, cx), "nobody sees it yet");
    covers(false, cx);
    assert!(is_at_the_page(&root, cx), "it opens by itself");

    root.update(cx, |root, cx| root.back(cx));
    covers(true, cx);
    covers(false, cx);
    assert!(!is_at_the_page(&root, cx), "and never again");
}

#[gpui_kit::test]
fn whoever_chose_already_is_not_asked(cx: &mut TestAppContext) {
    let person = TestPerson::checked_by(CheckWay::Face);
    person.chose(CheckChosen {
        way: CheckWay::Passcode,
        passcode_approves: true,
        at_open: Some(true),
    });
    let (root, _, cx) = phone(cx);
    has_an_account(&root, cx);
    assert!(!is_at_the_page(&root, cx));
}

#[gpui_kit::test]
fn the_row_in_settings_opens_it_and_an_answer_to_its_question_goes_back(cx: &mut TestAppContext) {
    let person = TestPerson::checked_by(CheckWay::Face);
    let (root, _, cx) = phone(cx);
    cx.simulate_resize(gpui_kit::size(px(390.), px(3000.)));
    click("tab/account", cx);
    click("account/check", cx);
    run_out(cx);
    assert!(is_at_the_page(&root, cx));

    click("check/passcode", cx);
    click("check/go-on", cx);
    run_out(cx);
    assert!(!is_at_the_page(&root, cx));
    let chosen = person.chosen().expect("chosen");
    assert_eq!(chosen.way, CheckWay::Passcode);
    let is_kept = root.read_with(cx, |root, _| root.checks.is_some());
    assert!(!is_kept, "nothing of it is left behind");

    click("account/check", cx);
    run_out(cx);
    assert!(is_at_the_page(&root, cx), "in Settings from now on");
    click("check/back", cx);
    run_out(cx);
    assert!(!is_at_the_page(&root, cx));
}
