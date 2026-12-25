//! One window's desk moved by its methods (desk.rs): each a compared edit
//! of the layout, framed and settled.
use super::Desk;
use super::tests::notifies;
use crate::runtime::Network;
use crate::ui::layout::{Frame, Layout, Pane};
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
        desk.get().panes.iter().map(|pane| pane.program).collect()
    })
}

fn layout(desk: &Entity<Desk>, cx: &TestAppContext) -> Layout {
    desk.read_with(cx, |desk, _| desk.get().clone())
}

#[gpui_kit::test]
fn an_untouched_desk_opens_its_seed_once_and_every_window_has_a_frame(cx: &mut TestAppContext) {
    let desk = desk(cx);
    assert_eq!(programs(&desk, cx), ["chat"]);
    assert!(layout(&desk, cx).panes[0].frame.is_some());
    desk.update(cx, |desk, cx| _ = desk.close(0, cx));
    desk.update(cx, |desk, cx| desk.seed("files", cx));
    assert!(programs(&desk, cx).is_empty(), "a closed desk reopened");
}

#[gpui_kit::test]
fn a_drag_and_a_double_press_move_frames_on_the_measured_desk(cx: &mut TestAppContext) {
    let desk = desk(cx);
    let small = Frame {
        x: 100.,
        y: 80.,
        w: 500.,
        h: 400.,
    };
    desk.update(cx, |desk, cx| desk.set_frame(0, small, cx));
    assert_eq!(layout(&desk, cx).panes[0].frame, Some(small));
    desk.update(cx, |desk, cx| desk.fill(cx));
    assert!(layout(&desk, cx).filled);
    assert_eq!(layout(&desk, cx).panes[0].frame, Some(small), "kept");
    desk.update(cx, |desk, cx| desk.fill(cx));
    assert!(!layout(&desk, cx).filled);
    assert_eq!(layout(&desk, cx).panes[0].frame, Some(small));
}

#[gpui_kit::test]
fn a_move_that_changes_nothing_notifies_nobody(cx: &mut TestAppContext) {
    let desk = desk(cx);
    let frame = layout(&desk, cx).panes[0].frame.unwrap();
    let (seen, _seen) = notifies(&desk, cx);
    desk.update(cx, |desk, cx| {
        desk.set_frame(0, frame, cx);
        desk.drop_hold(cx);
        desk.settle(cx);
        desk.resize(DESK, cx);
    });
    assert_eq!(seen.get(), 0);
    let mut moved = frame;
    moved.x += 10.;
    desk.update(cx, |desk, cx| desk.set_frame(0, moved, cx));
    assert_eq!(seen.get(), 1);
}

#[gpui_kit::test]
fn a_window_widens_to_its_view_once_the_view_is_seated(cx: &mut TestAppContext) {
    for (program, width, min_width, placed, widened) in [
        ("seated-wide-view", 1000., 680, (200., 600.), (200., 682.)),
        ("seated-console-view", 720., 640, (144., 432.), (78., 642.)),
        ("seated-cramped-view", 600., 680, (120., 360.), (0., 600.)),
    ] {
        let network = Network::new();
        let desk = desk_on(&network, cx);
        desk.update(cx, |desk, cx| {
            desk.resize((width, 700.), cx);
            desk.seed(program, cx);
        });
        let frame = layout(&desk, cx).panes[0].frame.unwrap();
        assert_eq!((frame.x, frame.w), placed, "{program}");
        network.compiled_for_test(program, min_width);
        assert!(desk.read_with(cx, |desk, _| desk.holds(program)));
        desk.update(cx, |desk, cx| desk.settle(cx));
        let frame = layout(&desk, cx).panes[0].frame.unwrap();
        assert_eq!((frame.x, frame.w), widened, "{program}");
        assert!(frame.x + frame.w <= width, "{program}: {frame:?}");
    }
}

#[gpui_kit::test]
fn a_window_opens_at_the_size_its_view_says_clipped_to_the_desk(cx: &mut TestAppContext) {
    for (program, seated_first, desk_size, said, opened) in [
        (
            "sized-phone-view",
            true,
            (1600., 1000.),
            (Some(420), Some(780)),
            [589., 93., 422., 814.],
        ),
        (
            "sized-late-phone-view",
            false,
            (1600., 1000.),
            (Some(420), Some(780)),
            [589., 93., 422., 814.],
        ),
        (
            "sized-clipped-view",
            true,
            (800., 600.),
            (Some(420), Some(780)),
            [189., 0., 422., 600.],
        ),
        (
            "sized-wide-view",
            true,
            (2560., 1400.),
            (Some(1200), None),
            [679., 210., 1202., 980.],
        ),
    ] {
        let network = Network::new();
        let seat = || network.sized_for_test(program, said.0, said.1);
        if seated_first {
            seat();
        }
        let desk = desk_on(&network, cx);
        desk.update(cx, |desk, cx| {
            desk.resize(desk_size, cx);
            desk.seed(program, cx);
        });
        if !seated_first {
            seat();
        }
        desk.update(cx, |desk, cx| desk.settle(cx));
        let frame = layout(&desk, cx).panes[0].frame.unwrap();
        assert_eq!([frame.x, frame.y, frame.w, frame.h], opened, "{program}");
    }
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

#[gpui_kit::test]
fn a_restored_window_past_the_desk_comes_back_inside(cx: &mut TestAppContext) {
    let desk = desk(cx);
    let mut pane = Pane::new("files");
    let size = (600., 400.);
    pane.frame = Some(Frame {
        x: DESK.0 - 100.,
        y: DESK.1 - 50.,
        w: size.0,
        h: size.1,
    });
    let kept = Layout::restored(vec![pane], 0, false, Some(DESK));
    desk.update(cx, |desk, cx| desk.take_up(kept, cx));
    let restored = layout(&desk, cx);
    assert_eq!(restored.panes[0].program, "files");
    assert_eq!(
        restored.panes[0].frame,
        Some(Frame {
            x: DESK.0 - size.0,
            y: DESK.1 - size.1,
            w: size.0,
            h: size.1,
        })
    );
}

fn pane_of(desk: &Entity<Desk>, program: &str, cx: &TestAppContext) -> (usize, u64) {
    desk.read_with(cx, |desk, _| {
        let panes = &desk.get().panes;
        let at = panes.iter().position(|pane| pane.program == program);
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
    desk.read_with(cx, |desk, _| desk.leads_back())
}

#[gpui_kit::test]
fn back_walks_the_panes_and_places_in_the_order_they_were_visited(cx: &mut TestAppContext) {
    let desk = desk(cx);
    let chat = front(&desk, cx);
    let general = Navigation::Replace(b"general".to_vec());
    desk.update(cx, |desk, cx| desk.navigate(chat, general, cx));
    assert!(!leads_back(&desk, cx), "one pane on its first place");
    desk.update(cx, |desk, cx| desk.split("files", cx));
    let (files_at, files) = pane_of(&desk, "files", cx);
    desk.update(cx, |desk, cx| desk.focus(files_at, cx));
    assert_eq!(front(&desk, cx), files);
    assert!(leads_back(&desk, cx));
    let (chat_at, _) = pane_of(&desk, "chat", cx);
    desk.update(cx, |desk, cx| desk.focus_for_link(chat_at, cx));
    let linked = Navigation::Visit(b"random/3".to_vec());
    desk.update(cx, |desk, cx| desk.navigate(chat, linked, cx));
    desk.update(cx, |desk, cx| desk.back(cx));
    assert_eq!(front(&desk, cx), files);
    desk.update(cx, |desk, cx| desk.back(cx));
    assert_eq!(front(&desk, cx), chat);
    assert!(!leads_back(&desk, cx));
    desk.update(cx, |desk, cx| desk.back(cx));
    assert_eq!(front(&desk, cx), chat, "the last visit stays");
}

#[gpui_kit::test]
fn forward_leads_through_the_panes_and_places_back_came_from(cx: &mut TestAppContext) {
    let desk = desk(cx);
    let chat = front(&desk, cx);
    let general = Navigation::Replace(b"general".to_vec());
    desk.update(cx, |desk, cx| desk.navigate(chat, general, cx));
    let thread = Navigation::Visit(b"general/3".to_vec());
    desk.update(cx, |desk, cx| desk.navigate(chat, thread, cx));
    desk.update(cx, |desk, cx| desk.split("files", cx));
    let files = front(&desk, cx);
    for is_before in [true, false] {
        desk.update(cx, |desk, cx| desk.back(cx));
        let stands = (front(&desk, cx), leads_back(&desk, cx));
        assert_eq!(stands, (chat, is_before));
    }
    for in_front in [chat, files, files] {
        desk.update(cx, |desk, cx| desk.forward(cx));
        assert_eq!(front(&desk, cx), in_front);
        assert!(leads_back(&desk, cx));
    }
    let (chat_at, _) = pane_of(&desk, "chat", cx);
    let left = desk.update(cx, |desk, cx| desk.take_out(chat_at, cx));
    let stands_at = left.and_then(|crossing| crossing.stands_at);
    assert_eq!(stands_at.as_deref(), Some(b"general/3".as_slice()));
}

#[gpui_kit::test]
fn a_pane_a_link_opened_is_one_visit_and_its_view_hears_one_is_before_it(cx: &mut TestAppContext) {
    let desk = desk(cx);
    let asking = front(&desk, cx);
    let page = Navigation::Replace(b"page/7".to_vec());
    desk.update(cx, |desk, cx| desk.navigate(asking, page, cx));
    let open = |in_front, cx: &mut TestAppContext| {
        desk.update(cx, |desk, cx| {
            desk.open_new("chat", None, Some(asking), in_front, Arrival::Link, cx)
        })
    };
    let behind = open(false, cx);
    let opened = open(true, cx);
    assert_eq!(front(&desk, cx), opened);
    let linked = Navigation::Visit(b"general/3".to_vec());
    desk.update(cx, |desk, cx| desk.navigate(opened, linked, cx));
    let before = desk.read_with(cx, |desk, _| {
        [asking, behind, opened].map(|seat| desk.before(seat))
    });
    assert_eq!(before, [false, false, true]);
    desk.update(cx, |desk, cx| desk.back(cx));
    assert_eq!(front(&desk, cx), asking);
    assert!(!leads_back(&desk, cx));
}

#[gpui_kit::test]
fn a_kept_pane_stands_where_its_view_lands_in_front_or_behind(cx: &mut TestAppContext) {
    let desk = desk_on(&Network::new(), cx);
    desk.update(cx, |desk, cx| desk.resize(DESK, cx));
    let [mut pages, mut chat] = [Pane::new("pages"), Pane::new("chat")];
    pages.showing = Some("7".to_owned());
    chat.showing = Some("general".to_owned());
    let kept = Layout::restored(vec![pages, chat], 1, false, Some(DESK));
    desk.update(cx, |desk, cx| desk.take_up(kept, cx));
    let (_, chat) = pane_of(&desk, "chat", cx);
    let (pages_at, pages) = pane_of(&desk, "pages", cx);
    assert_eq!(front(&desk, cx), chat);
    let general = Navigation::Visit(b"general".to_vec());
    desk.update(cx, |desk, cx| desk.navigate(chat, general, cx));
    assert!(!leads_back(&desk, cx), "nobody was at its root");
    desk.update(cx, |desk, cx| desk.focus(pages_at, cx));
    let page = Navigation::Visit(b"7".to_vec());
    desk.update(cx, |desk, cx| desk.navigate(pages, page, cx));
    desk.update(cx, |desk, cx| desk.back(cx));
    assert_eq!(front(&desk, cx), chat, "one press, one Back");
    assert!(!leads_back(&desk, cx));
}

#[gpui_kit::test]
fn a_pane_moved_to_another_window_is_gone_back_to_where_it_stood(cx: &mut TestAppContext) {
    let (console, apart) = (desk(cx), desk_on(&Network::new(), cx));
    let chat = front(&console, cx);
    let general = Navigation::Replace(b"general".to_vec());
    console.update(cx, |desk, cx| desk.navigate(chat, general, cx));
    let crossing = console.update(cx, |desk, cx| desk.take_out(0, cx));
    let crossing = crossing.expect("the pane");
    apart.update(cx, |desk, cx| desk.take_in(crossing, cx));
    assert!(!leads_back(&apart, cx));
    let linked = Navigation::Visit(b"random/3".to_vec());
    apart.update(cx, |desk, cx| desk.navigate(chat, linked, cx));
    apart.update(cx, |desk, cx| desk.back(cx));
    assert!(!leads_back(&apart, cx));
    let crossing = apart.update(cx, |desk, cx| desk.take_out(0, cx));
    let stands_at = crossing.and_then(|crossing| crossing.stands_at);
    assert_eq!(stands_at.as_deref(), Some(b"general".as_slice()));
}

#[gpui_kit::test]
fn a_pane_that_closed_is_not_gone_back_to(cx: &mut TestAppContext) {
    let desk = desk(cx);
    desk.update(cx, |desk, cx| desk.split("files", cx));
    let (files_at, files) = pane_of(&desk, "files", cx);
    desk.update(cx, |desk, cx| desk.focus(files_at, cx));
    assert!(leads_back(&desk, cx));
    let (chat_at, _) = pane_of(&desk, "chat", cx);
    desk.update(cx, |desk, cx| _ = desk.close(chat_at, cx));
    assert_eq!(front(&desk, cx), files);
    assert!(!leads_back(&desk, cx));
}
