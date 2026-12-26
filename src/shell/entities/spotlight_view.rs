//! The view that lays Spotlight's list out, one for the whole app: the one the person picked from a
//! network (Settings › Spotlight), or the app's own. What is found is handed to it numbered, and
//! the list stands as it laid the last one out, whole, until it has laid out the next.
//!
//! The view runs on a network of its own that reaches no node (`Seat::apart`), so nothing it is
//! handed leaves it. A picked one's new versions come from the network it was picked from, and the
//! last that ran is kept on this device.
use super::spotlight::Found;
use super::{Derived, Known, Net, Prefs, Reads, Slice, SpotRow, spawn_on_runtime};
use crate::shell::WindowKey;
use ducktape_host::backend::SpotlightFrom;
use ducktape_host::backend::blobs::Blob;
use ducktape_host::backend::spotlight_view::{self, Version};
use ducktape_host::backend::views;
use ducktape_host::locale::Tongue;
use ducktape_host::render::ViewTree;
use ducktape_host::render::spotlight::SpotlightRows;
use ducktape_host::runtime::{
    Intent, Placed, ProgramList, Seat, Ships, SpotlightFeed, SpotlightOffer, Turn, may_lay_out,
};
use gpui_kit::{
    AnyWindowHandle, App, AppContext as _, Bounds, Context, Entity, Pixels, Subscription, Task,
};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasher as _, RandomState};
use std::rc::Rc;
use std::sync::Arc;
use view_wire::methods::{
    Capability, SpotlightFound, SpotlightRow, SpotlightSection, SpotlightSource,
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
    Lists(Offered),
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
                    Some(offered) => Theirs::Lists(offered.clone()),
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
    pub(crate) name: String,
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
    text: String,
    rows: Rc<HashMap<u64, SpotRow>>,
    out: Out,
    found: Arc<SpotlightFound>,
}

/// What of a list waits for a network to answer its text: the rows an earlier text found, and whether
/// any network has yet to.
#[derive(Clone, Debug, Default)]
struct Out {
    earlier: Rc<HashSet<u64>>,
    any: bool,
}

/// The list as the view laid it out for `text`: the rows it placed, from the first on, and where
/// each was last drawn, from the list's first line down. The view says where a row stands, so only
/// a draw knows its place.
pub(crate) struct Laid {
    pub(crate) text: String,
    pub(crate) order: Vec<u64>,
    pub(crate) places: Rc<RefCell<HashMap<u64, Bounds<Pixels>>>>,
    /// Its rows are of more than one network.
    pub(crate) names_networks: bool,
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

    /// The row picked, or the first where none is, or the one that was is not in this list.
    pub(crate) fn picked(&self, pick: Option<u64>) -> Option<u64> {
        let listed = pick.filter(|row| self.at.contains_key(row));
        listed.or_else(|| self.order.first().copied())
    }

    /// Whether Enter has its row: the one the person went to, or the first once `text` found it, not
    /// an earlier one. With no row, whether none is still to come.
    pub(crate) fn has_the_row_enter_runs(&self, pick: Option<u64>) -> bool {
        let is_theirs = pick.is_some_and(|row| self.at.contains_key(&row));
        let is_found = match self.order.first() {
            Some(first) => !self.out.earlier.contains(first),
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
    found: Option<Rc<Found>>,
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
            settled_for: None,
            took: None,
            reading: None,
            kept: None,
            numbers: RandomState::new(),
            last: 0,
            found: None,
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
        let seat = cx.new(|cx| Seat::apart(spotlight_view::NAME, code, cx));
        let heard = [
            cx.subscribe(&seat, |this, _, turn: &Turn, cx| this.heard(turn, cx)),
            cx.observe(&seat, |_, _, cx| cx.notify()),
        ];
        self.running = Some(Running {
            from,
            seat,
            given: handed.last().map(|version| version.code),
            handed,
            _heard: heard,
        });
        self.laid = None;
        self.place(cx);
        self.hand_over(cx);
        cx.notify();
    }

    /// Spotlight opened over a window, or that window's size moved.
    pub(crate) fn show(&mut self, shown: Shown, cx: &mut Context<Self>) {
        let opens = self.shown.as_ref().map(|was| was.over) != Some(shown.over);
        self.shown = Some(shown);
        self.place(cx);
        if !opens {
            return;
        }
        (self.laid, self.found) = (None, None);
        self.fed.clear();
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
        let Some(running) = &self.running else {
            return;
        };
        let shown = self.shown.clone();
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

    /// What was found, for the view to lay out.
    pub(crate) fn feed(&mut self, found: &Rc<Found>, cx: &mut Context<Self>) {
        if self.found.as_ref() == Some(found) {
            return;
        }
        self.found = Some(found.clone());
        self.last += 1;
        if self.stopped(cx).is_some() {
            self.fed.clear();
        }
        self.fed.push(self.numbered(found, cx));
        self.hand_over(cx);
    }

    fn hand_over(&self, cx: &mut Context<Self>) {
        let (Some(running), Some(fed)) = (&self.running, self.fed.last()) else {
            return;
        };
        let feed = SpotlightFeed {
            number: fed.number,
            found: fed.found.clone(),
        };
        (running.seat).update(cx, |seat, cx| seat.set_spotlight(feed, cx));
    }

    /// Each row under a number of its own, which it keeps for as long as the app runs: made of
    /// what it runs, with a seed no network can know, so none can have a row take another's place.
    fn numbered(&self, found: &Found, cx: &App) -> Fed {
        let t = Tongue::of(cx);
        let recent = &self.prefs.read(cx).get().spotlight_recent;
        let mut rows = HashMap::new();
        let mut number = |row: &SpotRow, key: &str| {
            let mut number = self.numbers.hash_one((row.chain(), key));
            while rows.contains_key(&number) {
                number = number.wrapping_add(1);
            }
            rows.insert(number, row.clone());
            number
        };
        let mut numbered = |row: &SpotRow| {
            let key = row.spot.key();
            let ran = recent.standing(row.chain(), &key);
            let network = row.network.as_ref().map(|network| network.label.clone());
            SpotlightRow {
                row: number(row, &key),
                title: row.title.to_string(),
                meta: row.meta.to_string(),
                kind: row.kind.of(t).to_string(),
                network: network.unwrap_or_default(),
                app: matches!(row.spot, super::Spot::Open(_)),
                used: ran.map_or(0, |(_, times)| u32::try_from(times).unwrap_or(u32::MAX)),
                last_used: ran.and_then(|(at, _)| u32::try_from(at).ok()),
            }
        };
        let mut sources = Vec::with_capacity(found.sources.len());
        let mut earlier = HashSet::new();
        for source in &found.sources {
            let mut sections = Vec::with_capacity(source.sections.len());
            for section in &source.sections {
                let title = section.title.map(|title| title.said(t).to_string());
                let rows: Vec<SpotlightRow> = section.rows.iter().map(&mut numbered).collect();
                if source.earlier & title.is_some() {
                    earlier.extend(rows.iter().map(|row| row.row));
                }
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
        let text = found.text.clone();
        Fed {
            number: self.last,
            found: Arc::new(SpotlightFound {
                text: text.clone(),
                sources,
            }),
            text,
            rows: Rc::new(rows),
            out: Out {
                earlier: Rc::new(earlier),
                any: (found.sources.iter()).any(|source| source.searching | source.earlier),
            },
        }
    }

    fn heard(&mut self, turn: &Turn, cx: &mut Context<Self>) {
        for intent in &turn.0 {
            match intent {
                Intent::LaidOut(number) => self.laid_out(*number, cx),
                Intent::Seated => self.keep_what_runs(cx),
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
        let names_networks = chains.any(|chain| Some(chain) != first);
        self.laid = Some(Rc::new(Laid {
            text: fed.text.clone(),
            places: Rc::default(),
            names_networks,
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
        self.running.as_ref()?.seat.read(cx).tree()
    }

    /// Whose view stopped, where the one that runs did: none for the app's own.
    pub(crate) fn stopped(&self, cx: &App) -> Option<Option<&SpotlightFrom>> {
        let running = self.running.as_ref()?;
        let standin = running.seat.read(cx).standin();
        let stopped = standin.is_some_and(|standin| !standin.loading);
        stopped.then_some(running.from.as_ref())
    }

    /// Starts the app's own view over, after it stopped.
    pub(crate) fn start_over(&self, cx: &App) {
        if let Some(running) = &self.running {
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
        let line = |from: &SpotlightFrom, name: &str| Choice {
            from: Some(from.clone()),
            name: name.to_owned(),
            picked: false,
            runs: false,
            hindered: None,
        };
        let mut choices = vec![Choice {
            from: None,
            name: String::new(),
            picked: picked.is_none(),
            runs: runs(None),
            hindered: None,
        }];
        let listed = match &offers.theirs {
            Theirs::Lists(offered) => Some(offered),
            _ => None,
        };
        let picks = (offers.every.iter())
            .filter(|offered| offered.view.asks_more.is_empty() | (listed == Some(offered)));
        choices.extend(picks.map(|offered| line(&offered.from, &offered.view.name)));
        let Some(picked) = picked else {
            return choices;
        };
        let theirs = listed.map(|offered| &offered.from);
        let at = (choices.iter()).position(|one| theirs.is_some() & (one.from.as_ref() == theirs));
        let at = at.unwrap_or_else(|| {
            choices.push(line(picked, "Spotlight"));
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

#[cfg(test)]
mod tests;
