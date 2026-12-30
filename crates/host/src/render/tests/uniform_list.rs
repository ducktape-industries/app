use super::*;

use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;

pub(super) fn uniform_node(id: &str, count: usize, rows: Range<usize>) -> wire::Node {
    let wire_id = named_id(id);
    let mut indices = rows.map(|index| index as u32).collect::<Vec<_>>();
    if count > 0 && !indices.contains(&0) {
        indices.insert(0, 0);
    }
    let children = indices
        .iter()
        .map(|index| {
            sized(
                &format!("{id}/row:{index}"),
                text(&format!("{id}/label:{index}"), format!("Row {index}")),
                Some(fill()),
                Some(fixed(24.)),
            )
        })
        .collect();
    wire::Node::UniformList {
        id: wire_id.clone(),
        path: vec![wire_id],
        route: 1,
        style: crate::render::test_style(sized_style(Some(fill()), Some(fixed(96.)))),
        interactivity: Default::default(),
        count,
        measure_index: 0,
        sizing: wire::list::UniformListSizing::Auto,
        horizontal_sizing: wire::list::UniformListHorizontalSizing::FitList,
        y_flipped: false,
        scroll_request: None,
        revision: 0,
        indices,
        children,
    }
}

fn restyle(list: &mut wire::Node, edit: impl FnOnce(&mut gpui_kit::StyleRefinement)) {
    let wire::Node::UniformList { style, .. } = list else {
        unreachable!()
    };
    let mut edited = crate::render::gpui_of::style(&test_styles()[*style]);
    edit(&mut edited);
    *style = crate::render::test_style(edited);
}

#[gpui_kit::test]
fn uniform_list_measures_row_zero_and_emits_bounded_viewport_ranges(
    cx: &mut gpui_kit::TestAppContext,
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

    cx.update(gpui_kit::init);
    let node = uniform_node("uniform", 2_000, 0..1);
    let events = Rc::new(RefCell::new(Vec::new()));
    let received = events.clone();
    let window = cx.open_window(size(px(240.), px(96.)), |_, cx| {
        let tree = cx.new(|_| ViewTree::new(node));
        let subscription = cx.subscribe(&tree, move |_, _, event: &wire::Event, _| {
            if let wire::Event::UniformListRange { .. } = event {
                received.borrow_mut().push(event.clone());
            }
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
    native.update(crate::render::draw_frame);
    native.update(crate::render::draw_frame);
    native.run_until_parked();

    let events = events.borrow();
    assert!(
        events.iter().any(|event| matches!(
            event,
            wire::Event::UniformListRange {
                start: 0,
                end,
                item_height,
                ..
            } if *end > 1 && *end <= 96 / 24 + 1 && *item_height == 24.
        )),
        "initial viewport event, with the measured row height: {events:?}"
    );
    tree.read_with(&native, |tree, _| {
        let state = tree.uniform_lists.get(&vec![named_id("uniform")]).unwrap();
        assert!(state.requested.is_some());
    });
}

#[gpui_kit::test]
fn uniform_list_scroll_requests_far_rows_without_view_layout_or_unbounded_state(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(gpui_kit::init);
    let node = uniform_node("uniform", 2_000, 0..1);
    let window = cx.open_window(size(px(240.), px(96.)), |_, _| ViewTree::new(node));
    let tree = window.root(cx).unwrap();
    let events = Rc::new(RefCell::new(Vec::new()));
    let received = events.clone();
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    let _subscription = native.update(|_, cx| {
        cx.subscribe(&tree, move |_, event: &wire::Event, _| {
            if let wire::Event::UniformListRange { .. } = event {
                received.borrow_mut().push(event.clone());
            }
        })
    });
    native.update(crate::render::draw_frame);
    native.run_until_parked();
    events.borrow_mut().clear();

    tree.update(&mut native, |tree, _| {
        tree.uniform_lists
            .get(&vec![named_id("uniform")])
            .unwrap()
            .scroll
            .scroll_to_item(1_500, gpui_kit::ScrollStrategy::Top);
    });
    native.update(crate::render::draw_frame);
    native.run_until_parked();

    let events = events.borrow();
    let far = events.iter().find_map(|event| match event {
        wire::Event::UniformListRange { start, end, .. } if *start >= 1_500 => Some((*start, *end)),
        _ => None,
    });
    let (start, end) = far.expect("far scroll asks view for a visible range");
    assert!(end > start);
    assert!(
        end - start <= 96 / 24 + 1,
        "the rows on screen: {start}..{end}"
    );
}

#[gpui_kit::test]
fn uniform_list_scrolls_where_a_frame_nobody_drew_asked(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let asking = |at: u64, index: Option<usize>| {
        let mut node = uniform_node("uniform", 2_000, 0..1);
        let wire::Node::UniformList {
            revision,
            scroll_request,
            ..
        } = &mut node
        else {
            unreachable!()
        };
        *revision = at;
        *scroll_request = index.map(|index| wire::list::UniformListScrollRequest {
            index,
            strategy: wire::list::UniformListScrollStrategy::Top,
            offset: 0,
            strict: false,
        });
        node
    };
    let window = cx.open_window(size(px(240.), px(96.)), |_, _| {
        ViewTree::new(asking(0, None))
    });
    let tree = window.root(cx).unwrap();
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    native.update(crate::render::draw_frame);
    native.run_until_parked();
    let top = |tree: &ViewTree| {
        let state = tree.uniform_lists.get(&vec![named_id("uniform")]).unwrap();
        state.requested.clone().map(|shown| shown.start)
    };
    tree.update(&mut native, |tree, cx| {
        tree.replace(asking(1, Some(500)), &[], cx);
        tree.replace(asking(2, Some(1_500)), &[], cx);
        tree.replace(asking(2, None), &[], cx);
    });
    native.update(crate::render::draw_frame);
    native.run_until_parked();
    assert_eq!(tree.read_with(&native, |tree, _| top(tree)), Some(1_500));
}

#[gpui_kit::test]
fn uniform_list_row_cache_contains_only_the_current_frame(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let first = uniform_node("uniform", 2_000, 0..4);
    let window = cx.open_window(size(px(240.), px(96.)), |_, _| ViewTree::new(first));
    let tree = window.root(cx).unwrap();
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    native.update(crate::render::draw_frame);
    native.run_until_parked();

    tree.update(&mut native, |tree, cx| {
        tree.replace(uniform_node("uniform", 2_000, 1_000..1_020), &[], cx);
    });
    native.update(crate::render::draw_frame);
    native.run_until_parked();
    tree.read_with(&native, |tree, _| {
        let list = tree.tree.find(&[named_id("uniform")]).unwrap();
        let sent = |index| super::super::variable_list::row(list, index).is_some();
        assert!(sent(0), "the row the others are measured by");
        assert!(sent(1_000) && sent(1_019));
        assert!(!sent(1), "a row of the frame before is not in the new one");
    });
}

#[gpui_kit::test]
fn uniform_list_click_uses_native_identity_and_records_user_activation(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(gpui_kit::init);
    let mut node = uniform_node("uniform-click", 4, 0..4);
    let wire::Node::UniformList { interactivity, .. } = &mut node else {
        unreachable!()
    };
    let interactivity = interactivity.get_or_insert_default();
    interactivity.on_click = Some(42);
    interactivity.role = Some(gpui_kit::Role::List);
    interactivity.aria.label = Some("Rows".into());
    let window = cx.open_window(size(px(240.), px(96.)), |_, _| ViewTree::new(node));
    let tree = window.root(cx).unwrap();
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    let (events, _subscription) = emitted(&tree, &mut native);
    native.update(crate::render::draw_frame);
    native.update(|window, cx| {
        window
            .within(crate::render::view_id("uniform-click"))
            .click(crate::render::view_id("uniform-click/row:0"), cx)
    });

    assert!(events.borrow().iter().any(|event| matches!(
        event,
        wire::Event::Click {
            handler: 42,
            event: wire::click::Click::Mouse { .. }
        }
    )));
    assert!(tree.read_with(&native, |tree, _| tree.take_activation().is_some()));
}

#[gpui_kit::test]
fn a_row_that_names_no_width_spans_the_list(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let mut node = uniform_node("uniform-span", 3, 0..3);
    let wire::Node::UniformList { children, .. } = &mut node else {
        unreachable!()
    };
    *children = (0..3)
        .map(|index| {
            container_with_style(
                &format!("uniform-span/row:{index}"),
                div().flex().h(px(24.)).style().clone(),
                [text(&format!("uniform-span/label:{index}"), "Row")],
            )
        })
        .collect();
    let window = cx.open_window(size(px(240.), px(96.)), |_, _| ViewTree::new(node));
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    native.update(|window, cx| {
        crate::render::draw_frame(window, cx);
        crate::render::draw_frame(window, cx);
    });
    native.run_until_parked();
    let row = native.update(|window, _| {
        window
            .within(crate::render::view_id("uniform-span"))
            .find(crate::render::view_id("uniform-span/row:0"))
            .bounds()
    });
    assert_eq!(row.left(), px(0.));
    assert_eq!(row.right(), px(240. - 16.));
}

#[gpui_kit::test]
fn a_focus_on_a_uniform_list_is_refused(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let node = uniform_node("rows", 4, 0..4);
    let window = cx.open_window(size(px(240.), px(96.)), |_, _| ViewTree::new(node));
    let tree = window.root(cx).unwrap();
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    native.update(crate::render::draw_frame);
    let answer = native.update(|window, cx| {
        tree.update(cx, |tree, cx| {
            tree.execute_widget_command(
                wire::WidgetCommand::Focus {
                    target: vec![named_id("rows")],
                },
                window,
                cx,
            )
        })
    });
    assert!(answer.is_err(), "{answer:?}");
}

#[gpui_kit::test]
fn a_scroll_request_is_applied_once_per_revision(cx: &mut gpui_kit::TestAppContext) {
    struct Host {
        tree: Entity<ViewTree>,
        _subscription: Subscription,
    }
    impl Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().child(self.tree.clone())
        }
    }
    cx.update(gpui_kit::init);
    let asked = |index: usize, revision: u64| {
        let mut node = uniform_node("uniform", 2_000, 0..1);
        let wire::Node::UniformList {
            scroll_request,
            revision: carried,
            ..
        } = &mut node
        else {
            unreachable!()
        };
        *scroll_request = Some(wire::list::UniformListScrollRequest {
            index,
            strategy: wire::list::UniformListScrollStrategy::Top,
            offset: 0,
            strict: true,
        });
        *carried = revision;
        node
    };
    let shown = Rc::new(RefCell::new(Vec::new()));
    let received = shown.clone();
    let window = cx.open_window(size(px(240.), px(96.)), |_, cx| {
        let tree = cx.new(|_| ViewTree::new(asked(1_500, 1)));
        let subscription = cx.subscribe(&tree, move |_, _, event: &wire::Event, _| {
            if let wire::Event::UniformListRange { start, .. } = event {
                received.borrow_mut().push(*start);
            }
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
    let drawn = |native: &mut gpui_kit::VisualTestContext| {
        native.update(|window, cx| {
            crate::render::draw_frame(window, cx);
            crate::render::draw_frame(window, cx);
        });
        native.run_until_parked();
    };
    drawn(&mut native);
    assert_eq!(
        shown.borrow().last(),
        Some(&1_500),
        "the request scrolled the list"
    );
    tree.read_with(&native, |tree, _| {
        let state = tree.uniform_lists.get(&vec![named_id("uniform")]).unwrap();
        state
            .scroll
            .0
            .borrow()
            .base_handle
            .set_offset(point(px(0.), px(-1_000. * 24.)));
    });
    native.update(|_, cx| tree.update(cx, |_, cx| cx.notify()));
    drawn(&mut native);
    assert_eq!(
        shown.borrow().last(),
        Some(&1_000),
        "a frame carrying the request on leaves the wheel where it is: {:?}",
        shown.borrow()
    );
    native.update(|_, cx| tree.update(cx, |tree, cx| tree.replace(asked(100, 2), &[], cx)));
    drawn(&mut native);
    assert_eq!(shown.borrow().last(), Some(&100), "{:?}", shown.borrow());
}

#[gpui_kit::test]
fn a_uniform_list_ends_where_the_bars_gutter_begins(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let width = 240.;
    let gutter = width - 16.;
    for count in [2_000, 3] {
        let mut node = uniform_node("uniform", count, 0..3);
        restyle(&mut node, |style| {
            style.background = Some(gpui_kit::red().into());
        });
        let window = cx.open_window(size(px(width), px(96.)), |_, _| ViewTree::new(node));
        let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
        native.update(|window, cx| {
            crate::render::draw_frame(window, cx);
            crate::render::draw_frame(window, cx);
        });
        native.run_until_parked();
        let (fill, bar): (Vec<_>, Vec<_>) = native.update(|window, _| {
            let scale = window.scale_factor();
            let quads = window.painted_quads();
            let edges = quads.iter().map(|quad| {
                let left = quad.bounds.origin.x.0 / scale;
                (left, left + quad.bounds.size.width.0 / scale)
            });
            edges.partition(|(left, _)| *left == 0.)
        });
        assert_eq!(
            fill,
            [(0., gutter)],
            "{count} rows: the list's box ends where the gutter begins"
        );
        let row = native.update(|window, _| {
            window
                .within(crate::render::view_id("uniform"))
                .find(crate::render::view_id("uniform/row:0"))
                .bounds()
        });
        assert_eq!(
            row.right(),
            px(gutter),
            "{count} rows: the rows end with it"
        );
        assert!(
            bar.iter()
                .all(|(left, right)| *left >= gutter && *right <= width),
            "{count} rows: the bar is in the gutter: {bar:?}"
        );
        assert_eq!(
            bar.is_empty(),
            count == 3,
            "{count} rows: a list that scrolls draws the bar: {bar:?}"
        );
    }
}

/// A list `100.` tall of twenty rows, each `wide`, which goes sideways to where they end.
fn going_sideways(wide: f32) -> wire::Node {
    let mut node = uniform_node("uniform", 20, 0..20);
    if let wire::Node::UniformList {
        horizontal_sizing,
        children,
        ..
    } = &mut node
    {
        *horizontal_sizing = wire::list::UniformListHorizontalSizing::Unconstrained;
        let row = |at: usize| {
            let id = format!("uniform/row:{at}");
            let label = text(&format!("uniform/label:{at}"), at.to_string());
            sized(&id, label, Some(fixed(wide)), Some(fixed(24.)))
        };
        *children = (0..20).map(row).collect();
    }
    node
}

#[gpui_kit::test]
fn a_uniform_list_whose_rows_go_on_past_its_side_says_so_at_its_foot(
    cx: &mut gpui_kit::TestAppContext,
) {
    use gpui_base::ScrollbarHandle as _;
    cx.update(gpui_kit::init);
    let (width, height, gutter) = (240., 96., 16.);
    for (wide, goes_on) in [(100., false), (600., true)] {
        let window = cx.open_window(size(px(width), px(height)), |_, _| {
            ViewTree::new(going_sideways(wide))
        });
        let tree = window.root(cx).unwrap();
        let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
        native.update(crate::render::draw_frame);
        native.update(crate::render::draw_frame);
        native.run_until_parked();
        let across = native.update(|window, _| {
            let scale = window.scale_factor();
            let mut edges = Vec::new();
            for quad in window.painted_quads() {
                let (left, top) = (quad.bounds.origin.x.0, quad.bounds.origin.y.0);
                let right = left + quad.bounds.size.width.0;
                if top / scale >= height - gutter && right / scale <= width - gutter {
                    edges.push((left / scale, right / scale));
                }
            }
            edges
        });
        assert_eq!(!across.is_empty(), goes_on, "rows of {wide}: {across:?}");
        if !goes_on {
            continue;
        }
        let at = |x: f32| point(px(x), px(height - gutter / 2.));
        let held = gpui_kit::MouseButton::Left;
        native.simulate_mouse_move(at(20.), None, Default::default());
        native.simulate_mouse_down(at(20.), held, Default::default());
        native.update(crate::render::draw_frame);
        native.simulate_mouse_move(at(80.), held, Default::default());
        native.simulate_mouse_up(at(80.), held, Default::default());
        native.update(crate::render::draw_frame);
        native.run_until_parked();
        let scroll = tree.read_with(&native, |tree, _| {
            tree.uniform_lists.values().next().unwrap().scroll.clone()
        });
        assert!(scroll.offset().x < px(0.), "{:?}", scroll.offset());
        scroll.scroll_to_bottom();
        native.update(|window, cx| {
            tree.update(cx, |_, cx| cx.notify());
            crate::render::draw_frame(window, cx);
            crate::render::draw_frame(window, cx);
        });
        let last = native.update(|window, _| {
            window
                .within(crate::render::view_id("uniform"))
                .find(crate::render::view_id("uniform/row:19"))
                .bounds()
        });
        assert_eq!(last.bottom(), px(height - gutter), "clear of the bar");
    }
}

#[gpui_kit::test]
fn where_a_finger_scrolls_a_uniform_lists_rows_take_its_whole_width(
    cx: &mut gpui_kit::TestAppContext,
) {
    crate::contract::testing::touch_first_for_test(true);
    cx.update(gpui_kit::init);
    let node = uniform_node("uniform", 2_000, 0..3);
    let window = cx.open_window(size(px(240.), px(96.)), |_, _| ViewTree::new(node));
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    native.update(crate::render::draw_frame);
    native.update(crate::render::draw_frame);
    let row = native.update(|window, _| {
        window
            .within(crate::render::view_id("uniform"))
            .find(crate::render::view_id("uniform/row:0"))
            .bounds()
    });
    crate::contract::testing::touch_first_for_test(false);
    assert_eq!((row.left(), row.right()), (px(0.), px(240.)));
}

#[gpui_kit::test]
fn a_desktop_uniform_list_keeps_its_gutter_beside_even_the_widest_rows(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(gpui_kit::init);
    let mut list = uniform_node("uniform", 200, 0..5);
    let wire::Node::UniformList { path, .. } = &mut list else {
        unreachable!()
    };
    path.insert(0, named_id("strip"));
    restyle(&mut list, |style| {
        style.size.width = Some(fixed(600.));
        style.min_size.width = Some(fixed(600.));
    });
    let mut strip = div().size_full().flex();
    strip.style().overflow.x = Some(gpui_kit::Overflow::Scroll);
    let root = container_with_style("strip", strip.style().clone(), [list]);
    let window = cx.open_window(size(px(240.), px(96.)), |_, _| ViewTree::new(root));
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    native.update(crate::render::draw_frame);
    native.update(crate::render::draw_frame);
    native.update(|window, _| {
        let row = window
            .within(crate::render::view_id("uniform"))
            .find(crate::render::view_id("uniform/row:0"))
            .bounds();
        assert_eq!(row.right(), px(600. - 16.));
        let gutter = 16. * window.scale_factor();
        let vertical = window
            .painted_quads()
            .into_iter()
            .any(|quad| quad.bounds.size.width.0 <= gutter && quad.bounds.size.height.0 > gutter);
        assert!(!vertical, "the gutter is still off to the right");
    });
}

#[gpui_kit::test]
fn the_wheel_over_the_bars_gutter_scrolls_the_list(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let node = uniform_node("uniform", 2_000, 0..3);
    let window = cx.open_window(size(px(240.), px(96.)), |_, _| ViewTree::new(node));
    let tree = window.root(cx).unwrap();
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    native.update(crate::render::draw_frame);
    native.simulate_event(gpui_kit::ScrollEvent {
        position: point(px(232.), px(48.)),
        delta: gpui_kit::ScrollDelta::Pixels(point(px(0.), px(-240.))),
        ..Default::default()
    });
    native.update(crate::render::draw_frame);
    native.run_until_parked();
    let top = tree.read_with(&native, |tree, _| {
        let state = tree.uniform_lists.get(&vec![named_id("uniform")]).unwrap();
        state.requested.clone().map(|rows| rows.start)
    });
    assert_eq!(top, Some(10), "ten rows of 24 px down");
}

#[gpui_kit::test]
fn the_wheel_over_the_bars_gutter_reaches_the_page_as_over_the_rows(
    cx: &mut gpui_kit::TestAppContext,
) {
    use gpui_base::ScrollbarHandle as _;
    cx.update(gpui_kit::init);
    let offsets = |cx: &mut gpui_kit::TestAppContext, count: usize, x: f32| {
        let mut style = div()
            .flex()
            .flex_col()
            .w(px(240.))
            .h(px(96.))
            .style()
            .clone();
        style.overflow.y = Some(gpui_kit::Overflow::Scroll);
        let filler = sized(
            "filler",
            text("filler/label", "Filler"),
            Some(fill()),
            Some(fixed(300.)),
        );
        let mut list = uniform_node("uniform", count, 0..3);
        restyle(&mut list, |own| {
            own.overflow.y = Some(gpui_kit::Overflow::Scroll);
        });
        let node = container_with_style("page", style, [list, filler]);
        let window = cx.open_window(size(px(240.), px(96.)), |_, _| ViewTree::new(node));
        let tree = window.root(cx).unwrap();
        let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
        native.update(|window, cx| {
            crate::render::draw_frame(window, cx);
            crate::render::draw_frame(window, cx);
        });
        native.simulate_event(gpui_kit::ScrollEvent {
            position: point(px(x), px(48.)),
            delta: gpui_kit::ScrollDelta::Pixels(point(px(0.), px(-50.))),
            ..Default::default()
        });
        native.update(crate::render::draw_frame);
        native.run_until_parked();
        tree.read_with(&native, |tree, _| {
            let list = tree.uniform_lists.get(&vec![named_id("uniform")]).unwrap();
            (
                f32::from(tree.scrolls[&vec![named_id("page")]].handle.offset().y),
                f32::from(list.scroll.offset().y),
            )
        })
    };
    for (count, page_and_list) in [(3, (-50., 0.)), (2_000, (0., -50.))] {
        let over_rows = offsets(cx, count, 100.);
        let over_gutter = offsets(cx, count, 232.);
        assert_eq!(
            over_rows, page_and_list,
            "{count} rows: (page, list) one of them takes the wheel"
        );
        assert_eq!(
            over_gutter, over_rows,
            "{count} rows: (page, list) over the gutter as over the rows"
        );
    }
}

#[gpui_kit::test]
fn each_of_two_lists_side_by_side_drags_its_own_bar(cx: &mut gpui_kit::TestAppContext) {
    use gpui_base::ScrollbarHandle as _;
    cx.update(gpui_kit::init);
    let node = axis_container(
        "pair",
        Axis::Row,
        [
            uniform_node("a", 2_000, 0..3),
            uniform_node("b", 2_000, 0..3),
        ],
    );
    let window = cx.open_window(size(px(248.), px(96.)), |_, _| ViewTree::new(node));
    let tree = window.root(cx).unwrap();
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    native.update(|window, cx| {
        crate::render::draw_frame(window, cx);
        crate::render::draw_frame(window, cx);
    });
    native.run_until_parked();
    let rows_end = native.update(|window, _| {
        window
            .within(crate::render::view_id("b"))
            .find(crate::render::view_id("b/row:0"))
            .bounds()
            .right()
    });
    let x = rows_end + px(8.);
    native.simulate_mouse_move(point(x, px(12.)), None, Default::default());
    native.simulate_mouse_down(
        point(x, px(12.)),
        gpui_kit::MouseButton::Left,
        Default::default(),
    );
    native.update(crate::render::draw_frame);
    native.simulate_mouse_move(
        point(x, px(60.)),
        gpui_kit::MouseButton::Left,
        Default::default(),
    );
    native.update(crate::render::draw_frame);
    native.run_until_parked();
    let [a, b] = tree.read_with(&native, |tree, _| {
        ["a", "b"].map(|id| {
            let list = tree.uniform_lists.get(&vec![named_id(id)]).unwrap();
            f32::from(list.scroll.offset().y)
        })
    });
    assert_eq!(a, 0., "the first list stays (the second is at {b})");
    assert!(b < 0., "the second list scrolls: {b}");
}

#[cfg(feature = "door")]
#[gpui_kit::test]
fn the_door_says_which_rows_a_list_holds_past_the_edge_of_the_screen(
    cx: &mut gpui_kit::TestAppContext,
) {
    use crate::ax::{inspect::Ask, tests::asked};
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::ax::natives::serve(cx);
    });
    let mut list = uniform_node("rooms", 40, 0..40);
    restyle(&mut list, |own| {
        own.overflow.y = Some(gpui_kit::Overflow::Scroll);
    });
    let window = cx.open_window(size(px(240.), px(96.)), |_, _| ViewTree::new(list));
    let tree = window.root(cx).unwrap();
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    native.update(crate::render::draw_frame);
    native.run_until_parked();
    let (status, body) = asked(Ask::Tree(None), (window.into(), "org/rooms", tree), cx);
    assert_eq!(status, 200, "{body}");
    let nodes: Vec<serde_json::Value> = serde_json::from_str(&body).unwrap();
    let undrawn = |row: &str| {
        let node = nodes.iter().find(|node| node["text"] == row);
        node.expect("the list holds it")["undrawn"] == true
    };
    assert_eq!((undrawn("Row 0"), undrawn("Row 39")), (false, true));
}

#[cfg(feature = "door")]
#[gpui_kit::test]
fn a_wheel_at_a_list_asks_the_view_for_the_rows_it_brings(cx: &mut gpui_kit::TestAppContext) {
    use crate::ax::shown;
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::ax::natives::serve(cx);
    });
    let sent = |rows: Range<usize>| {
        let mut list = uniform_node("rooms", 200, rows);
        restyle(&mut list, |own| {
            own.overflow.y = Some(gpui_kit::Overflow::Scroll);
        });
        list
    };
    let window = cx.open_window(size(px(240.), px(96.)), |_, _| ViewTree::new(sent(0..4)));
    let tree = window.root(cx).unwrap();
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    native.update(|window, cx| {
        crate::render::draw_frame(window, cx);
        crate::render::draw_frame(window, cx);
    });
    native.run_until_parked();
    let list = native
        .update(|_, cx| shown::view(tree.entity_id(), &[named_id("rooms")], cx))
        .expect("the list is recorded");
    let at = native.update(|window, _| list.visible(window).center());
    let by = gpui_kit::point(px(0.), px(-480.));
    native.update(|window, cx| shown::wheel(at, by, window, cx));
    native.run_until_parked();
    let rows = tree.read_with(&native, |tree, _| {
        let state = tree.uniform_lists.get(&vec![named_id("rooms")]).unwrap();
        state.requested.clone().expect("the wheel asks for rows")
    });
    assert!(rows.start >= 20, "{rows:?}");
    tree.update(&mut native, |tree, cx| {
        tree.replace(sent(rows.clone()), &[], cx);
    });
    native.update(crate::render::draw_frame);
    let texts: Vec<String> = native
        .update(|_, cx| tree.read(cx).inspect(cx))
        .into_iter()
        .filter_map(|node| node.text)
        .collect();
    assert!(texts.contains(&format!("Row {}", rows.start)), "{texts:?}");
}
