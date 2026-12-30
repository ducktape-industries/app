//! What a window shows, kept while something that has to change with it is on its way, such as the
//! window's own size or another window. What changed meanwhile is then drawn as one frame.

use super::{Window, WindowInvalidator};
use std::rc::Rc;

/// Keeps a window from being drawn anew until it, and every clone of it, is dropped.
#[derive(Clone)]
#[must_use]
pub struct PictureHold {
    _ends: Rc<Held>,
}

struct Held(WindowInvalidator);

impl Drop for Held {
    fn drop(&mut self) {
        self.0.ends_a_hold();
    }
}

impl Window {
    /// Keeps the window showing what it shows until the hold, and every clone of it, is dropped.
    pub fn hold_picture(&self) -> PictureHold {
        self.invalidator.holds();
        PictureHold {
            _ends: Rc::new(Held(self.invalidator.clone())),
        }
    }

    /// Whether a [`PictureHold`] keeps the window as it is.
    pub fn holds_its_picture(&self) -> bool {
        self.invalidator.is_held()
    }
}

#[cfg(test)]
mod tests {
    use crate::{Context, IntoElement, Render, TestAppContext, Window, div};

    struct CountsItsFrames(usize);

    impl Render for CountsItsFrames {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            self.0 += 1;
            div()
        }
    }

    #[gpui::test]
    fn what_changes_while_the_picture_is_held_is_drawn_as_one_frame(cx: &mut TestAppContext) {
        let window = cx.add_window(|_, _| CountsItsFrames(0));
        cx.run_until_parked();
        let frames = |cx: &mut TestAppContext| {
            cx.run_until_parked();
            cx.update(|cx| window.read_with(cx, |view, _| view.0))
                .expect("the window is open")
        };
        let changes = |cx: &mut TestAppContext| {
            window
                .update(cx, |_, _, cx| cx.notify())
                .expect("the window is open")
        };
        let before = frames(cx);
        let hold = window
            .update(cx, |_, window, _| window.hold_picture())
            .expect("the window is open");
        let of_another = hold.clone();
        changes(cx);
        changes(cx);
        assert_eq!(frames(cx), before, "it was drawn under a hold");
        drop(hold);
        assert_eq!(frames(cx), before, "it was drawn under the clone");
        let platform_window = cx.test_window(window.into());
        let wakes = platform_window.frame_wake_count();
        drop(of_another);
        assert!(
            platform_window.frame_wake_count() > wakes,
            "no frame is asked for"
        );
        cx.update(|_| ());
        assert_eq!(frames(cx), before + 1);
    }
}
