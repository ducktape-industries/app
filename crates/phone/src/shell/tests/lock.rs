//! The lock's row in Settings: none where the phone has no lock, a press asks the launcher, whose word alone moves the
//! switch, and a phone with no passcode is told that nothing is locked.
use super::*;
use crate::os::{LOCK_KEPT, Lock, LockAsksFor, LockStands, lock_stands};

const ROW: &str = "account/lock";

fn said(cx: &mut VisualTestContext) -> String {
    run_out(cx);
    cx.update(ducktape_host::render::draw_frame);
    cx.update(|_, cx| {
        let drawn = ducktape_host::ax::natives::drawn(cx);
        let labels = drawn
            .iter()
            .filter_map(|drawn| drawn.borrow().native.label.clone());
        let mut rows = labels.filter(|label| label.contains("Unlock with"));
        rows.next().expect("the row stands").to_string()
    })
}

#[gpui_kit::test]
fn a_press_asks_the_launcher_whose_word_moves_the_switch(cx: &mut TestAppContext) {
    cx.update(ducktape_host::ax::natives::serve);
    let (_, _, cx) = phone(cx);
    cx.simulate_resize(gpui_kit::size(px(390.), px(3000.)));
    click("tab/account", cx);
    assert!(
        cx.debug_bounds(ROW).is_none(),
        "this phone has no lock of ours"
    );

    let asks = |asks_for, stands, cx: &mut VisualTestContext| {
        lock_stands(Lock {
            stands,
            asks_for,
            is_closed: false,
        });
        run_out(cx);
    };
    let by_what = [
        (LockAsksFor::Passcode, "Unlock with the passcode"),
        (LockAsksFor::Finger, "Unlock with Touch ID"),
        (LockAsksFor::Face, "Unlock with Face ID"),
    ];
    for (asks_for, words) in by_what {
        asks(asks_for, LockStands::On, cx);
        assert_eq!(said(cx), words);
    }

    let kept = || LOCK_KEPT.with(|kept| kept.borrow().clone());
    click(ROW, cx);
    click(ROW, cx);
    assert_eq!(
        kept(),
        [false, false],
        "it stands on, and is asked off again, until its owner said so"
    );

    asks(LockAsksFor::Face, LockStands::Off, cx);
    click(ROW, cx);
    assert_eq!(kept(), [false, false, true]);

    asks(LockAsksFor::Face, LockStands::NoPasscode, cx);
    let said = said(cx);
    assert!(said.contains("This phone has no passcode"), "{said}");
    click(ROW, cx);
    assert_eq!(kept().len(), 3, "nothing to press");
}
