use super::HaloLogPane;
use crate::shell::halo_log::tests::{Counted, Halos, click, runs, says, shows, wheel, wheel_amid};
use crate::shell::layers::tests::{Seed, drawn, holding, open_console};
use ducktape_host::contract::HaloLog;
use gpui_kit::{
    Context, Empty, EntityInputHandler as _, Role, TestAppContext, VisualTestContext, Window,
    WindowHandle, WindowVisibility, px, size,
};
use std::ops::Range;
use std::sync::Arc;

const HIGH: f32 = 600.;

fn opened(halos: &Halos, cx: &mut TestAppContext) -> VisualTestContext {
    opened_as(halos, cx).1
}

fn opened_as(
    halos: &Halos,
    cx: &mut TestAppContext,
) -> (WindowHandle<HaloLogPane>, VisualTestContext) {
    opened_over(halos.log.clone(), cx)
}

fn opened_over(
    log: Arc<dyn HaloLog>,
    cx: &mut TestAppContext,
) -> (WindowHandle<HaloLogPane>, VisualTestContext) {
    let pane = pane_of(log, cx);
    let window = cx.open_window(size(px(1_000.), px(HIGH)), pane);
    cx.run_until_parked();
    let mut native = VisualTestContext::from_window(window.into(), cx);
    drawn_settled(&mut native);
    (window, native)
}

fn opened_unseen(halos: &Halos, cx: &mut TestAppContext) -> VisualTestContext {
    let pane = pane_of(halos.log.clone(), cx);
    let window = cx.open_window(size(px(1_000.), px(HIGH)), |_, _| Empty);
    let mut native = VisualTestContext::from_window(window.into(), cx);
    native.simulate_visibility_change(WindowVisibility::Hidden);
    native.update(|window, cx| window.replace_root(cx, pane));
    drawn_settled(&mut native);
    native
}

fn pane_of(
    log: Arc<dyn HaloLog>,
    cx: &mut TestAppContext,
) -> impl FnOnce(&mut Window, &mut Context<HaloLogPane>) -> HaloLogPane + 'static {
    let (app, console, _, _) = open_console(Seed::boot(), cx);
    let own = app
        .windows
        .read_with(cx, |windows, _| windows.own(console).cloned())
        .expect("the console's entities");
    let halo = app.net.halo.clone();
    move |window, cx| HaloLogPane::of(halo, &own.dark, Ok(log), window, cx)
}

fn drawn_settled(native: &mut VisualTestContext) {
    drawn(native);
    native.run_until_parked();
}

fn find(typed: &str, native: &mut VisualTestContext) {
    native.simulate_input(typed);
    native.run_until_parked();
}

fn into_the_search(native: &mut VisualTestContext) {
    click(native, "Find in the log");
}

fn into_the_lines(native: &mut VisualTestContext) {
    for _ in 0..20 {
        native.update(|window, cx| window.focus_next(cx));
        drawn(native);
        let held = native.update(holding);
        if held.is_some_and(|held| held.borrow().native.role == Some(Role::Log)) {
            return;
        }
    }
    panic!("the keys never reach the lines");
}

#[gpui_kit::test]
fn a_line_the_halo_writes_appears_and_the_window_follows_the_newest(cx: &mut TestAppContext) {
    let halos = Halos::new();
    let mut native = opened(&halos, cx);
    assert!(says(&mut native, "No lines yet"));
    halos.write_line(7, tracing::Level::WARN, "an epoch close was not followed");
    native.run_until_parked();
    assert_eq!(runs(&mut native).len(), 1);
    assert!(!says(&mut native, "No lines yet"));
    halos.write(8..300);
    native.run_until_parked();
    assert!(shows(&mut native, 299, HIGH));
    assert!(!shows(&mut native, 7, HIGH));
    halos.write(300..301);
    native.run_until_parked();
    assert!(shows(&mut native, 300, HIGH));
}

#[gpui_kit::test]
fn lines_written_while_others_are_read_all_appear(cx: &mut TestAppContext) {
    let halos = Halos::new();
    let mut native = opened(&halos, cx);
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
    let mut native = opened(&halos, cx);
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
        assert!(shows(&mut native, 60 + steps, HIGH));
    }
}

#[gpui_kit::test]
fn scrolled_back_to_the_end_it_follows_however_far_a_line_has_come(cx: &mut TestAppContext) {
    let halos = Halos::new();
    halos.write(0..60);
    let mut native = opened(&halos, cx);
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
        assert!(shows(&mut native, 60 + steps, HIGH));
    }
}

#[gpui_kit::test]
fn back_in_view_it_reads_the_newest_screen_however_much_it_missed(cx: &mut TestAppContext) {
    let halos = Halos::new();
    halos.write(1_000..1_060);
    let log = Counted::over(&halos);
    let (_, mut native) = opened_over(log.clone(), cx);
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
        assert!(shows(&mut native, last, HIGH));
        log.reads()
    };
    let few = missed(1_060..2_060);
    let many = missed(2_060..9_060);
    assert_eq!(few, many);
    wheel(&mut native, -600.);
    let seen = runs(&mut native);
    assert!(seen.windows(2).all(|two| two[0].0 + 1 == two[1].0));
    assert!(!shows(&mut native, 9_059, HIGH));
}

#[gpui_kit::test]
fn scrolled_up_it_holds_its_place_and_its_button_returns_to_the_newest(cx: &mut TestAppContext) {
    let halos = Halos::new();
    halos.write(0..60);
    let mut native = opened(&halos, cx);
    assert!(shows(&mut native, 59, HIGH));
    wheel(&mut native, -600.);
    let held = runs(&mut native);
    assert!(!shows(&mut native, 59, HIGH));
    assert!(says(&mut native, "Newest"));
    halos.write(60..61);
    native.run_until_parked();
    assert_eq!(runs(&mut native), held);
    assert!(says(&mut native, "1 new line"));
    halos.write(61..200);
    native.run_until_parked();
    assert_eq!(runs(&mut native), held);
    click(&mut native, "140 new lines");
    assert!(shows(&mut native, 199, HIGH));
    assert!(!says(&mut native, "Newest"));
}

#[gpui_kit::test]
fn scrolling_up_reads_on_to_the_logs_beginning_and_back_down_to_its_end(cx: &mut TestAppContext) {
    let halos = Halos::new();
    halos.write(0..500);
    let mut native = opened(&halos, cx);
    let mut top = 499;
    while !shows(&mut native, 0, HIGH) {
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
        if shows(&mut native, 499, HIGH) {
            break;
        }
        wheel(&mut native, 200.);
    }
    assert!(shows(&mut native, 499, HIGH));
    assert!(!says(&mut native, "Newest"));
    halos.write(500..501);
    native.run_until_parked();
    assert!(shows(&mut native, 500, HIGH));
}

#[gpui_kit::test]
fn the_keys_scroll_it_home_to_the_beginning_and_end_to_the_newest(cx: &mut TestAppContext) {
    let halos = Halos::new();
    halos.write(0..500);
    let mut native = opened(&halos, cx);
    into_the_lines(&mut native);
    native.simulate_keystrokes("home");
    native.run_until_parked();
    assert!(shows(&mut native, 0, HIGH));
    assert!(says(&mut native, "Newest"));
    native.simulate_keystrokes("pagedown");
    native.run_until_parked();
    assert!(!shows(&mut native, 0, HIGH));
    native.simulate_keystrokes("end");
    native.run_until_parked();
    assert!(shows(&mut native, 499, HIGH));
    assert!(!says(&mut native, "Newest"));
}

#[gpui_kit::test]
fn a_search_leaves_the_lines_that_hold_it_from_the_whole_log_and_goes_on_as_lines_come(
    cx: &mut TestAppContext,
) {
    let halos = Halos::new();
    halos.write_line(1, tracing::Level::WARN, "an epoch close was not followed");
    halos.write(2..5_000);
    halos.write_line(5_001, tracing::Level::INFO, "the epoch closed");
    let mut native = opened(&halos, cx);
    into_the_search(&mut native);
    find("EPOCH", &mut native);
    let found: Vec<u32> = runs(&mut native).into_iter().map(|(run, _)| run).collect();
    assert_eq!(found, [1, 5_001]);
    halos.write(5_002..5_010);
    halos.write_line(5_011, tracing::Level::INFO, "the epoch opened");
    native.run_until_parked();
    let found: Vec<u32> = runs(&mut native).into_iter().map(|(run, _)| run).collect();
    assert_eq!(found, [1, 5_001, 5_011]);
    click(&mut native, "Errors");
    assert!(runs(&mut native).is_empty());
    assert!(says(
        &mut native,
        "No line kept holds that. The whole log was searched."
    ));
    click(&mut native, "Show every line");
    assert!(shows(&mut native, 5_011, HIGH));
    assert!(shows(&mut native, 5_009, HIGH));
}

#[gpui_kit::test]
fn a_log_with_no_errors_says_so_and_never_that_words_were_not_found(cx: &mut TestAppContext) {
    let halos = Halos::new();
    halos.write(0..60);
    let mut native = opened(&halos, cx);
    click(&mut native, "Errors");
    assert!(says(&mut native, "No errors. The whole log was searched."));
}

#[gpui_kit::test]
fn a_line_that_comes_leaves_what_is_being_typed_into_the_search(cx: &mut TestAppContext) {
    let halos = Halos::new();
    halos.write(0..60);
    let (pane, mut native) = opened_as(&halos, cx);
    into_the_search(&mut native);
    let search = pane
        .read_with(&native, |pane, _| {
            pane.open
                .as_ref()
                .ok()
                .map(|open| open.search.state.clone())
        })
        .expect("the window")
        .expect("the search");
    native.update(|window, cx| {
        search.update(cx, |field, cx| {
            field.replace_and_mark_text_in_range(None, "하", None, window, cx)
        })
    });
    native.run_until_parked();
    assert!(runs(&mut native).is_empty());
    halos.write_line(60, tracing::Level::INFO, "하루가 지났습니다");
    native.run_until_parked();
    assert!(shows(&mut native, 60, HIGH));
    let typed = search.read_with(&native, |field, _| field.value().to_string());
    assert_eq!(typed, "하");
}

#[gpui_kit::test]
fn every_line_asked_for_again_empties_the_search(cx: &mut TestAppContext) {
    let halos = Halos::new();
    halos.write(0..60);
    let (pane, mut native) = opened_as(&halos, cx);
    into_the_search(&mut native);
    find("nowhere", &mut native);
    click(&mut native, "Show every line");
    let typed = pane.read_with(&native, |pane, cx| pane.typed_now(cx));
    assert_eq!(typed.expect("the window"), "");
    assert!(shows(&mut native, 59, HIGH));
}

#[gpui_kit::test]
fn a_line_opens_to_its_values_and_to_the_lines_around_it(cx: &mut TestAppContext) {
    let halos = Halos::new();
    halos.write(0..400);
    halos.write_line(400, tracing::Level::WARN, "an epoch close was not followed");
    halos.write(401..900);
    let mut native = opened(&halos, cx);
    into_the_search(&mut native);
    find("epoch", &mut native);
    let named = drawn(&mut native)
        .into_iter()
        .find(|(_, name, _)| name.contains("run=400"))
        .expect("the line found")
        .1;
    assert!(!says(&mut native, "Copy line"));
    click(&mut native, &named);
    assert!(says(&mut native, "Copy line"));
    click(&mut native, "Show the lines around it");
    assert!(shows(&mut native, 400, HIGH));
    assert!(shows(&mut native, 399, HIGH));
    assert!(shows(&mut native, 401, HIGH));
    assert!(says(&mut native, "Copy line"), "it stays open");
}

#[gpui_kit::test]
fn the_lines_around_one_leave_no_way_to_a_newest_that_is_in_sight(cx: &mut TestAppContext) {
    let halos = Halos::new();
    halos.write(0..6);
    let mut native = opened(&halos, cx);
    let named = drawn(&mut native)
        .into_iter()
        .find(|(_, name, _)| name.contains("run=0"))
        .expect("the first line")
        .1;
    click(&mut native, &named);
    click(&mut native, "Show the lines around it");
    assert!(shows(&mut native, 5, HIGH));
    assert!(!says(&mut native, "Newest"));
    halos.write(6..60);
    native.run_until_parked();
    assert!(shows(&mut native, 59, HIGH), "the newest is followed");
}

#[gpui_kit::test]
fn a_log_not_read_yet_never_says_that_it_has_no_lines(cx: &mut TestAppContext) {
    let halos = Halos::new();
    halos.write(0..6);
    let mut native = opened_unseen(&halos, cx);
    assert!(runs(&mut native).is_empty());
    assert!(!says(&mut native, "No lines yet"));
    native.simulate_visibility_change(WindowVisibility::Visible);
    native.run_until_parked();
    assert!(shows(&mut native, 5, HIGH));
}

#[gpui_kit::test]
fn asked_for_twice_the_log_has_one_window(cx: &mut TestAppContext) {
    let (app, _, _, _) = open_console(Seed::boot(), cx);
    let windows = |cx: &TestAppContext| app.windows.read_with(cx, |it, _| it.handles().len());
    let before = windows(cx);
    for _ in 0..2 {
        app.windows
            .update(cx, |windows, cx| windows.open_halo_log(cx));
        cx.run_until_parked();
        assert_eq!(windows(cx), before + 1);
    }
}
