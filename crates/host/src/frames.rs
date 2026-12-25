//! Hands a window under test the frames its display would deliver.

use std::time::Duration;

pub fn deliver(native: &mut gpui_kit::VisualTestContext, over: Duration) -> usize {
    let interval = native
        .update(|window, cx| window.refresh_interval(cx))
        .expect("the test display reports its refresh interval");
    let frames = (over.as_nanos() / interval.as_nanos()).max(1);
    (0..frames)
        .map(|_| {
            native.executor().advance_clock(interval);
            let ran = native.update(|window, cx| {
                let ran = window.simulate_next_frame(cx);
                ran + usize::from(window.simulate_motion(cx))
            });
            native.run_until_parked();
            ran
        })
        .sum()
}
