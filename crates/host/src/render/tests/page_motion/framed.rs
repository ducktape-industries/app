//! What a page frames while the page moves: it goes with its page, drawn in one tree at a time, and
//! hands the keys back as it goes.
use super::*;
use crate::runtime::{Framed, Seat};

struct Room {
    tree: Entity<ViewTree>,
    talk: Entity<ViewTree>,
    seat: gpui_kit::WeakEntity<Seat>,
    native: gpui_kit::VisualTestContext,
}

fn room() -> wire::Node {
    let talk = wire::Node::Embed {
        id: named_id("frame"),
        link: "test:talk".into(),
        style: crate::render::test_style(sized_style(Some(fill()), Some(fill()))),
        shares_layer: false,
        given: Vec::new(),
        on_ask: None,
        on_stopped: None,
        flows: false,
        body: false,
        retired_lend: false,
        fits: false,
    };
    page_of("room", 1, vec![talk])
}

fn details_over_the_room() -> wire::Node {
    let page = |view: wire::Node| view.children()[0].clone();
    let covered = wire::Node::Container(view_wire::ContainerNode {
        id: None,
        style: crate::render::test_style(div().hidden().style().clone()),
        interactivity: Default::default(),
        children: vec![page(room())],
    });
    container_with_style(
        "view",
        sized_style(Some(fill()), Some(fill())),
        [page(super::page("details", 2)), covered],
    )
}

fn frames_of(seat: Entity<Seat>) -> HashMap<AuthoredPath, Framed> {
    let path = vec![named_id("view"), named_id("room"), named_id("frame")];
    HashMap::from([(path, Framed::Seated(seat))])
}

impl Room {
    fn opened(cx: &mut gpui_kit::TestAppContext, program: &'static str) -> Self {
        crate::contract::testing::touch_first_for_test(true);
        let network = crate::runtime::Network::new();
        let mut words = container_with_style("talk", div().size_full().style().clone(), []);
        if let wire::Node::Container(view_wire::ContainerNode { interactivity, .. }) = &mut words {
            interactivity.get_or_insert_default().focus_handle = Some(1);
        }
        crate::runtime::seat_drawing_for_test(&network, program, 0, words);
        let (tree, mut native) = open(cx, page("rooms", 0));
        let seat = native.new(|cx| Seat::on(network.clone(), program, 1 << 47, cx));
        native.update(|window, cx| {
            let handle = window.window_handle();
            seat.update(cx, |seat, cx| {
                seat.place(handle, Some((WIDTH, 844.)), true, cx)
            })
        });
        native.run_until_parked();
        let talk = (native.update(|_, cx| seat.read(cx).tree())).expect("the framed tree");
        let mut room = Self {
            seat: seat.downgrade(),
            tree,
            talk,
            native,
        };
        room.shows(self::room(), frames_of(seat));
        room.lands();
        assert_eq!(left(&mut room.native, "talk"), 0.);
        room
    }

    fn shows(&mut self, root: wire::Node, frames: HashMap<AuthoredPath, Framed>) {
        self.tree.update(&mut self.native, |tree, cx| {
            tree.replace(root, &[], cx);
            tree.set_frames(frames, cx);
        });
        self.native.update(crate::render::draw_frame);
    }

    fn turns_to(&mut self, root: wire::Node) {
        let seat = self.seat.upgrade().expect("the seat is held");
        self.shows(root, frames_of(seat));
    }

    fn lands(&mut self) {
        let whole = crate::motion::idiom().push.duration;
        later(&self.tree, &mut self.native, whole);
        assert!(!moving(&self.tree, &self.native));
    }

    fn goes_with_the_room(&mut self, what: &str) -> f32 {
        let before = self.talk.read_with(&self.native, |talk, _| talk.renders);
        self.native.update(crate::render::refresh_and_draw);
        let after = self.talk.read_with(&self.native, |talk, _| talk.renders);
        assert_eq!(after - before, 1, "{what}: one tree draws it");
        let (talk, room) = (
            left(&mut self.native, "talk"),
            left(&mut self.native, "room"),
        );
        assert_eq!(talk, room, "{what}");
        room
    }
}

#[gpui_kit::test]
fn what_a_page_frames_goes_with_it_and_is_there_as_it_comes_back(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut room = Room::opened(cx, "page-frames-turned");
    room.turns_to(details_over_the_room());
    assert_eq!(room.goes_with_the_room("as details open over it"), 0.);
    later(&room.tree, &mut room.native, Duration::from_millis(100));
    let under = room.goes_with_the_room("on its way");
    assert!((-WIDTH * 0.3..0.).contains(&under), "{under}");
    room.lands();
    assert!(!drawn(&mut room.native, "talk"), "details cover it");

    room.turns_to(self::room());
    let under = room.goes_with_the_room("as it comes back");
    assert!((-WIDTH * 0.3..0.).contains(&under), "{under}");
    room.lands();
    assert_eq!(room.goes_with_the_room("back"), 0.);
    crate::contract::testing::touch_first_for_test(false);
}

#[gpui_kit::test]
fn a_finger_uncovers_what_the_page_under_it_frames(cx: &mut gpui_kit::TestAppContext) {
    let mut room = Room::opened(cx, "page-frames-dragged");
    room.turns_to(details_over_the_room());
    room.lands();
    let under = -WIDTH * 0.3 * 0.75;
    assert!(drag(&room.tree, &mut room.native, 0.25));
    near(
        room.goes_with_the_room("under the finger"),
        under,
        "the page",
    );

    let_go_short(&room.tree, &mut room.native);
    near(room.goes_with_the_room("let go short"), under, "the page");
    room.lands();
    assert!(!drawn(&mut room.native, "talk"), "covered again");

    assert!(drag(&room.tree, &mut room.native, 0.25));
    room.tree
        .update(&mut room.native, |tree, _| tree.back_heard());
    room.turns_to(self::room());
    near(
        room.goes_with_the_room("let go as a back"),
        under,
        "the page",
    );
    room.lands();
    assert_eq!(room.goes_with_the_room("back"), 0.);
    crate::contract::testing::touch_first_for_test(false);
}

#[gpui_kit::test]
fn a_page_that_leaves_for_good_keeps_what_it_framed_until_it_is_gone(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut room = Room::opened(cx, "page-frames-left");
    room.shows(page("rooms", 0), HashMap::new());
    later(&room.tree, &mut room.native, Duration::from_millis(100));
    let over = room.goes_with_the_room("as it slides off");
    assert!(0. < over && over < WIDTH, "{over}");
    room.lands();
    assert!(!drawn(&mut room.native, "talk"));
    assert!(room.seat.upgrade().is_none(), "nothing holds its seat");
    crate::contract::testing::touch_first_for_test(false);
}

#[gpui_kit::test]
fn a_page_that_goes_holds_the_keys_no_longer(cx: &mut gpui_kit::TestAppContext) {
    let mut room = Room::opened(cx, "page-frames-keys");
    let words = (room.talk).read_with(&room.native, |talk, _| talk.view_focus_targets[&1].clone());
    room.native.update(|window, cx| {
        words.focus(window, cx);
        crate::render::draw_frame(window, cx);
    });
    let focused = |native: &mut gpui_kit::VisualTestContext| {
        native.update(|window, cx| window.focused(cx).is_some())
    };
    assert!(focused(&mut room.native), "the room has the keys");
    room.turns_to(details_over_the_room());
    assert!(!focused(&mut room.native));
    crate::contract::testing::touch_first_for_test(false);
}
