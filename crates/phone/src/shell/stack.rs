//! Where the person is (wasm-mobile SPEC §7.1), and what they have open:
//! one of the tab roots (the main view, on its places, while the view of the
//! program in the `sidebar` role names places, else Home; then Notifications
//! and Account), the programs pushed over it, and every program opened since, each in its
//! one seat, kept warm where it was left. Tabs show on the roots only; a
//! pushed program fills the screen.
//!
//! It lives as long as the process, not the window.

use ducktape_host::history::{Ahead, Arrival, History, Kept as Visits, Return, Steps, Stood};
use ducktape_host::render::Uncovers;
use ducktape_host::runtime::{Place, intern};
use rt::time::Instant;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// A tab root.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tab {
    /// The network's programs.
    #[default]
    #[serde(alias = "open")]
    Home,
    /// The view that lists the notices this phone holds.
    Notifications,
    /// Who is reading, the way to the account, this phone, the network
    /// and the appearance.
    Account,
    /// The view of the program in the `sidebar` role, on its places.
    Main,
}

/// A program opened, in its one seat.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Opened {
    /// The program.
    pub program: &'static str,
    /// Its seat's layout instance.
    pub instance: u64,
    /// When it last left the screen in this run; `None` while it is on the
    /// stack, and for a program listed from the last launch until it is.
    pub left: Option<Instant>,
    /// Whether its seat is made: a program kept from the last launch is
    /// listed unseated until it is pushed.
    pub seated: bool,
}

/// What the stack was on a network, as `phone.json` keeps it across
/// launches: no seat, no time, no view's state.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Kept {
    /// The tab root under everything pushed.
    pub tab: Tab,
    /// The programs pushed over it, the bottom first.
    pub pushed: Vec<String>,
    /// Whether the first of them was opened by a link followed on the screen they stand over. The shell's own pages
    /// are not kept, so Back from it returns to the tab's root.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub from_the_root: bool,
    /// Every program open, the latest first.
    pub open: Vec<KeptOpen>,
    /// The view in the `sidebar` role, and the place it showed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub main: Option<KeptOpen>,
    /// The visits of a browser's tab, each of the program at its place in
    /// `open`: a tab loaded again takes them up, and no other app keeps them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub visits: Option<Visits>,
}

/// A program open, as kept.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeptOpen {
    /// The program.
    pub program: String,
    /// The route its view last showed, if it named one.
    pub showing: Option<String>,
}

/// What Back did.
#[derive(Debug, PartialEq, Eq)]
pub enum Popped {
    /// Nothing: Home was already showing.
    Nothing,
    /// The screen changed and no view has a place to show again.
    Screen,
    /// The view of `program` in this seat shows this place again.
    Place(&'static str, u64, Vec<u8>),
    /// The main view, of this program in this seat, shows its place at this route again.
    MainPlace(&'static str, u64, String),
}

/// A root Back left for the one before it.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Root {
    Tab(Tab),
    /// The main view's place at this route.
    MainPlace(String),
}

#[derive(Debug)]
struct Main {
    program: &'static str,
    instance: u64,
    places: Vec<Place>,
    showing: Option<String>,
}

/// `program` in `slot`, in a new seat where another view had it: whether it moved.
fn seat(
    slot: &mut Option<(&'static str, u64)>,
    program: Option<&'static str>,
    next: &mut u64,
) -> bool {
    if slot.map(|(seated, _)| seated) == program {
        return false;
    }
    *slot = program.map(|program| (program, *next));
    *next += 1;
    true
}

/// The stack.
#[derive(Debug)]
pub struct Stack {
    tab: Tab,
    /// The roots Back left, the last one last, until the person goes elsewhere.
    roots_ahead: Vec<Root>,
    history: History,
    open: Vec<Opened>,
    in_a_live_room: Vec<u64>,
    goes_on: Vec<u64>,
    next: u64,
    showing: BTreeMap<&'static str, String>,
    main: Option<Main>,
    main_left: Option<KeptOpen>,
    /// The view the Notifications tab shows, and its seat.
    notices: Option<(&'static str, u64)>,
    card: Option<(&'static str, u64)>,
    /// The view that stays over every screen, and its seat.
    over_all: Option<(&'static str, u64)>,
}

impl Default for Stack {
    fn default() -> Self {
        Self {
            tab: Tab::default(),
            roots_ahead: Vec::new(),
            history: History::stacked(),
            open: Vec::new(),
            in_a_live_room: Vec::new(),
            goes_on: Vec::new(),
            next: 1,
            showing: BTreeMap::new(),
            main: None,
            main_left: None,
            notices: None,
            card: None,
            over_all: None,
        }
    }
}

impl Stack {
    /// The tab root under everything pushed.
    pub fn tab(&self) -> Tab {
        let bar = self.bar();
        match bar.contains(&self.tab) {
            true => self.tab,
            false => self.first(),
        }
    }

    pub(crate) fn first(&self) -> Tab {
        self.bar()[0]
    }

    pub(crate) fn bar(&self) -> Vec<Tab> {
        match self.docks_main() {
            true => vec![Tab::Main, Tab::Notifications, Tab::Account],
            false => vec![Tab::Home, Tab::Notifications, Tab::Account],
        }
    }

    pub(crate) fn docks_main(&self) -> bool {
        !self.places().is_empty()
    }

    pub(crate) fn places(&self) -> &[Place] {
        self.main
            .as_ref()
            .map_or(&[], |main| main.places.as_slice())
    }

    pub(crate) fn place(&self) -> Option<&str> {
        self.main.as_ref()?.showing.as_deref()
    }

    pub(crate) fn set_places(&mut self, places: Vec<Place>) -> bool {
        let Some(main) = &mut self.main else {
            return false;
        };
        let moved = main.places != places;
        main.places = places;
        moved
    }

    pub(crate) fn beside(&self, tab: Tab, right: bool) -> Option<Tab> {
        let bar = self.bar();
        let at = bar.iter().position(|on| *on == tab)?;
        let at = match right {
            true => at + 1,
            false => at.checked_sub(1)?,
        };
        bar.get(at).copied()
    }

    pub(crate) fn main(&self) -> Option<(&'static str, u64)> {
        (self.main.as_ref()).map(|main| (main.program, main.instance))
    }

    pub(crate) fn seat_main(
        &mut self,
        program: Option<&'static str>,
    ) -> Option<(&'static str, u64)> {
        let kept = self.main.take_if(|main| Some(main.program) == program);
        self.main = kept.or_else(|| {
            let instance = self.next;
            program.map(|program| {
                self.next += 1;
                Main {
                    program,
                    instance,
                    places: Vec::new(),
                    showing: None,
                }
            })
        });
        self.main()
    }

    pub(crate) fn notices(&self) -> Option<(&'static str, u64)> {
        self.notices
    }

    /// Whether the seat moved.
    pub(crate) fn seat_notices(&mut self, program: Option<&'static str>) -> bool {
        seat(&mut self.notices, program, &mut self.next)
    }

    pub(crate) fn at_the_root_of(&self, tab: Tab) -> Option<(&'static str, u64)> {
        match tab {
            Tab::Main => self.main(),
            Tab::Notifications => self.notices(),
            Tab::Home | Tab::Account => None,
        }
    }

    pub(crate) fn over_all(&self) -> Option<(&'static str, u64)> {
        self.over_all
    }

    /// Whether the seat moved.
    pub(crate) fn seat_over_all(&mut self, program: Option<&'static str>) -> bool {
        seat(&mut self.over_all, program, &mut self.next)
    }

    pub(crate) fn main_wakes(&mut self) -> Option<(&'static str, u64, String)> {
        let main = self.main.as_mut()?;
        let left = (self.main_left).take_if(|left| left.program == main.program)?;
        main.showing = left.showing.clone();
        Some((main.program, main.instance, left.showing?))
    }

    /// The program on top, `None` at a tab root.
    pub fn top(&self) -> Option<&'static str> {
        self.top_seat().map(|(program, _)| program)
    }

    /// The seat on top, `None` at a tab root.
    pub fn top_instance(&self) -> Option<u64> {
        self.history.current()
    }

    /// The program on top and its seat.
    pub fn top_seat(&self) -> Option<(&'static str, u64)> {
        let instance = self.top_instance()?;
        Some((self.program_of(instance)?, instance))
    }

    /// The program under the top one and its seat, when Back leads to another seat.
    pub fn under_seat(&self) -> Option<(&'static str, u64)> {
        let Ahead::Seat(instance) = self.history.ahead() else {
            return None;
        };
        Some((self.program_of(instance)?, instance))
    }

    /// How many screens Back and Forward have to go here, the tabs' roots among them.
    pub(crate) fn steps(&self) -> Steps {
        let Steps { back, forward } = self.history.steps();
        let to_the_first_tab = usize::from(self.tab() != self.first());
        let to_the_first_place = usize::from(self.first_place().is_some());
        Steps {
            back: back + to_the_first_tab + to_the_first_place,
            forward: forward + self.roots_ahead.len(),
        }
    }

    /// The route of the main view's first place, while it shows another of them.
    fn first_place(&self) -> Option<&str> {
        let (first, others) = self.places().split_first()?;
        let shown = self.place()?;
        let is_on_another = others.iter().any(|place| place.route == shown);
        is_on_another.then_some(first.route.as_str())
    }

    /// Whether seat `instance` is on top in the visit a followed link opened it in.
    pub fn followed_to(&self, instance: u64) -> bool {
        self.history.followed_to(instance)
    }

    /// Whether a visit stands before the one seat `instance` shows, `None` for a seat with none.
    pub fn before(&self, instance: u64) -> Option<bool> {
        self.history.before(instance)
    }

    /// What Back shows in the seat on top, when it leads to another place of that seat.
    pub fn uncovers_within_its_seat(&self) -> Option<Uncovers> {
        match self.history.ahead() {
            Ahead::Place(_) => Some(Uncovers::Unseen),
            Ahead::SeatRoot(_) => Some(Uncovers::Root),
            Ahead::Root | Ahead::Seat(_) => None,
        }
    }

    /// The view in seat `instance` shows `place` now.
    pub fn visit(&mut self, instance: u64, place: Vec<u8>) {
        self.history.visit(instance, place);
    }

    /// The place the view in seat `instance` showed is gone, and `place` stands in its visit.
    pub fn replace(&mut self, instance: u64, place: Vec<u8>) -> Option<Stood> {
        self.history.replace(instance, place)
    }

    pub(crate) fn left_at(&mut self, instance: u64, stood: Stood) {
        self.history.left_at(instance, stood);
    }

    pub(crate) fn stood(&self) -> Stood {
        self.history.stood()
    }

    fn program_of(&self, instance: u64) -> Option<&'static str> {
        self.open
            .iter()
            .find(|opened| opened.instance == instance)
            .map(|opened| opened.program)
    }

    /// The program under the top one, `None` when the top one is on a root.
    pub fn under(&self) -> Option<&'static str> {
        self.under_seat().map(|(program, _)| program)
    }

    /// Every program opened, the latest first.
    pub fn open(&self) -> &[Opened] {
        &self.open
    }

    /// The seat instance of `program`, if it is open.
    pub fn instance(&self, program: &str) -> Option<u64> {
        self.open
            .iter()
            .find(|opened| opened.program == program)
            .map(|opened| opened.instance)
    }

    /// Moves to `tab`'s root. Only a root shows the tabs, so nothing is
    /// pushed when one is picked.
    pub fn pick(&mut self, tab: Tab, now: Instant) {
        self.tab = tab;
        self.roots_ahead.clear();
        self.leave_all(now);
    }

    pub(crate) fn told_who_is_in_a_live_room(&mut self, seats: Vec<u64>) {
        self.in_a_live_room = seats;
    }

    pub(crate) fn told_what_goes_on(&mut self, seats: Vec<u64>) {
        self.goes_on = seats;
    }

    /// `program` on top, in its seat (a new one the first time, the one it
    /// was left in after): a program already on top is not pushed twice.
    /// Its seat instance.
    pub fn push(&mut self, program: &'static str) -> u64 {
        self.push_as(program, Arrival::Front)
    }

    /// `program` on top as `push` puts it, by the way it came there.
    pub fn push_as(&mut self, program: &'static str, arrival: Arrival) -> u64 {
        self.roots_ahead.clear();
        self.settle();
        let its_seat = |opened: &Opened| opened.program == program;
        let instance = match (self.live_seat(program)).or(self.open.iter().position(its_seat)) {
            Some(at) => self.bring_forward(at),
            None => self.seat_new(program),
        };
        self.history.arrive(instance, arrival);
        instance
    }

    /// A new seat of `program` on top, over whatever seat it has already; its seat in a live room if
    /// it has one, which a second one would take the call from.
    pub fn push_new(&mut self, program: &'static str, arrival: Arrival) -> u64 {
        self.roots_ahead.clear();
        self.settle();
        let instance = match self.live_seat(program) {
            Some(at) => self.bring_forward(at),
            None => self.seat_new(program),
        };
        self.history.arrive(instance, arrival);
        instance
    }

    pub(crate) fn push_seat(&mut self, instance: u64, arrival: Arrival) {
        let its_seat = |opened: &Opened| opened.instance == instance;
        if self.open.iter().any(its_seat) {
            self.roots_ahead.clear();
            self.settle();
        }
        if let Some(at) = self.open.iter().position(its_seat) {
            self.bring_forward(at);
            self.history.arrive(instance, arrival);
        }
    }

    fn live_seat(&self, program: &str) -> Option<usize> {
        (self.open.iter()).position(|opened| {
            opened.program == program && self.in_a_live_room.contains(&opened.instance)
        })
    }

    fn bring_forward(&mut self, at: usize) -> u64 {
        let mut opened = self.open.remove(at);
        opened.left = None;
        opened.seated = true;
        self.open.insert(0, opened);
        opened.instance
    }

    pub(crate) fn card(&self) -> Option<(&'static str, u64)> {
        self.card
    }

    /// A transient seat: never a page, a step back or a seat to bring back on launch.
    pub(crate) fn open_card(&mut self, program: &'static str) -> Option<u64> {
        if self.live_seat(program).is_some() {
            return None;
        }
        let instance = self.next;
        self.next += 1;
        self.card = Some((program, instance));
        Some(instance)
    }

    pub(crate) fn close_card(&mut self) {
        self.card = None;
    }

    fn seat_new(&mut self, program: &'static str) -> u64 {
        let instance = self.next;
        self.next += 1;
        let opened = Opened {
            program,
            instance,
            left: None,
            seated: true,
        };
        self.open.insert(0, opened);
        self.history.shows(instance, program);
        instance
    }

    fn settle(&mut self) {
        let goes_on = self.goes_on.iter().copied();
        let pushed_or_goes_on: Vec<u64> = self.history.seats().chain(goes_on).collect();
        let mut kept: Vec<&'static str> = pushed_or_goes_on
            .iter()
            .filter_map(|instance| self.program_of(*instance))
            .collect();
        self.open.retain(|opened| {
            if pushed_or_goes_on.contains(&opened.instance) {
                return true;
            }
            let first = !kept.contains(&opened.program);
            if first {
                kept.push(opened.program);
            }
            first
        });
        self.forget_the_seats_let_go();
    }

    fn forget_the_seats_let_go(&mut self) {
        let open = &self.open;
        self.history
            .retain(|seat| open.iter().any(|opened| opened.instance == seat));
    }

    /// Back: the visit before this one, in the seat on top or the one under it (a seat left is
    /// kept); from the first visit, the screen its link was followed on, and otherwise the seat's own
    /// root before that; at a root other than the first, the first, the main view's places being
    /// roots too; at the first, nothing (the OS then does what it does there).
    pub fn back(&mut self, now: Instant) -> Popped {
        if self.history.current().is_none() {
            return self.back_from_a_root();
        }
        let (top, place) = match self.history.back() {
            Return::Root => (None, None),
            Return::Focus(seat) => (Some(seat), None),
            Return::Restore(seat, place) => (Some(seat), Some(place)),
        };
        self.leaves_what_is_off_the_stack(now);
        let Some(top) = top else {
            self.settle();
            return Popped::Screen;
        };
        self.stands_at(top, place)
    }

    fn back_from_a_root(&mut self) -> Popped {
        let (tab, first) = (self.tab(), self.first());
        if tab != first {
            self.tab = first;
            self.roots_ahead.push(Root::Tab(tab));
            return Popped::Screen;
        }
        let Some(first) = self.first_place().map(str::to_owned) else {
            return Popped::Nothing;
        };
        let left = self.place().map(str::to_owned);
        self.roots_ahead.extend(left.map(Root::MainPlace));
        self.stands_at_place(first)
    }

    /// The main view is on its way to its place at `route`, and stands there for Back and Forward from now on.
    fn stands_at_place(&mut self, route: String) -> Popped {
        let Some(main) = &mut self.main else {
            return Popped::Nothing;
        };
        main.showing = Some(route.clone());
        Popped::MainPlace(main.program, main.instance, route)
    }

    /// Forward: where Back came from last, the root it left or the visit ahead.
    pub(crate) fn forward(&mut self) -> Popped {
        match self.roots_ahead.pop() {
            Some(Root::Tab(tab)) => {
                self.tab = tab;
                return Popped::Screen;
            }
            Some(Root::MainPlace(route)) => return self.stands_at_place(route),
            None => {}
        }
        match self.history.forward() {
            Return::Root => Popped::Nothing,
            Return::Focus(seat) => self.stands_at(seat, None),
            Return::Restore(seat, place) => self.stands_at(seat, Some(place)),
        }
    }

    fn stands_at(&mut self, seat: u64, place: Option<Vec<u8>>) -> Popped {
        let at = self.open.iter().position(|opened| opened.instance == seat);
        if let Some(at) = at {
            self.bring_forward(at);
        }
        match (self.program_of(seat), place) {
            (Some(program), Some(place)) => Popped::Place(program, seat, place),
            _ => Popped::Screen,
        }
    }

    /// The person went somewhere new that is no visit here.
    pub(crate) fn forget_ahead(&mut self) {
        self.roots_ahead.clear();
        self.history.forget_ahead();
    }

    pub(crate) fn close(&mut self, instance: u64) {
        let Some(program) = self.program_of(instance) else {
            return;
        };
        self.open.retain(|opened| opened.instance != instance);
        self.forget_the_seats_let_go();
        if self.instance(program).is_none() {
            self.showing.remove(program);
        }
    }

    /// The OS is short of memory: every seat not on the stack is let go
    /// (SPEC §7.5) but one in which something goes on; a program listed unseated holds
    /// none and stays listed.
    pub fn trim(&mut self) {
        let (history, goes_on) = (&self.history, &self.goes_on);
        self.open.retain(|opened| {
            let is_held = history.holds(opened.instance) || goes_on.contains(&opened.instance);
            !opened.seated || is_held
        });
        self.forget_the_seats_let_go();
        let open = &self.open;
        self.showing
            .retain(|program, _| open.iter().any(|opened| opened.program == *program));
    }

    /// The network was left: nothing is open, and Home is a new network's.
    pub fn clear(&mut self) {
        self.history = History::stacked();
        self.open.clear();
        self.showing.clear();
        self.main = None;
        self.main_left = None;
        self.notices = None;
        self.card = None;
        self.over_all = None;
        self.tab = Tab::Home;
        self.roots_ahead.clear();
    }

    /// The route the view in seat `instance` shows now, kept for the next
    /// launch; whether it moved.
    pub fn set_showing(&mut self, instance: u64, route: &str) -> bool {
        let main = (self.main.as_mut()).filter(|main| main.instance == instance);
        if let Some(main) = main {
            let moved = main.showing.as_deref() != Some(route);
            main.showing = Some(route.to_owned());
            return moved;
        }
        let Some(program) = self.program_of(instance) else {
            return false;
        };
        if self.showing.get(program).map(String::as_str) == Some(route) {
            return false;
        }
        self.showing.insert(program, route.to_owned());
        true
    }

    /// The route `program`'s view showed when it was kept, while it is
    /// listed from the last launch and not seated yet: its seat is handed it
    /// as it is made.
    pub fn waking(&self, program: &str) -> Option<String> {
        let opened = self.open.iter().find(|opened| opened.program == program)?;
        if opened.seated {
            return None;
        }
        self.showing.get(program).cloned()
    }

    /// The stack as it is kept across launches.
    pub fn kept(&self) -> Kept {
        let open = self.open.iter().map(|opened| KeptOpen {
            program: opened.program.to_owned(),
            showing: self.showing.get(opened.program).cloned(),
        });
        let main = (self.main.as_ref()).filter(|main| main.showing.is_some());
        let main = main.map(|main| KeptOpen {
            program: main.program.to_owned(),
            showing: main.showing.clone(),
        });
        Kept {
            tab: self.tab,
            pushed: self.pushed().into_iter().map(str::to_owned).collect(),
            from_the_root: self.history.is_from_beneath(),
            open: open.collect(),
            main: main.or_else(|| self.main_left.clone()),
            visits: None,
        }
    }

    /// The programs on the stack, each once, where it was come to last: one opens at a single route again.
    fn pushed(&self) -> Vec<&'static str> {
        let mut pushed = Vec::new();
        let seats = self.history.seats();
        for program in seats.filter_map(|instance| self.program_of(instance)) {
            pushed.retain(|earlier| *earlier != program);
            pushed.push(program);
        }
        pushed
    }

    /// The visits, each of the program at its place in what is `kept` open.
    pub(crate) fn visits(&self) -> Visits {
        self.history.kept().renamed(|seat| {
            let mut open = self.open.iter();
            Some(open.position(|opened| opened.instance == seat)? as u64)
        })
    }

    /// `kept` taken up into a stack with nothing open: its tab, every
    /// program it had open in its order, each once, and those pushed over
    /// the tab pushed again and seated, or its visits made again and theirs
    /// seated; the rest listed unseated, each
    /// seated when it is next pushed. No age comes back: one starts when it
    /// is left in this run. The route each seated program's view last
    /// showed, by its seat, to hand it.
    pub fn take_up(&mut self, kept: &Kept) -> Vec<(&'static str, u64, String)> {
        let pushed: Vec<&'static str> = kept
            .pushed
            .iter()
            .map(|program| intern(program.as_str()))
            .collect();
        let visits = kept.visits.as_ref();
        let visited: BTreeSet<u64> = visits.into_iter().flat_map(Visits::seats).collect();
        for (at, open) in kept.open.iter().enumerate() {
            let program = intern(open.program.as_str());
            if self.instance(program).is_some() {
                continue;
            }
            let seated = pushed.contains(&program) || visited.contains(&(at as u64));
            let instance = self.next;
            self.next += 1;
            self.open.push(Opened {
                program,
                instance,
                left: None,
                seated,
            });
            self.history.shows(instance, program);
            let showing = open.showing.clone().filter(|showing| !showing.is_empty());
            if let Some(showing) = showing {
                self.showing.insert(program, showing);
            }
        }
        self.tab = kept.tab;
        self.main_left = kept.main.clone();
        let pushed: Vec<u64> = pushed
            .into_iter()
            .filter_map(|program| self.instance(program))
            .collect();
        let seated = self.open.iter().filter(|opened| opened.seated);
        let routes: Vec<(&'static str, u64, String)> = seated
            .filter_map(|opened| {
                let route = self.showing.get(opened.program)?.clone();
                Some((opened.program, opened.instance, route))
            })
            .collect();
        if let Some(visits) = visits {
            let visits = visits.renamed(|at| {
                let open = kept.open.get(usize::try_from(at).ok()?)?;
                self.instance(&open.program)
            });
            for (_, instance, _) in &routes {
                self.history.hand_behind(*instance);
            }
            self.history.began(kept.from_the_root);
            self.history.take_up(&visits);
            self.forget_the_seats_let_go();
            return routes;
        }
        for instance in pushed {
            let is_handed_a_route = routes.iter().any(|(_, handed, _)| *handed == instance);
            self.history
                .arrive(instance, Arrival::handed(is_handed_a_route));
        }
        self.history.began(kept.from_the_root);
        routes
    }

    fn leave_all(&mut self, now: Instant) {
        self.history.leave();
        self.leaves_what_is_off_the_stack(now);
        self.settle();
    }

    fn leaves_what_is_off_the_stack(&mut self, now: Instant) {
        let history = &self.history;
        let is_off = |opened: &&mut Opened| opened.seated && !history.holds(opened.instance);
        for opened in self.open.iter_mut().filter(is_off) {
            opened.left.get_or_insert(now);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ducktape_host::locale::Phrase;

    #[test]
    fn a_new_seat_of_a_program_goes_over_it_and_back_returns_to_the_first() {
        let now = Instant::now();
        let mut stack = Stack::default();
        let first = stack.push("chat");
        stack.replace(first, b"general".to_vec());
        let second = stack.push_new("chat", Arrival::Front);
        stack.replace(second, b"random".to_vec());
        assert_ne!(first, second);
        assert_eq!(stack.top_seat(), Some(("chat", second)));
        assert_eq!(stack.under_seat(), Some(("chat", first)));
        assert_eq!(stack.back(now), Popped::Screen);
        assert_eq!(stack.top_seat(), Some(("chat", first)));
        assert_eq!(stack.instance("chat"), Some(first));
        stack.push("forge");
        let open: Vec<_> = stack.open().iter().map(|it| it.instance).collect();
        assert_eq!(open.len(), 2, "the second seat stayed once left: {open:?}");
        assert!(open.contains(&first));
        assert_eq!(stack.kept().pushed, ["chat", "forge"]);
    }

    #[test]
    fn a_page_opened_again_in_a_seat_of_its_own_is_one_screen_and_the_seat_it_was_in_is_let_go() {
        let now = Instant::now();
        let mut stack = Stack::default();
        let first = stack.push_as("chat", Arrival::Followed);
        stack.visit(first, b"general/9".to_vec());
        let pages = stack.push_as("pages", Arrival::Followed);
        stack.visit(pages, b"7".to_vec());
        let again = stack.push_new("chat", Arrival::Followed);
        stack.visit(again, b"general/9".to_vec());
        assert_eq!(stack.steps().back, 2);
        assert_eq!(stack.back(now), Popped::Screen);
        assert_eq!(stack.top_seat(), Some(("pages", pages)));
        let its_seat = |opened: &&Opened| opened.instance == first;
        let left = stack.open().iter().find(its_seat).map(|it| it.left);
        assert_eq!(left, Some(Some(now)), "no screen of it is on the stack");
        assert_eq!(stack.back(now), Popped::Screen);
        assert_eq!(stack.top(), None);
        stack.push_new("chat", Arrival::Link);
        assert!(!stack.open().iter().any(|opened| opened.instance == first));
    }

    #[test]
    fn a_program_in_a_live_room_opens_in_that_seat_however_it_is_opened() {
        let mut stack = Stack::default();
        let call = stack.push("huddle");
        stack.push("chat");
        stack.told_who_is_in_a_live_room(vec![call]);
        assert_eq!(stack.push_new("huddle", Arrival::Link), call);
        assert_eq!(stack.top_seat(), Some(("huddle", call)));
        stack.told_who_is_in_a_live_room(Vec::new());
        let another = stack.push_new("huddle", Arrival::Link);
        assert_ne!(another, call, "with no call, a seat of its own");
        stack.told_who_is_in_a_live_room(vec![call]);
        assert_eq!(stack.push("huddle"), call, "not the one opened last");
    }

    #[test]
    fn a_seat_goes_on_top_as_it_was_left_and_a_seat_gone_brings_nothing() {
        let now = Instant::now();
        let mut stack = Stack::default();
        let call = stack.push("speech");
        stack.told_what_goes_on(vec![call]);
        let another = stack.push_new("speech", Arrival::Link);
        stack.pick(Tab::Account, now);
        stack.push_seat(call, Arrival::Front);
        assert_eq!(stack.top_seat(), Some(("speech", call)), "not {another}");
        assert_eq!(stack.back(now), Popped::Screen);
        assert_eq!((stack.top(), stack.tab()), (None, Tab::Account));
        stack.close(call);
        stack.push_seat(call, Arrival::Front);
        assert_eq!(stack.top(), None);
    }

    #[test]
    fn a_seat_in_which_something_goes_on_is_let_go_by_no_move_and_no_want_of_memory() {
        type Moves = fn(&mut Stack, Instant);
        let moves: [(&str, Moves); 4] = [
            ("another program", |stack, _| _ = stack.push("forge")),
            ("a tab", |stack, now| stack.pick(Tab::Account, now)),
            ("Back to the root", |stack, now| {
                while stack.top().is_some() {
                    stack.back(now);
                }
            }),
            ("memory", |stack, _| stack.trim()),
        ];
        for (what, goes) in moves {
            let now = Instant::now();
            let mut stack = Stack::default();
            stack.push("huddle");
            stack.push("chat");
            let call = stack.push_new("huddle", Arrival::Link);
            stack.told_what_goes_on(vec![call]);
            assert_eq!(stack.back(now), Popped::Screen);
            assert_eq!(stack.top(), Some("chat"));
            goes(&mut stack, now);
            let open: Vec<u64> = stack.open().iter().map(|it| it.instance).collect();
            assert!(open.contains(&call), "{what} ended the call: {open:?}");
        }
    }

    #[test]
    fn back_pops_then_goes_home_then_stops() {
        let now = Instant::now();
        let mut stack = Stack::default();
        for tab in [Tab::Notifications, Tab::Account] {
            stack.pick(tab, now);
            assert_eq!(stack.back(now), Popped::Screen, "Back at {tab:?}");
            assert_eq!(stack.tab(), Tab::Home, "Back at {tab:?}");
        }
        stack.pick(Tab::Notifications, now);
        let chat = stack.push("chat");
        assert_eq!(stack.push("chat"), chat, "one seat per program");
        assert_eq!(stack.back(now), Popped::Screen);
        assert_eq!((stack.tab(), stack.top()), (Tab::Notifications, None));
        assert_eq!(stack.open()[0].left, Some(now));
        assert_eq!(stack.back(now), Popped::Screen);
        assert_eq!(stack.tab(), Tab::Home);
        assert_eq!(stack.back(now), Popped::Nothing);
    }

    #[test]
    fn back_returns_a_seat_to_the_place_a_link_took_it_from_before_it_leaves_the_seat() {
        let now = Instant::now();
        let mut stack = Stack::default();
        let pages = stack.push("pages");
        stack.visit(pages, b"7".to_vec());
        let chat = stack.push_as("chat", Arrival::Link);
        stack.visit(chat, b"general/9".to_vec());
        assert_eq!(stack.push_as("chat", Arrival::Link), chat);
        stack.visit(chat, b"random/3".to_vec());
        assert_eq!(stack.uncovers_within_its_seat(), Some(Uncovers::Unseen));
        assert_eq!(stack.under_seat(), None);
        assert_eq!(
            stack.back(now),
            Popped::Place("chat", chat, b"general/9".to_vec())
        );
        assert_eq!(stack.top_seat(), Some(("chat", chat)));
        assert_eq!(stack.under_seat(), Some(("pages", pages)));
        assert_eq!(stack.back(now), Popped::Screen);
        assert_eq!(stack.top_seat(), Some(("pages", pages)));
        stack.replace(pages, Vec::new());
        assert_eq!(stack.back(now), Popped::Screen);
        assert_eq!(stack.top(), None);
    }

    #[test]
    fn a_program_left_for_home_and_opened_again_goes_back_to_its_root_before_home() {
        let now = Instant::now();
        let mut stack = Stack::default();
        let chat = stack.push_as("chat", Arrival::Link);
        stack.visit(chat, b"general/9".to_vec());
        stack.pick(Tab::Home, now);
        assert_eq!(stack.push("chat"), chat);
        assert_eq!(stack.back(now), Popped::Place("chat", chat, Vec::new()));
        assert_eq!(stack.top_seat(), Some(("chat", chat)));
        assert_eq!(stack.back(now), Popped::Screen);
        assert_eq!((stack.tab(), stack.top()), (Tab::Home, None));
    }

    #[test]
    fn a_link_followed_on_a_root_goes_back_there_and_one_followed_from_it_back_to_it() {
        let now = Instant::now();
        let mut stack = Stack::default();
        stack.pick(Tab::Notifications, now);
        let chat = stack.push_as("chat", Arrival::Followed);
        stack.visit(chat, b"general/9".to_vec());
        assert_eq!(stack.before(chat), Some(true));
        assert_eq!(stack.uncovers_within_its_seat(), None);
        assert_eq!(stack.under_seat(), None, "the root is under it");
        assert_eq!(
            stack.steps().back,
            2,
            "the tab it came from, then the first"
        );
        stack.visit(chat, Vec::new());
        let pages = stack.push_as("pages", Arrival::Followed);
        stack.visit(pages, b"7".to_vec());
        assert_eq!(stack.back(now), Popped::Screen);
        assert_eq!(stack.top_seat(), Some(("chat", chat)));
        let general = Popped::Place("chat", chat, b"general/9".to_vec());
        assert_eq!(stack.back(now), general);
        assert_eq!(stack.back(now), Popped::Screen);
        assert_eq!((stack.tab(), stack.top()), (Tab::Notifications, None));
        assert_eq!(stack.forward(), Popped::Screen);
        assert_eq!(stack.before(chat), Some(true), "gone forward to");
        assert_eq!(stack.back(now), Popped::Screen);
        assert_eq!(stack.top(), None);
    }

    #[test]
    fn a_program_left_deep_inside_goes_back_by_how_it_was_opened_this_time() {
        let now = Instant::now();
        let mut stack = Stack::default();
        let chat = stack.push_as("chat", Arrival::Followed);
        stack.visit(chat, b"general/9".to_vec());
        stack.back(now);
        assert_eq!(stack.push("chat"), chat, "by its icon");
        assert_eq!(stack.before(chat), Some(false));
        assert_eq!(stack.back(now), Popped::Place("chat", chat, Vec::new()));
        assert_eq!(stack.back(now), Popped::Screen);
        assert_eq!(stack.push_as("chat", Arrival::Followed), chat);
        stack.visit(chat, b"random/3".to_vec());
        assert_eq!(stack.back(now), Popped::Screen);
        assert_eq!(stack.top(), None);
        stack.push_as("chat", Arrival::Link);
        stack.visit(chat, b"random/3".to_vec());
        let its_root = Popped::Place("chat", chat, Vec::new());
        assert_eq!(stack.back(now), its_root, "a link from outside the app");
    }

    #[test]
    fn a_link_followed_on_a_root_still_goes_back_there_after_the_app_is_started_again() {
        let now = Instant::now();
        for (arrival, first_goes_to) in [
            (Arrival::Followed, Popped::Screen),
            (Arrival::Link, Popped::Place("chat", 1, Vec::new())),
        ] {
            let mut stack = Stack::default();
            let chat = stack.push_as("chat", arrival);
            stack.visit(chat, b"general/9".to_vec());
            assert!(stack.set_showing(chat, "general"));
            let kept = serde_json::to_string(&stack.kept()).expect("JSON");
            for in_a_tab in [false, true] {
                let kept = serde_json::from_str(&kept).expect("the record as kept");
                let kept = Kept {
                    visits: in_a_tab.then(|| stack.visits()),
                    ..kept
                };
                let mut next = Stack::default();
                next.take_up(&kept);
                let chat = next.instance("chat").expect("taken up");
                next.visit(chat, b"general/9".to_vec());
                assert_eq!(next.back(now), first_goes_to, "in a tab: {in_a_tab}");
            }
        }
    }

    #[test]
    fn a_tab_has_the_bars_neighbours_and_none_past_its_ends() {
        let mut stack = Stack::default();
        assert_eq!(stack.beside(Tab::Home, false), None);
        assert_eq!(stack.beside(Tab::Home, true), Some(Tab::Notifications));
        assert_eq!(stack.beside(Tab::Notifications, false), Some(Tab::Home));
        assert_eq!(stack.beside(Tab::Notifications, true), Some(Tab::Account));
        assert_eq!(stack.beside(Tab::Account, true), None);
        let desk = Place {
            route: "desk".into(),
            icon: "icons/house.svg".into(),
            name: Phrase::as_is("Desk"),
        };
        assert!(
            !stack.set_places(vec![desk.clone()]),
            "places held with no main view"
        );
        stack.seat_main(Some("sidebar"));
        assert_eq!(
            stack.tab(),
            Tab::Home,
            "a main view naming no places took the dock"
        );
        assert!(stack.set_places(vec![desk.clone()]));
        assert_eq!(
            stack.tab(),
            Tab::Main,
            "the main view's places are not the first cells"
        );
        assert_eq!(stack.beside(Tab::Notifications, false), Some(Tab::Main));
        assert_eq!(
            stack.beside(Tab::Home, true),
            None,
            "Home showed beside the main view's places"
        );
        stack.pick(Tab::Account, Instant::now());
        assert_eq!(stack.back(Instant::now()), Popped::Screen);
        assert_eq!(
            stack.tab(),
            Tab::Main,
            "Back from a root did not land on the main view"
        );
        stack.seat_main(None);
        stack.set_places(Vec::new());
        assert_eq!(
            stack.tab(),
            Tab::Home,
            "Home did not come back without a main view"
        );
    }

    #[test]
    fn home_keeps_the_programs_open_in_their_seats() {
        let now = Instant::now();
        let mut stack = Stack::default();
        let chat = stack.push("chat");
        let forge = stack.push("forge");
        stack.pick(Tab::Home, now);
        assert_eq!((stack.tab(), stack.top()), (Tab::Home, None));
        let open: Vec<_> = stack.open().iter().map(|it| it.program).collect();
        assert_eq!(open, ["forge", "chat"]);
        assert_ne!(chat, forge);
        assert_eq!(stack.push("chat"), chat);
        assert_eq!(stack.open()[0].left, None);
    }

    #[test]
    fn a_seat_handed_the_route_it_was_left_at_has_no_visit_of_its_root_before_it() {
        for (left_at, root_is_before) in [(Some("general"), false), (None, true)] {
            let mut stack = Stack::default();
            let chat = stack.push("chat");
            if let Some(route) = left_at {
                assert!(stack.set_showing(chat, route));
            }
            let kept = stack.kept();
            let mut next = Stack::default();
            next.take_up(&kept);
            let chat = next.instance("chat").expect("taken up");
            next.visit(chat, b"general/9".to_vec());
            assert_eq!(next.before(chat), Some(root_is_before));
            next.replace(chat, Vec::new());
            assert_eq!(next.back(Instant::now()), Popped::Screen);
            assert_eq!(next.top(), None);
        }
    }

    #[test]
    fn forward_shows_again_every_screen_back_left() {
        let now = Instant::now();
        let mut stack = Stack::default();
        stack.pick(Tab::Notifications, now);
        let chat = stack.push("chat");
        stack.visit(chat, b"general/9".to_vec());
        stack.push("forge");
        let whole = Steps {
            back: 4,
            forward: 0,
        };
        assert_eq!(stack.steps(), whole);
        for _ in 0..whole.back {
            assert_ne!(stack.back(now), Popped::Nothing);
        }
        assert_eq!((stack.tab(), stack.top()), (Tab::Home, None));
        let returned = Steps {
            back: 0,
            forward: 4,
        };
        assert_eq!(stack.steps(), returned);
        assert_eq!(stack.forward(), Popped::Screen);
        assert_eq!((stack.tab(), stack.top()), (Tab::Notifications, None));
        assert_eq!(stack.forward(), Popped::Screen);
        assert_eq!(stack.top(), Some("chat"));
        let general = Popped::Place("chat", chat, b"general/9".to_vec());
        assert_eq!(stack.forward(), general);
        assert_eq!(stack.forward(), Popped::Screen);
        assert_eq!(stack.top(), Some("forge"));
        assert_eq!(stack.steps(), whole);
        assert_eq!(stack.forward(), Popped::Nothing);
    }

    #[test]
    fn back_goes_from_each_place_of_the_main_view_to_its_first_and_forward_returns() {
        let now = Instant::now();
        let place = |route: &str| Place {
            route: route.into(),
            icon: "icons/house.svg".into(),
            name: Phrase::as_is(route.to_owned()),
        };
        let mut stack = Stack::default();
        let (sidebar, main) = stack.seat_main(Some("sidebar")).expect("seated");
        stack.set_places(vec![place("desk"), place("workspace")]);
        for route in ["desk", "desk/unread"] {
            stack.set_showing(main, route);
            assert_eq!(stack.steps().back, 0, "at {route}");
            assert_eq!(stack.back(now), Popped::Nothing, "at {route}");
        }
        stack.set_showing(main, "workspace");
        stack.push("chat");
        assert_eq!(stack.steps().back, 2);
        assert_eq!(stack.back(now), Popped::Screen);
        let at = |route: &str| Popped::MainPlace(sidebar, main, route.into());
        assert_eq!(stack.back(now), at("desk"));
        assert_eq!(stack.place(), Some("desk"));
        assert_eq!((stack.steps().back, stack.steps().forward), (0, 2));
        assert_eq!(stack.forward(), at("workspace"));
        assert_eq!(stack.forward(), Popped::Screen);
        assert_eq!(stack.top(), Some("chat"));
        stack.pick(Tab::Notifications, now);
        assert_eq!(
            stack.steps().back,
            2,
            "the tab, then the place it stands over"
        );
    }

    #[test]
    fn a_tab_left_by_back_is_not_ahead_once_the_person_goes_elsewhere() {
        let now = Instant::now();
        let elsewhere: [fn(&mut Stack); 3] = [
            |stack| _ = stack.push("chat"),
            |stack| stack.pick(Tab::Account, Instant::now()),
            Stack::forget_ahead,
        ];
        for goes in elsewhere {
            let mut stack = Stack::default();
            stack.pick(Tab::Notifications, now);
            stack.back(now);
            assert_eq!(stack.steps().forward, 1);
            goes(&mut stack);
            assert_eq!(stack.steps().forward, 0);
            assert_eq!(stack.forward(), Popped::Nothing);
        }
    }

    #[test]
    fn visits_kept_are_made_again_each_in_its_programs_seat() {
        let now = Instant::now();
        let mut stack = Stack::default();
        let files = stack.push("files");
        assert!(stack.set_showing(files, "home/tech"));
        let chat = stack.push("chat");
        stack.visit(chat, b"general/9".to_vec());
        assert!(stack.set_showing(chat, "general"));
        stack.push("forge");
        stack.back(now);
        let kept = Kept {
            visits: Some(stack.visits()),
            ..stack.kept()
        };
        let mut next = Stack::default();
        let routes = next.take_up(&kept);
        assert_eq!(next.steps(), stack.steps());
        let (files, chat) = (next.instance("files"), next.instance("chat"));
        let (files, chat) = (files.expect("listed"), chat.expect("listed"));
        let general = ("chat", chat, "general".to_owned());
        assert_eq!(routes, [general, ("files", files, "home/tech".to_owned())]);
        next.visit(chat, b"general/9".to_vec());
        assert_eq!(next.steps(), stack.steps(), "the route it was handed again");
        assert_eq!(next.top_seat(), Some(("chat", chat)));
        assert!(next.open().iter().all(|opened| opened.seated));
        assert_eq!(next.forward(), Popped::Screen);
        assert_eq!(next.top(), Some("forge"));
        next.back(now);
        assert_eq!(
            next.back(now),
            Popped::Place("chat", chat, Vec::new()),
            "the place chat was at before"
        );
        assert_eq!(next.back(now), Popped::Screen);
        assert_eq!(next.top_seat(), Some(("files", files)));
    }

    #[test]
    fn a_kept_stack_comes_back_with_only_the_pushed_seated() {
        let now = Instant::now();
        let mut stack = Stack::default();
        let files = stack.push("files");
        stack.back(now);
        let chat = stack.push("chat");
        assert!(stack.set_showing(chat, "general"));
        assert!(!stack.set_showing(chat, "general"), "the same route again");
        assert!(stack.set_showing(files, "home/tech"));
        let kept = stack.kept();
        assert_eq!(
            serde_json::to_string(&kept).expect("JSON"),
            r#"{"tab":"home","pushed":["chat"],"open":[{"program":"chat","showing":"general"},{"program":"files","showing":"home/tech"}]}"#
        );

        let mut next = Stack::default();
        let routes = next.take_up(&kept);
        assert_eq!((next.tab(), next.top()), (Tab::Home, Some("chat")));
        let open: Vec<_> = next
            .open()
            .iter()
            .map(|it| (it.program, it.seated))
            .collect();
        assert_eq!(open, [("chat", true), ("files", false)]);
        let left: Vec<_> = next.open().iter().map(|it| it.left).collect();
        assert_eq!(left, [None, None], "no age comes back from the last launch");
        let chat = next.instance("chat").expect("listed");
        assert_eq!(routes, [("chat", chat, "general".to_owned())]);
        assert_eq!(next.waking("chat"), None, "seated already");
        assert_eq!(next.waking("files"), Some("home/tech".to_owned()));
        next.trim();
        assert!(
            next.waking("files").is_some(),
            "a trim let an unseated program go"
        );
        let files = next.push("files");
        assert_eq!(next.waking("files"), None, "pushed, it is seated");
        assert!(next.open()[0].seated);
        assert_ne!(files, chat);
        let kept = next.kept();
        assert_eq!(kept.pushed, ["chat", "files"]);
        let open: Vec<_> = kept.open.iter().map(|it| it.program.as_str()).collect();
        assert_eq!(open, ["files", "chat"]);
        let older: Kept =
            serde_json::from_str(r#"{"pushed":["chat"]}"#).expect("a record missing fields");
        assert_eq!((older.tab, older.open.len()), (Tab::Home, 0));
    }

    #[test]
    fn a_program_on_the_stack_twice_is_kept_and_comes_back_where_it_was_come_to_last() {
        let now = Instant::now();
        let mut stack = Stack::default();
        let chat = stack.push("chat");
        stack.replace(chat, b"general".to_vec());
        stack.push("pages");
        stack.push_as("chat", Arrival::Link);
        stack.visit(chat, b"random".to_vec());
        assert_eq!(stack.kept().pushed, ["pages", "chat"]);
        let before = r#"{"pushed":["chat","pages","chat"],"open":[{"program":"chat","showing":"random"},{"program":"pages","showing":"7"}]}"#;
        let mut next = Stack::default();
        next.take_up(&serde_json::from_str(before).expect("a record of a version before"));
        let seats = ["chat", "pages"].map(|program| next.instance(program).expect("taken up"));
        let [chat, pages] = seats;
        next.visit(pages, b"7".to_vec());
        next.visit(chat, b"random".to_vec());
        assert_eq!(next.back(now), Popped::Screen);
        assert_eq!(next.top_seat(), Some(("pages", pages)));
        assert_eq!(next.back(now), Popped::Place("pages", pages, Vec::new()));
        assert_eq!(next.back(now), Popped::Screen);
        assert_eq!(next.top(), None);
    }

    #[test]
    fn the_main_view_is_kept_with_its_place_and_wakes_there_once_it_is_seated() {
        let mut stack = Stack::default();
        let (_, main) = stack.seat_main(Some("sidebar")).expect("seated");
        assert_eq!(stack.kept().main, None, "it names no place");
        assert!(stack.set_showing(main, "workspace"));
        let kept = stack.kept();

        let mut next = Stack::default();
        assert!(next.take_up(&kept).is_empty());
        assert_eq!(next.main_wakes(), None, "not seated yet");
        assert_eq!(next.kept(), kept, "kept on until it is seated");
        let (program, main) = next.seat_main(Some("sidebar")).expect("seated");
        let woken = Some((program, main, "workspace".to_owned()));
        assert_eq!(next.main_wakes(), woken);
        assert_eq!(next.place(), Some("workspace"));
        assert_eq!(next.main_wakes(), None, "handed out twice");
        assert_eq!(next.kept(), kept);

        let mut other = Stack::default();
        other.take_up(&kept);
        other.seat_main(Some("another"));
        assert_eq!(other.main_wakes(), None, "another program's place");
    }

    #[test]
    fn trim_close_and_clear_let_seats_go() {
        let now = Instant::now();
        let mut stack = Stack::default();
        stack.push("chat");
        stack.pick(Tab::Home, now);
        stack.push("forge");
        stack.push("events");
        stack.trim();
        let open: Vec<_> = stack.open().iter().map(|it| it.program).collect();
        assert_eq!(open, ["events", "forge"]);
        let forge = stack.instance("forge").expect("forge is open");
        stack.close(forge);
        assert_eq!(stack.instance("forge"), None);
        assert_eq!(stack.top(), Some("events"));
        stack.clear();
        assert!(stack.open().is_empty());
        assert_eq!(stack.top(), None);
    }
}
