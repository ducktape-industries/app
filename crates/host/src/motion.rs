//! How a screen moves: each transition's duration and curve, named for what
//! moves, as the Expo build's libraries move it on a phone (mobile rev
//! 266633c), and as Material 3 moves a pointer window's stacked levels.
//!
//! What differs by OS is an [`Idiom`], the shell's to name
//! (`OsFacts::motion`): [`IOS`] or the desktop's [`POINTER`].
//!
//! - A screen pushed or popped ([`Idiom::push`], the geometry in
//!   [`stack`]): expo-router's `Stack` is react-native-screens' native
//!   stack, UIKit's own push on iOS, which is not in any source; matched to
//!   react-native-screens' own copy of it, `simple_push`
//!   (`ios/RNSScreenStackAnimator.mm`: 0.5 s on UIKit's default spring, the
//!   screen under moving 30 % left under a black layer at 0.1).
//! - A sheet ([`Idiom::sheet`]): `@gorhom/bottom-sheet` 5.2.14's
//!   `ANIMATION_CONFIGS` (`src/constants.ts`) on iOS, the spring mass 3,
//!   stiffness 1000, damping 500 (UIKit's default spring again, damping
//!   ratio 4.56); its backdrop's opacity follows the panel's position, so
//!   the scrim fades at the panel's own progress.
//! - An alert ([`ALERT_IN`], [`ALERT_OUT`]) fades over 200 ms: gpui scales
//!   no element, so iOS's alert grows into place by its fade alone.
//! - A notice that passes ([`TOAST_IN`], [`TOAST_OUT`]) fades over 500 ms.
//!   One that stands moves the page under it, so it slides as a sheet does.
//!
//! Reduce Motion ([`reduced`], the OS's setting as gpui holds it,
//! `App::reduce_motion`) does what iOS does: nothing slides; a slide is the
//! short cross-fade [`FADE`] instead ([`Motion::under`]), and a fade stays.
//!
//! A [`Tween`] is one motion under way. It reads the executor's clock (a
//! test moves it with `advance_clock`) and asks for the next frame from the
//! render that draws it while it moves, never after its end
//! ([`Tween::frame`]): a still window draws nothing (docs/perf/shell.md).
//! [`follow`] runs what comes and goes over the screen (a sheet, an alert,
//! a toast) from the state that says whether it is up.

#[cfg(feature = "ui")]
use gpui_kit::{
    Animation, AnimationClock, AnimationExt as _, AnyElement, App, Bounds, Div, Hsla,
    InteractiveElement as _, IntoElement, LOADING_DELAY, PaintPose, ParentElement as _, Pixels,
    PosedExt as _, Styled as _, Window, bounce, div, ease_in_out, part, svg,
};
use rt::time::Instant;
use std::time::Duration;

/// How a motion's time maps to its progress: 0 at its start, exactly 1 at
/// its end.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Curve {
    /// UIKit's default spring (mass 3, stiffness 1000, damping 500), as
    /// Reanimated runs it for a damping ratio of 1 or more: critically
    /// damped at ω₀ = √(1000 / 3) ≈ 18.3 s⁻¹, `1 − e^(−ω₀t)(1 + ω₀t)`, at
    /// rest to within 0.11 % after 0.5 s, so a motion on it ends there.
    /// Started moving (a finger let go of what it dragged, [`Curve::thrown`]),
    /// the same spring with that speed at its start: `1 − e^(−ω₀t)(1 + (ω₀ − v)t)`.
    Spring,
    /// Quadratic ease-out: `1 − (1 − t)²`.
    Decelerate,
    /// Quadratic ease-in: `t²`.
    Accelerate,
    /// Quadratic ease-in-out: the cross-fade Reduce Motion puts in place of
    /// a slide.
    EaseInOut,
    /// CSS's `cubic-bezier`, by its two handles.
    Bezier([f32; 4]),
}

const SPRING_OMEGA: f32 = 18.257_418;

impl Curve {
    /// The progress `time` (a fraction of the motion, 0 to 1) into a motion
    /// of `duration` on this curve.
    pub fn at(self, time: f32, duration: Duration) -> f32 {
        self.thrown(time, duration, 0.)
    }

    /// [`Curve::at`] for a motion that starts moving at `speed` (its whole
    /// way per second, toward its end when positive): the spring keeps that
    /// speed at its start, as UIKit's interactive pop carries the finger's
    /// into the rest of its move, and stops at its end rather than pass it.
    /// The other curves start as they always do.
    pub fn thrown(self, time: f32, duration: Duration, speed: f32) -> f32 {
        let t = time.clamp(0., 1.);
        if t >= 1. {
            return 1.;
        }
        match self {
            Curve::Spring => {
                let settle = |seconds: f32| {
                    let x = SPRING_OMEGA * seconds;
                    1. - (-x).exp() * (1. + (SPRING_OMEGA - speed) * seconds)
                };
                let seconds = duration.as_secs_f32();
                (settle(t * seconds) / settle(seconds)).min(1.)
            }
            Curve::Decelerate => 1. - (1. - t) * (1. - t),
            Curve::Accelerate => t * t,
            Curve::EaseInOut => {
                if t < 0.5 {
                    2. * t * t
                } else {
                    1. - (2. - 2. * t).powi(2) / 2.
                }
            }
            Curve::Bezier([x1, y1, x2, y2]) => {
                bezier_height_at_x([(0., 0.), (x1, y1), (x2, y2), (1., 1.)], t)
            }
        }
    }
}

fn bezier_height_at_x(segment: [(f32, f32); 4], x: f32) -> f32 {
    let at = |s: f32, axis: fn(&(f32, f32)) -> f32| {
        let [p0, p1, p2, p3] = segment.map(|point| axis(&point));
        let r = 1. - s;
        r * r * r * p0 + 3. * r * r * s * p1 + 3. * r * s * s * p2 + s * s * s * p3
    };
    let (mut low, mut high) = (0f32, 1f32);
    for _ in 0..24 {
        let mid = (low + high) / 2.;
        if at(mid, |p| p.0) < x {
            low = mid;
        } else {
            high = mid;
        }
    }
    at((low + high) / 2., |p| p.1)
}

/// A motion: how long it takes, on what curve, and whether it moves
/// something across the screen (Reduce Motion takes those away).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Motion {
    /// How long it takes.
    pub duration: Duration,
    /// How its time maps to its progress.
    pub curve: Curve,
    /// Whether it moves something across the screen.
    pub slides: bool,
}

impl Motion {
    #[cfg(feature = "ui")]
    /// What Reduce Motion leaves of this motion: a slide becomes [`FADE`];
    /// a fade is kept.
    pub fn under(self, cx: &App) -> Self {
        match self.slides && reduced(cx) {
            true => FADE,
            false => self,
        }
    }
}

const fn ms(millis: u64) -> Duration {
    Duration::from_millis(millis)
}

/// What Reduce Motion puts in place of a slide: a short cross-fade.
pub const FADE: Motion = Motion {
    duration: ms(200),
    curve: Curve::EaseInOut,
    slides: false,
};

/// The one wait a screen is in until it stands whole: what stands for a part of it to come goes on with this.
#[cfg(feature = "ui")]
#[derive(Clone, Default)]
pub struct Wait(pub(crate) AnimationClock);

/// `drawn` unseen for as long as gpui leaves any load unsaid, then faded in. It is what stands for a thing still on
/// its way: one that comes sooner takes its place with nothing flashing ahead of it.
#[cfg(feature = "ui")]
pub fn once_it_is_a_wait(drawn: Div, wait: Option<&Wait>) -> AnyElement {
    let unseen = Animation::new(LOADING_DELAY).with_steps(1).essential();
    let comes = Animation::new(FADE.duration).with_easing(ease_in_out);
    let shown = |leg: usize, at: f32| if leg == 0 { 0. } else { at };
    let drawn = drawn.with_animations("wait", vec![unseen, comes], move |drawn, leg, at| {
        drawn.opacity(shown(leg, at))
    });
    match wait {
        Some(wait) => drawn.on_clock(&wait.0).into_any_element(),
        None => drawn.into_any_element(),
    }
}

#[cfg(feature = "ui")]
pub const LONGEST_KEPT: Motion = Motion {
    duration: ms(1000),
    curve: Curve::EaseInOut,
    slides: false,
};

#[cfg(feature = "ui")]
pub const UNTIL_A_WAIT: Motion = Motion {
    duration: LOADING_DELAY,
    ..LONGEST_KEPT
};

/// How long `pulses` takes to go down and come back, as gpui-kit's own skeleton does.
#[cfg(feature = "ui")]
const PULSE: Duration = ms(2000);

/// `shapes`, which stand for what is still to come, going down to half and back for as long as they stand.
#[cfg(feature = "ui")]
pub(crate) fn pulses(shapes: impl Fn(&App) -> Div + 'static) -> impl IntoElement {
    part(move |_, cx| {
        shapes(cx).posed(|bounds, window, cx| {
            let gone = bounce(ease_in_out)(goes_round(bounds, PULSE, window, cx)) / 2.;
            PaintPose {
                opacity: 1. - gone,
                ..PaintPose::RESTING
            }
        })
    })
}

/// How long the answer to a press stands before what it took the place of is back.
pub const DONE_STANDS: Duration = ms(1500);

#[cfg(feature = "ui")]
pub(crate) fn done_for_a_moment(since_the_answer: &AnimationClock, done: Div, rests: Div) -> Div {
    let legs = || {
        let stands = Animation::new(DONE_STANDS).with_steps(1).essential();
        let goes = Animation::new(FADE.duration).with_easing(ease_in_out);
        vec![stands, goes]
    };
    let gone = |leg: usize, now: f32| match leg {
        0 => 0.,
        _ => now,
    };
    let rests = rests
        .with_animations("rests", legs(), move |rests, leg, now| {
            rests.opacity(gone(leg, now))
        })
        .on_clock(since_the_answer);
    let done = done
        .debug_selector(|| "done-for-a-moment".to_owned())
        .absolute()
        .inset_0()
        .with_animations("done", legs(), move |done, leg, now| {
            done.opacity(1. - gone(leg, now))
        })
        .on_clock(since_the_answer);
    (div().relative().flex_none()).child(rests).child(done)
}

/// How an OS moves a stack's screens and a sheet.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Idiom {
    /// A screen pushed over the one it was on.
    pub push: Motion,
    /// A screen popped off the one under it, and the rest of a pop the
    /// finger let go of.
    pub pop: Motion,
    /// How the two screens move on a push.
    pub pushed: Slide,
    /// How they move on a pop.
    pub popped: Slide,
    /// A sheet coming up and going down, and a release settling at a
    /// detent.
    pub sheet: Motion,
}

/// iOS's: UIKit's push and pop (react-native-screens `simple_push`) and
/// gorhom's iOS sheet, all on UIKit's default spring.
pub const IOS: Idiom = Idiom {
    push: Motion {
        duration: ms(500),
        curve: Curve::Spring,
        slides: true,
    },
    pop: Motion {
        duration: ms(500),
        curve: Curve::Spring,
        slides: true,
    },
    pushed: Slide {
        over: 1.,
        under: 0.3,
        dim: 0.1,
        fade: None,
        under_fades: None,
    },
    popped: Slide {
        over: 1.,
        under: 0.3,
        dim: 0.1,
        fade: None,
        under_fades: None,
    },
    sheet: Motion {
        duration: ms(500),
        curve: Curve::Spring,
        slides: true,
    },
};

/// A pointer window's, for the levels a view stacks under a pointer (the
/// sidebar's): Material 3's enter, 250 ms decelerating, and exit, 200 ms
/// accelerating, the level on top crossing the whole width over a level
/// that holds still. A pointer window's sheet never moves (`render/sheet.rs`).
pub const POINTER: Idiom = Idiom {
    push: Motion {
        duration: ms(250),
        curve: Curve::Decelerate,
        slides: true,
    },
    pop: Motion {
        duration: ms(200),
        curve: Curve::Accelerate,
        slides: true,
    },
    pushed: Slide {
        over: 1.,
        under: 0.,
        dim: 0.,
        fade: None,
        under_fades: None,
    },
    popped: Slide {
        over: 1.,
        under: 0.,
        dim: 0.,
        fade: None,
        under_fades: None,
    },
    sheet: Motion {
        duration: ms(250),
        curve: Curve::Decelerate,
        slides: true,
    },
};

/// This device's idiom, as its shell names it.
pub fn idiom() -> Idiom {
    crate::contract::os().facts().motion
}

/// An alert (and its scrim) fading in.
pub const ALERT_IN: Motion = Motion {
    duration: ms(200),
    curve: Curve::Accelerate,
    slides: false,
};
/// An alert (and its scrim) fading out.
pub const ALERT_OUT: Motion = ALERT_IN;

/// A toast fading in.
pub const TOAST_IN: Motion = Motion {
    duration: ms(500),
    curve: Curve::Decelerate,
    slides: false,
};
/// A toast fading out.
pub const TOAST_OUT: Motion = Motion {
    duration: ms(500),
    curve: Curve::Accelerate,
    slides: false,
};

#[cfg(feature = "ui")]
/// Whether the OS asks for reduced motion.
pub fn reduced(cx: &App) -> bool {
    cx.reduce_motion()
}

#[cfg(feature = "ui")]
/// The clock motions run on: the executor's, which a test moves.
pub fn now(cx: &App) -> Instant {
    cx.background_executor().now()
}

/// How a stack's two screens move: the top one (pushed in, or popped off)
/// over the one under it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Slide {
    /// How far the top screen travels, a fraction of the width.
    pub over: f32,
    /// How far the screen under it moves the other way.
    pub under: f32,
    /// The black laid over the screen under it, at its most.
    pub dim: f32,
    /// When the top screen fades (in on a push, out on a pop), as fractions
    /// of the motion's time: from the first, over the second. `None`: it
    /// stays opaque.
    pub fade: Option<(f32, f32)>,
    /// When the screen under it fades, the other way (out on a push, in on a
    /// pop), as `fade` says it.
    pub under_fades: Option<(f32, f32)>,
}

/// Where a stack's screens are, a moment into a move.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    /// The top screen's offset to the right, a fraction of the width.
    pub top: f32,
    /// The screen under it, to the right (it sits to the left, negative).
    pub under: f32,
    /// The black over the screen under it.
    pub dim: f32,
    /// The top screen's opacity.
    pub opacity: f32,
    /// The opacity of the screen under it.
    pub under_opacity: f32,
}

impl Slide {
    /// Where the screens are at `progress` (eased, 0 at the move's start, 1
    /// at its end) and `time` (its share of the motion's time) into a push,
    /// or a pop when `pop`.
    pub fn at(self, progress: f32, time: f32, pop: bool) -> Placed {
        let shown = |fade: Option<(f32, f32)>, comes: bool| {
            fade.map_or(1., |(from, over)| {
                let faded = ((time - from) / over).clamp(0., 1.);
                match comes {
                    true => faded,
                    false => 1. - faded,
                }
            })
        };
        let out = match pop {
            true => progress,
            false => 1. - progress,
        };
        Placed {
            top: self.over * out,
            under: -self.under * (1. - out),
            dim: self.dim * (1. - out),
            opacity: shown(self.fade, !pop),
            under_opacity: shown(self.under_fades, pop),
        }
    }
}

const CROSS_FADE: Slide = Slide {
    over: 0.,
    under: 0.,
    dim: 0.,
    fade: Some((0., 1.)),
    under_fades: None,
};

const GOES: (f32, f32) = (0., 0.35);
const COMES: (f32, f32) = (0.35, 0.65);

/// The screen left fades out before the one entered fades in, so that no words stand over others.
const ONE_AFTER_THE_OTHER: Slide = Slide {
    fade: Some(COMES),
    under_fades: Some(GOES),
    ..CROSS_FADE
};

/// [`ONE_AFTER_THE_OTHER`], on a pop: the top screen is the one left.
const ONE_AFTER_THE_OTHER_BACK: Slide = Slide {
    fade: Some(GOES),
    under_fades: Some(COMES),
    ..CROSS_FADE
};

#[cfg(feature = "ui")]
/// A push (or a pop when `pop`): its motion and how its screens move.
pub fn stack(pop: bool, cx: &App) -> (Motion, Slide) {
    let idiom = idiom();
    let motion = match pop {
        true => idiom.pop,
        false => idiom.push,
    }
    .under(cx);
    let slide = match (motion.slides, pop) {
        (false, _) => CROSS_FADE,
        (true, true) => idiom.popped,
        (true, false) => idiom.pushed,
    };
    (motion, slide)
}

pub fn fades_while_a_name_flies(flight: Duration, pop: bool) -> (Motion, Slide) {
    let motion = Motion {
        duration: flight,
        ..FADE
    };
    let slide = match pop {
        true => ONE_AFTER_THE_OTHER_BACK,
        false => ONE_AFTER_THE_OTHER,
    };
    (motion, slide)
}

/// One part of a motion made of several: when it begins once the motion did, how long it takes and on what curve.
#[derive(Clone, Copy, Debug)]
pub struct Part {
    pub after: Duration,
    pub lasts: Duration,
    pub curve: Curve,
}

impl Part {
    /// In milliseconds, and by the two handles of its `cubic-bezier`.
    pub const fn of(after: u64, lasts: u64, bezier: [f32; 4]) -> Self {
        Self {
            after: Duration::from_millis(after),
            lasts: Duration::from_millis(lasts),
            curve: Curve::Bezier(bezier),
        }
    }

    /// Its progress so long after the motion began: 0 until its own start, 1 from its end.
    pub fn at(&self, since: Duration) -> f32 {
        if since <= self.after {
            return 0.;
        }
        let into = (since - self.after).as_secs_f32();
        self.curve.at(into / self.lasts.as_secs_f32(), self.lasts)
    }

    pub fn over(&self) -> Duration {
        self.after + self.lasts
    }
}

/// One motion under way, from one value to another.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tween {
    /// The motion, as Reduce Motion left it.
    pub motion: Motion,
    /// When it started, on [`now`]'s clock.
    pub started: Instant,
    /// Its value at its start.
    pub from: f32,
    /// Its value at its end.
    pub to: f32,
    /// How fast its value moves at its start, per second: the speed a
    /// finger let go at ([`Tween::thrown`]), 0 for a motion that starts
    /// still.
    pub velocity: f32,
}

impl Tween {
    #[cfg(feature = "ui")]
    /// `motion` (what Reduce Motion leaves of it) from 0 to 1, now.
    pub fn start(motion: Motion, cx: &App) -> Self {
        Self::between(0., 1., motion, cx)
    }

    #[cfg(feature = "ui")]
    /// `motion` (what Reduce Motion leaves of it) from `from` to `to`, now:
    /// the rest of a drag let go of, a release settling at a detent.
    pub fn between(from: f32, to: f32, motion: Motion, cx: &App) -> Self {
        Self::thrown(from, to, 0., motion, cx)
    }

    #[cfg(feature = "ui")]
    /// [`Tween::between`] for the rest of a drag a finger let go of moving
    /// at `velocity` (the value's own units per second): it starts at that
    /// speed (`Curve::thrown`).
    pub fn thrown(from: f32, to: f32, velocity: f32, motion: Motion, cx: &App) -> Self {
        Self {
            motion: motion.under(cx),
            started: now(cx),
            from,
            to,
            velocity,
        }
    }

    #[cfg(feature = "ui")]
    /// The same, made as a window draws: begun when that frame was asked for, so it is shown on its
    /// way there, and not still.
    pub fn as_asked(self, window: &Window, cx: &App) -> Self {
        Self {
            started: window.asked_at(cx),
            ..self
        }
    }

    /// Its share of its time gone by `now`, 0 to 1.
    pub fn time(&self, now: Instant) -> f32 {
        let total = self.motion.duration.as_secs_f32();
        if total <= 0. {
            return 1.;
        }
        (now.saturating_duration_since(self.started).as_secs_f32() / total).clamp(0., 1.)
    }

    fn eased(&self, now: Instant) -> f32 {
        let way = self.to - self.from;
        let speed = match way == 0. {
            true => 0.,
            false => self.velocity / way,
        };
        self.motion
            .curve
            .thrown(self.time(now), self.motion.duration, speed)
    }

    /// Its value at `now`: exactly `to` once it is done.
    pub fn at(&self, now: Instant) -> f32 {
        let eased = self.eased(now);
        if eased >= 1. {
            return self.to;
        }
        self.from + (self.to - self.from) * eased
    }

    /// Whether it has ended by `now`: its time is up, or it has landed (a
    /// spring thrown fast lands before its time).
    pub fn done(&self, now: Instant) -> bool {
        self.eased(now) >= 1.
    }

    #[cfg(feature = "ui")]
    /// Its value now, from the render that draws it: the next frame asked
    /// for while it moves, none once it has ended.
    pub fn frame(&self, window: &Window, cx: &App) -> f32 {
        let now = now(cx);
        if !self.done(now) {
            window.request_animation_frame();
        }
        self.at(now)
    }
}

/// Something drawn over the screen as it comes and goes (a sheet, an
/// alert, a toast): what it shows, and its motion, toward 1 coming and
/// toward 0 going.
#[derive(Clone, Debug)]
pub struct Shown<T> {
    /// What it shows; kept while it goes, so it goes as it was.
    pub what: T,
    /// Its motion: 0 gone, 1 in place.
    pub tween: Tween,
    /// Whether it is going.
    pub leaving: bool,
}

/// One frame of something [`follow`] draws.
#[derive(Clone, Debug)]
pub struct Showing<T> {
    /// What it shows.
    pub what: T,
    /// How far in it is: 0 gone, 1 in place.
    pub progress: f32,
    /// Whether it slides (else, under Reduce Motion, it fades in place).
    pub slides: bool,
    /// Whether it is going: it takes no press.
    pub leaving: bool,
}

impl<T> Showing<T> {
    /// Its progress, whether it slides, whether it is going.
    pub fn at(&self) -> (f32, bool, bool) {
        (self.progress, self.slides, self.leaving)
    }
}

#[cfg(feature = "ui")]
/// `drawn` brought in line with `wanted` (what is up now, `None` when
/// nothing is), from the render that draws it: what comes runs `come` from
/// where it is, what goes runs `go` back to 0 and is dropped at its end,
/// and something new while one is up takes its place without moving. What
/// to draw this frame, the next one asked for while it moves.
pub fn follow<T: Clone>(
    drawn: &mut Option<Shown<T>>,
    wanted: Option<T>,
    (come, go): (Motion, Motion),
    window: &Window,
    cx: &App,
) -> Option<Showing<T>> {
    let (at, asked) = (now(cx), window.asked_at(cx));
    match (wanted, drawn.as_mut()) {
        (Some(what), None) => {
            *drawn = Some(Shown {
                what,
                tween: Tween::start(come, cx).as_asked(window, cx),
                leaving: false,
            })
        }
        (Some(what), Some(shown)) => {
            if shown.leaving {
                let back = Tween::between(shown.tween.at(asked), 1., come, cx);
                shown.tween = back.as_asked(window, cx);
                shown.leaving = false;
            }
            shown.what = what;
        }
        (None, Some(shown)) if !shown.leaving => {
            let out = Tween::between(shown.tween.at(asked), 0., go, cx);
            shown.tween = out.as_asked(window, cx);
            shown.leaving = true;
        }
        (None, _) => {}
    }
    let shown = drawn.as_ref()?;
    if shown.leaving && shown.tween.done(at) {
        *drawn = None;
        return None;
    }
    Some(Showing {
        what: shown.what.clone(),
        progress: shown.tween.frame(window, cx),
        slides: shown.tween.motion.slides,
        leaving: shown.leaving,
    })
}

#[cfg(feature = "ui")]
const LOADING_CIRCLE: &str = "icons/loader-circle.svg";
#[cfg(feature = "ui")]
const TURN: Duration = Duration::from_millis(800);

#[cfg(feature = "ui")]
pub fn loading_circle(side: Pixels, lit: Hsla) -> impl IntoElement {
    part(move |_, _| {
        let circle = svg()
            .path(LOADING_CIRCLE)
            .flex_none()
            .size(side)
            .text_color(lit);
        circle.posed(|bounds, window, cx| {
            let turned = goes_round(bounds, TURN, window, cx);
            let centre = bounds.center().scale(window.scale_factor());
            PaintPose::about(centre, [0.; 2], 1., turned)
        })
    })
}

#[cfg(feature = "ui")]
pub fn goes_round(bounds: Bounds<Pixels>, lasts: Duration, window: &mut Window, cx: &App) -> f32 {
    if cx.reduce_motion() {
        return 0.;
    }
    let (round, moves) = window.round(lasts, Duration::ZERO, None);
    window.moves(bounds, moves);
    round
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(feature = "ui")]
    #[gpui_kit::test]
    fn less_motion_is_what_the_system_asks_as_it_changes(cx: &mut gpui_kit::TestAppContext) {
        let system_asks = |reduce_motion: bool, cx: &gpui_kit::TestAppContext| {
            cx.simulate_accessibility_preferences(gpui_kit::AccessibilityPreferences {
                reduce_motion,
                ..Default::default()
            });
        };
        system_asks(true, cx);
        cx.update(gpui_kit::init);
        assert!(cx.update(|cx| reduced(cx)), "asked before the app opened");
        system_asks(false, cx);
        assert!(!cx.update(|cx| reduced(cx)));
        system_asks(true, cx);
        assert!(cx.update(|cx| reduced(cx)));
    }

    const CURVES: [Curve; 5] = [
        Curve::Spring,
        Curve::Decelerate,
        Curve::Accelerate,
        Curve::EaseInOut,
        Curve::Bezier([0.05, 0.8, 0.1, 1.]),
    ];

    #[test]
    fn every_curve_runs_from_zero_to_exactly_one_and_never_back() {
        for curve in CURVES {
            let duration = ms(500);
            assert!(
                curve.at(0., duration).abs() < 1e-3,
                "{curve:?} starts off 0"
            );
            assert_eq!(curve.at(1., duration), 1., "{curve:?} ends off 1");
            let mut last = 0.;
            for step in 0..=100 {
                let at = curve.at(step as f32 / 100., duration);
                assert!(at + 1e-4 >= last, "{curve:?} went back at {step}");
                last = at;
            }
        }
    }

    #[test]
    fn the_spring_front_loads_its_travel() {
        let spring = Curve::Spring.at(0.3, ms(500));
        assert!((0.7..0.85).contains(&spring), "{spring}");
    }

    #[test]
    fn a_push_and_a_pop_mirror_each_other() {
        let Idiom { pushed, popped, .. } = IOS;
        let push = pushed.at(0., 0., false);
        assert_eq!((push.top, push.under, push.dim), (pushed.over, 0., 0.));
        let done = pushed.at(1., 1., false);
        assert_eq!((done.top, done.opacity), (0., 1.));
        assert_eq!((done.under, done.dim), (-pushed.under, pushed.dim));
        for progress in [0., 0.25, 0.5, 1.] {
            let push = pushed.at(progress, progress, false);
            let pop = popped.at(1. - progress, 1. - progress, true);
            assert_eq!(
                (push.top, push.under, push.dim),
                (pop.top, pop.under, pop.dim)
            );
        }
        let gone = CROSS_FADE.at(1., 1., true);
        assert_eq!((gone.top, gone.under, gone.opacity), (0., 0., 0.));
    }

    #[test]
    fn while_a_name_flies_the_two_pages_are_never_seen_through_one_another() {
        for pop in [false, true] {
            let (_, slide) = fades_while_a_name_flies(ms(200), pop);
            let at = |time: f32| {
                let placed = slide.at(time, time, pop);
                let (left, entered) = match pop {
                    true => (placed.opacity, placed.under_opacity),
                    false => (placed.under_opacity, placed.opacity),
                };
                assert_eq!(left.min(entered), 0., "both show at {time}, pop: {pop}");
                (left, entered)
            };
            for step in 1..20 {
                at(step as f32 / 20.);
            }
            assert_eq!(at(0.), (1., 0.), "pop: {pop}");
            assert_eq!(at(1.), (0., 1.), "pop: {pop}");
        }
    }

    #[test]
    fn a_tween_lands_exactly_on_its_end() {
        let started = Instant::now();
        let tween = Tween {
            motion: IOS.push,
            started,
            from: 0.25,
            to: 1.,
            velocity: 0.,
        };
        assert_eq!(tween.at(started), 0.25);
        assert!(!tween.done(started));
        let end = started + IOS.push.duration;
        assert!(tween.done(end));
        assert_eq!(tween.at(end), 1.);
        assert_eq!(tween.at(end + ms(1)), 1.);
    }

    #[test]
    fn a_thrown_spring_starts_at_the_fingers_speed() {
        let started = Instant::now();
        let thrown = |velocity| Tween {
            motion: IOS.push,
            started,
            from: 0.25,
            to: 1.,
            velocity,
        };
        let step = Duration::from_micros(100);
        let slope = |tween: Tween| (tween.at(started + step) - tween.from) / step.as_secs_f32();
        for velocity in [0.5, 3., 9.] {
            let slope = slope(thrown(velocity));
            assert!(
                (slope - velocity).abs() < velocity * 0.05,
                "let go at {velocity}/s, it started at {slope}/s"
            );
            let tween = thrown(velocity);
            let mut last = tween.from;
            for millis in 0..=500 {
                let at = tween.at(started + ms(millis));
                assert!(at <= 1., "passed its end at {millis} ms: {at}");
                assert!(at + 1e-4 >= last, "went back at {millis} ms");
                last = at;
            }
            assert_eq!(tween.at(started + IOS.push.duration), 1.);
        }
        let fast = thrown(20.);
        let landed = (0..500).find(|&millis| fast.done(started + ms(millis)));
        assert!(
            landed.is_some_and(|millis| millis < 300),
            "a fast throw landed at {landed:?} ms"
        );
        assert!(!thrown(0.5).done(started + ms(499)));
        assert!(
            slope(thrown(0.)).abs() < 0.05,
            "a still spring started moving"
        );
        let still = thrown(0.);
        for millis in [50, 150, 300] {
            let time = millis as f32 / 500.;
            let eased = Curve::Spring.at(time, IOS.push.duration);
            assert_eq!(still.at(started + ms(millis)), 0.25 + 0.75 * eased);
        }
    }
}
