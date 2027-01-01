//! One of the shell's pages leaves the stack with what it is of, so what is drawn and what Back pops are one.
use super::*;

pub(super) fn lists(shared: &Shared, programs: &[&str], cx: &mut VisualTestContext) {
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
    assert_eq!(
        shown(&root, cx),
        (Page::About(KEPT), 2),
        "opened again, it goes from where it was open"
    );
    lists(&shared, &[KEPT], cx);
    assert_eq!(shown(&root, cx), (Page::About(KEPT), 1), "the one below it");
    root.update(cx, |root, cx| root.back(cx));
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

#[gpui_kit::test]
fn the_pages_a_link_was_followed_on_stay_beneath_it_and_leave_as_the_others_do(
    cx: &mut TestAppContext,
) {
    const KEPT: &str = "phone-beneath-kept";
    const GONE: &str = "phone-beneath-gone";
    const OVER: &str = "phone-beneath-over";
    let (root, _, cx) = phone(cx);
    let shared = root.read_with(cx, |root, _| root.shared.clone());
    for program in [KEPT, GONE, OVER] {
        ducktape_host::runtime::seat_listed_for_test(&shared.net.network, program, program, false);
    }
    let goes_back = |stands: &[(Page, usize)], cx: &mut VisualTestContext| {
        for stands in stands {
            assert_eq!(shown(&root, cx), *stands);
            root.update(cx, |root, cx| root.back(cx));
            run_out(cx);
        }
    };
    let opens_over_its_page = |over: &'static str, cx: &mut VisualTestContext| {
        lists(&shared, &[KEPT, GONE, OVER], cx);
        root.update(cx, |root, cx| {
            root.show_about(GONE, cx);
            root.show_about(KEPT, cx);
            root.open_at(KEPT, "a/b", cx);
            root.show_about(over, cx);
        });
        run_out(cx);
    };
    opens_over_its_page(OVER, cx);
    assert_eq!(shown(&root, cx), (Page::About(OVER), 3));
    lists(&shared, &[KEPT, OVER], cx);
    let under_another = [
        (Page::About(OVER), 2),
        (Page::Program(KEPT, 0), 1),
        (Page::About(KEPT), 1),
        (Page::Root(Tab::Home), 0),
    ];
    goes_back(&under_another, cx);
    opens_over_its_page(KEPT, cx);
    let once = [
        (Page::About(KEPT), 2),
        (Page::Program(KEPT, 0), 1),
        (Page::About(GONE), 1),
        (Page::Root(Tab::Home), 0),
    ];
    goes_back(&once, cx);
    root.update(cx, |root, cx| {
        root.show_about(KEPT, cx);
        root.open(KEPT, cx);
    });
    run_out(cx);
    assert_eq!(shown(&root, cx), (Page::Program(KEPT, 0), 0), "by its icon");
}

#[gpui_kit::test]
fn a_link_to_the_main_view_goes_to_its_tab_and_seats_no_second_one(cx: &mut TestAppContext) {
    const MAIN: &str = "phone-pages-main";
    const OVER: &str = "phone-pages-over-main";
    let (root, stack, cx) = phone(cx);
    let shared = root.read_with(cx, |root, _| root.shared.clone());
    ducktape_host::runtime::seat_listed_for_test(&shared.net.network, OVER, OVER, false);
    sidebar_with_places(&shared, MAIN, cx);
    lists(&shared, &[MAIN, OVER], cx);
    root.update(cx, |root, cx| root.open(OVER, cx));
    run_out(cx);
    assert_eq!(shown(&root, cx), (Page::Program(OVER, 0), 0));
    let main = main_of(&stack, cx);
    root.update(cx, |root, cx| root.open_at(MAIN, "workspace", cx));
    let route = ducktape_host::runtime::take_route(&shared.net.network, MAIN, main.1);
    assert_eq!(route.as_deref(), Some("workspace"));
    run_out(cx);
    assert_eq!(shown(&root, cx), (Page::Root(Tab::Main), 0));
    let is_a_second = stack.read_with(cx, |stack, _| {
        stack.open().iter().any(|opened| opened.program == MAIN)
    });
    assert!(!is_a_second);
}

fn heard(cx: &mut VisualTestContext) -> Vec<String> {
    told::told(cx).iter().map(told::said).collect()
}

#[gpui_kit::test]
fn the_page_of_a_program_without_a_view_names_it_and_goes_back(cx: &mut TestAppContext) {
    use ducktape_host::runtime::{
        seat_empty_for_test, seat_listed_for_test, seat_spotlight_for_test,
    };
    const VIEWLESS: &str = "phone-pages-viewless";
    const LAYS_OUT: &str = "phone-pages-lays-spotlight-out";
    const VIEWED: &str = "phone-pages-viewed";
    let (root, _, cx) = phone(cx);
    let shared = root.read_with(cx, |root, _| root.shared.clone());
    seat_empty_for_test(&shared.net.network, VIEWLESS);
    seat_listed_for_test(&shared.net.network, VIEWED, "Viewed", false);
    lists(&shared, &[VIEWLESS, VIEWED], cx);
    root.update(cx, |root, cx| root.open(VIEWLESS, cx));
    run_out(cx);
    let titled = heard(cx);
    let title = "Heading Phone pages viewless";
    assert!(titled.iter().any(|said| said == title), "{titled:?}");

    click("title-row/more", cx);
    lists(&shared, &[VIEWLESS], cx);
    assert_eq!(sheet_up(&root, cx), (Some(Sheet::Program(VIEWLESS)), false));
    click("sheet/about", cx);
    lists(&shared, &[VIEWLESS, VIEWED], cx);
    assert_eq!(shown(&root, cx), (Page::About(VIEWLESS), 1));
    let page = heard(cx);
    for said in [title, "Button Back", "A program with no screen of its own."] {
        assert!(page.iter().any(|heard| heard.ends_with(said)), "{page:?}");
    }
    assert!(cx.debug_bounds("about/open").is_none(), "it opens nothing");
    click("about/back", cx);
    assert_eq!(shown(&root, cx), (Page::Program(VIEWLESS, 0), 0));

    root.update(cx, |root, cx| root.show_about(VIEWED, cx));
    run_out(cx);
    assert!(cx.debug_bounds("about/open").is_some());

    seat_spotlight_for_test(&shared.net.network, LAYS_OUT, "Compact", &[]);
    lists(&shared, &[VIEWLESS, VIEWED, LAYS_OUT], cx);
    root.update(cx, |root, cx| root.show_about(LAYS_OUT, cx));
    run_out(cx);
    assert_eq!(shown(&root, cx).0, Page::About(LAYS_OUT));
    assert!(
        cx.debug_bounds("about/open").is_none(),
        "it opens a page with nothing on it"
    );
}

#[gpui_kit::test]
fn a_programs_page_keeps_its_way_back_while_the_network_lists_it_no_longer(
    cx: &mut TestAppContext,
) {
    const GONE: &str = "phone-pages-unlisted";
    let (root, _, cx) = phone(cx);
    root.update(cx, |root, cx| root.show_about(GONE, cx));
    run_out(cx);
    assert_eq!(shown(&root, cx), (Page::About(GONE), 1));
    let page = heard(cx);
    let name = ducktape_host::runtime::name_as_read(GONE);
    assert!(page.iter().any(|said| said.ends_with(&name)), "{page:?}");
    click("about/back", cx);
    assert_eq!(shown(&root, cx), (Page::Root(Tab::Home), 0));
}
