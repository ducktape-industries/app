//! What the shell still draws while it goes, a screen, a tab, a sheet, the drawer or a notice, a screen reader
//! no longer meets.
use super::*;
use gpui_kit::Modifiers;

fn hidden(cx: &mut VisualTestContext) -> Vec<String> {
    let json = cx.update(|window, cx| {
        ducktape_host::render::refresh_and_draw(window, cx);
        window.debug_a11y_tree_json().expect("a tree")
    });
    let tree: serde_json::Value = serde_json::from_str(&json).unwrap();
    let nodes = tree["nodes"].as_object().unwrap().values();
    let hidden = nodes.filter(|node| node["aria"]["hidden"] == true);
    hidden.map(|node| node["element_id"].to_string()).collect()
}

fn hides(screen: &str, cx: &mut VisualTestContext) {
    let hidden = hidden(cx);
    let one = matches!(hidden.as_slice(), [one] if one.contains(screen));
    assert!(one, "{screen} alone goes: {hidden:?}");
}

#[gpui_kit::test]
fn the_screen_that_moves_off_is_met_no_more(cx: &mut TestAppContext) {
    let (root, _, cx) = phone(cx);
    cx.update(|window, _| window.simulate_a11y());
    cx.run_until_parked();
    assert_eq!(hidden(cx).len(), 0);
    root.update(cx, |root, cx| root.open(PROGRAM, cx));
    hides("screen::home", cx);
    run_out(cx);
    assert_eq!(hidden(cx).len(), 0);
    root.update(cx, |root, cx| root.drag(60., 0., cx));
    hides("screen::home", cx);
    root.update(cx, |root, cx| root.drag_cancelled(cx));
    run_out(cx);
    assert_eq!(hidden(cx).len(), 0);
    root.update(cx, |root, cx| root.back(cx));
    hides("screen::program/", cx);
    run_out(cx);
    assert_eq!(hidden(cx).len(), 0);
}

fn at_rest(cx: &mut VisualTestContext) {
    run_out(cx);
    assert_eq!(hidden(cx), [] as [String; 0]);
}

fn read_out(cx: &mut TestAppContext) -> (Entity<Root>, Shared, &mut VisualTestContext) {
    let (root, _, cx) = phone(cx);
    let shared = root.read_with(cx, |root, _| root.shared.clone());
    cx.update(|window, _| window.simulate_a11y());
    cx.run_until_parked();
    at_rest(cx);
    (root, shared, cx)
}

#[gpui_kit::test]
fn a_sheet_an_alert_and_the_drawer_are_met_no_more_once_they_go(cx: &mut TestAppContext) {
    let (root, _, cx) = read_out(cx);
    root.update(cx, |root, cx| root.show(Sheet::Notifications(PROGRAM), cx));
    at_rest(cx);
    root.update(cx, |root, cx| root.close_sheet(cx));
    hides("sheet", cx);
    at_rest(cx);
    root.update(cx, |root, cx| {
        root.alert(Phrase::as_is("Another network"), Phrase::as_is("x"), cx)
    });
    at_rest(cx);
    root.update(cx, |root, cx| root.back(cx));
    hides("alert", cx);
    at_rest(cx);
    root.update(cx, |root, cx| {
        root.drawer = Some(networks::Drawer::Open);
        cx.notify();
    });
    at_rest(cx);
    root.update(cx, |root, cx| root.shut_networks(cx));
    hides("networks", cx);
    at_rest(cx);
}

#[gpui_kit::test]
fn a_notice_is_met_no_more_once_it_goes(cx: &mut TestAppContext) {
    let (_, shared, cx) = read_out(cx);
    let toast = shared.toast.clone();
    toast.update(cx, |toast, cx| toast.failed(Phrase::as_is("No"), cx));
    at_rest(cx);
    toast.update(cx, |toast, cx| toast.dismiss(cx));
    hides("notice", cx);
    at_rest(cx);
    toast.update(cx, |toast, cx| toast.done(Phrase::as_is("Added"), cx));
    at_rest(cx);
    toast.update(cx, |toast, cx| toast.done(Phrase::default(), cx));
    hides("notice/over", cx);
    at_rest(cx);
}

#[gpui_kit::test]
fn the_tab_beside_the_one_on_screen_is_not_met(cx: &mut TestAppContext) {
    let (root, _, cx) = read_out(cx);
    let width = root.read_with(cx, |root, _| root.width);
    root.update(cx, |root, cx| root.drag(-width * 0.75, 0., cx));
    hides("screen::notifications", cx);
    let_go(&root, cx);
    hides("screen::home", cx);
    at_rest(cx);
}

#[gpui_kit::test]
fn the_rows_of_a_list_emptied_by_hand_are_met_no_more(cx: &mut TestAppContext) {
    let (_, shared, cx) = read_out(cx);
    shared.notifications.update(cx, |it, cx| {
        let said = Phrase::as_is("First");
        it.center()
            .lock()
            .post_host(said, Phrase::default(), "First", 100);
        _ = it.refresh(cx);
    });
    let click = |id: &'static str, cx: &mut VisualTestContext| {
        let at = cx.debug_bounds(id).expect(id);
        cx.simulate_click(at.center(), Modifiers::none());
        cx.run_until_parked();
    };
    at_rest(cx);
    click("tab/notifications", cx);
    at_rest(cx);
    click("notifications/mark-all", cx);
    at_rest(cx);
    click("notifications/clear-read", cx);
    hides("emptied/leaving", cx);
    at_rest(cx);
}
