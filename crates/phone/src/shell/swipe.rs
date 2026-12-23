//! Where a swipe from anywhere begins: iOS's swipe back, beside the left edge's, and on either OS the tabs' at a tab root.
//! The OS asks [`begins`] (Android: [`pages`]) inside its touch handling, where nothing of the app may be reached, so each
//! draw publishes what the answer needs ([`publish`]). The left edge's asks nothing; [`crosses`] judges either's release.
//! A pinch is asked for the same way ([`pinches`]).

use gpui_kit::{Bounds, Pixels, Point, px};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

/// What the last draw showed, as a swipe's start reads it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shown {
    /// Back leads somewhere from the screen on top, whatever a finger would
    /// see move; nothing is over it, nothing moves, no finger is on it.
    pub open: bool,
    /// A sideways swipe would page the tabs: a tab root is on screen,
    /// nothing is over it, nothing moves, no finger is on it.
    pub tabs: bool,
    /// A sideways swipe would drag the network drawer over Home.
    pub drawer: bool,
    /// The boxes that take a sideways drag themselves, in the window's
    /// points.
    pub claimed: Vec<ducktape_host::render::SidewaysDrag>,
    /// The boxes that hear a pinch, in the window's points.
    pub pinched: Vec<Bounds<Pixels>>,
}

static SHOWN: Mutex<Shown> = Mutex::new(Shown {
    open: false,
    tabs: false,
    drawer: false,
    claimed: Vec::new(),
    pinched: Vec::new(),
});

const LONG_PRESS: Duration = Duration::from_millis(500);

pub(super) fn publish(shown: Shown) {
    #[cfg(test)]
    PUBLISHED.with_borrow_mut(|published| *published = shown.clone());
    *SHOWN.lock().unwrap_or_else(PoisonError::into_inner) = shown;
}

#[cfg(test)]
thread_local! {
    static PUBLISHED: std::cell::RefCell<Shown> = std::cell::RefCell::default();
}

#[cfg(test)]
pub(super) fn published() -> Shown {
    PUBLISHED.with_borrow(Clone::clone)
}

#[cfg(test)]
pub(super) fn begins_here(start: Point<Pixels>, moving: Point<Pixels>) -> bool {
    begins_on(&published(), start, moving, Duration::ZERO, true)
}

/// Whether a swipe from anywhere begins: it came down at `start`, is
/// `moving` (points per second, each way), and rested `held` before it
/// moved; read against the last draw. A swipe back begins moving right,
/// the tabs' either way. Never touches the app: UIKit asks from inside its
/// touch handling. It asks at the finger's first move of a point or two,
/// so the way it goes is read from its speed, not from how far it went.
pub fn begins(start: Point<Pixels>, moving: Point<Pixels>, held: Duration) -> bool {
    begins_on(&shown(), start, moving, held, true)
}

/// [`begins`] on a phone whose Back is the system's own (Android): only
/// the tabs' swipe begins. Its finger's way is read from how far it went
/// to the touch slop (`moved`, each way), as `ViewPager` reads it: only
/// its direction counts.
pub fn pages(start: Point<Pixels>, moved: Point<Pixels>, held: Duration) -> bool {
    begins_on(&shown(), start, moved, held, false)
}

/// Whether the last draw showed something at `at` that hears a pinch: no
/// pinch begins anywhere else, so two fingers there go on as they did.
pub fn pinches(at: Point<Pixels>) -> bool {
    shown().pinched.iter().any(|bounds| bounds.contains(&at))
}

fn shown() -> std::sync::MutexGuard<'static, Shown> {
    SHOWN.lock().unwrap_or_else(PoisonError::into_inner)
}

fn begins_on(
    shown: &Shown,
    start: Point<Pixels>,
    moving: Point<Pixels>,
    held: Duration,
    back: bool,
) -> bool {
    let sideways = moving.x.abs() * 0.5 > moving.y.abs();
    let goes = shown.tabs || shown.drawer || (back && shown.open && moving.x > px(0.));
    sideways
        && goes
        && held < LONG_PRESS
        && !shown
            .claimed
            .iter()
            .any(|claimed| claimed.takes(start, moving.x))
}

pub(super) fn crosses(x: f32, speed: f32, width: f32) -> bool {
    x + 0.3 * speed > width / 2.
}

pub(super) fn resisted(x: f32, width: f32) -> f32 {
    let width = width.max(1.);
    (1. - 1. / (x.abs() * 0.55 / width + 1.)) * width * x.signum()
}

pub(super) fn unresisted(at: f32, width: f32) -> f32 {
    let width = width.max(1.);
    let share = (at.abs() / width).min(0.99);
    width / 0.55 * (1. / (1. - share) - 1.) * at.signum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{point, size};

    fn at(x: f32, y: f32) -> Point<Pixels> {
        point(px(x), px(y))
    }

    #[test]
    fn a_swipe_begins_only_clearly_rightward_over_plain_content() {
        let scroller = Bounds::new(at(0., 300.), size(px(400.), px(120.)));
        let shown = Shown {
            open: true,
            tabs: false,
            drawer: false,
            claimed: vec![ducktape_host::render::SidewaysDrag {
                bounds: scroller,
                only: None,
            }],
            ..Shown::default()
        };
        let still = Duration::from_millis(80);
        let begins_on =
            |shown: &Shown, start, moving, held| begins_on(shown, start, moving, held, true);
        assert!(begins_on(&shown, at(200., 100.), at(300., 70.), still));
        assert!(
            !begins_on(&shown, at(200., 100.), at(300., 170.), still),
            "a diagonal"
        );
        assert!(
            !begins_on(&shown, at(200., 100.), at(70., 300.), still),
            "a scroll down"
        );
        assert!(
            !begins_on(&shown, at(200., 100.), at(-300., 0.), still),
            "leftward"
        );
        let rested = Duration::from_millis(600);
        assert!(
            !begins_on(&shown, at(200., 100.), at(300., 0.), rested),
            "after a long press"
        );
        assert!(
            !begins_on(&shown, at(200., 350.), at(300., 0.), still),
            "over the scroller"
        );
        let closed = Shown {
            open: false,
            ..shown
        };
        assert!(!begins_on(&closed, at(200., 100.), at(300., 0.), still));
    }

    #[test]
    fn the_tabs_swipe_begins_either_way_and_alone_on_android() {
        let tabs = Shown {
            tabs: true,
            ..Shown::default()
        };
        let still = Duration::from_millis(80);
        let start = at(200., 300.);
        assert!(
            begins_on(&tabs, start, at(-300., 70.), still, true),
            "leftward"
        );
        assert!(
            begins_on(&tabs, start, at(300., 70.), still, false),
            "rightward"
        );
        assert!(
            !begins_on(&tabs, start, at(-70., 300.), still, true),
            "a scroll down"
        );
        let rested = Duration::from_millis(600);
        assert!(
            !begins_on(&tabs, start, at(-300., 0.), rested, true),
            "after a long press"
        );
        let open = Shown {
            open: true,
            ..Shown::default()
        };
        assert!(begins_on(&open, start, at(300., 0.), still, true));
        assert!(
            !begins_on(&open, start, at(300., 0.), still, false),
            "a swipe back began on Android"
        );
    }

    #[test]
    fn a_swipe_begins_over_a_pan_that_drags_only_the_other_way() {
        let row = Bounds::new(at(0., 300.), size(px(400.), px(80.)));
        let leftward_only = ducktape_host::render::SidewaysDrag {
            bounds: row,
            only: Some(view_wire::Pans::Left),
        };
        let still = Duration::from_millis(80);
        let over = at(200., 340.);
        let open = Shown {
            open: true,
            claimed: vec![leftward_only],
            ..Shown::default()
        };
        assert!(
            begins_on(&open, over, at(300., 0.), still, true),
            "a swipe back did not begin over a row that drags left"
        );
        let tabs = Shown {
            tabs: true,
            claimed: vec![leftward_only],
            ..Shown::default()
        };
        assert!(
            !begins_on(&tabs, over, at(-300., 0.), still, true),
            "the tabs took the row's own leftward drag"
        );
        assert!(begins_on(&tabs, over, at(300., 0.), still, true));
        let either_way = Shown {
            open: true,
            claimed: vec![ducktape_host::render::SidewaysDrag {
                only: None,
                ..leftward_only
            }],
            ..Shown::default()
        };
        assert!(!begins_on(&either_way, over, at(300., 0.), still, true));
    }

    #[test]
    fn the_drawers_swipe_begins_either_way_on_either_os() {
        let drawer = Shown {
            drawer: true,
            ..Shown::default()
        };
        let still = Duration::from_millis(80);
        let start = at(200., 300.);
        for back in [true, false] {
            assert!(begins_on(&drawer, start, at(-300., 70.), still, back));
            assert!(begins_on(&drawer, start, at(300., 70.), still, back));
            assert!(!begins_on(&drawer, start, at(-70., 300.), still, back));
        }
    }

    #[test]
    fn a_fast_short_flick_crosses() {
        let width = 402.;
        assert!(crosses(60., 900., width), "a flick");
        assert!(!crosses(60., 0., width), "let go still, short");
        assert!(!crosses(250., -300., width), "let go moving back");
        assert!(crosses(250., 0., width), "let go still, past half");
    }

    #[test]
    fn the_rubber_band_resists_more_the_further_it_goes() {
        let width = 400.;
        let step = |x: f32| resisted(x + 40., width) - resisted(x, width);
        assert_eq!(resisted(0., width), 0.);
        assert!(0. < step(0.) && step(0.) < 40., "{}", step(0.));
        assert!(step(360.) < step(0.), "it resists no more further out");
        assert_eq!(resisted(-40., width), -resisted(40., width));
        for x in [40., 400., -150.] {
            let back = unresisted(resisted(x, width), width);
            assert!((back - x).abs() < 0.01, "{x} drawn, {back} undone");
        }
    }
}
