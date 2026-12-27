//! Settings' Account rows, each pressed: the place in the account's own view that it opens.
use super::*;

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
