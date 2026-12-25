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
        code_line: None,
        language: None,
        marks: Default::default(),
    }
}

fn list(key: &str, sizing: wire::ListSizingBehavior, rows: Vec<wire::Node>) -> wire::Node {
    wire::Node::List {
        id: named_id(key),
        path: vec![named_id(key)],
        item_count: rows.len(),
        alignment: wire::ListAlignment::Top,
        overdraw: 0.,
        sizing,
        following_tail: false,
        revision: 0,
        commands: Vec::new(),
        request_handler: 41,
        scroll_handler: None,
        range_start: 0,
        style: crate::render::test_style(div().w_full().h(px(60.)).style().clone()),
        interactivity: Default::default(),
        children: rows,
    }
}

fn part(key: &str, text: &str) -> wire::Node {
    list(
        key,
        wire::ListSizingBehavior::Auto,
        vec![line(&format!("{key}-line"), text)],
    )
}

fn owners(root: &wire::Node) -> Vec<String> {
    let mut keys: Vec<String> = (super::super::boundary::Places::of(root, &Default::default())
        .owners
        .keys())
    .map(|key| format!("{:?}", key.last()))
    .collect();
    keys.sort();
    keys
}

fn named<const N: usize>(keys: [&str; N]) -> Vec<String> {
    keys.map(|key| format!("{:?}", Some(named_id(key)))).into()
}

fn page(rooms: &str, notes: &str, label: &str) -> wire::Node {
    container_with_style(
        "page",
        div().size_full().flex().flex_col().style().clone(),
        [
            line("rooms", rooms),
            line("notes", notes),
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

#[test]
fn every_list_and_every_named_box_below_the_root_draws_on_its_own() {
    let root = container_with_style(
        "page",
        div().size_full().flex().flex_col().style().clone(),
        [
            part("rooms", "one"),
            list(
                "inferred",
                wire::ListSizingBehavior::Infer,
                vec![line("two", "two")],
            ),
            container_with_style("box", div().h(px(60.)).style().clone(), [line("x", "x")]),
            wire::Node::Container(view_wire::ContainerNode {
                id: None,
                style: crate::render::plain_style(),
                interactivity: Default::default(),
                children: vec![line("y", "y")],
            }),
        ],
    );
    assert_eq!(owners(&root), named(["box", "inferred", "rooms"]));
}

#[test]
fn two_nodes_at_one_path_and_what_a_sheet_holds_are_drawn_by_what_is_around_them() {
    let sheet = wire::Node::Sheet {
        id: named_id("actions"),
        label: None,
        style: crate::render::plain_style(),
        detents: Vec::new(),
        on_dismiss: None,
        child: Box::new(part("inside", "one")),
        docks_below: None,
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
    assert_eq!(owners(&root), named(["holder", "kept"]));
}

#[test]
fn an_overlay_and_what_its_base_holds_are_owners_and_its_open_layer_holds_none() {
    let overlay = |key: &str, children: Vec<wire::Node>| wire::Node::Overlay {
        id: named_id(key),
        label: None,
        on_dismiss: None,
        children,
        style: crate::render::test_style(div().size_full().style().clone()),
    };
    let closed = container_with_style(
        "root",
        div().size_full().style().clone(),
        [overlay("menus", vec![part("base", "one")])],
    );
    assert_eq!(owners(&closed), named(["base", "menus"]));
    let open = container_with_style(
        "root",
        div().size_full().style().clone(),
        [overlay(
            "menus",
            vec![part("base", "one"), part("menu", "two")],
        )],
    );
    assert_eq!(owners(&open), named(["base", "menus"]));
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
    let before = tree.read_with(&native, |tree, _| tree.renders);
    let inside = Touched::At(vec![vec![1]]);
    frame(&tree, page("one", "four", "three"), inside, &mut native);
    assert_eq!(said.get(), 1, "a patch");
    let nothing = Touched::At(Vec::new());
    frame(&tree, page("one", "four", "three"), nothing, &mut native);
    assert_eq!(said.get(), 2, "a frame that touched nothing");
    let after = tree.read_with(&native, |tree, _| tree.renders);
    assert_eq!(after, before + 2);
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
fn a_sent_post_that_lands_in_a_following_list_draws_its_list_again(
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
        desk.update(cx, |_, cx| cx.notify());
    });
    for _ in 0..3 {
        draw(&mut native);
    }
    let messages = named_id("messages");
    let owner = |native: &mut gpui_kit::VisualTestContext| {
        tree.read_with(native, |tree, cx| {
            (tree.boundary_renders(cx).into_iter())
                .find(|(path, _)| path.last() == Some(&messages))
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
        let drawn_pending = owner(&mut native).expect("the list owns its rows");
        let at = sent as u32;
        let landed = Touched::At(vec![vec![0, 0, at, 0, 0]]);
        let landing = posts(sent as usize + 1, false, sent, arrived);
        native.update(|_, cx| {
            tree.update(cx, |tree, cx| {
                tree.replace_touched(landing, &[], landed, cx)
            })
        });
        draw(&mut native);
        draw(&mut native);
        assert!(
            owner(&mut native) > Some(drawn_pending),
            "post {sent}: the list drew again once its card landed"
        );
    }
}

#[test]
fn a_frame_is_covered_by_what_opens_over_it_and_never_by_what_holds_it() {
    let frame = || wire::Node::Embed {
        shares_layer: false,
        id: named_id("frame"),
        link: "test:frame".into(),
        style: crate::render::plain_style(),
        given: Vec::new(),
        on_ask: None,
        on_stopped: None,
        flows: false,
        retired_lend: false,
        fits: false,
        body: true,
    };
    let words = || line("words", "words");
    let sheet = |key: &str, child: wire::Node| wire::Node::Sheet {
        id: named_id(key),
        label: Some("Sheet".into()),
        style: crate::render::plain_style(),
        detents: Vec::new(),
        on_dismiss: None,
        child: Box::new(child),
        docks_below: None,
    };
    let dialog = |under: wire::Node, over: wire::Node| wire::Node::Overlay {
        id: named_id("dialog"),
        label: Some("Dialog".into()),
        style: crate::render::plain_style(),
        on_dismiss: None,
        children: vec![under, over],
    };
    let alone = vec![frame()];
    let under_a_sheet = vec![frame(), sheet("a", words())];
    let in_a_sheet = vec![words(), sheet("a", frame())];
    let in_the_lower_sheet = vec![sheet("a", frame()), sheet("b", words())];
    let in_the_upper_sheet = vec![sheet("a", words()), sheet("b", frame())];
    let under_a_dialog = vec![dialog(frame(), words())];
    let in_a_dialog = vec![dialog(words(), frame())];
    let in_a_dialog_over_a_sheet = vec![dialog(sheet("a", words()), frame())];
    let in_a_sheet_under_a_dialog = vec![dialog(sheet("a", frame()), words())];
    let cases = [
        ("alone", alone, false),
        ("under a sheet", under_a_sheet, true),
        ("in a sheet", in_a_sheet, false),
        ("in the lower sheet", in_the_lower_sheet, true),
        ("in the upper sheet", in_the_upper_sheet, false),
        ("under a dialog", under_a_dialog, true),
        ("in a dialog", in_a_dialog, false),
        ("in a dialog over a sheet", in_a_dialog_over_a_sheet, false),
        ("in a sheet under a dialog", in_a_sheet_under_a_dialog, true),
    ];
    for (case, children, covered) in cases {
        let root = container_with_style("root", div().style().clone(), children);
        let places = super::super::boundary::Places::of(&root, &Default::default());
        let mut frames = Vec::new();
        crate::render::walk_authored_paths(&root, None, &mut Vec::new(), &mut |node, path| {
            if matches!(node, wire::Node::Embed { .. }) {
                frames.push(places.covers_frame(path));
            }
        });
        assert_eq!(frames, [covered], "{case}");
    }
}
