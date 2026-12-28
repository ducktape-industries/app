//! A page of the app's own that a view shows: the part of Settings under that key, from its heading.
use super::*;
use view_wire::methods::Place;

fn shows(key: &str, root: &Entity<Root>, cx: &mut VisualTestContext) {
    let asked = SeatsEvent::Show(PROGRAM, 0, Place::Page(key.to_owned()));
    cx.update(|window, cx| root.update(cx, |root, cx| root.seats_said(&asked, window, cx)));
    frames(cx);
}

fn on_settings(root: &Entity<Root>, cx: &mut VisualTestContext) -> bool {
    root.read_with(cx, |root, cx| root.page(cx) == Page::Root(Tab::Account))
}

#[gpui_kit::test]
fn a_view_shows_the_part_of_settings_it_names(cx: &mut TestAppContext) {
    let (root, _, cx) = phone(cx);
    cx.simulate_resize(gpui_kit::size(px(390.), px(480.)));
    click("tab/home", cx);
    let top = |id: &'static str, cx: &mut VisualTestContext| {
        cx.debug_bounds(id).map(|bounds| bounds.origin.y)
    };
    shows("networks", &root, cx);
    assert!(on_settings(&root, cx));
    let networks = top("account/section/networks", cx).expect("its heading");
    shows("appearance", &root, cx);
    let appearance = top("account/section/appearance", cx).expect("its heading");
    let apart = (appearance - networks).abs();
    assert!(apart < px(1.), "each stands at the top: {apart:?} apart");
    assert_eq!(top("account/section/devices", cx), None, "none is allowed");
    shows("devices", &root, cx);
    assert!(top("account/section/devices", cx).is_some());
    cx.simulate_resize(gpui_kit::size(px(390.), px(4000.)));
    run_out(cx);
}

#[gpui_kit::test]
fn recovery_words_lead_to_settings_where_there_is_no_account_yet(cx: &mut TestAppContext) {
    let (root, _, cx) = phone(cx);
    let shared = root.read_with(cx, |root, _| root.shared.clone());
    let state = AccountState {
        account: Some(None),
        ..Default::default()
    };
    (shared.account).update(cx, |it, cx| it.seed(state, None, None, cx));
    click("tab/home", cx);
    shows("recovery-words", &root, cx);
    assert!(on_settings(&root, cx));
}
