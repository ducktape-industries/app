use super::{Feed, HIGH};
use crate::shell::halo_log::tests::{Counted, Halos, runs, says, shows, wheel, wheel_amid};
use crate::shell::ink::Ink;
use crate::shell::layers::tests::press;
use ducktape_host::contract::HaloLog;
use ducktape_host::locale::Tongue;
use ducktape_host::session::HaloRun;
use gpui_kit::{
    Context, IntoElement, ParentElement as _, Render, Styled as _, TestAppContext,
    VisualTestContext, Window, WindowVisibility, div, prelude::FluentBuilder as _, px, size,
};
use std::ops::Range;
use std::sync::Arc;

/// The feed's head and the border over it.
const HEAD: f32 = 35.;

struct Settings {
    log: Arc<dyn HaloLog>,
    on_the_page: bool,
    draws: usize,
}

impl Render for Settings {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.draws += 1;
        let log = self.log.clone();
        div().w(px(516.)).when(self.on_the_page, |page| {
            page.child(Feed {
                log,
                run: HaloRun::Listed,
                ink: Ink::of(design::Look::default(), false),
                t: Tongue::English,
            })
        })
    }
}

fn shown(
    halos: &Halos,
    cx: &mut TestAppContext,
) -> (gpui_kit::WindowHandle<Settings>, VisualTestContext) {
    shown_of(halos.log.clone(), cx)
}

fn shown_of(
    log: Arc<dyn HaloLog>,
    cx: &mut TestAppContext,
) -> (gpui_kit::WindowHandle<Settings>, VisualTestContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        ducktape_host::ax::natives::serve(cx);
    });
    let window = cx.open_window(size(px(560.), px(400.)), move |_, _| Settings {
        log,
        on_the_page: true,
        draws: 0,
    });
    cx.run_until_parked();
    let native = VisualTestContext::from_window(window.into(), cx);
    (window, native)
}

fn on_screen(native: &mut VisualTestContext, run: u32) -> bool {
    shows(native, run, HIGH + HEAD)
}

#[gpui_kit::test]
fn a_line_the_halo_writes_appears_and_the_feed_follows_the_newest(cx: &mut TestAppContext) {
    let halos = Halos::new();
    let (_, mut native) = shown(&halos, cx);
    assert!(says(&mut native, "No lines yet"));
    halos.write_line(7, tracing::Level::WARN, "an epoch close was not followed");
    native.run_until_parked();
    assert_eq!(runs(&mut native).len(), 1);
    assert!(!says(&mut native, "No lines yet"));
    halos.write(8..80);
    native.run_until_parked();
    assert!(on_screen(&mut native, 79));
    assert!(!on_screen(&mut native, 7));
    halos.write(80..81);
    native.run_until_parked();
    assert!(on_screen(&mut native, 80));
}

#[gpui_kit::test]
fn lines_written_while_others_are_read_all_appear(cx: &mut TestAppContext) {
    let halos = Halos::new();
    let (_, mut native) = shown(&halos, cx);
    for run in 0..40 {
        halos.write(run..run + 1);
        native.executor().tick();
    }
    native.run_until_parked();
    let shown: Vec<u32> = runs(&mut native).into_iter().map(|(run, _)| run).collect();
    assert_eq!(shown.last(), Some(&39));
    assert!(shown.windows(2).all(|two| two[0] + 1 == two[1]));
}

#[gpui_kit::test]
fn a_wheel_turned_down_never_stops_it_following_however_far_a_line_has_come(
    cx: &mut TestAppContext,
) {
    let halos = Halos::new();
    halos.write(0..60);
    let (_, mut native) = shown(&halos, cx);
    wheel(&mut native, 20.);
    for steps in 0..12 {
        halos.write(60 + steps..61 + steps);
        for _ in 0..steps {
            native.executor().tick();
        }
        wheel_amid(&mut native, 20.);
        native.run_until_parked();
        assert!(!says(&mut native, "Newest"), "stopped {steps} steps in");
        assert!(!says(&mut native, "1 new line"), "stopped {steps} steps in");
        assert!(on_screen(&mut native, 60 + steps));
    }
}

#[gpui_kit::test]
fn scrolled_back_to_the_end_it_follows_however_far_a_line_has_come(cx: &mut TestAppContext) {
    let halos = Halos::new();
    halos.write(0..60);
    let (_, mut native) = shown(&halos, cx);
    for steps in 0..12 {
        wheel(&mut native, -100.);
        assert!(says(&mut native, "Newest"));
        halos.write(60 + steps..61 + steps);
        for _ in 0..steps {
            native.executor().tick();
        }
        wheel_amid(&mut native, 1_000.);
        native.run_until_parked();
        assert!(!says(&mut native, "Newest"), "left behind {steps} steps in");
        assert!(
            !says(&mut native, "1 new line"),
            "left behind {steps} steps in"
        );
        assert!(on_screen(&mut native, 60 + steps));
    }
}

#[gpui_kit::test]
fn back_in_view_it_reads_the_newest_screen_however_much_it_missed(cx: &mut TestAppContext) {
    let halos = Halos::new();
    halos.write(1_000..1_060);
    let log = Counted::over(&halos);
    let (_, mut native) = shown_of(log.clone(), cx);
    let mut missed = |lines: Range<u32>| {
        native.simulate_visibility_change(WindowVisibility::Hidden);
        native.run_until_parked();
        log.reads();
        let last = lines.end - 1;
        halos.write(lines);
        native.run_until_parked();
        assert_eq!(log.reads(), 0, "read while hidden");
        native.simulate_visibility_change(WindowVisibility::Visible);
        native.run_until_parked();
        assert!(on_screen(&mut native, last));
        log.reads()
    };
    let few = missed(1_060..2_060);
    let many = missed(2_060..9_060);
    assert_eq!(few, many);
    wheel(&mut native, -600.);
    let seen = runs(&mut native);
    assert!(seen.windows(2).all(|two| two[0].0 + 1 == two[1].0));
    assert!(!on_screen(&mut native, 9_059));
}

#[gpui_kit::test]
fn scrolled_up_it_holds_its_place_and_its_button_returns_to_the_newest(cx: &mut TestAppContext) {
    let halos = Halos::new();
    halos.write(0..60);
    let (_, mut native) = shown(&halos, cx);
    assert!(on_screen(&mut native, 59));
    wheel(&mut native, -600.);
    let held = runs(&mut native);
    assert!(!on_screen(&mut native, 59));
    assert!(says(&mut native, "Newest"));
    halos.write(60..61);
    native.run_until_parked();
    assert_eq!(runs(&mut native), held);
    assert!(says(&mut native, "1 new line"));
    halos.write(61..200);
    native.run_until_parked();
    assert_eq!(runs(&mut native), held);
    press("140 new lines", &mut native);
    native.run_until_parked();
    assert!(on_screen(&mut native, 199));
    assert!(!says(&mut native, "Newest"));
}

#[gpui_kit::test]
fn scrolling_up_reads_on_to_the_logs_beginning_and_back_down_to_its_end(cx: &mut TestAppContext) {
    let halos = Halos::new();
    halos.write(0..500);
    let (_, mut native) = shown(&halos, cx);
    let mut top = 499;
    while !on_screen(&mut native, 0) {
        wheel(&mut native, -200.);
        let seen = runs(&mut native);
        let first = seen.first().expect("lines on the screen").0;
        assert!(first < top, "scrolled up from {top} it stood at {first}");
        assert!(
            first + 60 > top,
            "scrolled up from {top} it jumped to {first}"
        );
        assert!(seen.windows(2).all(|two| two[0].0 + 1 == two[1].0));
        assert!(seen.len() < 100, "{} lines are held drawn", seen.len());
        top = first.max(1);
    }
    assert!(says(
        &mut native,
        "The log begins here. Nothing earlier is kept."
    ));
    for _ in 0..500 {
        if on_screen(&mut native, 499) {
            break;
        }
        wheel(&mut native, 200.);
    }
    assert!(on_screen(&mut native, 499));
    assert!(!says(&mut native, "Newest"));
    halos.write(500..501);
    native.run_until_parked();
    assert!(on_screen(&mut native, 500));
}

#[gpui_kit::test]
fn the_keys_scroll_it_home_to_the_beginning_and_end_to_the_newest(cx: &mut TestAppContext) {
    let halos = Halos::new();
    halos.write(0..500);
    let (_, mut native) = shown(&halos, cx);
    native.update(|window, cx| window.focus_next(cx));
    native.simulate_keystrokes("home");
    native.run_until_parked();
    assert!(on_screen(&mut native, 0));
    assert!(says(&mut native, "Newest"));
    native.simulate_keystrokes("pagedown");
    native.run_until_parked();
    assert!(!on_screen(&mut native, 0));
    native.simulate_keystrokes("end");
    native.run_until_parked();
    assert!(on_screen(&mut native, 499));
    assert!(!says(&mut native, "Newest"));
}

#[gpui_kit::test]
fn a_line_draws_nothing_while_the_feed_is_off_the_page(cx: &mut TestAppContext) {
    let halos = Halos::new();
    halos.write(0..60);
    let (settings, mut native) = shown(&halos, cx);
    let draws = |native: &mut VisualTestContext| {
        native.run_until_parked();
        let read = settings.read_with(native, |settings, _| settings.draws);
        read.expect("the window")
    };
    let before = draws(&mut native);
    halos.write(60..61);
    assert!(draws(&mut native) > before, "a line on the page is drawn");
    let turned = settings.update(&mut *native, |settings, _, cx| {
        settings.on_the_page = false;
        cx.notify();
    });
    turned.expect("the window");
    let before = draws(&mut native);
    halos.write(61..100);
    assert_eq!(draws(&mut native), before);
}
