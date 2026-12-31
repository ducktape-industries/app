use super::*;
use crate::runtime::{Framed, Seat};
use gpui_kit::base::input::TextareaState;
use gpui_kit::{EntityInputHandler as _, KeyBinding, VisualTestContext};

gpui_kit::actions!(embedded_keys_test, [Bound]);

const GRID: u32 = 1;

fn framing(mut style: Div) -> wire::Node {
    container_with_style(
        "root",
        div().size_full().style().clone(),
        [wire::Node::Embed {
            id: named_id("frame"),
            link: "test:frames-render".into(),
            style: crate::render::test_style(style.style().clone()),
            shares_layer: false,
            given: Vec::new(),
            on_ask: None,
            on_stopped: None,
            flows: false,
            body: false,
            retired_lend: false,
            fits: false,
        }],
    )
}

fn path() -> AuthoredPath {
    vec![named_id("root"), named_id("frame")]
}

pub(super) fn told(
    tree: &Entity<ViewTree>,
    cx: &mut gpui_kit::TestAppContext,
) -> (Rc<RefCell<Vec<FramePlaced>>>, Subscription) {
    let placed = Rc::new(RefCell::new(Vec::new()));
    let seen = placed.clone();
    let subscription = cx.update(|cx| {
        cx.subscribe(tree, move |_, event: &FramePlaced, _| {
            seen.borrow_mut().push(event.clone())
        })
    });
    (placed, subscription)
}

#[gpui_kit::test]
fn a_seated_frame_is_told_its_body_and_told_when_no_draw_reaches_it(
    cx: &mut gpui_kit::TestAppContext,
) {
    let network = crate::runtime::Network::new();
    cx.update(gpui_kit::init);
    let framed = framing(div().w_full().max_h(px(120.)));
    let empty = container("root", []);
    let window = cx.open_window(size(px(300.), px(400.)), |_, _| ViewTree::new(framed));
    let tree = window.root(cx).unwrap();
    let seat = cx.new(|cx| crate::runtime::Seat::on(network.clone(), "frames-render", 1 << 41, cx));
    let (placed, _told) = told(&tree, cx);
    tree.update(cx, |tree, cx| {
        tree.set_frames(HashMap::from([(path(), Framed::Seated(seat))]), cx)
    });
    cx.update_window(window.into(), |_, window, cx| window.draw(cx).clear(cx))
        .unwrap();
    cx.run_until_parked();
    let seen = |placed: &FramePlaced| (placed.path.clone(), placed.body, placed.visible);
    assert_eq!(
        placed.borrow().iter().map(seen).collect::<Vec<_>>(),
        [(path(), (300., 120.), true)],
        "the frame lays out in its box's width and its cap"
    );
    tree.update(cx, |tree, cx| {
        tree.replace(empty, &[], cx);
    });
    cx.update_window(window.into(), |_, window, cx| window.draw(cx).clear(cx))
        .unwrap();
    cx.run_until_parked();
    assert_eq!(
        placed.borrow().last().map(seen),
        Some((path(), (300., 120.), false)),
        "a frame the draw left out is out of sight"
    );
    tree.update(cx, |tree, cx| {
        tree.replace(framing(div().w_full().max_h(px(120.))), &[], cx);
        tree.set_frames(
            HashMap::from([(path(), Framed::Asleep { shows_load: false })]),
            cx,
        )
    });
    cx.update_window(window.into(), |_, window, cx| window.draw(cx).clear(cx))
        .unwrap();
    cx.run_until_parked();
    assert_eq!(
        placed.borrow().last().map(seen),
        Some((path(), (300., 120.), true)),
        "a frame asleep draws its box, measured as a seated one is"
    );
}

pub(super) fn typed_in(inner: &Entity<ViewTree>, native: &mut VisualTestContext) -> String {
    native.update(|window, cx| {
        crate::render::draw_frame(window, cx);
        let fields = &inner.read(cx).fields;
        let field = fields.values().next().expect("the framed field");
        field.value(cx)
    })
}

fn key(native: &mut VisualTestContext, key: &'static str) {
    native.update(|window, cx| {
        window.dispatch_keystroke(gpui_kit::Keystroke::parse(key).unwrap(), cx);
        crate::render::draw_frame(window, cx);
    });
    native.run_until_parked();
}

fn grid(mut node: wire::Node) -> wire::Node {
    if let wire::Node::Container(view_wire::ContainerNode { interactivity, .. }) = &mut node {
        let interactivity = interactivity.get_or_insert_default();
        interactivity.focus_handle = Some(1);
        interactivity.on_key_down = Some(GRID);
        interactivity.consumes_keys = vec!["e".into(), "delete".into()];
    }
    node
}

fn bound(cx: &mut gpui_kit::TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        cx.bind_keys([
            KeyBinding::new("e", Bound, None),
            KeyBinding::new("delete", Bound, None),
        ]);
    });
}

fn heard(events: &RefCell<Vec<wire::Event>>) -> usize {
    (events.borrow().iter())
        .filter(|event| matches!(event, wire::Event::KeyDown { handler: GRID, .. }))
        .count()
}

fn composer(
    tree: &Entity<ViewTree>,
    at: AuthoredPath,
    native: &mut VisualTestContext,
) -> Entity<TextareaState> {
    let state = native.update(|_, cx| {
        let field = &tree.read(cx).fields[&at];
        let crate::render::inputs::Engine::Area(state) = field.engine.clone() else {
            unreachable!()
        };
        state
    });
    native.update(|window, cx| {
        state.update(cx, |state, cx| state.focus(window, cx));
        crate::render::draw_frame(window, cx);
    });
    state
}

fn compose(state: &Entity<TextareaState>, native: &mut VisualTestContext, jamo: &str) {
    native.update(|window, cx| {
        state.update(cx, |state, cx| {
            state.replace_and_mark_text_in_range(None, jamo, None, window, cx)
        })
    });
    native.run_until_parked();
}

fn framed_composer(
    network: &std::sync::Arc<crate::runtime::Network>,
    cx: &mut gpui_kit::TestAppContext,
    around: wire::Node,
    name: &'static str,
    seat: impl FnOnce(&mut gpui_kit::TestAppContext) -> Entity<Seat>,
) -> (Entity<ViewTree>, Entity<ViewTree>, VisualTestContext) {
    let doc = area("doc", None, "", div().w_full().h(px(80.)).style().clone());
    crate::runtime::seat_drawing_for_test(network, name, 0, doc);
    let window = cx.open_window(size(px(300.), px(400.)), |_, _| ViewTree::new(around));
    let tree = window.root(cx).unwrap();
    let seat = seat(cx);
    cx.update_window(window.into(), |_, window, cx| {
        let handle = window.window_handle();
        seat.update(cx, |seat, cx| {
            seat.place(handle, Some((300., 120.)), true, cx)
        })
    })
    .unwrap();
    cx.run_until_parked();
    tree.update(cx, |tree, cx| {
        tree.set_frames(HashMap::from([(path(), Framed::Seated(seat.clone()))]), cx)
    });
    let mut native = VisualTestContext::from_window(window.into(), cx);
    native.update(crate::render::draw_frame);
    let inner = native
        .update(|_, cx| seat.read(cx).tree())
        .expect("the framed tree");
    (tree, inner, native)
}

#[gpui_kit::test]
fn a_framed_composer_types_english_and_korean_and_the_grid_around_it_hears_none_of_it(
    cx: &mut gpui_kit::TestAppContext,
) {
    let network = crate::runtime::Network::new();
    bound(cx);
    let around = grid(framing(div().w_full().h(px(120.))));
    let (tree, inner, mut native) =
        framed_composer(&network, cx, around, "frames-keys-typed", |cx| {
            cx.new(|cx| Seat::on(network.clone(), "frames-keys-typed", 1 << 45, cx))
        });
    let (events, _subscription) = emitted(&tree, &mut native);
    let state = composer(&inner, vec![named_id("doc")], &mut native);
    key(&mut native, "e");
    assert_eq!(
        typed_in(&inner, &mut native),
        "e",
        "a key the grid consumes types in the framed composer"
    );
    compose(&state, &mut native, "ㅎ");
    key(&mut native, "k");
    assert_eq!(
        typed_in(&inner, &mut native),
        "ek",
        "a key while composing goes on to the platform's text input"
    );
    key(&mut native, "b");
    assert_eq!(
        typed_in(&inner, &mut native),
        "ekb",
        "back to plain keys once the composition ends"
    );
    compose(&state, &mut native, "ㄱ");
    key(&mut native, "r");
    assert_eq!(
        typed_in(&inner, &mut native),
        "ekbr",
        "and composing again after them"
    );
    key(&mut native, "left");
    key(&mut native, "delete");
    assert_eq!(
        typed_in(&inner, &mut native),
        "ekb",
        "a key the grid consumes and the composer binds is the composer's"
    );
    assert_eq!(
        heard(&events),
        0,
        "the grid around the frame hears none of it"
    );
}

#[gpui_kit::test]
fn a_field_inside_a_node_that_consumes_keys_types_them(cx: &mut gpui_kit::TestAppContext) {
    bound(cx);
    let doc = area("doc", None, "", div().w_full().h(px(80.)).style().clone());
    let around = grid(container_with_style(
        "root",
        div().size_full().style().clone(),
        [doc],
    ));
    let window = cx.open_window(size(px(300.), px(400.)), |_, _| ViewTree::new(around));
    let tree = window.root(cx).unwrap();
    let mut native = VisualTestContext::from_window(window.into(), cx);
    let (events, _subscription) = emitted(&tree, &mut native);
    native.update(crate::render::draw_frame);
    composer(&tree, vec![named_id("root"), named_id("doc")], &mut native);
    key(&mut native, "e");
    key(&mut native, "left");
    key(&mut native, "delete");
    key(&mut native, "x");
    assert_eq!(
        typed_in(&tree, &mut native),
        "x",
        "the focused field takes e and delete before the node around it"
    );
    assert_eq!(
        heard(&events),
        0,
        "the node around the field hears none of it"
    );
}

#[gpui_kit::test]
fn a_key_taken_only_at_rest_is_the_hosts_while_a_field_is_typed_in_even_one_in_a_frame(
    cx: &mut gpui_kit::TestAppContext,
) {
    let network = crate::runtime::Network::new();
    let bound = Rc::new(RefCell::new(0));
    let counted = bound.clone();
    cx.update(|cx| {
        gpui_kit::init(cx);
        cx.bind_keys([
            KeyBinding::new("ctrl-f8", Bound, None),
            KeyBinding::new("ctrl-f9", Bound, None),
        ]);
        cx.on_action(move |_: &Bound, _| *counted.borrow_mut() += 1);
    });
    let mut around = grid(framing(div().w_full().h(px(120.))));
    if let wire::Node::Container(view_wire::ContainerNode { interactivity, .. }) = &mut around {
        let interactivity = interactivity.get_or_insert_default();
        interactivity.consumes_keys = vec!["ctrl-f8".into()];
        interactivity.consumes_keys_at_rest = vec!["ctrl-f9".into()];
    }
    let (tree, inner, mut native) =
        framed_composer(&network, cx, around, "frames-keys-at-rest", |cx| {
            cx.new(|cx| Seat::on(network.clone(), "frames-keys-at-rest", 1 << 46, cx))
        });
    let (events, _subscription) = emitted(&tree, &mut native);
    let typing = || {
        let events = events.borrow();
        let heard = events.iter().filter_map(|event| match event {
            wire::Event::KeyDown {
                handler: GRID,
                event,
                ..
            } => Some(event.typing),
            _ => None,
        });
        heard.collect::<Vec<_>>()
    };
    composer(&inner, vec![named_id("doc")], &mut native);
    key(&mut native, "ctrl-f8");
    assert_eq!((typing(), *bound.borrow()), (vec![true], 0));
    key(&mut native, "ctrl-f9");
    assert_eq!((typing(), *bound.borrow()), (vec![true], 1));
    super::consumed_keys::focus(&tree, &["root"], &mut native);
    key(&mut native, "ctrl-f9");
    assert_eq!((typing(), *bound.borrow()), (vec![true, false], 1));
}

#[gpui_kit::test]
fn the_grid_around_a_frame_hears_its_keys_outside_the_frame_and_the_ones_nothing_in_it_takes(
    cx: &mut gpui_kit::TestAppContext,
) {
    let network = crate::runtime::Network::new();
    bound(cx);
    let around = grid(framing(div().w_full().h(px(120.))));
    let window = cx.open_window(size(px(300.), px(400.)), |_, _| ViewTree::new(around));
    let tree = window.root(cx).unwrap();
    let seat = cx.new(|cx| Seat::on(network.clone(), "frames-keys-around", 1 << 43, cx));
    tree.update(cx, |tree, cx| {
        tree.set_frames(HashMap::from([(path(), Framed::Seated(seat))]), cx)
    });
    let mut native = VisualTestContext::from_window(window.into(), cx);
    let (events, _subscription) = emitted(&tree, &mut native);
    native.update(crate::render::draw_frame);
    super::consumed_keys::focus(&tree, &["root"], &mut native);
    super::consumed_keys::press(&mut native, "e");
    native.run_until_parked();
    assert_eq!(heard(&events), 1, "the grid takes the key it consumes");
    native.simulate_click(point(px(20.), px(20.)), gpui_kit::Modifiers::none());
    native.run_until_parked();
    let in_the_frame = native.update(|window, cx| {
        let grid = &tree.read(cx).view_focus_targets[&1];
        window.focused(cx).is_some() && !grid.is_focused(window)
    });
    assert!(in_the_frame, "the press moved the keys into the frame");
    super::consumed_keys::press(&mut native, "e");
    native.run_until_parked();
    assert_eq!(
        heard(&events),
        2,
        "the grid takes it from inside a frame that does not"
    );
    super::consumed_keys::press(&mut native, "x");
    native.run_until_parked();
    assert_eq!(
        heard(&events),
        3,
        "a key nothing in the frame takes goes on up to the grid"
    );
}

#[gpui_kit::test]
fn a_key_held_as_the_keys_move_into_a_frame_comes_up_to_the_view_around_it(
    cx: &mut gpui_kit::TestAppContext,
) {
    let network = crate::runtime::Network::new();
    cx.update(gpui_kit::init);
    let mut framed = framing(div().w_full().h(px(120.)));
    if let wire::Node::Container(view_wire::ContainerNode { interactivity, .. }) = &mut framed {
        let interactivity = interactivity.get_or_insert_default();
        interactivity.on_key_down = Some(1);
        interactivity.on_key_up = Some(2);
    }
    let window = cx.open_window(size(px(300.), px(400.)), |_, _| ViewTree::new(framed));
    let tree = window.root(cx).unwrap();
    let seat = cx.new(|cx| Seat::on(network.clone(), "frames-render-held", 1 << 46, cx));
    tree.update(cx, |tree, cx| {
        tree.set_frames(HashMap::from([(path(), Framed::Seated(seat))]), cx)
    });
    let mut native = VisualTestContext::from_window(window.into(), cx);
    let (events, _subscription) = emitted(&tree, &mut native);
    native.update(|window, _| window.activate_window());
    native.run_until_parked();
    native.update(crate::render::draw_frame);
    super::consumed_keys::focus(&tree, &["root"], &mut native);
    super::consumed_keys::press(&mut native, "a");
    native.simulate_click(point(px(20.), px(20.)), gpui_kit::Modifiers::none());
    native.run_until_parked();
    native.update(|window, cx| {
        let up = gpui_kit::KeyUpEvent {
            keystroke: gpui_kit::Keystroke::parse("a").unwrap(),
        };
        window.dispatch_event(gpui_kit::PlatformInput::KeyUp(up), cx);
        crate::render::draw_frame(window, cx);
    });
    native.run_until_parked();
    let came_up = (events.borrow().iter())
        .filter(|event| matches!(event, wire::Event::KeyUp { handler: 2, .. }))
        .count();
    assert_eq!(
        came_up, 1,
        "the key the view heard go down comes up to it once, from inside the frame"
    );
}

#[gpui_kit::test]
fn a_card_frame_is_never_placed_and_a_press_in_a_seated_frame_takes_the_keys(
    cx: &mut gpui_kit::TestAppContext,
) {
    let network = crate::runtime::Network::new();
    cx.update(gpui_kit::init);
    let framed = framing(div().w_full().h(px(120.)));
    let window = cx.open_window(size(px(300.), px(400.)), |_, _| ViewTree::new(framed));
    let tree = window.root(cx).unwrap();
    let (placed, _told) = told(&tree, cx);
    tree.update(cx, |tree, cx| {
        let card = Framed::Card("https://example.com/page".into());
        tree.set_frames(HashMap::from([(path(), card)]), cx)
    });
    cx.update_window(window.into(), |_, window, cx| window.draw(cx).clear(cx))
        .unwrap();
    cx.run_until_parked();
    assert!(placed.borrow().is_empty(), "a card holds no seat to place");
    let seat =
        cx.new(|cx| crate::runtime::Seat::on(network.clone(), "frames-render-keys", 1 << 42, cx));
    tree.update(cx, |tree, cx| {
        tree.set_frames(HashMap::from([(path(), Framed::Seated(seat))]), cx)
    });
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    native.update(|window, cx| window.draw(cx).clear(cx));
    native.run_until_parked();
    let focused = |native: &mut gpui_kit::VisualTestContext| {
        native.update(|window, cx| window.focused(cx).is_some())
    };
    assert!(
        !focused(&mut native),
        "nothing holds the keys before the press"
    );
    native.simulate_click(point(px(20.), px(20.)), gpui_kit::Modifiers::none());
    native.run_until_parked();
    assert!(
        focused(&mut native),
        "a press inside the frame moves the keys into it"
    );
}

#[gpui_kit::test]
fn a_frame_narrower_than_its_views_window_minimum_places_its_seat_at_the_frames_width(
    cx: &mut gpui_kit::TestAppContext,
) {
    let network = crate::runtime::Network::new();
    cx.update(gpui_kit::init);
    crate::runtime::seat_for_test(&network, "frames-render-wide", 560);
    let framed = framing(div().w_full().max_h(px(120.)));
    let window = cx.open_window(size(px(300.), px(400.)), |_, _| ViewTree::new(framed));
    let tree = window.root(cx).unwrap();
    let seat =
        cx.new(|cx| crate::runtime::Seat::on(network.clone(), "frames-render-wide", 1 << 44, cx));
    cx.update_window(window.into(), |_, window, cx| {
        let handle = window.window_handle();
        seat.update(cx, |seat, cx| {
            seat.place(handle, Some((300., 120.)), true, cx)
        })
    })
    .unwrap();
    cx.run_until_parked();
    let (placed, _told) = told(&tree, cx);
    tree.update(cx, |tree, cx| {
        tree.set_frames(HashMap::from([(path(), Framed::Seated(seat))]), cx)
    });
    cx.update_window(window.into(), |_, window, cx| window.draw(cx).clear(cx))
        .unwrap();
    cx.run_until_parked();
    assert_eq!(
        placed.borrow().last().map(|placed| placed.body),
        Some((300., 120.)),
        "a frame places its seat at its own width: the view's minimum is a window's"
    );
}

const PLACE_ROWS: u64 = 20;

fn chat_place(cap: f32) -> wire::Node {
    let rows: Vec<wire::Node> = (0..PLACE_ROWS)
        .map(|key| {
            let style = gpui_kit::StyleRefinement::default().h(px(40.)).w_full();
            wire::Node::Container(view_wire::ContainerNode {
                id: Some(wire::ElementIdWire::Integer(key)),
                style: crate::render::test_style(style),
                interactivity: Default::default(),
                children: vec![],
            })
        })
        .collect();
    let list = wire::Node::List {
        id: named_id("messages"),
        path: vec![named_id("pane"), named_id("place"), named_id("messages")],
        item_count: rows.len(),
        alignment: wire::ListAlignment::Bottom,
        overdraw: 32.,
        sizing: wire::ListSizingBehavior::Infer,
        following_tail: true,
        revision: 0,
        commands: Vec::new(),
        request_handler: 41,
        scroll_handler: Some(42),
        range_start: 0,
        style: crate::render::test_style(
            gpui_kit::StyleRefinement::default().w_full().max_h(px(cap)),
        ),
        interactivity: Default::default(),
        children: rows,
    };
    wire::Node::Sensor {
        id: named_id("pane"),
        on_bounds: Some(7),
        style: crate::render::test_style(gpui_kit::StyleRefinement::default().w_full()),
        child: Box::new(container_with_style(
            "place",
            div().w_full().flex().flex_col().style().clone(),
            [list],
        )),
    }
}

pub(super) fn page_with_frame(top: f32, below: f32) -> wire::Node {
    container_with_style(
        "root",
        {
            let mut page = div().size_full().flex().flex_col();
            page.style().overflow.y = Some(gpui_kit::Overflow::Scroll);
            page.style().clone()
        },
        [
            container_with_style(
                "above",
                div().w_full().flex_none().h(px(top)).style().clone(),
                [],
            ),
            wire::Node::Embed {
                id: named_id("frame"),
                link: "test:frames-render".into(),
                style: crate::render::test_style(
                    div().w_full().flex_none().max_h(px(240.)).style().clone(),
                ),
                shares_layer: false,
                given: Vec::new(),
                on_ask: None,
                on_stopped: None,
                flows: false,
                body: false,
                retired_lend: false,
                fits: false,
            },
            container_with_style(
                "below",
                div().w_full().flex_none().h(px(below)).style().clone(),
                [],
            ),
        ],
    )
}

fn framed_place(
    network: &std::sync::Arc<crate::runtime::Network>,
    cx: &mut gpui_kit::TestAppContext,
    name: &'static str,
    top: f32,
    below: f32,
) -> (Entity<ViewTree>, Entity<ViewTree>, VisualTestContext) {
    framed(network, cx, name, chat_place(160.), top, below)
}

fn framed(
    network: &std::sync::Arc<crate::runtime::Network>,
    cx: &mut gpui_kit::TestAppContext,
    name: &'static str,
    drawing: wire::Node,
    top: f32,
    below: f32,
) -> (Entity<ViewTree>, Entity<ViewTree>, VisualTestContext) {
    framed_in(network, cx, name, drawing, page_with_frame(top, below))
}

pub(super) fn framed_in(
    network: &std::sync::Arc<crate::runtime::Network>,
    cx: &mut gpui_kit::TestAppContext,
    name: &'static str,
    drawing: wire::Node,
    around: wire::Node,
) -> (Entity<ViewTree>, Entity<ViewTree>, VisualTestContext) {
    cx.update(gpui_kit::init);
    crate::runtime::seat_drawing_for_test(network, name, 0, drawing);
    let window = cx.open_window(size(px(300.), px(500.)), |_, _| ViewTree::new(around));
    let tree = window.root(cx).unwrap();
    let seat = cx.new(|cx| Seat::on(network.clone(), name, 1 << 46, cx));
    cx.update_window(window.into(), |_, window, cx| {
        let handle = window.window_handle();
        seat.update(cx, |seat, cx| {
            seat.place(handle, Some((300., 240.)), true, cx)
        })
    })
    .unwrap();
    cx.run_until_parked();
    tree.update(cx, |tree, cx| {
        tree.set_frames(HashMap::from([(path(), Framed::Seated(seat.clone()))]), cx)
    });
    let mut native = VisualTestContext::from_window(window.into(), cx);
    native.update(|window, cx| {
        crate::render::draw_frame(window, cx);
        crate::render::draw_frame(window, cx);
    });
    native.run_until_parked();
    for _ in 0..3 {
        native.update(|window, cx| {
            window.simulate_next_frame(cx);
            crate::render::draw_frame(window, cx);
        });
        native.run_until_parked();
    }
    let inner = native
        .update(|_, cx| seat.read(cx).tree())
        .expect("the framed tree");
    (tree, inner, native)
}

fn place_top(inner: &Entity<ViewTree>, native: &mut VisualTestContext) -> (usize, f32) {
    inner.read_with(native, |tree, _| {
        let top = (tree.variable_lists.values().next())
            .expect("the framed list")
            .state
            .logical_scroll_top();
        (top.item_ix, f32::from(top.offset_in_item))
    })
}

fn page_scrolled(tree: &Entity<ViewTree>, native: &mut VisualTestContext) -> f32 {
    tree.read_with(native, |tree, _| {
        let handle = tree
            .scrolls
            .get(&vec![named_id("root")])
            .expect("the page scrolls");
        f32::from(handle.handle.offset().y)
    })
}

pub(super) fn wheel(native: &mut VisualTestContext, at: Point<Pixels>, up: f32) {
    swipe(native, at, gpui_kit::TouchPhase::Moved, up);
}

fn swipe(
    native: &mut VisualTestContext,
    at: Point<Pixels>,
    touch_phase: gpui_kit::TouchPhase,
    up: f32,
) {
    native.update(|window, cx| {
        window.dispatch_event(
            gpui_kit::ScrollEvent {
                position: at,
                delta: gpui_kit::ScrollDelta::Pixels(point(px(0.), px(up))),
                touch_phase,
                ..Default::default()
            }
            .to_platform_input(),
            cx,
        );
    });
    native.update(crate::render::draw_frame);
    native.run_until_parked();
}

#[gpui_kit::test]
fn the_wheel_over_a_framed_list_scrolls_the_list(cx: &mut gpui_kit::TestAppContext) {
    let network = crate::runtime::Network::new();
    let (_tree, inner, mut native) = framed_place(&network, cx, "frames-wheel", 100., 0.);
    let before = place_top(&inner, &mut native);
    let list = point(px(150.), px(150.));
    wheel(&mut native, list, 120.);
    let after = place_top(&inner, &mut native);
    assert_ne!(
        before, after,
        "the wheel over the list at {list:?} moves it"
    );
}

#[gpui_kit::test]
fn a_change_beside_a_frame_leaves_the_framed_view_as_it_was_drawn(
    cx: &mut gpui_kit::TestAppContext,
) {
    let network = crate::runtime::Network::new();
    let (tree, inner, mut native) = framed_place(&network, cx, "frames-beside", 100., 40.);
    let mut next = page_with_frame(100., 40.);
    if let wire::Node::Container(page) = &mut next {
        let blue = div().w_full().flex_none().h(px(100.)).bg(rgb(0x0000ff));
        page.children[0] = container_with_style("above", { blue }.style().clone(), []);
    }
    let renders = |native: &VisualTestContext| inner.read_with(native, |inner, _| inner.renders);
    let before = renders(&native);
    native.update(|_, cx| {
        tree.update(cx, |tree, cx| tree.replace(next, &[], cx));
    });
    native.run_until_parked();
    let painted = native.update(|window, _| window.painted_quads());
    let blue = Some(rgb(0x0000ff).into());
    assert!(
        painted
            .iter()
            .any(|quad| quad.background.as_solid() == blue)
    );
    assert_eq!(renders(&native), before);
}

#[gpui_kit::test]
fn the_wheel_over_a_framed_list_in_a_scrolling_page_scrolls_the_list_and_not_the_page(
    cx: &mut gpui_kit::TestAppContext,
) {
    let network = crate::runtime::Network::new();
    let (tree, inner, mut native) = framed_place(&network, cx, "frames-wheel-page", 100., 1000.);
    let before = place_top(&inner, &mut native);
    wheel(&mut native, point(px(150.), px(150.)), 120.);
    let after = place_top(&inner, &mut native);
    let page = page_scrolled(&tree, &mut native);
    assert_ne!(before, after, "the list moves; the page is at {page}");
    assert_eq!(page, 0., "the page stays where it is");
    wheel(&mut native, point(px(150.), px(450.)), -120.);
    assert!(
        page_scrolled(&tree, &mut native) < 0.,
        "the wheel over the page moves it"
    );
}

#[gpui_kit::test]
fn one_swipe_over_a_framed_list_goes_on_in_the_page_around_it(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::TouchPhase::{Ended, Moved, Started};
    let network = crate::runtime::Network::new();
    let (tree, inner, mut native) = framed_place(&network, cx, "frames-swipe-page", 100., 1000.);
    let list = point(px(150.), px(150.));
    let end = place_top(&inner, &mut native);
    wheel(&mut native, list, 120.);
    assert_ne!(place_top(&inner, &mut native), end);
    swipe(&mut native, list, Started, 0.);
    swipe(&mut native, list, Moved, -120.);
    assert_eq!(place_top(&inner, &mut native), end);
    assert_eq!(page_scrolled(&tree, &mut native), 0.);
    swipe(&mut native, list, Moved, -40.);
    swipe(&mut native, list, Ended, 0.);
    assert_eq!(page_scrolled(&tree, &mut native), -40.);
}

#[gpui_kit::test]
fn typing_in_a_framed_field_redraws_the_field_and_neither_tree(cx: &mut gpui_kit::TestAppContext) {
    let network = crate::runtime::Network::new();
    cx.update(gpui_kit::init);
    let doc = area("doc", None, "", div().w_full().h(px(80.)).style().clone());
    let drawn = wire::Frame {
        root: Some(doc),
        ..Default::default()
    };
    let unchanged = wire::Frame {
        unchanged: true,
        ..Default::default()
    };
    crate::runtime::seat_ticking_for_test(&network, "frames-typed", 0, &[drawn, unchanged]);
    let window = cx.open_window(size(px(300.), px(400.)), |_, cx| {
        let around = framing(div().w_full().h(px(120.)));
        super::typed::Pane(cx.new(|_| ViewTree::new(around)))
    });
    let pane = window.root(cx).unwrap();
    let tree = pane.read_with(cx, |pane, _| pane.0.clone());
    let seat = cx.new(|cx| Seat::on(network.clone(), "frames-typed", 1 << 47, cx));
    cx.update_window(window.into(), |_, window, cx| {
        let handle = window.window_handle();
        seat.update(cx, |seat, cx| {
            seat.place(handle, Some((300., 120.)), true, cx)
        })
    })
    .unwrap();
    cx.run_until_parked();
    tree.update(cx, |tree, cx| {
        tree.set_frames(HashMap::from([(path(), Framed::Seated(seat.clone()))]), cx)
    });
    let mut native = VisualTestContext::from_window(window.into(), cx);
    native.update(crate::render::draw_frame);
    let inner = native
        .update(|_, cx| seat.read(cx).tree())
        .expect("the framed tree");
    composer(&inner, vec![named_id("doc")], &mut native);
    key(&mut native, "right");
    let renders = |native: &mut VisualTestContext| {
        (
            tree.read_with(native, |tree, _| tree.renders),
            inner.read_with(native, |inner, _| inner.renders),
        )
    };
    let at_the_keyboard = renders(&mut native);
    key(&mut native, "a");
    key(&mut native, "b");
    assert_eq!(typed_in(&inner, &mut native), "ab");
    assert_eq!(
        renders(&mut native),
        at_the_keyboard,
        "typing in a frame redraws its field alone: neither the frame's tree nor the page around it"
    );
}

/// A move of a framed seat that changes neither its tree nor whether it fills its body leaves
/// the tree around the frame unnotified.
#[gpui_kit::test]
fn a_seat_move_its_frame_does_not_draw_leaves_the_tree_around_it_still(
    cx: &mut gpui_kit::TestAppContext,
) {
    let network = crate::runtime::Network::new();
    cx.update(gpui_kit::init);
    let framed = framing(div().w_full().max_h(px(120.)));
    let window = cx.open_window(size(px(300.), px(400.)), |_, _| ViewTree::new(framed));
    let tree = window.root(cx).unwrap();
    let seat = cx.new(|cx| crate::runtime::Seat::on(network.clone(), "frames-still", 1 << 46, cx));
    tree.update(cx, |tree, cx| {
        tree.set_frames(HashMap::from([(path(), Framed::Seated(seat.clone()))]), cx)
    });
    cx.run_until_parked();
    let (notified, _heard) = crate::session::tests::notifies(&tree, cx);
    seat.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    assert_eq!(notified.get(), 0, "a seat move its frame does not draw");
}

fn page_ending_in_a_frame(above: f32, least: f32) -> wire::Node {
    container_with_style(
        "root",
        {
            let mut page = div().size_full().flex().flex_col();
            page.style().overflow.y = Some(gpui_kit::Overflow::Scroll);
            page.style().clone()
        },
        [
            container_with_style(
                "above",
                div().w_full().flex_none().h(px(above)).style().clone(),
                [],
            ),
            wire::Node::Embed {
                id: named_id("frame"),
                link: "test:frames-render".into(),
                style: crate::render::test_style(
                    div().w_full().flex_1().min_h(px(least)).style().clone(),
                ),
                shares_layer: false,
                given: Vec::new(),
                on_ask: None,
                on_stopped: None,
                flows: false,
                body: false,
                retired_lend: false,
                fits: false,
            },
        ],
    )
}

#[gpui_kit::test]
fn a_frame_below_a_tall_page_keeps_its_least_height_and_shows_once_scrolled_to(
    cx: &mut gpui_kit::TestAppContext,
) {
    let network = crate::runtime::Network::new();
    cx.update(gpui_kit::init);
    let page = page_ending_in_a_frame(800., 160.);
    let window = cx.open_window(size(px(300.), px(500.)), |_, _| ViewTree::new(page));
    let tree = window.root(cx).unwrap();
    let seat = cx.new(|cx| Seat::on(network.clone(), "frames-least", (1 << 45) + 1148, cx));
    let (placed, _told) = told(&tree, cx);
    let last = || placed.borrow().last().map(|placed| placed.visible);
    tree.update(cx, |tree, cx| {
        tree.set_frames(
            HashMap::from([(path(), Framed::Asleep { shows_load: false })]),
            cx,
        )
    });
    let mut native = VisualTestContext::from_window(window.into(), cx);
    native.update(crate::render::draw_frame);
    native.run_until_parked();
    assert_eq!(
        last(),
        Some(false),
        "below the window's end the frame is out of sight"
    );
    wheel(&mut native, point(px(150.), px(250.)), -1000.);
    assert_eq!(
        last(),
        Some(true),
        "scrolled to the page's end, the frame shows"
    );
    assert_eq!(
        page_scrolled(&tree, &mut native),
        -460.,
        "the page ends at the frame's least height"
    );
    tree.update(&mut native, |tree, cx| {
        tree.set_frames(HashMap::from([(path(), Framed::Seated(seat))]), cx)
    });
    native.update(crate::render::draw_frame);
    native.run_until_parked();
    wheel(&mut native, point(px(150.), px(250.)), -1000.);
    assert_eq!(last(), Some(true), "seated, the frame shows");
    assert_eq!(
        page_scrolled(&tree, &mut native),
        -460.,
        "and keeps its least height"
    );
}

fn page_with_a_flowing_frame() -> wire::Node {
    container_with_style(
        "root",
        {
            let mut page = div().size_full().flex().flex_col();
            page.style().overflow.y = Some(gpui_kit::Overflow::Scroll);
            page.style().clone()
        },
        [
            container_with_style(
                "above",
                div().w_full().flex_none().h(px(100.)).style().clone(),
                [],
            ),
            wire::Node::Embed {
                id: named_id("frame"),
                link: "test:frames-render".into(),
                style: crate::render::test_style(
                    div().w_full().flex_1().min_h(px(160.)).style().clone(),
                ),
                shares_layer: false,
                given: Vec::new(),
                on_ask: None,
                on_stopped: None,
                flows: true,
                body: false,
                retired_lend: false,
                fits: false,
            },
        ],
    )
}

#[gpui_kit::test]
fn a_flowing_frame_is_as_tall_as_its_view_draws_and_the_page_alone_scrolls_it(
    cx: &mut gpui_kit::TestAppContext,
) {
    let network = crate::runtime::Network::new();
    cx.update(gpui_kit::init);
    let drawn = container_with_style("tall", div().w_full().h(px(900.)).style().clone(), []);
    crate::runtime::seat_drawing_for_test(&network, "frames-flowing", 0, drawn);
    let page = page_with_a_flowing_frame();
    let window = cx.open_window(size(px(300.), px(500.)), |_, _| ViewTree::new(page));
    let tree = window.root(cx).unwrap();
    let seat = cx.new(|cx| Seat::on(network.clone(), "frames-flowing", 1 << 46, cx));
    cx.update_window(window.into(), |_, window, cx| {
        let handle = window.window_handle();
        seat.update(cx, |seat, cx| {
            seat.place(handle, Some((300., 500.)), true, cx)
        })
    })
    .unwrap();
    cx.run_until_parked();
    tree.update(cx, |tree, cx| {
        tree.set_frames(HashMap::from([(path(), Framed::Seated(seat.clone()))]), cx)
    });
    let mut native = VisualTestContext::from_window(window.into(), cx);
    native.update(|window, cx| {
        crate::render::draw_frame(window, cx);
        crate::render::draw_frame(window, cx);
    });
    native.run_until_parked();
    native.update(crate::render::draw_frame);
    wheel(&mut native, point(px(150.), px(250.)), -2000.);
    assert_eq!(
        page_scrolled(&tree, &mut native),
        -500.,
        "a flowing frame is as tall as its view draws, past its style's least height and flex, and the wheel over it scrolls the page to its end"
    );
}

fn frame_with_a_sensor_over_it() -> wire::Node {
    let above = div().w_full().flex_none().h(px(100.)).style().clone();
    container_with_style(
        "root",
        div().size_full().flex().flex_col().style().clone(),
        [
            container_with_style("above", above, []),
            wire::Node::Container(view_wire::ContainerNode {
                id: None,
                style: crate::render::test_style(
                    div().relative().w_full().flex_none().style().clone(),
                ),
                interactivity: Default::default(),
                children: vec![
                    wire::Node::Embed {
                        id: named_id("frame"),
                        link: "test:frames-render".into(),
                        style: crate::render::test_style(
                            div().w_full().max_h(px(240.)).style().clone(),
                        ),
                        shares_layer: false,
                        given: Vec::new(),
                        on_ask: None,
                        on_stopped: None,
                        flows: false,
                        body: false,
                        retired_lend: false,
                        fits: false,
                    },
                    wire::Node::Sensor {
                        id: named_id("opens"),
                        on_bounds: Some(7),
                        style: crate::render::test_style(
                            div().absolute().inset_0().style().clone(),
                        ),
                        child: Box::new(container_with_style(
                            "all-of-it",
                            div().size_full().style().clone(),
                            [],
                        )),
                    },
                ],
            }),
        ],
    )
}

#[gpui_kit::test]
fn a_sensor_over_a_frame_in_the_content_hears_the_framed_view_open(
    cx: &mut gpui_kit::TestAppContext,
) {
    let network = crate::runtime::Network::new();
    let nothing_yet = container("card", []);
    let around = frame_with_a_sensor_over_it();
    let (tree, inner, mut native) = framed_in(&network, cx, "frames-opens", nothing_yet, around);
    let (events, _subscription) = emitted(&tree, &mut native);
    let words = container_with_style("card", div().w_full().h(px(120.)).style().clone(), []);
    inner.update(&mut native, |inner, cx| inner.replace(words, &[], cx));
    let mut heard = Vec::new();
    for _ in 0..3 {
        heard.extend(super::primitives::told(&events, &mut native));
        native.run_until_parked();
    }
    assert_eq!(
        heard,
        [[0., 100., 300., 120.]],
        "once, though only the framed view was drawn anew"
    );
}

fn code_block() -> wire::Node {
    let mut scroller = div().w_full().h(px(100.)).flex_none().flex();
    scroller.style().overflow.x = Some(gpui_kit::Overflow::Scroll);
    let mut line = div().w(px(2000.)).h(px(100.)).flex_none();
    container_with_style(
        "message",
        div().size_full().flex().flex_col().style().clone(),
        [container_with_style(
            "code",
            scroller.style().clone(),
            [container_with_style("line", line.style().clone(), [])],
        )],
    )
}

#[gpui_kit::test]
fn a_sideways_scroller_in_a_drawn_frame_takes_a_sideways_drag_over_the_tree_around_it(
    cx: &mut gpui_kit::TestAppContext,
) {
    crate::contract::testing::touch_first_for_test(true);
    let network = crate::runtime::Network::new();
    let (tree, _inner, mut native) =
        framed(&network, cx, "frames-sideways", code_block(), 100., 0.);
    let claimed = native.update(|window, cx| tree.read(cx).sideways(window, cx));
    crate::contract::testing::touch_first_for_test(false);
    let [code] = claimed[..] else {
        panic!("not one box takes a sideways drag: {claimed:?}");
    };
    assert_eq!(code.bounds.origin.y, px(100.));
    assert_eq!(code.bounds.size.height, px(100.));
    assert!(code.takes(code.bounds.center(), px(-300.)));
    assert!(!code.takes(code.bounds.center(), px(300.)));
    assert!(!code.takes(point(px(150.), px(50.)), px(-300.)));
}

fn takes_every_drag() -> wire::Node {
    wire::Node::Container(view_wire::ContainerNode {
        id: Some(named_id("stage")),
        style: crate::render::test_style(div().w_full().h(px(100.)).style().clone()),
        interactivity: Some(Box::new(wire::Interactivity {
            on_scroll_wheel: Some(7),
            ..Default::default()
        })),
        children: Vec::new(),
    })
}

/// The page as a seat of the app has it: its root keeps a drawing of its own.
fn in_a_box(page: wire::Node) -> wire::Node {
    wire::Node::Container(view_wire::ContainerNode {
        id: None,
        style: crate::render::test_style(div().size_full().style().clone()),
        interactivity: None,
        children: vec![page],
    })
}

fn with_its_frame_put_out_of_sight(page: wire::Node) -> wire::Node {
    let hides = |node| match node {
        frame @ wire::Node::Embed { .. } => wire::Node::Container(view_wire::ContainerNode {
            id: None,
            style: crate::render::test_style(div().hidden().style().clone()),
            interactivity: None,
            children: vec![frame],
        }),
        node => node,
    };
    match page {
        wire::Node::Container(mut page) => {
            page.children = page.children.into_iter().map(hides).collect();
            wire::Node::Container(page)
        }
        page => page,
    }
}

#[gpui_kit::test]
fn a_frame_kept_out_of_sight_takes_no_sideways_drag(cx: &mut gpui_kit::TestAppContext) {
    crate::contract::testing::touch_first_for_test(true);
    let network = crate::runtime::Network::new();
    let (tree, _inner, mut native) =
        framed(&network, cx, "frames-unseen", takes_every_drag(), 0., 0.);
    let mut taken = |page: wire::Node| {
        tree.update(&mut native, |tree, cx| tree.replace(page, &[], cx));
        native.update(crate::render::draw_frame);
        native.update(|window, cx| tree.read(cx).sideways(window, cx).len())
    };
    assert_eq!(taken(page_with_frame(0., 0.)), 1);
    let unseen = || with_its_frame_put_out_of_sight(page_with_frame(0., 0.));
    assert_eq!(taken(unseen()), 0, "a box no one sees takes the drag");
    assert_eq!(taken(unseen()), 0);
    assert_eq!(taken(page_with_frame(0., 0.)), 1);
    crate::contract::testing::touch_first_for_test(false);
}

pub(super) fn sharing_its_layer(mut page: wire::Node) -> wire::Node {
    if let wire::Node::Container(view_wire::ContainerNode { children, .. }) = &mut page {
        for child in children {
            if let wire::Node::Embed { shares_layer, .. } = child {
                *shares_layer = true;
            }
        }
    }
    page
}

#[gpui_kit::test]
fn what_flies_in_a_frame_goes_over_its_page_only_where_the_page_shares_its_layer(
    cx: &mut gpui_kit::TestAppContext,
) {
    let flying = |held| super::motion::flying_in(div().left_0().top(px(-20.)), held);
    let red = gpui_kit::Hsla::from(gpui_kit::rgb(0xff0000));
    let page = || page_with_frame(100., 0.);
    for (name, page, sets_off) in [
        ("frames-flies-apart", page(), [0., 100., 40., 20.]),
        (
            "frames-flies-over",
            sharing_its_layer(page()),
            [0., 80., 40., 40.],
        ),
    ] {
        let network = crate::runtime::Network::new();
        let (_, inner, mut native) = framed_in(&network, cx, name, flying(0), page);
        assert_eq!(
            super::motion::seen(&mut native, red),
            [[0., 100., 40., 20.]]
        );
        inner.update(&mut native, |tree, cx| tree.replace(flying(1), &[], cx));
        assert_eq!(super::motion::seen(&mut native, red), [sets_off], "{name}");
    }
}

/// How often `tree` was drawn, and what owns a part of it.
fn drawings(tree: &Entity<ViewTree>, native: &VisualTestContext) -> u64 {
    let of_its_owners = super::redraw::renders(tree, native).into_values();
    tree.read_with(native, |tree, _| tree.renders) + of_its_owners.sum::<u64>()
}

/// The body is told at every step of a drag of the pane's edge.
#[gpui_kit::test]
fn a_frame_that_shares_its_layer_is_drawn_for_another_body_only_where_a_sheet_in_it_docks_by_that(
    cx: &mut gpui_kit::TestAppContext,
) {
    let row = div().w_full().h(px(40.)).style().clone();
    let row = container_with_style("row", row, []);
    let sheet = super::redraw::sheet(0x0000ff);
    let blue = gpui_kit::Hsla::from(gpui_kit::rgb(0x0000ff));
    for (name, drawing, has_a_sheet) in [
        ("frames-without-a-sheet", row, false),
        ("frames-docks", sheet, true),
    ] {
        let network = crate::runtime::Network::new();
        let page = sharing_its_layer(page_with_frame(100., 0.));
        let (tree, inner, mut native) = framed_in(&network, cx, name, drawing, page);
        let drawn = |native: &_| [&tree, &inner].map(|tree| drawings(tree, native));
        let mut stands_in = |width: f32| {
            let before = drawn(&native);
            tree.update(&mut native, |tree, cx| {
                tree.set_body(Some((width, 500.)), cx)
            });
            native.run_until_parked();
            let draws = drawn(&native) != before;
            assert_eq!(draws, has_a_sheet, "{name} at {width}");
            let painted = native.update(|window, _| window.painted_quads());
            let row = (painted.iter()).find(|quad| quad.background.as_solid() == Some(blue));
            row.map(|row| row.bounds)
        };
        let centred = stands_in(1200.);
        assert_eq!(centred.is_some(), has_a_sheet);
        let docked = stands_in(300.);
        assert_eq!(docked != centred, has_a_sheet);
        assert_eq!(stands_in(280.), docked);
        assert_eq!(stands_in(1200.), centred);
    }
}

const VEIL: u32 = 0x112233;

/// Rows with a dialog over them: a veil over all there is but a hole of 40 by 20 px, as the wide
/// border of that hole, which it is let into past its own box.
fn veiled(open: bool) -> wire::Node {
    let reach = px(1_000.);
    let hole = div()
        .absolute()
        .left(px(30.) - reach)
        .top(px(10.) - reach)
        .w(px(40.) + reach * 2.)
        .h(px(20.) + reach * 2.)
        .border(reach)
        .border_color(gpui_kit::rgb(VEIL));
    let motion = wire::Motion {
        exit: Some(wire::Exit {
            timing: wire::Timing {
                duration_ms: 200,
                ..Default::default()
            },
            ..Default::default()
        }),
        ..Default::default()
    };
    let veil = super::moves::moving("veil", hole, motion, Vec::new());
    let nothing = div().relative().size(px(0.)).style().clone();
    let held = container_with_style("held", nothing, [veil]);
    let rows = div().w_full().h(px(60.)).style().clone();
    let rows = container_with_style("rows", rows, []);
    wire::Node::Overlay {
        id: named_id("actions"),
        label: Some("Actions".into()),
        on_dismiss: Some(1),
        children: [rows].into_iter().chain(open.then_some(held)).collect(),
        style: crate::render::plain_style(),
    }
}

/// Each piece the last drawing painted the veil in: where the veil lies and what of it is seen.
fn veil_in(native: &mut VisualTestContext) -> Vec<[gpui_kit::Bounds<gpui_kit::ScaledPixels>; 2]> {
    native.update(|window, _| {
        let colour: gpui_kit::Hsla = gpui_kit::rgb(VEIL).into();
        let quads = window.painted_quads().into_iter();
        let pieces = quads.filter(|quad| quad.border_color == colour);
        pieces
            .map(|quad| [quad.bounds, quad.content_mask.bounds])
            .collect()
    })
}

#[gpui_kit::test]
fn what_a_frame_drew_over_its_page_leaves_from_over_all_of_it(cx: &mut gpui_kit::TestAppContext) {
    let network = crate::runtime::Network::new();
    let page = sharing_its_layer(page_with_frame(100., 0.));
    let (_, inner, mut native) = framed_in(&network, cx, "frames-veil", veiled(true), page);
    let stood = veil_in(&mut native);
    let seen = stood.iter().map(|[_, seen]| *seen);
    let seen = seen.reduce(|one, other| one.union(&other));
    let scale = native.update(|window, _| window.scale_factor());
    let screen = gpui_kit::Bounds::new(point(px(0.), px(0.)), size(px(300.), px(500.)));
    assert_eq!(seen, Some(screen.scale(scale)), "over the page around too");
    inner.update(&mut native, |tree, cx| tree.replace(veiled(false), &[], cx));
    native.update(crate::render::draw_frame);
    assert_eq!(veil_in(&mut native), stood, "as it sets off");
    native
        .executor()
        .advance_clock(std::time::Duration::from_millis(100));
    native.update(crate::render::refresh_and_draw);
    assert_eq!(veil_in(&mut native), stood, "on its way");
}

/// A page is drawn at each step of a drag of its pane's edge, and each drawing empties its layer.
#[gpui_kit::test]
fn a_page_that_is_drawn_draws_a_frame_that_shares_its_layer_only_for_what_that_placed_there(
    cx: &mut gpui_kit::TestAppContext,
) {
    for (name, is_open) in [("frames-placed", true), ("frames-placed-nothing", false)] {
        let network = crate::runtime::Network::new();
        let page = in_a_box(sharing_its_layer(page_with_frame(100., 0.)));
        let (tree, inner, mut native) = framed_in(&network, cx, name, veiled(is_open), page);
        let (before, stood) = (drawings(&inner, &native), veil_in(&mut native));
        assert_eq!(!stood.is_empty(), is_open, "{name}");
        for _ in 0..2 {
            tree.update(&mut native, |_, cx| cx.notify());
            native.run_until_parked();
            assert_eq!(veil_in(&mut native), stood, "{name}");
        }
        assert_eq!(drawings(&inner, &native) != before, is_open, "{name}");
    }
}

#[gpui_kit::test]
fn a_photo_opened_in_a_frame_that_shares_its_screens_layer_is_the_whole_screen(
    cx: &mut gpui_kit::TestAppContext,
) {
    let network = crate::runtime::Network::new();
    let drawing = super::overlay::photo(true);
    let (tree, _inner, mut native) = framed(&network, cx, "frames-whole-screen", drawing, 100., 0.);
    tree.update(&mut native, |tree, cx| {
        tree.replace(sharing_its_layer(page_with_frame(100., 0.)), &[], cx);
        let past = gpui_kit::Edges {
            top: px(50.),
            bottom: px(30.),
            ..Default::default()
        };
        tree.set_screen_past(past, cx);
    });
    native.update(crate::render::draw_frame);
    native.run_until_parked();
    native.update(crate::render::draw_frame);
    let photo = native.update(|window, _| window.find(crate::render::view_id("photo")).bounds());
    let screen = gpui_kit::Bounds::new(point(px(0.), px(-50.)), size(px(300.), px(580.)));
    assert_eq!(photo, screen);
    let mark = tree.read_with(&native, |tree, _| tree.full_bleed());
    assert_eq!(mark, Some(wire::FullBleed { dark: true }));
}

#[gpui_kit::test]
fn the_keys_and_a_reader_go_into_a_frame_and_out_of_it(cx: &mut gpui_kit::TestAppContext) {
    let network = crate::runtime::Network::new();
    let answers = [button("approve", "Approve"), button("decline", "Decline")];
    let card = axis_container("card", Axis::Column, answers);
    let mut room = page_with_frame(10., 10.);
    let wire::Node::Container(view_wire::ContainerNode { children, .. }) = &mut room else {
        unreachable!()
    };
    children.insert(0, button("message", "Message"));
    children.push(button("send", "Send"));
    let (_, _, mut native) = framed_in(&network, cx, "frames-stops", card, room);
    native.update(|window, _| window.simulate_a11y());
    let mut stops_at = |goes: fn(&mut Window, &mut gpui_kit::App)| {
        native.update(goes);
        let told = super::heard::told_to_a_reader(&mut native);
        let has_the_keys = told.focused().expect("a stop a reader is told of");
        has_the_keys["label"].as_str().map(str::to_owned).unwrap()
    };
    let there: Vec<_> = (0..4).map(|_| stops_at(Window::focus_next)).collect();
    assert_eq!(there, ["Message", "Approve", "Decline", "Send"]);
    let back: Vec<_> = (0..3).map(|_| stops_at(Window::focus_prev)).collect();
    assert_eq!(back, ["Decline", "Approve", "Message"]);
}

#[gpui_kit::test]
fn whoever_goes_by_what_covers_a_page_is_told_of_a_dialog_in_a_frame_that_shares_its_layer(
    cx: &mut gpui_kit::TestAppContext,
) {
    for (name, shares) in [("frames-covers", true), ("frames-covers-itself", false)] {
        let network = crate::runtime::Network::new();
        let page = || match shares {
            true => sharing_its_layer(page_with_frame(100., 0.)),
            false => page_with_frame(100., 0.),
        };
        let (tree, inner, mut native) = framed_in(&network, cx, name, veiled(false), page());
        let shell = native.update(|_, cx| cx.new(|_| ()));
        let told = Rc::new(std::cell::Cell::new(0));
        let hears = told.clone();
        let _hears = native.update(|_, cx| {
            tree.read(cx).tell_of_cover(shell.entity_id(), cx);
            cx.observe(&shell, move |_, _| hears.set(hears.get() + 1))
        });
        let covered = |native: &mut VisualTestContext| {
            native.update(crate::render::draw_frame);
            native.run_until_parked();
            let is_covered = native.update(|_, cx| {
                let tree = tree.read(cx);
                tree.tell_of_cover(shell.entity_id(), cx);
                tree.is_covered(cx)
            });
            (is_covered, told.replace(0) > 0)
        };
        assert_eq!(covered(&mut native), (false, false), "{name}");
        inner.update(&mut native, |tree, cx| tree.replace(veiled(true), &[], cx));
        assert_eq!(covered(&mut native), (shares, shares), "{name} opens it");
        inner.update(&mut native, |tree, cx| tree.replace(veiled(false), &[], cx));
        assert_eq!(covered(&mut native), (false, shares), "{name} shuts it");

        inner.update(&mut native, |tree, cx| tree.replace(veiled(true), &[], cx));
        assert_eq!(
            covered(&mut native),
            (shares, shares),
            "{name} opens it again"
        );
        tree.update(&mut native, |tree, cx| {
            tree.replace(container("root", []), &[], cx)
        });
        assert_eq!(
            covered(&mut native),
            (false, shares),
            "{name} goes with it up"
        );
    }
}
