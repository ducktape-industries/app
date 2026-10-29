use super::*;
use crate::runtime::Touched;

fn line(key: &str, text: &str) -> wire::Node {
    wire::Node::RichText {
        id: Some(named_id(key)),
        style: crate::render::test_style(div().h(px(20.)).style().clone()),
        text: text.into(),
        runs: wire::RichTextRuns::Highlights(Vec::new()),
        font_family_overrides: Vec::new(),
        clickable_ranges: Vec::new(),
        on_click: None,
        on_hover: None,
        tooltip: None,
    }
}

fn part(key: &str, text: &str) -> wire::Node {
    container_with_style(
        key,
        div().h(px(60.)).flex().flex_col().style().clone(),
        [line(&format!("{key}-line"), text)],
    )
}

fn page(rooms: &str, notes: &str, label: &str) -> wire::Node {
    container_with_style(
        "page",
        div().size_full().flex().flex_col().style().clone(),
        [
            part("rooms", rooms),
            part("notes", notes),
            line("label", label),
            input("composer", false, false),
        ],
    )
}

struct Seat(Entity<ViewTree>);

impl Render for Seat {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .child(gpui_kit::base::TextSelectionLayer)
            .child(
                self.0
                    .clone()
                    .cached(gpui_kit::StyleRefinement::default().size_full()),
            )
    }
}

fn seated(cx: &mut gpui_kit::TestAppContext) -> (Entity<ViewTree>, gpui_kit::VisualTestContext) {
    cx.update(gpui_kit::init);
    let window = cx.open_window(size(px(400.), px(300.)), |_, cx| {
        Seat(cx.new(|_| ViewTree::new(page("one", "two", "three"))))
    });
    let seat = window.root(cx).unwrap();
    let tree = seat.read_with(cx, |seat, _| seat.0.clone());
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    for _ in 0..3 {
        native.update(|window, cx| {
            seat.update(cx, |_, cx| cx.notify());
            tree.update(cx, |_, cx| cx.notify());
            window.draw(cx).clear(cx);
        });
        native.run_until_parked();
    }
    (tree, native)
}

fn counts(tree: &Entity<ViewTree>, native: &mut gpui_kit::VisualTestContext) -> (u64, Vec<u64>) {
    tree.read_with(native, |tree, cx| {
        let renders = tree
            .boundary_renders(cx)
            .into_iter()
            .map(|(_, renders)| renders);
        (tree.renders, renders.collect())
    })
}

fn frame(
    tree: &Entity<ViewTree>,
    next: wire::Node,
    touched: Touched,
    native: &mut gpui_kit::VisualTestContext,
) {
    native.update(|window, cx| {
        tree.update(cx, |tree, cx| tree.replace_touched(next, &[], touched, cx));
        window.draw(cx).clear(cx);
    });
    native.run_until_parked();
}

#[gpui_kit::test]
fn every_id_d_container_below_the_root_is_a_boundary(cx: &mut gpui_kit::TestAppContext) {
    let (tree, mut native) = seated(cx);
    let (_, renders) = counts(&tree, &mut native);
    assert_eq!(renders.len(), 2);
}

#[gpui_kit::test]
fn the_tree_drawn_again_draws_no_boundary(cx: &mut gpui_kit::TestAppContext) {
    let (tree, mut native) = seated(cx);
    let (tree_before, before) = counts(&tree, &mut native);
    native.update(|window, cx| {
        tree.update(cx, |_, cx| cx.notify());
        window.draw(cx).clear(cx);
    });
    native.run_until_parked();
    let (tree_after, after) = counts(&tree, &mut native);
    assert_eq!(tree_after, tree_before + 1);
    assert_eq!(after, before);
}

#[gpui_kit::test]
fn ids_two_places_share_and_what_holds_a_sheet_are_no_boundaries(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(gpui_kit::init);
    let sheet = wire::Node::Sheet {
        id: named_id("actions"),
        label: None,
        style: crate::render::plain_style(),
        detents: Vec::new(),
        on_dismiss: None,
        child: Box::new(part("inside", "one")),
    };
    let holder = container_with_style(
        "holder",
        div().h(px(60.)).style().clone(),
        [part("kept", "two"), sheet],
    );
    let root = container_with_style(
        "page",
        div().size_full().flex().flex_col().style().clone(),
        [part("twice", "three"), part("twice", "four"), holder],
    );
    let places = super::super::boundary::places(&root);
    let mut keys: Vec<String> = (places.keys())
        .map(|key| format!("{:?}", key.last()))
        .collect();
    keys.sort();
    assert_eq!(keys, [format!("{:?}", Some(named_id("kept")))]);
}

#[gpui_kit::test]
fn a_field_that_changes_draws_no_boundary_beside_it(cx: &mut gpui_kit::TestAppContext) {
    let (tree, mut native) = seated(cx);
    let field = tree.read_with(&native, |tree, _| tree.first_input_for_test().unwrap());
    let (tree_before, before) = counts(&tree, &mut native);
    for _ in 0..3 {
        native.update(|window, cx| {
            field.update(cx, |_, cx| cx.notify());
            window.draw(cx).clear(cx);
        });
        native.run_until_parked();
    }
    let (tree_after, after) = counts(&tree, &mut native);
    assert_eq!(tree_after, tree_before + 3);
    assert_eq!(after, before);
}

#[gpui_kit::test]
fn a_patch_inside_a_boundary_draws_that_boundary_alone(cx: &mut gpui_kit::TestAppContext) {
    let (tree, mut native) = seated(cx);
    let (_, before) = counts(&tree, &mut native);
    let touched = Touched::At(vec![vec![1, 0]]);
    frame(&tree, page("one", "four", "three"), touched, &mut native);
    let (_, after) = counts(&tree, &mut native);
    assert_eq!(after, [before[0], before[1] + 1]);
}

#[gpui_kit::test]
fn a_patch_outside_every_boundary_draws_none(cx: &mut gpui_kit::TestAppContext) {
    let (tree, mut native) = seated(cx);
    let (tree_before, before) = counts(&tree, &mut native);
    let touched = Touched::At(vec![vec![2]]);
    frame(&tree, page("one", "two", "five"), touched, &mut native);
    let (tree_after, after) = counts(&tree, &mut native);
    assert_eq!(tree_after, tree_before + 1);
    assert_eq!(after, before);
}

#[gpui_kit::test]
fn a_whole_frame_draws_the_boundaries_it_changed(cx: &mut gpui_kit::TestAppContext) {
    let (tree, mut native) = seated(cx);
    let (_, before) = counts(&tree, &mut native);
    frame(
        &tree,
        page("six", "two", "three"),
        Touched::Whole,
        &mut native,
    );
    let (_, after) = counts(&tree, &mut native);
    assert_eq!(after, [before[0] + 1, before[1]]);
}

#[test]
fn an_overlays_base_holds_boundaries_and_its_open_layer_none() {
    let overlay = |key: &str, children: Vec<wire::Node>| wire::Node::Overlay {
        id: named_id(key),
        label: None,
        on_dismiss: None,
        children,
        style: crate::render::test_style(div().size_full().style().clone()),
    };
    let keys = |root: &wire::Node| {
        let mut keys: Vec<String> = (super::super::boundary::places(root).keys())
            .map(|key| format!("{:?}", key.last()))
            .collect();
        keys.sort();
        keys
    };
    let closed = container_with_style(
        "root",
        div().size_full().style().clone(),
        [overlay("menus", vec![part("base", "one")])],
    );
    assert_eq!(keys(&closed), [format!("{:?}", Some(named_id("base")))]);
    let open = container_with_style(
        "root",
        div().size_full().style().clone(),
        [overlay(
            "menus",
            vec![part("base", "one"), part("menu", "two")],
        )],
    );
    assert_eq!(keys(&open), [format!("{:?}", Some(named_id("base")))]);
}
