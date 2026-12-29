//! The phone in a browser's tab, whose own Back and Forward walk the screens here: what the tab is told, where its steps
//! lead, and a tab loaded again.
use super::*;
use ducktape_host::contract::testing::TestTab;

const CHAIN: &str = "tab#47474747";
const CHAT: &str = "phone-tab-chat";
const FILES: &str = "phone-tab-files";

fn steps(back: usize, forward: usize) -> Steps {
    Steps { back, forward }
}

fn stands(tab: &TestTab) -> Option<Steps> {
    tab.stood.lock().unwrap().last().copied()
}

fn walks(tab: &TestTab, root: &Entity<Root>, by: isize, cx: &mut VisualTestContext) -> Steps {
    root.update(cx, |root, cx| root.walked(by, false, cx));
    run_out(cx);
    *tab.walked.lock().unwrap().last().expect("an answer")
}

fn goes(
    root: &Entity<Root>,
    to: impl FnOnce(&mut Root, &mut Context<Root>),
    cx: &mut VisualTestContext,
) {
    root.update(cx, to);
    run_out(cx);
}

fn page(root: &Entity<Root>, cx: &mut VisualTestContext) -> Page {
    root.read_with(cx, |root, cx| root.page(cx).unseated())
}

#[gpui_kit::test]
fn a_tabs_back_and_forward_walk_the_phones_screens(cx: &mut TestAppContext) {
    let tab = TestTab::kept(false);
    let dir = tempfile::tempdir().expect("a folder");
    let (root, _, _, cx) = kept_phone(&dir.path().join("phone.json"), CHAIN, cx);
    run_out(cx);
    assert_eq!(stands(tab), Some(steps(0, 0)));
    goes(&root, |root, cx| root.go_to(Tab::Account, cx), cx);
    goes(&root, |root, cx| _ = root.open(CHAT, cx), cx);
    goes(&root, |root, cx| root.show_about(CHAT, cx), cx);
    assert_eq!(stands(tab), Some(steps(3, 0)));
    assert_eq!(walks(tab, &root, -1, cx), steps(2, 1));
    assert_eq!(page(&root, cx), Page::Program(CHAT, 0));
    assert_eq!(walks(tab, &root, 1, cx), steps(3, 0));
    assert_eq!(page(&root, cx), Page::About(CHAT));
    assert_eq!(
        walks(tab, &root, -3, cx),
        steps(0, 2),
        "three presses at once"
    );
    assert_eq!(page(&root, cx), Page::Root(Tab::Home));
    assert_eq!(walks(tab, &root, -1, cx), steps(0, 2), "nowhere to go");
    assert_eq!(walks(tab, &root, 2, cx), steps(2, 0));
    assert_eq!(page(&root, cx), Page::Program(CHAT, 0));
}

#[gpui_kit::test]
fn a_page_a_link_was_followed_on_is_one_of_the_screens_each_way(cx: &mut TestAppContext) {
    let tab = TestTab::kept(false);
    let dir = tempfile::tempdir().expect("a folder");
    let (root, _, _, cx) = kept_phone(&dir.path().join("phone.json"), CHAIN, cx);
    goes(&root, |root, cx| root.go_to(Tab::Account, cx), cx);
    goes(&root, |root, cx| root.show_about(CHAT, cx), cx);
    goes(&root, |root, cx| root.open_at(FILES, "a/b", cx), cx);
    goes(&root, |root, cx| root.show_about(FILES, cx), cx);
    assert_eq!(stands(tab), Some(steps(4, 0)));
    for (by, left, shown) in [
        (-1, steps(3, 1), Page::Program(FILES, 0)),
        (-1, steps(2, 1), Page::About(CHAT)),
        (-1, steps(1, 2), Page::Root(Tab::Account)),
        (1, steps(2, 1), Page::About(CHAT)),
        (1, steps(3, 0), Page::Program(FILES, 0)),
        (-1, steps(2, 1), Page::About(CHAT)),
        (-1, steps(1, 2), Page::Root(Tab::Account)),
    ] {
        assert_eq!(walks(tab, &root, by, cx), left);
        assert_eq!(page(&root, cx), shown);
    }
    goes(&root, |root, cx| root.pick(Tab::Home, cx), cx);
    assert_eq!(stands(tab), Some(steps(0, 0)), "nothing of it is ahead");
}

#[gpui_kit::test]
fn a_tabs_back_shuts_what_stands_over_the_screen_first(cx: &mut TestAppContext) {
    let tab = TestTab::kept(false);
    let dir = tempfile::tempdir().expect("a folder");
    let (root, _, _, cx) = kept_phone(&dir.path().join("phone.json"), CHAIN, cx);
    goes(&root, |root, cx| _ = root.open(CHAT, cx), cx);
    goes(&root, |root, cx| root.show(Sheet::AddDevice, cx), cx);
    assert_eq!(stands(tab), Some(steps(2, 0)));
    assert_eq!(
        walks(tab, &root, 1, cx),
        steps(2, 0),
        "nothing is ahead of it"
    );
    assert_eq!(walks(tab, &root, -1, cx), steps(1, 0));
    assert!(root.read_with(cx, |root, _| root.sheet.is_none()));
    assert_eq!(page(&root, cx), Page::Program(CHAT, 0));
}

#[gpui_kit::test]
fn a_view_that_hears_back_goes_a_visit_back_and_at_its_root_shuts_a_screen_of_its_own(
    cx: &mut TestAppContext,
) {
    const PAGES: &str = "phone-tab-pages";
    let tab = TestTab::kept(false);
    let dir = tempfile::tempdir().expect("a folder");
    let (root, _, shared, cx) = kept_phone(&dir.path().join("phone.json"), CHAIN, cx);
    let page = view_wire::Frame {
        root: Some(view_page("page", 1, true)),
        ..Default::default()
    };
    let as_it_was = view_wire::Frame {
        unchanged: true,
        ..Default::default()
    };
    let network = &shared.net.network;
    ducktape_host::runtime::seat_ticking_for_test(network, PAGES, 320, &[page, as_it_was]);
    goes(&root, |root, cx| _ = root.open(PAGES, cx), cx);
    let to = |step: Navigation| {
        move |root: &mut Root, cx: &mut Context<Root>| {
            let seat = root.stack.read(cx).top_instance().expect("a seat");
            root.navigated(seat, &step, cx);
        }
    };
    goes(&root, to(Navigation::Visit(b"7".to_vec())), cx);
    assert!(root.read_with(cx, |root, cx| root.view_hears_back(cx)));
    assert_eq!(stands(tab), Some(steps(2, 0)), "the page and its root");
    goes(&root, to(Navigation::Replace(Vec::new())), cx);
    assert_eq!(stands(tab), Some(steps(2, 1)), "the root, and its own");
}

#[gpui_kit::test]
fn a_way_the_browser_drew_is_not_drawn_again(cx: &mut TestAppContext) {
    TestTab::kept(false);
    let dir = tempfile::tempdir().expect("a folder");
    let (root, _, _, cx) = kept_phone(&dir.path().join("phone.json"), CHAIN, cx);
    goes(&root, |root, cx| _ = root.open(CHAT, cx), cx);
    for by in [-1, 1] {
        root.update(cx, |root, cx| {
            root.walked(by, true, cx);
            let now = motion::now(cx);
            let at = root.moving.map(|moving| moving.tween.at(now));
            assert!(at.is_none_or(|at| at == 1.), "{by} slides from {at:?}");
        });
        run_out(cx);
    }
    assert_eq!(page(&root, cx), Page::Program(CHAT, 0));
}

#[gpui_kit::test]
fn a_tab_loaded_again_goes_back_and_forward_as_it_did(
    cx_a: &mut TestAppContext,
    cx_b: &mut TestAppContext,
) {
    TestTab::kept(false);
    let dir = tempfile::tempdir().expect("a folder");
    let path = dir.path().join("phone.json");
    let (root, _, _, cx) = kept_phone(&path, CHAIN, cx_a);
    goes(&root, |root, cx| _ = root.open(CHAT, cx), cx);
    goes(&root, |root, cx| _ = root.open(FILES, cx), cx);
    goes(&root, |root, cx| root.back(cx), cx);
    noded_client::fs::settled();

    let tab = TestTab::kept(true);
    let (root, _, _, cx) = kept_phone(&path, CHAIN, cx_b);
    run_out(cx);
    assert_eq!(page(&root, cx), Page::Program(CHAT, 0));
    assert_eq!(stands(tab), Some(steps(1, 1)));
    assert_eq!(walks(tab, &root, 1, cx), steps(2, 0));
    assert_eq!(page(&root, cx), Page::Program(FILES, 0));
    assert_eq!(walks(tab, &root, -2, cx), steps(0, 2));
    assert_eq!(page(&root, cx), Page::Root(Tab::Home));
}
