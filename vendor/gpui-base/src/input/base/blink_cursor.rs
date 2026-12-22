use gpui::{Bounds, Context, PaintMotion, PaintPose, Pixels, Point, ScaledPixels, px};
use instant::Duration;
use std::{num::NonZeroU32, rc::Rc};

const INTERVAL: Duration = Duration::from_millis(500);
const PAUSE_DELAY: Duration = Duration::from_millis(300);
const ROUND: Duration = Duration::from_millis(1000);
const PHASES: Option<NonZeroU32> = NonZeroU32::new(2);

pub(super) const CURSOR_WIDTH: Pixels = px(1.);

/// When the Input's carets last came to rest, from which they blink.
///
/// They show for 500ms and hide for 500ms. The window's scene plays that
/// ([`Self::motion`]), so nothing is told and nothing renders as they blink:
/// this notifies only when the carets come, go, or start over.
pub(crate) struct BlinkCursor {
    since: Option<Duration>,
}

impl BlinkCursor {
    pub(crate) fn new() -> Self {
        Self { since: None }
    }

    /// Start the blinking from a visible cursor.
    ///
    /// A single focus can start the cursor more than once: `InputState::focus`
    /// starts it and then the focus observer starts it again, and window
    /// activation starts it too. Every start restarts the round.
    pub(crate) fn start(&mut self, cx: &mut Context<Self>) {
        self.since = Some(cx.motion_clock());
        cx.notify();
    }

    /// Stop the blinking, so the next [`Self::start`] begins from a visible cursor.
    pub(crate) fn stop(&mut self, cx: &mut Context<Self>) {
        self.since = None;
        cx.notify();
    }

    /// Show the cursor immediately and hold it for the idle delay before it hides again.
    ///
    /// This is a no-op on a cursor that is not blinking: an input that is not
    /// focused has no cursor on screen to keep visible.
    pub(crate) fn pause(&mut self, cx: &mut Context<Self>) {
        if self.since.is_none() {
            return;
        }
        self.since = Some(cx.motion_clock() + ROUND - (INTERVAL - PAUSE_DELAY));
        cx.notify();
    }

    pub(crate) fn blinks(&self) -> bool {
        self.since.is_some()
    }

    /// The motion a caret drawn `within` blinks by.
    pub(crate) fn motion(&self, within: Bounds<ScaledPixels>) -> Option<PaintMotion> {
        self.since.map(|since| PaintMotion {
            period: ROUND,
            delay: since,
            steps: PHASES,
            essential: true,
            within,
            pose: Rc::new(|round| PaintPose {
                opacity: if round < 0.5 { 1. } else { 0. },
                ..PaintPose::about(Point::default(), [0.; 2], 1., 0.)
            }),
        })
    }

    #[cfg(test)]
    pub(crate) fn visible(&self, cx: &gpui::App) -> bool {
        let motion = self.motion(Bounds::default());
        motion.is_some_and(|motion| {
            let round = motion.period.as_nanos();
            let into =
                (cx.motion_clock().as_nanos() + round - motion.delay.as_nanos() % round) % round;
            let step = into * 2 / round;
            (motion.pose)(step as f32 / 2.).opacity > 0.
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{AppContext as _, TestAppContext};
    use std::cell::Cell;

    #[gpui::test]
    fn repeated_pauses_keep_cursor_visible_until_idle(cx: &mut TestAppContext) {
        let cursor = cx.new(|_| BlinkCursor::new());
        assert!(!cursor.read_with(cx, |cursor, cx| cursor.visible(cx)));
        // Only a focused input blinks, and only a blinking cursor pauses.
        cursor.update(cx, |cursor, cx| cursor.start(cx));
        for _ in 0..5 {
            cursor.update(cx, |cursor, cx| cursor.pause(cx));
            cx.executor().advance_clock(Duration::from_millis(200));
            assert!(cursor.read_with(cx, |cursor, cx| cursor.visible(cx)));
        }
        cx.executor().advance_clock(Duration::from_millis(100));
        assert!(!cursor.read_with(cx, |cursor, cx| cursor.visible(cx)));
        cx.executor().advance_clock(INTERVAL);
        assert!(cursor.read_with(cx, |cursor, cx| cursor.visible(cx)));
    }

    #[gpui::test]
    fn starting_a_blinking_cursor_keeps_it_visible(cx: &mut TestAppContext) {
        let cursor = cx.new(|_| BlinkCursor::new());

        // Clicking into an input starts the cursor from `focus` and again from
        // the focus observer; the second start must not hide the new cursor.
        cursor.update(cx, |cursor, cx| cursor.start(cx));
        cursor.update(cx, |cursor, cx| cursor.start(cx));
        assert!(cursor.read_with(cx, |cursor, cx| cursor.visible(cx)));

        cx.executor()
            .advance_clock(INTERVAL - Duration::from_millis(1));
        assert!(cursor.read_with(cx, |cursor, cx| cursor.visible(cx)));
        cx.executor().advance_clock(Duration::from_millis(1));
        assert!(!cursor.read_with(cx, |cursor, cx| cursor.visible(cx)));
    }

    #[gpui::test]
    fn pausing_a_cursor_that_is_not_blinking_does_not_start_it(cx: &mut TestAppContext) {
        // What a programmatic `set_value` on an unfocused input does.
        let cursor = cx.new(|_| BlinkCursor::new());
        cursor.update(cx, |cursor, cx| cursor.pause(cx));
        assert!(!cursor.read_with(cx, |cursor, _| cursor.blinks()));
    }

    #[gpui::test]
    fn blurring_a_paused_cursor_leaves_the_next_focus_blinking(cx: &mut TestAppContext) {
        let cursor = cx.new(|_| BlinkCursor::new());
        cursor.update(cx, |cursor, cx| cursor.start(cx));
        // Tabbing away right after a keystroke.
        cursor.update(cx, |cursor, cx| cursor.pause(cx));
        cursor.update(cx, |cursor, cx| cursor.stop(cx));
        assert!(!cursor.read_with(cx, |cursor, cx| cursor.visible(cx)));

        cursor.update(cx, |cursor, cx| cursor.start(cx));
        assert!(cursor.read_with(cx, |cursor, cx| cursor.visible(cx)));
        cx.executor().advance_clock(INTERVAL);
        assert!(!cursor.read_with(cx, |cursor, cx| cursor.visible(cx)));
    }

    #[gpui::test]
    fn a_blinking_cursor_tells_nobody(cx: &mut TestAppContext) {
        let cursor = cx.new(|_| BlinkCursor::new());
        cursor.update(cx, |cursor, cx| cursor.start(cx));
        cursor.update(cx, |cursor, cx| cursor.pause(cx));
        cx.run_until_parked();

        let notifications = Rc::new(Cell::new(0usize));
        let count = notifications.clone();
        let _observer = cx.update(|cx| cx.observe(&cursor, move |_, _| count.set(count.get() + 1)));
        cx.executor().advance_clock(Duration::from_secs(3));
        cx.run_until_parked();
        assert_eq!(
            notifications.get(),
            0,
            "a blink repaints the view the input is in"
        );
    }
}
