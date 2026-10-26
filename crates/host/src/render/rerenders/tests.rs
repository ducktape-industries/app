use super::*;
use std::rc::Weak;

#[test]
fn arrivals_changes_and_native_renders_are_distinct() {
    let mut debug = Rerenders::default();
    debug.sync(true);
    let root = root();
    let changed = node_box(None, vec![]);
    let styles = crate::render::test_styles();
    debug.arrived(&root, &styles, &root, &styles);
    debug.arrived(&changed, &styles, &root, &styles);
    debug.rendered();
    debug.rendered();
    debug.rendered();
    debug.activated();
    let trace = debug.trace.as_ref().unwrap();
    assert_eq!(trace.arrivals.get(), 2);
    assert_eq!(trace.changes.get(), 1);
    assert_eq!(trace.renders.get(), 3);
    assert_eq!(trace.activations.get(), 1);
}

#[test]
fn disabling_retires_cached_annotations_and_reenabling_starts_clean() {
    let mut debug = Rerenders::default();
    debug.sync(true);
    let old = debug.trace.as_ref().unwrap().clone();
    debug.rendered();
    debug.sync(false);
    let root = root();
    let styles = crate::render::test_styles();
    debug.arrived(&root, &styles, &root, &styles);
    debug.rendered();
    assert!(!old.active.get());
    assert!(debug.trace.is_none());
    debug.sync(true);
    let current = debug.trace.as_ref().unwrap();
    assert!(!Rc::ptr_eq(&old, current));
    assert_eq!(current.renders.get(), 0);
    assert_eq!(current.arrivals.get(), 0);
}

#[test]
fn records_follow_current_pass_and_retained_elements_not_history() {
    let mut debug = Rerenders::default();
    debug.sync(true);
    let trace = debug.trace.as_ref().unwrap().clone();
    let key = NodeKey {
        path: vec![],
        anonymous: Some(1),
    };
    let retained = Rc::new(Counts::default());
    retained.seen.set(true);
    trace
        .nodes
        .borrow_mut()
        .insert(key.clone(), retained.clone());
    trace.retain_nodes();
    assert!(trace.nodes.borrow().contains_key(&key));
    debug.rendered();
    trace.retain_nodes();
    assert!(trace.nodes.borrow().contains_key(&key));
    retained.seen.set(true);
    drop(retained);
    trace.retain_nodes();
    assert!(trace.nodes.borrow().contains_key(&key));
    debug.rendered();
    trace.retain_nodes();
    assert!(trace.nodes.borrow().is_empty());
}

fn node_box(id: Option<wire::ElementIdWire>, children: Vec<wire::Node>) -> wire::Node {
    wire::Node::Container(view_wire::ContainerNode {
        id,
        style: crate::render::test_style(
            gpui_kit::StyleRefinement::default().w(px(24.)).h(px(24.)),
        ),
        interactivity: Default::default(),
        children,
    })
}

fn root() -> wire::Node {
    wire::Node::Container(view_wire::ContainerNode {
        id: Some(wire::ElementIdWire::Name("diagnostic-root".into())),
        style: crate::render::test_style(gpui_kit::StyleRefinement::default().size_full()),
        interactivity: Default::default(),
        children: vec![wire::Node::Text(wire::TextNode {
            id: Some(wire::ElementIdWire::Name("label".into())),
            style: crate::render::test_style(gpui_kit::StyleRefinement::default()),
            content: "before".into(),
            transform: None,
        })],
    })
}

#[gpui_kit::test]
fn native_annotations_distinguish_data_and_reconstruction_and_retire_cleanly(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::session::sync_debug(true, cx);
    });
    let mut root = root();
    let wire::Node::Container(container) = &mut root else {
        unreachable!()
    };
    container.children.extend([
        node_box(Some(wire::ElementIdWire::Name("1".into())), vec![]),
        node_box(Some(wire::ElementIdWire::Integer(1)), vec![]),
        node_box(Some(wire::ElementIdWire::Name("a/b".into())), vec![]),
        node_box(
            Some(wire::ElementIdWire::Name("a".into())),
            vec![node_box(
                Some(wire::ElementIdWire::Name("b".into())),
                vec![],
            )],
        ),
        node_box(Some(wire::ElementIdWire::Name("@8".into())), vec![]),
        node_box(None, vec![]),
    ]);
    let window = cx.open_window(size(px(320.), px(240.)), |_, _| ViewTree::new(root.clone()));
    let tree = window.root(cx).unwrap();
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    native.update(crate::render::draw_frame);
    let (trace, counts) = tree.read_with(&native, |tree, _| {
        let trace = tree.rerenders.trace.as_ref().unwrap().clone();
        let counts: Vec<_> = trace
            .nodes
            .borrow()
            .iter()
            .map(|(key, node)| {
                assert!(node.builds.get() > 0);
                assert!(node.layouts.get() > 0);
                assert!(node.paints.get() > 0);
                (key.clone(), Rc::downgrade(node))
            })
            .collect();
        assert_eq!(
            counts.len(),
            9,
            "distinct authored and anonymous identities"
        );
        (trace, counts)
    });
    let before = trace.renders.get();
    native.update(crate::render::draw_frame);
    assert_eq!(trace.renders.get(), before + 1);
    assert_eq!(trace.arrivals.get(), 0);
    tree.update(&mut native, |_, cx| cx.notify());
    native.update(crate::render::draw_frame);
    assert!(trace.renders.get() > before);
    assert_eq!(trace.arrivals.get(), 0);
    tree.read_with(&native, |tree, _| {
        let trace = tree.rerenders.trace.as_ref().unwrap();
        let nodes = trace.nodes.borrow();
        for (key, old) in &counts {
            let current = nodes.get(key).unwrap();
            assert!(
                Weak::ptr_eq(old, &Rc::downgrade(current)),
                "counter identity for {key:?}"
            );
            assert!(current.builds.get() > 1);
        }
    });
    tree.update(&mut native, |tree, cx| tree.replace(root.clone(), &[], cx));
    native.update(crate::render::draw_frame);
    assert_eq!(trace.arrivals.get(), 1);
    assert_eq!(trace.changes.get(), 0);
    let mut changed = root;
    let wire::Node::Container(container) = &mut changed else {
        unreachable!()
    };
    let wire::Node::Text(label) = &mut container.children[0] else {
        unreachable!()
    };
    label.content = "after".into();
    tree.update(&mut native, |tree, cx| tree.replace(changed, &[], cx));
    native.update(crate::render::draw_frame);
    assert_eq!(trace.arrivals.get(), 2);
    assert_eq!(trace.changes.get(), 1);
    native.update(|window, cx| {
        crate::session::sync_debug(false, cx);
        crate::render::refresh_and_draw(window, cx);
    });
    assert!(!trace.active.get());
    tree.read_with(&native, |tree, _| {
        assert!(tree.rerenders.trace.is_none());
        assert!(trace.nodes.borrow().is_empty());
    });
    native.update(|window, cx| {
        crate::session::sync_debug(true, cx);
        crate::render::refresh_and_draw(window, cx);
    });
    tree.read_with(&native, |tree, _| {
        let current = tree.rerenders.trace.as_ref().unwrap();
        assert!(!Rc::ptr_eq(&trace, current));
        assert_eq!(current.arrivals.get(), 0);
    });
}

#[gpui_kit::test]
fn native_tree_arrivals_compare_decoded_style_definitions(cx: &mut gpui_kit::TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::session::sync_debug(true, cx);
    });
    let root = root();
    let wire::Node::Container(container) = &root else {
        unreachable!()
    };
    let root_style = container.style;
    let window = cx.open_window(size(px(320.), px(240.)), |_, _| ViewTree::new(root.clone()));
    let tree = window.root(cx).unwrap();
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    native.update(crate::render::draw_frame);
    let trace = tree.read_with(&native, |tree, _| {
        tree.rerenders.trace.as_ref().unwrap().clone()
    });
    tree.update(&mut native, |tree, cx| {
        let mut reparsed = wire::Styles::default();
        reparsed
            .extend(
                (0..tree.styles.len())
                    .map(|index| wire::Style::new(&tree.styles[wire::StyleId(index as u32)]))
                    .collect(),
            )
            .unwrap();
        assert_eq!(reparsed, tree.styles);
        assert!(!reparsed.extends(&tree.styles));
        tree.replace(
            Tree {
                root: root.clone(),
                styles: reparsed,
            },
            &[],
            cx,
        );
    });
    native.update(crate::render::draw_frame);
    assert_eq!(trace.arrivals.get(), 1);
    assert_eq!(trace.changes.get(), 0);
    tree.update(&mut native, |tree, cx| {
        let mut extended = tree.styles.clone();
        extended
            .extend(vec![wire::Style::new(
                &gpui_kit::StyleRefinement::default().w(px(17.)),
            )])
            .unwrap();
        tree.replace(
            Tree {
                root: root.clone(),
                styles: extended,
            },
            &[],
            cx,
        );
    });
    native.update(crate::render::draw_frame);
    assert_eq!(trace.arrivals.get(), 2);
    assert_eq!(trace.changes.get(), 0);
    tree.update(&mut native, |tree, cx| {
        let mut changed = wire::Styles::default();
        changed
            .extend(
                (0..tree.styles.len())
                    .map(|index| {
                        let id = wire::StyleId(index as u32);
                        let mut style = tree.styles[id].clone();
                        if id == root_style {
                            style.size.width = Some(px(173.).into());
                        }
                        wire::Style::new(&style)
                    })
                    .collect(),
            )
            .unwrap();
        assert_eq!(root, tree.root);
        tree.replace(
            Tree {
                root: root.clone(),
                styles: changed,
            },
            &[],
            cx,
        );
    });
    native.update(crate::render::draw_frame);
    assert_eq!(trace.arrivals.get(), 3);
    assert_eq!(trace.changes.get(), 1);
}
