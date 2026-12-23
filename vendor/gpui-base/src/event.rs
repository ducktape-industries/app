use gpui::{
    App, ClickEvent, InteractiveElement, OngoingScroll, Pixels, Point, Stateful,
    StatefulInteractiveElement, TouchPhase, Window,
};

/// The locks below are no-ops on wasm32. gpui once timed a gesture by
/// `std::time::Instant`, which panics there; its clock is `web_time`'s now, and
/// a scroll area in the browser still takes each wheel event by itself.
pub trait OngoingScrollExt {
    /// Locks a wheel delta to the axis its gesture started on, where the
    /// platform supports it. Kept for the published gpui-component, whose
    /// carousel calls it.
    #[deprecated(note = "times a gesture by the machine's clock; use `lock_axis_in`")]
    fn lock_axis(&mut self, delta: &mut Point<Pixels>, touch_phase: TouchPhase);

    /// As `lock_axis`, with the pause that ends a gesture told by the
    /// executor's clock, which a test moves itself.
    fn lock_axis_in(&mut self, delta: &mut Point<Pixels>, touch_phase: TouchPhase, cx: &App);
}

impl OngoingScrollExt for OngoingScroll {
    fn lock_axis(&mut self, delta: &mut Point<Pixels>, touch_phase: TouchPhase) {
        #[cfg(target_family = "wasm")]
        let _ = (delta, touch_phase);
        #[cfg(not(target_family = "wasm"))]
        self.filter(delta, touch_phase);
    }

    fn lock_axis_in(&mut self, delta: &mut Point<Pixels>, touch_phase: TouchPhase, cx: &App) {
        #[cfg(target_family = "wasm")]
        let _ = (delta, touch_phase, cx);
        #[cfg(not(target_family = "wasm"))]
        self.filter_at(delta, touch_phase, cx.background_executor().now());
    }
}

pub trait InteractiveElementExt: InteractiveElement {
    /// Locks scrolling to the gesture's dominant axis, where the platform
    /// supports it. See [`OngoingScrollExt`] for why this is a no-op on wasm32.
    fn lock_scroll_axis(self) -> Self
    where
        Self: Sized + StatefulInteractiveElement,
    {
        #[cfg(target_family = "wasm")]
        {
            self
        }
        #[cfg(not(target_family = "wasm"))]
        {
            self.restrict_scroll_to_axis()
        }
    }

    /// Set the listener for a double click event.
    fn on_double_click(
        mut self,
        listener: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self
    where
        Self: Sized,
    {
        self.interactivity().on_click(move |event, window, cx| {
            if event.click_count() == 2 {
                listener(event, window, cx);
            }
        });
        self
    }
}

impl<E: InteractiveElement> InteractiveElementExt for Stateful<E> {}
