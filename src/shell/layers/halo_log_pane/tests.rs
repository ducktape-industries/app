use super::HaloLogPane;
use crate::shell::halo_log::tests::{Halos, click, runs, says, shows};
use crate::shell::layers::tests::{Seed, open_console};
use ducktape_host::contract::HaloLog;
use gpui_kit::{
    EntityInputHandler as _, TestAppContext, VisualTestContext, WindowHandle, px, size,
};
use std::sync::Arc;

const HIGH: f32 = 600.;

fn opened(halos: &Halos, cx: &mut TestAppContext) -> VisualTestContext {
    opened_as(halos, cx).1
}

fn opened_as(
    halos: &Halos,
    cx: &mut TestAppContext,
) -> (WindowHandle<HaloLogPane>, VisualTestContext) {
    let (app, console, _, _) = open_console(Seed::boot(), cx);
    let own = app
        .windows
        .read_with(cx, |windows, _| windows.own(console).cloned())
        .expect("the console's entities");
    let log: Arc<dyn HaloLog> = halos.log.clone();
    let halo = app.net.halo.clone();
    let window = cx.open_window(size(px(1_000.), px(HIGH)), move |window, cx| {
        HaloLogPane::of(halo, &own.dark, Ok(log), window, cx)
    });
    cx.run_until_parked();
    let mut native = VisualTestContext::from_window(window.into(), cx);
    drawn_settled(&mut native);
    (window, native)
}

fn drawn_settled(native: &mut VisualTestContext) {
    crate::shell::layers::tests::drawn(native);
    native.run_until_parked();
}

fn find(typed: &str, native: &mut VisualTestContext) {
    native.simulate_input(typed);
    native.run_until_parked();
}

fn into_the_search(native: &mut VisualTestContext) {
    click(native, "Find in the log");
}

#[gpui_kit::test]
fn the_window_follows_the_newest_line_as_the_feed_does(cx: &mut TestAppContext) {
    let halos = Halos::new();
    halos.write(0..300);
    let mut native = opened(&halos, cx);
    assert!(shows(&mut native, 299, HIGH));
    halos.write(300..301);
    native.run_until_parked();
    assert!(shows(&mut native, 300, HIGH));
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
    halos.write(60..61);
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
    let named = crate::shell::layers::tests::drawn(&mut native)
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
