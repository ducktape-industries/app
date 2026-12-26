use super::*;
use crate::perf::{on_for_test, snapshot};
use gpui_kit::{
    GaveUp, GivenUp, Styled as _, TestAppContext, VisualTestContext, Whole, div, px, size,
};
use std::{panic::Location, time::Duration};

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
        given_up: &[],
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

#[test]
fn a_draw_of_the_whole_window_that_was_asked_for_names_the_line_that_asked() {
    let _on = on_for_test();
    let by = Location::caller();
    draw("refreshed-test", Some(Whole::Refreshed(by)), 200);

    let shell = &snapshot(false)["shell"];
    let named = format!("draws.whole.refreshed.{}:{}", by.file(), by.line());
    assert_eq!(shell["draws.whole.refreshed"], 1);
    assert_eq!(shell[named], 1);
}

#[test]
fn what_a_draw_gave_up_is_counted_by_why_with_its_time_and_views() {
    let _on = on_for_test();
    let tries = [(20, 700), (40, 900)].map(|(views, us)| GivenUp {
        why: GaveUp::OfTheWindow,
        views,
        took: Duration::from_micros(us),
    });
    drew(Drew {
        asked_by: &["given-up-test"],
        whole: None,
        views: 61,
        given_up: &tries,
        took: Duration::from_micros(2_000),
    });
    let shell = &snapshot(false)["shell"];
    let (took, views) = (
        &shell["draws.given_up.ofthewindow"],
        &shell["draws.given_up.ofthewindow.views"],
    );
    assert_eq!((&took["n"], &took["sum"]), (&2.into(), &1_600.into()));
    assert_eq!((&views["sum"], &views["max"]), (&60.into(), &40.into()));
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
