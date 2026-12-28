//! The view that lays Spotlight's list out, one for the whole app: the one the person picked from a
//! network (Settings › Spotlight), or the app's own. What is found, and whom the person can ask, is
//! handed to it numbered, and the list stands as it laid the last one out, whole, until it has laid
//! out the next. A picked one that lays no asking out, or stopped, leaves that to the app's own,
//! which then runs beside it, so everyone can ask whatever they picked.
//!
//! The view runs on a network of its own that reaches no node (`Seat::apart`), so nothing it is
//! handed leaves it. A picked one's new versions come from the network it was picked from, and the
//! last that ran is kept on this device.
use super::spotlight::{Askable, Asking, ForTheView, Found, ListFor};
use super::{Derived, Known, Net, Prefs, Reads, Slice, Spot, SpotRow, spawn_on_runtime};
use crate::backend::SpotlightRecent;
use crate::shell::WindowKey;
use ducktape_host::backend::SpotlightFrom;
use ducktape_host::backend::blobs::Blob;
use ducktape_host::backend::spotlight_view::{self, Version};
use ducktape_host::backend::views;
use ducktape_host::locale::{Phrase, Tongue};
use ducktape_host::render::ViewTree;
use ducktape_host::render::spotlight::SpotlightRows;
use ducktape_host::runtime::{
    Intent, Placed, ProgramList, Seat, Ships, SpotlightFeed, SpotlightLists, SpotlightOffer, Turn,
    carried_spotlight_says_of_itself, may_lay_out,
};
use gpui_kit::{
    AnyWindowHandle, App, AppContext as _, Bounds, Context, Entity, Pixels, Subscription, Task,
};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasher as _, RandomState};
use std::rc::Rc;
use std::sync::Arc;
use view_wire::methods::{
    Capability, SpotlightAgents, SpotlightAsk, SpotlightAskable, SpotlightAsked, SpotlightFound,
    SpotlightRow, SpotlightSection, SpotlightSource,
};

/// A view a network here offers to lay Spotlight out.
#[derive(Clone, Debug, PartialEq)]
struct Offered {
    from: SpotlightFrom,
    view: SpotlightOffer,
}

/// How the network the person picked from stands to this device.
#[derive(Clone, Debug, Default, PartialEq)]
enum Theirs {
    /// It has yet to say what it lists.
    #[default]
    Unsaid,
    Lists(Box<Offered>),
    ListsNoMore,
    /// This device is not in it.
    Elsewhere,
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Offers {
    picked: Option<SpotlightFrom>,
    theirs: Theirs,
    every: Vec<Offered>,
}

impl Offers {
    fn read(
        nets: &Entity<Slice<Vec<Net>>>,
        known: &Entity<Known>,
        prefs: &Entity<Slice<Prefs>>,
        reads: &Reads,
    ) -> Self {
        let picked = reads.read(prefs).get().spotlight.clone();
        let known = ducktape_host::session::known_networks(&reads.read(known).get().networks);
        let mut every: Vec<Offered> = Vec::new();
        let mut theirs = None;
        for net in reads.read(nets).get() {
            let session = reads.read(&net.session).get();
            let rail = reads.read(&net.rail);
            let named = (known.iter()).find(|one| one.chain().as_ref() == Some(&session.chain));
            let from = |program: &str| SpotlightFrom {
                chain: session.chain.clone(),
                network: named.map_or_else(|| session.network.clone(), |one| one.label()),
                program: program.to_owned(),
            };
            let of_this = rail.spotlights().iter().map(|view| Offered {
                from: from(view.program),
                view: view.clone(),
            });
            let of_this: Vec<Offered> = of_this.collect();
            if let Some(picked) = picked.as_ref().filter(|it| it.chain == session.chain) {
                let program = rail.now_named(&picked.program);
                let listed = of_this.iter().find(|it| it.view.program == program);
                let unread = (rail.rows().iter())
                    .any(|row| (row.program == program) & (row.ships == Ships::Unknown));
                theirs = Some(match listed {
                    Some(offered) => Theirs::Lists(Box::new(offered.clone())),
                    None if unread | (rail.list() != ProgramList::Read) => Theirs::Unsaid,
                    None => Theirs::ListsNoMore,
                });
            }
            let another = every.iter().any(|it| it.from.chain == session.chain);
            if !another & !session.chain.is_empty() {
                every.extend(of_this);
            }
        }
        let is_known = |from: &SpotlightFrom| {
            let mut chains = known.iter().filter_map(|one| one.chain());
            chains.any(|chain| chain == from.chain)
        };
        let theirs = theirs.unwrap_or_else(|| match picked.as_ref().is_none_or(is_known) {
            true => Theirs::Unsaid,
            false => Theirs::Elsewhere,
        });
        Self {
            picked,
            theirs,
            every,
        }
    }
}

/// One line of Settings › Spotlight: the app's own view, or a network's.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Choice {
    /// None for the app's own.
    pub(crate) from: Option<SpotlightFrom>,
    pub(crate) name: Phrase,
    pub(crate) says_of_itself: Phrase,
    pub(crate) picked: bool,
    pub(crate) runs: bool,
    pub(crate) hindered: Option<Hindered>,
}

/// Why the picked one does not run here, or runs as it was.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Hindered {
    /// This device is not in its network.
    Elsewhere,
    /// Its network lists it no more.
    ListedNoMore,
    /// It has not come yet.
    Coming,
    /// What its network lists now asks for something beside Spotlight.
    AsksFor(Capability),
    /// What its network lists now did not open.
    DidNotOpen,
}

struct Running {
    from: Option<SpotlightFrom>,
    seat: Entity<Seat>,
    /// The versions handed to it, until it draws one.
    handed: Vec<Version>,
    /// The code of the one handed to it last, drawn or not.
    given: Option<abi::BlobId>,
    _heard: [Subscription; 2],
}

impl Running {
    fn stopped(&self, cx: &App) -> bool {
        let standin = self.seat.read(cx).standin();
        standin.is_some_and(|standin| !standin.loading)
    }

    /// Whether it lays asking out: nothing to say of one that has yet to open.
    fn lays_ask_out(&self, cx: &App) -> Option<bool> {
        let seat = self.seat.read(cx);
        let opened = seat.tree().map(|_| seat.lays_ask_out());
        match self.stopped(cx) {
            true => Some(false),
            false => opened,
        }
    }
}

/// Where Spotlight is drawn: the window it opened over, how wide and tall its list may be, and how
/// that window draws a row.
#[derive(Clone)]
pub(crate) struct Shown {
    pub(crate) over: WindowKey,
    pub(crate) window: AnyWindowHandle,
    pub(crate) body: (f32, f32),
    pub(crate) rows: SpotlightRows,
}

#[derive(Clone)]
struct Fed {
    number: u64,
    of: ListFor,
    /// The row picked until the person goes to another; none for the first the view places.
    start: Option<u64>,
    rows: Rc<HashMap<u64, SpotRow>>,
    out: Out,
    lists: SpotlightLists,
}

/// What of a list waits for a network to answer its text: the rows that may give way to one still to
/// come, which are those an earlier text found and each act while the thing it is done to may still be
/// found, and whether any network has yet to answer.
#[derive(Clone, Debug, Default)]
struct Out {
    unsure: Rc<HashSet<u64>>,
    any: bool,
}

/// The list as the view laid it out: the rows it placed, from the first on, and where each was last
/// drawn, from the list's first line down. The view says where a row stands, so only a draw knows
/// its place.
pub(crate) struct Laid {
    pub(crate) of: ListFor,
    pub(crate) order: Vec<u64>,
    pub(crate) places: Rc<RefCell<HashMap<u64, Bounds<Pixels>>>>,
    /// Its rows are of more than one network, and each says which it is of.
    pub(crate) names_networks: bool,
    /// The agents came up, and the picked one is still to be brought in sight.
    pub(crate) comes_up: Cell<bool>,
    start: Option<u64>,
    at: HashMap<u64, usize>,
    rows: Rc<HashMap<u64, SpotRow>>,
    out: Out,
}

impl Laid {
    pub(crate) fn row(&self, number: u64) -> Option<&SpotRow> {
        self.rows.get(&number)
    }

    /// How many rows stand before it; none for one the list does not hold.
    pub(crate) fn at(&self, number: u64) -> Option<usize> {
        self.at.get(&number).copied()
    }

    pub(crate) fn asks(&self) -> bool {
        matches!(self.of, ListFor::Ask { .. })
    }

    /// The row picked, or the one a list starts at where none is, or the one that was is not in it.
    pub(crate) fn picked(&self, pick: Option<u64>) -> Option<u64> {
        pick.filter(|row| self.at.contains_key(row)).or(self.start)
    }

    pub(crate) fn has_the_row_enter_runs(&self, pick: Option<u64>) -> bool {
        let is_theirs = pick.is_some_and(|row| self.at.contains_key(&row));
        let is_found = match &self.start {
            Some(start) => !self.out.unsure.contains(start),
            None => !self.out.any,
        };
        is_theirs | is_found
    }

    /// The row a step from the picked one, which it stays on at either end.
    pub(crate) fn step(&self, pick: Option<u64>, down: bool) -> Option<u64> {
        let at = self.at(self.picked(pick)?)?;
        let to = match down {
            true => at + 1,
            false => at.checked_sub(1)?,
        };
        self.order.get(to).copied()
    }
}

pub(crate) struct SpotlightView {
    nets: Entity<Slice<Vec<Net>>>,
    prefs: Entity<Slice<Prefs>>,
    offers: Entity<Derived<Offers>>,
    running: Option<Running>,
    /// The app's own, beside a picked one that lays no asking out.
    for_ask: Option<Running>,
    /// What the person picked when this last settled for a view; none before it first did.
    settled_for: Option<Option<SpotlightFrom>>,
    /// The code of the one picked last taken, whether it could run or not.
    took: Option<abi::BlobId>,
    /// The version kept on this device, or the picked view's code, on its way.
    reading: Option<Task<()>>,
    /// The version of the picked one kept on this device.
    kept: Option<abi::BlobId>,
    numbers: RandomState,
    last: u64,
    listed: Option<ForTheView>,
    /// Handed over and not laid out yet, the newest last; the one laid out stays.
    fed: Vec<Fed>,
    laid: Option<Rc<Laid>>,
    shown: Option<Shown>,
    _following: Subscription,
}

impl SpotlightView {
    pub(crate) fn new(
        nets: Entity<Slice<Vec<Net>>>,
        known: Entity<Known>,
        prefs: Entity<Slice<Prefs>>,
        cx: &mut Context<Self>,
    ) -> Self {
        let sources = (nets.clone(), known, prefs.clone());
        let offers = cx.new(|cx| {
            let read = move |reads: &Reads| Offers::read(&sources.0, &sources.1, &sources.2, reads);
            Derived::new(read, cx)
        });
        let following = cx.observe(&offers, |this, _, cx| {
            this.follow(cx);
            cx.notify();
        });
        Self {
            nets,
            prefs,
            offers,
            running: None,
            for_ask: None,
            settled_for: None,
            took: None,
            reading: None,
            kept: None,
            numbers: RandomState::new(),
            last: 0,
            listed: None,
            fed: Vec::new(),
            laid: None,
            shown: None,
            _following: following,
        }
    }

    /// Makes the view ready, before Spotlight first opens.
    pub(crate) fn start(&mut self, cx: &mut Context<Self>) {
        if self.settled_for.is_none() {
            self.settle(cx);
        }
    }

    fn follow(&mut self, cx: &mut Context<Self>) {
        let Some(settled_for) = &self.settled_for else {
            return;
        };
        match *settled_for == self.offers.read(cx).get().picked {
            true => self.take_what_is_listed(cx),
            false => self.settle(cx),
        }
    }

    fn settle(&mut self, cx: &mut Context<Self>) {
        let picked = self.offers.read(cx).get().picked.clone();
        self.settled_for = Some(picked.clone());
        (self.took, self.reading) = (None, None);
        let Some(from) = picked else {
            return self.run_the_apps_own(cx);
        };
        let kept = async move { spotlight_view::kept(&from).await };
        self.reading = Some(spawn_on_runtime(cx, kept, Self::kept_here));
        if self.running.is_some() {
            self.stand_in(cx);
        }
    }

    /// The version of the picked one kept on this device, where there is one.
    fn kept_here(&mut self, kept: Option<Version>, cx: &mut Context<Self>) {
        self.reading = None;
        self.kept = kept.as_ref().map(|version| version.code);
        if let Some(version) = kept {
            self.run(version, cx);
        }
        self.take_what_is_listed(cx);
    }

    /// Takes the version the picked view's network lists now, where it is another than the last
    /// taken. While the picked view has no version to run, the app's own stands in.
    fn take_what_is_listed(&mut self, cx: &mut Context<Self>) {
        let picked = self.settled_for.clone().flatten();
        let Some(from) = picked.filter(|_| self.reading.is_none()) else {
            return;
        };
        let listed = match &self.offers.read(cx).get().theirs {
            Theirs::Lists(offered) if offered.view.asks_more.is_empty() => Some(offered.view.code),
            _ => None,
        };
        let anew = listed.filter(|(code, _)| self.took != Some(*code));
        let nets = self.nets.read(cx).get().iter();
        let mut theirs = nets.filter(|net| net.session.read(cx).get().chain == from.chain);
        let network = theirs.next().map(|net| net.network.clone());
        let (Some(code), Some(network)) = (anew, network) else {
            return self.stand_in(cx);
        };
        let read = async move { network.view_code(code).await };
        let came = move |this: &mut Self, read, cx: &mut Context<Self>| this.came(code.0, read, cx);
        self.reading = Some(spawn_on_runtime(cx, read, came));
        self.stand_in(cx);
    }

    /// What the picked view's network answered for the code it lists.
    fn came(&mut self, code: abi::BlobId, read: views::Read, cx: &mut Context<Self>) {
        self.reading = None;
        match read {
            Ok(Some((bytes, _))) => {
                self.run(Version { code, bytes }, cx);
                self.take_what_is_listed(cx);
            }
            Ok(None) => self.stand_in(cx),
            Err(why) => {
                tracing::warn!(target: "ducktape::app", ?why, "the picked Spotlight's new version did not come");
                self.stand_in(cx);
            }
        }
    }

    /// Runs the app's own unless what runs is what the person picked.
    fn stand_in(&mut self, cx: &mut Context<Self>) {
        let picked = self.settled_for.as_ref().and_then(Option::as_ref);
        let runs = self.running.as_ref().and_then(|it| it.from.as_ref());
        if runs != picked {
            self.run_the_apps_own(cx);
        }
    }

    /// Runs `version` of the picked one, unless it is no view that may lay Spotlight out: then
    /// what ran goes on.
    fn run(&mut self, version: Version, cx: &mut Context<Self>) {
        self.took = Some(version.code);
        if !may_lay_out(&version.bytes) {
            return;
        }
        let from = self.settled_for.clone().flatten();
        let bytes = version.bytes.clone();
        match &mut self.running {
            Some(running) if running.from == from => {
                if running.given != Some(version.code) {
                    running.given = Some(version.code);
                    running.handed.push(version);
                    running.seat.read(cx).give(bytes);
                }
            }
            _ => self.seat(from, bytes, vec![version], cx),
        }
    }

    fn run_the_apps_own(&mut self, cx: &mut Context<Self>) {
        let runs = matches!(&self.running, Some(running) if running.from.is_none());
        if !runs {
            self.seat(None, spotlight_view::carried(), Vec::new(), cx);
        }
    }

    fn seat(
        &mut self,
        from: Option<SpotlightFrom>,
        code: Blob,
        handed: Vec<Version>,
        cx: &mut Context<Self>,
    ) {
        self.running = Some(Self::seated(from, code, handed, cx));
        self.have_ask_laid_out(cx);
        self.start_the_list_over(cx);
    }

    fn seated(
        from: Option<SpotlightFrom>,
        code: Blob,
        handed: Vec<Version>,
        cx: &mut Context<Self>,
    ) -> Running {
        let seat = cx.new(|cx| Seat::apart(spotlight_view::NAME, code, cx));
        let heard = [
            cx.subscribe(&seat, |this, seat, turn: &Turn, cx| {
                this.heard(&seat, turn, cx)
            }),
            cx.observe(&seat, |this, _, cx| {
                this.have_ask_laid_out(cx);
                cx.notify();
            }),
        ];
        Running {
            from,
            seat,
            given: handed.last().map(|version| version.code),
            handed,
            _heard: heard,
        }
    }

    /// Another view lays out what the window lists from now on.
    fn start_the_list_over(&mut self, cx: &mut Context<Self>) {
        self.laid = None;
        self.place(cx);
        self.hand_over(cx);
        cx.notify();
    }

    fn asks(&self) -> bool {
        self.listed.as_ref().is_some_and(ForTheView::asks)
    }

    /// The window lists what a text found, not whom to ask, nor nothing yet.
    pub(crate) fn lists_what_was_found(&self) -> bool {
        matches!(self.listed, Some(ForTheView::Found(_)))
    }

    /// The one that lays out what the window lists now.
    fn in_front(&self) -> Option<&Running> {
        let for_ask = self.for_ask.as_ref().filter(|_| self.asks());
        for_ask.or(self.running.as_ref())
    }

    /// While the person asks, the app's own lays that out beside a picked one that does not. One
    /// that has yet to open is waited for.
    fn have_ask_laid_out(&mut self, cx: &mut Context<Self>) {
        let picked = self.running.as_ref().filter(|it| it.from.is_some());
        let lays_it_out = picked.map_or(Some(true), |picked| picked.lays_ask_out(cx));
        match (lays_it_out, self.for_ask.is_some()) {
            (Some(true), true) => self.for_ask = None,
            (Some(false), false) if self.asks() => {
                let own = Self::seated(None, spotlight_view::carried(), Vec::new(), cx);
                self.for_ask = Some(own);
            }
            _ => return,
        }
        if self.asks() {
            self.start_the_list_over(cx);
        }
    }

    /// Spotlight opened over a window, or that window's size moved.
    pub(crate) fn show(&mut self, shown: Shown, cx: &mut Context<Self>) {
        let opens = self.shown.as_ref().map(|was| was.over) != Some(shown.over);
        self.shown = Some(shown);
        if opens {
            (self.laid, self.listed) = (None, None);
            self.fed.clear();
        }
        self.place(cx);
        if !opens {
            return;
        }
        match self.settled_for.is_some() {
            true => self.take_what_is_listed(cx),
            false => self.settle(cx),
        }
        cx.notify();
    }

    /// Spotlight is no longer drawn over the window it opened over.
    pub(crate) fn hide(&mut self, over: WindowKey, cx: &mut Context<Self>) {
        if self.shown.as_ref().is_some_and(|shown| shown.over == over) {
            self.shown = None;
            self.place(cx);
        }
    }

    fn place(&self, cx: &mut Context<Self>) {
        let in_front = self.in_front().map(|running| running.seat.entity_id());
        for running in [&self.running, &self.for_ask].into_iter().flatten() {
            let is_in_front = Some(running.seat.entity_id()) == in_front;
            let shown = self.shown.clone().filter(|_| is_in_front);
            running.seat.update(cx, |seat, cx| {
                let placed = Placed {
                    hidden: shown.is_none(),
                    ..Placed::default()
                };
                seat.set_placed(placed, cx);
                if let Some(shown) = shown {
                    seat.set_spotlight_rows(shown.rows, cx);
                    seat.place(shown.window, Some(shown.body), true, cx);
                }
            });
        }
    }

    /// What the window lists, for the view to lay out.
    pub(crate) fn feed(&mut self, listed: &ForTheView, cx: &mut Context<Self>) {
        if self.listed.as_ref() == Some(listed) {
            return;
        }
        let turned = self.asks() != listed.asks();
        self.listed = Some(listed.clone());
        self.last += 1;
        if turned | self.stopped(cx).is_some() {
            self.fed.clear();
        }
        self.fed.push(self.numbered(listed, cx));
        self.have_ask_laid_out(cx);
        match turned {
            true => self.start_the_list_over(cx),
            false => self.hand_over(cx),
        }
    }

    fn hand_over(&self, cx: &mut Context<Self>) {
        let (Some(running), Some(fed)) = (self.in_front(), self.fed.last()) else {
            return;
        };
        let feed = SpotlightFeed {
            number: fed.number,
            lists: fed.lists.clone(),
        };
        (running.seat).update(cx, |seat, cx| seat.set_spotlight(feed, cx));
    }

    fn numbered(&self, listed: &ForTheView, cx: &App) -> Fed {
        let mut rows = Numbering {
            numbers: &self.numbers,
            recent: &self.prefs.read(cx).get().spotlight_recent,
            t: Tongue::of(cx),
            rows: HashMap::new(),
        };
        let (lists, start, out) = match listed {
            ForTheView::Found(found) => {
                let (found, out) = rows.found(found);
                (SpotlightLists::Found(Arc::new(found)), None, out)
            }
            ForTheView::Ask(ask) => {
                let (ask, out) = rows.ask(ask);
                let start = ask.to;
                (SpotlightLists::Ask(Arc::new(ask)), start, out)
            }
        };
        Fed {
            number: self.last,
            of: listed.of(),
            start,
            rows: Rc::new(rows.rows),
            out,
            lists,
        }
    }

    fn heard(&mut self, seat: &Entity<Seat>, turn: &Turn, cx: &mut Context<Self>) {
        for intent in &turn.0 {
            let is_in_front = self.in_front().is_some_and(|it| it.seat == *seat);
            match intent {
                Intent::LaidOut(number) if is_in_front => self.laid_out(*number, cx),
                Intent::Seated => {
                    self.keep_what_runs(cx);
                    self.have_ask_laid_out(cx);
                }
                _ => {}
            }
        }
    }

    fn laid_out(&mut self, number: u64, cx: &mut Context<Self>) {
        let Some(tree) = self.tree(cx) else {
            return;
        };
        self.fed.retain(|fed| fed.number >= number);
        let Some(fed) = self.fed.first().filter(|fed| fed.number == number) else {
            return;
        };
        let mut order = tree.read(cx).spotlight_rows();
        order.retain(|row| fed.rows.contains_key(row));
        let mut chains = (order.iter()).filter_map(|row| fed.rows.get(row)?.chain());
        let first = chains.next();
        let of_several = chains.any(|chain| Some(chain) != first);
        let start = fed.start.filter(|row| order.contains(row));
        let was = self.laid.as_ref().filter(|laid| laid.of == fed.of);
        let is_up = was.is_some_and(|laid| !laid.comes_up.get());
        let choosing = ListFor::Ask { choosing: true };
        self.laid = Some(Rc::new(Laid {
            of: fed.of.clone(),
            places: Rc::default(),
            names_networks: of_several & matches!(fed.of, ListFor::Text(_)),
            comes_up: Cell::new((fed.of == choosing) & !is_up),
            start: start.or_else(|| order.first().copied()),
            at: order
                .iter()
                .enumerate()
                .map(|(at, row)| (*row, at))
                .collect(),
            order,
            rows: fed.rows.clone(),
            out: fed.out.clone(),
        }));
        self.redraw_rows(cx);
        cx.notify();
    }

    /// A version is kept once its first tree is drawn, so none that does not open is ever started from.
    fn keep_what_runs(&mut self, cx: &mut Context<Self>) {
        let Some(running) = &mut self.running else {
            return;
        };
        let seat = running.seat.read(cx);
        let drawn = (running.handed.iter()).position(|version| seat.draws(&version.bytes));
        let (Some(at), Some(from)) = (drawn, &running.from) else {
            return;
        };
        let version = running.handed.drain(..=at).next_back();
        if let Some(version) = version.filter(|version| self.kept != Some(version.code)) {
            self.kept = Some(version.code);
            spotlight_view::keep(from, &version);
        }
    }

    pub(crate) fn laid(&self) -> Option<&Rc<Laid>> {
        self.laid.as_ref()
    }

    pub(crate) fn tree(&self, cx: &App) -> Option<Entity<ViewTree>> {
        self.in_front()?.seat.read(cx).tree()
    }

    /// Whose view stopped, where the one that runs did: none for the app's own.
    pub(crate) fn stopped(&self, cx: &App) -> Option<Option<&SpotlightFrom>> {
        let running = self.in_front()?;
        running.stopped(cx).then_some(running.from.as_ref())
    }

    /// Starts the app's own view over, after it stopped.
    pub(crate) fn start_over(&self, cx: &App) {
        if let Some(running) = self.in_front() {
            running.seat.read(cx).give(spotlight_view::carried());
        }
    }

    fn redraw_rows(&self, cx: &mut Context<Self>) {
        if let Some(tree) = self.tree(cx) {
            tree.update(cx, |tree, cx| tree.redraw_spotlight_rows(cx));
        }
    }

    /// What Settings › Spotlight lists: the app's own, then each network's a person can pick, and
    /// the one they picked wherever it is from.
    pub(crate) fn choices(&self, reads: &Reads) -> Vec<Choice> {
        let offers = reads.read(&self.offers).get();
        let running = self.running.as_ref();
        let runs = |from: Option<&SpotlightFrom>| {
            running.is_some_and(|running| running.from.as_ref() == from)
        };
        let outdated = running.is_some_and(|it| reads.read(&it.seat).outdated().is_some());
        let picked = offers.picked.as_ref();
        let line = |from: &SpotlightFrom, name: &Phrase, says: &Phrase| Choice {
            from: Some(from.clone()),
            name: name.clone(),
            says_of_itself: says.clone(),
            picked: false,
            runs: false,
            hindered: None,
        };
        let mut choices = vec![Choice {
            from: None,
            name: Phrase::default(),
            says_of_itself: carried_spotlight_says_of_itself(),
            picked: picked.is_none(),
            runs: runs(None),
            hindered: None,
        }];
        let listed: Option<&Offered> = match &offers.theirs {
            Theirs::Lists(offered) => Some(offered),
            _ => None,
        };
        let picks = (offers.every.iter())
            .filter(|offered| offered.view.asks_more.is_empty() | (listed == Some(offered)));
        choices.extend(
            picks.map(|Offered { from, view }| line(from, &view.name, &view.says_of_itself)),
        );
        let Some(picked) = picked else {
            return choices;
        };
        let theirs = listed.map(|offered| &offered.from);
        let at = (choices.iter()).position(|one| theirs.is_some() & (one.from.as_ref() == theirs));
        let at = at.unwrap_or_else(|| {
            let name = Phrase::as_is("Spotlight");
            choices.push(line(picked, &name, &Phrase::default()));
            choices.len() - 1
        });
        let runs = runs(Some(picked));
        choices[at].picked = true;
        choices[at].runs = runs;
        choices[at].hindered = match &offers.theirs {
            Theirs::Elsewhere => Some(Hindered::Elsewhere),
            Theirs::ListsNoMore => Some(Hindered::ListedNoMore),
            Theirs::Lists(offered) => match offered.view.asks_more.first() {
                Some(more) => Some(Hindered::AsksFor(*more)),
                None if runs & outdated => Some(Hindered::DidNotOpen),
                None => (!runs).then_some(Hindered::Coming),
            },
            Theirs::Unsaid => (!runs).then_some(Hindered::Coming),
        };
        choices
    }
}

/// The rows of one list, each under a number of its own, which it keeps for as long as the app runs:
/// made of what it runs, with a seed no network can know, so none can have a row take another's place.
struct Numbering<'a> {
    numbers: &'a RandomState,
    recent: &'a SpotlightRecent,
    t: Tongue,
    rows: HashMap<u64, SpotRow>,
}

impl Numbering<'_> {
    fn number(&mut self, row: &SpotRow, key: &str) -> u64 {
        let mut number = self.numbers.hash_one((row.chain(), key));
        while self.rows.contains_key(&number) {
            number = number.wrapping_add(1);
        }
        self.rows.insert(number, row.clone());
        number
    }

    fn row(&mut self, row: &SpotRow) -> SpotlightRow {
        let key = row.spot.key();
        let ran = self.recent.standing(row.chain(), &key);
        let network = row.network.as_ref().map(|network| network.label.clone());
        SpotlightRow {
            row: self.number(row, &key),
            title: row.title.to_string(),
            also: row.also.to_string(),
            meta: row.meta.to_string(),
            kind: row.kind.said(self.t).to_string(),
            network: network.unwrap_or_default(),
            app: matches!(row.spot, Spot::Open(_)),
            used: ran.map_or(0, |(_, times)| u32::try_from(times).unwrap_or(u32::MAX)),
            last_used: ran.and_then(|(at, _)| u32::try_from(at).ok()),
        }
    }

    fn found(&mut self, found: &Found) -> (SpotlightFound, Out) {
        let mut sources = Vec::with_capacity(found.sources.len());
        let mut unsure = HashSet::new();
        let unsettled = found.sources.iter().any(|source| source.unsettled);
        for source in &found.sources {
            let mut sections = Vec::with_capacity(source.sections.len());
            for section in &source.sections {
                let title = section
                    .title
                    .as_ref()
                    .map(|title| title.said(self.t).into());
                let rows: Vec<SpotlightRow> =
                    section.rows.iter().map(|row| self.row(row)).collect();
                let earlier = source.earlier & title.is_some();
                let is_unsure =
                    |row: &SpotRow| earlier | (unsettled & matches!(row.spot, Spot::Act(_)));
                let numbered = section.rows.iter().zip(&rows);
                unsure.extend(
                    numbered
                        .filter(|(row, _)| is_unsure(row))
                        .map(|(_, row)| row.row),
                );
                sections.push(SpotlightSection {
                    title: title.unwrap_or_default(),
                    rows,
                });
            }
            sources.push(SpotlightSource {
                in_front: source.in_front,
                searching: source.searching,
                missed: source.missed,
                sections,
                earlier: source.earlier,
            });
        }
        let out = Out {
            unsure: Rc::new(unsure),
            any: (found.sources.iter()).any(|source| source.searching | source.earlier),
        };
        let text = found.text.clone();
        (SpotlightFound { text, sources }, out)
    }

    fn ask(&mut self, ask: &Askable) -> (SpotlightAsk, Out) {
        let mut to = None;
        let mut networks = Vec::with_capacity(ask.networks.len());
        for on in &ask.networks {
            let agents = match &on.agents {
                None => SpotlightAgents::Reading,
                Some(Err(why)) => SpotlightAgents::Unread(why.clone()),
                Some(Ok(agents)) => {
                    let mut rows = Vec::with_capacity(agents.len());
                    for agent in agents {
                        let row = self.row(agent);
                        if ask.to.as_ref() == Some(&agent.picked()) {
                            to = Some(row.row);
                        }
                        rows.push(row);
                    }
                    SpotlightAgents::These(rows)
                }
            };
            networks.push(SpotlightAskable {
                network: on.network.clone(),
                agents,
            });
        }
        let out = Out {
            any: ask.networks.iter().any(|on| on.agents.is_none()),
            ..Out::default()
        };
        let stands = match &ask.stands {
            Asking::Typing => SpotlightAsked::NotSent,
            Asking::Sending { .. } => SpotlightAsked::Sending,
            Asking::Refused(why) => SpotlightAsked::Refused(why.clone()),
            Asking::Unknown { .. } => SpotlightAsked::InDoubt,
        };
        let ask = SpotlightAsk {
            networks,
            to,
            choosing: ask.choosing,
            stands,
        };
        (ask, out)
    }
}

#[cfg(test)]
mod tests;
