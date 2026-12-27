//! How a desk is shared: one place that takes all of it, or places side by side and one above the other
//! that take it without a gap and without covering each other. A place holds the panes opened there, by
//! instance, in the order their tabs stand, and shows one of them (`Place`). `Layout` keeps the panes and
//! which has the keys; this keeps only where each stands, so a change of the tree is a change of nothing else.

use super::{Frame, MIDDLE, MIN_HEIGHT, Side};

/// The line between two places, which belongs to neither.
pub(crate) const LINE: f32 = 1.;

/// How narrow each pane may be, by instance: a place is never narrower than what it shows.
pub(crate) type Widths<'a> = &'a dyn Fn(u64) -> f32;

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) enum Axis {
    Across,
    Down,
}

impl Axis {
    fn other(self) -> Axis {
        match self {
            Axis::Across => Axis::Down,
            Axis::Down => Axis::Across,
        }
    }
}

impl Side {
    pub(crate) const EVERY: [Side; 4] = [Side::Left, Side::Right, Side::Top, Side::Bottom];

    pub(crate) fn axis(self) -> Axis {
        match self {
            Side::Left | Side::Right => Axis::Across,
            Side::Top | Side::Bottom => Axis::Down,
        }
    }

    pub(crate) fn name(self) -> &'static str {
        match self {
            Side::Left => "left",
            Side::Right => "right",
            Side::Top => "top",
            Side::Bottom => "bottom",
        }
    }

    pub(super) fn leads(self) -> bool {
        matches!(self, Side::Left | Side::Top)
    }
}

/// The panes opened in one place, in the order their tabs stand, and which of them it shows. On disk it is
/// the panes alone, which an app that kept the one shown last reads too: `KeptDesk::shown` says which is.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(from = "Vec<u64>", into = "Vec<u64>")]
pub(crate) struct Place {
    held: Vec<u64>,
    shown: usize,
}

impl From<Vec<u64>> for Place {
    fn from(held: Vec<u64>) -> Self {
        let shown = held.len().saturating_sub(1);
        Self { held, shown }
    }
}

impl From<Place> for Vec<u64> {
    fn from(place: Place) -> Self {
        place.held
    }
}

impl Place {
    pub(crate) fn held(&self) -> &[u64] {
        &self.held
    }

    pub(crate) fn holds(&self, instance: u64) -> bool {
        self.held.contains(&instance)
    }

    pub(crate) fn shown(&self) -> Option<u64> {
        self.held.get(self.shown).copied()
    }

    /// The one it shows of those that are `there`: the nearest before it where it is not, else after it.
    pub(crate) fn shown_of(&self, there: impl Fn(u64) -> bool) -> Option<u64> {
        let (upto, after) = self.held.split_at((self.shown + 1).min(self.held.len()));
        let mut nearest = upto.iter().rev().chain(after).copied();
        nearest.find(|&instance| there(instance))
    }

    fn turn_to(&mut self, instance: u64) {
        let at = self.held.iter().position(|&held| held == instance);
        self.shown = at.unwrap_or(self.shown);
    }

    fn put_next(&mut self, instance: u64) {
        self.put_at((self.shown + 1).min(self.held.len()), instance);
    }

    fn put_at(&mut self, nth: usize, instance: u64) {
        self.held.insert(nth, instance);
        self.shown = nth;
    }

    /// Only those it `keeps`: where the one it showed is not among them, it shows the one before it, else after.
    fn keep(&mut self, keeps: &mut impl FnMut(u64) -> bool) {
        let kept: Vec<bool> = self.held.iter().map(|&held| keeps(held)).collect();
        let upto_shown = kept.iter().take(self.shown + 1).filter(|kept| **kept);
        self.shown = upto_shown.count().saturating_sub(1);
        let mut kept = kept.into_iter();
        self.held.retain(|_| kept.next().unwrap_or(false));
    }

    fn take(&mut self, instance: u64) {
        self.keep(&mut |held| held != instance);
    }
}

/// `Shared` holds two parts or more, their shares adding to one, and no part shared along its own axis.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) enum Split {
    Place(Place),
    Shared(Axis, Vec<(f32, Split)>),
}

/// The line between two parts of a shared place: `at` is where it is drawn, `axis` the way it moves.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Line {
    pub(crate) axis: Axis,
    pub(crate) at: Frame,
}

/// Where a line is held: the parts of its place, and which of them it stands after.
struct AtLine<'a> {
    axis: Axis,
    parts: &'a mut Vec<(f32, Split)>,
    nth: usize,
    within: Frame,
}

impl Default for Split {
    fn default() -> Self {
        Split::Place(Place::default())
    }
}

impl Frame {
    fn long(&self, axis: Axis) -> f32 {
        match axis {
            Axis::Across => self.w,
            Axis::Down => self.h,
        }
    }

    pub(super) fn start(&self, axis: Axis) -> f32 {
        match axis {
            Axis::Across => self.x,
            Axis::Down => self.y,
        }
    }

    fn end(&self, axis: Axis) -> f32 {
        self.start(axis) + self.long(axis)
    }

    /// `other` stands against that side of it, only the line between them.
    pub(super) fn meets(&self, side: Side, other: &Frame) -> bool {
        let (axis, along) = (side.axis(), side.axis().other());
        let (before, after) = match side.leads() {
            true => (other, self),
            false => (self, other),
        };
        let apart = (after.start(axis) - before.end(axis)).abs();
        let shared =
            self.end(along).min(other.end(along)) - self.start(along).max(other.start(along));
        (apart < 2. * LINE) & (shared > 0.)
    }

    fn part(&self, axis: Axis, from: f32, to: f32) -> Frame {
        match axis {
            Axis::Across => Frame {
                x: self.x + from,
                w: to - from,
                ..*self
            },
            Axis::Down => Frame {
                y: self.y + from,
                h: to - from,
                ..*self
            },
        }
    }

    /// What is seen of it under `over` of the desk's top, from the corner of what is seen of the desk: its
    /// foot is where it was.
    pub(crate) fn under(&self, over: f32) -> Frame {
        let foot = self.y + self.h - over;
        let y = (self.y - over).max(0.);
        Frame {
            y,
            h: (foot - y).max(0.),
            ..*self
        }
    }

    /// A pane's strip, and what of the pane lies under it.
    pub(crate) fn strip_and_body(&self) -> (Frame, Frame) {
        let strip = super::STRIP.min(self.h);
        let part = |from, to| self.part(Axis::Down, from, to);
        (part(0., strip), part(strip, self.h))
    }

    /// The side of it `point` is nearest, among those there is room at; none near its middle.
    pub(crate) fn side_at(&self, point: (f32, f32), room: impl Fn(Side) -> bool) -> Option<Side> {
        let across = 2. * (point.0 - self.x) / self.w - 1.;
        let down = 2. * (point.1 - self.y) / self.h - 1.;
        let sides = [
            (across, Side::Left, Side::Right),
            (down, Side::Top, Side::Bottom),
        ];
        let sides = sides.map(|(off, before, after)| match off < 0. {
            true => (-off, before),
            false => (off, after),
        });
        let near = sides
            .into_iter()
            .filter(|&(off, side)| off >= MIDDLE && room(side));
        near.max_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, side)| side)
    }

    pub(crate) fn nearest_to(&self, (x, y): (f32, f32)) -> (f32, f32) {
        let within = |at: f32, from: f32, long: f32| at.min(from + long - 1.).max(from);
        (within(x, self.x, self.w), within(y, self.y, self.h))
    }

    /// With the lines beside it, as far as `within` goes.
    pub(crate) fn with_its_lines(&self, within: Frame) -> Frame {
        let (x, y) = ((self.x - LINE).max(within.x), (self.y - LINE).max(within.y));
        let right = (self.x + self.w + LINE).min(within.x + within.w);
        let bottom = (self.y + self.h + LINE).min(within.y + within.h);
        Frame {
            x,
            y,
            w: right - x,
            h: bottom - y,
        }
    }

    /// `margin` in from its edges, and `deep` of it from `side` where one is named.
    pub(crate) fn inset(&self, side: Option<Side>, margin: f32, deep: f32) -> Frame {
        let inner = Frame {
            x: self.x + margin,
            y: self.y + margin,
            w: (self.w - 2. * margin).max(0.),
            h: (self.h - 2. * margin).max(0.),
        };
        let Some(side) = side else {
            return inner;
        };
        let long = inner.long(side.axis());
        let reach = (self.long(side.axis()) * deep).min(long);
        match side.leads() {
            true => inner.part(side.axis(), 0., reach),
            false => inner.part(side.axis(), long - reach, long),
        }
    }

    pub(crate) fn holds(&self, at: (f32, f32)) -> bool {
        (self.x..self.x + self.w).contains(&at.0) & (self.y..self.y + self.h).contains(&at.1)
    }
}

fn whole(parts: Vec<(f32, Split)>) -> Vec<(f32, Split)> {
    let sum: f32 = parts.iter().map(|(share, _)| share).sum();
    let even = 1. / parts.len() as f32;
    let shared = |share: f32| match sum > 0. {
        true => share / sum,
        false => even,
    };
    parts
        .into_iter()
        .map(|(share, part)| (shared(share), part))
        .collect()
}

/// How long each part is: its share of `free`, and where that is less than it needs, what it needs, the
/// others sharing the rest. Where there is not room for what they all need, each has its share.
fn lengths(parts: &[(f32, Split)], axis: Axis, free: f32, widths: Widths) -> Vec<f32> {
    let shares: Vec<f32> = parts.iter().map(|(share, _)| *share).collect();
    let needs: Vec<f32> = parts
        .iter()
        .map(|(_, part)| part.least(axis, widths))
        .collect();
    let mut lengths: Vec<f32> = shares.iter().map(|share| free * share).collect();
    let mut held = vec![false; parts.len()];
    let has_room = needs.iter().sum::<f32>() <= free;
    if !has_room {
        return lengths;
    }
    loop {
        let short = |&nth: &usize| !held[nth] & (lengths[nth] < needs[nth]);
        let short: Vec<usize> = (0..parts.len()).filter(short).collect();
        if short.is_empty() {
            return lengths;
        }
        for nth in short {
            (held[nth], lengths[nth]) = (true, needs[nth]);
        }
        let of = |all: &[f32], is_held: bool| -> f32 {
            let those = all.iter().zip(&held).filter(|(_, held)| **held == is_held);
            those.map(|(one, _)| one).sum()
        };
        let (rest, shared) = (free - of(&needs, true), of(&shares, false));
        for nth in (0..parts.len()).filter(|&nth| !held[nth]) {
            lengths[nth] = rest * shares[nth] / shared;
        }
    }
}

/// Where each part begins and ends along `long`, whole pixels, a line between each two.
fn spans(parts: &[(f32, Split)], axis: Axis, long: f32, widths: Widths) -> Vec<(f32, f32)> {
    let lines = LINE * (parts.len() - 1) as f32;
    let free = (long - lines).max(0.);
    let mut before = 0_f32;
    let mut spans = Vec::with_capacity(parts.len());
    for (nth, length) in lengths(parts, axis, free, widths).into_iter().enumerate() {
        let passed = LINE * nth as f32;
        let from = before.round() + passed;
        before += length;
        spans.push((from, before.round() + passed));
    }
    spans
}

impl Split {
    pub(crate) fn place(&self, instance: u64) -> Option<&Place> {
        match self {
            Split::Place(place) => Some(place).filter(|place| place.holds(instance)),
            Split::Shared(_, parts) => parts.iter().find_map(|(_, part)| part.place(instance)),
        }
    }

    /// Its places in reading order: from the left, and from the top.
    pub(crate) fn places(&self) -> Vec<&Place> {
        match self {
            Split::Place(place) => vec![place],
            Split::Shared(_, parts) => parts.iter().flat_map(|(_, part)| part.places()).collect(),
        }
    }

    pub(crate) fn is_shared(&self) -> bool {
        matches!(self, Split::Shared(..))
    }

    fn place_mut(&mut self, instance: u64) -> Option<&mut Place> {
        match self {
            Split::Place(place) => Some(place).filter(|place| place.holds(instance)),
            Split::Shared(_, parts) => {
                let mut parts = parts.iter_mut();
                parts.find_map(|(_, part)| part.place_mut(instance))
            }
        }
    }

    fn first(&mut self) -> &mut Place {
        match self {
            Split::Place(place) => place,
            Split::Shared(_, parts) => parts[0].1.first(),
        }
    }

    /// Only what shows of it: each place with the one pane `shown` says, a place that shows none left out
    /// and its room given to the others.
    pub(crate) fn seen(&self, shown: &impl Fn(&Place) -> Option<u64>) -> Option<Split> {
        match self {
            Split::Place(place) => shown(place).map(Split::one),
            Split::Shared(axis, parts) => {
                let seen = |(share, part): &(f32, Split)| Some((*share, part.seen(shown)?));
                Self::shared(*axis, parts.iter().filter_map(seen).collect())
            }
        }
    }

    pub(crate) fn one(instance: u64) -> Split {
        Split::Place(vec![instance].into())
    }

    fn shared(axis: Axis, parts: Vec<(f32, Split)>) -> Option<Split> {
        let mut flat = Vec::with_capacity(parts.len());
        for (share, part) in parts {
            match part {
                Split::Shared(along, inner) if along == axis => {
                    flat.extend(inner.into_iter().map(|(of, part)| (share * of, part)));
                }
                part => flat.push((share, part)),
            }
        }
        match flat.len() {
            0 => None,
            1 => flat.pop().map(|(_, part)| part),
            _ => Some(Split::Shared(axis, whole(flat))),
        }
    }

    /// The least it can be along `axis` with every place in it still wide and high enough to be used.
    fn least(&self, axis: Axis, widths: Widths) -> f32 {
        let (along, parts) = match (self, axis) {
            (Split::Place(place), Axis::Across) => return place.shown().map_or(0., widths),
            (Split::Place(_), Axis::Down) => return MIN_HEIGHT,
            (Split::Shared(along, parts), _) => (*along, parts),
        };
        let needs = parts.iter().map(|(_, part)| part.least(axis, widths));
        match along == axis {
            true => needs.sum::<f32>() + LINE * (parts.len() - 1) as f32,
            false => needs.fold(0., f32::max),
        }
    }

    /// Every place it shows is wide and high enough to be used.
    pub(crate) fn fits(&self, within: Frame, widths: Widths) -> bool {
        let needs = |axis| self.least(axis, widths) <= within.long(axis);
        needs(Axis::Across) & needs(Axis::Down)
    }

    pub(crate) fn frames(&self, within: Frame, widths: Widths) -> Vec<(u64, Frame)> {
        match self {
            Split::Place(place) => place
                .shown()
                .map(|shown| (shown, within))
                .into_iter()
                .collect(),
            Split::Shared(axis, parts) => spans(parts, *axis, within.long(*axis), widths)
                .into_iter()
                .zip(parts)
                .flat_map(|((from, to), (_, part))| {
                    part.frames(within.part(*axis, from, to), widths)
                })
                .collect(),
        }
    }

    /// Its lines, each a part's own before the ones inside it: `move_line` and `even_out` name one by its place here.
    pub(crate) fn lines(&self, within: Frame, widths: Widths) -> Vec<Line> {
        let Split::Shared(axis, parts) = self else {
            return Vec::new();
        };
        let spans = spans(parts, *axis, within.long(*axis), widths);
        let own = spans[..spans.len() - 1].iter().map(|&(_, to)| Line {
            axis: *axis,
            at: within.part(*axis, to, to + LINE),
        });
        let inside = spans
            .iter()
            .zip(parts)
            .flat_map(|(&(from, to), (_, part))| part.lines(within.part(*axis, from, to), widths));
        own.chain(inside).collect()
    }

    fn line_count(&self) -> usize {
        match self {
            Split::Place(_) => 0,
            Split::Shared(_, parts) => {
                let inside = parts.iter().map(|(_, part)| part.line_count());
                parts.len() - 1 + inside.sum::<usize>()
            }
        }
    }

    /// The line of the place `instance` stands in that moves along `axis`, by its place in `lines`: the one
    /// after it, or the one before it where it is the last of its row.
    pub(crate) fn line_of(&self, instance: u64, axis: Axis) -> Option<usize> {
        let Split::Shared(along, parts) = self else {
            return None;
        };
        let own = parts.len() - 1;
        let at = (parts.iter()).position(|(_, part)| part.place(instance).is_some())?;
        let before = parts[..at].iter().map(|(_, part)| part.line_count());
        let inside = parts[at].1.line_of(instance, axis);
        let inside = inside.map(|line| own + before.sum::<usize>() + line);
        inside.or_else(|| (*along == axis).then(|| at.min(own - 1)))
    }

    fn at_line(&mut self, within: Frame, line: &mut usize, widths: Widths) -> Option<AtLine<'_>> {
        let Split::Shared(axis, parts) = self else {
            return None;
        };
        let own = parts.len() - 1;
        if *line < own {
            return Some(AtLine {
                axis: *axis,
                parts,
                nth: *line,
                within,
            });
        }
        *line -= own;
        let spans = spans(parts, *axis, within.long(*axis), widths);
        for ((from, to), (_, part)) in spans.into_iter().zip(parts) {
            let found = part.at_line(within.part(*axis, from, to), line, widths);
            if found.is_some() {
                return found;
            }
        }
        None
    }

    /// The `line`th line taken to `at` along the way it moves, as far as the parts beside it go. What a
    /// person moves is what they see, so each part's share is first made what it has now.
    pub(crate) fn move_line(&mut self, within: Frame, mut line: usize, at: f32, widths: Widths) {
        let Some(held) = self.at_line(within, &mut line, widths) else {
            return;
        };
        let AtLine {
            axis,
            parts,
            nth,
            within,
        } = held;
        let spans = spans(parts, axis, within.long(axis), widths);
        let (from, to) = (spans[nth].0, spans[nth + 1].1);
        let least = |part: usize| parts[part].1.least(axis, widths);
        let (low, high) = (from + least(nth), to - LINE - least(nth + 1));
        if low > high {
            return;
        }
        let free: f32 = spans.iter().map(|(from, to)| to - from).sum();
        for ((share, _), (from, to)) in parts.iter_mut().zip(&spans) {
            *share = (to - from) / free;
        }
        let at = (at - within.start(axis)).clamp(low, high);
        let both = parts[nth].0 + parts[nth + 1].0;
        let first = both * (at - from) / (to - from - LINE);
        parts[nth].0 = first;
        parts[nth + 1].0 = both - first;
    }

    /// Every part along the `line`th line's way given the same share.
    pub(crate) fn even_out(&mut self, within: Frame, mut line: usize, widths: Widths) {
        if let Some(held) = self.at_line(within, &mut line, widths) {
            let even = 1. / held.parts.len() as f32;
            held.parts.iter_mut().for_each(|(share, _)| *share = even);
        }
    }

    /// `instance` shown in the place `at` stands in, next to what it showed; in the first where `at` stands in none.
    pub(crate) fn put_next(&mut self, at: Option<u64>, instance: u64) {
        self.place_or_first(at).put_next(instance);
    }

    /// `instance` shown where `tab` stands in the row of them all: `tab` and those between the two go one
    /// toward where `instance` was, which is a tab of the place `tab` stands in from then on.
    pub(crate) fn put_in_place_of(&mut self, tab: u64, instance: u64) {
        let row: Vec<&[u64]> = self.places().into_iter().map(Place::held).collect();
        let row = row.concat();
        let nth = |one| row.iter().position(|&held| held == one);
        let (Some(from), Some(to)) = (nth(instance), nth(tab)) else {
            return;
        };
        self.take(instance);
        let place = self.place_or_first(Some(tab));
        let at = place.held.iter().position(|&held| held == tab);
        let at = at.map_or(0, |at| at + usize::from(from < to));
        place.put_at(at, instance);
    }

    /// `instance` after all the others in the place `at` stands in, which shows what it showed.
    pub(crate) fn put_last(&mut self, at: Option<u64>, instance: u64) {
        self.place_or_first(at).held.push(instance);
    }

    fn place_or_first(&mut self, at: Option<u64>) -> &mut Place {
        match at.filter(|&at| self.place(at).is_some()) {
            Some(at) => self.place_mut(at).expect("the place just found"),
            None => self.first(),
        }
    }

    /// `instance` shown in its place, every pane where it stands.
    pub(crate) fn turn_to(&mut self, instance: u64) {
        if let Some(place) = self.place_mut(instance) {
            place.turn_to(instance);
        }
    }

    pub(crate) fn rename(&mut self, was: u64, now: u64) {
        if let Some(place) = self.place_mut(was) {
            (place.held.iter_mut())
                .filter(|held| **held == was)
                .for_each(|held| *held = now);
        }
    }

    /// The place `at` stands in halved, the half at `side` a place of its own for `instance`.
    pub(crate) fn halve(&mut self, at: u64, side: Side, instance: u64) {
        let halved = std::mem::take(self).halved(at, side, instance);
        *self = halved;
    }

    fn halved(self, at: u64, side: Side, instance: u64) -> Split {
        match self {
            Split::Place(there) if there.holds(at) => {
                let new = (0.5, Split::one(instance));
                let old = (0.5, Split::Place(there));
                let parts = match side.leads() {
                    true => vec![new, old],
                    false => vec![old, new],
                };
                Split::Shared(side.axis(), parts)
            }
            Split::Place(there) => Split::Place(there),
            Split::Shared(axis, parts) => {
                let parts = parts
                    .into_iter()
                    .map(|(share, part)| (share, part.halved(at, side, instance)))
                    .collect();
                Split::shared(axis, parts).unwrap_or_default()
            }
        }
    }

    /// `instance` gone from it; a place left with none is gone too, its room its neighbour's.
    pub(crate) fn take(&mut self, instance: u64) {
        if let Some(place) = self.place_mut(instance) {
            place.take(instance);
            let is_left_empty = place.held.is_empty();
            if is_left_empty {
                *self = std::mem::take(self).without_empty().unwrap_or_default();
            }
        }
    }

    fn without_empty(self) -> Option<Split> {
        let (axis, parts) = match self {
            Split::Place(place) => {
                return (!place.held.is_empty()).then_some(Split::Place(place));
            }
            Split::Shared(axis, parts) => (axis, parts),
        };
        let mut left: Vec<(f32, Split)> = Vec::with_capacity(parts.len());
        let mut room = 0.;
        for (share, part) in parts {
            match (part.without_empty(), left.last_mut()) {
                (Some(part), _) => left.push((share + std::mem::take(&mut room), part)),
                (None, Some(before)) => before.0 += share,
                (None, None) => room += share,
            }
        }
        Split::shared(axis, left)
    }

    /// All of that side of the desk is the place `instance` stands in.
    pub(crate) fn is_at_the_edge(&self, side: Side, instance: u64) -> bool {
        let Split::Shared(axis, parts) = self else {
            return false;
        };
        let edge = match side.leads() {
            true => parts.first(),
            false => parts.last(),
        };
        let place = edge.and_then(|(_, part)| match part {
            Split::Place(place) => Some(place),
            Split::Shared(..) => None,
        });
        place.is_some_and(|place| place.holds(instance)) & (*axis == side.axis())
    }

    /// `instance` in a place of its own at the desk's `side`, as large as each of the parts it stands among.
    pub(crate) fn at_the_edge(&mut self, side: Side, instance: u64) {
        let new = Split::one(instance);
        let rest = std::mem::take(self);
        let axis = side.axis();
        let mut parts = match rest {
            Split::Shared(along, parts) if along == axis => parts,
            rest => vec![(1., rest)],
        };
        let even = 1. / parts.len() as f32;
        match side.leads() {
            true => parts.insert(0, (even, new)),
            false => parts.push((even, new)),
        }
        *self = Split::Shared(axis, whole(parts));
    }

    /// One place again, its panes in the order they stood, `shown` the one it shows.
    pub(crate) fn join(&mut self, shown: u64) {
        let held: Vec<&[u64]> = self.places().into_iter().map(Place::held).collect();
        let mut one = Place::from(held.concat());
        one.turn_to(shown);
        *self = Split::Place(one);
    }

    /// It holds each of `panes` once and nothing else: what a file said is made so.
    pub(crate) fn of(mut self, panes: &[u64]) -> Split {
        let mut seen = std::collections::BTreeSet::new();
        self.keep(&mut |instance| panes.contains(&instance) && seen.insert(instance));
        let mut kept = self.without_empty().unwrap_or_default();
        let missing = panes.iter().filter(|&instance| !seen.contains(instance));
        kept.first().held.extend(missing);
        kept
    }

    fn keep(&mut self, keeps: &mut impl FnMut(u64) -> bool) {
        match self {
            Split::Place(place) => place.keep(keeps),
            Split::Shared(_, parts) => parts.iter_mut().for_each(|(share, part)| {
                *share = share.max(0.);
                part.keep(keeps);
            }),
        }
    }

    pub(crate) fn map(&self, named: &impl Fn(u64) -> Option<u64>) -> Split {
        match self {
            Split::Place(place) => {
                let mut place = place.clone();
                place.keep(&mut |instance| named(instance).is_some());
                let held = place.held.into_iter().filter_map(named).collect();
                Split::Place(Place { held, ..place })
            }
            Split::Shared(axis, parts) => {
                let mapped = parts.iter().map(|(share, part)| (*share, part.map(named)));
                Split::Shared(*axis, mapped.collect())
            }
        }
    }
}
