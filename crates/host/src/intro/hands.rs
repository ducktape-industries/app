//! What a finger or a pointer does on a page. It turns the figure where it takes hold of that, and pages everywhere else.

use gpui_kit::{Pixels, Point, ScrollDelta, ScrollEvent, TouchPhase, px};
use rt::time::Instant;

/// Points until a touch is a drag.
const SLIPS: f32 = 7.;
/// How far a drag goes to turn the page, or how fast in points a second.
const FAR: f32 = 60.;
const FAST: f32 = 350.;
/// What a second of standing still leaves of a hand's speed: hardly anything of it after a tenth.
const STANDING: f32 = 1e-18;
/// How far a wheel or a pan goes to turn one page.
const SCROLLED: f32 = 40.;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Does {
    /// It may be a touch still.
    Rests,
    Plays,
    /// Turns the page, along x or down y.
    Turns {
        along: bool,
    },
}

/// A hand on the page.
#[derive(Clone, Copy, Debug)]
pub struct Drag {
    pub from: Point<Pixels>,
    last: Point<Pixels>,
    when: Instant,
    speed: [f32; 2],
    does: Does,
}

/// What a hand did just now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Did {
    Nothing,
    /// Took hold of the figure and turned it this far.
    Took([f32; 2]),
    Pulled([f32; 2]),
    /// Let the figure go at this speed, in points a second.
    Threw([f32; 2]),
    /// Has the page turned this far, in points, to the next one or back.
    Holds {
        ahead: bool,
        far: f32,
    },
    LetGo {
        ahead: bool,
        goes_on: bool,
    },
    Touched(Point<Pixels>),
}

fn apart(to: Point<Pixels>, from: Point<Pixels>) -> [f32; 2] {
    [to.x - from.x, to.y - from.y].map(f32::from)
}

fn along([x, y]: [f32; 2], along: bool) -> f32 {
    if along { x } else { y }
}

impl Drag {
    pub fn new(at: Point<Pixels>, now: Instant) -> Self {
        Self {
            from: at,
            last: at,
            when: now,
            speed: [0.; 2],
            does: Does::Rests,
        }
    }

    /// Whether it has the figure, for whoever draws its cursor.
    pub fn plays(&self) -> bool {
        self.does == Does::Plays
    }

    /// The hand is at `at` now. `plays` says whether it began on a figure that can be turned.
    pub fn moved(&mut self, at: Point<Pixels>, now: Instant, plays: bool) -> Did {
        let by = apart(at, self.last);
        let far = apart(at, self.from);
        let begins = self.does == Does::Rests;
        if begins {
            if far[0].hypot(far[1]) < SLIPS {
                return Did::Nothing;
            }
            self.does = match plays {
                true => Does::Plays,
                false => Does::Turns {
                    along: far[0].abs() > far[1].abs(),
                },
            };
        }
        let seconds = now.duration_since(self.when).as_secs_f32().max(0.001);
        self.speed = std::array::from_fn(|i| self.speed[i] * 0.6 + by[i] / seconds * 0.4);
        (self.when, self.last) = (now, at);
        match self.does {
            Does::Rests => Did::Nothing,
            Does::Plays if begins => Did::Took(by),
            Does::Plays => Did::Pulled(by),
            Does::Turns { along: way } => {
                let far = along(far, way);
                Did::Holds {
                    ahead: far < 0.,
                    far: (far.abs() - SLIPS).max(0.),
                }
            }
        }
    }

    /// It is gone, or was taken away.
    pub fn left(self, now: Instant, taken: bool) -> Did {
        match self.does {
            Does::Rests if taken => Did::Nothing,
            Does::Rests => Did::Touched(self.from),
            Does::Plays if taken => Did::Threw([0.; 2]),
            Does::Plays => {
                let left = STANDING.powf(now.duration_since(self.when).as_secs_f32());
                Did::Threw(self.speed.map(|speed| speed * left))
            }
            Does::Turns { along: way } => {
                let far = along(apart(self.last, self.from), way);
                let speed = along(self.speed, way);
                let thrown = (speed.abs() > FAST) & (speed * far > 0.);
                Did::LetGo {
                    ahead: far < 0.,
                    goes_on: !taken & (thrown | (far.abs() > FAR)),
                }
            }
        }
    }
}

/// A wheel or a pan, of which each gesture turns one page.
#[derive(Clone, Copy, Debug, Default)]
pub struct Scrolled {
    far: f32,
    spent: bool,
}

impl Scrolled {
    /// Whether it turns a page now, to the next one or back. `rests` says that none is turning. A wheel's notches come with no
    /// beginning, and each may turn a page.
    pub fn moved(&mut self, event: &ScrollEvent, rests: bool) -> Option<bool> {
        let by = event.delta.pixel_delta(px(20.));
        let [x, y] = [by.x, by.y].map(f32::from);
        let notch = matches!(event.delta, ScrollDelta::Lines(_));
        if notch | (event.touch_phase == TouchPhase::Started) {
            *self = Self::default();
        }
        if self.spent | !rests {
            return None;
        }
        self.far += if y.abs() > x.abs() { y } else { x };
        let turns = notch | (self.far.abs() > SCROLLED);
        self.spent = turns;
        turns.then_some(self.far < 0.)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::point;
    use std::time::Duration;

    fn at(x: f32, y: f32) -> Point<Pixels> {
        point(px(x), px(y))
    }

    fn after(now: Instant, millis: u64) -> Instant {
        now + Duration::from_millis(millis)
    }

    #[test]
    fn a_hand_that_barely_moved_touched() {
        let now = Instant::now();
        let mut drag = Drag::new(at(10., 10.), now);
        assert_eq!(drag.moved(at(13., 12.), after(now, 10), true), Did::Nothing);
        let left = drag.left(after(now, 20), false);
        assert_eq!(left, Did::Touched(at(10., 10.)));
        assert_eq!(drag.left(after(now, 20), true), Did::Nothing);
    }

    #[test]
    fn a_drag_on_the_figure_plays_and_one_elsewhere_turns_the_page() {
        let now = Instant::now();
        let mut drag = Drag::new(at(100., 100.), now);
        let took = drag.moved(at(80., 100.), after(now, 10), true);
        assert_eq!(took, Did::Took([-20., 0.]));
        let pulled = drag.moved(at(75., 101.), after(now, 20), false);
        assert_eq!(
            pulled,
            Did::Pulled([-5., 1.]),
            "it has the figure until it lets go"
        );
        let mut drag = Drag::new(at(100., 100.), now);
        let holds = drag.moved(at(80., 104.), after(now, 10), false);
        let ahead = Did::Holds {
            ahead: true,
            far: 13.,
        };
        assert_eq!(holds, ahead);
    }

    #[test]
    fn a_hand_that_stood_before_it_let_go_threw_nothing() {
        let now = Instant::now();
        let mut drag = Drag::new(at(0., 0.), now);
        for nth in 1..=6u8 {
            let millis = 10 * u64::from(nth);
            drag.moved(at(-20. * f32::from(nth), 0.), after(now, millis), true);
        }
        let threw = |millis, taken| match drag.left(after(now, millis), taken) {
            Did::Threw([along, _]) => along,
            did => panic!("{did:?}"),
        };
        assert!(threw(64, false) < -1400., "{}", threw(64, false));
        assert!(threw(260, false).abs() < 3., "{}", threw(260, false));
        assert_eq!(threw(64, true), 0.);
    }

    #[test]
    fn a_page_goes_on_after_a_long_drag_or_a_quick_one_and_back_after_neither() {
        let now = Instant::now();
        let let_go = |to: f32, millis: u64, taken: bool| {
            let mut drag = Drag::new(at(0., 0.), now);
            drag.moved(at(to, 0.), after(now, millis), false);
            drag.left(after(now, millis), taken)
        };
        let gone = |ahead, goes_on| Did::LetGo { ahead, goes_on };
        assert_eq!(let_go(-90., 900, false), gone(true, true));
        assert_eq!(let_go(-30., 20, false), gone(true, true));
        assert_eq!(let_go(-30., 900, false), gone(true, false));
        assert_eq!(let_go(90., 900, false), gone(false, true));
        assert_eq!(let_go(-90., 900, true), gone(true, false));
    }

    fn pans(phase: TouchPhase, y: f32) -> ScrollEvent {
        ScrollEvent {
            delta: ScrollDelta::Pixels(at(0., y)),
            touch_phase: phase,
            ..ScrollEvent::default()
        }
    }

    #[test]
    fn a_pan_turns_one_page_however_far_it_goes() {
        let mut scrolled = Scrolled::default();
        assert_eq!(scrolled.moved(&pans(TouchPhase::Started, -20.), true), None);
        let turns = scrolled.moved(&pans(TouchPhase::Moved, -30.), true);
        assert_eq!(turns, Some(true));
        assert_eq!(scrolled.moved(&pans(TouchPhase::Moved, -300.), true), None);
        let again = scrolled.moved(&pans(TouchPhase::Started, 60.), true);
        assert_eq!(again, Some(false));
    }

    #[test]
    fn each_notch_of_a_wheel_turns_a_page_unless_one_turns() {
        let mut scrolled = Scrolled::default();
        let notch = ScrollEvent {
            delta: ScrollDelta::Lines(point(0., -1.)),
            ..ScrollEvent::default()
        };
        assert_eq!(scrolled.moved(&notch, true), Some(true));
        assert_eq!(scrolled.moved(&notch, false), None);
        assert_eq!(scrolled.moved(&notch, true), Some(true));
    }
}
