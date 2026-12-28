//! A row a list is asked to show comes into sight through every scroller around the list: the reply a
//! notice names, in a thread that stands in a box of its own below its message, among a room's rows.
use super::follow::shown;
use super::variable_list::filed_where_it_stands;
use super::*;
use crate::runtime::Reveal;

const PANE: f32 = 400.;
const ROW: f32 = 40.;
const FIELD: f32 = 60.;

/// A room that has a message with replies, and how tall the box they stand in may be.
#[derive(Clone, Copy)]
struct Talk {
    over: usize,
    message: f32,
    under: usize,
    replies: usize,
    tallest: f32,
    follows_its_tail: bool,
}

const TALK: Talk = Talk {
    over: 8,
    message: ROW,
    under: 6,
    replies: 10,
    tallest: 240.,
    follows_its_tail: false,
};

fn boxed(key: &str, height: f32) -> wire::Node {
    let style = div().w_full().flex_none().h(px(height)).style().clone();
    container_with_style(key, style, [])
}

fn rows(key: &str, count: usize) -> impl Iterator<Item = wire::Node> {
    (0..count).map(move |at| boxed(&format!("{key}-{at}"), ROW))
}

fn list(key: &str, rows: Vec<wire::Node>) -> wire::Node {
    wire::Node::List {
        id: named_id(key),
        path: Vec::new(),
        item_count: rows.len(),
        alignment: wire::ListAlignment::Top,
        overdraw: 0.,
        sizing: wire::ListSizingBehavior::Auto,
        following_tail: false,
        revision: 0,
        commands: Vec::new(),
        request_handler: 41,
        scroll_handler: None,
        range_start: 0,
        style: crate::render::test_style(div().size_full().style().clone()),
        interactivity: Default::default(),
        children: rows,
    }
}

impl Talk {
    fn thread_over_its_field(self, told: Vec<wire::ListCommand>) -> wire::Node {
        let mut replies = list("replies", rows("reply", self.replies).collect());
        if let wire::Node::List {
            sizing,
            style,
            revision,
            commands,
            ..
        } = &mut replies
        {
            let shrinks = div().w_full().flex_initial().min_h(px(0.)).style().clone();
            *sizing = wire::ListSizingBehavior::Infer;
            *style = crate::render::test_style(shrinks);
            *revision = 1;
            *commands = told;
        }
        let around = div().w_full().flex().flex_col();
        let mut around = around.max_h(px(self.tallest)).style().clone();
        around.overflow.y = Some(gpui_kit::Overflow::Scroll);
        container_with_style("thread", around, [replies, boxed("field", FIELD)])
    }

    fn room(self, thread: Option<wire::Node>) -> wire::Node {
        let message = boxed("message", self.message);
        let column = div().w_full().flex().flex_col().style().clone();
        let with_its_thread = [message].into_iter().chain(thread);
        let message = container_with_style("message-row", column, with_its_thread);
        let all = rows("over", self.over)
            .chain([message])
            .chain(rows("under", self.under));
        let mut room = list("room", all.collect());
        if let wire::Node::List {
            alignment,
            following_tail,
            ..
        } = &mut room
        {
            *following_tail = self.follows_its_tail;
            *alignment = match self.follows_its_tail {
                true => wire::ListAlignment::Bottom,
                false => wire::ListAlignment::Top,
            };
        }
        filed_where_it_stands(room)
    }
}

struct Pane {
    tree: Entity<ViewTree>,
    native: gpui_kit::VisualTestContext,
}

impl Pane {
    fn of(root: wire::Node, cx: &mut gpui_kit::TestAppContext) -> Self {
        cx.update(gpui_kit::init);
        let window = cx.open_window(size(px(300.), px(PANE)), |_, cx| {
            Seat(cx.new(|_| ViewTree::new(root)))
        });
        let seat = window.root(cx).unwrap();
        let tree = seat.read_with(cx, |seat, _| seat.0.clone());
        let native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
        let mut pane = Self { tree, native };
        pane.settles();
        pane
    }

    fn settles(&mut self) {
        for _ in 0..8 {
            self.native.update(|window, cx| {
                crate::render::draw_frame(window, cx);
                window.simulate_next_frame(cx);
            });
            self.native.run_until_parked();
        }
    }

    fn top_and_foot_of(&mut self, key: &str) -> (f32, f32) {
        let id = crate::render::view_id(key);
        let bounds = self.native.update(|window, _| window.find(id).bounds());
        (f32::from(bounds.top()), f32::from(bounds.bottom()))
    }

    fn asks_its_embedder(&mut self) -> Rc<RefCell<Vec<Reveal>>> {
        let asked = Rc::<RefCell<Vec<Reveal>>>::default();
        let heard = asked.clone();
        let tree = self.tree.clone();
        self.native.update(|_, cx| {
            let hears = move |_, reveal: &Reveal, _: &mut App| heard.borrow_mut().push(*reveal);
            cx.subscribe(&tree, hears).detach();
        });
        asked
    }
}

fn lands_on(reply: usize) -> Vec<wire::ListCommand> {
    let top = wire::ListOffset {
        item_ix: reply,
        offset_in_item: 0.,
    };
    vec![
        wire::ListCommand::ScrollTo(top),
        wire::ListCommand::ScrollToRevealItem(reply),
    ]
}

fn opened(talk: Talk, told: Vec<wire::ListCommand>, cx: &mut gpui_kit::TestAppContext) -> Pane {
    let thread = talk.thread_over_its_field(told);
    turned_into(talk.room(None), talk.room(Some(thread)), cx)
}

fn turned_into(from: wire::Node, to: wire::Node, cx: &mut gpui_kit::TestAppContext) -> Pane {
    let mut pane = Pane::of(from, cx);
    let Pane { tree, native } = &mut pane;
    shown(tree, native, to);
    pane.settles();
    pane
}

fn in_a_page(room: wire::Node) -> wire::Node {
    let half_a_pane = div().w_full().flex_none().h(px(PANE / 2.)).style().clone();
    let room = container_with_style("half-a-pane", half_a_pane, [room]);
    let mut page = div().size_full().flex().flex_col().style().clone();
    page.overflow.y = Some(gpui_kit::Overflow::Scroll);
    let around = [boxed("page-over", 300.), room, boxed("page-under", 300.)];
    filed_where_it_stands(container_with_style("page", page, around))
}

#[gpui_kit::test]
fn a_reply_that_opens_below_the_pane_comes_up_with_its_box(cx: &mut gpui_kit::TestAppContext) {
    let mut pane = opened(TALK, lands_on(9), cx);
    assert_eq!(pane.top_and_foot_of("field"), (340., PANE), "the whole box");
    assert_eq!(pane.top_and_foot_of("reply-9"), (300., 340.));
    assert_eq!(
        pane.top_and_foot_of("message"),
        (120., 160.),
        "over its replies"
    );
}

#[gpui_kit::test]
fn a_reply_below_a_message_taller_than_the_pane_is_shown(cx: &mut gpui_kit::TestAppContext) {
    for over in [0, 8] {
        let tall = Talk {
            over,
            message: 900.,
            ..TALK
        };
        let mut pane = opened(tall, lands_on(9), cx);
        assert_eq!(
            pane.top_and_foot_of("reply-9"),
            (300., 340.),
            "{over} rows over it"
        );
    }
}

#[gpui_kit::test]
fn a_thread_short_enough_to_scroll_nothing_comes_up_all_the_same(
    cx: &mut gpui_kit::TestAppContext,
) {
    let short = Talk { replies: 2, ..TALK };
    let mut pane = opened(short, lands_on(1), cx);
    assert_eq!(pane.top_and_foot_of("reply-1"), (300., 340.));
    assert_eq!(pane.top_and_foot_of("message"), (220., 260.));
}

#[gpui_kit::test]
fn of_a_box_taller_than_the_pane_the_reply_alone_is_shown(cx: &mut gpui_kit::TestAppContext) {
    let dragged = Talk {
        over: 2,
        replies: 30,
        tallest: 600.,
        ..TALK
    };
    let mut pane = opened(dragged, lands_on(28), cx);
    assert_eq!(pane.top_and_foot_of("reply-28"), (360., PANE));
}

#[gpui_kit::test]
fn a_reply_a_room_pushed_up_as_it_follows_its_tail_comes_back_down(
    cx: &mut gpui_kit::TestAppContext,
) {
    let followed = Talk {
        under: 8,
        follows_its_tail: true,
        ..TALK
    };
    let mut pane = opened(followed, lands_on(9), cx);
    assert_eq!(pane.top_and_foot_of("reply-9"), (140., 180.));
    assert_eq!(pane.top_and_foot_of("field"), (180., 240.));
}

#[gpui_kit::test]
fn what_holds_a_list_that_goes_to_its_end_for_the_reply_goes_along_by_where_that_end_is(
    cx: &mut gpui_kit::TestAppContext,
) {
    let last = Talk {
        over: 4,
        under: 0,
        replies: 2,
        ..TALK
    };
    let thread = last.thread_over_its_field(lands_on(1));
    let before = in_a_page(last.room(None));
    let mut pane = turned_into(before, in_a_page(last.room(Some(thread))), cx);
    assert_eq!(pane.top_and_foot_of("field"), (340., PANE));
    assert_eq!(pane.top_and_foot_of("reply-1"), (300., 340.));
    assert_eq!(pane.top_and_foot_of("message"), (220., 260.));
}

#[gpui_kit::test]
fn nothing_moves_for_a_reply_in_sight(cx: &mut gpui_kit::TestAppContext) {
    let seen = Talk {
        over: 5,
        replies: 10,
        ..TALK
    };
    let mut pane = opened(seen, lands_on(0), cx);
    assert_eq!(pane.top_and_foot_of("message"), (200., 240.));
    assert_eq!(
        pane.top_and_foot_of("reply-0"),
        (240., 280.),
        "though its box is cut"
    );
}

#[gpui_kit::test]
fn a_list_that_goes_to_its_own_end_moves_nothing_around_it(cx: &mut gpui_kit::TestAppContext) {
    let mut pane = opened(TALK, vec![wire::ListCommand::ScrollToEnd], cx);
    assert_eq!(pane.top_and_foot_of("message"), (320., 360.));
}

#[gpui_kit::test]
fn a_view_asks_what_holds_it_only_where_it_scrolls_along(cx: &mut gpui_kit::TestAppContext) {
    for flows in [false, true] {
        let mut pane = Pane::of(TALK.room(None), cx);
        pane.tree
            .update(&mut pane.native, |tree, _| tree.set_flows(flows));
        let asked = pane.asks_its_embedder();
        let Pane { tree, native } = &mut pane;
        shown(
            tree,
            native,
            TALK.room(Some(TALK.thread_over_its_field(lands_on(9)))),
        );
        pane.settles();
        let row = Reveal::Row {
            top: 300.,
            bottom: 340.,
        };
        let wants = Vec::from_iter(flows.then_some(row));
        assert_eq!(*asked.borrow(), wants, "flows: {flows}");
    }
}

#[gpui_kit::test]
fn a_list_in_a_menu_moves_nothing_under_the_menu(cx: &mut gpui_kit::TestAppContext) {
    let menu = |told| wire::Node::Deferred {
        priority: 1,
        content: Box::new(TALK.thread_over_its_field(told)),
    };
    let mut pane = Pane::of(TALK.room(None), cx);
    let Pane { tree, native } = &mut pane;
    shown(tree, native, TALK.room(Some(menu(lands_on(9)))));
    pane.settles();
    assert_eq!(pane.top_and_foot_of("message"), (320., 360.));
}
