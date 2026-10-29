//! When the frame a view asked for (`Frame::animation_frame`) is counted from, so the
//! times its `Event::AnimationFrame`s carry add up to the time that passed.
use rt::time::Instant;

#[derive(Default)]
pub(super) struct AnimationFrameClock {
    generation: Option<u64>,
    asked_from: Option<Instant>,
    requests_through: Option<u64>,
    drawn_at: Option<Instant>,
    scheduled: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Drawn {
    pub(super) generation: u64,
    pub(super) elapsed_micros: u64,
    pub(super) requests_through: u64,
}

impl AnimationFrameClock {
    pub(super) fn landed(
        &mut self,
        generation: u64,
        asked_through: Option<u64>,
        tick_began: Instant,
    ) -> bool {
        let another_view = self
            .generation
            .replace(generation)
            .is_some_and(|before| before != generation);
        if another_view {
            self.forget_the_wait();
        }
        let Some(asked_through) = asked_through else {
            self.forget_the_wait();
            return false;
        };
        if self.asked_from.is_none() {
            self.asked_from = Some(self.drawn_at.take().unwrap_or(tick_began));
        }
        self.requests_through = Some(asked_through);
        !std::mem::replace(&mut self.scheduled, true)
    }

    pub(super) fn forget_the_wait(&mut self) {
        self.asked_from = None;
        self.requests_through = None;
        self.drawn_at = None;
    }

    pub(super) fn not_scheduled(&mut self) {
        self.scheduled = false;
    }

    pub(super) fn drawn(&mut self, drawn_at: Instant) -> Option<Drawn> {
        self.scheduled = false;
        let generation = self.generation?;
        let asked_from = self.asked_from.take()?;
        let requests_through = self.requests_through.take()?;
        self.drawn_at = Some(drawn_at);
        let elapsed = drawn_at.saturating_duration_since(asked_from);
        Some(Drawn {
            generation,
            elapsed_micros: u64::try_from(elapsed.as_micros()).unwrap_or(u64::MAX),
            requests_through,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{AnimationFrameClock, Drawn};
    use rt::time::Instant;
    use std::time::Duration;

    fn ms(at: Instant, millis: u64) -> Instant {
        at + Duration::from_millis(millis)
    }

    fn drawn(elapsed_micros: u64, requests_through: u64) -> Option<Drawn> {
        Some(Drawn {
            generation: 1,
            elapsed_micros,
            requests_through,
        })
    }

    #[test]
    fn a_first_request_counts_from_the_tick_that_asked() {
        let (mut clock, began) = (AnimationFrameClock::default(), Instant::now());
        assert!(clock.landed(1, Some(0), began));
        assert_eq!(clock.drawn(ms(began, 10)), drawn(10_000, 0));
    }

    #[test]
    fn a_request_from_the_tick_a_frame_answered_counts_from_that_draw() {
        let (mut clock, began) = (AnimationFrameClock::default(), Instant::now());
        clock.landed(1, Some(0), began);
        clock.drawn(ms(began, 16));
        assert!(clock.landed(1, Some(1), ms(began, 19)));
        assert_eq!(clock.drawn(ms(began, 33)), drawn(17_000, 1));
        assert!(clock.landed(1, Some(2), ms(began, 35)));
        assert_eq!(clock.drawn(ms(began, 50)), drawn(17_000, 2));
    }

    #[test]
    fn one_draw_is_scheduled_however_many_frames_ask_and_it_answers_the_last() {
        let (mut clock, began) = (AnimationFrameClock::default(), Instant::now());
        assert!(clock.landed(1, Some(0), began));
        assert!(!clock.landed(1, Some(1), ms(began, 2)));
        assert_eq!(clock.drawn(ms(began, 16)), drawn(16_000, 1));
    }

    #[test]
    fn a_draw_no_standing_request_asked_for_tells_nothing() {
        let (mut clock, began) = (AnimationFrameClock::default(), Instant::now());
        clock.landed(1, Some(0), began);
        assert!(!clock.landed(1, None, ms(began, 5)));
        assert_eq!(clock.drawn(ms(began, 16)), None);
        assert!(clock.landed(1, Some(1), ms(began, 40)));
        assert_eq!(clock.drawn(ms(began, 50)), drawn(10_000, 1));
    }

    #[test]
    fn a_request_after_a_cancel_counts_none_of_the_old_wait() {
        let (mut clock, began) = (AnimationFrameClock::default(), Instant::now());
        clock.landed(1, Some(0), began);
        clock.landed(1, None, ms(began, 5));
        assert!(
            !clock.landed(1, Some(1), ms(began, 10)),
            "the draw already asked for serves it"
        );
        assert_eq!(clock.drawn(ms(began, 16)), drawn(6_000, 1));
    }

    #[test]
    fn a_forgotten_wait_tells_nothing_and_the_next_request_counts_from_its_own_tick() {
        let (mut clock, began) = (AnimationFrameClock::default(), Instant::now());
        clock.landed(1, Some(0), began);
        clock.drawn(ms(began, 16));
        clock.landed(1, Some(1), ms(began, 18));
        clock.forget_the_wait();
        assert_eq!(clock.drawn(ms(began, 33)), None);
        assert!(clock.landed(1, Some(1), ms(began, 900)));
        assert_eq!(clock.drawn(ms(began, 916)), drawn(16_000, 1));
    }

    #[test]
    fn a_view_seated_in_place_of_another_counts_none_of_its_draws() {
        let (mut clock, began) = (AnimationFrameClock::default(), Instant::now());
        clock.landed(1, Some(0), began);
        clock.drawn(ms(began, 16));
        assert!(clock.landed(2, Some(0), ms(began, 500)));
        assert_eq!(
            clock.drawn(ms(began, 516)),
            Some(Drawn {
                generation: 2,
                elapsed_micros: 16_000,
                requests_through: 0,
            })
        );
    }

    #[test]
    fn a_window_that_took_no_callback_leaves_the_next_landing_to_ask() {
        let (mut clock, began) = (AnimationFrameClock::default(), Instant::now());
        assert!(clock.landed(1, Some(0), began));
        clock.not_scheduled();
        assert!(clock.landed(1, Some(0), ms(began, 4)));
        assert_eq!(clock.drawn(ms(began, 16)), drawn(16_000, 0));
    }
}
