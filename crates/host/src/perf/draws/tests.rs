use super::*;
use crate::perf::{on_for_test, snapshot};
use gpui_kit::{Styled as _, TestAppContext, VisualTestContext, Whole, div, px, size};
use std::time::Duration;

struct Bare;

impl gpui_kit::Render for Bare {
    fn render(
        &mut self,
        _: &mut gpui_kit::Window,
        _: &mut gpui_kit::Context<Self>,
    ) -> impl gpui_kit::IntoElement {
        div().size_full()
    }
}

fn draw(what: &'static str, whole: Option<Whole>, us: u64) {
    drew(Drew {
        asked_by: &[what],
        whole,
        views: 3,
        took: Duration::from_micros(us),
    });
}

#[test]
fn a_draw_is_counted_by_what_it_was_for_and_its_percentiles_are_of_all_of_them() {
    const WHAT: &str = "draws-test";
    let _on = on_for_test();
    for _ in 0..100 {
        draw(WHAT, None, 5_000);
    }
    for _ in 0..300 {
        draw(WHAT, None, 100);
    }
    draw(WHAT, Some(Whole::ReadAloud), 200);

    let shell = &snapshot(false)["shell"];
    let part = &shell[format!("draw.{WHAT}.part")];
    let read = |field: &str| part[field].as_u64().expect("a number");
    assert_eq!((read("n"), read("sum"), read("p50")), (400, 530_000, 100));
    for slow in ["p95", "max"] {
        assert!((5_000..5_050).contains(&read(slow)), "{part}");
    }
    assert_eq!(shell[format!("draw.{WHAT}.whole")]["max"], 200);
    assert_eq!(shell[format!("draw.{WHAT}.views")]["max"], 3);
    assert_eq!(shell["draws.whole.readaloud"], 1);

    let kept = so_far().expect("the counters are on");
    assert_eq!(kept[format!("draw.{WHAT}.part")], *part);
}

#[gpui_kit::test]
fn one_that_wants_no_draw_told_is_told_of_none(cx: &mut TestAppContext) {
    cx.update(|cx| {
        cx.tell_of_draws(DrawTeller {
            wants: || false,
            drew: |drew| panic!("{drew:?} was told"),
            showed: |showed| panic!("{showed:?} was told"),
        })
    });
    let window = cx.open_window(size(px(100.), px(100.)), |_, _| Bare);
    let mut native = VisualTestContext::from_window(window.into(), cx);
    native.update(crate::render::refresh_and_draw);
}
