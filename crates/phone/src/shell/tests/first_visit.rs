//! A first visit to a network: what Home shows while this phone has nothing of it yet.
use super::*;
use ducktape_host::runtime::seat_reading_for_test;

const MAIN: &str = "phone-first-visit";
const OTHER: &str = "phone-first-visit-other";

fn heard(cx: &mut VisualTestContext) -> Vec<String> {
    cx.update(ducktape_host::render::draw_frame);
    told::told(cx).iter().map(told::said).collect()
}

fn is_marked_in_the_middle(cx: &mut VisualTestContext) -> bool {
    cx.update(ducktape_host::render::draw_frame);
    cx.debug_bounds("app-mark").is_some()
}

#[gpui_kit::test]
fn home_says_how_the_main_view_comes_and_wears_the_mark_where_none_is_on_its_way(
    cx: &mut TestAppContext,
) {
    let (root, stack, cx) = phone(cx);
    let shared = root.read_with(cx, |root, _| root.shared.clone());
    for program in [MAIN, OTHER] {
        seat_reading_for_test(&shared.net.network, program, false);
    }
    pages::lists(&shared, &[MAIN, OTHER], cx);
    let says_the_step = |cx: &mut VisualTestContext| {
        let words = heard(cx);
        assert!(!words.iter().any(|line| line.contains("Phone first visit")));
        words.iter().any(|line| line.ends_with("ing the screen…"))
    };
    let page = |cx: &mut VisualTestContext| root.read_with(cx, |root, cx| root.page(cx));
    assert!(
        is_marked_in_the_middle(cx),
        "nothing says which view is main"
    );
    assert!(!says_the_step(cx));

    sidebar_role(&shared, MAIN, cx);
    assert_eq!(main_of(&stack, cx).0, MAIN);
    assert!(says_the_step(cx), "a wait without words: {:?}", heard(cx));
    assert!(!is_marked_in_the_middle(cx));
    assert_eq!(page(cx), Page::Root(Tab::Home));
    let on_the_network = ducktape_host::session::SessionState {
        connected: true,
        ..Default::default()
    };
    (shared.session).update(cx, |session, cx| session.seed(on_the_network, cx));
    run_out(cx);
    assert!(says_the_step(cx));
    let is_timed = root.read_with(cx, |root, _| {
        matches!(root.home_drawn, home::Drawn::Loading)
    });
    assert!(is_timed, "the first paint of the network is not told");

    let lists = |roster: Roster, cx: &mut VisualTestContext| {
        (shared.rail).update(cx, |rail, cx| rail.read_off(roster, cx));
        run_out(cx);
    };
    lists(Roster::unlisted("no route"), cx);
    assert!(is_marked_in_the_middle(cx));
    assert!(cx.debug_bounds("home/again").is_some(), "why is not said");
    assert!(!says_the_step(cx), "two things are said at once");

    lists(Roster::listing(&[MAIN, OTHER]), cx);
    sidebar_with_places(&shared, MAIN, cx);
    lists(Roster::listing(&[MAIN, OTHER]), cx);
    assert_eq!(page(cx), Page::Root(Tab::Main), "its own tab");
}
