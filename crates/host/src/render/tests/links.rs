//! A rich text's links are one Tab stop: the arrows pick one, Enter presses
//! it as a pointer would, Tab moves on. A reader is told of each where its
//! words are drawn.
use super::heard::told_to_a_reader;
use super::*;
use gpui_kit::accesskit::{Action, ActionRequest, NodeId, Role, TreeId};

pub(super) fn open(
    cx: &mut gpui_kit::TestAppContext,
    root: wire::Node,
) -> (Entity<ViewTree>, gpui_kit::VisualTestContext) {
    cx.update(gpui_kit::init);
    let window = cx.open_window(size(px(400.), px(300.)), |_, _| ViewTree::new(root));
    let tree = window.root(cx).unwrap();
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    native.update(|window, cx| {
        crate::render::draw_frame(window, cx);
        crate::render::draw_frame(window, cx);
    });
    (tree, native)
}

pub(super) fn press(
    tree: &Entity<ViewTree>,
    native: &mut gpui_kit::VisualTestContext,
    stroke: &'static str,
) -> Option<String> {
    native.update(|window, cx| match stroke {
        "tab" => window.focus_next(cx),
        _ => {
            window.dispatch_keystroke(Keystroke::parse(stroke).unwrap(), cx);
        }
    });
    native.run_until_parked();
    native.update(|window, cx| {
        crate::render::draw_frame(window, cx);
        let tree = tree.read(cx);
        match tree
            .links
            .values()
            .find(|links| links.focus.is_focused(window))
        {
            Some(links) => Some(format!("link {}", links.picked.get())),
            None => keys_at(tree, window),
        }
    })
}

#[gpui_kit::test]
fn tab_reaches_the_links_the_arrows_pick_one_and_enter_presses_it(
    cx: &mut gpui_kit::TestAppContext,
) {
    let root = axis_container("root", Axis::Column, [rich(), button("next", "Next")]);
    let (tree, mut native) = open(cx, root);
    let (events, _subscription) = emitted(&tree, &mut native);
    let mut press = |stroke| press(&tree, &mut native, stroke);
    assert_eq!(press("tab").as_deref(), Some("link 0"));
    assert_eq!(press("right").as_deref(), Some("link 1"));
    assert_eq!(press("right").as_deref(), Some("link 1"));
    assert_eq!(press("home").as_deref(), Some("link 0"));
    assert_eq!(press("end").as_deref(), Some("link 1"));
    assert_eq!(press("left").as_deref(), Some("link 0"));
    assert_eq!(press("left").as_deref(), Some("link 0"));
    assert_eq!(press("down").as_deref(), Some("link 1"));
    assert_eq!(press("up").as_deref(), Some("link 0"));
    assert!(events.borrow().is_empty(), "picking presses nothing");
    press("enter");
    assert_eq!(
        events.borrow().as_slice(),
        [wire::Event::Select {
            handler: 72,
            index: 0
        }]
    );
    assert_eq!(
        press("tab").as_deref(),
        Some("root/next"),
        "one Tab stop, not one per link: Tab leaves the text"
    );
    tree.read_with(&native, |tree, _| {
        assert!(
            tree.take_activation().is_some(),
            "Enter is a real gesture, as a click is"
        );
    });
}

#[gpui_kit::test]
fn the_keys_arriving_at_the_links_redraw_a_cached_view(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let root = axis_container("root", Axis::Column, [rich(), button("next", "Next")]);
    let window = cx.open_window(size(px(400.), px(300.)), |_, cx| {
        Seat(cx.new(|_| ViewTree::new(root)))
    });
    let seat = window.root(cx).unwrap();
    let tree = seat.read_with(cx, |seat, _| seat.0.clone());
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    let settle = |native: &mut gpui_kit::VisualTestContext| {
        for _ in 0..3 {
            native.update(|window, cx| {
                seat.update(cx, |_, cx| cx.notify());
                window.draw(cx).clear(cx);
            });
            native.run_until_parked();
        }
        tree.read_with(native, |tree, _| tree.renders)
    };
    let still = settle(&mut native);
    assert_eq!(settle(&mut native), still, "a still view replays");
    native.update(|window, cx| window.focus_next(cx));
    let arrived = settle(&mut native);
    assert!(arrived > still, "the keys arriving redraw");
    assert_eq!(settle(&mut native), arrived, "then the view is still again");
    native.update(|window, cx| window.focus_next(cx));
    assert!(settle(&mut native) > arrived, "the keys leaving redraw");
}

#[gpui_kit::test]
fn a_rich_text_without_links_is_no_tab_stop(cx: &mut gpui_kit::TestAppContext) {
    let wire::Node::RichText {
        id,
        style,
        text,
        runs,
        font_family_overrides,
        ..
    } = rich()
    else {
        unreachable!()
    };
    let plain = wire::Node::RichText {
        id,
        style,
        text,
        runs,
        font_family_overrides,
        clickable_ranges: Vec::new(),
        on_click: None,
        on_hover: None,
        tooltip: None,
        code_line: None,
        language: None,
        marks: Default::default(),
        drawn_ranges: Default::default(),
        children: Vec::new(),
        aux_ranges: Default::default(),
    };
    let (tree, mut native) = open(cx, plain);
    assert_eq!(press(&tree, &mut native, "tab"), None);
    assert!(native.update(|window, cx| window.focused(cx)).is_none());
}

#[gpui_kit::test]
fn space_on_a_link_box_presses_its_link_and_does_not_reach_the_composite_around_it(
    cx: &mut gpui_kit::TestAppContext,
) {
    const KEYS: u32 = 9;
    let mut grid = axis_container("messages", Axis::Column, [rich()]);
    if let wire::Node::Container(view_wire::ContainerNode { interactivity, .. }) = &mut grid {
        let interactivity = interactivity.get_or_insert_default();
        interactivity.role = Some(gpui_kit::Role::Grid);
        interactivity.aria.label = Some("Messages".into());
        interactivity.focusable = true;
        interactivity.tab_stop = Some(true);
        interactivity.on_key_down = Some(KEYS);
    }
    let (tree, mut native) = open(cx, grid);
    let (events, _subscription) = emitted(&tree, &mut native);
    assert_eq!(
        press(&tree, &mut native, "tab").as_deref(),
        Some("messages")
    );
    assert_eq!(press(&tree, &mut native, "tab").as_deref(), Some("link 0"));
    press(&tree, &mut native, "space");
    press(&tree, &mut native, "x");
    let heard: Vec<String> = events
        .borrow()
        .iter()
        .filter_map(|event| match event {
            wire::Event::KeyDown {
                handler: KEYS,
                event,
                ..
            } => Some(event.clone().into_gpui().keystroke.key),
            wire::Event::Select { handler: 72, index } => Some(format!("link {index}")),
            _ => None,
        })
        .collect();
    assert_eq!(
        heard,
        ["link 0", "x"],
        "Space pressed the link and stayed in the box"
    );
}

/// A link as a reader is told of it.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct ToldLink {
    pub(super) id: NodeId,
    pub(super) words: String,
    pub(super) stands: Bounds<Pixels>,
}

pub(super) fn links_told(native: &mut gpui_kit::VisualTestContext) -> Vec<ToldLink> {
    native.run_until_parked();
    native.update(|window, cx| {
        crate::render::draw_frame(window, cx);
        let scale = f64::from(window.scale_factor());
        let logical = |edge: f64| px((edge / scale) as f32);
        let tree = window.sent_a11y_tree().expect("a tree");
        let nodes: std::collections::HashMap<_, _> = tree.nodes.iter().cloned().collect();
        let read = (tree.nodes.iter()).flat_map(|(_, node)| node.children());
        let links = (read.map(|id| (id, &nodes[id]))).filter(|(_, node)| node.role() == Role::Link);
        let told = links.map(|(id, node)| {
            let at = node.bounds().expect("a link says where it stands");
            ToldLink {
                id: *id,
                words: node.label().expect("a link has words").to_owned(),
                stands: Bounds::from_corners(
                    point(logical(at.x0), logical(at.y0)),
                    point(logical(at.x1), logical(at.y1)),
                ),
            }
        });
        told.collect()
    })
}

pub(super) fn linked(text: &str, links: &[&str], style: gpui_kit::StyleRefinement) -> wire::Node {
    let mut linked = rich();
    let wire::Node::RichText {
        text: written,
        style: drawn,
        clickable_ranges,
        ..
    } = &mut linked
    else {
        unreachable!()
    };
    let range = |link: &&str| {
        let start = text.find(link).expect("the text holds its links");
        start..start + link.len()
    };
    *clickable_ranges = links.iter().map(range).collect();
    *written = text.into();
    *drawn = crate::render::test_style(style);
    linked
}

fn each_is_pressed_in_the_middle_of_its_box(
    links: &[ToldLink],
    events: &RefCell<Vec<wire::Event>>,
    native: &mut gpui_kit::VisualTestContext,
) {
    for (index, link) in links.iter().enumerate() {
        let middle = link.stands.center();
        native.simulate_mouse_move(middle, None, Default::default());
        native.simulate_click(middle, Default::default());
        native.update(crate::render::draw_frame);
        let pressed = wire::Event::Select {
            handler: 72,
            index: index as u32,
        };
        assert_eq!(events.take(), [pressed], "{link:?}");
    }
}

#[gpui_kit::test]
fn every_link_is_pressed_in_the_middle_of_its_box_at_any_width(cx: &mut gpui_kit::TestAppContext) {
    let text = "Read the plan for the whole of the spring and then the code of the app";
    let said = ["the plan for the whole of the spring", "the code"];
    let paragraph = linked(text, &said, div().w_full().style().clone());
    let (tree, mut native) = open(cx, axis_container("root", Axis::Column, [paragraph]));
    let (events, _subscription) = emitted(&tree, &mut native);
    native.update(|window, _| window.simulate_a11y());
    let wide = links_told(&mut native);
    assert_eq!(
        wide.iter().map(|link| &link.words).collect::<Vec<_>>(),
        said
    );
    let line = wide[0].stands.size.height;
    let mut lines_told = std::collections::BTreeSet::new();
    for width in (60..=700).step_by(16) {
        native.simulate_resize(size(px(width as f32), px(600.)));
        let links = links_told(&mut native);
        let ids = |links: &[ToldLink]| links.iter().map(|link| link.id).collect::<Vec<_>>();
        assert_eq!(ids(&links), ids(&wide), "each is the same link at {width}");
        each_is_pressed_in_the_middle_of_its_box(&links, &events, &mut native);
        lines_told.insert((links[0].stands.size.height / line).round() as usize);
    }
    assert!(lines_told.contains(&1), "{lines_told:?}");
    let most = lines_told.last().copied();
    assert!(most > Some(2), "one node for all its lines: {lines_told:?}");
}

#[gpui_kit::test]
fn the_link_the_arrows_picked_is_the_one_a_reader_is_on(cx: &mut gpui_kit::TestAppContext) {
    let root = axis_container("root", Axis::Column, [rich(), button("next", "Next")]);
    let (tree, mut native) = open(cx, root);
    let (events, _subscription) = emitted(&tree, &mut native);
    native.update(|window, _| window.simulate_a11y());
    let before = links_told(&mut native);
    let read_aloud = told_to_a_reader(&mut native).read_aloud();
    for (stroke, words) in [("tab", "the docs"), ("right", "the code")] {
        press(&tree, &mut native, stroke);
        let told = told_to_a_reader(&mut native);
        assert_eq!(told.focused().expect("the keys are on it")["label"], words);
        assert_eq!(
            told.read_aloud(),
            read_aloud,
            "read in the text's own order"
        );
        assert_eq!(links_told(&mut native), before, "each is where it was");
    }
    let click = ActionRequest {
        action: Action::Click,
        target_tree: TreeId::ROOT,
        target_node: before[1].id,
        data: None,
    };
    native.update(|window, cx| window.simulate_a11y_action(click, cx));
    let pressed = wire::Event::Select {
        handler: 72,
        index: 1,
    };
    assert_eq!(events.take(), [pressed]);
}

struct BelowTheFold(Entity<ViewTree>);

impl Render for BelowTheFold {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let kept = gpui_kit::StyleRefinement::default().w_full().h(px(60.));
        (div().id("page").size_full().overflow_y_scroll())
            .child(div().h(px(900.)))
            .child(self.0.clone().cached(kept))
            .child(div().h(px(900.)))
    }
}

#[gpui_kit::test]
fn a_reader_brings_a_link_out_of_sight_to_where_it_is_pressed(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let window = cx.open_window(size(px(400.), px(300.)), |_, cx| {
        BelowTheFold(cx.new(|_| ViewTree::new(rich())))
    });
    let page = window.root(cx).unwrap();
    let tree = page.read_with(cx, |page, _| page.0.clone());
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    let (events, _subscription) = emitted(&tree, &mut native);
    native.update(|window, _| window.simulate_a11y());
    let below = links_told(&mut native);
    assert!(below[1].stands.top() >= px(900.), "{below:?}");
    let show = ActionRequest {
        action: Action::ScrollIntoView,
        target_tree: TreeId::ROOT,
        target_node: below[1].id,
        data: None,
    };
    native.update(|window, cx| window.simulate_a11y_action(show, cx));
    let shown = links_told(&mut native);
    assert_eq!(shown[1].stands.bottom(), px(300.), "{shown:?}");
    each_is_pressed_in_the_middle_of_its_box(&shown, &events, &mut native);
}

#[gpui_kit::test]
fn a_link_cut_off_with_its_text_is_told_with_no_size(cx: &mut gpui_kit::TestAppContext) {
    let cut = div().w(px(100.)).truncate().style().clone();
    let text = "Read the docs or any of the rest of what is written of the code";
    let paragraph = linked(text, &["the docs", "the code"], cut);
    let (_tree, mut native) = open(cx, axis_container("root", Axis::Column, [paragraph]));
    native.update(|window, _| window.simulate_a11y());
    let links = links_told(&mut native);
    let [drawn, left_out] = links.as_slice() else {
        panic!("{links:?}");
    };
    assert!(drawn.stands.size.width > px(0.), "{drawn:?}");
    assert_eq!(left_out.stands.size, Size::default(), "{left_out:?}");
}
