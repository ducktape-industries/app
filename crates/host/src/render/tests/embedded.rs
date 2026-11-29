use super::*;
use crate::runtime::Framed;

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
