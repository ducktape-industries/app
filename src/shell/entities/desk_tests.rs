//! One window's desk moved by its methods (desk.rs): each a compared edit
//! of the layout, and the visits Back walks.
use super::Desk;
use super::desk::Lands;
use super::tests::notifies;
use crate::runtime::Network;
use crate::ui::layout::{Frame, Layout, Pane, Side, Split};
use ducktape_host::history::Arrival;
use gpui_kit::{AppContext as _, Entity, TestAppContext};
use std::sync::Arc;
use view_wire::methods::Navigation;

const DESK: (f32, f32) = (1280., 764.);

fn desk_on(network: &Arc<Network>, cx: &mut TestAppContext) -> Entity<Desk> {
    let network = network.clone();
    cx.new(|_| Desk::new(Layout::default(), network))
}

fn desk(cx: &mut TestAppContext) -> Entity<Desk> {
    let desk = desk_on(&Network::new(), cx);
    desk.update(cx, |desk, cx| {
        desk.resize(DESK, cx);
        desk.seed("chat", cx);
    });
    desk
}

fn programs(desk: &Entity<Desk>, cx: &TestAppContext) -> Vec<&'static str> {
    desk.read_with(cx, |desk, _| {
        (desk.get().panes.iter())
            .map(|pane| pane.content.word())
            .collect()
    })
}

fn layout(desk: &Entity<Desk>, cx: &TestAppContext) -> Layout {
    desk.read_with(cx, |desk, _| desk.get().clone())
}

#[gpui_kit::test]
fn an_untouched_desk_opens_its_seed_once_and_it_has_all_of_the_desk(cx: &mut TestAppContext) {
    let desk = desk(cx);
    assert_eq!(programs(&desk, cx), ["chat"]);
    let whole = Frame {
        x: 0.,
        y: 0.,
        w: DESK.0,
        h: DESK.1,
    };
    assert_eq!(layout(&desk, cx).frames(), [(0, whole)]);
    desk.update(cx, |desk, cx| _ = desk.close(0, cx));
    desk.update(cx, |desk, cx| desk.seed("files", cx));
    assert!(programs(&desk, cx).is_empty(), "a closed desk reopened");
}

#[gpui_kit::test]
fn a_move_that_changes_nothing_notifies_nobody(cx: &mut TestAppContext) {
    let desk = desk(cx);
    let (seen, _seen) = notifies(&desk, cx);
    desk.update(cx, |desk, cx| {
        desk.focus(0, cx);
        desk.toggle_alone(0, cx);
        desk.move_line(0, 400., cx);
        desk.even_out(0, cx);
        desk.resize(DESK, cx);
    });
    assert_eq!(seen.get(), 0);
    desk.update(cx, |desk, cx| desk.carry(Side::Left, cx));
    assert_ne!(seen.get(), 0);
}

#[gpui_kit::test]
fn a_cleared_desk_keeps_its_measure_and_seeds_again(cx: &mut TestAppContext) {
    let desk = desk(cx);
    desk.update(cx, |desk, cx| desk.clear(cx));
    let cleared = layout(&desk, cx);
    assert!(cleared.panes.is_empty());
    assert_eq!(cleared.desk, Some(DESK));
    assert!(!cleared.initialized);
    desk.update(cx, |desk, cx| desk.seed("files", cx));
    assert_eq!(programs(&desk, cx), ["files"]);
}

fn pane_of(desk: &Entity<Desk>, program: &str, cx: &TestAppContext) -> (usize, u64) {
    desk.read_with(cx, |desk, _| {
        let panes = &desk.get().panes;
        let at = panes
            .iter()
            .position(|pane| pane.program() == Some(program));
        let at = at.expect("the program has a pane");
        (at, panes[at].instance)
    })
}

fn front(desk: &Entity<Desk>, cx: &TestAppContext) -> u64 {
    desk.read_with(cx, |desk, _| {
        let layout = desk.get();
        layout.panes[layout.focused()].instance
    })
}

fn leads_back(desk: &Entity<Desk>, cx: &TestAppContext) -> bool {
    let front = front(desk, cx);
    desk.read_with(cx, |desk, _| desk.leads_back_from(front))
}

#[gpui_kit::test]
fn back_and_forward_walk_the_places_of_the_tab_in_front_and_turn_to_no_other(
    cx: &mut TestAppContext,
) {
    let desk = desk(cx);
    let chat = front(&desk, cx);
    let step = |seat, step, cx: &mut TestAppContext| {
        desk.update(cx, |desk, cx| _ = desk.navigate(seat, step, cx));
    };
    let (general, thread) = (b"general".to_vec(), b"general/3".to_vec());
    step(chat, Navigation::Replace(general.clone()), cx);
    step(chat, Navigation::Visit(thread.clone()), cx);
    let files = desk.update(cx, |desk, cx| {
        desk.open_new("files", None, Some(chat), Arrival::Link, cx)
    });
    step(files, Navigation::Visit(b"notes".to_vec()), cx);
    assert!(
        !leads_back(&desk, cx),
        "a link opened it: nothing is before it"
    );
    step(files, Navigation::Visit(b"notes/7".to_vec()), cx);
    assert!(leads_back(&desk, cx));
    let standing = |cx: &mut TestAppContext| {
        let in_front = front(&desk, cx);
        let stands_at = desk.read_with(cx, |desk, _| desk.stands_at(in_front));
        (in_front, stands_at, leads_back(&desk, cx))
    };
    for _ in 0..2 {
        desk.update(cx, |desk, cx| desk.back(cx));
        assert_eq!(standing(cx), (files, Some(b"notes".to_vec()), false));
    }
    let (chat_at, _) = pane_of(&desk, "chat", cx);
    desk.update(cx, |desk, cx| desk.focus(chat_at, cx));
    assert_eq!(standing(cx), (chat, Some(thread.clone()), true));
    desk.update(cx, |desk, cx| desk.back(cx));
    assert_eq!(standing(cx), (chat, Some(general), false));
    for _ in 0..2 {
        desk.update(cx, |desk, cx| desk.forward(cx));
        assert_eq!(standing(cx), (chat, Some(thread.clone()), true));
    }
    let (files_at, _) = pane_of(&desk, "files", cx);
    desk.update(cx, |desk, cx| desk.focus(files_at, cx));
    desk.update(cx, |desk, cx| desk.forward(cx));
    assert_eq!(standing(cx), (files, Some(b"notes/7".to_vec()), true));
}

#[gpui_kit::test]
fn a_pane_split_off_keeps_its_own_way_back(cx: &mut TestAppContext) {
    let desk = desk(cx);
    desk.update(cx, |desk, cx| desk.another("files", cx));
    let files = front(&desk, cx);
    desk.update(cx, |desk, cx| {
        desk.navigate(files, Navigation::Replace(b"notes".to_vec()), cx);
        desk.navigate(files, Navigation::Visit(b"notes/7".to_vec()), cx);
        desk.carry(Side::Right, cx);
    });
    assert!(leads_back(&desk, cx));
    desk.update(cx, |desk, cx| desk.back(cx));
    assert_eq!(front(&desk, cx), files);
    assert!(!leads_back(&desk, cx), "chat is beside it");
}

/// chat on the left, files over task on the right, with the keys.
fn shared(cx: &mut TestAppContext) -> Entity<Desk> {
    let desk = desk(cx);
    for (program, side) in [("files", Side::Right), ("task", Side::Bottom)] {
        desk.update(cx, |desk, cx| desk.another(program, cx));
        desk.update(cx, |desk, cx| desk.carry(side, cx));
    }
    assert_eq!(layout(&desk, cx).shown().len(), 3);
    desk
}

fn in_front(desk: &Entity<Desk>, cx: &TestAppContext) -> &'static str {
    layout(desk, cx).front_pane().unwrap().content.word()
}

#[gpui_kit::test]
fn the_keys_go_to_a_side_and_back_to_the_pane_they_came_from(cx: &mut TestAppContext) {
    let desk = shared(cx);
    for (side, program) in [
        (Side::Left, "chat"),
        (Side::Right, "task"),
        (Side::Right, "task"),
        (Side::Top, "files"),
        (Side::Left, "chat"),
        (Side::Bottom, "chat"),
        (Side::Right, "files"),
    ] {
        desk.update(cx, |desk, cx| desk.go(side, cx));
        assert_eq!(in_front(&desk, cx), program, "{side:?}");
    }
}

#[gpui_kit::test]
fn with_one_pane_shown_alone_the_keys_go_through_the_split_and_carry_what_is_seen(
    cx: &mut TestAppContext,
) {
    let desk = shared(cx);
    let (task_at, _) = pane_of(&desk, "task", cx);
    desk.update(cx, |desk, cx| desk.toggle_alone(task_at, cx));
    desk.update(cx, |desk, cx| desk.go(Side::Top, cx));
    let alone = layout(&desk, cx);
    assert_eq!(
        (in_front(&desk, cx), alone.shown().len(), alone.alone()),
        ("files", 1, true)
    );
    desk.update(cx, |desk, cx| desk.carry(Side::Left, cx));
    let beside = layout(&desk, cx);
    let (files_at, _) = pane_of(&desk, "files", cx);
    assert_eq!((beside.shown().len(), beside.alone()), (2, false));
    assert_eq!(
        beside.shown()[0],
        files_at,
        "not a tab of chat, which was not seen"
    );
}

#[gpui_kit::test]
fn a_pane_a_link_opened_is_one_visit_and_its_view_hears_none_is_before_it(cx: &mut TestAppContext) {
    let desk = desk(cx);
    let asking = front(&desk, cx);
    let page = Navigation::Replace(b"page/7".to_vec());
    desk.update(cx, |desk, cx| desk.navigate(asking, page, cx));
    let aside = desk.update(cx, |desk, cx| {
        desk.open_aside("chat", None, Some(asking), Arrival::Link, cx)
    });
    assert_eq!(front(&desk, cx), asking, "aside of the one that asked");
    let opened = desk.update(cx, |desk, cx| {
        desk.open_new("chat", None, Some(asking), Arrival::Link, cx)
    });
    assert_eq!(front(&desk, cx), opened);
    let linked = Navigation::Visit(b"general/3".to_vec());
    desk.update(cx, |desk, cx| desk.navigate(opened, linked, cx));
    let before = desk.read_with(cx, |desk, _| {
        [asking, aside, opened].map(|seat| desk.before(seat))
    });
    assert_eq!(before, [false; 3]);
    assert!(!leads_back(&desk, cx));
}

#[gpui_kit::test]
fn a_kept_pane_stands_where_its_view_lands_in_front_or_behind(cx: &mut TestAppContext) {
    let desk = desk_on(&Network::new(), cx);
    desk.update(cx, |desk, cx| desk.resize(DESK, cx));
    let [mut pages, mut chat] = [Pane::new("pages"), Pane::new("chat")];
    pages.showing = Some("7".to_owned());
    chat.showing = Some("general".to_owned());
    let kept = Layout::restored(vec![pages, chat], Split::default(), 1, false, Some(DESK));
    desk.update(cx, |desk, cx| desk.take_up(kept, None, cx));
    let (_, chat) = pane_of(&desk, "chat", cx);
    let (pages_at, pages) = pane_of(&desk, "pages", cx);
    assert_eq!(front(&desk, cx), chat);
    let general = Navigation::Visit(b"general".to_vec());
    desk.update(cx, |desk, cx| desk.navigate(chat, general, cx));
    assert!(!leads_back(&desk, cx), "nobody was at its root");
    desk.update(cx, |desk, cx| desk.focus(pages_at, cx));
    let page = Navigation::Visit(b"7".to_vec());
    desk.update(cx, |desk, cx| desk.navigate(pages, page, cx));
    assert!(!leads_back(&desk, cx), "nor at the other's");
}

#[gpui_kit::test]
fn a_pane_moved_to_another_window_is_gone_back_to_where_it_stood(cx: &mut TestAppContext) {
    let (console, apart) = (desk(cx), desk_on(&Network::new(), cx));
    let chat = front(&console, cx);
    let general = Navigation::Replace(b"general".to_vec());
    console.update(cx, |desk, cx| desk.navigate(chat, general, cx));
    let crossing = console.update(cx, |desk, cx| desk.take_out(0, cx));
    let crossing = crossing.expect("the pane");
    apart.update(cx, |desk, cx| desk.take_in(crossing, Lands::InFront, cx));
    assert!(!leads_back(&apart, cx));
    let linked = Navigation::Visit(b"random/3".to_vec());
    apart.update(cx, |desk, cx| desk.navigate(chat, linked, cx));
    apart.update(cx, |desk, cx| desk.back(cx));
    assert!(!leads_back(&apart, cx));
    let crossing = apart.update(cx, |desk, cx| desk.take_out(0, cx));
    let stands_at = crossing.and_then(|crossing| crossing.stands_at);
    assert_eq!(stands_at.as_deref(), Some(b"general".as_slice()));
}
