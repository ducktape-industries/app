//! Settings' Account rows, each pressed: the rows the account's own view puts there, in its words and
//! its order, each opening the place in it that it names, and the one row for whoever has no account.
use super::*;
use ducktape_host::backend::KeySeat;
use ducktape_host::runtime::intern;

#[gpui_kit::test]
fn the_account_rows_are_the_views_own_and_each_opens_its_place(cx: &mut TestAppContext) {
    const VIEW: &str = "phone-account-rows";
    let (root, _, cx) = phone(cx);
    let shared = root.read_with(cx, |root, _| root.shared.clone());
    seed_found(&shared, None, false, cx);
    let places = ["invites", "account", "a-page-of-tomorrow"];
    let rows = places.map(|place| {
        format!(
            r#"{{"menu":"account","route":"{place}","icon":"icons/bot.svg","name":"Opens {place}","about":"About {place}."}}"#
        )
    });
    let menus = format!("[{}]", rows.join(","));
    let says = [
        ("name", "Account"),
        ("group", "Settings"),
        ("menus", menus.as_str()),
    ];
    ducktape_host::runtime::seat_saying_for_test(&shared.net.network, VIEW, &says);
    pages::lists(&shared, &[VIEW], cx);
    click("tab/account", cx);
    let ids = places.map(|place| intern(&format!("program/{VIEW}/{place}")));
    let tops = ids.map(|id| cx.debug_bounds(id).expect(id).top());
    assert!(tops.is_sorted(), "{tops:?}");
    for (id, place) in ids.into_iter().zip(places) {
        click(id, cx);
        let page = root.read_with(cx, |root, cx| root.page(cx));
        let Page::Program(VIEW, instance) = page else {
            panic!("{id} opened {page:?}");
        };
        let route = ducktape_host::runtime::take_route(&shared.net.network, VIEW, instance);
        assert_eq!(route.as_deref(), Some(place), "{id}");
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
    let menus = r#"[{"menu":"account","route":"account","icon":"icons/key-round.svg","name":"Profile and keys"}]"#;
    let says = [("name", "Account"), ("group", "Settings"), ("menus", menus)];
    ducktape_host::runtime::seat_saying_for_test(&shared.net.network, VIEW, &says);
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
    let row = intern(&format!("program/{VIEW}/account"));
    for (state, may_have_one) in [(without_an_account, true), (only_reads, false)] {
        (shared.account).update(cx, |it, cx| it.seed(state, None, None, cx));
        run_out(cx);
        for way in ["account/section/account", "account/set-up"] {
            assert_eq!(stands(way, cx), may_have_one, "{way}");
        }
        assert!(!stands(row, cx), "it opens nothing of theirs");
    }
}

#[gpui_kit::test]
fn the_tab_names_the_device_as_its_own_system_does(cx: &mut TestAppContext) {
    cx.update(ducktape_host::ax::natives::serve);
    let (_, _, cx) = phone(cx);
    click("tab/account", cx);
    cx.update(ducktape_host::render::draw_frame);
    let named: Vec<String> = cx.update(|_, cx| {
        (ducktape_host::ax::natives::drawn(cx).into_iter())
            .filter_map(|drawn| Some(drawn.borrow().native.label.as_ref()?.to_string()))
            .collect()
    });
    let facts = ducktape_host::contract::os().facts();
    let follows = format!(
        "Light and dark come from this {}'s setting. Every program follows it too.",
        facts.device_noun.english()
    );
    for said in [facts.device_label, follows.as_str()] {
        assert!(
            named.iter().any(|name| name.ends_with(said)),
            "{said}: {named:?}"
        );
    }
}
