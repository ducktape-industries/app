use super::*;

#[gpui_kit::test]
fn cancellation_and_release_at_the_same_point_have_different_routes(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(gpui_kit::init);
    let node = hearing(
        container_with_style("paper", div().size_full().style().clone(), []),
        None,
        Some(72),
    );
    let mut root = following(node, Some(74), Some(75));
    let wire::Node::Container(node) = &mut root else {
        panic!()
    };
    node.interactivity.get_or_insert_default().on_press_cancel = Some(76);
    let window = cx.open_window(size(px(120.), px(80.)), |_, _| ViewTree::new(root));
    let tree = window.root(cx).unwrap();
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    let (events, _subscription) = emitted(&tree, &mut native);
    native.update(crate::render::draw_frame);
    let start = point(px(60.), px(40.));
    for phase in [gpui_kit::TouchPhase::Cancelled, gpui_kit::TouchPhase::Ended] {
        held_past_long_press(&mut native, start);
        finger(
            &mut native,
            gpui_kit::TouchPhase::Moved,
            point(px(70.), px(50.)),
        );
        finger(&mut native, phase, start);
    }
    let ends: Vec<_> = events
        .borrow()
        .iter()
        .filter_map(|event| match event {
            wire::Event::PressCancel { handler } => Some(("cancel", *handler)),
            wire::Event::MouseUp { handler, .. } => Some(("up", *handler)),
            _ => None,
        })
        .collect();
    assert_eq!(ends, [("cancel", 76), ("up", 75)]);
}
