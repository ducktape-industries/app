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
    seated_on(cx, page("one", "two", "three"))
}

fn seated_on(
    cx: &mut gpui_kit::TestAppContext,
    root: wire::Node,
) -> (Entity<ViewTree>, gpui_kit::VisualTestContext) {
    cx.update(gpui_kit::init);
    let window = cx.open_window(size(px(400.), px(300.)), |_, cx| {
        Seat(cx.new(|_| ViewTree::new(root)))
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

fn nested(inner: &str) -> wire::Node {
    container_with_style(
        "page",
        div().size_full().flex().flex_col().style().clone(),
        [
            part("rooms", "one"),
            container_with_style(
                "notes",
                div().h(px(120.)).flex().flex_col().style().clone(),
                [part("inner", inner)],
            ),
        ],
    )
}

#[gpui_kit::test]
fn a_patch_over_a_boundary_draws_each_boundary_below_it_that_changed(
    cx: &mut gpui_kit::TestAppContext,
) {
    let (tree, mut native) = seated_on(cx, nested("two"));
    let (_, before) = counts(&tree, &mut native);
    assert_eq!(before.len(), 3);
    let replaced = || Touched::At(vec![vec![1]]);
    frame(&tree, nested("four"), replaced(), &mut native);
    let (_, after) = counts(&tree, &mut native);
    assert_eq!(after, [before[0], before[1] + 1, before[2] + 1]);
    frame(&tree, nested("four"), replaced(), &mut native);
    let (_, again) = counts(&tree, &mut native);
    assert_eq!(
        again,
        [after[0], after[1] + 1, after[2]],
        "a boundary below it that drew the same is kept"
    );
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
fn every_frame_the_tree_takes_in_draws_the_tree_and_says_so(cx: &mut gpui_kit::TestAppContext) {
    let (tree, mut native) = seated(cx);
    let said = std::rc::Rc::new(std::cell::Cell::new(0));
    let count = said.clone();
    let _drawn = native.update(|_, cx| {
        cx.subscribe(&tree, move |_, _: &crate::render::Drawn, _| {
            count.set(count.get() + 1)
        })
    });
    let (tree_before, before) = counts(&tree, &mut native);
    let inside = Touched::At(vec![vec![1, 0]]);
    frame(&tree, page("one", "four", "three"), inside, &mut native);
    assert_eq!(said.get(), 1, "a patch inside a boundary");
    let nothing = Touched::At(Vec::new());
    frame(&tree, page("one", "four", "three"), nothing, &mut native);
    assert_eq!(said.get(), 2, "a frame that touched nothing");
    let (tree_after, after) = counts(&tree, &mut native);
    assert_eq!(tree_after, tree_before + 2);
    assert_eq!(after, [before[0], before[1] + 1]);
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

fn timeline_desk() -> wire::Node {
    let rows = (0..40u64)
        .map(|n| {
            let body = container_with_style(
                "body",
                div().w_full().flex().flex_col().style().clone(),
                [
                    line("author", "someone"),
                    line("text", "a message in the room"),
                ],
            );
            wire::Node::Container(view_wire::ContainerNode {
                id: Some(wire::ElementIdWire::Integer(100 + n)),
                style: crate::render::test_style(div().w_full().style().clone()),
                interactivity: Default::default(),
                children: vec![body],
            })
        })
        .collect();
    let list = wire::Node::List {
        id: named_id("messages"),
        path: vec![named_id("desk"), named_id("pane"), named_id("messages")],
        item_count: 40,
        alignment: wire::ListAlignment::Bottom,
        overdraw: 32.,
        sizing: wire::ListSizingBehavior::Auto,
        following_tail: true,
        revision: 0,
        commands: Vec::new(),
        request_handler: 41,
        scroll_handler: Some(42),
        range_start: 0,
        style: crate::render::test_style(div().w_full().flex_grow(1.).style().clone()),
        interactivity: Default::default(),
        children: rows,
    };
    let composer = area(
        "composer",
        None,
        "a draft",
        div().w_full().h(px(40.)).style().clone(),
    );
    let pane = container_with_style(
        "pane",
        div().size_full().flex().flex_col().style().clone(),
        [list, composer],
    );
    container_with_style("desk", div().size_full().style().clone(), [pane])
}

struct DeskWindow(Entity<ViewTree>);

impl Render for DeskWindow {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let seat = div()
            .size_full()
            .child(gpui_kit::base::TextSelectionLayer)
            .child(
                self.0
                    .clone()
                    .cached(gpui_kit::StyleRefinement::default().size_full()),
            );
        div()
            .size_full()
            .child(crate::render::deferred::clipped(seat.into_any_element(), 1))
    }
}

#[gpui_kit::test]
fn a_caret_blink_under_accessibility_redraws_no_row_beside_the_field(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(gpui_kit::init);
    let window = cx.open_window(size(px(400.), px(300.)), |_, cx| {
        DeskWindow(cx.new(|_| ViewTree::new(timeline_desk())))
    });
    let desk = window.root(cx).unwrap();
    let tree = desk.read_with(cx, |desk, _| desk.0.clone());
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    let draw = |native: &mut gpui_kit::VisualTestContext| {
        native.update(|window, cx| window.draw(cx).clear(cx));
        native.run_until_parked();
    };
    native.update(|window, cx| {
        window.activate_window();
        window.activate_a11y();
        desk.update(cx, |_, cx| cx.notify());
    });
    for _ in 0..3 {
        draw(&mut native);
    }
    native.update(|window, cx| window.focus_next(cx));
    draw(&mut native);
    draw(&mut native);
    let counted = |native: &mut gpui_kit::VisualTestContext| {
        tree.read_with(native, |tree, cx| (tree.renders, tree.boundary_renders(cx)))
    };
    let (tree_before, before) = counted(&mut native);
    for _ in 0..4 {
        native
            .executor()
            .advance_clock(std::time::Duration::from_millis(500));
        draw(&mut native);
    }
    let (tree_after, after) = counted(&mut native);
    assert!(tree_after > tree_before, "the caret blinks");
    let pane = vec![named_id("desk"), named_id("pane")];
    let rows = |counted: Vec<(AuthoredPath, u64)>| -> Vec<(AuthoredPath, u64)> {
        counted
            .into_iter()
            .filter(|(key, _)| *key != pane)
            .collect()
    };
    assert_eq!(
        rows(after),
        rows(before),
        "a blink redraws only the field's own path"
    );
}

fn post(key: u64, pending: bool) -> wire::Node {
    let named = |part: &str| format!("post-{key}-{part}");
    let mut card = match pending {
        true => div().w_full().h(px(30.)).opacity(0.5),
        false => div().w_full().h(px(30.)),
    };
    let card = container_with_style(
        &named("card"),
        card.style().clone(),
        [line(&named("text"), "hello")],
    );
    let body = container_with_style(&named("body"), div().w_full().style().clone(), [card]);
    container_with_style(&named("row"), div().w_full().style().clone(), [body])
}

fn posts(
    landed: usize,
    pending: bool,
    revision: u64,
    commands: Vec<wire::ListCommand>,
) -> wire::Node {
    let mut rows: Vec<wire::Node> = (0..landed as u64).map(|key| post(key, false)).collect();
    if pending {
        rows.push(post(landed as u64, true));
    }
    let list = wire::Node::List {
        id: named_id("messages"),
        path: vec![named_id("desk"), named_id("pane"), named_id("messages")],
        item_count: rows.len(),
        alignment: wire::ListAlignment::Bottom,
        overdraw: 32.,
        sizing: wire::ListSizingBehavior::Auto,
        following_tail: true,
        revision,
        commands,
        request_handler: 41,
        scroll_handler: Some(42),
        range_start: 0,
        style: crate::render::test_style(div().w_full().flex_grow(1.).style().clone()),
        interactivity: Default::default(),
        children: rows,
    };
    let composer = area(
        "composer",
        None,
        "",
        div().w_full().h(px(40.)).style().clone(),
    );
    let pane = container_with_style(
        "pane",
        div().size_full().flex().flex_col().style().clone(),
        [list, composer],
    );
    container_with_style("desk", div().size_full().style().clone(), [pane])
}

#[gpui_kit::test]
fn a_sent_post_that_lands_in_a_following_list_draws_its_card_again(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(gpui_kit::init);
    let window = cx.open_window(size(px(400.), px(300.)), |_, cx| {
        DeskWindow(cx.new(|_| ViewTree::new(posts(2, false, 0, Vec::new()))))
    });
    let desk = window.root(cx).unwrap();
    let tree = desk.read_with(cx, |desk, _| desk.0.clone());
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    let draw = |native: &mut gpui_kit::VisualTestContext| {
        native.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.simulate_next_frame(cx);
        });
        native.run_until_parked();
    };
    native.update(|window, cx| {
        window.activate_window();
        window.activate_a11y();
        desk.update(cx, |_, cx| cx.notify());
    });
    for _ in 0..3 {
        draw(&mut native);
    }
    let card = |native: &mut gpui_kit::VisualTestContext, key: u64| {
        let named = named_id(&format!("post-{key}-card"));
        tree.read_with(native, |tree, cx| {
            (tree.boundary_renders(cx).into_iter())
                .find(|(path, _)| path.last() == Some(&named))
                .map(|(_, renders)| renders)
        })
    };
    for sent in 2..5u64 {
        let arrived = vec![
            wire::ListCommand::Splice {
                start: sent as usize,
                end: sent as usize,
                count: 1,
            },
            wire::ListCommand::ScrollToEnd,
        ];
        let pending = posts(sent as usize, true, sent, arrived.clone());
        native.update(|_, cx| {
            tree.update(cx, |tree, cx| {
                tree.replace_touched(pending, &[], Touched::Whole, cx)
            })
        });
        draw(&mut native);
        draw(&mut native);
        let drawn_pending = card(&mut native, sent).expect("the pending post's card is drawn");
        let at = sent as u32;
        let landed = Touched::At(vec![vec![0, 0], vec![0, 0, at], vec![0, 0, at, 0, 0]]);
        let landing = posts(sent as usize + 1, false, sent, arrived);
        native.update(|_, cx| {
            tree.update(cx, |tree, cx| {
                tree.replace_touched(landing, &[], landed, cx)
            })
        });
        draw(&mut native);
        draw(&mut native);
        assert!(
            card(&mut native, sent) > Some(drawn_pending),
            "post {sent}: its card drew again once it landed"
        );
    }
}
