use super::*;

pub(super) struct Pane(pub(super) Entity<ViewTree>);

impl Render for Pane {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .child(crate::render::seated(self.0.clone()))
    }
}

pub(super) fn seated(
    root: wire::Node,
    cx: &mut gpui_kit::TestAppContext,
) -> (Entity<ViewTree>, gpui_kit::VisualTestContext) {
    cx.update(gpui_kit::init);
    let window = cx.open_window(size(px(400.), px(300.)), |window, cx| {
        let pane = cx.new(|cx| Pane(cx.new(|_| ViewTree::new(root))));
        gpui_kit::component::Root::new(pane, window, cx)
    });
    let pane = window
        .read_with(cx, |root, _| root.view().clone())
        .unwrap()
        .downcast::<Pane>()
        .unwrap();
    let tree = pane.read_with(cx, |pane, _| pane.0.clone());
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    native.update(crate::render::draw_frame);
    (tree, native)
}

pub(super) fn focused(
    tree: &Entity<ViewTree>,
    native: &mut gpui_kit::VisualTestContext,
) -> Entity<InputState> {
    let state = native.update(|window, cx| {
        let state = tree
            .read(cx)
            .first_input_for_test()
            .expect("a one-line field");
        state.update(cx, |state, cx| state.focus(window, cx));
        state
    });
    drawn(native);
    state
}

fn drawn(native: &mut gpui_kit::VisualTestContext) {
    native.run_until_parked();
    native.update(crate::render::draw_frame);
}

pub(super) fn floats(tree: &Entity<ViewTree>, native: &mut gpui_kit::VisualTestContext) -> bool {
    tree.read_with(native, |tree, _| tree.floating.strong_count() > 0)
}

pub(super) fn value(
    state: &Entity<InputState>,
    native: &mut gpui_kit::VisualTestContext,
) -> String {
    state.read_with(native, |state, _| state.value().to_string())
}

#[gpui_kit::test]
fn typing_in_a_seated_field_redraws_the_field_and_not_its_tree(cx: &mut gpui_kit::TestAppContext) {
    let (tree, mut native) = seated(container("form", [input("Name", false, false)]), cx);
    assert!(
        !floats(&tree, &mut native),
        "an idle field stays in its tree"
    );
    let state = focused(&tree, &mut native);
    assert!(floats(&tree, &mut native), "the focused field floats");
    native.simulate_keystrokes("right");
    drawn(&mut native);
    let renders =
        |native: &mut gpui_kit::VisualTestContext| tree.read_with(native, |tree, _| tree.renders);
    let at_the_keyboard = renders(&mut native);
    drawn(&mut native);
    let idle = renders(&mut native);
    native.simulate_input(" typed");
    drawn(&mut native);
    let typed = renders(&mut native);
    assert_eq!(value(&state, &mut native), "hunter2 typed");
    assert_eq!(
        (idle, typed),
        (at_the_keyboard, at_the_keyboard),
        "once the window is at the keyboard (gpui refreshes every view as it turns there), an idle frame and typing redraw the field alone"
    );
    assert!(floats(&tree, &mut native));
}

#[gpui_kit::test]
fn tab_leaves_a_floating_field_for_the_next_stop_in_its_tree(cx: &mut gpui_kit::TestAppContext) {
    let root = container(
        "form",
        [input("Name", false, false), button("next", "Next")],
    );
    let (tree, mut native) = seated(root, cx);
    let state = focused(&tree, &mut native);
    assert!(floats(&tree, &mut native));
    native.simulate_keystrokes("tab");
    drawn(&mut native);
    let at = native.update(|window, cx| keys_at(tree.read(cx), window));
    assert!(
        at.as_deref().is_some_and(|at| at.contains("next")),
        "Tab reaches Next, not {at:?}"
    );
    let left = native.update(|window, cx| !state.read(cx).focus_handle(cx).is_focused(window));
    assert!(left, "the field lost the keys");
    assert!(!floats(&tree, &mut native), "an unfocused field sinks back");
}

#[gpui_kit::test]
fn a_field_under_an_open_menu_stays_in_its_tree_and_takes_typing(
    cx: &mut gpui_kit::TestAppContext,
) {
    let menu = wire::Node::Deferred {
        priority: 1,
        content: Box::new(container("menu", [button("copy", "Copy")])),
    };
    let (tree, mut native) = seated(container("form", [input("Name", false, false), menu]), cx);
    let state = focused(&tree, &mut native);
    assert!(
        !floats(&tree, &mut native),
        "a menu over the tree keeps the field in it"
    );
    native.simulate_input(" typed");
    drawn(&mut native);
    assert_eq!(value(&state, &mut native), "hunter2 typed");
}

#[gpui_kit::test]
fn a_field_under_a_node_that_flies_over_the_pane_stays_in_its_tree(
    cx: &mut gpui_kit::TestAppContext,
) {
    let timing = wire::Timing {
        duration_ms: 200,
        ..Default::default()
    };
    let motion = wire::Motion {
        moves: Some(wire::Moves {
            timing,
            name: Some("face".into()),
            above: true,
            ..Default::default()
        }),
        ..Default::default()
    };
    let face = wire::Node::Container(view_wire::ContainerNode {
        id: Some(named_id("face")),
        style: crate::render::test_style(gpui_kit::StyleRefinement::default()),
        interactivity: Some(Box::new(wire::Interactivity {
            motion: Some(Box::new(motion)),
            ..Default::default()
        })),
        children: Vec::new(),
    });
    let form = |held: [Option<wire::Node>; 2]| {
        let row = |(at, face): (usize, Option<wire::Node>)| container(&format!("row-{at}"), face);
        let rows = held.into_iter().enumerate().map(row);
        container("form", rows.chain([input("Name", false, false)]))
    };
    let (tree, mut native) = seated(form([Some(face.clone()), None]), cx);
    focused(&tree, &mut native);
    assert!(floats(&tree, &mut native));
    tree.update(&mut native, |tree, cx| {
        tree.replace(form([None, Some(face)]), &[], cx)
    });
    drawn(&mut native);
    assert!(!floats(&tree, &mut native), "the face is over the field");
}

#[gpui_kit::test]
fn a_press_on_a_floating_field_leaves_it_the_keys(cx: &mut gpui_kit::TestAppContext) {
    let mut field = input("Name", false, false);
    if let wire::Node::Field { style, .. } = &mut field {
        *style = crate::render::test_style(sized_style(Some(fill()), Some(fill())));
    }
    let (tree, mut native) = seated(sized("root", field, Some(fill()), Some(fill())), cx);
    let state = focused(&tree, &mut native);
    assert!(floats(&tree, &mut native));
    native.simulate_click(
        gpui_kit::point(px(200.), px(150.)),
        gpui_kit::Modifiers::none(),
    );
    drawn(&mut native);
    native.simulate_input(" typed");
    drawn(&mut native);
    assert_eq!(
        value(&state, &mut native),
        "hunter2 typed",
        "the press left the keys with the field"
    );
    assert!(floats(&tree, &mut native));
}

#[gpui_kit::test]
fn a_field_beside_an_anchored_popup_stays_in_its_tree(cx: &mut gpui_kit::TestAppContext) {
    let popup = wire::Node::Anchored {
        anchor: wire::Anchor::TopLeft,
        fit: wire::AnchoredFitMode::SnapToWindow,
        position: Some([200., 150.]),
        position_mode: wire::AnchoredPositionMode::Window,
        offset: None,
        children: vec![container("menu", [button("copy", "Copy")])],
    };
    let (tree, mut native) = seated(container("form", [input("Name", false, false), popup]), cx);
    focused(&tree, &mut native);
    assert!(
        !floats(&tree, &mut native),
        "an anchored popup keeps the field under it"
    );
}

#[gpui_kit::test]
fn a_field_under_a_faded_ancestor_stays_in_its_tree(cx: &mut gpui_kit::TestAppContext) {
    let fading = container_with_style(
        "fading",
        div().opacity(0.5).style().clone(),
        [input("Name", false, false)],
    );
    let (tree, mut native) = seated(container("form", [fading]), cx);
    focused(&tree, &mut native);
    assert!(
        !floats(&tree, &mut native),
        "a fade over the field keeps it in the tree that fades"
    );
}

#[gpui_kit::test]
fn a_floating_field_goes_with_its_row_out_of_sight_and_takes_what_is_typed_there(
    cx: &mut gpui_kit::TestAppContext,
) {
    let row = |at: usize, held: Option<wire::Node>| {
        let style = div().w_full().h(px(40.)).flex_none();
        let mut style = style.flex().flex_col();
        container_with_style(&format!("row-{at}"), style.style().clone(), held)
    };
    let field = |at: usize| (at == 1).then(|| input("Name", false, false));
    let mut list = div().size_full().flex().flex_col();
    list.style().overflow.y = Some(gpui_kit::Overflow::Scroll);
    let rows = (0..60).map(|at| row(at, field(at)));
    let list = container_with_style("list", list.style().clone(), rows);
    let (tree, mut native) = seated(list, cx);
    let state = focused(&tree, &mut native);
    assert!(floats(&tree, &mut native));
    let handle = tree.read_with(&native, |tree, _| {
        tree.scrolls[&[named_id("list")][..]].handle.clone()
    });
    let row = || handle.bounds_for_item(1).expect("the field's row") + handle.offset();
    let below_its_top = |native: &mut gpui_kit::VisualTestContext| {
        let field = state.read_with(native, |state, _| state.input_bounds());
        field.top() - row().top()
    };
    let laid = below_its_top(&mut native);
    let middle = handle.bounds().center();
    for by in [-60., -60., -900., 20.] {
        super::embedded::wheel(&mut native, middle, by);
        assert_eq!(below_its_top(&mut native), laid, "scrolled by {by}");
    }
    assert!(row().bottom() < handle.bounds().top(), "the row went by");
    let away = handle.offset();
    native.simulate_input(" typed");
    drawn(&mut native);
    assert_eq!(value(&state, &mut native), "hunter2 typed");
    assert_eq!(handle.offset(), away, "a scroll by hand is left alone");
}
