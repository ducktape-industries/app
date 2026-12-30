#![cfg(target_os = "linux")]

use super::*;
use gpui_kit::{HeadlessAppContext, ScaledPixels};

fn fills(text: &str, marked: &str, width: f32) -> Vec<Bounds<ScaledPixels>> {
    let mut cx = HeadlessAppContext::new(Arc::new(crate::fonts::font_fallback::text_system()));
    cx.update(gpui_kit::init);
    let start = text.find(marked).unwrap();
    let mut style = div()
        .w(px(width))
        .font_family(crate::fonts::FAMILY_MONO)
        .text_size(px(16.))
        .line_height(px(24.));
    let root = wire::Node::RichText {
        id: None,
        style: crate::render::test_style(style.style().clone()),
        text: text.into(),
        runs: wire::RichTextRuns::Highlights(Vec::new()),
        font_family_overrides: Vec::new(),
        clickable_ranges: Vec::new(),
        on_click: None,
        on_hover: None,
        tooltip: None,
        code_line: None,
        language: None,
        marks: vec![wire::TextMark {
            range: wire::TextRange {
                start: start as u32,
                end: (start + marked.len()) as u32,
            },
            mark: wire::Mark::Code,
        }]
        .into(),
        drawn_ranges: Default::default(),
        children: Vec::new(),
        aux_ranges: Default::default(),
    };
    let window = cx
        .open_window(size(px(width), px(200.)), |_, cx| {
            cx.new(|_| ViewTree::new(root))
        })
        .unwrap();
    cx.run_until_parked();
    cx.update_window(window.into(), |_, window, cx| {
        crate::render::draw_frame(window, cx);
        let code = crate::theme::hsla(crate::theme::palette(cx).code);
        let mut fills: Vec<_> = window
            .painted_quads()
            .into_iter()
            .filter(|quad| quad.background.as_solid() == Some(code))
            .map(|quad| quad.bounds)
            .collect();
        fills.sort_by(|a, b| a.top().0.total_cmp(&b.top().0));
        fills.dedup();
        fills
    })
    .unwrap()
}

#[test]
fn code_that_moves_to_the_next_row_leaves_no_fill_behind() {
    let code = "ducktape.prev";
    let single = fills("keep it as ducktape.prev", code, 400.);
    let wrapped = fills("keep it as ducktape.prev", code, 160.);
    assert_eq!(single.len(), 1);
    assert_eq!(wrapped, fills("keep it as\nducktape.prev", code, 160.));
    assert_eq!(wrapped.len(), 1);
    assert!(wrapped[0].top() > single[0].top());
    assert!(wrapped[0].left() < single[0].left());
}

#[test]
fn each_code_fragment_stops_at_its_last_glyph() {
    let wrapped = fills("run launchctl kickstart foo", "launchctl kickstart", 150.);
    assert_eq!(wrapped.len(), 2);
    let first = fills("run launchctl ", "launchctl ", 150.);
    assert_eq!(wrapped[0], first[0]);
    assert_eq!(wrapped[0].bottom(), wrapped[1].top());
    let second = fills("run launchctl\nkickstart foo", "kickstart", 150.);
    assert_eq!(wrapped[1], second[0]);
}

#[test]
fn a_link_over_two_lines_is_pressed_on_a_line_of_it() {
    let line = |row: f32, left: f32, right: f32| {
        Bounds::from_corners(
            point(px(left), px(row * 20.)),
            point(px(right), px((row + 1.) * 20.)),
        )
    };
    let stands = links::box_whose_middle_is_on_the_link;
    let [long, short] = [line(0., 120., 300.), line(1., 0., 90.)];
    assert_eq!(stands(&[]), None);
    assert_eq!(stands(&[short]), Some(short));
    assert_eq!(
        stands(&[long, short]),
        Some(long),
        "nothing of it in the middle"
    );
    let meeting = [line(0., 120., 300.), line(1., 0., 200.)];
    assert_eq!(stands(&meeting), Some(long.union(&line(1., 0., 200.))));
    let three = [line(0., 280., 300.), line(1., 0., 300.), line(2., 0., 20.)];
    let all = Bounds::from_corners(point(px(0.), px(0.)), point(px(300.), px(60.)));
    assert_eq!(stands(&three), Some(all));
}
