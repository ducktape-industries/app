//! `text.measure` in the faces the app bundles, through the Linux text system with none of the
//! machine's.
use super::*;
use gpui_kit::HeadlessAppContext;
use view_wire::methods::{TextRun, TextSize};

fn run(text: &str, family: &str, size: f32) -> TextRun {
    TextRun {
        text: text.into(),
        family: family.into(),
        size,
        weight: 400.,
    }
}

fn measured(runs: &[TextRun], scale: Option<f32>) -> Vec<TextSize> {
    let mut cx = HeadlessAppContext::new(Arc::new(crate::fonts::font_fallback::text_system()));
    cx.update(gpui_kit::init);
    let window = cx
        .open_window(size(px(400.), px(200.)), |_, cx| {
            cx.new(|_| ViewTree::new(wire::Node::empty()))
        })
        .unwrap();
    cx.update_window(window.into(), |_, window, cx| {
        crate::render::measure_text(runs, scale, window, cx)
    })
    .unwrap()
}

#[test]
fn each_run_is_answered_in_order_in_the_face_it_names() {
    assert!(measured(&[], None).is_empty());
    let mono = design::fonts::FAMILY_MONO;
    let sizes = measured(
        &[
            run("iiii", "", 14.),
            run("WWWW", "", 14.),
            run("iiii", mono, 14.),
        ],
        None,
    );
    assert_eq!(sizes.len(), 3);
    assert!(sizes[0].width < sizes[1].width, "{sizes:?}");
    assert!(sizes[0].width < sizes[2].width, "{sizes:?}");
    assert!(sizes.iter().all(|size| size.height > 0.), "{sizes:?}");
}

#[test]
fn a_run_of_lines_is_as_wide_as_its_widest_and_as_tall_as_its_lines() {
    let sizes = measured(
        &[
            run("iii", "", 14.),
            run("WWWW", "", 14.),
            run("iii\nWWWW", "", 14.),
        ],
        None,
    );
    assert_eq!(sizes[2].width, sizes[1].width);
    assert_eq!(sizes[2].height, sizes[0].height * 2.);
}

#[test]
fn a_scaled_window_measures_at_the_drawn_size_in_the_views_units() {
    let drawn = measured(&[run("WWWW", "", 28.)], None)[0];
    let scaled = measured(&[run("WWWW", "", 14.)], Some(2.))[0];
    assert_eq!(scaled.width, drawn.width / 2.);
    assert_eq!(scaled.height, drawn.height / 2.);
}
