//! Which scroller a scroll gesture belongs to, and along which axis: the window
//! picks one when the gesture's first movement arrives and keeps it until the
//! gesture ends, so nested scrollers never split one gesture between them.

use std::sync::atomic::{AtomicU64, Ordering};

use crate::{Axis, Pixels, Point, ScrollDelta, ScrollEvent, ScrollSource, TouchPhase, point, px};

/// Names one scroller across frames, so a gesture stays with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ScrollTargetId(u64);

impl ScrollTargetId {
    /// A name no other scroller holds.
    pub fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        Self(NEXT.fetch_add(1, Ordering::Relaxed))
    }
}

impl Default for ScrollTargetId {
    fn default() -> Self {
        Self::new()
    }
}

/// A scroller under the pointer, offered for the scroll event being
/// dispatched from its capture-phase listener ([`crate::Window::offer_scroll`]).
#[derive(Clone, Copy, Debug)]
pub struct ScrollOffer {
    /// The scroller.
    pub target: ScrollTargetId,
    /// Whether it scrolls sideways.
    pub scrolls_x: bool,
    /// Whether it scrolls up and down.
    pub scrolls_y: bool,
    /// Its offset: zero at the start, negative as its content moves up or left.
    pub offset: Point<Pixels>,
    /// How far its offset goes from zero on each axis, as a positive length.
    pub max: Point<Pixels>,
    /// It never moves along one axis by a delta along the other.
    pub restrict_to_axis: bool,
    /// Scrolling both ways, it takes both components of a gesture at once.
    pub concurrent: bool,
    /// It scrolls nothing and is pulled aside instead ([`PanWay`]). What a finger leaves gliding
    /// there is no scroll a finger can catch.
    pub pans: bool,
    /// It takes a gesture up before a scroller inside it that stands at its start.
    pub grows: bool,
}

/// The way a drag moves an element that scrolls nothing
/// ([`crate::StatefulInteractiveElement::on_pan`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PanWay {
    /// Toward the left.
    Left,
    /// Toward the right.
    Right,
    /// Down, by a finger: a sheet at its tallest.
    Down,
    /// Down or up, by a finger, and up before a scroller inside it that stands at its start: a
    /// sheet that can still grow.
    UpOrDown,
}

impl PanWay {
    /// The offer an element pulled this way makes for a gesture of `source`: a wheel or a trackpad
    /// pulls a row aside, and moves no sheet.
    pub(crate) fn offer(self, target: ScrollTargetId, source: ScrollSource) -> Option<ScrollOffer> {
        let (offset, max) = match self {
            Self::Left => (point(px(0.), px(0.)), point(px(1.), px(0.))),
            Self::Right => (point(px(-1.), px(0.)), point(px(1.), px(0.))),
            Self::Down => (point(px(0.), px(-1.)), point(px(0.), px(1.))),
            Self::UpOrDown => (point(px(0.), px(-1.)), point(px(0.), px(2.))),
        };
        let upright = matches!(self, Self::Down | Self::UpOrDown);
        let hears = !upright || source == ScrollSource::Touch;
        hears.then_some(ScrollOffer {
            target,
            scrolls_x: !upright,
            scrolls_y: upright,
            offset,
            max,
            restrict_to_axis: true,
            concurrent: false,
            pans: true,
            grows: self == Self::UpOrDown,
        })
    }
}

/// The part of each delta of a gesture that its scroller moves by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScrollTake {
    /// The delta along this axis.
    Along(Axis),
    /// The whole delta.
    Both,
    /// The delta along the other axis, moving this one: a wheel that only
    /// turns up and down over a scroller that only goes sideways.
    Across(Axis),
}

impl ScrollTake {
    /// What the scroller moves by for `delta`.
    pub fn apply(self, delta: Point<Pixels>) -> Point<Pixels> {
        match self {
            Self::Along(Axis::Horizontal) => point(delta.x, Pixels::ZERO),
            Self::Along(Axis::Vertical) => point(Pixels::ZERO, delta.y),
            Self::Both => delta,
            Self::Across(Axis::Horizontal) => point(delta.y, Pixels::ZERO),
            Self::Across(Axis::Vertical) => point(Pixels::ZERO, delta.x),
        }
    }

    /// `event` as its scroller takes it: the delta cut to the part it moves by.
    pub fn event(self, event: &ScrollEvent) -> ScrollEvent {
        let delta = match event.delta {
            ScrollDelta::Pixels(delta) => ScrollDelta::Pixels(self.apply(delta)),
            ScrollDelta::Lines(lines) => {
                let taken = self.apply(point(px(lines.x), px(lines.y)));
                ScrollDelta::Lines(point(f32::from(taken.x), f32::from(taken.y)))
            }
        };
        ScrollEvent {
            delta,
            ..event.clone()
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Latch {
    target: ScrollTargetId,
    take: ScrollTake,
    pans: bool,
}

impl Latch {
    fn new(offer: &ScrollOffer, take: ScrollTake) -> Self {
        Self {
            target: offer.target,
            take,
            pans: offer.pans,
        }
    }
}

/// One gesture's state across the events that make it. A gesture opens on
/// `Started` and closes on `Ended` or `Cancelled`; an event that comes while
/// none is open (a wheel notch, a platform that reports no phase) is a
/// gesture of its own.
#[derive(Default)]
pub(crate) struct ScrollGesture {
    open: bool,
    /// The finger is gone and its glide goes on.
    glides: bool,
    latch: Option<Latch>,
    /// The latest movement moved its scroller up or down: there was room that way.
    moved_vertically: bool,
    current: Option<Latch>,
    /// The event being dispatched is where the finger's gesture became its scroller's.
    begins: bool,
    offers: Vec<ScrollOffer>,
}

impl ScrollGesture {
    pub(crate) fn begin(&mut self, phase: TouchPhase) {
        if phase == TouchPhase::Started {
            self.open = true;
            self.glides = false;
            self.latch = None;
        } else if !self.open {
            self.latch = None;
        }
        self.current = None;
        self.begins = false;
        self.offers.clear();
    }

    /// The scroller the gesture is moving up or down.
    pub(crate) fn scrolls_vertically(&self) -> Option<ScrollTargetId> {
        self.latch
            .filter(|_| self.moved_vertically)
            .map(|latch| latch.target)
    }

    pub(crate) fn pans(&self) -> bool {
        self.latch.is_some_and(|latch| latch.pans)
    }

    pub(crate) fn offer(&mut self, offer: ScrollOffer) {
        self.offers.push(offer);
    }

    pub(crate) fn resolve(&mut self, delta: Point<Pixels>) {
        if delta.x != Pixels::ZERO || delta.y != Pixels::ZERO {
            if self.latch.is_none() {
                self.latch = pick(self.offers.iter().rev(), delta);
                self.begins = self.open && !self.glides;
            }
            self.moved_vertically = self.latch.is_some_and(|latch| {
                let toward = latch.take.apply(delta).y;
                let mut offers = self.offers.iter();
                offers.any(|offer| {
                    offer.target == latch.target && has_room(offer, Axis::Vertical, toward)
                })
            });
        }
        self.current = self.latch;
        self.offers.clear();
    }

    pub(crate) fn take(&self, target: ScrollTargetId) -> Option<ScrollTake> {
        self.current
            .filter(|latch| latch.target == target)
            .map(|latch| latch.take)
    }

    /// `event` as the pan `target` hears it, when the gesture is its own: cut to its part of the
    /// delta, and `Started` where the finger's gesture became the pan's. The window's gesture can
    /// have started before, without moving: a finger that catches a glide starts one at rest.
    pub(crate) fn pan(&self, target: ScrollTargetId, event: &ScrollEvent) -> Option<ScrollEvent> {
        let event = self.take(target)?.event(event);
        let touch_phase = match event.touch_phase {
            TouchPhase::Moved if self.begins => TouchPhase::Started,
            phase => phase,
        };
        Some(ScrollEvent {
            touch_phase,
            ..event
        })
    }

    pub(crate) fn end(&mut self, phase: TouchPhase, momentum_follows: bool) {
        self.current = None;
        if matches!(phase, TouchPhase::Ended | TouchPhase::Cancelled) {
            self.glides = momentum_follows;
            self.open &= momentum_follows;
        }
        if !self.open {
            self.latch = None;
        }
    }
}

fn scrolls(offer: &ScrollOffer, axis: Axis) -> bool {
    match axis {
        Axis::Horizontal => offer.scrolls_x,
        Axis::Vertical => offer.scrolls_y,
    }
}

fn has_room(offer: &ScrollOffer, axis: Axis, toward: Pixels) -> bool {
    let (offset, max) = match axis {
        Axis::Horizontal => (offer.offset.x, offer.max.x),
        Axis::Vertical => (offer.offset.y, offer.max.y),
    };
    let (scrolled, max, toward) = (-offset.0, max.0, toward.0);
    (toward > 0. && scrolled > 0.) || (toward < 0. && scrolled < max)
}

fn pick<'a>(
    front_to_back: impl Iterator<Item = &'a ScrollOffer> + Clone,
    delta: Point<Pixels>,
) -> Option<Latch> {
    let (axis, across, toward) = if delta.x.abs() > delta.y.abs() {
        (Axis::Horizontal, Axis::Vertical, delta.x)
    } else {
        (Axis::Vertical, Axis::Horizontal, delta.y)
    };
    let along = front_to_back
        .clone()
        .find(|offer| scrolls(offer, axis) && has_room(offer, axis, toward))
        .or_else(|| front_to_back.clone().find(|offer| scrolls(offer, axis)));
    let goes_up = axis == Axis::Vertical && toward < Pixels::ZERO;
    let grown = along
        .filter(|inner| goes_up && inner.offset.y >= Pixels::ZERO)
        .and_then(|_| front_to_back.clone().find(|offer| offer.grows));
    let along = grown.or(along);
    if let Some(offer) = along {
        let take = match offer.concurrent && offer.scrolls_x && offer.scrolls_y {
            true => ScrollTake::Both,
            false => ScrollTake::Along(axis),
        };
        return Some(Latch::new(offer, take));
    }
    front_to_back
        .clone()
        .find(|offer| scrolls(offer, across) && !scrolls(offer, axis) && !offer.restrict_to_axis)
        .map(|offer| Latch::new(offer, ScrollTake::Across(across)))
}
