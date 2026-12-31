//! `Account`'s flows, as the reducer's tests had them: every way between
//! the screens as one table, the key and account steps' guards, and what
//! the desktop does on the account's events (a new account's Help, a
//! network left).
use super::super::{WindowKey, WindowKind};
use super::tests::{active, desk_of, programs, session};
use super::{Account, AccountStep, Entities, Screen, Slice};
use crate::backend;
use crate::shell::sign_in;
use crate::ui::layout::Content;
use ducktape_host::backend::join::Next;
use ducktape_host::locale::{Phrase, Tongue};
use ducktape_host::session::tests::{join_request, joining};
use ducktape_host::session::{AccountState, Approving, ComingIn, Linking, Standing, Unanswered};
use gpui_kit::{Bounds, Entity, TestAppContext, point, px, size};
use noded_client::identity::Missed;
use noded_client::join::{Unjoined, failed};

const EMPTY: &str = Content::Empty.word();
const HELP: &str = Content::Help.word();
const ROOMS: &str = "ducktape-industries/chat";
const SIDEBAR: &str = "account-tests-sidebar";
const UNREACHABLE_NODE: &str = "";
const AB: &str = "abababababababababababababababababababababababababababababababab";
const CD: &str = "cdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcd";

pub(super) fn key(head: u8) -> std::sync::Arc<dyn noded_client::Signer> {
    std::sync::Arc::new(ducktape_host::contract::testing::FakeKey([head; 32]))
}

fn said(account: &Entity<Account>, cx: &mut TestAppContext) -> String {
    state(account, cx).error.english().to_string()
}

fn answered(
    account: &mut Account,
    opened: Result<Option<std::sync::Arc<dyn noded_client::Signer>>, Phrase>,
    cx: &mut gpui_kit::Context<Account>,
) {
    account.seat().answer_open(opened.map_err(Into::into));
    account.seat_moved(cx);
}

fn opened(account: &mut Account, head: u8, cx: &mut gpui_kit::Context<Account>) {
    answered(account, Ok(Some(key(head))), cx);
}

fn step(screen: Screen) -> &'static str {
    match screen {
        Screen::Connect => "Connect",
        Screen::Unlock { awaiting: false } => "Unlock",
        Screen::Unlock { awaiting: true } => "Unlock/awaiting",
        Screen::Phrase => "Phrase",
        Screen::Recover { .. } => "Recover",
        Screen::Account {
            step: AccountStep::Name,
        } => "Account",
        Screen::Account {
            step: AccountStep::Link,
        } => "Account/link",
        Screen::Account {
            step: AccountStep::Passkey,
        } => "Account/passkey",
        Screen::Founding => "Founding",
        Screen::Layout => "Layout",
        Screen::Desk => "Desk",
    }
}

fn fresh(cx: &mut TestAppContext) -> (Entity<Account>, Entity<Slice<Screen>>) {
    let session = cx.update(session);
    let (_, account, screen) = session.read_with(cx, |session, _| session.parts());
    (account, screen)
}

fn shown(screen: &Entity<Slice<Screen>>, cx: &mut TestAppContext) -> &'static str {
    step(screen.read_with(cx, |screen, _| *screen.get()))
}

fn stands(
    account: &Entity<Account>,
    screen: &Entity<Slice<Screen>>,
    cx: &mut TestAppContext,
) -> &'static str {
    let words = account.read_with(cx, |account, _| account.phrase().is_some());
    match (shown(screen, cx), words) {
        ("Phrase", true) => "Phrase/words",
        (step, _) => step,
    }
}

fn state(account: &Entity<Account>, cx: &mut TestAppContext) -> super::AccountState {
    account.read_with(cx, |account, _| account.get().clone())
}

fn seat_of(
    account: &Entity<Account>,
    network: &str,
    cx: &mut TestAppContext,
) -> backend::NetworkSeat {
    account.read_with(cx, |account, _| account.seat().seats().of(network, network))
}

fn unlock(cx: &mut TestAppContext) -> (Entity<Account>, Entity<Slice<Screen>>) {
    let (account, screen) = fresh(cx);
    account.update(cx, |account, _| {
        account.seed_network(UNREACHABLE_NODE, "testkit", "")
    });
    screen.update(cx, |screen, cx| {
        screen.set(Screen::Unlock { awaiting: false }, cx);
    });
    (account, screen)
}

fn awaiting(cx: &mut TestAppContext) -> (Entity<Account>, Entity<Slice<Screen>>) {
    let (account, screen) = unlock(cx);
    account.update(cx, |account, cx| opened(account, 0xab, cx));
    (account, screen)
}

fn resolved(account: &Entity<Account>, found: Option<(u64, String)>, cx: &mut TestAppContext) {
    account.update(cx, |account, cx| {
        account.resolved(UNREACHABLE_NODE, AB, found, cx)
    });
}

fn account_step(cx: &mut TestAppContext) -> (Entity<Account>, Entity<Slice<Screen>>) {
    let (account, screen) = awaiting(cx);
    resolved(&account, None, cx);
    (account, screen)
}

fn desk(cx: &mut TestAppContext) -> (Entity<Account>, Entity<Slice<Screen>>) {
    let (account, screen) = awaiting(cx);
    resolved(&account, Some((7, "ada".into())), cx);
    (account, screen)
}

/// A browser's page is one window, which leaves it the sidebar alone.
#[gpui_kit::test]
fn a_device_with_one_layout_goes_to_the_desk_with_nothing_asked(cx: &mut TestAppContext) {
    ducktape_host::contract::testing::floats_for_test(false);
    let (_account, screen) = desk(cx);
    assert_eq!(shown(&screen, cx), "Desk");
}

fn layout_picked() {
    backend::save_layout(backend::Layout::Sidebar);
}

#[gpui_kit::test]
fn every_onboarding_transition(cx: &mut TestAppContext) {
    type Build = fn(&mut TestAppContext) -> (Entity<Account>, Entity<Slice<Screen>>);
    type Call = fn(&mut Account, &mut gpui_kit::Context<Account>);
    fn locked(cx: &mut TestAppContext) -> (Entity<Account>, Entity<Slice<Screen>>) {
        let (account, screen) = desk(cx);
        account.update(cx, |account, cx| account.lock(cx));
        (account, screen)
    }
    fn linking(cx: &mut TestAppContext) -> (Entity<Account>, Entity<Slice<Screen>>) {
        let (account, screen) = account_step(cx);
        account.update(cx, |account, cx| account.link_start(cx));
        (account, screen)
    }
    fn recover(cx: &mut TestAppContext) -> (Entity<Account>, Entity<Slice<Screen>>) {
        let (account, screen) = account_step(cx);
        account.update(cx, |account, cx| account.recover_show(cx));
        (account, screen)
    }
    fn browsing(cx: &mut TestAppContext) -> (Entity<Account>, Entity<Slice<Screen>>) {
        let (account, screen) = unlock(cx);
        account.update(cx, |account, cx| account.browse_without_key(cx));
        (account, screen)
    }
    fn advised(cx: &mut TestAppContext) -> (Entity<Account>, Entity<Slice<Screen>>) {
        let (account, screen) = desk(cx);
        account.update(cx, Account::back_up);
        (account, screen)
    }
    fn words(cx: &mut TestAppContext) -> (Entity<Account>, Entity<Slice<Screen>>) {
        let (account, screen) = advised(cx);
        account.update(cx, Account::recovery_words_show);
        (account, screen)
    }
    fn added(
        account: &mut Account,
        added: Result<(), Phrase>,
        cx: &mut gpui_kit::Context<Account>,
    ) {
        let words = account.phrase().cloned().expect("on the page");
        account.recovery_key_added(&words, added, cx)
    }
    fn later(cx: &mut TestAppContext) -> (Entity<Account>, Entity<Slice<Screen>>) {
        let (account, screen) = account_step(cx);
        account.update(cx, |account, cx| account.create_later(cx));
        (account, screen)
    }
    fn passkeyed(cx: &mut TestAppContext) -> (Entity<Account>, Entity<Slice<Screen>>) {
        let (account, screen) = account_step(cx);
        account.update(cx, |account, cx| {
            account.passkey_done(AB.into(), Some((9, "ada".into())), cx)
        });
        (account, screen)
    }
    fn misanswered(cx: &mut TestAppContext) -> (Entity<Account>, Entity<Slice<Screen>>) {
        let (account, screen) = awaiting(cx);
        account.update(cx, |account, cx| {
            account.resolved(UNREACHABLE_NODE, CD, None, cx)
        });
        (account, screen)
    }
    fn testkit() -> String {
        "testkit".into()
    }
    let table: Vec<(&str, Build, Call, &str)> = vec![
        (
            "node reached",
            fresh,
            |a, cx| {
                let seat = a.seat().seats().of("testkit", "testkit");
                a.take_up(
                    testkit(),
                    backend::RpcClient::new(UNREACHABLE_NODE),
                    seat,
                    ComingIn::Done,
                    cx,
                );
            },
            "Unlock",
        ),
        (
            "key opened",
            unlock,
            |a, cx| answered(a, Ok(Some(key(0xab))), cx),
            "Unlock/awaiting",
        ),
        (
            "old key's password",
            unlock,
            |a, cx| answered(a, Ok(None), cx),
            "Unlock",
        ),
        (
            "key refused",
            unlock,
            |a, cx| answered(a, Err(Phrase::as_is("no")), cx),
            "Unlock",
        ),
        (
            "password wrong",
            unlock,
            |a, cx| a.unlock_failed(Phrase::as_is("no"), cx),
            "Unlock",
        ),
        (
            "password right",
            unlock,
            |a, cx| opened(a, 0xab, cx),
            "Unlock/awaiting",
        ),
        (
            "no account",
            awaiting,
            |a, cx| a.resolved(UNREACHABLE_NODE, AB, None, cx),
            "Account",
        ),
        (
            "an account",
            awaiting,
            |a, cx| a.resolved(UNREACHABLE_NODE, AB, Some((7, "ada".into())), cx),
            "Desk",
        ),
        (
            "another key's answer",
            awaiting,
            |a, cx| a.resolved(UNREACHABLE_NODE, CD, None, cx),
            "Unlock/awaiting",
        ),
        (
            "an old node's answer",
            awaiting,
            |a, cx| a.resolved("http://old", AB, None, cx),
            "Unlock/awaiting",
        ),
        (
            "no account, after another key's answer",
            misanswered,
            |a, cx| a.resolved(UNREACHABLE_NODE, AB, None, cx),
            "Account",
        ),
        (
            "reading while the answer comes",
            awaiting,
            |a, cx| a.browse_without_key(cx),
            "Unlock/awaiting",
        ),
        (
            "read without a key",
            unlock,
            |a, cx| a.browse_without_key(cx),
            "Desk",
        ),
        (
            "sign in from the bar",
            browsing,
            |a, cx| a.sign_in(cx),
            "Unlock",
        ),
        (
            "the key opens while reading",
            browsing,
            |a, cx| answered(a, Ok(Some(key(0xab))), cx),
            "Unlock/awaiting",
        ),
        (
            "no account to make without a key",
            browsing,
            |a, cx| a.create_account(cx),
            "Desk",
        ),
        ("not now", account_step, |a, cx| a.create_later(cx), "Desk"),
        (
            "an empty name",
            account_step,
            |a, cx| a.create_submit("  ".into(), cx),
            "Account",
        ),
        (
            "created",
            account_step,
            |a, cx| a.account_created(Ok((9, "ada".into())), cx),
            "Desk",
        ),
        (
            "not created",
            account_step,
            |a, cx| a.account_created(Err(Phrase::as_is("refused").into()), cx),
            "Account",
        ),
        (
            "passkey unnamed",
            account_step,
            |a, cx| a.passkey_create(" ".into(), cx),
            "Account",
        ),
        (
            "passkey create",
            account_step,
            |a, cx| a.passkey_create("ada".into(), cx),
            "Account/passkey",
        ),
        (
            "passkey done",
            account_step,
            |a, cx| {
                a.passkey_create("ada".into(), cx);
                a.passkey_done(AB.into(), Some((9, "ada".into())), cx)
            },
            "Desk",
        ),
        (
            "passkey for another key",
            account_step,
            |a, cx| a.passkey_done(CD.into(), Some((9, "ada".into())), cx),
            "Account",
        ),
        (
            "passkey failed",
            account_step,
            |a, cx| {
                a.passkey_create("ada".into(), cx);
                a.passkey_failed(Phrase::as_is("no"), cx)
            },
            "Account",
        ),
        (
            "passkey cancelled",
            account_step,
            |a, cx| {
                a.passkey_create("ada".into(), cx);
                a.passkey_cancel(cx)
            },
            "Account",
        ),
        (
            "later answers stay",
            account_step,
            |a, cx| a.resolved(UNREACHABLE_NODE, AB, None, cx),
            "Account",
        ),
        (
            "a later block after not now",
            later,
            |a, cx| a.resolved(UNREACHABLE_NODE, AB, None, cx),
            "Desk",
        ),
        (
            "a later block after a passkey",
            passkeyed,
            |a, cx| a.resolved_to_none(UNREACHABLE_NODE, AB, None, cx),
            "Desk",
        ),
        (
            "from another device",
            account_step,
            |a, cx| a.link_start(cx),
            "Account/link",
        ),
        (
            "link cancelled",
            linking,
            |a, cx| a.link_cancel(cx),
            "Account",
        ),
        (
            "let in",
            linking,
            |a, cx| a.link_heard(Ok(Next::Joined(9, "ada".into())), cx),
            "Desk",
        ),
        (
            "the code typed wrong",
            linking,
            |a, cx| {
                let again = Next::Again(joining(), Unjoined::Unopened);
                a.link_heard(Ok(again), cx)
            },
            "Account/link",
        ),
        (
            "link ended",
            linking,
            |a, cx| a.link_heard(Err(Unjoined::Gone), cx),
            "Account/link",
        ),
        (
            "use a recovery key",
            account_step,
            |a, cx| a.recover_show(cx),
            "Recover",
        ),
        ("back", recover, |a, cx| a.recover_cancel(cx), "Account"),
        (
            "not words",
            recover,
            |a, cx| a.recover_with("not a phrase".into(), cx),
            "Recover",
        ),
        (
            "recovered",
            recover,
            |a, cx| a.joined(Ok(Some((9, "ada".into()))), cx),
            "Desk",
        ),
        (
            "recovered, and the node did not name the account",
            recover,
            |a, cx| a.joined(Ok(None), cx),
            "Desk",
        ),
        (
            "not recovered",
            recover,
            |a, cx| a.joined(Err(Phrase::as_is("no")), cx),
            "Recover",
        ),
        (
            "backing up, from the menu",
            desk,
            Account::back_up,
            "Phrase",
        ),
        ("backed up later", advised, Account::phrase_close, "Desk"),
        (
            "recovery words asked for",
            advised,
            Account::recovery_words_show,
            "Phrase/words",
        ),
        (
            "recovery words added",
            words,
            |a, cx| added(a, Ok(()), cx),
            "Phrase/words",
        ),
        (
            "recovery words turned down",
            words,
            |a, cx| added(a, Err(Phrase::as_is("no")), cx),
            "Phrase",
        ),
        ("recovery words seen", words, Account::phrase_close, "Desk"),
        ("lock", desk, |a, cx| a.lock(cx), "Unlock"),
        (
            "unlock",
            locked,
            |a, cx| sign_in::unlock(a, String::new(), cx),
            "Unlock",
        ),
        (
            "unlocked",
            locked,
            |a, cx| opened(a, 0xab, cx),
            "Unlock/awaiting",
        ),
        (
            "read while locked",
            locked,
            |a, cx| a.browse_without_key(cx),
            "Desk",
        ),
        (
            "create account from the rail",
            desk,
            |a, cx| a.create_account(cx),
            "Account",
        ),
        ("approve a device", desk, |a, cx| a.approve_open(cx), "Desk"),
        (
            "a later block's answer, the key taken off its account",
            desk,
            |a, cx| a.resolved_to_none(UNREACHABLE_NODE, AB, Some(7), cx),
            "Account",
        ),
    ];
    for picked in [false, true] {
        if picked {
            layout_picked();
        }
        for &(name, build, call, then) in &table {
            let (account, screen) = build(cx);
            account.update(cx, call);
            let then = match then {
                "Desk" if !picked => "Layout",
                then => then,
            };
            let stands = stands(&account, &screen, cx);
            assert_eq!(stands, then, "{name}, layout picked: {picked}");
        }
    }
}

fn desk_whose_words_wait(
    left: backend::Retype,
    cx: &mut TestAppContext,
) -> (Entity<Account>, Entity<Slice<Screen>>) {
    let (account, screen) = desk(cx);
    let words = backend::RecoveryWords {
        open_messages: true,
        retype: Some(left),
    };
    account.update(cx, |account, cx| {
        account.recovery_words_read(7, Ok(words), cx)
    });
    (account, screen)
}

#[gpui_kit::test]
fn recovery_words_made_earlier_are_typed_once_more_from_the_desk(cx: &mut TestAppContext) {
    layout_picked();
    let (account, screen) = desk(cx);
    account.update(cx, |account, cx| account.recover_show(cx));
    assert_eq!(shown(&screen, cx), "Desk", "nothing is left to type");
    for left in [backend::Retype::OpenMessages, backend::Retype::Move] {
        let (account, screen) = desk_whose_words_wait(left, cx);
        account.update(cx, |account, cx| account.recover_show(cx));
        assert_eq!(shown(&screen, cx), "Recover");
        account.update(cx, |account, cx| account.recover_cancel(cx));
        assert_eq!(
            shown(&screen, cx),
            "Desk",
            "Back returns where it was asked"
        );
        account.update(cx, |account, cx| {
            account.recover_show(cx);
            account.recovery_key_retyped(left, Err(ducktape_host::locale::Phrase::as_is("no")), cx);
        });
        assert_eq!(shown(&screen, cx), "Recover", "refused, it is still asked");
        account.update(cx, |account, cx| {
            account.recovery_key_retyped(left, Ok(()), cx)
        });
        assert_eq!(shown(&screen, cx), "Desk");
        let waits = state(&account, cx).retypes_words();
        assert_eq!(
            waits,
            Some(left),
            "only identity says that no other paper waits"
        );
        let done = backend::RecoveryWords {
            open_messages: true,
            retype: None,
        };
        account.update(cx, |account, cx| {
            account.recovery_words_read(7, Ok(done), cx)
        });
        assert_eq!(state(&account, cx).recovery, done);
    }
}

#[gpui_kit::test]
fn words_are_typed_from_the_desk_to_let_this_device_approve(cx: &mut TestAppContext) {
    layout_picked();
    let (account, screen) = desk(cx);
    account.update(cx, |account, cx| account.approve_here_show(cx));
    let typing = screen.read_with(cx, |screen, _| *screen.get());
    let typed = backend::Typed::ToApprove;
    assert_eq!(typing, Screen::Recover { typed });
    account.update(cx, |account, cx| account.recover_cancel(cx));
    assert_eq!(
        shown(&screen, cx),
        "Desk",
        "Back returns where it was asked"
    );
    let ends = |result: Result<(), &'static str>, cx: &mut TestAppContext| {
        let said = ducktape_host::locale::Phrase::as_is("done");
        let result = result.map_err(ducktape_host::locale::Phrase::as_is);
        account.update(cx, |account, cx| {
            account.approve_here_show(cx);
            account.words_typed_on_the_desk(said, result, cx);
        });
        shown(&screen, cx)
    };
    assert_eq!(ends(Err("no"), cx), "Recover", "refused, it is still asked");
    assert_eq!(ends(Ok(()), cx), "Desk");
}

#[gpui_kit::test]
fn what_the_recovery_words_do_outlives_identitys_writes_and_not_the_account(
    cx: &mut TestAppContext,
) {
    layout_picked();
    let (account, screen) = desk_whose_words_wait(backend::Retype::OpenMessages, cx);
    let known = state(&account, cx).recovery;
    resolved(&account, Some((7, "ada".into())), cx);
    assert_eq!(
        state(&account, cx).recovery,
        known,
        "someone's write to identity"
    );
    account.update(cx, |account, cx| {
        account.recovery_words_read(
            7,
            Err(ducktape_host::locale::Phrase::as_is("the node is away")),
            cx,
        );
        account.recovery_words_read(9, Ok(backend::RecoveryWords::default()), cx);
    });
    assert_eq!(
        state(&account, cx).recovery,
        known,
        "nothing said otherwise"
    );

    account.update(cx, |account, cx| {
        account.recover_show(cx);
        account.recovery_words_read(7, Ok(backend::RecoveryWords::default()), cx);
    });
    let typing = screen.read_with(cx, |screen, _| *screen.get());
    let typed = backend::Typed::Again(backend::Retype::OpenMessages);
    assert_eq!(
        typing,
        Screen::Recover { typed },
        "what is being typed stays"
    );
    account.update(cx, |account, cx| account.recover_cancel(cx));
    assert_eq!(shown(&screen, cx), "Desk");

    account.update(cx, |account, cx| {
        account.recovery_words_read(7, Ok(known), cx)
    });
    resolved(&account, Some((8, "bo".into())), cx);
    let other = state(&account, cx).recovery;
    assert_eq!(
        other,
        backend::RecoveryWords::default(),
        "another account's words"
    );
}

#[gpui_kit::test]
fn the_layout_step_shows_once_before_the_desk(cx: &mut TestAppContext) {
    let (account, screen) = awaiting(cx);
    let pick = |layout, cx: &mut TestAppContext| {
        account.update(cx, |account, cx| account.layout_chosen(layout, cx));
    };
    pick(backend::Layout::Sidebar, cx);
    assert_eq!(
        shown(&screen, cx),
        "Unlock/awaiting",
        "a late Continue moved"
    );
    assert_eq!(backend::load_layout(), None, "a late Continue saved");
    resolved(&account, Some((7, "ada".into())), cx);
    assert_eq!(shown(&screen, cx), "Layout");
    pick(backend::Layout::Sidebar, cx);
    assert_eq!(shown(&screen, cx), "Desk");
    assert_eq!(backend::load_layout(), Some(backend::Layout::Sidebar));
    account.update(cx, |account, cx| {
        account.lock(cx);
        opened(account, 0xab, cx);
    });
    resolved(&account, Some((7, "ada".into())), cx);
    assert_eq!(shown(&screen, cx), "Desk", "asked again after a lock");
}

#[gpui_kit::test]
fn an_empty_password_or_name_is_not_sent(cx: &mut TestAppContext) {
    let (account, _) = unlock(cx);
    account.update(cx, |account, cx| {
        let mut state = account.get().clone();
        state.key = ducktape_host::backend::KeySeat::Password;
        account.seed(state, None, None, cx);
        sign_in::unlock(account, String::new(), cx);
    });
    let key = state(&account, cx);
    assert!(!key.busy, "an empty password is not sent");
    assert!(!key.error.is_empty());

    let (account, screen) = account_step(cx);
    account.update(cx, |account, cx| account.create_submit("  ".into(), cx));
    let name = state(&account, cx);
    assert!(!name.busy, "an empty name is not sent");
    assert!(!name.error.is_empty());
    assert_eq!(shown(&screen, cx), "Account");
}

#[gpui_kit::test]
fn a_lock_stays_locked_until_unlock_and_approving_needs_a_found_request(cx: &mut TestAppContext) {
    let (account, _) = awaiting(cx);
    account.update(cx, |account, cx| account.lock(cx));
    let locked = state(&account, cx);
    assert_eq!(locked.key, backend::KeySeat::Locked);
    assert!(locked.signer_key().is_empty());
    account.update(cx, |account, cx| {
        account.open_device_key(cx);
        account.approve_open(cx);
        account.approve_confirm(cx);
    });
    let state = state(&account, cx);
    assert_eq!(
        state.key,
        backend::KeySeat::Locked,
        "the key reopened while locked"
    );
    assert!(!state.busy, "approved with nothing found");
}

#[gpui_kit::test]
fn the_rail_reopens_the_step_and_a_created_account_closes_it(cx: &mut TestAppContext) {
    layout_picked();
    let (account, screen) = desk(cx);
    account.update(cx, |account, cx| account.create_account(cx));
    assert_eq!(shown(&screen, cx), "Account");
    account.update(cx, |account, cx| {
        account.account_created(Err(Phrase::as_is("refused").into()), cx)
    });
    assert_eq!(shown(&screen, cx), "Account");
    assert!(said(&account, cx).contains("refused"));
    account.update(cx, |account, cx| {
        account.account_created(
            Err(Missed::Unanswered(Phrase::as_is("reworded upstream"))),
            cx,
        )
    });
    assert!(
        said(&account, cx).starts_with("Can't reach"),
        "a transport string"
    );
    account.update(cx, |account, cx| {
        account.account_created(Ok((9, "ada".into())), cx)
    });
    assert_eq!(shown(&screen, cx), "Desk");
    assert_eq!(state(&account, cx).account, Some(Some((9, "ada".into()))));
}

#[gpui_kit::test]
fn the_approve_dialog_forgets_what_it_found_when_it_opens_or_closes(cx: &mut TestAppContext) {
    let (account, _) = desk(cx);
    for close in [Account::approve_open, Account::approve_closed] {
        account.update(cx, |account, cx| {
            seed_found(account, cx);
            close(account, cx);
            account.approve_confirm(cx);
        });
        let state = self::state(&account, cx);
        assert_eq!(state.approve, Approving::default());
        assert!(!state.busy, "confirmed what was forgotten");
    }
}

fn seed_found(account: &mut Account, cx: &mut gpui_kit::Context<Account>) -> String {
    let request = join_request(vec![7; 32]);
    let print = request.fingerprint();
    let mut state = account.get().clone();
    state.approve = Approving::Found(print.clone(), None);
    account.seed(state, None, Some(request), cx);
    print
}

#[gpui_kit::test]
fn an_approval_waits_for_the_new_device_and_a_code_typed_wrong_is_typed_again(
    cx: &mut TestAppContext,
) {
    let (account, _) = desk(cx);
    account.update(cx, |account, cx| {
        let print = seed_found(account, cx);
        let why = failed(Phrase::as_is("no"));
        account.approve_sent(7, Err(why.clone()), cx);
        assert_eq!(
            account.get().approve,
            Approving::Found(print.clone(), Some(why))
        );

        account.approve_sent(7, Ok(()), cx);
        assert_eq!(account.get().approve, Approving::Sent(print));

        account.approve_again(cx);
        assert_eq!(account.get().approve, Approving::default());

        seed_found(account, cx);
        account.approve_sent(7, Err(Unjoined::Spent), cx);
        assert_eq!(
            account.get().approve,
            Approving::Code(Some(Unjoined::Spent)),
            "a request that takes no more was left to approve"
        );
        account.clear_error(cx);
        assert_eq!(account.get().approve, Approving::default());

        seed_found(account, cx);
        account.approve_sent(7, Ok(()), cx);
        account.approve_done(Err(Unjoined::Stopped), cx);
        assert_eq!(
            account.get().approve,
            Approving::Code(Some(Unjoined::Stopped))
        );
    });
}

#[gpui_kit::test]
fn a_code_that_ended_stays_until_the_person_asks_for_another(cx: &mut TestAppContext) {
    let (account, _) = account_step(cx);
    account.update(cx, |account, cx| {
        account.link_start(cx);
        assert_eq!(account.get().link, Linking::Asking);

        let first = joining();
        let code = first.code().to_string();
        account.link_found(Ok(first), cx);
        assert_eq!(account.get().link, Linking::Waiting(code.clone(), None));

        account.link_heard(Err(Unjoined::Full), cx);
        assert_eq!(account.get().link, Linking::Ended(code, Unjoined::Full));

        account.link_again(cx);
        assert_eq!(account.get().link, Linking::Asking);
        account.link_asked(Err(failed(Phrase::as_is("no"))), cx);
        assert_eq!(account.get().link.code(), "");
        assert!(matches!(account.get().link, Linking::Ended(..)));

        account.link_again(cx);
        account.link_found(Err(Unjoined::Misplaced), cx);
        let unshown = Linking::Ended(String::new(), Unjoined::Misplaced);
        assert_eq!(account.get().link, unshown);

        account.link_cancel(cx);
        assert_eq!(account.get().link, Linking::Off);
    });
}

#[gpui_kit::test]
fn a_network_from_before_codes_is_waited_on_for_none(cx: &mut TestAppContext) {
    let (account, screen) = account_step(cx);
    let told = |cx: &mut TestAppContext| {
        account.read_with(cx, |account, _| {
            account.told_before_codes(Tongue::ENGLISH).is_some()
        })
    };
    assert!(!told(cx));
    account.update(cx, |account, cx| {
        account.link_start(cx);
        account.link_asked(Err(Unjoined::BeforeCodes), cx);
    });
    assert_eq!(state(&account, cx).link, Linking::Off);
    assert_eq!(shown(&screen, cx), "Account");
    assert!(told(cx));

    let unanswered = failed(Phrase::as_is("no answer"));
    account.update(cx, |account, cx| account.codes_taken(Err(unanswered), cx));
    assert!(told(cx), "a node that did not answer changed its mind");
    account.update(cx, |account, cx| account.codes_taken(Ok(()), cx));
    assert!(!told(cx));
}

#[gpui_kit::test]
fn a_device_without_an_invite_is_told_where_one_is_needed(cx: &mut TestAppContext) {
    let (account, _) = account_step(cx);
    let told = |cx: &mut TestAppContext| {
        account.read_with(cx, |account, _| {
            account.uninvited(Tongue::ENGLISH).is_some()
        })
    };
    assert!(!told(cx));
    account.update(cx, |account, cx| account.invite_wanted(Ok(true), cx));
    assert!(told(cx));
    let unanswered = Phrase::as_is("no answer");
    account.update(cx, |account, cx| account.invite_wanted(Err(unanswered), cx));
    assert!(told(cx), "a node that did not answer changed its mind");
    account.update(cx, |account, cx| account.invite_wanted(Ok(false), cx));
    assert!(!told(cx));
}

struct NeverLandingCall(std::rc::Rc<std::cell::Cell<bool>>);

impl Drop for NeverLandingCall {
    fn drop(&mut self) {
        self.0.set(true);
    }
}

#[gpui_kit::test]
fn leaving_a_step_drops_its_call_and_frees_the_next_try(cx: &mut TestAppContext) {
    layout_picked();
    type Build = fn(&mut TestAppContext) -> (Entity<Account>, Entity<Slice<Screen>>);
    type Call = fn(&mut Account, &mut gpui_kit::Context<Account>);
    fn recover(cx: &mut TestAppContext) -> (Entity<Account>, Entity<Slice<Screen>>) {
        let (account, screen) = account_step(cx);
        account.update(cx, |account, cx| account.recover_show(cx));
        (account, screen)
    }
    let table: [(&str, Build, Call, &str); 3] = [
        (
            "Create account, then Not now",
            account_step,
            |a, cx| a.create_later(cx),
            "Desk",
        ),
        (
            "a recovery key typed, then Back",
            recover,
            |a, cx| a.recover_cancel(cx),
            "Account",
        ),
        (
            "Add a device, then closed",
            desk,
            |a, cx| a.approve_closed(cx),
            "Desk",
        ),
    ];
    for (step, build, leave, lands) in table {
        let (account, screen) = build(cx);
        let dropped = std::rc::Rc::new(std::cell::Cell::new(false));
        let held = NeverLandingCall(dropped.clone());
        account.update(cx, |account, cx| {
            let call = cx.spawn(async move |_, _| {
                let _held = held;
                futures::future::pending::<()>().await;
            });
            account.seed_call(call, cx);
        });
        assert!(state(&account, cx).busy, "{step}");
        account.update(cx, leave);
        cx.run_until_parked();
        assert!(dropped.get(), "{step}: the call still waits on the node");
        assert!(!state(&account, cx).busy, "{step}: the next try is refused");
        assert_eq!(shown(&screen, cx), lands, "{step}");
    }
}

#[gpui_kit::test]
fn taking_up_another_chain_resets_the_last_ones_state(cx: &mut TestAppContext) {
    layout_picked();
    let (account, screen) = desk(cx);
    account.update(cx, |account, cx| {
        account.seed_network(UNREACHABLE_NODE, "testkit", "testkit");
        account.resolved(UNREACHABLE_NODE, AB, Some((7, "ada".into())), cx);
    });
    let left = account.update(cx, |account, cx| {
        let seat = account.seat().seats().of("testkit", "testkit");
        account.take_up(
            "testkit".into(),
            backend::RpcClient::new(UNREACHABLE_NODE),
            seat,
            ComingIn::Done,
            cx,
        )
    });
    assert!(!left, "a second node of one network was a switch");
    let kept = state(&account, cx);
    assert_eq!(
        kept.signer_key(),
        AB,
        "a second node of one network keeps the key"
    );
    assert_eq!(kept.account, Some(Some((7, "ada".into()))));
    assert_eq!(shown(&screen, cx), "Desk");

    let left = account.update(cx, |account, cx| {
        let seat = account.seat().seats().of("testkit+200", "testkit");
        account.take_up(
            "testkit+200".into(),
            backend::RpcClient::new(UNREACHABLE_NODE),
            seat,
            ComingIn::Done,
            cx,
        )
    });
    assert!(left, "another chain kept the network in hand");
    let switched = state(&account, cx);
    assert!(
        switched.signer_key().is_empty(),
        "the seat is locked on a switch"
    );
    assert_eq!(switched.account, None, "the account is asked again");
    assert_eq!(
        shown(&screen, cx),
        "Unlock",
        "another chain starts at the key step"
    );

    account.update(cx, |account, cx| {
        opened(account, 0xab, cx);
        account.resolved("http://old", AB, Some((1, "Stale".into())), cx);
    });
    assert_eq!(
        state(&account, cx).account,
        None,
        "the old node's answer landed"
    );
    account.update(cx, |account, cx| {
        account.resolved(UNREACHABLE_NODE, CD, Some((2, "Other".into())), cx)
    });
    assert_eq!(
        state(&account, cx).account,
        None,
        "another key's answer landed"
    );
    resolved(&account, None, cx);
    assert_eq!(state(&account, cx).account, Some(None));
    assert_eq!(shown(&screen, cx), "Account");
}

fn desktop(cx: &mut TestAppContext) -> (Entities, WindowKey) {
    let entities = cx.update(|cx| {
        gpui_kit::init(cx);
        super::tests::entities(cx)
    });
    let at = Bounds::new(point(px(0.), px(0.)), size(px(1280.), px(800.)));
    let key = entities.windows.update(cx, |windows, cx| {
        windows.open(WindowKind::Console, Some(at), None, cx)
    });
    cx.run_until_parked();
    desk_of(&entities, key, cx).update(cx, |desk, cx| {
        desk.resize((1280., 764.), cx);
        desk.another(Content::Empty, cx);
    });
    (entities, key)
}

fn lists(entities: &Entities, programs: &[&str], cx: &mut TestAppContext) {
    let roster = crate::runtime::Roster::listing(programs);
    entities
        .rail
        .update(cx, |rail, cx| rail.read_off(roster, cx));
}

/// The sidebar of the network `chain`, whose view says that a new window opens [`ROOMS`] first. A desk
/// is kept by its network, so each desk a test counts on being new has a network of its own.
fn starts_with_rooms(entities: &Entities, chain: &str, cx: &mut TestAppContext) {
    entities.session.update(cx, |session, cx| {
        let known = ducktape_host::session::KnownState::load();
        let mut state = ducktape_host::session::SessionState::booted(&known);
        state.chain = chain.into();
        session.seed(state, cx);
    });
    let network = &entities.net.network;
    let roles = abi::Roles::from_iter([(crate::runtime::slot::ROLE, SIDEBAR)]);
    network.roster().bind(Some(roles));
    crate::runtime::seat_starting_for_test(network, SIDEBAR, "@ducktape-industries/chat");
}

#[gpui_kit::test]
fn a_new_account_on_a_network_without_rooms_opens_on_help_alone(cx: &mut TestAppContext) {
    let (entities, key) = desktop(cx);
    lists(&entities, &["files"], cx);
    entities
        .account
        .update(cx, |account, cx| account.welcome(cx));
    cx.run_until_parked();
    assert_eq!(programs(&entities, key, cx), [HELP]);
}

#[gpui_kit::test]
fn a_new_account_is_greeted_once_its_networks_programs_are_read(cx: &mut TestAppContext) {
    let greeted: [(&[&str], &[&str]); 4] = [
        (&[ROOMS, SIDEBAR], &[ROOMS, HELP]),
        (&[ROOMS], &[HELP]),
        (&["files"], &[HELP]),
        (&[], &[HELP]),
    ];
    for (nth, (listed, opens)) in greeted.into_iter().enumerate() {
        let (entities, key) = desktop(cx);
        starts_with_rooms(&entities, &format!("greeted-{nth}#0a1b2c3d"), cx);
        entities
            .account
            .update(cx, |account, cx| account.welcome(cx));
        cx.run_until_parked();
        assert_eq!(programs(&entities, key, cx), [EMPTY], "{listed:?} unread");
        lists(&entities, listed, cx);
        cx.run_until_parked();
        assert_eq!(programs(&entities, key, cx), opens, "{listed:?}");
        let front = desk_of(&entities, key, cx).read_with(cx, |desk, _| {
            let layout = desk.get();
            layout.panes[layout.focused()].content.word()
        });
        assert_eq!(front, HELP, "{listed:?}");
        let quiet = (entities.toast).read_with(cx, |toast, _| toast.standing().is_empty());
        assert!(quiet, "{listed:?}: refused a link nobody pressed");
    }
}

#[gpui_kit::test]
fn a_network_left_before_its_programs_are_read_greets_nobody(cx: &mut TestAppContext) {
    let (entities, key) = desktop(cx);
    entities
        .account
        .update(cx, |account, cx| account.welcome(cx));
    entities.session.update(cx, |_, cx| {
        cx.emit(ducktape_host::session::SessionEvent::LeftNetwork)
    });
    cx.run_until_parked();
    lists(&entities, &["files"], cx);
    cx.run_until_parked();
    let open = programs(&entities, key, cx);
    assert!(!open.contains(&HELP), "{open:?}");
}

#[gpui_kit::test]
fn a_lock_is_said_by_the_screen_it_leads_to_alone(cx: &mut TestAppContext) {
    let (entities, _) = desktop(cx);
    entities
        .account
        .update(cx, |account, cx| opened(account, 0xab, cx));
    entities.account.update(cx, |account, cx| account.lock(cx));
    cx.run_until_parked();
    assert_eq!(shown(&entities.screen, cx), "Unlock");
    let toast = entities
        .toast
        .read_with(cx, |toast, _| toast.passing().clone());
    assert!(toast.is_empty(), "a notice stands over that screen");
}

#[gpui_kit::test]
fn try_again_asks_the_node_once_more_whose_the_open_key_is(cx: &mut TestAppContext) {
    let (account, screen) = awaiting(cx);
    let refused = Missed::Otherwise(Phrase::as_is("account 7 is suspended"));
    account.update(cx, |account, cx| {
        let state = AccountState {
            unanswered: Some(Unanswered::Failed(refused)),
            ..account.get().clone()
        };
        account.seed(state, None, None, cx);
        assert!(account.get().unsaid().is_some());
        assert!(account.unlock(cx));
        assert_eq!(account.get().unanswered, None, "asked again");
    });
    assert_eq!(shown(&screen, cx), "Unlock/awaiting");
}

#[gpui_kit::test]
fn reading_is_offered_where_the_network_answers_and_no_account_is_on_its_way(
    cx: &mut TestAppContext,
) {
    let (account, screen) = unlock(cx);
    let offered =
        |cx: &mut TestAppContext| account.read_with(cx, |account, cx| account.offers_reading(cx));
    assert!(!offered(cx), "nothing said that it answers");
    let unanswered = || Err(Phrase::as_is("no answer"));
    for (said, offers) in [
        (Ok(true), true),
        (unanswered(), true),
        (Ok(false), false),
        (unanswered(), false),
        (Ok(true), true),
    ] {
        account.update(cx, |account, cx| {
            account.heard_whether_it_answers_without_key(said, cx)
        });
        assert_eq!(offered(cx), offers);
    }
    screen.update(cx, |screen, cx| {
        screen.set(Screen::Unlock { awaiting: true }, cx);
    });
    assert!(!offered(cx), "the open key's account is on its way");
}

#[gpui_kit::test]
fn an_account_made_where_its_key_may_go_is_led_to_a_passkey_or_a_recovery_key(
    cx: &mut TestAppContext,
) {
    use ducktape_host::contract::testing::keeps_keys_for_test;
    use ducktape_host::session::KeysKept;
    layout_picked();
    for (answer, kept) in [(None, KeysKept::Asking), (Some(false), KeysKept::MayGo)] {
        keeps_keys_for_test(answer);
        let (account, screen) = unlock(cx);
        account.update(cx, |account, cx| {
            account.seed_network(UNREACHABLE_NODE, "testkit", "testkit");
            account.open_device_key(cx);
            opened(account, 0xab, cx);
        });
        resolved(&account, None, cx);
        let before = state(&account, cx).keys_kept;
        assert_eq!(before, KeysKept::Unpromised, "asked with no account");
        account.update(cx, |account, cx| {
            account.account_created(Ok((9, "ada".into())), cx)
        });
        assert_eq!(shown(&screen, cx), "Phrase", "left with one key");
        account.update(cx, Account::phrase_close);
        assert_eq!(shown(&screen, cx), "Desk", "held to it");
        resolved(&account, Some((9, "ada".into())), cx);
        assert_eq!(state(&account, cx).keys_kept, kept);
    }
    keeps_keys_for_test(Some(true));
}

#[gpui_kit::test]
fn an_account_made_where_no_passkey_works_is_led_to_a_recovery_key(cx: &mut TestAppContext) {
    layout_picked();
    let (account, screen) = unlock(cx);
    account.update(cx, |account, cx| {
        account.seed_network(UNREACHABLE_NODE, "testkit", "testkit");
        opened(account, 0xab, cx);
    });
    resolved(&account, None, cx);
    account.update(cx, |account, cx| {
        let mut state = account.get().clone();
        state.passkeys_refused = Some(Phrase::as_is("Not at this address."));
        account.seed(state, None, None, cx);
        account.account_created(Ok((9, "ada".into())), cx)
    });
    assert_eq!(shown(&screen, cx), "Phrase");
    account.update(cx, Account::phrase_close);
    assert_eq!(shown(&screen, cx), "Desk", "held to it");
}

#[gpui_kit::test]
fn a_key_this_device_moves_keeps_the_recovery_words_and_only_another_key_signs_in(
    cx: &mut TestAppContext,
) {
    layout_picked();
    let (account, screen) = desk(cx);
    account.update(cx, |account, cx| {
        account.seat().seat_device_keys(vec![AB.into(), CD.into()]);
        account.back_up(cx);
        account.recovery_words_show(cx);
        let words = account.phrase().cloned().expect("on the page");
        account.recovery_key_added(&words, Ok(()), cx);
    });
    let seated = |head: u8, cx: &mut TestAppContext| {
        account.update(cx, |account, cx| {
            futures::executor::block_on(account.seat().seat_key(key(head)));
            account.seat_moved(cx);
        });
    };
    seated(0xcd, cx);
    assert_eq!(
        stands(&account, &screen, cx),
        "Phrase/words",
        "the words left the screen as they were written down"
    );
    let moved = state(&account, cx);
    assert_eq!(moved.signer_key(), CD);
    assert_eq!(moved.account, Some(Some((7, "ada".into()))));
    seated(0xef, cx);
    assert_eq!(shown(&screen, cx), "Unlock/awaiting");
    assert_eq!(state(&account, cx).account, None, "another key's account");
}

#[gpui_kit::test]
fn an_account_whose_keys_are_not_counted_yet_is_told_nothing_of_them(cx: &mut TestAppContext) {
    use ducktape_host::contract::testing::keeps_keys_for_test;
    use ducktape_host::session::AccountEvent;
    let told = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    for keeps_keys in [false, true] {
        keeps_keys_for_test(Some(keeps_keys));
        let (account, _) = unlock(cx);
        let hears = told.clone();
        cx.update(|cx| {
            cx.subscribe(&account, move |_, event: &AccountEvent, _| {
                if let AccountEvent::OnlyKeyMayGo(may_go) = event {
                    hears.borrow_mut().push((keeps_keys, *may_go));
                }
            })
            .detach()
        });
        account.update(cx, |account, cx| {
            account.seed_network(UNREACHABLE_NODE, "testkit", "testkit");
            opened(account, 0xab, cx);
        });
        resolved(&account, Some((7, "ada".into())), cx);
    }
    assert_eq!(
        *told.borrow(),
        [(true, false)],
        "a notice standing was withdrawn"
    );
    keeps_keys_for_test(Some(true));
}

#[gpui_kit::test]
fn a_new_account_opens_on_help(cx: &mut TestAppContext) {
    let (entities, key) = desktop(cx);
    starts_with_rooms(&entities, "signed-up#0a1b2c3d", cx);
    lists(&entities, &[ROOMS, SIDEBAR], cx);
    let account = &entities.account;
    let signing_in = |entities: &Entities, cx: &mut TestAppContext| {
        entities.screen.update(cx, |screen, cx| {
            screen.set(Screen::Unlock { awaiting: false }, cx);
        });
        entities.account.update(cx, |account, cx| {
            account.seed_network(UNREACHABLE_NODE, "testkit", "");
            opened(account, 0xab, cx);
        });
    };
    let welcome =
        |cx: &mut TestAppContext| account.read_with(cx, |account, _| account.get().welcome);
    signing_in(&entities, cx);
    resolved(account, None, cx);
    assert_eq!(shown(&entities.screen, cx), "Account");
    account.update(cx, |account, cx| {
        account.account_created(Ok((7, "ada".into())), cx)
    });
    assert_eq!(shown(&entities.screen, cx), "Layout");
    account.update(cx, |account, cx| {
        account.layout_chosen(backend::Layout::Sidebar, cx)
    });
    assert_eq!(shown(&entities.screen, cx), "Desk");
    let open = programs(&entities, key, cx);
    let rooms = open.contains(&ROOMS);
    let help = open.contains(&HELP);
    assert!(
        rooms && help && open.len() == 2,
        "its rooms and help: {open:?}"
    );
    assert_eq!(
        active(&entities, cx),
        Some(ROOMS),
        "its rooms, help being no program"
    );
    assert!(welcome(cx), "a new account is greeted");
    entities
        .windows
        .update(cx, |windows, cx| windows.help_asked(cx));
    assert_eq!(programs(&entities, key, cx), open, "not twice");
    assert!(!welcome(cx), "asked for, help is just help");

    let (entities, key) = desktop(cx);
    signing_in(&entities, cx);
    entities.account.update(cx, |account, cx| {
        account.resolved(UNREACHABLE_NODE, AB, None, cx);
        account.create_later(cx);
    });
    assert_eq!(
        programs(&entities, key, cx),
        [EMPTY],
        "not now: the desk as it was"
    );

    let (entities, key) = desktop(cx);
    signing_in(&entities, cx);
    entities.account.update(cx, |account, cx| {
        account.resolved(UNREACHABLE_NODE, AB, Some((7, "ada".into())), cx);
    });
    assert_eq!(shown(&entities.screen, cx), "Desk");
    assert_eq!(
        programs(&entities, key, cx),
        [EMPTY],
        "a known account is not greeted"
    );
}

#[gpui_kit::test]
fn sign_in_opens_the_key_again_while_an_earlier_open_never_answers(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let (account, screen) = fresh(cx);
    let seat = seat_of(&account, "testkit", cx);
    let person = backend::Asks::Person;
    let _hung = seat.open_key(backend::rpc_client(""), "hung-testkit", false, person);
    account.update(cx, |account, cx| {
        account.seed_network(UNREACHABLE_NODE, "testkit", "hung-testkit");
        account.seat_moved(cx);
    });
    account.update(cx, |account, cx| account.sign_in(cx));
    assert_eq!(shown(&screen, cx), "Unlock");
    cx.run_until_parked();
    assert!(
        !state(&account, cx).signer_key().is_empty(),
        "Sign in waited on the open that never answers"
    );
}

#[gpui_kit::test]
fn the_account_place_asked_with_no_key_seated_is_the_key_step(cx: &mut TestAppContext) {
    let (entities, _) = desktop(cx);
    entities
        .screen
        .update(cx, |screen, cx| screen.set(Screen::Desk, cx));
    entities
        .windows
        .update(cx, |windows, cx| windows.show_account(cx));
    assert_eq!(shown(&entities.screen, cx), "Unlock");
}

#[gpui_kit::test]
fn the_account_place_asked_by_a_reader_with_no_account_is_the_account_step(
    cx: &mut TestAppContext,
) {
    let (entities, console) = desktop(cx);
    let asked = |cx: &mut TestAppContext| {
        entities
            .screen
            .update(cx, |screen, cx| screen.set(Screen::Desk, cx));
        entities
            .windows
            .update(cx, |windows, cx| windows.show_account(cx));
        let over = entities.windows.read_with(cx, |windows, cx| {
            let own = windows.own(console).unwrap();
            *own.overlays.read(cx).get()
        });
        (shown(&entities.screen, cx), over)
    };
    entities.account.update(cx, |account, cx| {
        account.seed_network(UNREACHABLE_NODE, "testkit", "");
        opened(account, 0xab, cx);
    });
    let unanswered = asked(cx);
    assert_eq!(unanswered, ("Desk", None), "a menu nobody sees is open");
    entities.account.update(cx, |account, cx| {
        account.resolved(UNREACHABLE_NODE, AB, None, cx)
    });
    assert_eq!(asked(cx), ("Account", None));
}

#[gpui_kit::test]
fn a_guest_lands_on_the_desk_signing_with_its_home_key(cx: &mut TestAppContext) {
    layout_picked();
    let (account, screen) = unlock(cx);
    let (home, here) = (
        seat_of(&account, "home", cx),
        seat_of(&account, "testkit", cx),
    );
    let visit = ducktape_host::session::Visit {
        link: 1,
        account: 20,
        label: "ada@home".into(),
        signer: CD.into(),
        home_seat: home.clone(),
    };
    home.answer_open(Ok(Some(key(0xcd))));
    account.update(cx, |account, cx| {
        account.host_as_guest(visit, cx);
        account.leave_network(cx);
        account.seed_network(UNREACHABLE_NODE, "testkit", "guest-keyring");
        account.open_device_key(cx);
        account.seat_moved(cx);
    });
    let signer =
        |cx: &mut TestAppContext| account.read_with(cx, |held, _| held.signer().to_owned());
    let guest = state(&account, cx);
    assert_eq!(shown(&screen, cx), "Desk", "a guest was shown the key step");
    assert!(guest.signer_key().is_empty(), "a guest seated a key here");
    assert_eq!(signer(cx), CD);
    assert_eq!(guest.account, None);
    account.update(cx, |account, cx| {
        account.resolve(cx);
        account.guest_holds_none_yet(cx);
    });
    let without = state(&account, cx);
    assert_eq!(
        (without.standing(), without.account),
        (Standing::Checking, Some(None)),
        "a guest no account was issued to yet is offered one to create"
    );
    assert_eq!(
        here.key_seat(),
        backend::KeySeat::Closed,
        "a guest opened a key of its own"
    );
    account.update(cx, |account, cx| account.lock(cx));
    assert_eq!(
        shown(&screen, cx),
        "Desk",
        "a guest's lock showed the key step"
    );
    assert_eq!(signer(cx), "");
    account.update(cx, |account, cx| {
        account.sign_in(cx);
        account.unlock(cx);
    });
    assert_eq!(
        shown(&screen, cx),
        "Desk",
        "a guest's sign-in showed the key step"
    );
    assert_eq!(
        here.key_seat(),
        backend::KeySeat::Closed,
        "a guest's unlock opened a key here"
    );
    assert_eq!(
        signer(cx),
        "",
        "a guest signed with a home key the lock put away"
    );
    home.answer_open(Ok(Some(key(0xcd))));
    assert_eq!(
        signer(cx),
        "",
        "a guest signed before the seat's move reached it"
    );
    account.update(cx, |account, cx| account.seat_moved(cx));
    assert_eq!(
        signer(cx),
        CD,
        "a guest kept its locked look once its home key opened"
    );
    account.update(cx, |account, cx| {
        account.resolved(UNREACHABLE_NODE, "", Some((31, "ada@home".into())), cx);
        account.guest_holds_none_yet(cx);
    });
    assert_eq!(shown(&screen, cx), "Desk");
    assert_eq!(
        state(&account, cx).account,
        Some(Some((31, "ada@home".into()))),
        "an answer from before the account was issued took it away"
    );
}

#[gpui_kit::test]
fn a_presumed_network_shows_its_desk_once_a_window_attends_it(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    layout_picked();
    let (account, screen) = fresh(cx);
    account.update(cx, |account, cx| {
        account.seed_network(UNREACHABLE_NODE, "testkit", "held-testkit");
        account.leave_unattended();
        account.open_device_key(cx);
        account.presume(cx);
    });
    assert_eq!(state(&account, cx).key, backend::KeySeat::Closed);
    assert_eq!(shown(&screen, cx), "Unlock");
    account.update(cx, |account, cx| account.attend(cx));
    let asked = state(&account, cx);
    assert_eq!(asked.key, backend::KeySeat::Opening);
    assert_eq!(
        shown(&screen, cx),
        "Desk",
        "the key screen stayed up while the key was asked for"
    );
    assert!(asked.desk_waits_on_key());
}

#[gpui_kit::test]
fn a_locked_network_keeps_the_key_screen_as_a_window_attends_it(cx: &mut TestAppContext) {
    layout_picked();
    let (account, screen) = fresh(cx);
    account.update(cx, |account, cx| {
        account.seed_network(UNREACHABLE_NODE, "testkit", "held-testkit");
        account.leave_unattended();
        opened(account, 0xab, cx);
        account.lock(cx);
        account.presume(cx);
        account.attend(cx);
    });
    assert_eq!(state(&account, cx).key, backend::KeySeat::Locked);
    assert_eq!(shown(&screen, cx), "Unlock");
}
