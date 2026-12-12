//! Which scroller a scroll gesture belongs to, and along which axis: the window
//! picks one when the gesture's first movement arrives and keeps it until the
//! gesture ends, so nested scrollers never split one gesture between them.

use std::sync::atomic::{AtomicU64, Ordering};

use crate::{Axis, Pixels, Point, ScrollDelta, ScrollEvent, TouchPhase, point, px};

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
}

/// One gesture's state across the events that make it. A gesture opens on
/// `Started` and closes on `Ended` or `Cancelled`; an event that comes while
/// none is open (a wheel notch, a platform that reports no phase) is a
/// gesture of its own.
#[derive(Default)]
pub(crate) struct ScrollGesture {
    open: bool,
    latch: Option<Latch>,
    current: Option<Latch>,
    offers: Vec<ScrollOffer>,
}

impl ScrollGesture {
    pub(crate) fn begin(&mut self, phase: TouchPhase) {
        if phase == TouchPhase::Started {
            self.open = true;
            self.latch = None;
        } else if !self.open {
            self.latch = None;
        }
        self.current = None;
        self.offers.clear();
    }

    pub(crate) fn offer(&mut self, offer: ScrollOffer) {
        self.offers.push(offer);
    }

    pub(crate) fn resolve(&mut self, delta: Point<Pixels>) {
        if self.latch.is_none() && (delta.x != Pixels::ZERO || delta.y != Pixels::ZERO) {
            self.latch = pick(self.offers.iter().rev(), delta);
        }
        self.current = self.latch;
        self.offers.clear();
    }

    pub(crate) fn take(&self, target: ScrollTargetId) -> Option<ScrollTake> {
        self.current
            .filter(|latch| latch.target == target)
            .map(|latch| latch.take)
    }

    pub(crate) fn end(&mut self, phase: TouchPhase, momentum_follows: bool) {
        self.current = None;
        if matches!(phase, TouchPhase::Ended | TouchPhase::Cancelled) && !momentum_follows {
            self.open = false;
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
    if let Some(offer) = along {
        let take = match offer.concurrent && offer.scrolls_x && offer.scrolls_y {
            true => ScrollTake::Both,
            false => ScrollTake::Along(axis),
        };
        return Some(Latch {
            target: offer.target,
            take,
        });
    }
    front_to_back
        .clone()
        .find(|offer| scrolls(offer, across) && !scrolls(offer, axis) && !offer.restrict_to_axis)
        .map(|offer| Latch {
            target: offer.target,
            take: ScrollTake::Across(across),
        })
}
