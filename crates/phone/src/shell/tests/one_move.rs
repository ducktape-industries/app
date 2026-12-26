//! One press moves the screen once: what the shell brings is moved by the shell alone.
use super::*;

#[gpui_kit::test]
fn a_page_brought_from_a_sheet_stands_where_the_sheet_goes_down(cx: &mut TestAppContext) {
    const LISTED: &str = "phone-one-move-listed";
    let (root, _, cx) = phone(cx);
    let shared = root.read_with(cx, |root, _| root.shared.clone());
    ducktape_host::runtime::seat_listed_for_test(&shared.net.network, LISTED, LISTED, false);
    pages::lists(&shared, &[LISTED], cx);
    root.update(cx, |root, cx| root.open(LISTED, cx));
    run_out(cx);
    root.update(cx, |root, cx| root.show(Sheet::Notifications(LISTED), cx));
    run_out(cx);
    let slides = |cx: &mut VisualTestContext| root.read_with(cx, |root, _| root.moving.is_some());
    root.update(cx, |root, cx| root.show_about(LISTED, cx));
    cx.run_until_parked();
    let page = root.read_with(cx, |root, cx| root.page(cx).unseated());
    assert_eq!(page, Page::About(LISTED));
    assert_eq!(sheet_up(&root, cx), (None, true), "the sheet goes down");
    assert!(!slides(cx), "the page slid in under it");
    run_out(cx);
    root.update(cx, |root, cx| root.back(cx));
    assert!(slides(cx), "a page left with no sheet over it slides off");
}

#[gpui_kit::test]
fn a_program_sent_to_a_place_from_another_screen_shows_nothing_of_the_one_it_left(
    cx: &mut TestAppContext,
) {
    const TALK: &str = "phone-one-move-talk";
    const OTHER: &str = "phone-one-move-other";
    let (root, _, cx) = phone(cx);
    let network = root.read_with(cx, |root, _| root.shared.net.network.clone());
    let unchanged = view_wire::Frame {
        unchanged: true,
        ..Default::default()
    };
    let frames = [page_frame("rooms", 0, false, false), unchanged];
    for program in [TALK, OTHER] {
        ducktape_host::runtime::seat_ticking_for_test(&network, program, 320, &frames);
        root.update(cx, |root, cx| root.open(program, cx));
        run_out(cx);
        run_out(cx);
    }
    let covered = |root: &Root, cx: &gpui_kit::App| {
        let seat = root.seat_on_screen(cx).expect("it was open before");
        seat.read(cx).standin().is_some()
    };
    let sent = |place: &str, cx: &mut VisualTestContext| {
        root.update(cx, |root, cx| {
            root.open_at(TALK, place, cx);
            covered(root, cx)
        })
    };
    assert!(sent("room/1", cx), "the screen before it slides in");
    run_out(cx);
    let stays = root.read_with(cx, |root, cx| covered(root, cx));
    assert!(!stays, "a view that hears no route is not waited for");
    assert!(
        !sent("room/2", cx),
        "on its own screen the view moves by itself"
    );
}
