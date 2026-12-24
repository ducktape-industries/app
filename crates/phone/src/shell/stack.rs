//! Where the person is (wasm-mobile SPEC §7.1), and what they have open:
//! one of the tab roots (the main view, on its places, while the view of the
//! program in the `sidebar` role names places, else Home; then Notifications
//! and Account), the programs pushed over it, and every program opened since, each in its
//! one seat, kept warm where it was left. Tabs show on the roots only; a
//! pushed program fills the screen.
//! The shape is gpui-mobile's example router (`is_tab_root`, a history
//! pushed by `navigate_to`, `example/src/screens/mod.rs:132,191,288`).
//!
//! It lives as long as the process, not the window: an Android Activity
//! made again finds the stack and the seats as they were (SPEC §7.5).

use ducktape_host::history::{Ahead, Arrival, History, Return, Stood};
use ducktape_host::render::Uncovers;
use ducktape_host::runtime::intern;
use rt::time::Instant;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use view_wire::manifest::Place;

/// A tab root.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tab {
    /// The network's programs.
    #[default]
    #[serde(alias = "open")]
    Home,
    /// The notices the programs posted, newest first.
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
    /// Every program open, the latest first.
    pub open: Vec<KeptOpen>,
    /// The view in the `sidebar` role, and the place it showed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub main: Option<KeptOpen>,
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
}

#[derive(Debug)]
struct Main {
    program: &'static str,
    instance: u64,
    places: Vec<Place>,
    showing: Option<String>,
}

/// The stack.
#[derive(Debug)]
pub struct Stack {
    tab: Tab,
    history: History,
    open: Vec<Opened>,
    next: u64,
    showing: BTreeMap<&'static str, String>,
    main: Option<Main>,
    main_left: Option<KeptOpen>,
}

impl Default for Stack {
    fn default() -> Self {
        Self {
            tab: Tab::default(),
            history: History::stacked(),
            open: Vec::new(),
            next: 1,
            showing: BTreeMap::new(),
            main: None,
            main_left: None,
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
        self.leave_all(now);
    }

    /// `program` on top, in its seat (a new one the first time, the one it
    /// was left in after): a program already on top is not pushed twice.
    /// Its seat instance.
    pub fn push(&mut self, program: &'static str) -> u64 {
        self.push_as(program, Arrival::Front)
    }

    /// `program` on top as `push` puts it, by the way it came there.
    pub fn push_as(&mut self, program: &'static str, arrival: Arrival) -> u64 {
        self.settle();
        let instance = match self
            .open
            .iter()
            .position(|opened| opened.program == program)
        {
            Some(at) => self.bring_forward(at),
            None => self.seat_new(program),
        };
        self.history.arrive(instance, arrival);
        instance
    }

    /// A new seat of `program` on top, over whatever seat it has already.
    pub fn push_new(&mut self, program: &'static str, arrival: Arrival) -> u64 {
        self.settle();
        let instance = self.seat_new(program);
        self.history.arrive(instance, arrival);
        instance
    }

    fn bring_forward(&mut self, at: usize) -> u64 {
        let mut opened = self.open.remove(at);
        opened.left = None;
        opened.seated = true;
        self.open.insert(0, opened);
        opened.instance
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
        instance
    }

    fn settle(&mut self) {
        let pushed: Vec<u64> = self.history.seats().collect();
        let mut kept: Vec<&'static str> = pushed
            .iter()
            .filter_map(|instance| self.program_of(*instance))
            .collect();
        self.open.retain(|opened| {
            if pushed.contains(&opened.instance) {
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
    /// kept); at a root other than Home, Home; at Home, nothing (the OS then does what it does
    /// there).
    pub fn back(&mut self, now: Instant) -> Popped {
        let Some(left) = self.history.current() else {
            return self.back_from_a_root();
        };
        let (top, place) = match self.history.back() {
            Return::Root => (None, None),
            Return::Focus(seat) => (Some(seat), None),
            Return::Restore(seat, place) => (Some(seat), Some(place)),
        };
        if top != Some(left) {
            self.left(left, now);
        }
        let Some(top) = top else {
            self.settle();
            return Popped::Screen;
        };
        let at = self.open.iter().position(|opened| opened.instance == top);
        if let Some(at) = at {
            self.bring_forward(at);
        }
        match (self.program_of(top), place) {
            (Some(program), Some(place)) => Popped::Place(program, top, place),
            _ => Popped::Screen,
        }
    }

    fn back_from_a_root(&mut self) -> Popped {
        let first = self.first();
        if self.tab() == first {
            return Popped::Nothing;
        }
        self.tab = first;
        Popped::Screen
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
    /// (SPEC §7.5); a program listed unseated holds none and stays listed.
    pub fn trim(&mut self) {
        let history = &self.history;
        self.open
            .retain(|opened| !opened.seated || history.holds(opened.instance));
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
        self.tab = Tab::Home;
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
            pushed: {
                let mut pushed: Vec<String> = self
                    .history
                    .seats()
                    .filter_map(|instance| self.program_of(instance))
                    .map(str::to_owned)
                    .collect();
                pushed.dedup();
                pushed
            },
            open: open.collect(),
            main: main.or_else(|| self.main_left.clone()),
        }
    }

    /// `kept` taken up into a stack with nothing open: its tab, every
    /// program it had open in its order, each once, and those pushed over
    /// the tab pushed again and seated; the rest listed unseated, each
    /// seated when it is next pushed. No age comes back: one starts when it
    /// is left in this run. The route each seated program's view last
    /// showed, by its seat, to hand it.
    pub fn take_up(&mut self, kept: &Kept) -> Vec<(&'static str, u64, String)> {
        let pushed: Vec<&'static str> = kept
            .pushed
            .iter()
            .map(|program| intern(program.as_str()))
            .collect();
        for open in &kept.open {
            let program = intern(open.program.as_str());
            if self.instance(program).is_some() {
                continue;
            }
            let seated = pushed.contains(&program);
            let instance = self.next;
            self.next += 1;
            self.open.push(Opened {
                program,
                instance,
                left: None,
                seated,
            });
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
        for instance in pushed {
            let is_handed_a_route = routes.iter().any(|(_, handed, _)| *handed == instance);
            self.history
                .arrive(instance, Arrival::handed(is_handed_a_route));
        }
        routes
    }

    fn leave_all(&mut self, now: Instant) {
        for instance in self.history.leave() {
            self.left(instance, now);
        }
        self.settle();
    }

    fn left(&mut self, instance: u64, now: Instant) {
        if self.history.holds(instance) {
            return;
        }
        if let Some(opened) = self
            .open
            .iter_mut()
            .find(|opened| opened.instance == instance)
        {
            opened.left = Some(now);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_seat_of_a_program_goes_over_it_and_back_returns_to_the_first() {
        let now = Instant::now();
        let mut stack = Stack::default();
        let first = stack.push("chat");
        let second = stack.push_new("chat", Arrival::Front);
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
            name: "Desk".into(),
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
        stack.push("explorer");
        stack.trim();
        let open: Vec<_> = stack.open().iter().map(|it| it.program).collect();
        assert_eq!(open, ["explorer", "forge"]);
        let forge = stack.instance("forge").expect("forge is open");
        stack.close(forge);
        assert_eq!(stack.instance("forge"), None);
        assert_eq!(stack.top(), Some("explorer"));
        stack.clear();
        assert!(stack.open().is_empty());
        assert_eq!(stack.top(), None);
    }
}
