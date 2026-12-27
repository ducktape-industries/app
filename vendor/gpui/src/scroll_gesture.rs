//! Which scroller a scroll gesture moves, and along which axis: the window picks one when the
//! gesture's first movement arrives, so nested scrollers never share a movement, and keeps it. A
//! wheel's or a trackpad's gesture that runs it to its end goes on in the next one around it, and one
//! that goes up over a scroller something leads brings that into sight first.

use std::sync::atomic::{AtomicU64, Ordering};

use crate::{
    Along as _, Axis, Pixels, Point, ScrollDelta, ScrollEvent, ScrollSource, TouchPhase, point, px,
};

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
    /// Where its box begins in the window now ([`crate::Window::hitbox_bounds`]).
    pub top: Pixels,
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
    /// How far from its start it first rests ([`crate::ScrollHandle::set_first_rest`]).
    pub first_rest: Pixels,
    /// It takes a gesture up before a scroller inside it that stands at its start.
    pub grows: bool,
}

impl ScrollOffer {
    /// How much further than a finger's scroll goes it comes to rest, once the scroller has moved
    /// by `delta` and what glides on has moved it by `glide`.
    fn settles_by(&self, delta: Pixels, glide: Pixels) -> Pixels {
        let cents = |at: Pixels| (at * 100.).round() / 100.;
        let left_at = (-self.offset.y - delta).clamp(px(0.), self.max.y);
        let ends = cents((left_at - glide).clamp(px(0.), self.max.y));
        let rests = ends <= px(0.) || ends >= self.first_rest;
        match (rests, ends < self.first_rest / 2.) {
            (true, _) => px(0.),
            (false, true) => ends,
            (false, false) => ends - self.first_rest,
        }
    }
}

/// What a wheel or a trackpad that goes up over the scroller `target` brings into sight before it
/// moves that scroller ([`crate::Window::lead_scroll`]).
#[derive(Clone, Copy, Debug)]
pub(crate) struct ScrollLead {
    pub(crate) target: ScrollTargetId,
    /// How much of it, from its start on, is above what shows it.
    pub(crate) hidden: Pixels,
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
    pub(crate) fn offer(
        self,
        target: ScrollTargetId,
        top: Pixels,
        source: ScrollSource,
    ) -> Option<ScrollOffer> {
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
            top,
            scrolls_x: !upright,
            scrolls_y: upright,
            offset,
            max,
            restrict_to_axis: true,
            concurrent: false,
            pans: true,
            first_rest: px(0.),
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
    /// No more than this of a delta that goes up.
    UpTo(Pixels),
    /// What is left of a delta that goes up past this much of it.
    Past(Pixels),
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
            Self::UpTo(way) => point(Pixels::ZERO, delta.y.min(way)),
            Self::Past(way) => point(Pixels::ZERO, (delta.y - way).max(Pixels::ZERO)),
        }
    }

    /// The axis its scroller moves along for `delta`, and which way.
    fn moves(self, delta: Point<Pixels>) -> (Axis, Pixels) {
        match self {
            Self::Along(axis) | Self::Across(axis) => (axis, self.apply(delta).along(axis)),
            Self::Both => mostly(delta),
            Self::UpTo(_) | Self::Past(_) => (Axis::Vertical, self.apply(delta).y),
        }
    }

    /// `event` as its scroller takes it: the delta cut to the part it moves by. Where a line is
    /// parted, that is told in pixels, by its height.
    pub fn event(self, event: &ScrollEvent, line_height: Pixels) -> ScrollEvent {
        let delta = match (event.delta, self) {
            (delta, Self::UpTo(_) | Self::Past(_)) => {
                ScrollDelta::Pixels(self.apply(delta.pixel_delta(line_height)))
            }
            (ScrollDelta::Pixels(delta), _) => ScrollDelta::Pixels(self.apply(delta)),
            (ScrollDelta::Lines(lines), _) => {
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
    /// It has the gesture only until what leads the scroller under the pointer is in sight.
    lent: bool,
}

impl Latch {
    fn new(offer: &ScrollOffer, take: ScrollTake) -> Self {
        Self {
            target: offer.target,
            take,
            pans: offer.pans,
            lent: false,
        }
    }

    /// `offer` as a gesture that goes mostly along `axis` moves it.
    fn along(offer: &ScrollOffer, axis: Axis) -> Self {
        let take = match offer.concurrent && offer.scrolls_x && offer.scrolls_y {
            true => ScrollTake::Both,
            false => ScrollTake::Along(axis),
        };
        Self::new(offer, take)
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
    /// The latest movement moved a scroller either way.
    moved: bool,
    current: Option<Latch>,
    /// The event being dispatched is where the finger's gesture became its scroller's.
    begins: bool,
    offers: Vec<ScrollOffer>,
    leads: Vec<ScrollLead>,
    /// The scroller that takes the event being dispatched before `current` does, up to this much.
    first: Option<(ScrollTargetId, Pixels)>,
    /// How far leads were brought since the frame on screen, which says where they were in it.
    brought: Pixels,
    /// The offer of the scroller the event being dispatched moves, or, while no movement chose
    /// one, of the one in front that says where it rests.
    stands: Option<(ScrollOffer, Pixels)>,
    /// The one scroller it is for, when it was asked of that scroller and not made over it.
    meant: Option<ScrollTargetId>,
    /// The scroller it is for had room that way.
    reached: bool,
}

impl ScrollGesture {
    /// A gesture that moves `scroller` or nothing.
    pub(crate) fn meant_for(scroller: ScrollTargetId) -> Self {
        Self {
            meant: Some(scroller),
            ..Default::default()
        }
    }

    pub(crate) fn is_meant(&self) -> bool {
        self.meant.is_some()
    }

    /// Whether the scroller it was meant for had room that way.
    pub(crate) fn reached(&self) -> bool {
        self.reached
    }

    pub(crate) fn begin(&mut self, phase: TouchPhase) {
        if phase == TouchPhase::Started {
            self.open = true;
            self.glides = false;
            self.latch = None;
        } else if !self.open {
            self.latch = None;
        }
        self.current = None;
        self.first = None;
        self.begins = false;
        self.offers.clear();
        self.leads.clear();
    }

    /// The scroller the gesture is moving up or down.
    pub(crate) fn scrolls_vertically(&self) -> Option<ScrollTargetId> {
        self.latch
            .filter(|_| self.moved_vertically)
            .map(|latch| latch.target)
    }

    /// Whether what glides is something a finger can catch. A pan's glide moves nothing gpui knows
    /// of, and the glide of a scroller that is at its end, or that is no longer than its box, moves
    /// nothing: a finger that lands then lands on something at rest.
    pub(crate) fn can_be_caught(&self) -> bool {
        self.moved && !self.latch.is_some_and(|latch| latch.pans)
    }

    pub(crate) fn offer(&mut self, offer: ScrollOffer) {
        self.offers.push(offer);
    }

    pub(crate) fn lead(&mut self, lead: ScrollLead) {
        self.leads.push(lead);
    }

    /// Picks what the event being dispatched moves, with the pointer `down` the window.
    pub(crate) fn resolve(&mut self, delta: Point<Pixels>, down: Pixels, source: ScrollSource) {
        if delta.x != Pixels::ZERO || delta.y != Pixels::ZERO {
            let goes_on = source == ScrollSource::Pointer && self.meant.is_none();
            let brings = goes_on.then(|| self.brings(delta, down)).flatten();
            if let Some((latch, first)) = brings {
                (self.latch, self.first) = (Some(latch), first);
                self.brought += first.map_or(delta.y, |(_, way)| way);
            } else if delta.y > Pixels::ZERO {
                self.latch.take_if(|held| held.lent);
            }
            if let Some(held) = self.latch.filter(|_| goes_on) {
                self.latch = around(&self.offers, held, delta).or(self.latch);
            }
            if self.latch.is_none() {
                self.latch = match self.meant {
                    Some(scroller) => meant(&self.offers, scroller, delta),
                    None => pick(self.offers.iter().rev(), delta),
                };
                self.reached |= self.meant.is_some() && self.latch.is_some();
                self.begins = self.open && !self.glides;
            }
            let moved = |axis| {
                self.latch.is_some_and(|latch| {
                    let toward = latch.take.apply(delta).along(axis);
                    let mut offers = self.offers.iter();
                    offers
                        .any(|offer| offer.target == latch.target && has_room(offer, axis, toward))
                })
            };
            let (sideways, up_or_down) = (moved(Axis::Horizontal), moved(Axis::Vertical));
            (self.moved, self.moved_vertically) = (sideways | up_or_down, up_or_down);
        }
        self.current = self.latch;
        let mut front_to_back = self.offers.iter().rev();
        self.stands = match self.latch {
            Some(latch) => front_to_back
                .find(|offer| offer.target == latch.target)
                .map(|offer| (*offer, latch.take.apply(delta).y)),
            None => front_to_back
                .find(|offer| offer.first_rest > Pixels::ZERO)
                .map(|offer| (*offer, Pixels::ZERO)),
        };
        self.offers.clear();
    }

    /// Who has the gesture while it goes up over a scroller before what leads that one is in sight:
    /// the scroller around it, for the way that is left, and by an event that goes further the one
    /// inside for the rest. The way ends where the scroller would go from under the pointer, so of a
    /// lead too tall to stand over it whole the part next to it is brought.
    fn brings(
        &self,
        delta: Point<Pixels>,
        down: Pixels,
    ) -> Option<(Latch, Option<(ScrollTargetId, Pixels)>)> {
        let axis = match self.latch {
            Some(held) => held.take.moves(delta).0,
            None => mostly(delta).0,
        };
        if axis != Axis::Vertical || delta.y <= Pixels::ZERO {
            return None;
        }
        let moves = |offer: &&ScrollOffer| {
            !offer.pans && scrolls(offer, axis) && has_room(offer, axis, delta.y)
        };
        self.leads.iter().find_map(|lead| {
            let mut offers = self.offers.iter();
            let at = offers.position(|offer| offer.target == lead.target)?;
            let (around, led) = self.offers.split_at(at);
            let is_among_them = |held: Latch| led.iter().any(|offer| offer.target == held.target);
            let is_anothers = (self.latch).is_some_and(|held| !held.lent && !is_among_them(held));
            let way = lead.hidden.min(down - led[0].top) - self.brought;
            if is_anothers || way <= UNSEEN {
                return None;
            }
            let outer = around.iter().rev().find(moves)?;
            let inner = led.iter().rev().find(moves)?;
            let lent = Latch {
                lent: true,
                ..Latch::along(outer, axis)
            };
            Some(match delta.y <= way {
                true => (lent, None),
                false => (Latch::along(inner, axis), Some((outer.target, way))),
            })
        })
    }

    /// The window was drawn, whole or in parts, so its frame shows every lead where it was brought.
    pub(crate) fn is_shown(&mut self) {
        self.brought = Pixels::ZERO;
    }

    /// How much further than `glide`, what the finger left gliding, the scroll that ends with the
    /// event being dispatched comes to rest.
    pub(crate) fn settles_by(&self, glide: Point<Pixels>) -> Option<Pixels> {
        let (offer, delta) = self.stands?;
        let glide = match self.latch {
            Some(latch) => latch.take.apply(glide).y,
            None => Pixels::ZERO,
        };
        let by = offer.settles_by(delta, glide);
        (by != Pixels::ZERO).then_some(by)
    }

    pub(crate) fn take(&self, target: ScrollTargetId) -> Option<ScrollTake> {
        let held = self.current.filter(|latch| latch.target == target);
        match self.first {
            Some((first, way)) if first == target => Some(ScrollTake::UpTo(way)),
            Some((_, way)) => held.map(|_| ScrollTake::Past(way)),
            None => held.map(|latch| latch.take),
        }
    }

    /// `event` as the pan `target` hears it, when the gesture is its own: cut to its part of the
    /// delta, and `Started` where the finger's gesture became the pan's. The window's gesture can
    /// have started before, without moving: a finger that catches a glide starts one at rest.
    pub(crate) fn pan(
        &self,
        target: ScrollTargetId,
        event: &ScrollEvent,
        line_height: Pixels,
    ) -> Option<ScrollEvent> {
        let event = self.take(target)?.event(event, line_height);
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
        self.first = None;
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

/// Less room than this is none. Nobody sees it, and a scroller at its end can say it has some: it
/// adds its offset and its reach up apart, and each sum rounds by itself.
const UNSEEN: Pixels = px(0.5);

fn has_room(offer: &ScrollOffer, axis: Axis, toward: Pixels) -> bool {
    let scrolled = -offer.offset.along(axis);
    let left = offer.max.along(axis) - scrolled;
    (toward > Pixels::ZERO && scrolled > UNSEEN) || (toward < Pixels::ZERO && left > UNSEEN)
}

/// The axis `delta` mostly goes along, and which way.
fn mostly(delta: Point<Pixels>) -> (Axis, Pixels) {
    match delta.x.abs() > delta.y.abs() {
        true => (Axis::Horizontal, delta.x),
        false => (Axis::Vertical, delta.y),
    }
}

/// `scroller` along the axis of `delta`, where it has room for it.
fn meant(offers: &[ScrollOffer], scroller: ScrollTargetId, delta: Point<Pixels>) -> Option<Latch> {
    let (axis, toward) = mostly(delta);
    offers
        .iter()
        .find(|offer| offer.target == scroller && !offer.pans)
        .filter(|offer| scrolls(offer, axis) && has_room(offer, axis, toward))
        .map(|offer| Latch::new(offer, ScrollTake::Along(axis)))
}

/// Where a gesture goes on once the scroller it holds has no room left for `delta`: the next one
/// around it that moves the same way and has some.
fn around(offers: &[ScrollOffer], held: Latch, delta: Point<Pixels>) -> Option<Latch> {
    let (axis, toward) = held.take.moves(delta);
    let front_to_back = offers.iter().rev();
    let mut outward = front_to_back.skip_while(|offer| offer.target != held.target);
    outward
        .next()
        .filter(|holder| !holder.pans && !has_room(holder, axis, toward))?;
    let turned = matches!(held.take, ScrollTake::Across(_));
    outward
        .filter(|offer| !offer.pans && scrolls(offer, axis))
        .filter(|offer| !(turned && offer.restrict_to_axis))
        .find(|offer| has_room(offer, axis, toward))
        .map(|offer| match turned {
            true => Latch::new(offer, held.take),
            false => Latch::along(offer, axis),
        })
}

/// The first of them with room that way; with none, the first.
fn first_with_room<'a>(
    mut front_to_back: impl Iterator<Item = &'a ScrollOffer> + Clone,
    axis: Axis,
    toward: Pixels,
) -> Option<&'a ScrollOffer> {
    let mut with_room = front_to_back.clone();
    with_room
        .find(|offer| has_room(offer, axis, toward))
        .or_else(|| front_to_back.next())
}

fn pick<'a>(
    front_to_back: impl Iterator<Item = &'a ScrollOffer> + Clone,
    delta: Point<Pixels>,
) -> Option<Latch> {
    let (axis, toward) = mostly(delta);
    let across = axis.invert();
    let along = front_to_back.clone().filter(|offer| scrolls(offer, axis));
    let along = first_with_room(along, axis, toward);
    let goes_up = axis == Axis::Vertical && toward < Pixels::ZERO;
    let grown = along
        .filter(|inner| goes_up && inner.offset.y >= Pixels::ZERO)
        .and_then(|_| front_to_back.clone().find(|offer| offer.grows));
    let along = grown.or(along);
    if let Some(offer) = along {
        return Some(Latch::along(offer, axis));
    }
    let turned = front_to_back.filter(|offer| scrolls(offer, across) && !offer.restrict_to_axis);
    first_with_room(turned, across, toward)
        .map(|offer| Latch::new(offer, ScrollTake::Across(across)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn offer(scrolled: f32, first_rest: f32) -> ScrollOffer {
        ScrollOffer {
            target: ScrollTargetId::new(),
            top: px(0.),
            scrolls_x: false,
            scrolls_y: true,
            offset: point(px(0.), px(-scrolled)),
            max: point(px(0.), px(1000.)),
            restrict_to_axis: false,
            concurrent: false,
            pans: false,
            first_rest: px(first_rest),
            grows: false,
        }
    }

    fn settles_by(scrolled: f32, delta: f32, glide: f32) -> f32 {
        f32::from(offer(scrolled, 56.).settles_by(px(delta), px(glide)))
    }

    #[test]
    fn a_scroll_left_short_of_the_first_rest_goes_to_the_nearer_end() {
        assert_eq!(settles_by(20., 0., 0.), 20., "back to its start");
        assert_eq!(settles_by(40., 0., 0.), -16., "on to its first rest");
        assert_eq!(
            settles_by(40., 15., 0.),
            25.,
            "by where the last step left it"
        );
        assert_eq!(
            settles_by(300., 0., 270.),
            -26.,
            "by where its glide would end"
        );
    }

    #[test]
    fn a_scroll_that_ends_where_it_may_rest_goes_no_further() {
        for (scrolled, delta, glide) in [
            (0., 0., 0.),
            (56., 0., 0.),
            (55.999, 0., 0.),
            (300., 0., 0.),
            (30., 0., -500.),
            (30., 0., 500.),
        ] {
            assert_eq!(settles_by(scrolled, delta, glide), 0., "{scrolled} {glide}");
        }
        assert_eq!(offer(20., 0.).settles_by(px(0.), px(0.)), px(0.));
    }

    #[test]
    fn a_finger_that_caught_a_glide_and_never_moved_still_lets_it_settle() {
        let mut gesture = ScrollGesture::default();
        gesture.begin(TouchPhase::Started);
        gesture.offer(offer(20., 56.));
        gesture.resolve(Point::default(), px(0.), ScrollSource::Touch);
        gesture.end(TouchPhase::Started, false);
        gesture.begin(TouchPhase::Ended);
        gesture.offer(offer(20., 56.));
        gesture.resolve(Point::default(), px(0.), ScrollSource::Touch);
        assert_eq!(gesture.settles_by(Point::default()), Some(px(20.)));
    }

    #[test]
    fn a_gesture_beside_the_scroller_leaves_it_where_it_is() {
        let mut gesture = ScrollGesture::default();
        gesture.begin(TouchPhase::Started);
        gesture.offer(offer(20., 56.));
        let aside = ScrollOffer {
            scrolls_x: true,
            scrolls_y: false,
            max: point(px(100.), px(0.)),
            ..offer(0., 0.)
        };
        gesture.offer(aside);
        gesture.resolve(point(px(-10.), px(0.)), px(0.), ScrollSource::Touch);
        assert_eq!(gesture.settles_by(point(px(-40.), px(0.))), None);
    }
}
