use super::*;
use crate::render::ViewTree;
use gpui_kit::{Styled, Window, px, size};

const KEY: perf::Key = perf::Key::View {
    program: "debug-separation",
    instance: 1,
};

fn count(stage: &str) -> u64 {
    perf::snapshot(true)["views"]["debug-separation/1"][stage]
        .as_u64()
        .unwrap_or(0)
}

#[test]
fn disabled_and_unattributed_arrivals_do_not_record() {
    let _perf = perf::off_for_test();
    let root = wire::Node::empty();
    let styles = wire::Styles::default();
    arrived(Some(KEY), &root, &styles, &root, &styles);
    perf::switch(true);
    arrived(None, &root, &styles, &root, &styles);
    assert_eq!(count("tree.arrivals"), 0);
    arrived(Some(KEY), &root, &styles, &root, &styles);
    assert_eq!(count("tree.arrivals"), 1);
    assert_eq!(count("tree.changes"), 0);
    perf::switch(false);
    arrived(Some(KEY), &root, &styles, &root, &styles);
    assert_eq!(count("tree.arrivals"), 1);
}

#[test]
fn reparsed_and_extended_styles_are_not_changed_data() {
    let _perf = perf::on_for_test();
    let root = wire::Node::empty();
    let styles = |width| {
        let mut styles = wire::Styles::default();
        styles
            .extend(vec![crate::render::wire_style(
                gpui_kit::StyleRefinement::default().w(px(width)),
            )])
            .unwrap();
        styles
    };
    let previous = styles(12.);
    arrived(Some(KEY), &root, &styles(12.), &root, &previous);
    let mut extended = previous.clone();
    extended
        .extend(vec![crate::render::wire_style(
            gpui_kit::StyleRefinement::default().w(px(17.)),
        )])
        .unwrap();
    arrived(Some(KEY), &root, &extended, &root, &previous);
    assert_eq!(count("tree.arrivals"), 2);
    assert_eq!(count("tree.changes"), 0);
    arrived(Some(KEY), &root, &styles(173.), &root, &previous);
    assert_eq!(count("tree.arrivals"), 3);
    assert_eq!(count("tree.changes"), 1);
}

#[gpui_kit::test]
fn native_renders_inputs_and_arrivals_remain_separate(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let _perf = perf::on_for_test();
    let root = wire::Node::Text(wire::TextNode {
        id: None,
        style: crate::render::test_style(gpui_kit::StyleRefinement::default()),
        content: "before".into(),
        transform: None,
    });
    let window = cx.open_window(size(px(320.), px(240.)), |_: &mut Window, _| {
        ViewTree::new(root.clone()).with_perf_key(KEY)
    });
    let tree = window.root(cx).unwrap();
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    native.update(crate::render::draw_frame);
    let renders = count("renders");
    assert!(renders > 0);
    assert_eq!(count("tree.arrivals"), 0);
    tree.read_with(&native, |tree, _| tree.activate());
    assert_eq!(count("activations"), 1);
    assert_eq!(count("renders"), renders);
    tree.update(&mut native, |tree, cx| tree.replace(root.clone(), &[], cx));
    native.update(crate::render::draw_frame);
    assert_eq!(count("tree.arrivals"), 1);
    assert_eq!(count("tree.changes"), 0);
    let wire::Node::Text(mut label) = root else {
        unreachable!()
    };
    label.content = "after".into();
    tree.update(&mut native, |tree, cx| {
        tree.replace(wire::Node::Text(label), &[], cx);
    });
    native.update(crate::render::draw_frame);
    assert_eq!(count("tree.arrivals"), 2);
    assert_eq!(count("tree.changes"), 1);
    assert_eq!(count("activations"), 1);
}

#[gpui_kit::test]
fn a_render_is_counted_to_its_program_with_the_counters_off(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let _perf = perf::off_for_test();
    let key = perf::Key::View {
        program: "spent-renders",
        instance: 1,
    };
    let window = cx.open_window(size(px(320.), px(240.)), |_: &mut Window, _| {
        ViewTree::new(wire::Node::empty()).with_perf_key(key)
    });
    let tree = window.root(cx).unwrap();
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    let renders = || crate::spent::by_program()["spent-renders"].renders;
    native.update(crate::render::draw_frame);
    let before = renders();
    tree.update(&mut native, |_, cx| cx.notify());
    native.update(crate::render::draw_frame);
    assert!(renders() > before);
}
