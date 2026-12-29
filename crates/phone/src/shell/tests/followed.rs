//! Where Back goes from a program opened over a tab: to the tab from a link followed on it, and to the program's own
//! first page from its icon and from a link that came from outside the app.
use super::*;

const MAIN: &str = "phone-followed-main";

/// A phone whose main view and Notifications tab stand over a network that lists `program`.
fn on_a_network<'a>(
    program: &'static str,
    cx: &'a mut TestAppContext,
) -> (
    Entity<Root>,
    Entity<Stack>,
    Shared,
    &'a mut VisualTestContext,
) {
    let (root, stack, cx) = phone(cx);
    let shared = root.read_with(cx, |root, _| root.shared.clone());
    notices_tab::draws_rows(&shared);
    ducktape_host::runtime::seat_for_test(&shared.net.network, program, 320);
    sidebar_with_places(&shared, MAIN, cx);
    pages::lists(&shared, &[MAIN, program], cx);
    (root, stack, shared, cx)
}

/// The seat on top, once its view names the room it was sent to.
fn stands_in_a_room(root: &Entity<Root>, stack: &Entity<Stack>, cx: &mut VisualTestContext) -> u64 {
    run_out(cx);
    let seat = stack.read_with(cx, |stack, _| stack.top_instance());
    let seat = seat.expect("nothing opened");
    let room = Navigation::Visit(b"room/9".to_vec());
    root.update(cx, |root, cx| root.navigated(seat, &room, cx));
    run_out(cx);
    seat
}

fn page(root: &Entity<Root>, cx: &mut VisualTestContext) -> Page {
    root.read_with(cx, |root, cx| root.page(cx).unseated())
}

#[gpui_kit::test]
fn a_link_followed_on_a_tab_goes_back_to_that_tab_by_the_button_and_by_the_finger(
    cx: &mut TestAppContext,
) {
    const CHAT: &str = "phone-followed-chat";
    ducktape_host::contract::testing::touch_first_for_test(true);
    let (root, stack, shared, cx) = on_a_network(CHAT, cx);
    let link = format!("duck://{CHAT}/room/9");
    let notice = Entry {
        program: CHAT.into(),
        view: "Chat".into(),
        link: link.clone(),
        ..Default::default()
    };
    for (tab, by_finger) in [
        (Tab::Main, false),
        (Tab::Main, true),
        (Tab::Notifications, false),
        (Tab::Notifications, true),
    ] {
        root.update(cx, |root, cx| root.pick(tab, cx));
        run_out(cx);
        if tab == Tab::Notifications {
            notices_tab::pick(notice.clone(), &shared, &stack, cx);
        } else {
            let (main, seat) = main_of(&stack, cx);
            let pressed = SeatsEvent::OpenLink(main, seat, link.clone());
            cx.update(|window, cx| {
                root.update(cx, |root, cx| root.seats_said(&pressed, window, cx))
            });
        }
        let chat = stands_in_a_room(&root, &stack, cx);
        assert!(told_a_visit_is_before(&root, chat, cx), "{tab:?}");
        let under = root.read_with(cx, |root, cx| root.under(cx));
        assert_eq!(under, Some(Page::Root(tab)), "what the finger uncovers");
        if by_finger {
            assert!(swipe_back_from_the_middle(&root, cx), "{tab:?}");
            let_go(&root, cx);
        } else {
            root.update(cx, |root, cx| root.back(cx));
        }
        run_out(cx);
        assert_eq!(page(&root, cx), Page::Root(tab), "by finger: {by_finger}");
    }
    ducktape_host::contract::testing::touch_first_for_test(false);
}

#[gpui_kit::test]
fn an_icon_and_a_link_from_outside_the_app_go_back_by_the_programs_first_page(
    cx: &mut TestAppContext,
) {
    const CHAT: &str = "phone-outside-chat";
    let (root, stack, _, cx) = on_a_network(CHAT, cx);
    for from_outside in [false, true] {
        root.update(cx, |root, cx| root.pick(Tab::Main, cx));
        run_out(cx);
        root.update(cx, |root, cx| match from_outside {
            true => root.take_link(format!("duck://{CHAT}/room/9"), cx),
            false => _ = root.open(CHAT, cx),
        });
        let chat = stands_in_a_room(&root, &stack, cx);
        let came_by_the_list = !from_outside;
        assert_eq!(told_a_visit_is_before(&root, chat, cx), came_by_the_list);
        for stands in [Page::Program(CHAT, 0), Page::Root(Tab::Main)] {
            root.update(cx, |root, cx| root.back(cx));
            run_out(cx);
            assert_eq!(page(&root, cx), stands, "from outside: {from_outside}");
        }
    }
}
