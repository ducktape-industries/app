use super::*;
use gpui_kit::relative;

pub(super) fn variable_list_node(
    count: usize,
    alignment: wire::ListAlignment,
    range_start: usize,
    rows: Vec<wire::Node>,
) -> wire::Node {
    let mut style = gpui_kit::StyleRefinement::default();
    style.size.width = Some(relative(1.).into());
    style.size.height = Some(relative(1.).into());
    wire::Node::List {
        id: named_id("messages"),
        path: vec![named_id("room"), named_id("messages")],
        item_count: count,
        alignment,
        overdraw: 32.,
        sizing: wire::ListSizingBehavior::Auto,
        following_tail: alignment == wire::ListAlignment::Bottom,
        revision: 0,
        commands: Vec::new(),
        request_handler: 41,
        scroll_handler: Some(42),
        range_start,
        style: crate::render::test_style(style),
        interactivity: Default::default(),
        children: rows,
    }
}

fn fixed_row(id: u64, height: f32, color: u32) -> wire::Node {
    let mut style = gpui_kit::StyleRefinement::default().h(px(height)).w_full();
    style.background = Some(rgb(color).into());
    wire::Node::Container(view_wire::ContainerNode {
        id: Some(wire::ElementIdWire::Integer(id)),
        style: crate::render::test_style(style),
        interactivity: Default::default(),
        children: vec![],
    })
}

fn scroll_in_phone_list(native: &mut gpui_kit::VisualTestContext, x: f32, y: f32) {
    native.simulate_event(gpui_kit::ScrollEvent {
        position: point(px(150.), px(400.)),
        delta: gpui_kit::ScrollDelta::Lines(point(x, y)),
        ..Default::default()
    });
    native.update(crate::render::draw_frame);
}

fn vertical_thumb(native: &mut gpui_kit::VisualTestContext) -> (f32, f32) {
    native.update(|window, _| {
        let scale = window.scale_factor();
        let thumb = window
            .painted_quads()
            .into_iter()
            .find(|quad| {
                let width = quad.bounds.size.width.0 / scale;
                let height = quad.bounds.size.height.0 / scale;
                let visible = quad.background.as_solid().is_some_and(|color| color.a > 0.);
                visible && width <= 16. && height > 16. && height < 844.
            })
            .expect("a visible vertical thumb while scrolling");
        (thumb.bounds.right().0 / scale, thumb.bounds.top().0 / scale)
    })
}

#[gpui_kit::test]
fn the_thumb_stays_at_the_visible_edge_as_a_list_moves_sideways(cx: &mut gpui_kit::TestAppContext) {
    crate::contract::testing::touch_first_for_test(true);
    cx.update(gpui_kit::init);
    cx.update(|cx| cx.set_reduce_motion(true));
    for (width, edge) in [(740., 350.), (310., 310.)] {
        let rows = (0..80).map(|i| fixed_row(i, 40., 0x00ff00)).collect();
        let mut list = variable_list_node(80, wire::ListAlignment::Top, 0, rows);
        let wire::Node::List { style, .. } = &mut list else {
            unreachable!()
        };
        *style = crate::render::test_style(sized_style(Some(fixed(width)), Some(fill())));
        let mut room = div().w(px(350.)).h_full().flex();
        let sideways = width > edge;
        if sideways {
            room.style().overflow.x = Some(gpui_kit::Overflow::Scroll);
        }
        let root = container_with_style("room", room.style().clone(), [list]);
        let window = cx.open_window(size(px(390.), px(844.)), |_, _| ViewTree::new(root));
        let tree = window.root(cx).unwrap();
        let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
        native.update(crate::render::draw_frame);
        native.update(crate::render::draw_frame);
        scroll_in_phone_list(&mut native, 0., -3.);
        let (right, top) = vertical_thumb(&mut native);
        assert!((edge - 16.0..=edge).contains(&right), "{right} at {edge}");
        if sideways {
            scroll_in_phone_list(&mut native, -100., 0.);
            scroll_in_phone_list(&mut native, 0., -3.);
            let offset = tree.read_with(&native, |tree, _| {
                tree.scrolls[&vec![named_id("room")]].handle.offset()
            });
            assert_eq!(offset.x, px(edge - width), "the far end of the rows");
            let (after, lower) = vertical_thumb(&mut native);
            assert_eq!(after, right);
            assert!(lower > top, "the thumb moved down: {top} to {lower}");
        }
    }
    crate::contract::testing::touch_first_for_test(false);
}

#[gpui_kit::test]
fn native_variable_list_measures_different_heights_and_keeps_slot_clip(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(gpui_kit::init);
    let root = variable_list_node(
        3,
        wire::ListAlignment::Top,
        0,
        vec![
            fixed_row(10, 20., 0xff0000),
            fixed_row(11, 60., 0x00ff00),
            fixed_row(12, 100., 0x0000ff),
        ],
    );
    let window = cx.open_window(size(px(200.), px(120.)), |_, _| ViewTree::new(root));
    let tree = window.root(cx).unwrap();
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    native.update(crate::render::draw_frame);
    tree.read_with(&native, |tree, _| {
        let list = tree
            .variable_lists
            .values()
            .next()
            .expect("native list state");
        assert_eq!(list.state.bounds_for_item(0).unwrap().size.height, px(20.));
        assert_eq!(list.state.bounds_for_item(1).unwrap().size.height, px(60.));
        assert_eq!(list.state.bounds_for_item(2).unwrap().size.height, px(100.));
    });
    native.update(|window, _| {
        let bound = gpui_kit::ScaledPixels(200. * window.scale_factor());
        for quad in window.painted_quads() {
            assert!(quad.content_mask.bounds.right() <= bound);
        }
    });
}

/// Seats `root` in a window of this size, and answers what its lists asked the view for from their
/// first drawing on.
fn seated_asking(
    root: wire::Node,
    size: gpui_kit::Size<gpui_kit::Pixels>,
    cx: &mut gpui_kit::TestAppContext,
) -> (
    Entity<ViewTree>,
    gpui_kit::VisualTestContext,
    Vec<wire::ListRequest>,
) {
    struct Host {
        tree: Entity<ViewTree>,
        _subscription: Subscription,
    }
    impl Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().child(self.tree.clone())
        }
    }
    let events = Rc::new(RefCell::new(Vec::new()));
    let received = events.clone();
    let window = cx.open_window(size, |_, cx| {
        let tree = cx.new(|_| ViewTree::new(root));
        let subscription = cx.subscribe(&tree, move |_, _, event: &wire::Event, _| {
            received.borrow_mut().push(event.clone());
        });
        Host {
            tree,
            _subscription: subscription,
        }
    });
    let tree = window
        .root(cx)
        .unwrap()
        .read_with(cx, |host, _| host.tree.clone());
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    native.update(|window, cx| {
        crate::render::draw_frame(window, cx);
        window.simulate_next_frame(cx);
        crate::render::draw_frame(window, cx);
    });
    native.run_until_parked();
    let requests = events
        .borrow()
        .iter()
        .filter_map(|event| match event {
            wire::Event::ListRequest { request, .. } => Some(*request),
            _ => None,
        })
        .collect();
    (tree, native, requests)
}

/// A bottom-anchored list whose rows the view sent do not reach as far as
/// its overdraw past the top of the viewport: it asks for the row missing
/// there once, in one bounded request; the rows it has are the tail, drawn
/// from the bottom.
#[gpui_kit::test]
fn missing_far_rows_emit_one_bounded_request_and_bottom_anchor_uses_tail_rows(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(gpui_kit::init);
    let root = filed_where_it_stands(variable_list_node(
        2_000,
        wire::ListAlignment::Bottom,
        1_998,
        vec![
            fixed_row(1998, 48., 0x111111),
            fixed_row(1999, 96., 0x222222),
        ],
    ));
    let (tree, native, requests) = seated_asking(root, size(px(240.), px(120.)), cx);
    assert_eq!(
        requests,
        [wire::ListRequest {
            start: 1_997,
            end: 1_998,
        }],
        "the row within the overdraw that the view did not send, asked for once"
    );
    tree.read_with(&native, |tree, _| {
        let list = tree.variable_lists.values().next().unwrap();
        let path = tree.variable_lists.keys().next().unwrap();
        let sent = tree.tree.find(path).unwrap();
        let row = |index| super::super::variable_list::row(sent, index);
        let id = |index| row(index).and_then(wire::Node::identity);
        assert_eq!(id(1_998), Some(&wire::ElementIdWire::Integer(1998)));
        assert!(row(1_999).is_some());
        assert!(list.state.logical_scroll_top().item_ix >= 1_998);
    });
}

#[gpui_kit::test]
fn accepted_frames_retain_anonymous_list_scroll(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let root = axis_container(
        "room",
        Axis::Column,
        [variable_list_node(
            3,
            wire::ListAlignment::Top,
            0,
            vec![
                fixed_row(10, 20., 0xff0000),
                fixed_row(11, 60., 0x00ff00),
                fixed_row(12, 100., 0x0000ff),
            ],
        )],
    );
    let window = cx.open_window(size(px(200.), px(120.)), |_, _| ViewTree::new(root.clone()));
    let tree = window.root(cx).unwrap();
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    native.update(crate::render::draw_frame);
    native.update(|_, cx| {
        tree.update(cx, |tree, cx| {
            let state = tree.variable_lists.values().next().unwrap().state.clone();
            state.scroll_to(gpui_kit::ListOffset {
                item_ix: 1,
                offset_in_item: px(3.),
            });
            let before = state.logical_scroll_top();
            tree.replace(root.clone(), &[], cx);
            let retained = tree
                .variable_lists
                .values()
                .next()
                .expect("anonymous List remains mounted");
            assert_eq!(retained.state.logical_scroll_top().item_ix, before.item_ix);
            assert_eq!(
                retained.state.logical_scroll_top().offset_in_item,
                before.offset_in_item
            );
            tree.replace(wire::Node::empty(), &[], cx);
            assert!(
                tree.variable_lists.is_empty(),
                "unmounted List state is retired"
            );
        })
    });
}

#[gpui_kit::test]
fn a_list_reports_the_rows_in_sight_even_as_new_rows_arrive(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let page = |added: usize, revision: u64, commands: Vec<wire::ListCommand>| {
        let mut rows = vec![fixed_row(0, 20., 0x404040)];
        rows.extend((0..added).rev().map(|i| {
            let height = if i == 0 { 20. } else { 10. };
            fixed_row(200 + i as u64, height, 0x0000ff)
        }));
        rows.extend((1..145).map(|i| fixed_row(i, 20., 0x404040)));
        let mut list = variable_list_node(rows.len(), wire::ListAlignment::Top, 0, rows);
        if let wire::Node::List {
            revision: at,
            commands: sent,
            ..
        } = &mut list
        {
            *at = revision;
            *sent = commands;
        }
        let style = div().w(px(200.)).h(px(280.)).style().clone();
        container_with_style("room", style, [list])
    };
    let window = cx.open_window(size(px(200.), px(280.)), |_, _| {
        ViewTree::new(page(0, 0, vec![]))
    });
    let tree = window.root(cx).unwrap();
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    let (events, _subscription) = emitted(&tree, &mut native);
    for next in [
        page(1, 1, vec![splice(1, 1)]),
        page(5, 2, vec![splice(1, 4)]),
    ] {
        native.update(|window, cx| {
            crate::render::draw_frame(window, cx);
            tree.update(cx, |tree, cx| tree.replace(next, &[], cx));
            window.simulate_next_frame(cx);
        });
    }
    laid_out(&mut native);
    native.update(|window, cx| _ = window.simulate_next_frame(cx));
    let reports: Vec<_> = events
        .borrow()
        .iter()
        .filter_map(|event| match event {
            wire::Event::ListScroll { handler: 42, event } => {
                Some((event.count, event.visible_start..event.visible_end))
            }
            _ => None,
        })
        .collect();
    assert_eq!(reports, [(145, 0..14), (146, 0..14), (150, 0..16)]);
}

/// A view's `scroll_to` (no wheel, no drag) reports once where the list
/// settled: the visible range reaches the end; nothing more is reported
/// while the list stands still.
#[gpui_kit::test]
fn a_programmatic_scroll_reports_where_the_list_settled(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let rows = (0..40)
        .map(|index| fixed_row(100 + index, 20., 0x404040))
        .collect();
    let root = container_with_style(
        "room",
        div().w(px(200.)).h(px(120.)).style().clone(),
        [variable_list_node(40, wire::ListAlignment::Top, 0, rows)],
    );
    let window = cx.open_window(size(px(200.), px(120.)), |_, _| ViewTree::new(root));
    let tree = window.root(cx).unwrap();
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    let (events, _subscription) = emitted(&tree, &mut native);
    let frame = |native: &mut gpui_kit::VisualTestContext| {
        native.update(|window, cx| {
            crate::render::draw_frame(window, cx);
            window.simulate_next_frame(cx);
        });
    };
    frame(&mut native);
    let scrolls = |events: &Rc<RefCell<Vec<wire::Event>>>| -> Vec<wire::ListScroll> {
        events
            .borrow()
            .iter()
            .filter_map(|event| match event {
                wire::Event::ListScroll { handler: 42, event } => Some(event.clone()),
                _ => None,
            })
            .collect()
    };
    // the mount's own report: the top six rows
    let mounted = scrolls(&events);
    assert_eq!(mounted.len(), 1);
    assert_eq!(
        (mounted[0].visible_start, mounted[0].is_scrolled),
        (0, false)
    );
    events.borrow_mut().clear();
    native.update(|_, cx| {
        tree.update(cx, |tree, cx| {
            let (key, list) = tree.variable_lists.iter().next().unwrap();
            let (key, state) = (key.clone(), list.state.clone());
            state.scroll_to(gpui_kit::ListOffset {
                item_ix: 39,
                offset_in_item: px(0.),
            });
            tree.touch(&key, cx);
        })
    });
    frame(&mut native);
    let settled = scrolls(&events);
    assert_eq!(settled.len(), 1, "one report for the scroll");
    assert_eq!(settled[0].visible_end, 40, "reaches the end");
    assert!(settled[0].visible_start >= 34 && settled[0].is_scrolled);
    assert_eq!(settled[0].count, 40);
    assert_eq!(settled[0].offset.item_ix, settled[0].visible_start);
    // idle: nothing more
    frame(&mut native);
    frame(&mut native);
    assert_eq!(scrolls(&events).len(), 1, "nothing while idle");
}

/// A row is kept while its node is equal, and equal ids are equal styles
/// only in one table. A whole frame brings its own: its rows, equal by id
/// to the ones held, are other rows (here twice as tall), and each is
/// taken and measured again.
#[gpui_kit::test]
fn a_row_equal_by_its_ids_is_measured_again_under_another_table(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    const ROWS: usize = 4;
    let tree = |height: f32| {
        let list = gpui_kit::StyleRefinement::default().size_full();
        let mut row = gpui_kit::StyleRefinement::default().h(px(height)).w_full();
        row.background = Some(rgb(0x111111).into());
        let mut styles = wire::Styles::default();
        styles
            .extend(vec![
                crate::render::wire_style(&list),
                crate::render::wire_style(&row),
            ])
            .unwrap();
        let rows = (0..ROWS as u64).map(|id| {
            wire::Node::Container(view_wire::ContainerNode {
                id: Some(wire::ElementIdWire::Integer(id)),
                style: wire::StyleId(1),
                interactivity: Default::default(),
                children: vec![],
            })
        });
        let mut root = variable_list_node(ROWS, wire::ListAlignment::Top, 0, rows.collect());
        let wire::Node::List { style, .. } = &mut root else {
            unreachable!()
        };
        *style = wire::StyleId(0);
        Tree::of(filed_where_it_stands(root), styles)
    };
    let window = cx.open_window(size(px(200.), px(240.)), |_, _| ViewTree::new(tree(20.)));
    let view = window.root(cx).unwrap();
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    let drawn = |native: &mut gpui_kit::VisualTestContext| {
        let heights: Vec<f32> = native.update(|window, cx| {
            crate::render::draw_frame(window, cx);
            let scale = window.scale_factor();
            let quads = window.painted_quads();
            let rows = quads
                .iter()
                .filter(|quad| quad.background.as_solid() == Some(rgb(0x111111).into()));
            rows.map(|quad| quad.bounds.size.height.as_f32() / scale)
                .collect()
        });
        let remeasured = view.read_with(native, |tree, _| {
            tree.variable_lists.values().next().unwrap().remeasured
        });
        (heights, remeasured)
    };
    assert_eq!(drawn(&mut native), (vec![20.; ROWS], ROWS));
    view.update(&mut native, |view, cx| view.replace(tree(40.), &[], cx));
    assert_eq!(
        drawn(&mut native),
        (vec![40.; ROWS], 2 * ROWS),
        "another table's rows were taken for the ones held"
    );
}

/// A changed frame that leaves a list's rows as they were (here the title
/// above it moved) remeasures none of them: a row is kept while its node is
/// equal, routes included, and a list row's routes are keyed by its row,
/// not its place in the frame. Before, every frame dropped the rows and
/// remeasured each one it sent: a chat timeline relaid out every visible
/// message's text per changed frame.
#[gpui_kit::test]
fn a_changed_frame_remeasures_no_row_it_kept(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let screen = |title: &str| {
        axis_container(
            "room",
            Axis::Column,
            [
                text("title", title),
                variable_list_node(
                    24,
                    wire::ListAlignment::Bottom,
                    0,
                    (0..24).map(|id| fixed_row(id, 20., 0x111111)).collect(),
                ),
            ],
        )
    };
    let window = cx.open_window(size(px(200.), px(240.)), |_, _| {
        ViewTree::new(screen("Room"))
    });
    let tree = window.root(cx).unwrap();
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    native.update(crate::render::draw_frame);
    let remeasured = |native: &mut gpui_kit::VisualTestContext| {
        tree.read_with(native, |tree, _| {
            tree.variable_lists.values().next().unwrap().remeasured
        })
    };
    assert_eq!(
        remeasured(&mut native),
        24,
        "the first frame measures its rows"
    );
    for title in ["Room ·", "Room"] {
        tree.update(&mut native, |tree, cx| tree.replace(screen(title), &[], cx));
        native.update(crate::render::draw_frame);
    }
    assert_eq!(
        remeasured(&mut native),
        24,
        "two changed frames with the same rows remeasured them"
    );
}

/// A list row with no id of its own, 32 px tall, holding a text field
/// `name` labelled `label` and holding `value`.
fn field_row(label: &str, value: &str) -> wire::Node {
    let mut field = input(label, false, false);
    let wire::Node::Field {
        id,
        value: held,
        cursor,
        ..
    } = &mut field
    else {
        unreachable!()
    };
    *id = wire::ElementIdWire::Name("name".into());
    *held = value.into();
    *cursor = wire::TextRange::caret(value.len());
    wire::Node::Container(view_wire::ContainerNode {
        id: None,
        style: crate::render::test_style(div().w_full().h(px(32.)).style()),
        interactivity: Default::default(),
        children: vec![field],
    })
}

#[gpui_kit::test]
fn rows_holding_one_id_are_each_their_own_field(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let root = variable_list_node(
        2,
        wire::ListAlignment::Top,
        0,
        vec![field_row("Name 0", "ada"), field_row("Name 1", "grace")],
    );
    let window = cx.open_window(size(px(300.), px(120.)), |_, _| ViewTree::new(root));
    let tree = window.root(cx).unwrap();
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    let nodes = native.update(|window, cx| {
        crate::render::draw_frame(window, cx);
        crate::render::draw_frame(window, cx);
        tree.read(cx).inspect(cx)
    });
    let fields: Vec<(&str, Option<&str>)> = nodes
        .iter()
        .filter(|node| node.kind == "field")
        .map(|node| {
            (
                node.label.as_deref().unwrap_or_default(),
                node.value.as_deref(),
            )
        })
        .collect();
    assert_eq!(fields, [("Name 0", Some("ada")), ("Name 1", Some("grace"))]);
    assert_eq!(tree.read_with(&native, |tree, _| tree.fields.len()), 2);
}

/// A field in a list row keeps what the host holds for it (here, the words
/// selected in it) when the view is instantiated again. The new
/// instance files the row under the path the old one did, the list's id in
/// it, and the host finds the field by that path, whichever list the new
/// instance draws first. A list draws its rows after the tree's render
/// returns: what the old tree carried over is theirs to claim until the
/// frame is drawn.
#[gpui_kit::test]
fn a_field_in_a_list_row_crosses_a_new_generation(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let root = |order: [&str; 2]| {
        let panes = order.map(|pane| {
            let rows = vec![field_row(pane, "hunter2")];
            let mut list = variable_list_node(1, wire::ListAlignment::Top, 0, rows);
            let wire::Node::List { id, path, .. } = &mut list else {
                unreachable!()
            };
            *id = named_id(pane);
            *path = vec![named_id("page"), id.clone()];
            list
        });
        let page = div().size_full().flex().flex_col().style().clone();
        container_with_style("page", page, panes)
    };
    let field = |pane: &str| {
        let row = wire::ElementIdWire::Integer(0);
        vec![named_id("page"), named_id(pane), row, named_id("name")]
    };
    let window = cx.open_window(size(px(300.), px(200.)), |_, _| {
        ViewTree::new(root(["timeline", "thread"]))
    });
    let tree = window.root(cx).unwrap();
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    native.update(|window, cx| {
        crate::render::draw_frame(window, cx);
        let (target, start, end) = (field("thread"), 2, 5);
        let select = wire::WidgetCommand::Select { target, start, end };
        tree.update(cx, |tree, cx| {
            tree.execute_widget_command(select, window, cx).unwrap();
        });
    });
    let tree = drawn_by_new_code(&tree, root(["thread", "timeline"]), &mut native);
    let selected = native.update(|_, cx| {
        let tree = tree.read(cx);
        ["timeline", "thread"].map(|pane| tree.fields[field(pane).as_slice()].selection(cx))
    });
    assert_eq!(selected, [7..7, 2..5]);
}

const LIST_HEIGHT: f32 = 600.;

fn chat_list(
    range_start: usize,
    rows: Vec<wire::Node>,
    overdraw: f32,
    revision: u64,
    commands: Vec<wire::ListCommand>,
) -> wire::Node {
    let mut node = variable_list_node(256, wire::ListAlignment::Bottom, range_start, rows);
    if let wire::Node::List {
        overdraw: drawn,
        revision: carried,
        commands: queued,
        ..
    } = &mut node
    {
        *drawn = overdraw;
        *carried = revision;
        *queued = commands;
    }
    node
}

fn keyed_rows(keys: std::ops::Range<u64>, height: f32) -> Vec<wire::Node> {
    keys.map(|key| fixed_row(key, height, 0x111111)).collect()
}

fn seated(
    cx: &mut gpui_kit::TestAppContext,
    root: wire::Node,
) -> (Entity<ViewTree>, gpui_kit::VisualTestContext) {
    cx.update(gpui_kit::init);
    let window = cx.open_window(size(px(400.), px(LIST_HEIGHT)), |_, cx| {
        Seat(cx.new(|_| ViewTree::new(root)))
    });
    let tree = window
        .root(cx)
        .unwrap()
        .read_with(cx, |seat, _| seat.0.clone());
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    native.update(|window, cx| {
        crate::render::draw_frame(window, cx);
        window.simulate_next_frame(cx);
        crate::render::draw_frame(window, cx);
    });
    native.run_until_parked();
    (tree, native)
}

fn scroll_top(
    tree: &Entity<ViewTree>,
    native: &mut gpui_kit::VisualTestContext,
) -> gpui_kit::ListOffset {
    tree.read_with(native, |tree, _| {
        tree.variable_lists
            .values()
            .next()
            .expect("the list is mounted")
            .state
            .logical_scroll_top()
    })
}

fn wheel(up: f32, window: &mut Window, cx: &mut App) {
    let turn = gpui_kit::ScrollEvent {
        position: point(px(200.), px(LIST_HEIGHT / 2.)),
        delta: gpui_kit::ScrollDelta::Pixels(point(px(0.), px(up))),
        ..Default::default()
    };
    window.dispatch_event(turn.to_platform_input(), cx);
}

fn wheel_frame(native: &mut gpui_kit::VisualTestContext, up: &[f32]) {
    native.update(|window, cx| up.iter().for_each(|up| wheel(*up, window, cx)));
    native.update(crate::render::draw_frame);
    native.run_until_parked();
}

/// The rows built by the one drawing that follows `act`, each as often as it was.
fn built_after(
    tree: &Entity<ViewTree>,
    native: &mut gpui_kit::VisualTestContext,
    act: impl FnOnce(&mut Window, &mut App),
) -> Vec<usize> {
    let mut built = native.update(|window, cx| {
        crate::render::draw_frame(window, cx);
        tree.update(cx, |tree, _| rows_lowered(tree));
        act(window, cx);
        crate::render::draw_frame(window, cx);
        tree.update(cx, |tree, _| rows_lowered(tree))
    });
    native.run_until_parked();
    built.sort_unstable();
    built
}

#[gpui_kit::test]
fn a_turn_of_the_wheel_goes_its_whole_way_over_rows_nobody_measured(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut moved = |overdraw: f32, turns: &[f32]| {
        let root = chat_list(192, keyed_rows(192..256, 100.), overdraw, 0, vec![]);
        let (tree, mut native) = seated(cx, root);
        let top = 256. - LIST_HEIGHT / 100.;
        wheel_frame(&mut native, turns);
        let after = scroll_top(&tree, &mut native);
        (top - after.item_ix as f32) * 100. - f32::from(after.offset_in_item)
    };
    for overdraw in [0., 160., 600.] {
        for turns in [&[30.][..], &[250., 320.], &[2_000.], &[400., -150.]] {
            assert_eq!(
                moved(overdraw, turns),
                turns.iter().sum::<f32>(),
                "{turns:?} before one drawing, {overdraw}px of overdraw"
            );
        }
    }
}

#[gpui_kit::test]
fn a_row_is_built_once_when_it_comes_in_sight_and_none_past_it(cx: &mut gpui_kit::TestAppContext) {
    const SENT: std::ops::Range<u64> = 192..256;
    let height_of = |row: u64| [20., 50., 80.][row as usize % 3];
    let rows = || SENT.map(|row| fixed_row(row, height_of(row), 0x111111));
    let (tree, mut native) = seated(cx, chat_list(192, rows().collect(), 600., 0, vec![]));
    let in_sight = |native: &mut gpui_kit::VisualTestContext, older: usize| {
        let top = scroll_top(&tree, native);
        let mut below = LIST_HEIGHT + f32::from(top.offset_in_item);
        let down = (top.item_ix..256 + older).take_while(|row| {
            let is_shown = below > 0.;
            below -= height_of((*row - older) as u64);
            is_shown
        });
        down.collect::<Vec<_>>()
    };
    for up in [30., 130., 590., -240., 480.] {
        let built = built_after(&tree, &mut native, |window, cx| wheel(up, window, cx));
        assert_eq!(built, in_sight(&mut native, 0), "a turn of {up}px");
    }

    let before = in_sight(&mut native, 0);
    let older = (1_000..1_030).map(|row| fixed_row(row, 50., 0x111111));
    let mut landed = chat_list(212, older.chain(rows()).collect(), 600., 1, vec![]);
    if let wire::Node::List {
        item_count,
        commands,
        ..
    } = &mut landed
    {
        *item_count = 306;
        commands.push(wire::ListCommand::Splice {
            start: 0,
            end: 0,
            count: 50,
        });
    }
    let built = built_after(&tree, &mut native, |_, cx| {
        tree.update(cx, |tree, cx| tree.replace(landed, &[], cx));
    });
    let after = in_sight(&mut native, 50);
    assert_eq!(built, after, "older rows land above");
    let stand: Vec<_> = before.iter().map(|row| row + 50).collect();
    assert_eq!(after, stand, "those in sight stand");
}

#[gpui_kit::test]
fn a_row_asked_for_by_its_place_is_shown_whole_though_nobody_measured_it(
    cx: &mut gpui_kit::TestAppContext,
) {
    let page = |shown: Option<usize>| {
        let rows = (0..60).map(|row| fixed_row(row, [20., 50., 80.][row as usize % 3], 0x111111));
        let mut node = variable_list_node(300, wire::ListAlignment::Top, 0, rows.collect());
        if let wire::Node::List {
            revision, commands, ..
        } = &mut node
        {
            *revision = shown.map_or(0, |row| row as u64);
            commands.extend(shown.map(wire::ListCommand::ScrollToRevealItem));
        }
        node
    };
    let (tree, mut native) = seated(cx, page(None));
    let mut shows = |row: usize| {
        sent(&tree, &mut native, page(Some(row)));
        tree.read_with(&native, |tree, _| {
            let list = tree.variable_lists.values().next().expect("the list");
            let shown = list.state.bounds_for_item(row).expect("a row in sight");
            (list.state.logical_scroll_top(), shown)
        })
    };
    let (at_its_foot, shown) = shows(30);
    assert_eq!(shown.bottom(), px(LIST_HEIGHT), "no further than its foot");
    assert_eq!(shows(27).0, at_its_foot, "one in sight moves nothing");
    let (at_its_head, shown) = shows(5);
    assert_eq!((at_its_head.item_ix, shown.top()), (5, px(0.)));
}

#[gpui_kit::test]
fn a_picture_near_the_rows_in_sight_is_read_before_they_are_scrolled_to(
    cx: &mut gpui_kit::TestAppContext,
) {
    for (row, pictures_read) in [(246, 1), (220, 0)] {
        let mut rows = keyed_rows(192..256, 100.);
        let wire::Node::Container(view_wire::ContainerNode { children, .. }) = &mut rows[row - 192]
        else {
            panic!("a row is a container");
        };
        children.push(super::moving_pictures::picture());
        cx.update(|cx| cx.set_global(Rasters::default()));
        let (tree, mut native) = seated(cx, chat_list(192, rows, 600., 0, vec![]));
        native.run_until_parked();
        let held = native.update(|_, cx| ViewTree::rasters_for_test(cx).len());
        assert_eq!(held, pictures_read, "row {row}, the six last are in sight");
        let built = tree.update(&mut native, |tree, _| rows_lowered(tree));
        assert!(!built.contains(&row), "and nobody built it");
    }
}

#[gpui_kit::test]
fn a_picture_near_the_rows_in_sight_is_read_again_only_as_its_row_changes(
    cx: &mut gpui_kit::TestAppContext,
) {
    let list = |pictured_row: f32, last_row: f32| {
        let mut rows = keyed_rows(192..256, 100.);
        rows[54] = keyed_rows(246..247, pictured_row).remove(0);
        rows[63] = keyed_rows(255..256, last_row).remove(0);
        let wire::Node::Container(view_wire::ContainerNode { children, .. }) = &mut rows[54] else {
            panic!("a row is a container");
        };
        children.push(super::moving_pictures::picture());
        chat_list(192, rows, 600., 0, vec![])
    };
    cx.update(|cx| cx.set_global(Rasters::default()));
    let (tree, mut native) = seated(cx, list(100., 100.));
    native.update(|_, cx| cx.set_global(Rasters::default()));
    for (rows, read) in [((100., 90.), 0), ((90., 90.), 1), ((90., 100.), 1)] {
        sent(&tree, &mut native, list(rows.0, rows.1));
        native.run_until_parked();
        let decodes = native.update(|_, cx| cx.global::<Rasters>().decodes());
        assert_eq!(decodes, read, "{rows:?}, its memory let go of it");
    }
}

fn page_list(rows: Vec<wire::Node>) -> wire::Node {
    let mut node = variable_list_node(rows.len(), wire::ListAlignment::Top, 0, rows);
    if let wire::Node::List { overdraw, .. } = &mut node {
        *overdraw = 0.;
    }
    node
}

#[gpui_kit::test]
fn a_list_reaches_its_last_row_under_the_wheel(cx: &mut gpui_kit::TestAppContext) {
    let mut reached = |row_height: f32| {
        let (tree, mut native) = seated(cx, page_list(keyed_rows(0..10, row_height)));
        for _ in 0..6 {
            wheel_frame(&mut native, &[-150.]);
        }
        let top = scroll_top(&tree, &mut native);
        top.item_ix as f32 * row_height + f32::from(top.offset_in_item)
    };
    assert_eq!(
        reached(100.),
        1_000. - LIST_HEIGHT,
        "rows ending on the viewport's edge"
    );
    assert_eq!(
        reached(70.),
        700. - LIST_HEIGHT,
        "a row cut by the viewport's edge"
    );
}

fn first_row_past_the_view(heights: &[f32]) -> usize {
    heights
        .iter()
        .scan(0., |top, height| {
            let at = *top;
            *top += height;
            Some(at)
        })
        .position(|top| top >= LIST_HEIGHT)
        .expect("rows below the view")
}

fn rows_lowered_past(
    tree: &Entity<ViewTree>,
    native: &mut gpui_kit::VisualTestContext,
    last_drawn: usize,
) -> Vec<usize> {
    let lowered = tree.update(native, |tree, _| rows_lowered(tree));
    let past = lowered.into_iter().filter(|row| *row > last_drawn);
    past.collect()
}

fn rows_lowered(tree: &mut ViewTree) -> Vec<usize> {
    let list = tree.variable_lists.values_mut().next();
    std::mem::take(&mut list.expect("the list is mounted").lowered)
}

#[gpui_kit::test]
fn a_list_first_draws_what_is_in_sight_and_one_holding_every_row_then_measures_the_others(
    cx: &mut gpui_kit::TestAppContext,
) {
    let row_height = 70.;
    let talk = chat_list(192, keyed_rows(192..256, row_height), 600., 0, vec![]);
    let page = page_list(keyed_rows(0..64, row_height));
    for (list, in_sight, holds_every_row) in [(talk, 247..256, false), (page, 0..9, true)] {
        let empty = container_with_style("empty", div().size_full().style().clone(), []);
        let (tree, mut native) = seated(cx, empty);
        let frame = |window: &mut Window, cx: &mut App| {
            crate::render::draw_frame(window, cx);
            let mut rows = tree.update(cx, |tree, _| rows_lowered(tree));
            rows.sort_unstable();
            rows.dedup();
            rows
        };
        let (first, next) = native.update(|window, cx| {
            tree.update(cx, |tree, cx| tree.replace(list, &[], cx));
            let first = frame(window, cx);
            window.simulate_next_frame(cx);
            (first, frame(window, cx))
        });
        assert_eq!(first, in_sight.clone().collect::<Vec<_>>());
        let past = next.iter().filter(|row| !in_sight.contains(row)).count();
        let a_view = (LIST_HEIGHT / row_height) as usize;
        match holds_every_row {
            true => assert!(past >= a_view, "past those in sight: {next:?}"),
            false => assert_eq!(past, 0, "past those in sight: {next:?}"),
        }
    }
}

#[gpui_kit::test]
fn a_list_at_a_new_width_draws_what_is_in_sight_and_measures_the_others_once_its_edge_is_let_go(
    cx: &mut gpui_kit::TestAppContext,
) {
    let row_height = 70.;
    let pane = |width: f32| {
        let look = div().w(px(width)).h_full().style().clone();
        container_with_style("room", look, [page_list(keyed_rows(0..64, row_height))])
    };
    let (tree, mut native) = seated(cx, pane(400.));
    for _ in 0..64 {
        next_frame(&mut native);
    }
    let last_in_sight = 8;
    let edge = gpui_kit::HitboxId::default();
    native.update(|window, _| window.capture_pointer(edge));
    for width in [380., 340., 300.] {
        let mut rows = native.update(|window, cx| {
            tree.update(cx, |tree, cx| {
                rows_lowered(tree);
                tree.replace(pane(width), &[], cx);
            });
            crate::render::draw_frame(window, cx);
            tree.update(cx, |tree, _| rows_lowered(tree))
        });
        rows.sort_unstable();
        rows.dedup();
        assert_eq!(rows, (0..=last_in_sight).collect::<Vec<_>>(), "at {width}");
        next_frame(&mut native);
        let past = rows_lowered_past(&tree, &mut native, last_in_sight);
        assert!(past.is_empty(), "held at {width}: {past:?}");
    }
    native.update(|window, _| window.release_pointer());
    next_frame(&mut native);
    let past = rows_lowered_past(&tree, &mut native, last_in_sight);
    let a_view = (LIST_HEIGHT / row_height) as usize;
    assert!(past.len() >= a_view, "past those in sight: {past:?}");
}

fn wheeled_to_the_end(
    tree: &Entity<ViewTree>,
    native: &mut gpui_kit::VisualTestContext,
    heights: &[f32],
) -> f32 {
    let mut reached = None;
    for _ in heights {
        wheel_frame(native, &[-LIST_HEIGHT]);
        let top = scroll_top(tree, native);
        let above: f32 = heights[..top.item_ix].iter().sum();
        let at = above + f32::from(top.offset_in_item);
        if reached == Some(at) {
            break;
        }
        reached = Some(at);
    }
    reached.unwrap_or_default()
}

fn reach(tree: &Entity<ViewTree>, native: &mut gpui_kit::VisualTestContext) -> f32 {
    tree.read_with(native, |tree, _| {
        let list = tree
            .variable_lists
            .values()
            .next()
            .expect("the list is mounted");
        f32::from(list.state.max_offset_for_scrollbar().y)
    })
}

fn next_frame(native: &mut gpui_kit::VisualTestContext) {
    native.update(|window, cx| {
        window.simulate_next_frame(cx);
        crate::render::draw_frame(window, cx);
    });
}

fn measured_ahead(
    tree: &Entity<ViewTree>,
    native: &mut gpui_kit::VisualTestContext,
    heights: &[f32],
    last_drawn: usize,
) -> Vec<usize> {
    let tallest = heights.iter().copied().fold(0., f32::max);
    let mut slice = rows_lowered_past(tree, native, last_drawn);
    let mut measured = Vec::new();
    for _ in heights {
        let slice_height: f32 = slice.iter().map(|row| heights[*row]).sum();
        assert!(
            slice_height < LIST_HEIGHT + tallest,
            "one frame laid out {slice_height}px of rows past the view, more than a view ahead"
        );
        measured.append(&mut slice);
        next_frame(native);
        slice = rows_lowered_past(tree, native, last_drawn);
        if slice.is_empty() {
            break;
        }
    }
    measured
}

#[gpui_kit::test]
fn a_list_holding_every_row_measures_a_view_ahead_each_frame_until_it_reaches_its_height(
    cx: &mut gpui_kit::TestAppContext,
) {
    let heights: Vec<f32> = (0..300).map(|row| [20., 50., 80.][row % 3]).collect();
    let rows = (0..300u64)
        .zip(&heights)
        .map(|(id, height)| fixed_row(id, *height, 0x111111))
        .collect();
    let (tree, mut native) = seated(cx, page_list(rows));
    let last_drawn = first_row_past_the_view(&heights);
    let past_the_view: Vec<usize> = (last_drawn + 1..heights.len()).collect();
    let page_height: f32 = heights.iter().sum();
    let mut opened = rows_lowered_past(&tree, &mut native, last_drawn);
    let opened_height: f32 = opened.iter().map(|row| heights[*row]).sum();
    assert!(
        opened_height < 2. * (LIST_HEIGHT + 80.),
        "opening laid out {opened_height}px past the view, more than a view ahead per frame"
    );
    opened.extend(measured_ahead(&tree, &mut native, &heights, last_drawn));
    opened.sort_unstable();
    assert_eq!(
        opened, past_the_view,
        "every row past the view is laid out once"
    );
    let reached = reach(&tree, &mut native);
    assert_eq!(
        reached,
        page_height - LIST_HEIGHT,
        "the reach is the page's height"
    );
    native.simulate_resize(size(px(800.), px(LIST_HEIGHT)));
    native.update(crate::render::draw_frame);
    native.run_until_parked();
    let mut resized = measured_ahead(&tree, &mut native, &heights, last_drawn);
    resized.sort_unstable();
    assert_eq!(
        resized, past_the_view,
        "a new width lays them all out again"
    );
    let reached = reach(&tree, &mut native);
    assert_eq!(
        reached,
        page_height - LIST_HEIGHT,
        "the reach at the new width"
    );
    assert_eq!(
        wheeled_to_the_end(&tree, &mut native, &heights),
        page_height - LIST_HEIGHT,
        "the wheel reaches the last row"
    );
}

#[gpui_kit::test]
fn a_row_changing_below_the_view_of_a_list_holding_every_row_is_measured_again_alone(
    cx: &mut gpui_kit::TestAppContext,
) {
    let heights: Vec<f32> = (0..45).map(|row| [20., 50., 80.][row % 3]).collect();
    let rows_with = |grown: f32| {
        (0..45u64)
            .zip(&heights)
            .map(|(id, height)| {
                let height = if id == 30 { grown } else { *height };
                fixed_row(id, height, 0x111111)
            })
            .collect()
    };
    let (tree, mut native) = seated(cx, page_list(rows_with(heights[30])));
    let last_drawn = first_row_past_the_view(&heights);
    rows_lowered_past(&tree, &mut native, last_drawn);
    measured_ahead(&tree, &mut native, &heights, last_drawn);
    tree.update(&mut native, |tree, cx| {
        tree.replace(page_list(rows_with(200.)), &[], cx)
    });
    native.update(crate::render::draw_frame);
    native.run_until_parked();
    let mut grown = heights.clone();
    grown[30] = 200.;
    let remeasured = measured_ahead(&tree, &mut native, &grown, last_drawn);
    assert_eq!(
        remeasured,
        vec![30],
        "only the changed row is laid out again"
    );
    let page_height: f32 = grown.iter().sum();
    let reached = reach(&tree, &mut native);
    assert_eq!(
        reached,
        page_height - LIST_HEIGHT,
        "its height joins the reach"
    );
}

#[gpui_kit::test]
fn a_window_slid_by_two_splices_keeps_a_scrolled_reader_on_their_row(
    cx: &mut gpui_kit::TestAppContext,
) {
    let root = chat_list(192, keyed_rows(192..256, 60.), 600., 0, vec![]);
    let (tree, mut native) = seated(cx, root);
    for _ in 0..6 {
        wheel_frame(&mut native, &[125.]);
    }
    let scrolled = scroll_top(&tree, &mut native);
    assert!(
        scrolled.item_ix < 250 && scrolled.offset_in_item > px(0.),
        "{scrolled:?}"
    );
    let slid = chat_list(
        191,
        keyed_rows(192..257, 60.),
        600.,
        1,
        vec![
            wire::ListCommand::Splice {
                start: 256,
                end: 256,
                count: 1,
            },
            wire::ListCommand::Splice {
                start: 0,
                end: 1,
                count: 0,
            },
        ],
    );
    tree.update(&mut native, |tree, cx| tree.replace(slid, &[], cx));
    native.update(crate::render::draw_frame);
    native.run_until_parked();
    let after = scroll_top(&tree, &mut native);
    assert_eq!(
        after.item_ix,
        scrolled.item_ix - 1,
        "the same row, one place up"
    );
    assert_eq!(after.offset_in_item, scrolled.offset_in_item);
}

#[gpui_kit::test]
fn a_mounted_trees_list_commands_survive_a_replace_before_its_first_draw(
    cx: &mut gpui_kit::TestAppContext,
) {
    let resting = |commands: Vec<wire::ListCommand>| {
        let mut node = chat_list(192, keyed_rows(192..256, 60.), 600., 1, commands);
        if let wire::Node::List { following_tail, .. } = &mut node {
            *following_tail = false;
        }
        node
    };
    let top = wire::ListOffset {
        item_ix: 200,
        offset_in_item: 0.,
    };
    let mounted = resting(vec![wire::ListCommand::ScrollTo(top)]);
    cx.update(gpui_kit::init);
    let window = cx.open_window(size(px(400.), px(LIST_HEIGHT)), |_, cx| {
        Seat(cx.new(|_| ViewTree::new(mounted)))
    });
    let tree = window
        .root(cx)
        .unwrap()
        .read_with(cx, |seat, _| seat.0.clone());
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    tree.update(&mut native, |tree, cx| {
        tree.replace(resting(Vec::new()), &[], cx)
    });
    native.update(crate::render::draw_frame);
    native.run_until_parked();
    assert_eq!(scroll_top(&tree, &mut native).item_ix, 200);
}

#[gpui_kit::test]
fn two_frames_before_one_draw_keep_both_splices_and_the_reader_on_their_row(
    cx: &mut gpui_kit::TestAppContext,
) {
    let root = chat_list(192, keyed_rows(192..256, 60.), 600., 0, vec![]);
    let (tree, mut native) = seated(cx, root);
    for _ in 0..6 {
        wheel_frame(&mut native, &[125.]);
    }
    let scrolled = scroll_top(&tree, &mut native);
    let older = |added: usize, revision: u64| {
        let splice = wire::ListCommand::Splice {
            start: 0,
            end: 0,
            count: 8,
        };
        let mut node = chat_list(
            192 + added,
            keyed_rows(192..256, 60.),
            600.,
            revision,
            vec![splice],
        );
        if let wire::Node::List { item_count, .. } = &mut node {
            *item_count = 256 + added;
        }
        node
    };
    tree.update(&mut native, |tree, cx| {
        tree.replace(older(8, 1), &[], cx);
        tree.replace(older(16, 2), &[], cx);
    });
    native.update(crate::render::draw_frame);
    native.run_until_parked();
    let after = scroll_top(&tree, &mut native);
    assert_eq!(
        after.item_ix,
        scrolled.item_ix + 16,
        "the same row, sixteen places down"
    );
    assert_eq!(after.offset_in_item, scrolled.offset_in_item);
}

/// A thread's list as chat-view sends it once every reply is in: top
/// aligned, following its end, opened on its first row.
fn following_list(count: usize, revision: u64, commands: Vec<wire::ListCommand>) -> wire::Node {
    let rows = (0..count)
        .map(|index| fixed_row(100 + index as u64, 20., 0x404040))
        .collect();
    let mut list = variable_list_node(count, wire::ListAlignment::Top, 0, rows);
    if let wire::Node::List {
        following_tail,
        revision: sent_at,
        commands: sent,
        ..
    } = &mut list
    {
        *following_tail = true;
        *sent_at = revision;
        *sent = commands;
    }
    let style = div().w(px(200.)).h(px(120.)).style().clone();
    container_with_style("room", style, [list])
}

fn laid_out(native: &mut gpui_kit::VisualTestContext) {
    native.update(|window, cx| {
        crate::render::draw_frame(window, cx);
        window.simulate_next_frame(cx);
        crate::render::draw_frame(window, cx);
    });
}

fn sent(tree: &Entity<ViewTree>, native: &mut gpui_kit::VisualTestContext, node: wire::Node) {
    native.update(|_, cx| tree.update(cx, |tree, cx| tree.replace(node, &[], cx)));
    laid_out(native);
}

fn splice(start: usize, count: usize) -> wire::ListCommand {
    wire::ListCommand::Splice {
        start,
        end: start,
        count,
    }
}

/// How far the top of the view is from the first of the rows 192 to 256, each 60 px, `older` rows
/// further down than they were first sent.
fn down_from_the_first_sent(top: gpui_kit::ListOffset, older: usize) -> f32 {
    (top.item_ix as f32 - (192 + older) as f32) * 60. + f32::from(top.offset_in_item)
}

#[gpui_kit::test]
fn the_wheel_goes_on_from_the_row_in_sight_as_older_rows_come(cx: &mut gpui_kit::TestAppContext) {
    let rows = || keyed_rows(192..256, 60.);
    let (tree, mut native) = seated(cx, chat_list(192, rows(), 600., 0, vec![]));
    wheel_frame(&mut native, &[1_000.]);
    let read = down_from_the_first_sent(scroll_top(&tree, &mut native), 0);
    let mut older = chat_list(242, rows(), 600., 1, vec![splice(0, 50)]);
    if let wire::Node::List { item_count, .. } = &mut older {
        *item_count = 306;
    }
    native.update(|window, cx| {
        wheel(15., window, cx);
        tree.update(cx, |tree, cx| tree.replace(older, &[], cx));
        wheel(15., window, cx);
        crate::render::draw_frame(window, cx);
    });
    native.run_until_parked();
    let now = down_from_the_first_sent(scroll_top(&tree, &mut native), 50);
    assert_eq!(now, read - 30., "both turns, over the rows that were read");
}

#[gpui_kit::test]
fn the_wheel_leaves_the_end_from_what_is_in_sight_as_a_row_comes(
    cx: &mut gpui_kit::TestAppContext,
) {
    let rows = || keyed_rows(192..256, 60.);
    let (tree, mut native) = seated(cx, chat_list(192, rows(), 600., 0, vec![]));
    let newer = rows().into_iter().chain([fixed_row(256, 200., 0x111111)]);
    let mut newer = chat_list(192, newer.collect(), 600., 1, vec![splice(256, 1)]);
    if let wire::Node::List { item_count, .. } = &mut newer {
        *item_count = 257;
    }
    native.update(|window, cx| {
        tree.update(cx, |tree, cx| tree.replace(newer, &[], cx));
        wheel(15., window, cx);
        crate::render::draw_frame(window, cx);
    });
    native.run_until_parked();
    let now = down_from_the_first_sent(scroll_top(&tree, &mut native), 0);
    assert_eq!(
        now,
        64. * 60. - LIST_HEIGHT - 15.,
        "the row that came is below"
    );
}

/// A list that follows its end moves for a row that arrives only while it
/// stands at its end: scrolled up, nothing moves; back at the end, it
/// follows again. gpui decides it at each layout by where the list stands,
/// which is what chat-view leans on (J-075).
#[gpui_kit::test]
fn a_following_list_follows_arrivals_only_while_it_stands_at_its_end(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(gpui_kit::init);
    let top = wire::ListOffset {
        item_ix: 0,
        offset_in_item: 0.,
    };
    let opened = following_list(
        40,
        1,
        vec![
            wire::ListCommand::SetFollowMode { tail: true },
            wire::ListCommand::ScrollTo(top),
        ],
    );
    let window = cx.open_window(size(px(200.), px(120.)), |_, _| ViewTree::new(opened));
    let tree = window.root(cx).unwrap();
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    laid_out(&mut native);
    let state = tree.read_with(&native, |tree, _| {
        let list = tree.variable_lists.values().next().expect("the list");
        list.state.clone()
    });
    assert!(!state.is_following_tail(), "opened on its first row");
    let arrival = |count: usize, revision| {
        let at = count - 1;
        let splice = wire::ListCommand::Splice {
            start: at,
            end: at,
            count: 1,
        };
        following_list(count, revision, vec![splice])
    };
    sent(&tree, &mut native, arrival(41, 2));
    assert_eq!(
        state.logical_scroll_top().item_ix,
        0,
        "scrolled up: nothing moves"
    );
    assert!(!state.is_following_tail());
    let to_end = following_list(41, 3, vec![wire::ListCommand::ScrollToEnd]);
    sent(&tree, &mut native, to_end);
    assert!(state.is_following_tail(), "at its end, it follows");
    sent(&tree, &mut native, arrival(42, 4));
    assert!(state.is_following_tail());
    assert_eq!(
        state.item_is_below_viewport(41),
        Some(false),
        "the row that arrived is on screen"
    );
}

#[gpui_kit::test]
fn where_a_finger_scrolls_the_rows_take_the_lists_whole_width_and_a_tap_under_the_bar(
    cx: &mut gpui_kit::TestAppContext,
) {
    crate::contract::testing::touch_first_for_test(true);
    cx.update(gpui_kit::init);
    let (width, height) = (200., 120.);
    let pressable = |(index, row): (usize, f32)| {
        let mut row = fixed_row(10 + index as u64, row, 0xff0000);
        if let wire::Node::Container(view_wire::ContainerNode { interactivity, .. }) = &mut row {
            let interactivity = interactivity.get_or_insert_default();
            interactivity.on_click = Some(70 + index as u32);
            interactivity.focusable = true;
            interactivity.role = Some(gpui_kit::Role::Button);
        }
        row
    };
    let rows = [20., 60., 100.].into_iter().enumerate();
    let children = rows.map(pressable).collect();
    let root = variable_list_node(3, wire::ListAlignment::Top, 0, children);
    let window = cx.open_window(size(px(width), px(height)), |_, _| ViewTree::new(root));
    let tree = window.root(cx).unwrap();
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    let (events, _subscription) = emitted(&tree, &mut native);
    native.update(crate::render::draw_frame);
    native.update(crate::render::draw_frame);
    let list = tree.read_with(&native, |tree, _| {
        let list = tree.variable_lists.values().next().expect("the list");
        list.state.clone()
    });
    let row = list.bounds_for_item(0).unwrap();
    assert_eq!((row.left(), row.right()), (px(0.), px(width)));

    list.scroll_by(px(40.));
    native.update(|_, cx| tree.update(cx, |_, cx| cx.notify()));
    native.update(crate::render::draw_frame);
    let stands = list.bounds_for_item(2).unwrap().top();
    let over_the_edge = point(px(width - 4.), px(60.));
    super::axis_lock::finger(&mut native, gpui_kit::TouchPhase::Started, over_the_edge);
    super::axis_lock::finger(&mut native, gpui_kit::TouchPhase::Ended, over_the_edge);
    crate::contract::testing::touch_first_for_test(false);
    let pressed: Vec<u32> = events
        .borrow()
        .iter()
        .filter_map(|event| match event {
            wire::Event::Click { handler, .. } => Some(*handler),
            _ => None,
        })
        .collect();
    assert_eq!(
        pressed,
        [72],
        "the row under the bar that a scroll just showed"
    );
    let after = list.bounds_for_item(2).unwrap().top();
    assert_eq!(after, stands, "the tap moves nothing");
}

fn bar_quads(native: &mut gpui_kit::VisualTestContext, gutter: f32) -> Vec<gpui_kit::Bounds<f32>> {
    native.update(|window, _| {
        let scale = window.scale_factor();
        window
            .painted_quads()
            .into_iter()
            .filter(|quad| quad.background.as_solid().is_some_and(|color| color.a > 0.))
            .map(|quad| {
                let at = |pixels: gpui_kit::ScaledPixels| pixels.0 / scale;
                gpui_kit::Bounds {
                    origin: gpui_kit::point(at(quad.bounds.origin.x), at(quad.bounds.origin.y)),
                    size: gpui_kit::size(at(quad.bounds.size.width), at(quad.bounds.size.height)),
                }
            })
            .filter(|quad| quad.origin.x >= gutter)
            .collect()
    })
}

#[gpui_kit::test]
fn a_list_that_scrolls_draws_its_bar_in_a_gutter_beside_its_rows(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(gpui_kit::init);
    let (width, height) = (200., 120.);
    let gutter = width - 16.;
    for (rows, scrolls) in [(vec![20., 60., 100.], true), (vec![20.], false)] {
        let count = rows.len();
        let children = rows
            .iter()
            .enumerate()
            .map(|(index, row)| fixed_row(10 + index as u64, *row, 0xff0000))
            .collect();
        let root = variable_list_node(count, wire::ListAlignment::Top, 0, children);
        let window = cx.open_window(size(px(width), px(height)), |_, _| ViewTree::new(root));
        let tree = window.root(cx).unwrap();
        let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
        native.update(crate::render::draw_frame);
        native.update(crate::render::draw_frame);
        let row = tree.read_with(&native, |tree, _| {
            let list = tree.variable_lists.values().next().expect("the list");
            list.state.bounds_for_item(0).unwrap()
        });
        assert_eq!(
            row.right(),
            px(gutter),
            "{count} rows end where the gutter begins"
        );
        let bar = bar_quads(&mut native, gutter);
        assert!(
            bar.iter()
                .all(|quad| quad.origin.x + quad.size.width <= width + 0.5),
            "{count} rows: the bar is in the gutter: {bar:?}"
        );
        assert_eq!(!bar.is_empty(), scrolls, "{count} rows: {bar:?}");
        if !scrolls {
            continue;
        }
        tree.read_with(&native, |tree, _| {
            tree.variable_lists
                .values()
                .next()
                .unwrap()
                .state
                .scroll_by(px(40.))
        });
        native.update(|_, cx| tree.update(cx, |_, cx| cx.notify()));
        native.update(crate::render::draw_frame);
        let scrolled = bar_quads(&mut native, gutter);
        assert!(!scrolled.is_empty(), "the bar is drawn after a scroll");
        assert_ne!(scrolled, bar, "the thumb moved with the list");
    }
}

fn thumb(native: &mut gpui_kit::VisualTestContext) -> gpui_kit::Bounds<f32> {
    let bar = bar_quads(native, 400. - 16.);
    let shortest = (bar.into_iter()).min_by(|a, b| a.size.height.total_cmp(&b.size.height));
    shortest.expect("a list longer than its view draws a thumb")
}

fn middle_of(thumb: gpui_kit::Bounds<f32>) -> gpui_kit::Point<gpui_kit::Pixels> {
    point(
        px(thumb.origin.x + thumb.size.width / 2.),
        px(thumb.origin.y + thumb.size.height / 2.),
    )
}

#[gpui_kit::test]
fn the_bar_of_a_long_list_counts_the_rows_nobody_measured_and_a_drag_to_its_foot_lands_there(
    cx: &mut gpui_kit::TestAppContext,
) {
    const ROWS: usize = 4_000;
    let height_of = |row: usize| [20., 50., 80.][row % 3];
    for beneath in [0., 60.] {
        let sent = (0..60)
            .map(|row| fixed_row(row as u64, height_of(row), 0x111111))
            .collect();
        let mut root = variable_list_node(ROWS, wire::ListAlignment::Top, 0, sent);
        if let wire::Node::List { style, .. } = &mut root {
            let padded = gpui_kit::StyleRefinement::default().size_full();
            *style = crate::render::test_style(padded.pb(px(beneath)));
        }
        let (tree, mut native) = seated(cx, root);
        let whole: f32 = (0..ROWS).map(height_of).sum();
        let said = reach(&tree, &mut native) + LIST_HEIGHT - beneath;
        assert!(
            (said / whole - 1.).abs() < 0.1,
            "after its first screen the list says {said}px of {whole}px"
        );

        let grabbed = middle_of(thumb(&mut native));
        native.simulate_mouse_move(grabbed, None, Default::default());
        native.simulate_mouse_down(grabbed, gpui_kit::MouseButton::Left, Default::default());
        for y in [LIST_HEIGHT / 2., LIST_HEIGHT / 3.] {
            let to = point(grabbed.x, px(y));
            native.simulate_mouse_move(to, gpui_kit::MouseButton::Left, Default::default());
            next_frame(&mut native);
            next_frame(&mut native);
            let at = middle_of(thumb(&mut native));
            assert!(
                (at.y - to.y).abs() < px(2.),
                "the thumb stands at {at:?} under a finger at {to:?}"
            );
        }
        let foot = point(grabbed.x, px(LIST_HEIGHT));
        native.simulate_mouse_move(foot, gpui_kit::MouseButton::Left, Default::default());
        native.simulate_mouse_up(foot, gpui_kit::MouseButton::Left, Default::default());
        next_frame(&mut native);
        next_frame(&mut native);
        tree.read_with(&native, |tree, _| {
            let list = tree.variable_lists.values().next().expect("the list");
            let last = list.state.bounds_for_item(ROWS - 1);
            let last = last.expect("the last row is drawn").bottom();
            let end = list.state.viewport_bounds().bottom() - px(beneath);
            assert!((last - end).abs() < px(1.), "{last:?} above {end:?}");
            let gone = -list.state.scroll_px_offset_for_scrollbar().y;
            let reach = list.state.max_offset_for_scrollbar().y;
            assert!((gone - reach).abs() < px(1.), "{gone:?} of {reach:?}");
        });
    }
}

#[gpui_kit::test]
fn after_the_bar_takes_a_list_over_rows_nobody_measured_the_wheel_moves_it_from_where_it_stands(
    cx: &mut gpui_kit::TestAppContext,
) {
    const ROWS: u64 = 4_000;
    const ROW: f32 = 50.;
    let lists = [
        (wire::ListAlignment::Top, 0.),
        (wire::ListAlignment::Top, 160.),
        (wire::ListAlignment::Bottom, 0.),
        (wire::ListAlignment::Bottom, 160.),
    ];
    for (alignment, overdrawn) in lists {
        let mut root = variable_list_node(ROWS as usize, alignment, 0, keyed_rows(0..ROWS, ROW));
        if let wire::Node::List { overdraw, .. } = &mut root {
            *overdraw = overdrawn;
        }
        let (tree, mut native) = seated(cx, root);
        let end = ROWS as f32 * ROW - LIST_HEIGHT;
        let stands = |native: &mut gpui_kit::VisualTestContext| {
            let top = scroll_top(&tree, native);
            (top.item_ix as f32 * ROW + f32::from(top.offset_in_item)).min(end)
        };
        for (dragged_to, turns) in [
            (LIST_HEIGHT, [30.; 6]),
            (LIST_HEIGHT / 2., [-30.; 6]),
            (LIST_HEIGHT / 3., [30.; 6]),
        ] {
            let case = format!("{alignment:?}, {overdrawn}px drawn past the view, at {dragged_to}");
            let grabbed = middle_of(thumb(&mut native));
            let to = point(grabbed.x, px(dragged_to));
            native.simulate_mouse_move(grabbed, None, Default::default());
            native.simulate_mouse_down(grabbed, gpui_kit::MouseButton::Left, Default::default());
            native.simulate_mouse_move(to, gpui_kit::MouseButton::Left, Default::default());
            native.simulate_mouse_up(to, gpui_kit::MouseButton::Left, Default::default());
            next_frame(&mut native);
            next_frame(&mut native);
            let began = stands(&mut native);
            for up in turns {
                let from = stands(&mut native);
                wheel_frame(&mut native, &[up]);
                let gone = (from - stands(&mut native)) * up.signum();
                assert!(
                    (-0.1..30.1).contains(&gone),
                    "{case}: a turn of {up}px went {gone}px from {from}"
                );
            }
            let gone = (began - stands(&mut native)).abs();
            assert!(gone > 2. * ROW, "{case}: six turns went {gone}px");
        }
        let from = stands(&mut native);
        let is_long = |window: &mut Window, cx: &mut App| wheel(-(end + from), window, cx);
        let built = built_after(&tree, &mut native, is_long);
        let to = stands(&mut native);
        assert_eq!(to, end, "{alignment:?}: a turn as long as the list");
        let views = built.len() as f32 * ROW / LIST_HEIGHT;
        assert!(views < 2.5, "it built {views} views of rows");
    }
}

#[gpui_kit::test]
fn a_list_bar_ends_where_the_padding_its_rows_scroll_from_under_begins(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(gpui_kit::init);
    let (width, height, beneath) = (200., 120., 60.);
    let gutter = width - 16.;
    for (rows, scrolls) in [(vec![20., 60., 100.], true), (vec![20.], false)] {
        let count = rows.len();
        let children = rows
            .iter()
            .enumerate()
            .map(|(index, row)| fixed_row(10 + index as u64, *row, 0xff0000))
            .collect();
        let mut root = variable_list_node(count, wire::ListAlignment::Top, 0, children);
        if let wire::Node::List { style, .. } = &mut root {
            let padded = gpui_kit::StyleRefinement::default()
                .size_full()
                .pb(px(beneath));
            *style = crate::render::test_style(padded);
        }
        let window = cx.open_window(size(px(width), px(height)), |_, _| ViewTree::new(root));
        let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
        native.update(crate::render::draw_frame);
        native.update(crate::render::draw_frame);
        let bar = bar_quads(&mut native, gutter);
        assert_eq!(!bar.is_empty(), scrolls, "{count} rows: {bar:?}");
        assert!(
            bar.iter()
                .all(|quad| quad.origin.y + quad.size.height <= height - beneath + 0.5),
            "{count} rows: the bar stays above the padding: {bar:?}"
        );
    }
}

#[gpui_kit::test]
fn zoom_remeasures_cached_rows_without_a_new_wire_revision(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let root = variable_list_node(
        3,
        wire::ListAlignment::Top,
        0,
        vec![
            fixed_row(10, 20., 0xff0000),
            fixed_row(11, 60., 0x00ff00),
            fixed_row(12, 100., 0x0000ff),
        ],
    );
    let window = cx.open_window(size(px(300.), px(500.)), |_, _| ViewTree::new(root));
    let tree = window.root(cx).unwrap();
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    native.update(crate::render::draw_frame);
    let dpi = native.update(|window, _| window.scale_factor());
    for points in [19, 23, 17] {
        native.update(|_, cx| {
            cx.set_global(crate::session::TextSize::of_points(Some(points)));
            #[expect(clippy::disallowed_methods, reason = "what a new text size does")]
            cx.refresh_windows();
        });
        native.update(crate::render::draw_frame);
        tree.read_with(&native, |tree, _| {
            let list = tree.variable_lists.values().next().unwrap();
            for (index, height) in [20., 60., 100.].into_iter().enumerate() {
                let actual = f32::from(list.state.bounds_for_item(index).unwrap().size.height);
                let expected = (height * points as f32 / 17. * dpi).round() / dpi;
                assert_eq!(actual, expected, "points={points}, row={index}");
            }
        });
    }
}

#[gpui_kit::test]
fn zoom_discards_offscreen_measured_row_heights(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let rows = (0..20).map(|id| fixed_row(id, 20., 0xff0000)).collect();
    let root = variable_list_node(21, wire::ListAlignment::Top, 0, rows);
    let window = cx.open_window(size(px(300.), px(100.)), |_, _| ViewTree::new(root));
    let tree = window.root(cx).unwrap();
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    native.update(crate::render::draw_frame);
    let state = tree.read_with(&native, |tree, _| {
        tree.variable_lists.values().next().unwrap().state.clone()
    });
    for item_ix in [19, 0] {
        native.update(|_, cx| {
            tree.update(cx, |_, cx| {
                state.scroll_to(gpui_kit::ListOffset {
                    item_ix,
                    offset_in_item: px(0.),
                });
                cx.notify();
            })
        });
        native.update(crate::render::draw_frame);
    }
    assert_eq!(state.bounds_for_item(19).unwrap().size.height, px(20.));
    native.update(|_, cx| {
        cx.set_global(crate::session::TextSize::of_points(Some(19)));
        #[expect(clippy::disallowed_methods, reason = "what a new text size does")]
        cx.refresh_windows();
    });
    native.update(crate::render::draw_frame);
    assert!(
        state.bounds_for_item(19).is_none(),
        "zoom invalidates heights retained outside the rendered range"
    );
}

fn inferred_list(rows: Vec<wire::Node>, cap: f32, name: &str) -> wire::Node {
    let mut list = variable_list_node(rows.len(), wire::ListAlignment::Top, 0, rows);
    if let wire::Node::List {
        id,
        path,
        sizing,
        style,
        ..
    } = &mut list
    {
        *id = named_id(name);
        *path = vec![named_id("room"), named_id(name)];
        *sizing = wire::ListSizingBehavior::Infer;
        let own = gpui_kit::StyleRefinement::default()
            .w_full()
            .max_h(px(cap))
            .flex_initial()
            .min_h(px(0.));
        *style = crate::render::test_style(own);
    }
    list
}

pub(super) fn filed_where_it_stands(mut root: wire::Node) -> wire::Node {
    fn file(node: &mut wire::Node, row: Option<usize>, at: &mut AuthoredPath) {
        let entered = crate::runtime::enter_scope(node, row, at);
        if let wire::Node::List { path, .. } = node {
            path.clone_from(at);
        }
        let rows: Vec<_> = (0..node.children().len())
            .map(|child| wire::identity::row(node, child))
            .collect();
        for (child, row) in node.children_mut().iter_mut().zip(rows) {
            file(child, row, at);
        }
        if entered {
            at.pop();
        }
    }
    file(&mut root, None, &mut Vec::new());
    root
}

fn inferred(rows: Vec<wire::Node>, cap: f32) -> wire::Node {
    in_a_room(inferred_list(rows, cap, "messages"))
}

fn in_a_room(list: wire::Node) -> wire::Node {
    let composer = fixed_row(300, 30., 0x808080);
    let thread = div().w_full().flex().flex_col().style().clone();
    let thread = container_with_style("thread", thread, [list, composer]);
    let room = div().size_full().flex().flex_col().style().clone();
    filed_where_it_stands(container_with_style("room", room, [thread]))
}

fn short_rows(count: usize) -> Vec<wire::Node> {
    (0..count)
        .map(|index| fixed_row(200 + index as u64, 20., 0x404040))
        .collect()
}

fn wrapped_reply() -> Vec<wire::Node> {
    let said = "a reply long enough to wrap ".repeat(12);
    let row = div().w_full().style().clone();
    vec![container_with_style("reply", row, [text("said", said)])]
}

fn opened(
    root: wire::Node,
    width: f32,
    cx: &mut gpui_kit::TestAppContext,
) -> (Entity<ViewTree>, gpui_kit::VisualTestContext) {
    cx.update(gpui_kit::init);
    let window = cx.open_window(size(px(width), px(600.)), |_, _| ViewTree::new(root));
    let tree = window.root(cx).unwrap();
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    laid_out(&mut native);
    laid_out(&mut native);
    (tree, native)
}

fn stands(
    tree: &Entity<ViewTree>,
    native: &mut gpui_kit::VisualTestContext,
    name: &str,
) -> (gpui_kit::Pixels, gpui_kit::Pixels) {
    tree.read_with(native, |tree, _| {
        let mut lists = tree.variable_lists.iter();
        let (_, list) = (lists.find(|(path, _)| path.last() == Some(&named_id(name))))
            .expect("the list is drawn");
        let first = list.state.bounds_for_item(0).map(|row| row.size.height);
        (
            first.unwrap_or_default(),
            list.state.viewport_bounds().size.height,
        )
    })
}

#[gpui_kit::test]
fn a_list_sized_by_its_rows_stands_as_tall_as_its_one_row(cx: &mut gpui_kit::TestAppContext) {
    let (tree, mut native) = opened(inferred(short_rows(1), 400.), 200., cx);
    assert_eq!(stands(&tree, &mut native, "messages").1, px(20.));
}

#[gpui_kit::test]
fn a_list_sized_by_its_rows_asks_for_those_near_and_not_for_all(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let mut list = inferred_list(short_rows(24), 100., "messages");
    if let wire::Node::List {
        item_count,
        overdraw,
        ..
    } = &mut list
    {
        (*item_count, *overdraw) = (2_000, 600.);
    }
    let window = size(px(400.), px(LIST_HEIGHT));
    let (_, _, requests) = seated_asking(in_a_room(list), window, cx);
    assert!(
        !requests.is_empty(),
        "some within the overdraw are not sent"
    );
    for asked in requests {
        assert_eq!(asked.start, 24);
        assert!(
            asked.end <= 36,
            "{asked:?} reaches past 700 px of rows of 20"
        );
    }
}

#[gpui_kit::test]
fn a_list_sized_by_its_rows_stops_at_its_cap(cx: &mut gpui_kit::TestAppContext) {
    let (tree, mut native) = opened(inferred(short_rows(30), 400.), 200., cx);
    assert_eq!(stands(&tree, &mut native, "messages").1, px(400.));
}

#[gpui_kit::test]
fn a_list_sized_by_its_rows_follows_a_cap_that_grows_and_shrinks(
    cx: &mut gpui_kit::TestAppContext,
) {
    let (tree, mut native) = opened(inferred(short_rows(20), 0.), 200., cx);
    assert_eq!(stands(&tree, &mut native, "messages").1, px(0.));
    for (cap, tall) in [(100., 100.), (300., 300.), (60., 60.), (2000., 400.)] {
        sent(&tree, &mut native, inferred(short_rows(20), cap));
        laid_out(&mut native);
        let stands = stands(&tree, &mut native, "messages").1;
        assert_eq!(stands, px(tall), "under a cap of {cap}");
    }
}

#[gpui_kit::test]
fn a_list_sized_by_its_rows_shrinks_when_its_view_takes_a_row_out(
    cx: &mut gpui_kit::TestAppContext,
) {
    let (tree, mut native) = opened(inferred(short_rows(3), 400.), 200., cx);
    assert_eq!(stands(&tree, &mut native, "messages").1, px(60.));
    let mut room = inferred(short_rows(2), 400.);
    let list = &mut room.children_mut()[0].children_mut()[0];
    let wire::Node::List {
        revision, commands, ..
    } = list
    else {
        panic!("the thread's list");
    };
    *revision = 1;
    commands.push(wire::ListCommand::Splice {
        start: 2,
        end: 3,
        count: 0,
    });
    sent(&tree, &mut native, room);
    laid_out(&mut native);
    assert_eq!(stands(&tree, &mut native, "messages").1, px(40.));
}

#[gpui_kit::test]
fn a_list_sized_by_wrapped_text_stands_as_tall_as_it_wraps(cx: &mut gpui_kit::TestAppContext) {
    let (tree, mut native) = opened(inferred(wrapped_reply(), 2000.), 200., cx);
    let (row, list) = stands(&tree, &mut native, "messages");
    assert!(row > px(100.), "the reply wraps at 200px: {row:?}");
    assert_eq!(list, row);
}

#[gpui_kit::test]
fn a_list_sized_by_wrapped_text_follows_its_width(cx: &mut gpui_kit::TestAppContext) {
    let (tree, mut native) = opened(inferred(wrapped_reply(), 2000.), 200., cx);
    let narrow = stands(&tree, &mut native, "messages");
    native.simulate_resize(size(px(1400.), px(600.)));
    laid_out(&mut native);
    laid_out(&mut native);
    let wide = stands(&tree, &mut native, "messages");
    assert!(wide.0 < narrow.0, "the reply wraps less once wider");
    assert_eq!(wide.1, wide.0);
}

#[gpui_kit::test]
fn a_list_sized_by_its_rows_shrinks_when_a_tall_row_goes(cx: &mut gpui_kit::TestAppContext) {
    let tall = vec![fixed_row(1, 20., 0x404040), fixed_row(2, 300., 0x404040)];
    let (tree, mut native) = opened(inferred(tall, 560.), 200., cx);
    assert_eq!(stands(&tree, &mut native, "messages").1, px(320.));
    sent(
        &tree,
        &mut native,
        inferred(vec![fixed_row(1, 20., 0x404040)], 560.),
    );
    laid_out(&mut native);
    assert_eq!(stands(&tree, &mut native, "messages").1, px(20.));
}

#[gpui_kit::test]
fn a_thread_in_a_room_row_stands_as_tall_as_its_reply(cx: &mut gpui_kit::TestAppContext) {
    let wire::Node::Container(room) = inferred(wrapped_reply(), 400.) else {
        unreachable!()
    };
    let mut thread = room.children.into_iter().next().unwrap();
    if let Some(wire::Node::List { id, .. }) = thread.children_mut().first_mut() {
        *id = named_id("replies");
    }
    let root = fixed_row(400, 20., 0x202020);
    let unfolded = div().w_full().flex().flex_col().style().clone();
    let unfolded = container_with_style("unfolded", unfolded, [root, thread]);
    let room = variable_list_node(1, wire::ListAlignment::Top, 0, vec![unfolded]);
    let (tree, mut native) = opened(filed_where_it_stands(room), 1400., cx);
    let (reply, replies) = stands(&tree, &mut native, "replies");
    assert_eq!(replies, reply);
    let (row, _) = stands(&tree, &mut native, "messages");
    assert_eq!(row, px(20.) + reply + px(30.));
}

fn a_thread_in_a_timeline() -> wire::Node {
    let replies = inferred_list(wrapped_reply(), 2000., "replies");
    let composer = fixed_row(300, 30., 0x808080);
    let thread = div().w_full().flex().flex_col().style().clone();
    let thread = container_with_style("thread", thread, [replies, composer]);
    let root = fixed_row(400, 20., 0x202020);
    let unfolded = div().w_full().flex().flex_col().style().clone();
    let unfolded = container_with_style("unfolded", unfolded, [root, thread]);
    let timeline = inferred_list(vec![unfolded], 2000., "messages");
    let room = div().size_full().flex().flex_col().style().clone();
    let room = container_with_style("room", room, [timeline]);
    filed_where_it_stands(room)
}

#[gpui_kit::test]
fn a_list_sized_by_its_rows_is_as_tall_in_its_first_frame_as_it_stays(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(gpui_kit::init);
    let rooms = [
        ("one row", inferred(short_rows(1), 400.), px(20.)),
        (
            "rows past its cap",
            inferred(short_rows(30), 400.),
            px(400.),
        ),
        (
            "a reply that wraps",
            inferred(wrapped_reply(), 2000.),
            px(100.),
        ),
        (
            "a thread among its rows",
            a_thread_in_a_timeline(),
            px(150.),
        ),
    ];
    for (what, room, at_least) in rooms {
        let window = cx.open_window(size(px(200.), px(600.)), |_, _| ViewTree::new(room));
        let tree = window.root(cx).unwrap();
        let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
        let first = stands(&tree, &mut native, "messages").1;
        assert!(first >= at_least, "{what} opens {first:?} tall");
        for _ in 0..4 {
            laid_out(&mut native);
        }
        let settled = stands(&tree, &mut native, "messages").1;
        assert_eq!(first, settled, "{what} does not move what is under it");
    }
}

#[gpui_kit::test]
fn a_list_that_is_given_no_width_is_left_alone_once_that_is_known(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(gpui_kit::init);
    let rooms = [
        ("hidden", div().size_full().hidden()),
        ("no width", div().h_full().w(px(0.)).flex_none()),
    ];
    for (what, mut pane) in rooms {
        let pane = pane.style().clone();
        for room in [inferred(short_rows(3), 400.), a_thread_in_a_timeline()] {
            let pane = container_with_style("pane", pane.clone(), [room]);
            let window = div().size_full().flex().style().clone();
            let window = container_with_style("window", window, [pane]);
            let (tree, native) = super::redraw::seated(filed_where_it_stands(window), cx);
            let frames = (0..20).take_while(|_| {
                native
                    .executor()
                    .advance_clock(std::time::Duration::from_micros(8334));
                native.run_until_parked();
                native.simulate_scheduled_frame()
            });
            assert!(
                frames.count() < 20,
                "{what}: the window never comes to rest"
            );
            let is_as_wide_as_nothing = tree.read_with(&native, |tree, _| {
                let mut lists = tree.variable_lists.values();
                lists.all(|list| list.state.viewport_bounds().size.width == px(0.))
            });
            assert!(is_as_wide_as_nothing, "{what}: no list has a width");
        }
    }
}

#[gpui_kit::test]
fn a_thread_in_a_list_sized_by_its_rows_grows_the_list_around_it(
    cx: &mut gpui_kit::TestAppContext,
) {
    let (tree, mut native) = opened(a_thread_in_a_timeline(), 400., cx);
    laid_out(&mut native);
    laid_out(&mut native);
    let (reply, replies) = stands(&tree, &mut native, "replies");
    assert!(reply > px(0.), "the reply is drawn");
    assert_eq!(replies, reply);
    let (row, timeline) = stands(&tree, &mut native, "messages");
    assert_eq!(row, px(20.) + reply + px(30.));
    assert_eq!(timeline, row);
    native.simulate_resize(size(px(1400.), px(600.)));
    for _ in 0..3 {
        laid_out(&mut native);
    }
    let (wide, replies) = stands(&tree, &mut native, "replies");
    assert!(wide < reply, "the reply wraps less once wider");
    assert_eq!(replies, wide);
    let (row, timeline) = stands(&tree, &mut native, "messages");
    assert_eq!(row, px(20.) + wide + px(30.));
    assert_eq!(timeline, row);
}
