//! One of the shell's pages leaves the stack with what it is of, so what is drawn and what Back pops are one.
use super::*;

fn lists(shared: &Shared, programs: &[&str], cx: &mut VisualTestContext) {
    shared
        .rail
        .update(cx, |rail, cx| rail.read_off(Roster::listing(programs), cx));
    run_out(cx);
}

fn shown(root: &Entity<Root>, cx: &mut VisualTestContext) -> (Page, usize) {
    root.read_with(cx, |root, cx| (root.page(cx).unseated(), root.pages.len()))
}

#[gpui_kit::test]
fn the_page_of_a_program_listed_no_more_leaves_and_one_back_leaves_what_stands(
    cx: &mut TestAppContext,
) {
    use ducktape_host::runtime::seat_listed_for_test;
    const KEPT: &str = "phone-pages-kept";
    const GONE: &str = "phone-pages-gone";
    let (root, _, cx) = phone(cx);
    let shared = root.read_with(cx, |root, _| root.shared.clone());
    for program in [KEPT, GONE] {
        seat_listed_for_test(&shared.net.network, program, program, false);
    }
    lists(&shared, &[KEPT, GONE], cx);
    root.update(cx, |root, cx| {
        root.open(KEPT, cx);
        root.show_about(KEPT, cx);
        root.show_about(GONE, cx);
        root.show_about(KEPT, cx);
    });
    run_out(cx);
    assert_eq!(shown(&root, cx), (Page::About(KEPT), 3));
    lists(&shared, &[KEPT], cx);
    assert_eq!(shown(&root, cx), (Page::About(KEPT), 2), "the one below it");
    root.update(cx, |root, cx| {
        root.back(cx);
        root.back(cx);
    });
    run_out(cx);
    lists(&shared, &[KEPT, GONE], cx);
    root.update(cx, |root, cx| root.show_about(GONE, cx));
    run_out(cx);
    lists(&shared, &[KEPT], cx);
    assert_eq!(shown(&root, cx), (Page::Program(KEPT, 0), 0));
    root.update(cx, |root, cx| root.back(cx));
    run_out(cx);
    assert_eq!(shown(&root, cx), (Page::Root(Tab::Home), 0));
}
