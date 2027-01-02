//! A screen that stopped: its buttons are in reach however low the pane and long the error, and what became of its
//! report is said in the same place.
use super::*;
use crate::crash::tests::{Address, a_refusal};
use crate::crash::{Answer, Road};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Bounds, Pixels, ScrollDelta, ScrollEvent, Size, point};

const BUTTONS: [&str; 3] = ["view-retry", "view-report-send", "view-report-copy"];

fn stops(seat: &Entity<Seat>, why: &str, native: &mut VisualTestContext) {
    let stopped = Stopped {
        reason: noded_client::words::own(why),
        vm_dump: String::new(),
        stop: ScreenStop::Trace(None),
        code: None,
    };
    let why = Standin::from(&Failure::Trapped(Box::new(stopped)));
    seat.update(native, |seat, cx| {
        seat.show_standin(Standin::from(&Slot::Loading), cx);
        seat.show_standin(why, cx);
        let sendings = cx.global::<Road>().sendings.clone();
        let asking = seat.asking().cloned().expect("it stopped");
        asking.update(cx, |asking, cx| asking.may_send(a_refusal(), sendings, cx));
    });
    native.run_until_parked();
}

fn stands(part: &'static str, native: &mut VisualTestContext) -> Bounds<Pixels> {
    native.update(|window, cx| {
        crate::render::refresh_and_draw(window, cx);
        window.find(part).bounds()
    })
}

fn is_seen_whole(part: &'static str, pane: Size<Pixels>, native: &mut VisualTestContext) -> bool {
    let part = stands(part, native);
    let pane = Bounds::new(point(px(0.), px(0.)), pane);
    pane.contains(&part.origin) & pane.contains(&part.bottom_right())
}

/// Turns the wheel over the pane's edge until `part` is in its middle, or as near as it goes.
fn scrolls_to(part: &'static str, pane: Size<Pixels>, native: &mut VisualTestContext) {
    let middle = pane.height / 2.;
    let by = middle - stands(part, native).center().y;
    native.simulate_event(ScrollEvent {
        position: point(px(4.), middle),
        delta: ScrollDelta::Pixels(point(px(0.), by)),
        ..Default::default()
    });
}

fn said(part: &'static str, native: &mut VisualTestContext) -> Option<String> {
    native.update(|window, cx| {
        crate::render::refresh_and_draw(window, cx);
        window.try_find(part)?.label().map(str::to_owned)
    })
}

#[gpui_kit::test]
fn every_button_is_in_reach_however_low_the_pane_and_long_the_error(cx: &mut TestAppContext) {
    const PROGRAM: &str = "stops-in-a-low-pane";
    let network = crate::runtime::Network::new();
    crate::runtime::seat_for_test(&network, PROGRAM, 200);
    let address = Address::stands(cx);
    let (seat, _, mut native) = open(&network, cx, PROGRAM, false);
    let long = "Container `accounts` at [1, 1, 0, 9, 0]: duplicate typed element identity. ";
    stops(&seat, &long.repeat(40), &mut native);

    let large = size(px(900.), px(700.));
    native.simulate_resize(large);
    for button in BUTTONS {
        assert!(is_seen_whole(button, large, &mut native), "{button}");
    }
    for low in [size(px(400.), px(220.)), size(px(260.), px(120.))] {
        native.simulate_resize(low);
        for button in BUTTONS {
            scrolls_to(button, low, &mut native);
            let seen = is_seen_whole(button, low, &mut native);
            assert!(seen, "{button} at {low:?}");
        }
    }
    scrolls_to("view-report-send", size(px(260.), px(120.)), &mut native);
    native.update(|window, cx| window.click("view-report-send", cx));
    assert_eq!(address.sent(), [a_refusal()]);
}

#[gpui_kit::test]
fn a_report_that_went_moves_nothing_over_it_and_is_asked_for_no_more(cx: &mut TestAppContext) {
    const PROGRAM: &str = "stops-and-is-sent";
    let network = crate::runtime::Network::new();
    crate::runtime::seat_for_test(&network, PROGRAM, 200);
    let address = Address::stands(cx);
    let (seat, _, mut native) = open(&network, cx, PROGRAM, false);
    // Lower than the report, as the Mac's smallest window is: what is over the button
    // must not move as the report under it goes.
    native.simulate_resize(size(px(488.), px(300.)));
    stops(&seat, "duplicate typed element identity", &mut native);

    let retry = stands("view-retry", &mut native);
    native.update(|window, cx| window.click("view-report-send", cx));
    address.answers(Answer::Taken, &native);
    let sent = said("view-report-sent", &mut native);
    assert_eq!(sent.as_deref(), Some("Report sent. Thank you."));
    assert_eq!(said("view-report-send", &mut native), None);
    assert_eq!(stands("view-retry", &mut native), retry);

    stops(&seat, "duplicate typed element identity", &mut native);
    let sent = said("view-report-sent", &mut native);
    assert_eq!(sent.as_deref(), Some("You already sent this report."));
    assert_eq!(said("view-report-send", &mut native), None);
}
