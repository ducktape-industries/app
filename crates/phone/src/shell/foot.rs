//! Where the screen ends for what is drawn on it: over the home bar, and over the keyboard while that is up. A system
//! that says ahead where its keyboard will stand (`OsFacts::tells_the_keyboard_ahead`) brings it there over half a
//! second, and what stands on it goes up and down with it.

use ducktape_host::contract::os;
use ducktape_host::motion::{self, Tween};
use gpui_kit::{App, Pixels, Size, Window, px};

#[derive(Default)]
pub(super) struct Foot {
    screen: Size<Pixels>,
    settled: Pixels,
    goes: Option<Tween>,
}

impl Foot {
    /// How far over the screen's bottom edge this frame ends, on its way to `settled`. It is there at once where the
    /// system said only what is so by now, and on a screen that was turned or is drawn for the first time.
    pub(super) fn at(&mut self, settled: Pixels, window: &Window, cx: &App) -> Pixels {
        let screen = window.viewport_size();
        if (self.screen, self.settled) != (screen, settled) {
            let told_ahead = os().facts().tells_the_keyboard_ahead;
            let stands = !told_ahead || self.screen != screen || motion::reduced(cx);
            let asked = window.asked_at(cx);
            let from = (self.goes).map_or(f32::from(self.settled), |goes| goes.at(asked));
            let goes = Tween::between(from, settled.into(), motion::idiom().sheet, cx);
            self.goes = (!stands).then(|| goes.as_asked(window, cx));
            (self.screen, self.settled) = (screen, settled);
        }
        (self.goes).map_or(settled, |goes| px(goes.frame(window, cx)))
    }
}
