//! One window's visits, in the order the person made them, across every seat in the window.
//! A place is bytes only its seat's view reads; the empty place is that view's root.
//! A stacked window shows one seat's one page at a time, so its last visit leaves to its root.
use std::collections::BTreeMap;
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
    stacked: bool,
}

/// How a seat came in front.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arrival {
    /// The person brought it forward: it shows the place it last named.
    Front,
    /// A link was handed to it: its place is the one its view names next.
    Link,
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

    pub fn arrive(&mut self, seat: u64, arrival: Arrival) {
        if self.current() == Some(seat) {
            return;
        }
        let shown = match (arrival, self.places.get(&seat)) {
            (Arrival::Link, _) => Shown::Awaited,
            (Arrival::Front, Some(place)) => Shown::Named(place.clone()),
            (Arrival::Front, None) => Shown::Standing,
        };
        self.visits.push(Visit { seat, shown });
    }

    pub fn visit(&mut self, seat: u64, place: Vec<u8>) {
        let place = Arc::<[u8]>::from(place);
        let stood = self.places.insert(seat, place.clone());
        let Some(current) = self.visits.last_mut().filter(|at| at.seat == seat) else {
            return;
        };
        let from = match &current.shown {
            Shown::Awaited => place.clone(),
            Shown::Standing => stood.unwrap_or_else(root),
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
        self.places.insert(seat, place.clone());
        if self.current() != Some(seat) {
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
        self.visits.retain(|visit| keep(visit.seat));
        self.visits.dedup();
    }

    pub fn leave(&mut self) -> Vec<u64> {
        self.places.clear();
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
