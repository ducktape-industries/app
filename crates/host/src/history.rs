//! One window's visits, in the order the person made them, across every seat in the window.
//! A place is bytes only its seat's view reads; the empty place is that view's root.
//! What is stepped back from lies ahead, and Forward leads there until the person goes somewhere new.
//! A stacked window shows one seat's one page at a time, over the screen it was opened from. A link followed on
//! that screen (`Arrival::Followed`) is the first visit, and Back from it returns there. Come there any other way,
//! by its program's icon or by a link from outside the app, the first visit is left by its seat's root.
//! Each screen stands in it once, where the person last came to it (`has_each_screen_once`), so Back never shows the
//! same one twice. A screen is a page of a program, whichever of its seats shows it.
//! Where a window shows several seats, in places beside each other and as tabs, Back and Forward walk
//! the visits of the seat the person is in (`stand_in`): going to another seat is no visit, and what
//! is done in one leaves what lies ahead in the others.
//! A browser's tab has a Back and a Forward of its own, which leave the app where they lead nowhere in it. So they
//! walk every visit here (`back_in_window`), on from a seat with nothing before it to the one the person was in
//! before. The tab keeps a list beside this one, which mirrors how many visits there are each way (`steps`) and holds
//! nothing else (`contract::TabHistory`), and `kept` is what a tab loaded again takes its visits up from.
use crate::runtime::AuthoredPath;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

/// A visit still drawn is one the window stepped away from while its seat's view shows it yet: where
/// it stood is told as the view leaves it. One the person `arrived` in was led to by a link or an icon,
/// and not by a step its view took from the visit before. One its view `stepped_out_of` was closed for the one before it,
/// the page that holds it or the very page its link turned out to lead to, and nobody went back from it.
#[derive(Clone, Debug, PartialEq)]
struct Visit {
    seat: u64,
    shown: Shown,
    stood: Stood,
    is_still_drawn: bool,
    followed: bool,
    arrived: bool,
    stepped_out_of: bool,
}

/// What a stacked window shows in a visit: a page of a program, by the first of its seats, or what a seat has yet to
/// name.
type Screen = (u64, Option<Arc<[u8]>>);

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stood(pub HashMap<AuthoredPath, At>);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum At {
    Offset { x: f32, y: f32 },
    Row { index: usize, within: f32 },
    End,
}

impl Visit {
    fn new(seat: u64, shown: Shown) -> Self {
        Self {
            seat,
            shown,
            stood: Stood::default(),
            is_still_drawn: false,
            followed: false,
            arrived: false,
            stepped_out_of: false,
        }
    }

    fn is_where(&self, other: &Self) -> bool {
        (self.seat, &self.shown) == (other.seat, &other.shown)
    }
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

/// The visit Back returns to is the last but one of `visits`, the one Forward leads to the last of
/// `forward`.
#[derive(Debug, Default)]
pub struct History {
    visits: Vec<Visit>,
    forward: Vec<Visit>,
    places: BTreeMap<u64, Arc<[u8]>>,
    programs: BTreeMap<u64, &'static str>,
    handed_behind: BTreeSet<u64>,
    /// The seat in front was handed a link's route: the next place its view goes on to is where that leads.
    handed_in_front: Option<u64>,
    stacked: bool,
    /// Whether the first visit is a link followed on the screen a stacked window stands over.
    is_from_beneath: bool,
    /// The seat the person is in, whose visits stand last in both lists; none where Back goes from
    /// seat to seat.
    stands_in: Option<u64>,
}

/// How many screens of the window stand behind the one on screen, for a tab's Back, and ahead of it, for its Forward.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Steps {
    pub back: usize,
    pub forward: usize,
}

/// The visits nearest the one on screen, as many each way as a tab's list has entries for.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Kept {
    behind: Vec<KeptVisit>,
    ahead: Vec<KeptVisit>,
}

/// A visit whose place is unknown stands where its seat is handed next.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct KeptVisit {
    seat: u64,
    place: Option<Vec<u8>>,
}

impl Steps {
    /// What a tab's list has entries for: a browser keeps 50 in all, and drops the oldest past them.
    pub const IN_A_TAB: Self = Self {
        back: 32,
        forward: 16,
    };
}

impl Kept {
    /// The seats of these visits, one for each.
    pub fn seats(&self) -> impl Iterator<Item = u64> + '_ {
        let visits = self.behind.iter().chain(&self.ahead);
        visits.map(|visit| visit.seat)
    }

    /// The same visits with each seat as `named` calls it: those of a seat it has no name for are left out.
    pub fn renamed(&self, named: impl Fn(u64) -> Option<u64>) -> Self {
        let renamed = |visits: &[KeptVisit]| {
            let visits = visits.iter().filter_map(|visit| {
                Some(KeptVisit {
                    seat: named(visit.seat)?,
                    place: visit.place.clone(),
                })
            });
            visits.collect()
        };
        Self {
            behind: renamed(&self.behind),
            ahead: renamed(&self.ahead),
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum Way {
    Back,
    Forward,
}

/// How a seat came in front.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arrival {
    /// The person brought it forward: it shows the place it last named.
    Front,
    /// A route was handed to it, a link's or the one it was left at: its place is the one its view names next.
    Link,
    /// A link's route, as `Link`, and the person followed it on the screen before this one.
    Followed,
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

/// Where Back or Forward leads.
#[derive(Debug, PartialEq, Eq)]
pub enum Return {
    /// Nowhere: nothing is before this visit, or ahead of it.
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

    /// `seat` is one of `program`'s. A stacked window is told it of each of its seats.
    pub fn shows(&mut self, seat: u64, program: &'static str) {
        self.programs.insert(seat, program);
    }

    pub fn stand_in(&mut self, seat: u64) {
        for visits in [&mut self.visits, &mut self.forward] {
            visits.sort_by_key(|visit| visit.seat == seat);
        }
        self.stands_in = Some(seat);
    }

    fn is_here(&self, visit: &Visit) -> bool {
        self.stands_in.is_none_or(|seat| visit.seat == seat)
    }

    fn walked(&self) -> &[Visit] {
        let elsewhere = self.visits.iter().rposition(|visit| !self.is_here(visit));
        &self.visits[elsewhere.map_or(0, |at| at + 1)..]
    }

    pub fn current(&self) -> Option<u64> {
        self.walked().last().map(|visit| visit.seat)
    }

    pub fn ahead(&self) -> Ahead {
        self.ahead_over(&self.walked().iter().collect::<Vec<_>>())
    }

    fn ahead_over(&self, visits: &[&Visit]) -> Ahead {
        match visits {
            [] => Ahead::Root,
            [only] if self.has_its_root_beneath(only) => Ahead::SeatRoot(only.seat),
            [_] => Ahead::Root,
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

    pub fn steps(&self) -> Steps {
        let visits = self.visits.len();
        Steps {
            back: match self.stacked {
                true => visits + usize::from(self.has_a_root_beneath()),
                false => visits.saturating_sub(1),
            },
            forward: self.forward.len(),
        }
    }

    pub fn kept(&self) -> Kept {
        let kept = |visit: &Visit| KeptVisit {
            seat: visit.seat,
            place: match &visit.shown {
                Shown::Standing => self.place_of(visit.seat),
                Shown::Awaited => None,
                Shown::Named(place) => Some(place.to_vec()),
            },
        };
        let Steps { back, forward } = Steps::IN_A_TAB;
        let behind = self.visits.len().saturating_sub(back + 1);
        let ahead = self.forward.len().saturating_sub(forward);
        Kept {
            behind: self.visits[behind..].iter().map(kept).collect(),
            ahead: self.forward[ahead..].iter().map(kept).collect(),
        }
    }

    /// `kept` stands before whatever has been visited since. The seat it ended on shows what it is handed.
    pub fn take_up(&mut self, kept: &Kept) {
        let visit = |kept: &KeptVisit| {
            let place = kept.place.as_deref().map(Arc::from);
            let mut visit = Visit::new(kept.seat, place.map_or(Shown::Standing, Shown::Named));
            visit.arrived = true;
            visit
        };
        let since = std::mem::take(&mut self.visits);
        self.visits = kept.behind.iter().map(visit).collect();
        if let Some(last) = self.visits.last_mut() {
            last.shown = match self.handed_behind.remove(&last.seat) {
                true => Shown::Awaited,
                false => Shown::Standing,
            };
        }
        if since.is_empty() {
            self.forward = kept.ahead.iter().map(visit).collect();
        }
        self.visits.extend(since);
        self.has_each_screen_once();
    }

    pub fn leads_back_in(&self, seat: u64) -> bool {
        self.ahead_over(&self.visits_of(seat)) != Ahead::Root
    }

    fn visits_of(&self, seat: u64) -> Vec<&Visit> {
        let visits = self.visits.iter();
        visits.filter(|visit| visit.seat == seat).collect()
    }

    /// Whether Back from the first visit returns to the screen a stacked window stands over, and not to its seat's root.
    pub fn is_from_beneath(&self) -> bool {
        self.stacked && self.is_from_beneath
    }

    /// The first visit of those taken up came as it did before: a link followed `from_beneath`, or not.
    pub fn began(&mut self, from_beneath: bool) {
        self.is_from_beneath = from_beneath;
    }

    pub fn hand_behind(&mut self, seat: u64) {
        self.handed_behind.insert(seat);
    }

    pub fn arrive(&mut self, seat: u64, arrival: Arrival) {
        let is_in_front = self.current() == Some(seat);
        self.handed_in_front = (is_in_front && arrival != Arrival::Front).then_some(seat);
        if is_in_front {
            return;
        }
        if self.visits.is_empty() {
            self.is_from_beneath = arrival == Arrival::Followed;
        }
        let is_handed_behind = self.handed_behind.remove(&seat);
        let shown = match (is_handed_behind, arrival, self.places.get(&seat)) {
            (true, _, _) => Shown::Awaited,
            (false, Arrival::Link | Arrival::Followed, _) => {
                self.stays_where_it_stood(seat);
                Shown::Awaited
            }
            (false, Arrival::Front, Some(place)) => Shown::Named(place.clone()),
            (false, Arrival::Front, None) => Shown::Standing,
        };
        let mut visit = Visit::new(seat, shown);
        visit.followed = arrival == Arrival::Followed;
        visit.arrived = true;
        self.goes_somewhere_new(visit);
        self.has_each_screen_once();
    }

    /// `seat` goes on from where it stands, so the visits that were to show it there keep that place.
    fn stays_where_it_stood(&mut self, seat: u64) {
        let stood = self.places.get(&seat).cloned().unwrap_or_else(root);
        let every = self.visits.iter_mut().chain(&mut self.forward);
        let standing = every.filter(|visit| visit.seat == seat && visit.shown == Shown::Standing);
        for visit in standing {
            visit.shown = Shown::Named(stood.clone());
        }
    }

    fn goes_somewhere_new(&mut self, visit: Visit) {
        let elsewhere = self.forward.iter().rposition(|ahead| !self.is_here(ahead));
        self.forward.truncate(elsewhere.map_or(0, |at| at + 1));
        self.visits.push(visit);
    }

    pub fn left_at(&mut self, seat: u64, stood: Stood) {
        let still_drawn = (self.visits.iter_mut().chain(&mut self.forward))
            .find(|visit| visit.seat == seat && visit.is_still_drawn);
        if let Some(visit) = still_drawn {
            visit.is_still_drawn = false;
            visit.stood = stood;
            return;
        }
        let shows = |visit: &&mut Visit| visit.seat == seat && visit.shown != Shown::Awaited;
        if let Some(visit) = self.visits.iter_mut().rev().find(shows) {
            visit.stood = stood;
        }
    }

    pub fn stood(&self) -> Stood {
        let current = self.visits.last();
        current.map_or_else(Stood::default, |visit| visit.stood.clone())
    }

    pub fn visit(&mut self, seat: u64, place: Vec<u8>) {
        let place = Arc::<[u8]>::from(place);
        let arrived = self.handed_in_front.take_if(|handed| *handed == seat);
        let is_awaited = self.latest_visit_awaited(seat, &place);
        let is_in_front = self.visits.last().is_some_and(|last| last.seat == seat);
        let goes_on = is_in_front && !is_awaited;
        if goes_on {
            self.stays_where_it_stood(seat);
        }
        self.stands(seat, &place);
        let mut visit = Visit::new(seat, Shown::Named(place));
        visit.arrived = arrived.is_some();
        let stands_there = self.visits.last().is_some_and(|last| last.is_where(&visit));
        if goes_on && !stands_there {
            self.goes_somewhere_new(visit);
        }
        self.has_each_screen_once();
    }

    pub fn replace(&mut self, seat: u64, place: Vec<u8>) -> Option<Stood> {
        let place = Arc::<[u8]>::from(place);
        self.stands(seat, &place);
        let is_behind = self.current() != Some(seat);
        let is_settled = self.latest_visit_awaited(seat, &place) || is_behind;
        let stood = match is_settled {
            true => None,
            false => self.stands_instead(seat, place),
        };
        self.has_each_screen_once();
        stood
    }

    fn stands_instead(&mut self, seat: u64, place: Arc<[u8]>) -> Option<Stood> {
        let is_the_root = place.is_empty();
        let named = Shown::Named(place);
        let is_shown = self.visits.last().is_some_and(|visit| visit.shown == named);
        if is_shown {
            return None;
        }
        let is_the_first = self.visits.len() == 1;
        if is_the_root && is_the_first && self.has_a_root_beneath() {
            self.lay_the_root_beneath_the_last();
        }
        let top = self.visits.len() - 1;
        let earlier = self.visits[..top]
            .iter()
            .rev()
            .take_while(|visit| visit.seat == seat)
            .position(|visit| visit.shown == named);
        let Some(back) = earlier.filter(|back| self.came_by_its_own_steps_from(top - back)) else {
            self.visits[top].shown = named;
            return None;
        };
        for mut left in self.visits.split_off(top - back).into_iter().rev() {
            left.stepped_out_of = true;
            self.lies_ahead(left);
        }
        Some(self.stood())
    }

    /// Whether the person came from the visit at `at` to the one in front by their view's own steps. Where a link led
    /// them on since, what it was pressed on is no part of what closes on a phone as they step up.
    fn came_by_its_own_steps_from(&self, at: usize) -> bool {
        let since = &self.visits[at + 1..];
        !self.stacked || !since.iter().any(|visit| visit.arrived)
    }

    fn lies_ahead(&mut self, mut left: Visit) {
        let stands_at = self.places.get(&left.seat);
        if let (Shown::Standing, Some(place)) = (&left.shown, stands_at) {
            left.shown = Shown::Named(place.clone());
        }
        self.forward.push(left);
    }

    fn stands(&mut self, seat: u64, place: &Arc<[u8]>) -> Option<Arc<[u8]>> {
        self.handed_behind.remove(&seat);
        self.places.insert(seat, place.clone())
    }

    pub fn place_of(&self, seat: u64) -> Option<Vec<u8>> {
        self.places.get(&seat).map(|place| place.to_vec())
    }

    fn latest_visit_awaited(&mut self, seat: u64, place: &Arc<[u8]>) -> bool {
        let is_behind = self.current() != Some(seat);
        let is_its_own = |visit: &&mut Visit| visit.seat == seat;
        let latest = self.visits.iter_mut().rev().find(is_its_own);
        let ahead = (self.forward.iter_mut().find(is_its_own)).filter(|_| is_behind);
        let awaited = (latest.into_iter().chain(ahead)).find(|it| it.shown == Shown::Awaited);
        let Some(visit) = awaited else {
            return false;
        };
        visit.shown = Shown::Named(place.clone());
        true
    }

    pub fn followed_to(&self, seat: u64) -> bool {
        self.walked()
            .last()
            .is_some_and(|visit| visit.seat == seat && visit.followed)
    }

    pub fn before(&self, seat: u64) -> Option<bool> {
        let latest = self.visits.iter().rposition(|visit| visit.seat == seat);
        latest.map(|at| at > 0 || self.is_from_beneath() || self.was_led_back_to(seat))
    }

    /// Whether the person went back to `seat` in a stacked window from a page of its program a link had led them on
    /// to. That page may be one its view would leave this one by, so Back is the window's. One the view stepped out of
    /// to come here is none of those.
    fn was_led_back_to(&self, seat: u64) -> bool {
        let program = self.first_seat_like(seat);
        let is_its_own = |visit: &Visit| self.first_seat_like(visit.seat) == program;
        let was_gone_back_from = |visit: &Visit| visit.arrived && !visit.stepped_out_of;
        let led_on = |visit: &Visit| is_its_own(visit) && was_gone_back_from(visit);
        self.stacked && self.forward.iter().any(led_on)
    }

    pub fn before_in(&self, seat: u64) -> bool {
        self.visits_of(seat).len() > 1
    }

    pub fn back(&mut self) -> Return {
        match (self.walked().len(), self.stacked) {
            (0, _) | (1, false) => Return::Root,
            (1, true) => self.leave_the_last(),
            _ => self.return_to_the_visit_before(),
        }
    }

    pub fn forward(&mut self) -> Return {
        let leads_on = self.forward.last().is_some_and(|next| self.is_here(next));
        if !leads_on {
            return Return::Root;
        }
        self.visits.extend(self.forward.pop());
        self.stand_at_the_last(Way::Forward)
    }

    pub fn back_in_window(&mut self) -> Return {
        self.in_window(Self::back)
    }

    pub fn forward_in_window(&mut self) -> Return {
        self.in_window(Self::forward)
    }

    fn in_window(&mut self, step: impl FnOnce(&mut Self) -> Return) -> Return {
        let stands_in = self.stands_in.take();
        let led = step(self);
        self.stands_in = stands_in;
        led
    }

    pub fn back_asked(&mut self) -> Return {
        let last = self.walked().last();
        let rooted = last.is_none_or(|visit| self.stands_on_its_root(visit));
        match (self.walked().len(), self.stacked || !rooted) {
            (1, true) => self.leave_the_last(),
            _ => self.back(),
        }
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
        if let Some(left) = self.visits.pop() {
            self.lies_ahead(left);
        }
        self.stand_at_the_last(Way::Back)
    }

    fn stand_at_the_last(&mut self, way: Way) -> Return {
        let Some(target) = self.visits.last() else {
            return Return::Root;
        };
        let seat = target.seat;
        let Shown::Named(place) = target.shown.clone() else {
            return Return::Focus(seat);
        };
        if self.places.get(&seat) == Some(&place) {
            return Return::Focus(seat);
        }
        self.stands(seat, &place);
        self.leaves_drawn(seat, way);
        Return::Restore(seat, place.to_vec())
    }

    fn leaves_drawn(&mut self, seat: u64, way: Way) {
        let is_its_own = |visit: &Visit| visit.seat == seat;
        let mut every = self.visits.iter().chain(&self.forward);
        if every.any(|visit| is_its_own(visit) && visit.is_still_drawn) {
            return;
        }
        let nearest = match way {
            Way::Back => self.forward.iter_mut().rev().find(|it| is_its_own(it)),
            Way::Forward => (self.visits.iter_mut().rev().skip(1)).find(|it| is_its_own(it)),
        };
        if let Some(visit) = nearest {
            visit.is_still_drawn = true;
        }
    }

    fn leave_the_last(&mut self) -> Return {
        let goes_to_its_root = self.visits.last().is_some_and(|last| match self.stacked {
            true => self.has_its_root_beneath(last),
            false => !self.stands_on_its_root(last),
        });
        if goes_to_its_root {
            self.lay_the_root_beneath_the_last();
            return self.return_to_the_visit_before();
        }
        if let Some(left) = self.visits.pop() {
            self.lies_ahead(left);
        }
        Return::Root
    }

    fn has_a_root_beneath(&self) -> bool {
        (self.visits.first()).is_some_and(|first| self.has_its_root_beneath(first))
    }

    /// Whether the `first` visit of a stacked window has its seat's root beneath it, which it leaves by though nobody
    /// was there yet.
    fn has_its_root_beneath(&self, first: &Visit) -> bool {
        let its_root = (self.first_seat_like(first.seat), Some(root()));
        let mut every = self.visits.iter().chain(&self.forward);
        let is_shown_already = every.any(|visit| self.screen_of(visit) == its_root);
        let leaves_by_it = self.stacked && !self.is_from_beneath && !is_shown_already;
        leaves_by_it && !self.stands_on_its_root(first)
    }

    /// A screen come to again is where the person is now, and no longer where they were before: each stands once, where
    /// it was come to last, and none that stands here lies ahead. Where that takes the first visit from under others, the
    /// window is left as it was to be: by the root beneath that visit, or to what it stood over. With no other screen
    /// here it is the first visit still, which its view leaves by the pages over its root.
    fn has_each_screen_once(&mut self) {
        if !self.stacked {
            return;
        }
        let screens: Vec<Screen> = (self.visits.iter())
            .map(|visit| self.screen_of(visit))
            .collect();
        let comes_again = |at: usize| screens[at + 1..].contains(&screens[at]);
        let others_stand_here = screens.iter().any(|screen| *screen != screens[0]);
        let goes = (self.visits.first()).filter(|_| comes_again(0) && others_stand_here);
        let beneath = (goes.filter(|first| self.has_its_root_beneath(first)))
            .map(|first| Visit::new(first.seat, Shown::Named(root())));
        self.is_from_beneath |= goes.is_some() && beneath.is_none();
        let visits = std::mem::take(&mut self.visits).into_iter().enumerate();
        let once = visits.filter(|(at, _)| !comes_again(*at));
        let once = once.map(|(_, visit)| visit);
        self.visits = beneath.into_iter().chain(once).collect();
        let mut forward = std::mem::take(&mut self.forward);
        forward.retain(|ahead| !screens.contains(&self.screen_of(ahead)));
        self.forward = forward;
    }

    fn screen_of(&self, visit: &Visit) -> Screen {
        let place = match &visit.shown {
            Shown::Awaited => return (visit.seat, None),
            Shown::Standing => self.places.get(&visit.seat).cloned(),
            Shown::Named(place) => Some(place.clone()),
        };
        let place = place.unwrap_or_else(root);
        (self.first_seat_like(visit.seat), Some(place))
    }

    fn first_seat_like(&self, seat: u64) -> u64 {
        let program = self.programs.get(&seat);
        let mut alike = (self.programs.iter()).filter(|(_, other)| Some(*other) == program);
        alike.next().map_or(seat, |(first, _)| *first)
    }

    fn lay_the_root_beneath_the_last(&mut self) {
        if let Some(last) = self.visits.pop() {
            self.visits
                .extend([Visit::new(last.seat, Shown::Named(root())), last]);
        }
    }

    pub fn remove(&mut self, seat: u64) {
        self.retain(|kept| kept != seat);
    }

    pub fn retain(&mut self, keep: impl Fn(u64) -> bool) {
        self.places.retain(|seat, _| keep(*seat));
        self.programs.retain(|seat, _| keep(*seat));
        self.handed_behind.retain(|seat| keep(*seat));
        for visits in [&mut self.visits, &mut self.forward] {
            visits.retain(|visit| keep(visit.seat));
            visits.dedup_by(|next, visit| next.is_where(visit));
        }
        let current = self.visits.last();
        let is_here = |next: &mut Visit| current.is_some_and(|visit| visit.is_where(next));
        self.forward.pop_if(is_here);
    }

    /// The person went somewhere new that is no visit of these.
    pub fn forget_ahead(&mut self) {
        self.forward.clear();
    }

    pub fn leave(&mut self) -> Vec<u64> {
        self.forward.clear();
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
