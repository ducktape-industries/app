//! The frames a seat's view places (`wire::Node::Embed`): one seat for each, by the node's
//! path, running the view that opens its link, placed in its box and let go with the node.
use super::Seat;
use crate::runtime::{AuthoredPath, Intent, Network, Turn};
use gpui_kit::{AnyWindowHandle, App, AppContext as _, Context, Entity, Subscription};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use view_wire as wire;

pub const MOST_NESTED: u32 = 1;

const FIRST_FRAME_INSTANCE: u64 = 1 << 48;

pub type Opener = Rc<dyn Fn(&str, &App) -> Option<(&'static str, Option<String>)>>;

#[derive(Clone, Debug, PartialEq)]
pub enum Framed {
    Seated(Entity<Seat>),
    Card(String),
}

pub(super) struct Parent {
    pub(super) network: Arc<Network>,
    pub(super) opener: Option<Opener>,
    pub(super) program: &'static str,
    pub(super) depth: u32,
    pub(super) props: Option<Vec<u8>>,
    pub(super) keys_free: bool,
}

struct Frame {
    link: String,
    program: &'static str,
    instance: u64,
    seat: Entity<Seat>,
    placed: Option<((f32, f32), bool)>,
    _turns: Subscription,
}

#[derive(Default)]
pub(super) struct Frames {
    seated: HashMap<AuthoredPath, Frame>,
    cards: HashMap<AuthoredPath, String>,
}

pub(super) fn wanted(root: &wire::Node) -> Vec<(AuthoredPath, String)> {
    let mut wanted = Vec::new();
    crate::render::walk_authored_paths(root, None, &mut Vec::new(), &mut |node, path| {
        if let wire::Node::Embed { link, .. } = node {
            wanted.push((path.clone(), link.clone()));
        }
    });
    wanted
}

impl Frames {
    pub(super) fn shown(&self) -> HashMap<AuthoredPath, Framed> {
        let seated = self
            .seated
            .iter()
            .map(|(path, frame)| (path.clone(), Framed::Seated(frame.seat.clone())));
        let cards = self
            .cards
            .iter()
            .map(|(path, link)| (path.clone(), Framed::Card(link.clone())));
        seated.chain(cards).collect()
    }

    pub(super) fn reconcile(
        &mut self,
        wanted: Vec<(AuthoredPath, String)>,
        parent: &Parent,
        cx: &mut Context<Seat>,
    ) -> Option<HashMap<AuthoredPath, Framed>> {
        let nothing_framed = wanted.is_empty() && self.seated.is_empty() && self.cards.is_empty();
        if nothing_framed {
            return None;
        }
        let before = self.shown();
        let mut last = Vec::new();
        let kept: HashSet<AuthoredPath> = wanted.iter().map(|(path, _)| path.clone()).collect();
        let gone: Vec<AuthoredPath> = (self.seated.keys())
            .filter(|path| !kept.contains(*path))
            .cloned()
            .collect();
        for path in gone {
            if let Some(frame) = self.seated.remove(&path) {
                last.extend(let_go(frame, cx));
            }
        }
        self.cards.retain(|path, _| kept.contains(path));
        for (path, link) in wanted {
            self.frame(path, link, parent, &mut last, cx);
        }
        if !last.is_empty() {
            cx.emit(Turn(last));
        }
        let after = self.shown();
        (before != after).then_some(after)
    }

    fn frame(
        &mut self,
        path: AuthoredPath,
        link: String,
        parent: &Parent,
        last: &mut Vec<Intent>,
        cx: &mut Context<Seat>,
    ) {
        let Some((program, route)) = opening(&link, parent, cx) else {
            if let Some(frame) = self.seated.remove(&path) {
                last.extend(let_go(frame, cx));
            }
            self.cards.insert(path, link);
            return;
        };
        self.cards.remove(&path);
        let unmoved = self
            .seated
            .get(&path)
            .is_some_and(|frame| frame.link == link);
        if unmoved {
            return;
        }
        let same_view = self
            .seated
            .get(&path)
            .is_some_and(|frame| frame.program == program);
        let routed = same_view.then_some(route.as_ref()).flatten();
        if let (Some(route), Some(frame)) = (routed, self.seated.get_mut(&path)) {
            crate::runtime::route_to(&parent.network, program, frame.instance, route.clone());
            frame.link = link;
            return;
        }
        if let Some(frame) = self.seated.remove(&path) {
            last.extend(let_go(frame, cx));
        }
        let frame = seat(program, route, link, parent, cx);
        self.seated.insert(path, frame);
    }

    pub(super) fn place(
        &mut self,
        placed: &crate::render::FramePlaced,
        window: AnyWindowHandle,
        in_front: bool,
        in_sight: bool,
        cx: &mut App,
    ) {
        let Some(frame) = self.seated.get_mut(&placed.path) else {
            return;
        };
        frame.placed = Some((placed.body, placed.visible));
        place_frame(frame, window, in_front, in_sight, cx);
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

    pub(super) fn set_props(&self, props: &[u8], cx: &mut App) {
        for frame in self.seated.values() {
            let props = props.to_vec();
            frame.seat.update(cx, |seat, cx| seat.set_props(props, cx));
        }
    }

    pub(super) fn set_keys_free(&self, keys_free: bool, cx: &mut App) {
        for frame in self.seated.values() {
            frame
                .seat
                .update(cx, |seat, cx| seat.set_keys_free(keys_free, cx));
        }
    }

    pub(super) fn hide_all(&mut self, cx: &mut App) -> Vec<Intent> {
        let frames: Vec<Frame> = self.seated.drain().map(|(_, frame)| frame).collect();
        self.cards.clear();
        frames
            .into_iter()
            .flat_map(|frame| let_go(frame, cx))
            .collect()
    }
}

fn opening(link: &str, parent: &Parent, cx: &App) -> Option<(&'static str, Option<String>)> {
    let nested_as_deep_as_frames_go = parent.depth >= MOST_NESTED;
    if nested_as_deep_as_frames_go {
        return None;
    }
    let (program, route) = parent.opener.as_ref()?(link, cx)?;
    let same_kind_as_its_parent = program == parent.program;
    (!same_kind_as_its_parent).then_some((program, route))
}

fn seat(
    program: &'static str,
    route: Option<String>,
    link: String,
    parent: &Parent,
    cx: &mut Context<Seat>,
) -> Frame {
    static NEXT: AtomicU64 = AtomicU64::new(FIRST_FRAME_INSTANCE);
    let instance = NEXT.fetch_add(1, Ordering::Relaxed);
    if let Some(route) = route {
        crate::runtime::route_to(&parent.network, program, instance, route);
    }
    let network = parent.network.clone();
    let seat = cx.new(|cx| Seat::on(network, program, instance, cx));
    let (opener, depth) = (parent.opener.clone(), parent.depth + 1);
    let (props, keys_free) = (parent.props.clone(), parent.keys_free);
    seat.update(cx, |seat, cx| {
        seat.sit_in_a_frame(opener, depth);
        seat.set_keys_free(keys_free, cx);
        if let Some(props) = props {
            seat.set_props(props, cx);
        }
    });
    let _turns = cx.subscribe(&seat, |_, _, turn: &Turn, cx| {
        let passed: Vec<Intent> = (turn.0.iter())
            .filter(|intent| passes_up_from_a_frame(intent))
            .cloned()
            .collect();
        if !passed.is_empty() {
            cx.emit(Turn(passed));
        }
    });
    Frame {
        link,
        program,
        instance,
        seat,
        placed: None,
        _turns,
    }
}

fn passes_up_from_a_frame(intent: &Intent) -> bool {
    match intent {
        Intent::OpenLink(_)
        | Intent::OpenWindow(_)
        | Intent::OpenPaneBehind(_)
        | Intent::OpenPaneInFront(_)
        | Intent::OpenArtifact(_)
        | Intent::Show(_)
        | Intent::Notified => true,
        Intent::Badge(_)
        | Intent::Title(_)
        | Intent::Seated
        | Intent::Float(_)
        | Intent::Unfloat
        | Intent::Showing(_)
        | Intent::Item(..)
        | Intent::CloseItem(_) => false,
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

fn let_go(frame: Frame, cx: &mut App) -> Vec<Intent> {
    let last = frame.seat.update(cx, |seat, cx| seat.hide(cx));
    let tree = frame.seat.read(cx).tree();
    if let Some(tree) = tree {
        tree.update(cx, |tree, cx| tree.release(cx));
    }
    last.into_iter().filter(passes_up_from_a_frame).collect()
}

#[cfg(test)]
mod tests;
