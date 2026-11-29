use super::*;
use crate::runtime::Framed;
use gpui_kit::{EntityInputHandler as _, VisualTestContext};

fn framing(mut style: Div) -> wire::Node {
    container_with_style(
        "root",
        div().size_full().style().clone(),
        [wire::Node::Embed {
            id: named_id("frame"),
            link: "test:frames-render".into(),
            style: crate::render::test_style(style.style().clone()),
        }],
    )
}

fn path() -> AuthoredPath {
    vec![named_id("root"), named_id("frame")]
}

fn told(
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
    cx.update(gpui_kit::init);
    let framed = framing(div().w_full().max_h(px(120.)));
    let empty = container("root", []);
    let window = cx.open_window(size(px(300.), px(400.)), |_, _| ViewTree::new(framed));
    let tree = window.root(cx).unwrap();
    let seat = cx.new(|cx| crate::runtime::Seat::new("frames-render", 1 << 41, cx));
    let (placed, _told) = told(&tree, cx);
    tree.update(cx, |tree, cx| {
        tree.set_frames(HashMap::from([(path(), Framed::Seated(seat))]), cx)
    });
    cx.update_window(window.into(), |_, window, cx| window.draw(cx).clear(cx))
        .unwrap();
    cx.run_until_parked();
    assert_eq!(
        placed.borrow().as_slice(),
        [FramePlaced {
            path: path(),
            body: (300., 120.),
            visible: true,
        }],
        "the frame lays out in its box's width and its cap"
    );
    tree.update(cx, |tree, cx| {
        tree.root = empty;
        cx.notify();
    });
    cx.update_window(window.into(), |_, window, cx| window.draw(cx).clear(cx))
        .unwrap();
    cx.run_until_parked();
    assert_eq!(
        placed.borrow().last(),
        Some(&FramePlaced {
            path: path(),
            body: (300., 120.),
            visible: false,
        }),
        "a frame the draw left out is out of sight"
    );
}

fn typed_in(inner: &Entity<ViewTree>, native: &mut VisualTestContext) -> String {
    native.update(|window, cx| {
        crate::render::draw_frame(window, cx);
        let fields = &inner.read(cx).fields;
        let field = fields.values().next().expect("the framed field");
        field.presentation(window, cx).value
    })
}

fn key(native: &mut VisualTestContext, key: &'static str) {
    native.update(|window, cx| {
        window.dispatch_keystroke(gpui_kit::Keystroke::parse(key).unwrap(), cx);
        crate::render::draw_frame(window, cx);
    });
    native.run_until_parked();
}

#[gpui_kit::test]
fn a_composer_in_a_frame_types_through_the_ime_and_back_to_plain_keys_both_ways(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(gpui_kit::init);
    let composer = area("doc", None, "", div().w_full().h(px(80.)).style().clone());
    crate::runtime::seat_drawing_for_test("frames-render-ime", 0, composer);
    let framed = framing(div().w_full().h(px(120.)));
    let window = cx.open_window(size(px(300.), px(400.)), |_, _| ViewTree::new(framed));
    let tree = window.root(cx).unwrap();
    let seat = cx.new(|cx| crate::runtime::Seat::new("frames-render-ime", 1 << 45, cx));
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
    let state = native.update(|_, cx| {
        let field = &inner.read(cx).fields[&[named_id("doc")][..]];
        let crate::render::inputs::Engine::Area(state) = field.engine.clone() else {
            unreachable!()
        };
        state
    });
    native.update(|window, cx| {
        state.update(cx, |state, cx| state.focus(window, cx));
        crate::render::draw_frame(window, cx);
    });
    let compose = |native: &mut VisualTestContext, jamo: &str| {
        native.update(|window, cx| {
            state.update(cx, |state, cx| {
                state.replace_and_mark_text_in_range(None, jamo, None, window, cx)
            })
        });
        native.run_until_parked();
    };
    key(&mut native, "a");
    assert_eq!(typed_in(&inner, &mut native), "a", "a plain key types");
    compose(&mut native, "ㅎ");
    key(&mut native, "k");
    assert_eq!(
        typed_in(&inner, &mut native),
        "ak",
        "a key while composing goes on to the platform's text input"
    );
    key(&mut native, "b");
    assert_eq!(
        typed_in(&inner, &mut native),
        "akb",
        "back to plain keys once the composition ends"
    );
    compose(&mut native, "ㄱ");
    key(&mut native, "r");
    assert_eq!(
        typed_in(&inner, &mut native),
        "akbr",
        "and composing again after them"
    );
}

#[gpui_kit::test]
fn a_key_held_around_a_frame_comes_up_as_the_focus_enters_the_frame(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(gpui_kit::init);
    let mut framed = framing(div().w_full().h(px(120.)));
    if let wire::Node::Container(view_wire::ContainerNode { interactivity, .. }) = &mut framed {
        let interactivity = interactivity.get_or_insert_default();
        interactivity.on_key_down = Some(1);
        interactivity.on_key_up = Some(2);
    }
    let window = cx.open_window(size(px(300.), px(400.)), |_, _| ViewTree::new(framed));
    let tree = window.root(cx).unwrap();
    let seat = cx.new(|cx| crate::runtime::Seat::new("frames-render-held", 1 << 46, cx));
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
    native.update(crate::render::draw_frame);
    native.run_until_parked();
    let came_up = (events.borrow().iter())
        .filter(|event| matches!(event, wire::Event::KeyUp { handler: 2, .. }))
        .count();
    assert_eq!(
        came_up, 1,
        "the key the view heard go down comes up as the keys move into the frame"
    );
}

#[gpui_kit::test]
fn a_card_frame_is_never_placed_and_a_press_in_a_seated_frame_takes_the_keys(
    cx: &mut gpui_kit::TestAppContext,
) {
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
    let seat = cx.new(|cx| crate::runtime::Seat::new("frames-render-keys", 1 << 42, cx));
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
fn a_key_typed_in_a_frame_never_reaches_the_view_around_it(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let mut framed = framing(div().w_full().h(px(120.)));
    if let wire::Node::Container(view_wire::ContainerNode { interactivity, .. }) = &mut framed {
        interactivity.get_or_insert_default().on_key_down = Some(1);
    }
    let window = cx.open_window(size(px(300.), px(400.)), |_, _| ViewTree::new(framed));
    let tree = window.root(cx).unwrap();
    let seat = cx.new(|cx| crate::runtime::Seat::new("frames-render-typed", 1 << 43, cx));
    tree.update(cx, |tree, cx| {
        tree.set_frames(HashMap::from([(path(), Framed::Seated(seat))]), cx)
    });
    let mut native = VisualTestContext::from_window(window.into(), cx);
    let (events, _subscription) = emitted(&tree, &mut native);
    native.update(crate::render::draw_frame);
    native.simulate_click(point(px(20.), px(20.)), gpui_kit::Modifiers::none());
    native.run_until_parked();
    super::consumed_keys::press(&mut native, "x");
    native.run_until_parked();
    let heard = (events.borrow().iter()).any(|event| matches!(event, wire::Event::KeyDown { .. }));
    assert!(!heard, "the view around the frame hears none of its keys");
}
