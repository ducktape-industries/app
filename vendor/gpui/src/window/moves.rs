//! What looks different as time passes. An element says so where it paints, and the view it is in is
//! drawn again at that moment, with nothing around it: a mark that turns costs its own place.

use super::{Window, asking};
use crate::{App, Bounds, EntityId, Pixels};
use gpui_util::collections::FxHashMap;
use std::{num::NonZeroU32, time::Duration};

/// How often what moves smoothly is shown, however fast the display. A mark that turns stands for as
/// long as what it tells of, so what one frame of it costs is spent for that long.
const SHOWN_A_SECOND: u128 = 30;

/// When what an element paints next looks different.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Moves {
    /// All the time. It is shown at moments that everything moving smoothly shares.
    Smoothly,
    /// Once it has stood for this long.
    After(Duration),
}

impl Moves {
    fn next(self, clock: Duration) -> Duration {
        match self {
            Self::After(rests) => clock + rests,
            Self::Smoothly => {
                let second = Duration::from_secs(1).as_nanos();
                let shown = clock.as_nanos() * SHOWN_A_SECOND / second + 1;
                Duration::from_nanos((second * shown).div_ceil(SHOWN_A_SECOND) as u64)
            }
        }
    }
}

/// When each view of a frame next looks different, on [`App::motion_clock`].
pub(super) type NextMoves = FxHashMap<EntityId, Duration>;

impl Window {
    /// The one time on [`App::motion_clock`] that this draw poses what moves at.
    pub fn draw_clock(&self) -> Duration {
        self.draw_clock
    }

    /// How far, from 0 to 1, this draw is into a round that starts anew every `lasts`, held back by
    /// `delay` from the start of [`App::motion_clock`], and how long that looks as it does now. One in
    /// `steps` goes from one to the next and stands between them.
    pub fn round(
        &self,
        lasts: Duration,
        delay: Duration,
        steps: Option<NonZeroU32>,
    ) -> (f32, Moves) {
        let lasts = lasts.as_nanos().max(1);
        let into = (self.draw_clock.as_nanos() + lasts - delay.as_nanos() % lasts) % lasts;
        let Some(steps) = steps.map(|steps| u128::from(steps.get())) else {
            return ((into as f64 / lasts as f64) as f32, Moves::Smoothly);
        };
        let step = into * steps / lasts;
        let until = (lasts * (step + 1)).div_ceil(steps);
        let rests = Duration::from_nanos((until - into) as u64);
        ((step as f64 / steps as f64) as f32, Moves::After(rests))
    }

    /// What is painted at `bounds` moves, and looks as it does now for as long as `moves` says: the
    /// view it is in is then drawn again. Out of sight it moves nothing. Whether it moves under
    /// Reduce Motion is for the element to say. This method should only be called during the prepaint
    /// and paint phases of element drawing.
    pub fn moves(&mut self, bounds: Bounds<Pixels>, moves: Moves) {
        self.invalidator.debug_assert_paint_or_prepaint();
        if bounds.intersect(&self.content_mask().bounds).is_empty() {
            return;
        }
        let at = moves.next(self.draw_clock);
        let view = self.current_view();
        let next = self.next_frame.moves.entry(view).or_insert(at);
        *next = at.min(*next);
    }

    /// Has `view`, which waits for something else than time to look different, drawn again.
    pub(crate) fn moved(&mut self, view: EntityId) {
        self.rendered_frame.moves.insert(view, Duration::ZERO);
        self.show_moved();
    }

    /// Waits for the moment the next view of the last frame looks different.
    pub(super) fn await_move(&mut self, cx: &App) {
        let next = self.rendered_frame.moves.values().min().copied();
        if self.next_move.as_ref().map(|(at, _)| *at) == next {
            return;
        }
        self.next_move = next.map(|at| {
            let rests = at.saturating_sub(cx.motion_clock());
            let waits = self.spawn(cx, async move |cx| {
                cx.background_executor().timer(rests).await;
                cx.update(|window, _| window.show_moved()).ok();
            });
            (at, waits)
        });
    }

    fn show_moved(&mut self) {
        self.move_is_due.set(true);
        self.platform_window.schedule_frame();
        self.invalidator.wake_platform();
    }

    /// Marks the views that look different by now for the draw of this frame.
    pub(super) fn mark_moved(&mut self, cx: &App) {
        let clock = cx.motion_clock();
        let _asking = asking("motion");
        let invalidator = &self.invalidator;
        self.rendered_frame.moves.retain(|view, at| {
            let stands = *at > clock;
            if !stands {
                invalidator.mark_view(*view);
            }
            stands
        });
        self.next_move = None;
        self.await_move(cx);
    }

    /// Draws what looks different by now, as the next frame of the display would, and answers
    /// whether anything does.
    #[cfg(any(test, feature = "test-support"))]
    pub fn simulate_motion(&mut self, cx: &mut App) -> bool {
        let marks = self.invalidator.update_count();
        self.mark_moved(cx);
        let moved = self.invalidator.update_count() != marks;
        if moved {
            self.draw(cx).clear(cx);
        }
        moved
    }
}
