//! A key a node consumes as its own stops there only while the node itself
//! holds the keyboard, and each key listener hears whether the keyboard is on
//! its node or on one inside it.

use super::consumed_keys::{focus, press};
use super::*;
use gpui_kit::{KeyBinding, VisualTestContext};

gpui_kit::actions!(own_keys_test, [Bound]);

const PAGE: u32 = 1;
const SCREEN: u32 = 2;

fn page() -> wire::Node {
    let mut node = container_with_style(
        "page",
        div().w(px(60.)).h(px(40.)).style().clone(),
        [button("link", "Link")],
    );
    if let wire::Node::Container(view_wire::ContainerNode { interactivity, .. }) = &mut node {
        let interactivity = interactivity.get_or_insert_default();
        interactivity.focus_handle = Some(1);
        interactivity.on_key_down = Some(PAGE);
        interactivity.consumes_own_keys = vec!["e".into(), "ctrl-e".into()];
    }
    node
}

fn screen() -> wire::Node {
    let mut node =
        container_with_style("screen", div().size_full().flex().style().clone(), [page()]);
    if let wire::Node::Container(view_wire::ContainerNode { interactivity, .. }) = &mut node {
        interactivity.get_or_insert_default().on_key_down = Some(SCREEN);
    }
    node
}

fn heard(events: &RefCell<Vec<wire::Event>>, at: u32) -> Vec<bool> {
    (events.borrow().iter())
        .filter_map(|event| match event {
            wire::Event::KeyDown { handler, event, .. } if *handler == at => Some(event.inside),
            _ => None,
        })
        .collect()
}

#[gpui_kit::test]
fn a_key_consumed_as_its_own_stops_only_where_the_keyboard_is(cx: &mut gpui_kit::TestAppContext) {
    let bound = Rc::new(RefCell::new(0));
    let counted = bound.clone();
    cx.update(|cx| {
        gpui_kit::init(cx);
        cx.bind_keys([KeyBinding::new("ctrl-e", Bound, None)]);
        cx.on_action(move |_: &Bound, _| *counted.borrow_mut() += 1);
    });
    let window = cx.open_window(size(px(200.), px(80.)), |_, _| ViewTree::new(screen()));
    let tree = window.root(cx).unwrap();
    let mut native = VisualTestContext::from_window(window.into(), cx);
    let (events, _subscription) = emitted(&tree, &mut native);
    native.update(|window, cx| {
        crate::render::draw_frame(window, cx);
        let handle = tree.read(cx).view_focus_targets[&1].clone();
        handle.focus(window, cx);
        crate::render::draw_frame(window, cx);
    });
    press(&mut native, "e");
    assert_eq!(
        (heard(&events, PAGE), heard(&events, SCREEN)),
        (vec![false], vec![]),
        "the page holds the keyboard: the key is its own and stops there"
    );
    press(&mut native, "ctrl-e");
    assert_eq!(
        (heard(&events, PAGE), *bound.borrow()),
        (vec![false, false], 0),
        "a bound key it consumes as its own is the page's"
    );
    focus(&tree, &["screen", "page", "link"], &mut native);
    press(&mut native, "e");
    assert_eq!(
        (heard(&events, PAGE), heard(&events, SCREEN)),
        (vec![false, false, true], vec![true]),
        "from the link inside, the key says so and goes on up"
    );
    press(&mut native, "ctrl-e");
    assert_eq!(
        *bound.borrow(),
        1,
        "from inside, a bound key it consumes only as its own is the host's"
    );
    focus(&tree, &["screen", "page"], &mut native);
    press(&mut native, "ctrl-e");
    assert_eq!(
        (heard(&events, PAGE).last().copied(), *bound.borrow()),
        (Some(false), 1),
        "focused by its path, a bound key it consumes as its own is the page's"
    );
}
