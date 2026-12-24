//! One window's visits, in the order the person made them, across every seat in the window.
//! A place is bytes only its seat's view reads; the empty place is that view's root.
//! A stacked window shows one seat's one page at a time, so its last visit leaves to its root.
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq, Eq)]
struct Visit {
    seat: u64,
    shown: Shown,
}

/// What a visit's seat shows there.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Shown {
    /// The place the seat last named, or its root where it has named none.
    Standing,
    /// The place its view names next: a link was handed to it.
    Awaited,
    /// This place.
    Named(Arc<[u8]>),
}

#[derive(Debug, Default)]
pub struct History {
    visits: Vec<Visit>,
    places: BTreeMap<u64, Arc<[u8]>>,
    handed_behind: BTreeSet<u64>,
    stacked: bool,
}

/// How a seat came in front.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arrival {
    /// The person brought it forward: it shows the place it last named.
    Front,
    /// A route was handed to it, a link's or the one it was left at: its place is the one its view names next.
    Link,
}

impl Arrival {
    pub fn handed(a_route: bool) -> Self {
        match a_route {
            true => Arrival::Link,
            false => Arrival::Front,
        }
    }
}

/// Where Back would lead, before it is taken.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ahead {
    /// Nowhere: nothing is before this visit.
    Root,
    /// Another seat.
    Seat(u64),
    /// Another place of this seat, which stays in front.
    Place(u64),
    /// This seat's root, which stays in front.
    SeatRoot(u64),
}

/// Where Back leads.
#[derive(Debug, PartialEq, Eq)]
pub enum Return {
    /// Nothing is before this visit.
    Root,
    /// The seat comes in front, already showing the place of its visit.
    Focus(u64),
    /// The seat comes in front and its view shows this place again.
    Restore(u64, Vec<u8>),
}

impl History {
    pub fn stacked() -> Self {
        Self {
            stacked: true,
            ..Self::default()
        }
    }

    pub fn current(&self) -> Option<u64> {
        self.visits.last().map(|visit| visit.seat)
    }

    pub fn ahead(&self) -> Ahead {
        match self.visits.as_slice() {
            [] => Ahead::Root,
            [only] if self.leads_nowhere_from(only) => Ahead::Root,
            [only] => Ahead::SeatRoot(only.seat),
            [.., before, current] if before.seat == current.seat => {
                match self.stands_on_its_root(before) {
                    true => Ahead::SeatRoot(current.seat),
                    false => Ahead::Place(current.seat),
                }
            }
            [.., before, _] => Ahead::Seat(before.seat),
        }
    }

    pub fn seats(&self) -> impl DoubleEndedIterator<Item = u64> + '_ {
        self.visits.iter().map(|visit| visit.seat)
    }

    pub fn holds(&self, seat: u64) -> bool {
        self.visits.iter().any(|visit| visit.seat == seat)
    }

    pub fn leads_back(&self) -> bool {
        self.ahead() != Ahead::Root
    }

    pub fn hand_behind(&mut self, seat: u64) {
        self.handed_behind.insert(seat);
    }

    pub fn arrive(&mut self, seat: u64, arrival: Arrival) {
        if self.current() == Some(seat) {
            return;
        }
        let is_handed_a_route = self.handed_behind.remove(&seat) || arrival == Arrival::Link;
        let shown = match (is_handed_a_route, self.places.get(&seat)) {
            (true, _) => Shown::Awaited,
            (false, Some(place)) => Shown::Named(place.clone()),
            (false, None) => Shown::Standing,
        };
        self.visits.push(Visit { seat, shown });
    }

    pub fn visit(&mut self, seat: u64, place: Vec<u8>) {
        let place = Arc::<[u8]>::from(place);
        let stood = self.stands(seat, &place);
        if self.latest_visit_awaited(seat, &place) {
            return;
        }
        let Some(current) = self.visits.last_mut().filter(|at| at.seat == seat) else {
            return;
        };
        let from = match &current.shown {
            Shown::Awaited | Shown::Standing => stood.unwrap_or_else(root),
            Shown::Named(shown) => shown.clone(),
        };
        let moved = from != place;
        current.shown = Shown::Named(from);
        if moved {
            let shown = Shown::Named(place);
            self.visits.push(Visit { seat, shown });
        }
    }

    pub fn replace(&mut self, seat: u64, place: Vec<u8>) {
        let place = Arc::<[u8]>::from(place);
        self.stands(seat, &place);
        let is_behind = self.current() != Some(seat);
        let is_settled = self.latest_visit_awaited(seat, &place) || is_behind;
        if is_settled {
            return;
        }
        let named = Shown::Named(place);
        let top = self.visits.len() - 1;
        let earlier = self.visits[..top]
            .iter()
            .rev()
            .take_while(|visit| visit.seat == seat)
            .position(|visit| visit.shown == named);
        match earlier {
            Some(back) => self.visits.truncate(top - back),
            None => self.visits[top].shown = named,
        }
    }

    fn stands(&mut self, seat: u64, place: &Arc<[u8]>) -> Option<Arc<[u8]>> {
        self.handed_behind.remove(&seat);
        self.places.insert(seat, place.clone())
    }

    pub fn place_of(&self, seat: u64) -> Option<Vec<u8>> {
        self.places.get(&seat).map(|place| place.to_vec())
    }

    fn latest_visit_awaited(&mut self, seat: u64, place: &Arc<[u8]>) -> bool {
        let latest = self
            .visits
            .iter_mut()
            .rev()
            .find(|visit| visit.seat == seat);
        let Some(visit) = latest.filter(|visit| visit.shown == Shown::Awaited) else {
            return false;
        };
        visit.shown = Shown::Named(place.clone());
        true
    }

    pub fn before(&self, seat: u64) -> Option<bool> {
        let latest = self.visits.iter().rposition(|visit| visit.seat == seat);
        latest.map(|at| at > 0)
    }

    pub fn back(&mut self) -> Return {
        match (self.visits.len(), self.stacked) {
            (0, _) | (1, false) => Return::Root,
            (1, true) => self.leave_the_last(),
            _ => self.return_to_the_visit_before(),
        }
    }

    pub fn back_asked(&mut self) -> Return {
        let last = self.visits.last();
        let rooted = last.is_none_or(|visit| self.stands_on_its_root(visit));
        match (self.visits.len(), self.stacked || !rooted) {
            (1, true) => self.leave_the_last(),
            _ => self.back(),
        }
    }

    fn leads_nowhere_from(&self, only: &Visit) -> bool {
        !self.stacked || self.stands_on_its_root(only)
    }

    fn stands_on_its_root(&self, visit: &Visit) -> bool {
        let place = match &visit.shown {
            Shown::Standing => self.places.get(&visit.seat),
            Shown::Awaited => None,
            Shown::Named(place) => Some(place),
        };
        place.is_none_or(|place| place.is_empty())
    }

    fn return_to_the_visit_before(&mut self) -> Return {
        self.visits.pop();
        let Some(target) = self.visits.last() else {
            return Return::Root;
        };
        let Shown::Named(place) = &target.shown else {
            return Return::Focus(target.seat);
        };
        if self.places.get(&target.seat) == Some(place) {
            return Return::Focus(target.seat);
        }
        self.places.insert(target.seat, place.clone());
        Return::Restore(target.seat, place.to_vec())
    }

    fn leave_the_last(&mut self) -> Return {
        let Some(left) = self.visits.pop() else {
            return Return::Root;
        };
        if self.stands_on_its_root(&left) {
            return Return::Root;
        }
        let seat = left.seat;
        self.places.insert(seat, root());
        let shown = Shown::Named(root());
        self.visits.push(Visit { seat, shown });
        Return::Restore(seat, Vec::new())
    }

    pub fn remove(&mut self, seat: u64) {
        self.retain(|kept| kept != seat);
    }

    pub fn retain(&mut self, keep: impl Fn(u64) -> bool) {
        self.places.retain(|seat, _| keep(*seat));
        self.handed_behind.retain(|seat| keep(*seat));
        self.visits.retain(|visit| keep(visit.seat));
        self.visits.dedup();
    }

    pub fn leave(&mut self) -> Vec<u64> {
        std::mem::take(&mut self.visits)
            .into_iter()
            .map(|visit| visit.seat)
            .collect()
    }
}

fn root() -> Arc<[u8]> {
    Arc::from([])
}

#[cfg(test)]
mod tests;
