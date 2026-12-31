//! The first opening over the join: a tap past it, the invite that goes past it by itself, and the clock it keeps clear of.
use super::*;
use ducktape_host::contract::SoftKeyboard;
use ducktape_host::contract::testing::{insets_for_test, touch_first_for_test};
use ducktape_host::session::Prefs;
use gpui_kit::{Edges, WindowInsets, size};

fn first_install(cx: &mut TestAppContext) -> (Entity<Root>, &mut VisualTestContext) {
    touch_first_for_test(true);
    cx.executor().allow_parking();
    cx.update(gpui_kit::init);
    let (shared, stack) = cx.update(seated);
    shared.prefs.update(cx, |prefs, cx| {
        prefs.edit(|prefs| prefs.intro_waits = true, cx);
    });
    let (root, cx) = window_of(false, cx, |window, cx| {
        Root::new(shared.clone(), stack.clone(), window, cx)
    });
    cx.on_quit(|| {
        touch_first_for_test(false);
        insets_for_test(WindowInsets::default());
    });
    cx.simulate_resize(size(px(402.), px(874.)));
    cx.update(|window, _| window.activate_window());
    after(20, cx);
    (root, cx)
}

fn after(tenths: u32, cx: &mut VisualTestContext) {
    for _ in 0..tenths {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(100));
        frames(cx);
    }
}

fn keyboard_up() -> bool {
    let asked = ducktape_host::contract::testing::keyboards_asked_for_test();
    (asked.iter()).any(|asked| matches!(asked, SoftKeyboard::Show(_)))
}

#[gpui_kit::test]
fn a_tap_on_skip_uncovers_both_choices_without_a_keyboard(cx: &mut TestAppContext) {
    let (_root, cx) = first_install(cx);
    assert!(cx.debug_bounds("join/node").is_none(), "the join shows");
    assert!(!keyboard_up(), "a keyboard lies over it");
    join::tests::press(cx, "intro-skip");
    after(20, cx);
    assert!(cx.debug_bounds("intro-skip").is_none(), "it stays");
    assert!(cx.debug_bounds("join/node").is_some(), "no join comes");
    assert!(cx.debug_bounds("join/invite").is_some());
    assert!(cx.debug_bounds("join/start").is_some());
    assert!(!keyboard_up(), "the keyboard covers the choices");
    assert!(!Prefs::load().intro_waits, "it comes again");
}

#[gpui_kit::test]
fn an_invite_opened_over_the_computer_instructions_shows_its_refusal(cx: &mut TestAppContext) {
    let (root, cx) = first_install(cx);
    join::tests::press(cx, "intro-skip");
    after(20, cx);
    join::tests::press(cx, "join/start");
    assert!(cx.debug_bounds("start/copy").is_some());
    root.update(cx, |root, cx| root.take_link("duck://#AB".into(), cx));
    after(1, cx);
    assert!(cx.debug_bounds("start/copy").is_none());
    assert!(cx.debug_bounds("join/node/problem").is_some());
}

#[gpui_kit::test]
fn an_invite_opened_over_it_goes_past_it(cx: &mut TestAppContext) {
    let (root, cx) = first_install(cx);
    root.update(cx, |root, cx| root.take_link("duck://#AB".into(), cx));
    after(1, cx);
    assert!(
        cx.debug_bounds("intro-skip").is_none(),
        "it covers the join"
    );
    assert!(cx.debug_bounds("join/node").is_some());
    assert!(!Prefs::load().intro_waits);
}

#[gpui_kit::test]
fn skip_stays_clear_of_a_safe_area_that_comes_late(cx: &mut TestAppContext) {
    let (root, cx) = first_install(cx);
    let top = |cx: &mut VisualTestContext| {
        root.update(cx, |_, cx| cx.notify());
        after(2, cx);
        cx.debug_bounds("intro-skip").unwrap().top()
    };
    let before = top(cx);
    insets_for_test(WindowInsets {
        safe_area: Edges {
            top: px(62.),
            ..Edges::default()
        },
        ..WindowInsets::default()
    });
    let late = top(cx);
    assert!(late > before + px(30.), "{before:?} and then {late:?}");
}
