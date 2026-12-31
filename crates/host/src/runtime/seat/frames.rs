//! The frames a seat's view places (`wire::Node::Embed`): one seat each by the node's path, seated once
//! its box first shows, running the view its link opens, handed its `given`, its asks carried to `on_ask` and its
//! stop to `on_stopped` once; undrawn on its way to another place, hidden out of sight, closed with its node and let go
//! once nothing asked of its view is under way.
use super::{Seat, Settled, Until};
use crate::render::{KeysHome, OnNow};
use crate::runtime::{AuthoredPath, Intent, Network, Props, Turn};
use crate::session::TextSize;
use futures::future::LocalBoxFuture;
use gpui_kit::{AnyWindowHandle, App, AppContext as _, Context, Entity, Subscription};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use view_wire as wire;
use wire::methods::{FrameLayout, Framing};

pub const MOST_NESTED: u32 = 2;

const FIRST_FRAME_INSTANCE: u64 = 1 << 48;

pub type Opener = Rc<dyn Fn(&str, &App) -> Option<(&'static str, Option<String>)>>;

#[derive(Clone, Debug, PartialEq)]
pub enum Framed {
    Seated(Entity<Seat>),
    Card(String),
    Asleep { shows_load: bool },
}

#[derive(Clone, Default)]
pub(super) struct Nesting {
    depth: u32,
    composing: Vec<&'static str>,
}

impl Nesting {
    fn child(&self, parent: &'static str, body: bool) -> Self {
        let mut composing = Vec::new();
        if body {
            composing.extend_from_slice(&self.composing);
            composing.push(parent);
        }
        Self {
            depth: self.depth + 1,
            composing,
        }
    }

    /// Only a chain of body frames all the way to the screen shows its own load.
    pub(super) fn is_part_of_screen(&self) -> bool {
        self.composing.len() == self.depth as usize
    }
}

pub(super) struct Parent {
    pub(super) network: Arc<Network>,
    pub(super) opener: Option<Opener>,
    pub(super) program: &'static str,
    pub(super) nesting: Nesting,
    pub(super) props: Option<Props>,
    pub(super) key: Option<Vec<u8>>,
    pub(super) keys_free: bool,
    pub(super) keys_home: Option<KeysHome>,
    pub(super) text_size: Option<TextSize>,
    pub(super) web_covered: bool,
    pub(super) wait: Option<crate::motion::Wait>,
}

impl Parent {
    fn has_it_wait_too(&self, seat: &Entity<Seat>, is_a_part: bool, cx: &mut App) {
        if let Some(wait) = self.wait.clone().filter(|_| is_a_part) {
            seat.update(cx, |seat, cx| seat.waits_anew(wait, cx));
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Wanted {
    link: String,
    body: bool,
    given: Vec<u8>,
    on_ask: Option<u32>,
    on_stopped: Option<u32>,
    layout: FrameLayout,
}

impl Wanted {
    fn framing(&self) -> Framing {
        Framing {
            given: self.given.clone(),
            hears: self.on_ask.is_some(),
            layout: self.layout,
        }
    }
}

struct Frame {
    link: String,
    body: bool,
    program: &'static str,
    instance: u64,
    seat: Entity<Seat>,
    placed: Option<((f32, f32), bool)>,
    on_ask: Option<u32>,
    on_stopped: Option<u32>,
    stop_told: bool,
    asks: BTreeMap<u64, u64>,
    _heard: [Subscription; 3],
}

/// A frame no view runs in yet, for its box has not shown.
struct Asleep {
    wanted: Wanted,
    was_laid_out_of_sight: bool,
}

#[derive(Default)]
pub(super) struct Frames {
    seated: HashMap<AuthoredPath, Frame>,
    cards: HashMap<AuthoredPath, String>,
    asleep: HashMap<AuthoredPath, Asleep>,
    /// Frames whose node went while something asked of their view was under way, each until that is done.
    leaving: Vec<Frame>,
}

/// The programs `tree` frames, by the path each stands at.
pub(super) fn wanted(tree: &crate::render::ViewTree) -> Vec<(AuthoredPath, Wanted)> {
    let of = |node: &wire::Node| match node {
        wire::Node::Embed {
            link,
            body,
            given,
            on_ask,
            on_stopped,
            flows,
            fits,
            ..
        } => Some(Wanted {
            link: link.clone(),
            body: *body,
            given: given.clone(),
            on_ask: *on_ask,
            on_stopped: *on_stopped,
            layout: FrameLayout::of(*flows, *fits),
        }),
        _ => None,
    };
    let framed = tree.embeds().into_iter();
    framed
        .filter_map(|(path, node)| Some((path, of(node)?)))
        .collect()
}

impl Frames {
    pub(super) fn shown(&self, nesting: &Nesting) -> HashMap<AuthoredPath, Framed> {
        let seated = self
            .seated
            .iter()
            .map(|(path, frame)| (path.clone(), Framed::Seated(frame.seat.clone())));
        let cards = self
            .cards
            .iter()
            .map(|(path, link)| (path.clone(), Framed::Card(link.clone())));
        let asleep = self.asleep.iter().map(|(path, frame)| {
            let shows_load = frame.wanted.body && nesting.is_part_of_screen();
            (path.clone(), Framed::Asleep { shows_load })
        });
        seated.chain(cards).chain(asleep).collect()
    }

    pub(super) fn reconcile(
        &mut self,
        wanted: Vec<(AuthoredPath, Wanted)>,
        parent: &Parent,
        cx: &mut Context<Seat>,
    ) -> Option<HashMap<AuthoredPath, Framed>> {
        let nothing_framed = wanted.is_empty()
            && self.seated.is_empty()
            && self.cards.is_empty()
            && self.asleep.is_empty();
        if nothing_framed {
            return None;
        }
        let before = self.shown(&parent.nesting);
        let mut last = Vec::new();
        let kept: HashSet<AuthoredPath> = wanted.iter().map(|(path, _)| path.clone()).collect();
        let gone: Vec<AuthoredPath> = (self.seated.keys())
            .filter(|path| !kept.contains(*path))
            .cloned()
            .collect();
        for path in gone {
            if let Some(frame) = self.seated.remove(&path) {
                self.let_go(frame, &mut last, cx);
            }
        }
        self.cards.retain(|path, _| kept.contains(path));
        self.asleep.retain(|path, _| kept.contains(path));
        for (path, wanted) in wanted {
            if self.seated.contains_key(&path) {
                self.frame(path, wanted, parent, &mut last, cx);
                continue;
            }
            if opening(&wanted.link, wanted.body, parent, cx).is_none() {
                self.asleep.remove(&path);
                self.cards.insert(path, wanted.link);
                continue;
            }
            self.cards.remove(&path);
            let was_laid_out_of_sight =
                (self.asleep.get(&path)).is_some_and(|asleep| asleep.was_laid_out_of_sight);
            self.asleep.insert(
                path,
                Asleep {
                    wanted,
                    was_laid_out_of_sight,
                },
            );
        }
        if !last.is_empty() {
            cx.emit(Turn(last));
        }
        let after = self.shown(&parent.nesting);
        (before != after).then_some(after)
    }

    fn frame(
        &mut self,
        path: AuthoredPath,
        wanted: Wanted,
        parent: &Parent,
        last: &mut Vec<Intent>,
        cx: &mut Context<Seat>,
    ) {
        let Some((program, route)) = opening(&wanted.link, wanted.body, parent, cx) else {
            if let Some(frame) = self.seated.remove(&path) {
                self.let_go(frame, last, cx);
            }
            self.cards.insert(path, wanted.link);
            return;
        };
        self.cards.remove(&path);
        let same_role = self
            .seated
            .get_mut(&path)
            .filter(|frame| frame.body == wanted.body);
        if let Some(frame) = same_role {
            if frame.link == wanted.link {
                frame.reframe(&wanted, cx);
                return;
            }
            if frame.program == program
                && let Some(route) = &route
            {
                let network = &parent.network;
                crate::runtime::route_to(network, program, frame.instance, route.clone());
                if leaves(&frame.link, &wanted.link) {
                    (frame.seat)
                        .update(cx, |seat, cx| seat.goes_elsewhere(Until::ItHeardWhere, cx));
                    parent.has_it_wait_too(&frame.seat, wanted.body, cx);
                }
                frame.link = wanted.link.clone();
                frame.reframe(&wanted, cx);
                return;
            }
        }
        if let Some(frame) = self.seated.remove(&path) {
            self.let_go(frame, last, cx);
        }
        let frame = seat(program, route, path.clone(), wanted, parent, cx);
        self.seated.insert(path, frame);
    }

    pub(super) fn asked(
        &mut self,
        path: &AuthoredPath,
        instance: u64,
        child: Option<u64>,
        cx: &mut App,
    ) -> Option<(u32, Option<u64>)> {
        let is_it = |frame: &&mut Frame| frame.instance == instance;
        let placed = self.seated.get_mut(path).filter(is_it);
        let is_placed = placed.is_some();
        let frame = placed.or_else(|| self.leaving.iter_mut().find(|frame| is_it(frame)))?;
        let Some(handler) = frame.on_ask.filter(|_| is_placed) else {
            if let Some(child) = child {
                (frame.seat).update(cx, |seat, cx| seat.frame_answered(child, None, cx));
            }
            return None;
        };
        let Some(child) = child else {
            return Some((handler, None));
        };
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let ask = NEXT.fetch_add(1, Ordering::Relaxed);
        frame.asks.insert(ask, child);
        Some((handler, Some(ask)))
    }

    pub(super) fn stopped(&mut self, path: &AuthoredPath, instance: u64) -> Option<u32> {
        let placed = self.seated.get_mut(path);
        let frame = placed.filter(|frame| frame.instance == instance)?;
        let first = !std::mem::replace(&mut frame.stop_told, true);
        frame.on_stopped.filter(|_| first)
    }

    pub(super) fn answer(&mut self, ask: u64, answer: Option<Vec<u8>>, cx: &mut App) {
        let found = (self.every_frame())
            .find_map(|frame| Some((frame.asks.remove(&ask)?, frame.seat.clone())));
        if let Some((child, seat)) = found {
            seat.update(cx, |seat, cx| seat.frame_answered(child, answer, cx));
        }
    }

    pub(super) fn forget_unheard(&mut self, heard: &BTreeSet<u64>, cx: &mut App) {
        for frame in self.every_frame() {
            let unheard: Vec<u64> = (frame.asks.keys())
                .filter(|ask| !heard.contains(ask))
                .copied()
                .collect();
            for ask in unheard {
                if let Some(child) = frame.asks.remove(&ask) {
                    (frame.seat).update(cx, |seat, cx| seat.frame_answered(child, None, cx));
                }
            }
        }
    }

    pub(super) fn place(
        &mut self,
        placed: &crate::render::FramePlaced,
        window: AnyWindowHandle,
        (in_front, in_sight): (bool, bool),
        parent: &Parent,
        cx: &mut Context<Seat>,
    ) -> bool {
        let path = &placed.path;
        let wakes = placed.visible && self.asleep.contains_key(path);
        if wakes {
            self.wake(path, parent, cx);
        }
        if let Some(asleep) = self.asleep.get_mut(path) {
            asleep.was_laid_out_of_sight = true;
        }
        if let Some(frame) = self.seated.get_mut(path) {
            frame.placed = Some((placed.body, placed.visible));
            place_frame(frame, window, in_front, in_sight, cx);
        }
        wakes
    }

    pub(super) fn have_come(&self, cx: &App) -> bool {
        let mut asleep = self.asleep.values();
        let is_none_yet_to_wake =
            asleep.all(|frame| !frame.wanted.body || frame.was_laid_out_of_sight);
        is_none_yet_to_wake && (self.bodies_in_sight()).all(|(_, seat)| seat.read(cx).has_come())
    }

    pub(super) fn bodies_in_sight(&self) -> impl Iterator<Item = (&AuthoredPath, &Entity<Seat>)> {
        (self.seated.iter())
            .filter(|(_, frame)| frame.body && frame.placed.is_some_and(|(_, visible)| visible))
            .map(|(path, frame)| (path, &frame.seat))
    }

    fn wake(&mut self, path: &AuthoredPath, parent: &Parent, cx: &mut Context<Seat>) {
        let Some(Asleep { wanted, .. }) = self.asleep.remove(path) else {
            return;
        };
        let mut last = Vec::new();
        self.frame(path.clone(), wanted, parent, &mut last, cx);
        if !last.is_empty() {
            cx.emit(Turn(last));
        }
    }

    pub(super) fn place_all(
        &self,
        window: AnyWindowHandle,
        in_front: bool,
        in_sight: bool,
        cx: &mut App,
    ) {
        for frame in self.seated.values() {
            place_frame(frame, window, in_front, in_sight, cx);
        }
    }

    pub(super) fn set_props(&self, props: &Props, parent: &Parent, cx: &mut App) {
        for frame in &self.leaving {
            (frame.seat).update(cx, |seat, cx| seat.set_props(props.clone(), cx));
        }
        for frame in self.seated.values() {
            let starts_again =
                (frame.seat).update(cx, |seat, cx| seat.set_props(props.clone(), cx));
            let place = opening(&frame.link, frame.body, parent, cx).and_then(|(_, route)| route);
            if let Some(route) = place.filter(|_| starts_again) {
                crate::runtime::route_to(&parent.network, frame.program, frame.instance, route);
            }
        }
    }

    pub(super) fn set_key(&self, key: &[u8], cx: &mut App) {
        for frame in self.seated.values().chain(&self.leaving) {
            let key = key.to_vec();
            frame.seat.update(cx, |seat, cx| seat.set_key(key, cx));
        }
    }

    pub(super) fn set_keys_free_in(&self, home: &Option<KeysHome>, keys_free: bool, cx: &mut App) {
        for frame in self.seated.values() {
            let home = home.clone();
            (frame.seat).update(cx, |seat, cx| seat.set_keys_free_in(home, keys_free, cx));
        }
    }

    pub(super) fn set_text_size(&self, text_size: Option<TextSize>, cx: &mut App) {
        for frame in self.seated.values() {
            frame
                .seat
                .update(cx, |seat, cx| seat.set_text_size(text_size, cx));
        }
    }

    pub(super) fn set_web_covered(&self, covered: bool, cx: &mut App) {
        for frame in self.seated.values() {
            frame
                .seat
                .update(cx, |seat, cx| seat.set_web_covered(covered, cx));
        }
    }

    pub(super) fn hold_a_device(&self, cx: &App) -> bool {
        (self.seated.values()).any(|frame| {
            let seat = frame.seat.read(cx);
            seat.holds_a_device(cx) || seat.goes_on_unseen(cx)
        })
    }

    pub(super) fn seat_the_view(&self, instance: u64, cx: &App) -> bool {
        (self.seated.values()).any(|frame| frame.seat.read(cx).seats_the_view(instance, cx))
    }

    pub(super) fn go_on(&self, cx: &App) -> Option<OnNow> {
        let go_on = (self.seated.values()).filter_map(|frame| frame.seat.read(cx).goes_on());
        go_on.reduce(OnNow::and)
    }

    pub(super) fn are_in_a_call(&self, cx: &App) -> bool {
        (self.seated.values()).any(|frame| frame.seat.read(cx).is_in_a_call(cx))
    }

    pub(super) fn quit(&self, cx: &mut App) -> Vec<LocalBoxFuture<'static, ()>> {
        (self.seated.values().chain(&self.leaving))
            .flat_map(|frame| frame.seat.update(cx, |seat, cx| seat.quit(cx)))
            .collect()
    }

    pub(super) fn put_by(&self, cx: &mut App) {
        for frame in self.seated.values() {
            frame.seat.update(cx, |seat, cx| seat.put_by(cx));
        }
    }

    pub(super) fn in_front_again(&self, cx: &mut App) {
        for frame in self.seated.values() {
            frame.seat.update(cx, |seat, cx| seat.in_front_again(cx));
        }
    }

    fn every_frame(&mut self) -> impl Iterator<Item = &mut Frame> {
        self.seated.values_mut().chain(self.leaving.iter_mut())
    }

    /// The embedder's pane closed: what each frame says in its last update, beside where it stands. The frames stay, unseen,
    /// until their embedder ends: one may ask it for something still.
    pub(super) fn close_all(&mut self, cx: &mut App) -> Vec<(AuthoredPath, u64, Vec<Intent>)> {
        self.cards.clear();
        self.asleep.clear();
        for frame in &self.leaving {
            (frame.seat).update(cx, |seat, _| seat.goes_with_its_embedder());
        }
        (self.seated.iter())
            .map(|(path, frame)| {
                let last = frame.seat.update(cx, |seat, cx| seat.close(true, cx));
                (path.clone(), frame.instance, last)
            })
            .collect()
    }

    pub(super) fn are_unfinished(&self, cx: &App) -> bool {
        let mut frames = self.seated.values().chain(&self.leaving);
        frames.any(|frame| frame.seat.read(cx).is_unfinished(cx))
    }

    pub(super) fn end_all(&mut self, cx: &mut App) {
        let seated = self.seated.drain().map(|(_, frame)| frame);
        for frame in seated.chain(self.leaving.drain(..)) {
            frame.seat.update(cx, |seat, cx| {
                seat.end(cx);
                seat.gives_its_view_back();
            });
        }
    }

    pub(super) fn let_go_of_those_over(&mut self, cx: &App) {
        self.leaving.retain(|frame| !frame.seat.read(cx).is_over());
    }

    /// `frame`'s node is gone, and with it the handler that heard its asks.
    fn let_go(&mut self, frame: Frame, last: &mut Vec<Intent>, cx: &mut App) {
        let said = frame.seat.update(cx, |seat, cx| seat.hide(cx));
        for intent in said {
            match intent {
                Intent::FrameAsk(Some(ask), ..) => {
                    (frame.seat).update(cx, |seat, cx| seat.frame_answered(ask, None, cx));
                }
                other if passes_up_from_a_frame(&other) => last.push(other),
                _ => {}
            }
        }
        if !frame.seat.read(cx).is_over() {
            self.leaving.push(frame);
        }
    }
}

/// Whether `to` is another place than `from`: neither lies within the other, as a message lies in its room.
fn leaves(from: &str, to: &str) -> bool {
    let is_within = |inner: &str, outer: &str| {
        let rest = inner.strip_prefix(outer.trim_end_matches('/'));
        rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
    };
    !is_within(to, from) && !is_within(from, to)
}

impl Frame {
    fn reframe(&mut self, wanted: &Wanted, cx: &mut App) {
        if self.on_ask != wanted.on_ask && wanted.on_ask.is_none() {
            for (_, child) in std::mem::take(&mut self.asks) {
                (self.seat).update(cx, |seat, cx| seat.frame_answered(child, None, cx));
            }
        }
        self.on_ask = wanted.on_ask;
        self.on_stopped = wanted.on_stopped;
        let framing = wanted.framing();
        (self.seat).update(cx, |seat, cx| seat.set_framed(framing, cx));
    }
}

fn opening(
    link: &str,
    body: bool,
    parent: &Parent,
    cx: &App,
) -> Option<(&'static str, Option<String>)> {
    if !body && parent.nesting.depth >= MOST_NESTED {
        return None;
    }
    let (program, route) = parent.opener.as_ref()?(link, cx)?;
    if program == parent.program || (body && parent.nesting.composing.contains(&program)) {
        return None;
    }
    Some((program, route))
}

/// The number of a seat that is no pane's: a frame's, or one that stands apart.
pub(super) fn next_instance() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(FIRST_FRAME_INSTANCE);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

fn seat(
    program: &'static str,
    route: Option<String>,
    path: AuthoredPath,
    wanted: Wanted,
    parent: &Parent,
    cx: &mut Context<Seat>,
) -> Frame {
    let instance = next_instance();
    if let Some(route) = route {
        crate::runtime::route_to(&parent.network, program, instance, route);
    }
    let network = parent.network.clone();
    let seat = cx.new(|cx| Seat::on(network, program, instance, cx));
    let opener = parent.opener.clone();
    let nesting = parent.nesting.child(parent.program, wanted.body);
    let (props, keys_free) = (parent.props.clone(), parent.keys_free);
    let keys_home = parent.keys_home.clone();
    let key = parent.key.clone();
    let text_size = parent.text_size;
    let web_covered = parent.web_covered;
    let framing = wanted.framing();
    seat.update(cx, |seat, cx| {
        seat.sit_in_a_frame(opener, nesting);
        seat.set_keys_free_in(keys_home, keys_free, cx);
        seat.set_text_size(text_size, cx);
        seat.set_web_covered(web_covered, cx);
        seat.set_framed(framing, cx);
        if let Some(key) = key {
            seat.set_key(key, cx);
        }
        if let Some(props) = props {
            seat.set_props(props, cx);
        }
    });
    parent.has_it_wait_too(&seat, wanted.body, cx);
    let turns = cx.subscribe(&seat, move |embedder, _, turn: &Turn, cx| {
        let passed = embedder.a_frame_said((&path, instance), turn.0.clone(), cx);
        if !passed.is_empty() {
            cx.emit(Turn(passed));
        }
    });
    let settles = cx.subscribe(&seat, |embedder, _, _: &Settled, cx| {
        embedder.a_frame_settled(cx);
    });
    let comes = cx.observe(&seat, |embedder, _, cx| embedder.comes_once_it_is_whole(cx));
    Frame {
        link: wanted.link,
        body: wanted.body,
        program,
        instance,
        seat,
        placed: None,
        on_ask: wanted.on_ask,
        on_stopped: wanted.on_stopped,
        stop_told: false,
        asks: BTreeMap::new(),
        _heard: [turns, settles, comes],
    }
}

pub(super) fn passes_up_from_a_frame(intent: &Intent) -> bool {
    match intent {
        Intent::OpenLink(_)
        | Intent::OpenLinkFrom(..)
        | Intent::OpenWindow(_)
        | Intent::OpenPane(_)
        | Intent::OpenCard(_)
        | Intent::OpenAside(_)
        | Intent::Show(_)
        | Intent::Haptic(_)
        | Intent::Notified
        | Intent::Failed(_) => true,
        Intent::Badge(_)
        | Intent::OpenHeld(..)
        | Intent::NetworkMark { .. }
        | Intent::NetworkWords { .. }
        | Intent::Title(_)
        | Intent::Seated
        | Intent::Came
        | Intent::Float(_)
        | Intent::Unfloat
        | Intent::Navigate(_)
        | Intent::Left(_)
        | Intent::Showing(_)
        | Intent::Item(..)
        | Intent::CloseItem(_)
        | Intent::Trails(_)
        | Intent::Chosen(_)
        | Intent::FrameAsk(..)
        | Intent::FrameAnswer(..)
        | Intent::LaidOut(_)
        | Intent::Create(..)
        | Intent::MeasureText(..)
        | Intent::Stopped(_)
        | Intent::Reveal(_)
        | Intent::GoesOn => false,
    }
}

fn place_frame(
    frame: &Frame,
    window: AnyWindowHandle,
    in_front: bool,
    in_sight: bool,
    cx: &mut App,
) {
    let Some((body, visible)) = frame.placed else {
        return;
    };
    let shows = in_sight && visible;
    frame.seat.update(cx, |seat, cx| {
        seat.place(window, Some(body), in_front, cx);
        seat.show_in_its_frame(shows, cx);
    });
}

#[cfg(test)]
mod tests;
