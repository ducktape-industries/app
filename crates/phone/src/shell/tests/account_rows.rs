//! Settings' Account rows, each pressed: the place in the account's own view that it opens, and the
//! one row for whoever has no account.
use super::*;
use ducktape_host::backend::KeySeat;

#[gpui_kit::test]
fn inviting_someone_stands_first_and_each_account_row_opens_its_own_place(cx: &mut TestAppContext) {
    const VIEW: &str = "phone-account-rows";
    let (root, _, cx) = phone(cx);
    let shared = root.read_with(cx, |root, _| root.shared.clone());
    seed_found(&shared, None, false, cx);
    fills(&shared, abi::role::PROGRAMS, VIEW, cx);
    ducktape_host::runtime::seat_listed_for_test(&shared.net.network, VIEW, "Account", false);
    pages::lists(&shared, &[VIEW], cx);
    let rows = [
        ("account/invite", "invites"),
        ("account/profile", "account"),
        ("account/agents", "agents"),
        ("account/policies", "policies"),
    ];
    click("tab/account", cx);
    let tops = rows.map(|(row, _)| cx.debug_bounds(row).expect(row).top());
    assert!(tops.is_sorted(), "{tops:?}");
    for (row, place) in rows {
        click(row, cx);
        let page = root.read_with(cx, |root, cx| root.page(cx));
        let Page::Program(VIEW, instance) = page else {
            panic!("{row} opened {page:?}");
        };
        let route = ducktape_host::runtime::take_route(&shared.net.network, VIEW, instance);
        assert_eq!(route.as_deref(), Some(place), "{row}");
        root.update(cx, |root, cx| root.back(cx));
        run_out(cx);
    }
}

#[gpui_kit::test]
fn an_accounts_rows_stand_for_nobody_else_and_only_a_key_is_shown_the_way_to_one(
    cx: &mut TestAppContext,
) {
    const VIEW: &str = "phone-no-account-rows";
    let (root, _, cx) = phone(cx);
    let shared = root.read_with(cx, |root, _| root.shared.clone());
    fills(&shared, abi::role::PROGRAMS, VIEW, cx);
    ducktape_host::runtime::seat_listed_for_test(&shared.net.network, VIEW, "Account", false);
    pages::lists(&shared, &[VIEW], cx);
    let without_an_account = AccountState {
        key: KeySeat::Open("07".repeat(32)),
        account: Some(None),
        ..Default::default()
    };
    let only_reads = AccountState {
        reads_only: true,
        ..Default::default()
    };
    click("tab/account", cx);
    let stands = |row: &'static str, cx: &mut VisualTestContext| cx.debug_bounds(row).is_some();
    for (state, may_have_one) in [(without_an_account, true), (only_reads, false)] {
        (shared.account).update(cx, |it, cx| it.seed(state, None, None, cx));
        run_out(cx);
        for way in ["account/section/account", "account/set-up"] {
            assert_eq!(stands(way, cx), may_have_one, "{way}");
        }
        for row in ["invite", "profile", "agents", "policies"] {
            let row = ducktape_host::runtime::intern(&format!("account/{row}"));
            assert!(!stands(row, cx), "{row} opens nothing of theirs");
        }
    }
}
