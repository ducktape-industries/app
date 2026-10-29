use super::*;

fn line(key: &str) -> wire::Node {
    wire::Node::RichText {
        id: Some(named_id(key)),
        style: crate::render::test_style(div().h(px(20.)).style().clone()),
        text: "a line".into(),
        runs: wire::RichTextRuns::Highlights(Vec::new()),
        font_family_overrides: Vec::new(),
        clickable_ranges: Vec::new(),
        on_click: None,
        on_hover: None,
        tooltip: None,
    }
}

fn scroller(key: &str, mut style: gpui_kit::StyleRefinement, lines: &[&str]) -> wire::Node {
    style.overflow.y = Some(gpui_kit::Overflow::Scroll);
    container_with_style(key, style, lines.iter().map(|key| line(key)))
}

fn page(rooms: &[&str], notes: &[&str]) -> wire::Node {
    container_with_style(
        "page",
        div().size_full().flex().flex_col().style().clone(),
        [
            scroller("rooms", div().flex_1().style().clone(), rooms),
            scroller("notes", div().style().clone(), notes),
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
        Seat(cx.new(|_| ViewTree::new(page(&["one", "two"], &["three"]))))
    });
    let seat = window.root(cx).unwrap();
    let tree = seat.read_with(cx, |seat, _| seat.0.clone());
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    for _ in 0..3 {
        native.update(|window, cx| {
            seat.update(cx, |_, cx| cx.notify());
            window.draw(cx).clear(cx);
        });
        native.run_until_parked();
    }
    (tree, native)
}

fn counts(tree: &Entity<ViewTree>, native: &mut gpui_kit::VisualTestContext) -> (u64, Vec<u64>) {
    tree.read_with(native, |tree, cx| {
        let islands = tree.islands.values().map(|island| island.read(cx).renders);
        (tree.renders, islands.collect())
    })
}

#[gpui_kit::test]
fn a_scroller_its_parent_sizes_is_an_island_and_one_its_content_sizes_is_not(
    cx: &mut gpui_kit::TestAppContext,
) {
    let (tree, native) = seated(cx);
    let islands = tree.read_with(&native, |tree, _| tree.islands.len());
    assert_eq!(islands, 1);
}

#[gpui_kit::test]
fn a_field_that_changes_draws_the_tree_and_none_of_its_islands(cx: &mut gpui_kit::TestAppContext) {
    let (tree, mut native) = seated(cx);
    let field = tree.read_with(&native, |tree, _| tree.first_input_for_test().unwrap());
    let (tree_before, islands_before) = counts(&tree, &mut native);
    for _ in 0..3 {
        native.update(|window, cx| {
            field.update(cx, |_, cx| cx.notify());
            window.draw(cx).clear(cx);
        });
        native.run_until_parked();
    }
    let (tree_after, islands_after) = counts(&tree, &mut native);
    assert_eq!(tree_after, tree_before + 3);
    assert_eq!(islands_after, islands_before);
}

#[gpui_kit::test]
fn a_change_of_the_tree_itself_draws_its_islands_again(cx: &mut gpui_kit::TestAppContext) {
    let (tree, mut native) = seated(cx);
    let (_, islands_before) = counts(&tree, &mut native);
    native.update(|window, cx| {
        tree.update(cx, |_, cx| cx.notify());
        window.draw(cx).clear(cx);
    });
    native.run_until_parked();
    let (_, islands_after) = counts(&tree, &mut native);
    let again: Vec<u64> = islands_before.iter().map(|renders| renders + 1).collect();
    assert_eq!(islands_after, again);
}

fn frame(tree: &Entity<ViewTree>, next: wire::Node, native: &mut gpui_kit::VisualTestContext) {
    native.update(|window, cx| {
        tree.update(cx, |tree, cx| tree.replace(next, &[], cx));
        window.draw(cx).clear(cx);
    });
    native.run_until_parked();
}

#[gpui_kit::test]
fn a_frame_that_changes_only_outside_an_island_draws_the_tree_and_reuses_the_island(
    cx: &mut gpui_kit::TestAppContext,
) {
    let (tree, mut native) = seated(cx);
    let (tree_before, islands_before) = counts(&tree, &mut native);
    frame(&tree, page(&["one", "two"], &["four"]), &mut native);
    let (tree_after, islands_after) = counts(&tree, &mut native);
    assert_eq!(tree_after, tree_before + 1);
    assert_eq!(islands_after, islands_before);
}

#[gpui_kit::test]
fn a_frame_that_changes_an_island_draws_that_island_again(cx: &mut gpui_kit::TestAppContext) {
    let (tree, mut native) = seated(cx);
    let (_, islands_before) = counts(&tree, &mut native);
    frame(&tree, page(&["one", "five"], &["three"]), &mut native);
    let (_, islands_after) = counts(&tree, &mut native);
    let again: Vec<u64> = islands_before.iter().map(|renders| renders + 1).collect();
    assert_eq!(islands_after, again);
}
