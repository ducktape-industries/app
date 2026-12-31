//! The first opening over the launcher: who meets it, every way past it, and that nobody meets it twice.
use super::*;
use ducktape_host::session::Prefs;
use gpui_kit::{Modifiers, MouseButton, Pixels, Point, ScrollDelta, ScrollEvent, point};
use std::time::Duration;

fn first_install() -> Seed {
    let mut seed = Seed::boot();
    seed.prefs.intro_waits = true;
    seed
}

fn after(tenths: u32, native: &mut VisualTestContext) {
    for _ in 0..tenths {
        native.executor().advance_clock(Duration::from_millis(100));
        native.run_until_parked();
        native.update(|window, cx| {
            draw(window, cx);
        });
    }
}

fn draws(role: &str, name: &str, native: &mut VisualTestContext) -> bool {
    let nodes = native.update(draw);
    let mut nodes = nodes.as_array().unwrap().iter();
    nodes.any(|node| (node["role"] == role) & (node["name"] == name))
}

fn intro(native: &mut VisualTestContext) -> bool {
    draws("Heading", "ducktape", native)
}

fn launcher(native: &mut VisualTestContext) -> bool {
    draws("TextInput", "Workspace name, link or address", native)
}

fn on_the_page(row: &str, native: &mut VisualTestContext) {
    let at = native.update(|window, cx| middle(&draw(window, cx), row));
    native.simulate_click(at, Modifiers::none());
    after(40, native);
}

#[gpui_kit::test]
fn skip_uncovers_the_launcher_and_the_intro_never_comes_again(cx: &mut TestAppContext) {
    let (_view, mut native) = open(first_install(), cx);
    after(20, &mut native);
    assert!(intro(&mut native), "a first install does not meet it");
    assert!(!launcher(&mut native), "what it covers is drawn");
    assert!(
        Prefs::load().intro_waits,
        "it was passed by being shown once"
    );
    on_the_page("shell:intro-skip", &mut native);
    assert!(launcher(&mut native), "the launcher does not come");
    assert!(!intro(&mut native), "it stays");
    assert!(!Prefs::load().intro_waits, "it comes again");
}

#[gpui_kit::test]
fn the_index_leads_to_every_page_and_its_last_row_starts(cx: &mut TestAppContext) {
    let (_view, mut native) = open(first_install(), cx);
    after(20, &mut native);
    on_the_page("shell:intro-row/2", &mut native);
    let nodes = native.update(draw).to_string();
    assert!(nodes.contains("Every wall between tools"), "{nodes}");
    on_the_page("shell:intro-row/4", &mut native);
    let nodes = native.update(draw).to_string();
    let comes = nodes.contains("Build a workspace nobody could sell you.");
    assert!(comes, "coming to the last page starts already: {nodes}");
    on_the_page("shell:intro-row/4", &mut native);
    assert!(launcher(&mut native) & !intro(&mut native));
    assert!(!Prefs::load().intro_waits);
}

/// Where the words of a page are, over the first row of its index.
fn on_the_words(native: &mut VisualTestContext) -> Point<Pixels> {
    let row = native.update(|window, cx| middle(&draw(window, cx), "shell:intro-row/0"));
    point(row.x, row.y - px(60.))
}

fn pulled(from: Point<Pixels>, far: f32, native: &mut VisualTestContext) {
    let to = |part: f32| point(from.x - px(far * part), from.y);
    native.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
    for part in [0.25, 0.5, 0.75, 1.] {
        native.simulate_mouse_move(to(part), MouseButton::Left, Modifiers::none());
        native.executor().advance_clock(Duration::from_millis(100));
    }
    native.simulate_mouse_up(to(1.), MouseButton::Left, Modifiers::none());
    after(20, native);
}

fn wheeled(position: Point<Pixels>, native: &mut VisualTestContext) {
    native.simulate_event(ScrollEvent {
        position,
        delta: ScrollDelta::Lines(point(0., -1.)),
        ..ScrollEvent::default()
    });
    after(20, native);
}

fn second_page(native: &mut VisualTestContext) -> bool {
    let nodes = native.update(draw).to_string();
    nodes.contains("Agents are direct tenants of your network.")
}

#[gpui_kit::test]
fn a_pull_on_the_words_turns_the_page_and_a_short_one_does_not(cx: &mut TestAppContext) {
    let (_view, mut native) = open(first_install(), cx);
    after(20, &mut native);
    let words = on_the_words(&mut native);
    pulled(words, 24., &mut native);
    assert!(!second_page(&mut native));
    pulled(words, 160., &mut native);
    assert!(second_page(&mut native));
}

#[gpui_kit::test]
fn the_page_under_a_dialog_hears_no_hand(cx: &mut TestAppContext) {
    let (view, mut native) = open(first_install(), cx);
    after(20, &mut native);
    let words = on_the_words(&mut native);
    let show = super::super::layers::tests::show;
    show(&view, Some(Overlay::Spotlight), &mut native);
    after(2, &mut native);
    wheeled(words, &mut native);
    pulled(words, 160., &mut native);
    show(&view, None, &mut native);
    after(20, &mut native);
    assert!(intro(&mut native));
    assert!(!second_page(&mut native), "it turned behind the dialog");
    wheeled(words, &mut native);
    assert!(second_page(&mut native), "a wheel never turns it");
}

#[gpui_kit::test]
fn who_was_on_a_network_already_never_meets_it(cx: &mut TestAppContext) {
    let mut seed = first_install();
    seed.screen = Screen::Unlock { awaiting: false };
    let (_view, mut native) = open(seed, cx);
    after(20, &mut native);
    assert!(!intro(&mut native));
}

#[gpui_kit::test]
fn an_invite_opened_over_it_goes_past_it(cx: &mut TestAppContext) {
    let (view, mut native) = open(first_install(), cx);
    after(5, &mut native);
    assert!(intro(&mut native));
    let windows = entities(&view, &mut native).windows;
    let invite = String::from("duck://#AB");
    native.update(|_, cx| {
        windows.update(cx, |windows, cx| windows.hold_links(vec![invite], cx));
    });
    after(1, &mut native);
    assert!(!intro(&mut native), "it covers what becomes of the invite");
    assert!(!Prefs::load().intro_waits);
}
