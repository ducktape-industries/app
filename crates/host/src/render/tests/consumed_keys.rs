//! A key a node of the view consumes reaches it ahead of a host binding while the
//! focus is on it or in it, whoever gave it that. One it does not consume, or one
//! pressed with the focus outside it, reaches the binding.

use super::*;
use gpui_kit::{KeyBinding, VisualTestContext};

gpui_kit::actions!(consumed_keys_test, [Bound]);

const DOWN: u32 = 1;

fn page(focus: Option<u64>) -> wire::Node {
    let mut node = container_with_style(
        "page",
        div().w(px(60.)).h(px(70.)).style().clone(),
        [button("link", "Link")],
    );
    if let wire::Node::Container(view_wire::ContainerNode { interactivity, .. }) = &mut node {
        let interactivity = interactivity.get_or_insert_default();
        interactivity.focus_handle = focus;
        interactivity.on_key_down = Some(DOWN);
        interactivity.consumes_keys = vec!["ctrl-w".into()];
    }
    node
}

fn screen(focus: Option<u64>) -> wire::Node {
    container_with_style(
        "screen",
        div().size_full().flex().style().clone(),
        [page(focus), button("other", "Other")],
    )
}

fn heard(events: &RefCell<Vec<wire::Event>>) -> usize {
    (events.borrow().iter())
        .filter(|event| matches!(event, wire::Event::KeyDown { handler: DOWN, .. }))
        .count()
}

pub(super) fn press(native: &mut VisualTestContext, key: &'static str) {
    native.update(|window, cx| {
        window.dispatch_keystroke(Keystroke::parse(key).unwrap(), cx);
    });
    native.run_until_parked();
}

pub(super) fn focus(tree: &Entity<ViewTree>, target: &[&str], native: &mut VisualTestContext) {
    let target = target.iter().map(|key| named_id(key)).collect();
    native.update(|window, cx| {
        tree.update(cx, |tree, cx| {
            tree.execute_widget_command(wire::WidgetCommand::Focus { target }, window, cx)
        })
        .unwrap();
        crate::render::draw_frame(window, cx);
    });
}

fn opened(
    focus: Option<u64>,
    cx: &mut gpui_kit::TestAppContext,
) -> (Entity<ViewTree>, VisualTestContext, Rc<RefCell<usize>>) {
    let bound = Rc::new(RefCell::new(0));
    let counted = bound.clone();
    cx.update(|cx| {
        gpui_kit::init(cx);
        cx.bind_keys([
            KeyBinding::new("ctrl-w", Bound, None),
            KeyBinding::new("ctrl-r", Bound, None),
        ]);
        cx.on_action(move |_: &Bound, _| *counted.borrow_mut() += 1);
    });
    let window = cx.open_window(size(px(200.), px(80.)), |_, _| ViewTree::new(screen(focus)));
    let tree = window.root(cx).unwrap();
    let native = VisualTestContext::from_window(window.into(), cx);
    (tree, native, bound)
}

#[gpui_kit::test]
fn a_consumed_key_reaches_the_focused_view_ahead_of_the_hosts_binding(
    cx: &mut gpui_kit::TestAppContext,
) {
    let (tree, mut native, bound) = opened(Some(1), cx);
    let (events, _subscription) = emitted(&tree, &mut native);
    native.update(|window, cx| {
        crate::render::draw_frame(window, cx);
        let handle = tree.read(cx).view_focus_targets[&1].clone();
        handle.focus(window, cx);
        crate::render::draw_frame(window, cx);
    });
    press(&mut native, "ctrl-w");
    assert_eq!(
        (heard(&events), *bound.borrow()),
        (1, 0),
        "the view takes the key it consumes"
    );
    press(&mut native, "ctrl-r");
    assert_eq!(
        (heard(&events), *bound.borrow()),
        (1, 1),
        "a key it does not consume is the host's"
    );
    focus(&tree, &["screen", "page", "link"], &mut native);
    press(&mut native, "ctrl-w");
    assert_eq!(
        (heard(&events), *bound.borrow()),
        (2, 1),
        "focus inside the node is in it"
    );
    focus(&tree, &["screen", "other"], &mut native);
    press(&mut native, "ctrl-w");
    assert_eq!(
        (heard(&events), *bound.borrow()),
        (2, 2),
        "with the focus outside it the key is the host's"
    );
}

#[gpui_kit::test]
fn a_node_no_press_gives_the_keyboard_to_takes_its_keys_ahead_of_the_host_too(
    cx: &mut gpui_kit::TestAppContext,
) {
    let (tree, mut native, bound) = opened(None, cx);
    let (events, _subscription) = emitted(&tree, &mut native);
    focus(&tree, &["screen", "other"], &mut native);
    native.simulate_click(point(px(30.), px(60.)), gpui_kit::Modifiers::none());
    press(&mut native, "ctrl-w");
    assert_eq!(
        (heard(&events), *bound.borrow()),
        (0, 1),
        "a press on the node leaves the keyboard outside it"
    );
    focus(&tree, &["screen", "page", "link"], &mut native);
    press(&mut native, "ctrl-w");
    assert_eq!(
        (heard(&events), *bound.borrow()),
        (1, 1),
        "focus inside the node is in it"
    );
    focus(&tree, &["screen", "page"], &mut native);
    press(&mut native, "ctrl-w");
    assert_eq!(
        (heard(&events), *bound.borrow()),
        (2, 1),
        "and so is focus on the node itself, given by its path"
    );
    press(&mut native, "ctrl-r");
    assert_eq!(
        (heard(&events), *bound.borrow()),
        (2, 2),
        "a key it does not consume is the host's"
    );
}
