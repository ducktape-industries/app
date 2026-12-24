//! A key a focused node of the view consumes reaches the view ahead of a
//! host binding of the same key; a key it does not consume, or one pressed
//! with the focus outside it, reaches the binding.

use super::*;
use gpui_kit::{KeyBinding, VisualTestContext};

gpui_kit::actions!(consumed_keys_test, [Bound]);

const DOWN: u32 = 1;

fn page() -> wire::Node {
    let mut node = container_with_style(
        "page",
        div().w(px(60.)).h(px(40.)).style().clone(),
        [button("link", "Link")],
    );
    if let wire::Node::Container(view_wire::ContainerNode { interactivity, .. }) = &mut node {
        let interactivity = interactivity.get_or_insert_default();
        interactivity.focus_handle = Some(1);
        interactivity.on_key_down = Some(DOWN);
        interactivity.consumes_keys = vec!["ctrl-w".into()];
    }
    node
}

fn screen() -> wire::Node {
    container_with_style(
        "screen",
        div().size_full().flex().style().clone(),
        [page(), button("other", "Other")],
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

#[gpui_kit::test]
fn a_consumed_key_reaches_the_focused_view_ahead_of_the_hosts_binding(
    cx: &mut gpui_kit::TestAppContext,
) {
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
