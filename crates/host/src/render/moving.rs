//! A node's declared motion (`wire::Motion`) on gpui's own animation: its look, scale and turn
//! eased from the ones it had, its place from the one it had on the same ground (its tree, page or
//! sheet, which carries it when the host moves that whole), and what leaves as an inert ghost.
//! A ground whose box changes moves what it holds, so nothing slides on it then. A sheet as tall as
//! what it holds changes because of what it holds, so there a name still goes from place to place.
//! What a node was drawn by last, and the ground it stood on, are asked as the last frame had them: its
//! view may have been taken along since, or given another size, without a drawing of its own.
//! A node is held from the press on it to the release, which the tree hears for it: a click taken by
//! what the node holds keeps the release from the node, and the node may have left by then. A tree out
//! of sight hears no release: the seat that takes it there has it let go.
use super::boundary::{Holds, Lowering, Owned};
use super::deferred::Mask;
use super::*;
use gpui_kit::{
    AbsoluteLength, Animation, AnimationClock, AnimationElement, AnimationExt as _, AnyElement,
    App, Bounds, Canvas, ContentMask, DefiniteLength, DrawnBounds, Edges, ElementId, Fill,
    GlobalElementId, Hsla, InspectorElementId, IntoElement, LayoutId, Length, Moves, Pixels, Point,
    Refineable as _, Rgba, Shows, Size, StyleRefinement, Styled, TransformationMatrix, Visibility,
    Window, canvas, div, ease_in_out, point, px, size,
};
use rt::time::Instant;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::num::NonZeroU32;
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::time::Duration;

type Places = Rc<RefCell<HashMap<AuthoredPath, Placed>>>;
/// Where each container that draws what leaves it stood.
type Stages = Rc<RefCell<HashMap<AuthoredPath, Stood>>>;

/// Colours that a node moves from, each with what it is now, for what stands in that node.
pub(super) type Recoloured = Rc<[(Hsla, Hsla)]>;

/// The node a motion is of: its path, or for one without an id the path of the one that holds it
/// and its place there.
type MotionOf = (AuthoredPath, Option<ElementId>);
type Brought = HashMap<MotionOf, Came>;

/// The names a frame gives (`wire::Moves::name`): the nodes that carry each, and the one a node
/// at a path carries. One that two nodes carry is no one's.
#[derive(Default, PartialEq)]
struct Names {
    met: HashMap<String, HashSet<AuthoredPath>>,
    at: HashMap<AuthoredPath, String>,
}

/// The names as the frame before gave them, told by where they may differ from those of now.
struct Were<'a> {
    now: &'a Names,
    said: Said,
}

/// What the names said of each name and each path that a frame touched, before it did.
#[derive(Default)]
pub(super) struct Said {
    paths: HashMap<String, Option<AuthoredPath>>,
    at: HashMap<AuthoredPath, Option<String>>,
}

/// How a node came to another path: by a name of its own, or along with what holds it.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Carried {
    Itself,
    Along,
}

/// Which way out of a list's sight a row lies.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Side {
    Above,
    Below,
}

/// Where the next drawing of a named node starts from: the box it was drawn in, by the view and the
/// ground it had there, or the edge of its list where the row it stood in is out of sight.
#[derive(Clone)]
enum Start {
    Stood(Box<Placed>),
    Past(Side),
}

/// The box a node was drawn in, told from the one it has now: how far off, and its size where that
/// differs too, and whether its name brought it from there (`wire::Moves::name`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Away {
    by: Point<Pixels>,
    size: Option<Size<Pixels>>,
    brought: bool,
}

/// What a drawing found moving off: from where, and since when.
#[derive(Clone, Copy)]
struct SetOff {
    from: Away,
    since: Instant,
}

const STILL: wire::Timing = wire::Timing {
    duration_ms: 0,
    delay_ms: 0,
    curve: wire::Curve {
        bezier: None,
        spring_damping: None,
        steps: None,
    },
};

const OVER_BEFORE_ANOTHER_FRAME_MS: u32 = 1;

const UNTURNED: [f32; 2] = [1., 0.];
const SETTLED_DECAY: f32 = 7.;
const BISECTIONS: u32 = 24;

pub(super) type Voice = Rc<dyn Fn() -> f32>;

struct Arrival {
    last: u64,
    shown: Shown,
}

/// How far a picture has faded in, and the clock it does so on.
#[derive(Clone, Default)]
pub(super) struct Shown {
    reached: Rc<Cell<f32>>,
    clock: AnimationClock,
}

pub(super) fn fades_in<E: Styled + IntoElement + 'static>(picture: E, shown: Shown) -> AnyElement {
    let Shown { reached, clock } = shown;
    picture
        .with_animation(host_id("arrival"), arrival(), move |picture, now| {
            reached.set(now);
            picture.opacity(now)
        })
        .on_clock(&clock)
        .into_any_element()
}

/// What stood where a picture comes, whole under it for as long as that fades in ([`fades_in`]), so
/// the ground is not seen between the two. The picture's `style` lays it out as before, and the frame
/// that has the picture whole draws none of it.
pub(super) fn stands_under(
    stood: AnyElement,
    style: &StyleRefinement,
    shown: &Shown,
) -> AnyElement {
    let layer = || div().id(host_id("stood")).absolute().inset_0();
    let mut lies = layer();
    lies.style().refine(&StyleRefinement {
        display: style.display,
        flex_direction: style.flex_direction,
        align_items: style.align_items,
        justify_content: style.justify_content,
        padding: style.padding.clone(),
        ..StyleRefinement::default()
    });
    crate::a11y::leaving(lies)
        .child(stood)
        .with_animation(host_id("departure"), arrival(), move |stood, seen| {
            match seen < 1. {
                true => stood,
                false => layer(),
            }
        })
        .on_clock(&shown.clock)
        .into_any_element()
}

fn arrival() -> Animation {
    Animation::new(crate::motion::FADE.duration).with_easing(ease_in_out)
}

/// A frame as it arrives: the tree before, in its styles, the one now, what the frame moved and
/// what the names had said of that.
pub(super) struct Frame<'a> {
    pub(super) was: &'a wire::Held,
    pub(super) was_styled: &'a super::DrawnStyles,
    pub(super) typed: &'a super::copies::Typed,
    pub(super) now: &'a wire::Held,
    pub(super) moved: &'a wire::Moved,
    pub(super) said: Said,
}

#[derive(Default)]
pub(super) struct Moving {
    names: Names,
    waiting: Brought,
    brought: Brought,
    places: Places,
    stages: Stages,
    over_its_fold: Option<AnyElement>,
    ghosts: Vec<Ghost>,
    grounds: Grounds,
    /// How far the scroller now drawn went along with what came or went in it, in this drawing.
    pub(super) taken: Rc<Cell<Pixels>>,
    mask: Mask,
    drawn: bool,
    drawn_before: bool,
    ghosts_made: u64,
    pub(super) draws_ghosts: bool,
    pressed: Option<Pressed>,
    turned: Turned,
    turned_before: Turned,
    pub(super) gone_on: Weak<HashSet<String>>,
    pub(super) presses: super::ripple::Presses,
    folds: super::folding::Folds,
    empty: HashSet<AuthoredPath>,
    pub(super) formers: HashMap<AuthoredPath, super::folding::Former>,
    pub(super) inks: Option<super::dust::Inks>,
    pub(super) wait: Option<crate::motion::Wait>,
}

/// The node held down, by its `motion_key` and its path.
struct Pressed {
    on: u64,
    path: AuthoredPath,
}

/// The nodes with a name that a tree came to hold and those it lost, from one drawing to the next.
#[derive(Default)]
struct Turned {
    came: HashSet<AuthoredPath>,
    left: HashSet<AuthoredPath>,
}

/// What one owner of the tree plays, from one drawing of it to the next.
#[derive(Default)]
pub(super) struct Played {
    seen: HashMap<MotionOf, Seen>,
    arrivals: HashMap<(AuthoredPath, u64), Arrival>,
    pub(super) ripples: super::ripple::Ripples,
    walk: u64,
}

/// What is known of a node that a name took to another path, for the next drawing alone.
#[derive(Default)]
struct Came {
    seen: Option<Seen>,
    from: Option<Start>,
}

#[derive(Clone)]
struct Seen {
    look: Arc<StyleRefinement>,
    looks: Track<Play>,
    places: Track<Slide>,
    last: u64,
    pressed: bool,
}

/// What a node plays, from the frame that began it to the one that begins another, and its clock.
#[derive(Clone)]
struct Track<P> {
    play: Option<P>,
    clock: AnimationClock,
}

#[derive(Clone)]
struct Slide {
    from: Away,
    timing: wire::Timing,
}

#[derive(Clone)]
struct Play {
    from: Arc<StyleRefinement>,
    by: [f32; 2],
    turn: [f32; 2],
    timing: wire::Timing,
    reached: Rc<Cell<f32>>,
}

struct Pose {
    look: Arc<StyleRefinement>,
    by: [f32; 2],
    turn: [f32; 2],
}

/// Where something was drawn, or where the last frame had it.
#[derive(Clone, Copy)]
enum Stood {
    AsDrawn(DrawnBounds),
    InTheLastFrame(Bounds<Pixels>),
}

#[derive(Clone)]
struct Placed {
    rests: Stood,
    drawn: Bounds<Pixels>,
    extent: super::extent::Extent,
    ground: Rc<Ground>,
    within: Bounds<Pixels>,
    /// Where in the layer over its tree it lay, where it was drawn there.
    over: Option<super::deferred::Rank>,
    moved: Option<SetOff>,
    /// How far from where it rests the last drawing had it.
    off: Point<Pixels>,
    painted: Painted,
}

/// What nodes are placed by: the box of their tree, or of the page or the sheet around them. A node
/// keeps which it stood on and not where that lay, since a box changes without a drawing of all that
/// stands on it.
#[derive(Default)]
struct Ground {
    /// What a page or a sheet stands on itself, and what it holds does once it is no ground any more.
    around: Option<Rc<Ground>>,
    lies: Cell<Option<Lies>>,
    /// As the last frame had it, while the draw going on places what stands on it.
    was: Cell<Option<Lies>>,
}

/// Where a ground lies.
#[derive(Clone, Copy)]
struct Lies {
    /// By the layout, wherever it is drawn.
    laid: Bounds<Pixels>,
    drawn: Stood,
    /// It is a sheet as tall as what it holds.
    fitted: bool,
}

/// A tree's own ground, and by its path that of a page on its way and of each sheet in it.
#[derive(Clone, Default)]
struct Grounds {
    own: Rc<Ground>,
    within: Rc<RefCell<HashMap<AuthoredPath, Rc<Ground>>>>,
}

/// The container a ghost is drawn in, by where it stands now and where it stood as the node left.
struct Holder {
    path: AuthoredPath,
    stage: Stood,
}

/// Where a frame painted a node: over the whole window, or in what holds it.
#[derive(Clone, Copy)]
enum Painted {
    Nowhere,
    Over,
    In(DrawnBounds),
}

/// A node drawn leaving, in the container that held it (`holder`), or over the tree where none that
/// stands did. One a name took to a row its list may not draw (`to`) gives way as soon as it is drawn
/// there.
struct Ghost {
    copied: super::copies::Copied,
    styles: super::DrawnStyles,
    path: AuthoredPath,
    placed: Placed,
    holder: Option<Holder>,
    to: Option<AuthoredPath>,
    leaves: Leaves,
    reached: Rc<Cell<f32>>,
    clock: AnimationClock,
    dust: Option<(wire::Timing, super::dust::Clouded)>,
    id: u64,
    done: Rc<Cell<bool>>,
    owned: Weak<RefCell<Owned>>,
}

struct Leaves {
    past: Option<Side>,
    pose: StyleRefinement,
    by: [f32; 2],
    turn: [f32; 2],
    timing: wire::Timing,
    within: Option<Bounds<Pixels>>,
}

struct Place {
    path: AuthoredPath,
    from: Option<Start>,
    goes: Option<wire::Timing>,
    slides: Option<wire::Timing>,
    extent: super::extent::Extent,
    grounds: Grounds,
    taken: Rc<Cell<Pixels>>,
    layer: Option<super::deferred::Portal>,
    places: Places,
    folds: super::folding::Folds,
}

struct Shifted<E> {
    child: Option<E>,
    laid: Option<(AnyElement, LayoutId)>,
    posed: Option<Posed>,
    by: [f32; 2],
    turn: [f32; 2],
    round: Option<Round>,
    slides: Option<(Away, f32)>,
    at: Point<Pixels>,
    place: Option<Place>,
    line: bool,
    over: Option<Mask>,
    ends: Option<Rc<Cell<bool>>>,
    fold: Option<super::folding::Fold>,
    scrolled: ([f32; 2], [f32; 2]),
    within: Option<Bounds<Pixels>>,
    gives_way_to: Option<(AuthoredPath, Places)>,
}

impl<E> Shifted<E> {
    fn still(child: E) -> Self {
        Self {
            child: Some(child),
            laid: None,
            posed: None,
            by: [0.; 2],
            turn: UNTURNED,
            round: None,
            slides: None,
            at: Point::default(),
            place: None,
            line: false,
            over: None,
            ends: None,
            fold: None,
            scrolled: ([0.; 2], UNTURNED),
            within: None,
            gives_way_to: None,
        }
    }
}

/// A laid out element drawn off its place, in what holds it or over the whole window.
struct Posed {
    drawn: AnyElement,
    over: Option<AnyElement>,
    laid: LayoutId,
    at: Point<Pixels>,
    turned: TransformationMatrix,
    cut: Option<Bounds<Pixels>>,
    folded: Option<Bounds<Pixels>>,
}

struct Swing {
    from: Arc<StyleRefinement>,
    to: Arc<StyleRefinement>,
    by_from: [f32; 2],
    by_to: [f32; 2],
    turn_from: [f32; 2],
    turn_to: [f32; 2],
    /// Its delay tells the person something, so it stands under Reduce Motion too.
    waits: bool,
}

/// Where in the round of a repeat, or how far with a voice or with what plays, a node stands in this
/// drawing of it. It goes on for as long as what it tells of, so the node is an owner, which is drawn
/// again alone.
/// What moves and what rests is `view-wire`'s contract (its README, Movement): opacity, a solid
/// colour the node itself sets, wherever the node and what it holds paint that colour, translate,
/// scale, turn, and an inset in fractions of a side in fractions.
pub(super) struct Round {
    from: Arc<StyleRefinement>,
    to: StyleRefinement,
    colors: Vec<(Hsla, Hsla)>,
    by: [f32; 2],
    by_own: [f32; 2],
    turn: [f32; 2],
    t: f32,
    reach: [f32; 2],
    /// None while what it goes with stands.
    moves: Option<Moves>,
}

/// What a node goes with on and on, other than its own round.
enum With<'a> {
    Voice(&'a wire::methods::LiveTrack),
    /// A video or a picture, by its id.
    Playing(&'a wire::ElementIdWire),
}

impl Turned {
    fn comes(&mut self, path: &AuthoredPath) {
        if !self.left.remove(path) {
            self.came.insert(path.clone());
        }
    }

    fn leaves(&mut self, path: &AuthoredPath) {
        if !self.came.remove(path) {
            self.left.insert(path.clone());
        }
    }

    /// Whether what stands at `path`, or does not, stood there before all this.
    fn stood(&self, path: &[wire::ElementIdWire], stands: bool) -> bool {
        self.left.contains(path) | (stands & !self.came.contains(path))
    }
}

impl Names {
    fn of(root: &wire::Node) -> Self {
        let mut names = Self::default();
        super::walk_authored_paths(root, None, &mut Vec::new(), &mut |node, path| {
            if let Some(name) = name_of(node) {
                names.saw(name, path);
            }
        });
        names
    }

    fn saw(&mut self, name: &str, path: &AuthoredPath) {
        self.at.insert(path.clone(), name.to_owned());
        let met = self.met.entry(name.to_owned()).or_default();
        met.insert(path.clone());
    }

    fn lost(&mut self, name: &str, path: &AuthoredPath) {
        self.at.remove(path);
        let Some(met) = self.met.get_mut(name) else {
            return;
        };
        met.remove(path);
        if met.is_empty() {
            self.met.remove(name);
        }
    }
}

impl Said {
    /// Notes what `names` say of `name` and of `path`, before the frame first moves either.
    fn notes(&mut self, name: &str, path: &AuthoredPath, names: &Names) {
        if !self.paths.contains_key(name) {
            let stood = names.path(name).cloned();
            self.paths.insert(name.to_owned(), stood);
        }
        if !self.at.contains_key(path) {
            let there = names.at.get(path).cloned();
            self.at.insert(path.clone(), there);
        }
    }
}

impl Named for Names {
    fn path(&self, name: &str) -> Option<&AuthoredPath> {
        let met = self.met.get(name)?;
        met.iter().next().filter(|_| met.len() == 1)
    }

    fn name(&self, path: &[wire::ElementIdWire]) -> Option<&String> {
        self.at.get(path).filter(|name| self.path(name).is_some())
    }
}

impl Named for Were<'_> {
    fn path(&self, name: &str) -> Option<&AuthoredPath> {
        match self.said.paths.get(name) {
            Some(path) => path.as_ref(),
            None => self.now.path(name),
        }
    }

    fn name(&self, path: &[wire::ElementIdWire]) -> Option<&String> {
        let name = match self.said.at.get(path) {
            Some(name) => name.as_ref(),
            None => self.now.at.get(path),
        };
        name.filter(|name| self.path(name).is_some())
    }
}

impl Were<'_> {
    /// Where each node a name took elsewhere stood, and where it stands now.
    fn moved(&self) -> HashMap<AuthoredPath, AuthoredPath> {
        let elsewhere = |(name, at): (&String, &Option<AuthoredPath>)| {
            let (at, there) = (at.as_ref()?, self.now.path(name)?);
            (there != at).then(|| (at.clone(), there.clone()))
        };
        self.said.paths.iter().filter_map(elsewhere).collect()
    }
}

trait Named {
    /// Where the one node that carries `name` stands.
    fn path(&self, name: &str) -> Option<&AuthoredPath>;

    /// The name of what stands at `path`.
    fn name(&self, path: &[wire::ElementIdWire]) -> Option<&String>;

    /// Where what stood at `path` stands under the names of `now`, when a name took it elsewhere:
    /// the nearest name that both frames give, its own before one of a node that holds it, says so,
    /// unless a nearer one brought another node there.
    fn across(&self, path: &[wire::ElementIdWire], now: &Names) -> Option<(AuthoredPath, Carried)> {
        let (held, there) = (1..=path.len()).rev().find_map(|held| {
            let name = self.name(&path[..held])?;
            Some((held, now.path(name)?))
        })?;
        let to = [there.as_slice(), &path[held..]].concat();
        let is_anothers = |at: usize| {
            let name = now.name(&to[..at]);
            name.is_some_and(|name| self.path(name).is_some())
        };
        let is_taken = (there.len() + 1..=to.len()).any(is_anothers);
        if is_taken || to == path {
            return None;
        }
        let carried = match held == path.len() && !self.goes_along(path, &to, now) {
            true => Carried::Itself,
            false => Carried::Along,
        };
        Some((to, carried))
    }

    fn goes_along(&self, path: &[wire::ElementIdWire], to: &AuthoredPath, now: &Names) -> bool {
        let Some((last, held_by)) = path.split_last() else {
            return false;
        };
        let along = |(mut holder, _): (AuthoredPath, Carried)| {
            holder.push(last.clone());
            holder == *to
        };
        self.across(held_by, now).is_some_and(along)
    }

    fn goes_itself(&self, path: &AuthoredPath, now: &Names) -> bool {
        matches!(self.across(path, now), Some((_, Carried::Itself)))
    }
}

impl Side {
    /// How far off `at` stands just past this edge of `within`.
    fn past(self, within: Bounds<Pixels>, at: Bounds<Pixels>) -> Point<Pixels> {
        let down = match self {
            Side::Above => within.top() - at.bottom(),
            Side::Below => within.bottom() - at.top(),
        };
        point(px(0.), down)
    }
}

/// Whether a node with an id of its own stands at `path`.
fn stands(tree: &wire::Held, path: &[wire::ElementIdWire]) -> bool {
    (tree.find(path)).is_some_and(|node| node.identity().is_some())
}

/// The names that `frame` moved of `tree`, a holder before what it holds, each with whether all
/// below it moved too.
fn in_document_order<'a>(
    tree: &wire::Held,
    frame: &'a wire::Moved,
) -> impl Iterator<Item = (&'a AuthoredPath, bool)> {
    let own = frame.own().map(|path| (path, false));
    let named = own.chain(frame.anew().map(|path| (path, true)));
    let mut named: Vec<_> = named
        .filter_map(|(path, is_whole)| Some((tree.at(path)?, path, is_whole)))
        .collect();
    named.sort_by(|a, b| a.0.cmp(&b.0));
    named
        .into_iter()
        .map(|(_, path, is_whole)| (path, is_whole))
}

fn stands_in_a_row(tree: &wire::Held, path: &AuthoredPath) -> bool {
    (1..=path.len()).any(|len| tree.row(&path[..len]).is_some())
}

/// Which way `there` lies from `here`, in the list of `tree` that holds them both in rows of its
/// own.
fn side(tree: &wire::Held, here: &AuthoredPath, there: &AuthoredPath) -> Option<Side> {
    let apart = here
        .iter()
        .zip(there)
        .position(|(here, there)| here != there)?;
    let row = |path: &AuthoredPath| tree.row(&path[..=apart]);
    Some(match row(there)? < row(here)? {
        true => Side::Above,
        false => Side::Below,
    })
}

/// The nearest container that held the node at `path` and stands on, by where it stood and where it
/// stands now. None where a layer lies between the two.
fn still_holding<'a>(
    was: &wire::Held,
    path: &'a [wire::ElementIdWire],
    stands_on_at: impl Fn(&[wire::ElementIdWire]) -> Option<AuthoredPath>,
) -> Option<(&'a [wire::ElementIdWire], AuthoredPath)> {
    let held = (1..path.len()).rev().map(|len| &path[..len]);
    let mut held = held.filter(|path| holds(was, path));
    let (holder, now) = held.find_map(|path| Some((path, stands_on_at(path)?)))?;
    let (there, at) = (was.at(holder)?, was.at(path)?);
    let below = &at[there.len()..];
    let lies_over_it = super::index::is_over(was.node_at(&there)?, below);
    (!lies_over_it).then_some((holder, now))
}

pub(super) fn holds(tree: &wire::Held, path: &[wire::ElementIdWire]) -> bool {
    let node = tree.find(path);
    matches!(node, Some(wire::Node::Container(_))) && stands(tree, path)
}

pub(super) fn exits(node: &wire::Node) -> bool {
    let motion = (node.interactivity()).and_then(|held| held.motion.as_deref());
    let exits = motion.is_some_and(|motion| motion.exit.is_some());
    exits & node.identity().is_some()
}

impl Stood {
    fn bounds(self) -> Bounds<Pixels> {
        match self {
            Self::AsDrawn(drawn) => drawn.bounds(),
            Self::InTheLastFrame(bounds) => bounds,
        }
    }

    fn was(self, window: &Window) -> Bounds<Pixels> {
        match self {
            Self::AsDrawn(drawn) => drawn.was(window),
            Self::InTheLastFrame(bounds) => bounds,
        }
    }

    /// Whether the last frame had it no more, though it was drawn before.
    fn was_dropped(self, window: &Window) -> bool {
        match self {
            Self::AsDrawn(drawn) => drawn.was_dropped(window),
            Self::InTheLastFrame(_) => false,
        }
    }

    /// Where the layout had it in the last frame, for what was drawn.
    fn was_laid_at(self, window: &Window) -> Option<Point<Pixels>> {
        match self {
            Self::AsDrawn(drawn) => Some(drawn.was_laid_at(window)),
            Self::InTheLastFrame(_) => None,
        }
    }
}

impl Ground {
    /// Tells where the draw going on has it, before anything that stands on it is placed.
    fn lies_at(&self, bounds: Bounds<Pixels>, fitted: bool, window: &Window) {
        let stood = |lies: Lies| Lies {
            drawn: Stood::InTheLastFrame(lies.drawn.was(window)),
            ..lies
        };
        let was = self.was.get();
        self.was.set(was.or_else(|| self.lies.get().map(stood)));
        self.lies.set(Some(Lies {
            laid: laid_box(bounds, window),
            drawn: Stood::AsDrawn(window.drawn_bounds(bounds)),
            fitted,
        }));
    }

    /// Tells that all that stands on it is placed, as it is once the first of that is painted.
    fn holds_all(&self) {
        self.was.set(None);
    }

    /// Where the last frame had what stood on it then.
    fn stood(&self, window: &Window) -> Option<Lies> {
        let lies = self.was.get().or(self.lies.get())?;
        let around = self.around.as_ref();
        match around.filter(|_| lies.drawn.was_dropped(window)) {
            Some(around) => around.stood(window),
            None => Some(lies),
        }
    }

    /// Whether this draw has it where the last frame had `was`.
    fn is_still(&self, was: &Self, window: &Window) -> bool {
        let laid = |lies: Option<Lies>| lies.map(|lies| lies.laid);
        laid(self.lies.get()) == laid(was.stood(window))
    }

    /// How far what stands on it went with it since the last frame, which had that stand on `was`. None
    /// where it is another box.
    fn gone_since(&self, was: &Self, window: &Window) -> Option<Point<Pixels>> {
        let (now, then) = self.lies.get().zip(was.stood(window))?;
        let is_as_wide = now.laid.size.width == then.laid.size.width;
        if !(now.fitted && then.fitted && is_as_wide) {
            return self.is_still(was, window).then(Point::default);
        }
        let is_drawn_anew = self.was.get().is_some();
        let at = match is_drawn_anew {
            true => now.drawn.bounds(),
            false => now.drawn.was(window),
        };
        Some(at.origin - then.drawn.was(window).origin)
    }
}

impl Grounds {
    /// What the node at `path` stands on.
    fn under(&self, path: &AuthoredPath) -> Rc<Ground> {
        let within = self.within.borrow();
        let holding = within.iter().filter(|(at, _)| path.starts_with(at));
        let innermost = holding.max_by_key(|(at, _)| at.len());
        innermost.map_or(&self.own, |(_, ground)| ground).clone()
    }

    /// The ground that the page or the sheet at `path` is.
    fn at(&self, path: &AuthoredPath) -> Rc<Ground> {
        let stands = self.within.borrow().get(path).cloned();
        stands.unwrap_or_else(|| {
            let ground = Rc::new(Ground {
                around: Some(self.under(path)),
                ..Default::default()
            });
            (self.within.borrow_mut()).insert(path.clone(), ground.clone());
            ground
        })
    }
}

impl Placed {
    /// As the last frame had it.
    fn stood(&self, window: &Window) -> Self {
        let (seen, rests) = (self.rests.bounds(), self.rests.was(window));
        let drawn = match self.drawn == seen {
            true => rests,
            false => self.drawn + (rests.origin - seen.origin),
        };
        Self {
            rests: Stood::InTheLastFrame(rests),
            drawn,
            ..self.clone()
        }
    }

    fn start(&self) -> Start {
        Start::Stood(Box::new(self.clone()))
    }
}

impl Painted {
    fn was_in_sight(self, window: &Window) -> bool {
        match self {
            Self::Nowhere => false,
            Self::Over => true,
            Self::In(stood) => stood.was_in_sight(window),
        }
    }
}

impl Ghost {
    fn has_set_off(&self) -> bool {
        matches!(self.placed.rests, Stood::InTheLastFrame(_))
    }

    /// Has it leave from where the last frame had it, as the first is drawn since the node left.
    /// Answers false where that frame had none of it in sight, so there is nothing to see leave.
    fn sets_off(&mut self, window: &Window, cx: &App) -> bool {
        if self.has_set_off() {
            return true;
        }
        let was_in_sight = self.placed.painted.was_in_sight(window);
        self.placed = Placed {
            painted: Painted::Over,
            ..self.placed.stood(window)
        };
        if let Some(holder) = &mut self.holder {
            holder.stage = Stood::InTheLastFrame(holder.stage.was(window));
        }
        self.clock = AnimationClock::begun(window.asked_at(cx));
        if let Some(side) = self.leaves.past.take() {
            let by = side.past(self.placed.within, self.placed.drawn);
            self.leaves.by = [by.x, by.y].map(f32::from);
        }
        was_in_sight
    }

    fn at(&self) -> Bounds<Pixels> {
        Bounds::centered_at(self.placed.drawn.center(), self.placed.rests.bounds().size)
    }

    fn drawn(&self) -> Placed {
        let by = self.leaves.by.map(|by| px(by * self.reached.get()));
        Placed {
            drawn: self.at() + point(by[0], by[1]),
            ..self.placed.clone()
        }
    }
}

impl Away {
    fn from(was: Bounds<Pixels>, now: Bounds<Pixels>) -> Self {
        Self {
            by: was.origin - now.origin,
            size: Some(was.size).filter(|size| *size != now.size),
            brought: false,
        }
    }

    fn drawn(&self, left: f32, rests: Bounds<Pixels>) -> Bounds<Pixels> {
        let was = self.size.unwrap_or(rests.size);
        let side = |was: Pixels, rests: Pixels| rests + (was - rests) * left;
        Bounds {
            origin: rests.origin + self.by.map(|by| by * left),
            size: size(
                side(was.width, rests.size.width),
                side(was.height, rests.size.height),
            ),
        }
    }
}

/// The names two pages both hold, and how long the slowest of them takes from the one to the other.
/// A view may keep the page it covers in its frame, out of sight: a name goes only to the page shown.
#[derive(Default)]
pub(super) struct Flight {
    pub(super) names: HashSet<String>,
    pub(super) lasts: Duration,
}

impl Flight {
    /// From the page `was` to the one at `page` in the frame `now`.
    pub(super) fn between(was: &wire::Node, now: &wire::Node, page: &AuthoredPath) -> Self {
        let was = Names::of(was);
        if was.met.is_empty() {
            return Self::default();
        }
        let now_at = Names::of(now);
        let names = was.met.keys().filter(|name| was.path(name).is_some());
        let is_shown = |at: &AuthoredPath| at.starts_with(page);
        let names = names.filter(|name| now_at.path(name).is_some_and(is_shown));
        let mut flight = Self {
            names: names.cloned().collect(),
            lasts: Duration::ZERO,
        };
        super::walk_authored_paths(now, None, &mut Vec::new(), &mut |node, _| {
            let flies = name_of(node).is_some_and(|name| flight.names.contains(name));
            let motion = node.interactivity().filter(|_| flies);
            let motion = motion.and_then(|held| held.motion.as_deref());
            if let Some(timing) = motion.and_then(goes) {
                let takes = timing.delay_ms.saturating_add(timing.duration_ms);
                let takes = Duration::from_millis(u64::from(takes));
                flight.lasts = flight.lasts.max(takes);
            }
        });
        flight
    }
}

fn goes(motion: &wire::Motion) -> Option<&wire::Timing> {
    let moves = motion.moves.as_ref()?;
    Some(&moves.timing).filter(|timing| timing.duration_ms > 0)
}

fn slides_there(motion: &wire::Motion) -> Option<&wire::Timing> {
    let moves = motion.moves.as_ref()?;
    let slides = moves.slides || moves.name.is_none();
    goes(motion).filter(|_| slides)
}

fn goes_with(motion: &wire::Motion) -> Option<(&wire::Follows, With<'_>)> {
    let follows = motion.follows.as_ref()?;
    let voice = follows.voice.as_ref().map(With::Voice);
    let playing = || follows.plays.as_ref().map(With::Playing);
    Some((follows, voice.or_else(playing)?))
}

fn repeats(motion: &wire::Motion) -> Option<&wire::Repeat> {
    let repeat = motion.repeat.as_ref()?;
    repeat.light.is_none().then_some(repeat)
}

pub(super) fn goes_on(node: &wire::Node) -> bool {
    let wire::Node::Container(view_wire::ContainerNode { interactivity, .. }) = node else {
        return false;
    };
    let motion = interactivity
        .as_deref()
        .and_then(|held| held.motion.as_deref());
    motion.is_some_and(|motion| goes_with(motion).is_some() || repeats(motion).is_some())
}

pub(super) fn presses(motion: &wire::Motion) -> Option<&wire::Timing> {
    let press = motion.press.as_ref()?;
    let names_none = press.timing == wire::Timing::default();
    match names_none {
        true => motion.change.as_ref(),
        false => Some(&press.timing),
    }
}

fn name_of(node: &wire::Node) -> Option<&String> {
    let moves = node.interactivity()?.motion.as_deref()?.moves.as_ref()?;
    moves.name.as_ref().filter(|_| node.identity().is_some())
}

fn covers(rests: Size<Pixels>, drawn: Size<Pixels>) -> f32 {
    let nothing = px(0.);
    let share = |drawn: Pixels, rests: Pixels| match rests > nothing {
        true => drawn / rests,
        false => 1.,
    };
    share(drawn.width, rests.width).max(share(drawn.height, rests.height))
}

fn line_in(rests: Size<Pixels>, drawn: Bounds<Pixels>) -> (f32, Point<Pixels>) {
    let grown = match rests.height > px(0.) {
        true => drawn.size.height / rests.height,
        false => 1.,
    };
    let middle = drawn.left() + rests.width * grown * 0.5;
    (grown, point(middle, drawn.center().y))
}

impl Played {
    pub(super) fn begin(&mut self) {
        let walk = self.walk;
        self.seen.retain(|_, seen| seen.last == walk);
        self.arrivals
            .retain(|_, arrival| arrival.last == walk && arrival.shown.reached.get() < 1.);
        self.ripples.begin();
        self.walk += 1;
    }

    pub(super) fn picture_waits(&mut self, at: &AuthoredPath, hash: u64) {
        let arrival = Arrival {
            last: self.walk,
            shown: Shown::default(),
        };
        self.arrivals.insert((at.clone(), hash), arrival);
    }

    pub(super) fn picture_arrives(&mut self, at: &AuthoredPath, hash: u64) -> Option<Shown> {
        let arrival = self.arrivals.get_mut(&(at.clone(), hash))?;
        arrival.last = self.walk;
        Some(arrival.shown.clone())
    }

    fn drawn(&self) -> impl Iterator<Item = (&MotionOf, &Seen)> {
        let walk = self.walk;
        self.seen.iter().filter(move |(_, seen)| seen.last == walk)
    }

    fn drew(&self, path: &AuthoredPath) -> bool {
        let seen = self.seen.get(&(path.clone(), None));
        seen.is_some_and(|seen| seen.last == self.walk)
    }

    #[cfg(test)]
    pub(super) fn arriving(&self) -> Vec<f32> {
        let arrivals = self.arrivals.values();
        arrivals
            .map(|arrival| arrival.shown.reached.get())
            .collect()
    }
}

impl Moving {
    #[cfg(test)]
    pub(super) fn has_the_names_of(&self, root: &wire::Node) -> bool {
        self.names == Names::of(root)
    }

    pub(super) fn begins_with(&mut self, tree: &wire::Held) {
        tree.each(&mut |place, node| {
            if let Some(name) = name_of(node) {
                self.names.saw(name, &place.path);
            }
            self.meets(node, &place.path);
        });
    }

    fn meets(&mut self, node: &wire::Node, path: &AuthoredPath) {
        if is_shut(node) {
            self.empty.insert(path.clone());
        }
    }

    /// Lets go of `node`, which a frame took from the tree before the one `now`.
    pub(super) fn leaves(
        &mut self,
        now: &wire::Held,
        place: &wire::Place,
        node: &wire::Node,
        said: &mut Said,
    ) {
        self.empty.remove(&place.path);
        if let Some(name) = name_of(node) {
            said.notes(name, &place.path, &self.names);
            self.names.lost(name, &place.path);
        }
        let is_gone = node.identity().is_some() && !stands(now, &place.path);
        if is_gone {
            self.turned.leaves(&place.path);
        }
    }

    /// Takes in `node`, which a frame brought to the tree after the one `was`.
    pub(super) fn comes(
        &mut self,
        was: &wire::Held,
        place: &wire::Place,
        node: &wire::Node,
        said: &mut Said,
    ) {
        self.meets(node, &place.path);
        if let Some(name) = name_of(node) {
            said.notes(name, &place.path, &self.names);
            self.names.saw(name, &place.path);
        }
        let has_come = node.identity().is_some() && !stands(was, &place.path);
        if has_come {
            self.turned.comes(&place.path);
        }
    }

    /// Lets go of what was known of a node that stands at `path` no more.
    pub(super) fn forgets(&mut self, path: &AuthoredPath) {
        self.places.borrow_mut().remove(path);
        self.stages.borrow_mut().remove(path);
        self.stands_in_place(path);
        self.folds.heights.borrow_mut().remove(path);
    }

    /// [`Self::forgets`] each node at or below `path` that stands in `tree` no more.
    pub(super) fn forgets_within(&mut self, path: &AuthoredPath, tree: &wire::Held) {
        let stays = |at: &AuthoredPath| !at.starts_with(path) || stands(tree, at);
        self.places.borrow_mut().retain(|at, _| stays(at));
        self.stages.borrow_mut().retain(|at, _| stays(at));
        self.grounds.within.borrow_mut().retain(|at, _| stays(at));
        self.folds.heights.borrow_mut().retain(|at, _| stays(at));
    }

    /// Takes what is known of each node to the path a name took it to in the new frame. What stood
    /// at one before is another node's and gives way.
    fn follow(
        &mut self,
        was: &Were<'_>,
        moved: &HashMap<AuthoredPath, AuthoredPath>,
        tree: &wire::Held,
        owners: &[Holds],
    ) {
        if moved.is_empty() {
            return;
        }
        let now = was.now;
        let mut places = self.places.borrow_mut();
        let undrawn = std::mem::take(&mut self.waiting);
        let mut bring = |(path, id): &MotionOf, seen: Option<&Seen>, from: Option<Start>| {
            let Some((to, carried)) = was.across(path, now) else {
                return;
            };
            let from = from.filter(|_| id.is_none() && carried == Carried::Itself);
            let seen = seen.cloned();
            self.waiting.insert((to, id.clone()), Came { seen, from });
        };
        for owned in owners {
            for (of, seen) in owned.borrow().played.drawn() {
                bring(of, Some(seen), places.get(&of.0).map(Placed::start));
            }
        }
        for (of, came) in &undrawn {
            bring(of, came.seen.as_ref(), came.from.clone());
        }
        for (of, came) in undrawn {
            if was.across(&of.0, now).is_none() {
                self.waiting.entry(of).or_insert(came);
            }
        }
        let went = moved.iter().filter(|(from, _)| was.goes_itself(from, now));
        for (from, to) in went.filter(|_| self.drawn) {
            let leaving = |ghost: &&Ghost| ghost.to.as_ref() == Some(to);
            let leaving = self.ghosts.iter().find(leaving).map(Ghost::drawn);
            let past = || side(tree, to, from).map(Start::Past);
            if let Some(start) = leaving.as_ref().map(Placed::start).or_else(past) {
                let came = self.waiting.entry((to.clone(), None)).or_default();
                came.from.get_or_insert(start);
            }
        }
        let brought_to = self.waiting.keys().map(|(path, _)| path.clone());
        let led_to = places
            .keys()
            .filter_map(|path| Some(was.across(path, now)?.0));
        let taken: Vec<AuthoredPath> = brought_to.chain(led_to).collect();
        for path in &taken {
            places.remove(path);
        }
        let mut heights = self.folds.heights.borrow_mut();
        let led: Vec<_> = (heights.iter())
            .filter_map(|(path, height)| Some((path.clone(), was.across(path, now)?.0, *height)))
            .collect();
        for (path, ..) in &led {
            heights.remove(path);
        }
        let led = led.into_iter().map(|(_, to, height)| (to, height));
        heights.extend(led.filter(|(to, _)| stands(tree, to)));
    }

    pub(super) fn begin(&mut self, window: &Window, cx: &App) {
        self.brought = std::mem::take(&mut self.waiting);
        (self.ghosts).retain_mut(|ghost| !ghost.done.get() && ghost.sets_off(window, cx));
        self.formers.retain(|_, former| !former.has_closed());
        self.presses.begin();
        self.drawn_before = std::mem::replace(&mut self.drawn, true);
        self.turned_before = std::mem::take(&mut self.turned);
    }

    /// Whether something was drawn, and is on the screen since.
    pub(super) fn has_drawn(&self) -> bool {
        self.drawn
    }

    /// Forgets what was drawn: the next drawing is as the first one.
    pub(super) fn starts_anew(&mut self) {
        self.drawn = false;
        self.pressed = None;
        self.places.borrow_mut().clear();
        self.stages.borrow_mut().clear();
        self.grounds.within.borrow_mut().clear();
        self.waiting.clear();
        self.ghosts.clear();
        self.formers.clear();
        self.folds.heights.borrow_mut().clear();
        self.turned = Turned::default();
    }

    pub(super) fn go_over_it(&self) -> bool {
        let lies_over_it = |ghost: &Ghost| ghost.holder.is_none();
        self.ghosts.iter().any(lies_over_it) || !self.waiting.is_empty()
    }

    /// What leaves and what folds close over, the last to leave first.
    pub(super) fn copies(&self) -> impl Iterator<Item = &super::copies::Copied> {
        let ghosts = self.ghosts.iter().rev().map(|ghost| &ghost.copied);
        ghosts.chain(self.formers.values().map(|former| &former.copied))
    }

    pub(super) fn just_left(&self) -> impl Iterator<Item = AuthoredPath> {
        let leaving = self.ghosts.iter().filter(|ghost| !ghost.has_set_off());
        leaving.filter_map(|ghost| Some(ghost.holder.as_ref()?.path.clone()))
    }

    pub(super) fn stands_at(&self, name: &str) -> Option<&AuthoredPath> {
        self.names.path(name)
    }

    /// Whether a node plays its enter: the drawing before is told from the tree now by what came
    /// and left since. In the first drawing of all only what `is_busy` does: it stands for what is
    /// still being read.
    fn enters(
        &self,
        tree: &wire::Held,
        motion: &wire::Motion,
        path: &AuthoredPath,
        identified: bool,
        is_busy: bool,
    ) -> bool {
        let holder = match identified {
            true => &path[..path.len().saturating_sub(1)],
            false => path.as_slice(),
        };
        let stood = |path: &[wire::ElementIdWire]| {
            let stood = self.turned.stood(path, stands(tree, path));
            self.turned_before.stood(path, stood)
        };
        let holder_stood = holder.is_empty() || stood(holder);
        let itself_stood = identified && stood(path);
        let joining = motion.enter.as_ref().is_some_and(|enter| enter.joining);
        let joins = !joining || (holder_stood && !itself_stood);
        (self.drawn_before || is_busy) && joins
    }

    pub(super) fn a_height_went_on_since(&self, then: Duration, now: Duration) -> bool {
        self.folds.went_on_since(then, now)
    }

    /// Tells the tree's own ground.
    pub(super) fn pane_mark(&self) -> AnyElement {
        ground_mark(&self.grounds.own, false).into_any_element()
    }

    /// Tells what the page or the sheet at `path` has for a ground: the box this is put in, before all
    /// that stands on it. One that is `fitted` is a sheet as tall as what it holds.
    pub(super) fn ground_mark(&self, path: &AuthoredPath, fitted: bool) -> AnyElement {
        ground_mark(&self.grounds.at(path), fitted)
            .moving_along()
            .into_any_element()
    }

    /// Tells that the node at `path` is no ground any more: what it holds stands on what is around it.
    pub(super) fn stands_in_place(&self, path: &AuthoredPath) {
        self.grounds.within.borrow_mut().remove(path);
    }

    /// Tells where the tree may draw: its own box, `past` it too, as far as what holds it shows.
    pub(super) fn mask_mark(&self, past: Edges<Pixels>) -> AnyElement {
        let mask = self.mask.clone();
        mark(move |bounds, window, _| {
            let shown = window.clipped_by();
            let bounds = bounds.extend(past).intersect(&shown);
            mask.set(Some(ContentMask { bounds }));
        })
        .into_any_element()
    }

    /// Answers the paths a name took a node to, whose owners were told only of what changed there.
    pub(super) fn arrived(
        &mut self,
        Frame {
            was,
            was_styled,
            typed,
            now: tree,
            moved: frame,
            said,
        }: Frame<'_>,
        carried: Vec<AuthoredPath>,
        owners: impl FnOnce() -> Vec<Holds>,
        scale: Option<f32>,
    ) -> Vec<AuthoredPath> {
        let names = std::mem::take(&mut self.names);
        let now = &names;
        let were = Were { now, said };
        let moved = were.moved();
        let owners = match moved.is_empty() {
            true => Vec::new(),
            false => owners(),
        };
        let stands_on_at = |path: &[wire::ElementIdWire]| {
            let across = were.across(path, now).map(|(to, _)| to);
            let there = across.unwrap_or_else(|| path.to_vec());
            holds(tree, &there).then_some(there)
        };
        let ghosts = &mut self.ghosts;
        ghosts.retain_mut(|ghost| {
            let to = ghost.to.take();
            ghost.to = to.map(|to| moved.get(&to).cloned().unwrap_or(to));
            let Some(holder) = &mut ghost.holder else {
                return true;
            };
            let there = stands_on_at(&holder.path);
            let stands = there.is_some();
            holder.path = there.unwrap_or_default();
            stands
        });
        let (places, stages) = (self.places.borrow(), self.stages.borrow());
        let mut gone: Vec<AuthoredPath> = Vec::new();
        let made = &mut self.ghosts_made;
        let (empty, formers) = (&self.empty, &mut self.formers);
        formers.retain(|path, _| empty.contains(path));
        let mut leave = |path: &AuthoredPath, node: &wire::Node| {
            let goes_with = |whole: &AuthoredPath| path.starts_with(whole);
            if carried.iter().any(goes_with) {
                return;
            }
            let goes_with_another = gone.iter().any(goes_with);
            let goes_on = |name: &String| {
                let at = were.path(name).filter(|at| *at != path);
                at.is_some_and(|at| moved.contains_key(at) && were.goes_itself(at, now))
            };
            let holds = !node.children().is_empty() && height_of(node).is_some();
            let empties = empty.contains(path) && holds && !goes_with_another;
            if empties {
                let former =
                    super::folding::Former::new(node, path, was_styled.clone(), typed, &goes_on);
                formers.insert(path.clone(), former);
                gone.push(path.clone());
                return;
            }
            let motion = node
                .interactivity()
                .and_then(|interactivity| interactivity.motion.as_deref());
            let Some(motion) = motion else {
                return;
            };
            let to = moved.get(path);
            let to = to.filter(|to| stands_in_a_row(tree, to) && were.goes_itself(path, now));
            let past = to.and_then(|to| side(tree, path, to));
            let past = past.zip(goes(motion));
            let holder = path.split_last().map(|(_, holder)| holder);
            let holder_stays = holder.is_none_or(|path| path.is_empty() || stands(tree, path));
            let exit = motion.exit.as_ref();
            let dust = exit.filter(|exit| exit.dust && holder_stays && to.is_none());
            let dust = dust.map(|exit| exit.timing.clone());
            let exit = exit.filter(|exit| !exit.dust);
            let is_seen_leaving = past.is_some() || exit.is_some() || dust.is_some();
            if !is_seen_leaving {
                return;
            }
            let stands_elsewhere = || {
                let across = were.across(path, now);
                across.is_some_and(|(to, _)| stands(tree, &to))
            };
            let leaves = match to {
                Some(_) => (owners.iter()).any(|owned| owned.borrow().played.drew(path)),
                None => {
                    let stays = stands(tree, path) || stands_elsewhere();
                    node.identity().is_some() && !stays && !goes_with_another
                }
            };
            let placed = places.get(path).cloned();
            let was_painted = |placed: &Placed| !matches!(placed.painted, Painted::Nowhere);
            let Some(placed) = placed.filter(|placed| leaves && was_painted(placed)) else {
                return;
            };
            let held_by = still_holding(was, path, stands_on_at).filter(|_| to.is_none());
            let held_by = held_by.and_then(|(stood, path)| {
                Some(Holder {
                    stage: *stages.get(stood)?,
                    path,
                })
            });
            let still = wire::Exit::default();
            let exit = exit.unwrap_or(&still);
            let leaves = match past {
                Some((side, timing)) => Leaves {
                    past: Some(side),
                    pose: StyleRefinement::default(),
                    by: [0.; 2],
                    turn: UNTURNED,
                    timing: timing.clone(),
                    within: Some(placed.within),
                },
                None => Leaves {
                    past: None,
                    pose: exit
                        .pose
                        .style
                        .map(|id| super::interactivity::drawn(was_styled, id, scale))
                        .unwrap_or_default(),
                    by: exit.pose.translate.unwrap_or_default(),
                    turn: turn_of(&exit.pose),
                    timing: exit.timing.clone(),
                    within: None,
                },
            };
            let mut node = node.clone();
            inert(&mut node, &goes_on);
            *made += 1;
            if to.is_none() {
                gone.push(path.clone());
            }
            ghosts.push(Ghost {
                copied: super::copies::Copied::of(node, path, typed),
                styles: was_styled.clone(),
                path: path.clone(),
                placed,
                holder: held_by,
                to: to.cloned(),
                leaves,
                reached: Rc::default(),
                clock: AnimationClock::default(),
                dust: dust.map(|timing| (timing, Default::default())),
                id: *made,
                done: Rc::default(),
                owned: Weak::new(),
            });
        };
        for (path, is_whole) in in_document_order(was, frame) {
            let leave = &mut |place: &wire::Place, node: &wire::Node| leave(&place.path, node);
            match is_whole {
                true => was.each_below(path, leave),
                false => was.each_own(path, leave),
            }
        }
        drop((places, stages));
        self.follow(&were, &moved, tree, &owners);
        drop(were);
        self.names = names;
        moved.into_values().collect()
    }

    fn take_moved(&self, path: &AuthoredPath) -> Option<SetOff> {
        let mut places = self.places.borrow_mut();
        places.get_mut(path).and_then(|placed| placed.moved.take())
    }
}

impl<P> Track<P> {
    fn begins(play: Option<P>) -> Self {
        Self {
            play,
            clock: AnimationClock::default(),
        }
    }

    fn next(self, play: Option<P>) -> Self {
        match play {
            Some(_) => Self::begins(play),
            None => self,
        }
    }
}

impl Track<Play> {
    fn begins_in(wait: Option<&crate::motion::Wait>, play: Option<Play>) -> Self {
        let is_a_wait = (play.as_ref()).is_some_and(|play| only_waits(&play.timing));
        match wait.filter(|_| is_a_wait) {
            Some(wait) => Self {
                play,
                clock: wait.0.clone(),
            },
            None => Self::begins(play),
        }
    }
}

impl Play {
    fn new(from: Pose, timing: wire::Timing) -> Self {
        Self {
            from: from.look,
            by: from.by,
            turn: from.turn,
            timing,
            reached: Rc::default(),
        }
    }

    fn drawn(&self, to: &StyleRefinement) -> Pose {
        let t = self.reached.get();
        let mut look = to.clone();
        ease_into(&mut look, &self.from, to, t);
        Pose {
            look: Arc::new(look),
            by: self.by.map(|by| mix(by, 0., t)),
            turn: [
                mix(self.turn[0], UNTURNED[0], t),
                mix(self.turn[1], UNTURNED[1], t),
            ],
        }
    }
}

impl Seen {
    fn drawn(&self) -> Pose {
        match &self.looks.play {
            Some(play) => play.drawn(&self.look),
            None => Pose {
                look: self.look.clone(),
                by: [0.; 2],
                turn: UNTURNED,
            },
        }
    }

    /// This node at the path a name took it to: what played where it was is over, and a look still
    /// on its way goes on from where it is drawn.
    fn arrives(self, look: &Arc<StyleRefinement>, motion: &wire::Motion, walk: u64) -> Seen {
        let on_its_way = (self.looks.play.as_ref())
            .filter(|play| play.reached.get() < 1.)
            .map(|play| play.timing.clone());
        let changed = *self.look != **look;
        let timing = on_its_way.or_else(|| motion.change.clone().filter(|_| changed));
        let play = timing.map(|timing| Play::new(self.drawn(), timing));
        Seen {
            look: look.clone(),
            looks: Track::begins(play),
            places: Track::begins(None),
            last: walk,
            pressed: false,
        }
    }

    fn next(
        self,
        look: &Arc<StyleRefinement>,
        motion: &wire::Motion,
        moved: Option<SetOff>,
        walk: u64,
        pressed: bool,
    ) -> Seen {
        let changed = *self.look != **look;
        let slide = moved.and_then(|SetOff { from, since }| {
            let timing = match from.brought {
                true => goes(motion),
                false => slides_there(motion),
            };
            let timing = timing?.clone();
            Some(Track {
                play: Some(Slide { from, timing }),
                clock: AnimationClock::begun(since),
            })
        });
        let timing = match self.pressed != pressed {
            true => presses(motion).or(motion.change.as_ref()),
            false => motion.change.as_ref(),
        };
        let play =
            (timing.filter(|_| changed)).map(|timing| Play::new(self.drawn(), timing.clone()));
        Seen {
            look: look.clone(),
            looks: self.looks.next(play),
            places: slide.unwrap_or(self.places),
            last: walk,
            pressed,
        }
    }
}

impl ViewTree {
    pub(crate) fn set_wait(&mut self, wait: Option<crate::motion::Wait>) {
        self.motions.wait = wait;
    }

    /// How far from where it rests the last drawing had the node at `path`, by its own motion and by
    /// that of what holds it, down from the holder `from` ids deep.
    pub(super) fn off_its_place(&self, path: &[wire::ElementIdWire], from: usize) -> Point<Pixels> {
        let places = self.motions.places.borrow();
        let on_the_way = (from + 1..=path.len()).filter_map(|end| places.get(&path[..end]));
        on_the_way.fold(Point::default(), |off, placed| off + placed.off)
    }

    /// Where what this tree draws over all it holds is cut: its embedder's, for a frame lent a layer.
    pub(super) fn mask(&self) -> Mask {
        let lent = self.lent.as_ref();
        lent.map_or_else(|| self.motions.mask.clone(), |lent| lent.mask.clone())
    }

    pub(super) fn was_drawn(&self, path: &AuthoredPath) -> bool {
        let of = (path.clone(), None);
        self.motions.brought.contains_key(&of) || self.owned().played.seen.contains_key(&of)
    }

    pub(super) fn round(
        &self,
        interactivity: &wire::Interactivity,
        look: &Arc<StyleRefinement>,
        window: &Window,
        cx: &App,
    ) -> Option<Round> {
        let motion = interactivity.motion.as_deref()?;
        let is_no_drawing = self.lowering == Lowering::Measured || self.motions.draws_ghosts;
        if is_no_drawing {
            return None;
        }
        let with = goes_with(motion);
        if let Some((follows, With::Playing(piece))) = with {
            self.owned().follows_what_plays = true;
            let reached = self.reached(piece, window, cx)?;
            let to = self.posed(look, &follows.pose);
            let now = (reached.share(), reached.moves(window, cx));
            return Round::of(look, to, &follows.pose, now, [0., 1.]);
        }
        if cx.reduce_motion() {
            return None;
        }
        if let Some((follows, With::Voice(track))) = with {
            let voice = self.voice(track, cx);
            self.owned().voices.push((track.clone(), voice.is_some()));
            let to = self.posed(look, &follows.pose);
            let now = (voice?(), Some(Moves::Smoothly));
            return Round::of(look, to, &follows.pose, now, [0., 1.]);
        }
        let repeat = repeats(motion)?;
        let to = self.posed(look, &repeat.pose);
        let (t, moves) = along(&repeat.timing, repeat.alternate, window);
        let reach = reach(&repeat.timing.curve);
        Round::of(look, to, &repeat.pose, (t, Some(moves)), reach)
    }

    fn fold(
        &self,
        motion: &wire::Motion,
        identified: bool,
        enters: bool,
    ) -> Option<super::folding::Fold> {
        let timing = motion.height.clone().filter(|_| identified)?;
        let (motions, path) = (&self.motions, &self.authored_path);
        let folds = motions.folds.clone();
        let mut fold = super::folding::Fold::new(path.clone(), folds, timing);
        fold.opens = motion.enter.is_some() && enters;
        fold.empty = motions.empty.contains(path);
        fold.closes = (motions.formers.get(path)).map(|former| former.closing());
        Some(fold)
    }

    fn measured_fold(
        &self,
        motion: &wire::Motion,
        identified: bool,
        is_busy: bool,
    ) -> Option<super::folding::Fold> {
        let path = &self.authored_path;
        let enters = (self.motions).enters(&self.tree, motion, path, identified, is_busy);
        let mut fold = self.fold(motion, identified, enters)?;
        fold.is_first_drawn = !(self.was_drawn(path) || self.places.is_drawn(path));
        Some(fold)
    }

    pub(super) fn moving<E: IntoElement + Styled + 'static>(
        &mut self,
        element: E,
        native_id: &ElementId,
        identified: bool,
        interactivity: &wire::Interactivity,
        look: &Arc<StyleRefinement>,
        round: Option<Round>,
    ) -> AnyElement {
        let Some(motion) = interactivity.motion.as_deref() else {
            return element.into_any_element();
        };
        if self.lowering == Lowering::Measured {
            let fold = self.measured_fold(motion, identified, interactivity.aria.busy);
            let measured = Shifted {
                fold,
                ..Shifted::still(element)
            };
            return measured.into_any_element();
        }
        let mut element = element;
        if self.motions.draws_ghosts {
            element.style().visibility = Some(Visibility::Hidden);
            return element.into_any_element();
        }
        let path = self.authored_path.clone();
        let of = (path.clone(), (!identified).then(|| native_id.clone()));
        let opens_anew = identified && motion.height.is_some() && !self.was_drawn(&path);
        if opens_anew {
            self.motions.folds.heights.borrow_mut().remove(&path);
        }
        let came = self.motions.brought.remove(&of);
        let held_down = self.motions.pressed.as_ref().map(|pressed| pressed.on);
        let pressed = presses(motion).is_some() && held_down == Some(motion_key(&path, native_id));
        let look = match interactivity.active.filter(|_| pressed) {
            Some(style) => {
                let lit = super::interactivity::drawn(&self.styles, style, self.text_scale);
                element.style().refine(&lit);
                let mut look = (**look).clone();
                look.refine(&lit);
                Arc::new(look)
            }
            None => look.clone(),
        };
        let follows = motion.follows.as_ref();
        let scroll = follows.and_then(|follows| Some((follows, follows.scroll.as_ref()?)));
        let scroll = scroll.filter(|_| identified && goes_with(motion).is_none());
        let (look, scrolled) = match scroll {
            Some((follows, scroll)) => {
                let t = self.scrolled_as_drawn(scroll, &path);
                self.owned().follows.push(super::boundary::Follows {
                    at: path.clone(),
                    scroll: scroll.clone(),
                    share: t,
                });
                let to = self.posed(&look, &follows.pose);
                ease_into(element.style(), &look, &to, t);
                let mut reached = (*look).clone();
                ease_into(&mut reached, &look, &to, t);
                let by = follows.pose.translate.unwrap_or_default();
                let turn = turn_of(&follows.pose);
                let turn = [mix(UNTURNED[0], turn[0], t), mix(UNTURNED[1], turn[1], t)];
                (Arc::new(reached), (by.map(|by| by * t), turn))
            }
            None => (look, ([0.; 2], UNTURNED)),
        };
        let look = &look;
        let moves = motion.moves.as_ref();
        let name = moves.and_then(|moves| moves.name.as_ref());
        let name = name.filter(|_| identified);
        let over_the_pages = name.is_some_and(|name| self.carries(name));
        let gone_on = self.motions.gone_on.upgrade();
        if (gone_on.zip(name)).is_some_and(|(gone_on, name)| gone_on.contains(name)) {
            element.style().opacity = Some(0.);
        }
        let is_busy = interactivity.aria.busy;
        let enters = (self.motions).enters(&self.tree, motion, &path, identified, is_busy);
        let plays_on = goes_with(motion).is_some() || repeats(motion).is_some();
        let place = identified.then(|| Place {
            path: path.clone(),
            from: came.as_ref().and_then(|came| came.from.clone()),
            goes: goes(motion).filter(|_| !plays_on).cloned(),
            slides: slides_there(motion).filter(|_| !plays_on).cloned(),
            extent: self.extent,
            grounds: self.motions.grounds.clone(),
            taken: self.motions.taken.clone(),
            layer: self.over_the_tree(),
            places: self.motions.places.clone(),
            folds: self.motions.folds.clone(),
        });
        self.owned().slides |= place.as_ref().is_some_and(|place| place.slides.is_some());
        let over_its_fold = self.motions.over_its_fold.take();
        let mut fold = self.fold(motion, identified, enters);
        if let Some(fold) = &mut fold {
            fold.over = over_its_fold;
        }
        if let Some(round) = &round {
            ease_into(element.style(), &round.from, &round.to, round.t);
        }
        let shifted = Shifted {
            round,
            place,
            line: moves.is_some_and(|moves| moves.line),
            over: (moves.filter(|moves| moves.above)).map(|_| self.mask()),
            fold,
            scrolled,
            ..Shifted::still(element)
        };
        if plays_on {
            return shifted.into_any_element();
        }
        let motion_of = motion_key(&path, native_id);
        let id = ElementId::Integer(motion_of);
        let entering = motion.enter.as_ref().map(|leg| {
            let from = Pose {
                look: Arc::new(self.posed(look, &leg.pose)),
                by: leg.pose.translate.unwrap_or_default(),
                turn: turn_of(&leg.pose),
            };
            Play::new(from, leg.timing.clone())
        });
        let moved = match identified {
            true => self.motions.take_moved(&path),
            false => None,
        };
        let gone = self.lowering == Lowering::Whole;
        let entering = entering.filter(|_| enters && !gone);
        let wait = self.motions.wait.clone().filter(|_| is_busy);
        let mut owned = self.owned();
        let played = &mut owned.played;
        let walk = played.walk;
        let stood = played.seen.remove(&of);
        let appears = |entering: Option<Play>| Seen {
            look: look.clone(),
            looks: Track::begins_in(wait.as_ref(), entering),
            places: Track::begins(None),
            last: walk,
            pressed,
        };
        let seen = match (came, stood) {
            (Some(came), _) => match came.seen {
                Some(seen) => seen.arrives(look, motion, walk),
                None => appears(entering.filter(|_| goes(motion).is_none())),
            },
            (None, Some(seen)) => seen.next(look, motion, moved, walk, pressed),
            (None, None) => appears(entering),
        };
        let clock = &seen.looks.clock;
        let element = match &seen.looks.play {
            Some(play) => Swing {
                from: play.from.clone(),
                to: look.clone(),
                by_from: play.by,
                by_to: [0.; 2],
                turn_from: play.turn,
                turn_to: UNTURNED,
                waits: is_busy,
            }
            .play(shifted, id, &play.timing, play.reached.clone(), None, clock),
            None => Swing {
                from: look.clone(),
                to: look.clone(),
                by_from: [0.; 2],
                by_to: [0.; 2],
                turn_from: UNTURNED,
                turn_to: UNTURNED,
                waits: false,
            }
            .play(shifted, id, &STILL, Rc::default(), None, clock),
        };
        let element = match goes(motion) {
            Some(_) => slides(element, motion_of, &seen.places),
            None => element.into_any_element(),
        };
        played.seen.insert(of, seen);
        match over_the_pages {
            true => super::deferred::over_all(element, self.mask()).into_any_element(),
            false => element,
        }
    }

    /// What the container being lowered draws over all it holds: what left it, and a mark of where
    /// the container stands, by which the next to leave is placed.
    pub(super) fn stage(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let may_leave = self.index.holds_an_exit(&self.authored_path);
        let nothing_leaves = !may_leave && self.motions.ghosts.is_empty();
        if nothing_leaves | (self.lowering != Lowering::ToOwners) {
            return None;
        }
        let path = self.authored_path.clone();
        let leaving = self.ghosts(Some(&path), cx);
        let nothing_left = !may_leave && leaving.is_empty();
        if nothing_left {
            return None;
        }
        let stages = self.motions.stages.clone();
        let stands = mark(move |bounds, window, _| {
            let stage = Stood::AsDrawn(window.drawn_bounds(bounds));
            stages.borrow_mut().insert(path, stage);
        });
        let stands = stands.moving_along().showing(Shows::Nothing);
        let stage = div().absolute().inset_0().child(stands);
        Some(stage.children(leaving).into_any_element())
    }

    /// Has a `stage` drawn over the frame of a height that eases by `motion`, which would cut what
    /// left as it closes behind it, and answers any other's.
    pub(super) fn past_its_fold(
        &mut self,
        stage: Option<AnyElement>,
        motion: Option<&wire::Motion>,
        cx: &App,
    ) -> Option<AnyElement> {
        let eases = motion.is_some_and(|motion| motion.height.is_some());
        if !eases | crate::motion::reduced(cx) {
            return stage;
        }
        self.motions.over_its_fold = stage;
        None
    }

    /// What leaves and is drawn in `holder`, or over the tree, each in a part of its own: a drawing of
    /// one on its way draws nothing else. One that stood in the layer over the tree, as a menu does,
    /// leaves in that layer, under what came there since.
    pub(super) fn ghosts(
        &mut self,
        holder: Option<&AuthoredPath>,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let pane = self.motions.grounds.own.lies.get();
        let pane = pane.map(|lies| lies.drawn.bounds().origin);
        let mut ghosts = std::mem::take(&mut self.motions.ghosts);
        let leaving = ghosts.iter_mut().filter_map(|ghost| {
            let held_by = ghost.holder.as_ref();
            if held_by.map(|holder| &holder.path) != holder {
                return None;
            }
            let ground = held_by.map(|holder| holder.stage.bounds().origin);
            let ground = ground.or(pane)?;
            let layer = self.over_the_tree().filter(|_| holder.is_none());
            let number = ghost.id;
            let leaving = self.part(
                &mut ghost.owned,
                move |tree, window, cx| tree.ghost(number, window, cx),
                cx,
            );
            let at = ghost.at() - ground;
            let leaving = div()
                .absolute()
                .left(at.left())
                .top(at.top())
                .w(at.size.width)
                .h(at.size.height)
                .child(leaving)
                .into_any_element();
            Some(match layer.zip(ghost.placed.over) {
                Some((layer, rank)) => self.leave_in(&layer, leaving, rank, cx),
                None => leaving,
            })
        });
        let leaving = leaving.collect();
        self.motions.ghosts = ghosts;
        leaving
    }

    fn ghost(
        &mut self,
        number: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let is_gone = |ghost: &Ghost| ghost.id == number && ghost.done.get();
        if self.motions.ghosts.iter().any(is_gone) {
            self.passes(None, window, cx);
        }
        let mut ghosts = std::mem::take(&mut self.motions.ghosts);
        let ghost = ghosts.iter_mut().find(|ghost| ghost.id == number);
        self.motions.draws_ghosts = true;
        let drawn = ghost.map(|ghost| self.leaving_node(ghost, window, cx));
        self.motions.draws_ghosts = false;
        self.motions.ghosts = ghosts;
        drawn
    }

    fn leaving_node(
        &mut self,
        ghost: &mut Ghost,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut path = ghost.path.clone();
        if wire::identity::segment(ghost.copied.root().identity().cloned(), None).is_some() {
            path.pop();
        }
        let path = std::mem::replace(&mut self.authored_path, path);
        let index = std::mem::take(&mut self.render_index);
        std::mem::swap(&mut self.styles, &mut ghost.styles);
        self.motions.inks = ghost.dust.is_some().then(Default::default);
        let extent = std::mem::replace(&mut self.extent, ghost.placed.extent);
        let node = self.lowering(Lowering::Whole, |this| {
            this.drawing_a_copy(&ghost.copied, |this| {
                this.sizing = Some((this.walked + 1, super::sensors::SizedAs::AsItWasLaid));
                let node = this.node(ghost.copied.root(), window, cx);
                this.sizing = None;
                node
            })
        });
        self.extent = extent;
        let inks = self.motions.inks.take();
        std::mem::swap(&mut self.styles, &mut ghost.styles);
        self.render_index = index;
        self.authored_path = path;
        let frame = crate::a11y::leaving(div().id(host_id(format!("leaving/{}", ghost.id))))
            .size_full()
            .child(node);
        if let Some(((timing, cloud), inks)) = ghost.dust.clone().zip(inks) {
            let (frame, gone) = (frame.into_any_element(), ghost.done.clone());
            let (number, clock) = (ghost.id, &ghost.clock);
            return super::dust::leaves(frame, inks, cloud, &timing, number, gone, clock);
        }
        let to = ghost.to.clone();
        let leaves = &ghost.leaves;
        let shifted = Shifted {
            within: leaves.within,
            gives_way_to: to.map(|to| (to, self.motions.places.clone())),
            ..Shifted::still(frame)
        };
        let swing = Swing {
            from: Arc::new(StyleRefinement::default()),
            to: Arc::new(leaves.pose.clone()),
            by_from: [0.; 2],
            by_to: leaves.by,
            turn_from: UNTURNED,
            turn_to: leaves.turn,
            waits: true,
        };
        let ends = Some(ghost.done.clone());
        let id = ElementId::Integer(ghost.id);
        let reached = ghost.reached.clone();
        let leaving = swing.play(shifted, id, &leaves.timing, reached, ends, &ghost.clock);
        leaving.into_any_element()
    }

    pub(super) fn held_while_pressed<E: gpui_kit::InteractiveElement>(
        &self,
        element: E,
        native_id: &ElementId,
        cx: &mut Context<Self>,
    ) -> E {
        let on = motion_key(&self.authored_path, native_id);
        let path = self.authored_path.clone();
        element.on_mouse_down(
            gpui_kit::MouseButton::Left,
            cx.listener(move |this, _: &gpui_kit::MouseDownEvent, _, cx| {
                let path = path.clone();
                this.touch(&path, cx);
                this.motions.pressed = Some(Pressed { on, path });
            }),
        )
    }

    pub(super) fn released(&mut self, up: &gpui_kit::MouseUpEvent, cx: &mut Context<Self>) {
        if up.button == gpui_kit::MouseButton::Left {
            self.lets_go_of_what_is_held(cx);
        }
    }

    pub(crate) fn lets_go_of_what_is_held(&mut self, cx: &mut Context<Self>) {
        if let Some(let_go) = self.motions.pressed.take() {
            self.touch(&let_go.path, cx);
        }
    }

    fn posed(&self, look: &StyleRefinement, pose: &wire::Pose) -> StyleRefinement {
        let mut posed = look.clone();
        if let Some(id) = pose.style {
            posed.refine(&super::interactivity::drawn(
                &self.styles,
                id,
                self.text_scale,
            ));
        }
        posed
    }
}

impl Round {
    fn of(
        from: &Arc<StyleRefinement>,
        mut to: StyleRefinement,
        pose: &wire::Pose,
        (t, moves): (f32, Option<Moves>),
        reach: [f32; 2],
    ) -> Option<Self> {
        let by_own = [
            of_own(&from.inset.left, &to.inset.left, &from.size.width)?,
            of_own(&from.inset.top, &to.inset.top, &from.size.height)?,
        ];
        to.inset.left = from.inset.left;
        to.inset.top = from.inset.top;
        let mut laid = to.clone();
        laid.opacity = from.opacity;
        laid.background = from.background.clone();
        laid.border_color = from.border_color;
        laid.text.color = from.text.color;
        if laid != **from {
            return None;
        }
        let own = [
            (solid(&from.background), solid(&to.background)),
            (from.border_color, to.border_color),
            (from.text.color, to.text.color),
        ];
        let changes = [
            from.background != to.background,
            from.border_color != to.border_color,
            from.text.color != to.text.color,
        ];
        let colors = own
            .into_iter()
            .zip(changes)
            .filter(|(_, changes)| *changes)
            .map(|((from, to), _)| Some((from.filter(|from| from.a > 0.)?, to?)))
            .collect::<Option<Vec<_>>>()?;
        let alike = |a: Hsla, b: Hsla| (a.h, a.s, a.l) == (b.h, b.s, b.l);
        let one_end = |(starts, ends): &(Hsla, Hsla)| {
            own.iter()
                .filter_map(|(from, to)| from.zip(*to))
                .all(|(from, to)| !alike(from, *starts) || (from, to) == (*starts, *ends))
        };
        colors.iter().all(one_end).then(|| Self {
            from: from.clone(),
            to,
            colors,
            by: pose.translate.unwrap_or_default(),
            by_own,
            turn: turn_of(pose),
            t,
            reach,
            moves,
        })
    }

    pub(super) fn recolours(&self, around: &Recoloured) -> Recoloured {
        let now = |(from, to): &(Hsla, Hsla)| {
            colour(&Some(*from), &Some(*to), self.t).map(|now| (*from, now))
        };
        let own = self.colors.iter().filter_map(now);
        own.chain(around.iter().copied()).collect()
    }

    fn off(&self, size: Size<Pixels>) -> [f32; 2] {
        self.off_at(self.t, size)
    }

    fn off_at(&self, t: f32, size: Size<Pixels>) -> [f32; 2] {
        [
            (self.by[0] + self.by_own[0] * f32::from(size.width)) * t,
            (self.by[1] + self.by_own[1] * f32::from(size.height)) * t,
        ]
    }

    fn turned(&self) -> [f32; 2] {
        [0, 1].map(|at| mix(UNTURNED[at], self.turn[at], self.t))
    }

    fn within(&self, at: Bounds<Pixels>) -> Bounds<Pixels> {
        let grown = self
            .reach
            .map(|t| mix(UNTURNED[0], self.turn[0], t).abs())
            .into_iter()
            .fold(1., f32::max);
        let size = match self.turn[1] == UNTURNED[1] {
            true => at.size.map(|side| side * grown),
            false => {
                let across = f32::from(at.size.width).hypot(f32::from(at.size.height));
                size(px(across * grown), px(across * grown))
            }
        };
        let [first, last] = self.reach.map(|t| {
            let [across, down] = self.off_at(t, at.size);
            Bounds::centered_at(at.center() + point(px(across), px(down)), size)
        });
        first.union(&last)
    }
}

impl Swing {
    fn play<E: IntoElement + Styled + 'static>(
        self,
        mut shifted: Shifted<E>,
        id: ElementId,
        timing: &wire::Timing,
        reached: Rc<Cell<f32>>,
        ends: Option<Rc<Cell<bool>>>,
        clock: &AnimationClock,
    ) -> AnimationElement<Shifted<E>> {
        let legs = legs(timing, self.waits);
        let last = legs.len() - 1;
        shifted.ends = ends.clone();
        shifted
            .with_animations(id, legs, move |mut shifted, leg, t| {
                let held = leg < last;
                let t = match held {
                    true => 0.,
                    false => t,
                };
                reached.set(t);
                if let Some(child) = shifted.child.as_mut() {
                    ease_into(child.style(), &self.from, &self.to, t);
                }
                shifted.by = [
                    mix(self.by_from[0], self.by_to[0], t),
                    mix(self.by_from[1], self.by_to[1], t),
                ];
                shifted.turn = [
                    mix(self.turn_from[0], self.turn_to[0], t),
                    mix(self.turn_from[1], self.turn_to[1], t),
                ];
                let ended = !held && t >= 1.;
                if let Some(ends) = ends.as_ref().filter(|_| ended) {
                    ends.set(true);
                }
                shifted
            })
            .on_clock(clock)
    }
}

fn slides<E: IntoElement + Styled + 'static>(
    element: AnimationElement<Shifted<E>>,
    motion_of: u64,
    places: &Track<Slide>,
) -> AnyElement {
    let (from, timing) = match &places.play {
        Some(slide) => (Some(slide.from), &slide.timing),
        None => (None, &STILL),
    };
    let legs = legs(timing, false);
    let last = legs.len() - 1;
    element
        .with_animations(
            ElementId::NamedInteger("slides".into(), motion_of),
            legs,
            move |element, leg, t| {
                let left = match leg < last {
                    true => 1.,
                    false => 1. - t,
                };
                element.map_element(|mut shifted| {
                    shifted.slides = from.map(|from| (from, left));
                    shifted
                })
            },
        )
        .on_clock(&places.clock)
        .into_any_element()
}

fn only_waits(timing: &wire::Timing) -> bool {
    timing.delay_ms > 0 && timing.duration_ms <= OVER_BEFORE_ANOTHER_FRAME_MS
}

pub(super) fn legs(timing: &wire::Timing, waits: bool) -> Vec<Animation> {
    let animation = Animation::new(Duration::from_millis(u64::from(timing.duration_ms)));
    let animation = match timing.curve.steps.filter(|steps| *steps > 0) {
        Some(steps) => animation.with_steps(steps as usize),
        None => {
            let ease = easing(&timing.curve);
            animation.with_easing(move |t| ease(t))
        }
    };
    match timing.delay_ms {
        0 => vec![animation],
        delay => {
            let stands = Animation::new(Duration::from_millis(u64::from(delay))).with_steps(1);
            let stands = match waits {
                true => stands.essential(),
                false => stands,
            };
            match only_waits(timing) {
                true => vec![stands],
                false => vec![stands, animation],
            }
        }
    }
}

/// How far along the way of `timing` is what set off so long ago, before its curve eases it.
pub(super) fn along_after(timing: &wire::Timing, gone: Duration) -> f32 {
    let gone = gone.as_secs_f32() * 1000. - timing.delay_ms as f32;
    (gone / timing.duration_ms.max(1) as f32).clamp(0., 1.)
}

impl Place {
    /// How much of its way is left in the drawing that found it moving off. One that waits first
    /// stands, as the chain that plays it does until it hands on.
    fn left(&self, off: &SetOff, now: Instant) -> f32 {
        let timing = match off.from.brought {
            true => &self.goes,
            false => &self.slides,
        };
        let gone = now.saturating_duration_since(off.since);
        let left = |timing: &wire::Timing| 1. - easing(&timing.curve)(along_after(timing, gone));
        let timing = timing.as_ref().filter(|timing| timing.delay_ms == 0);
        timing.map_or(1., left)
    }
}

impl<E: IntoElement + Styled + 'static> Shifted<E> {
    fn drawn_in(
        &self,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &App,
    ) -> (Bounds<Pixels>, bool) {
        let slides = self.slides.filter(|(_, left)| *left != 0.);
        let on_its_way = match slides {
            Some((from, left)) => from.drawn(left, bounds),
            None => bounds,
        };
        let is_brought = slides.is_some_and(|(from, _)| from.brought);
        if self.ends.as_ref().is_some_and(|ends| ends.get()) {
            window.request_animation_frame();
        }
        let Some(place) = &self.place else {
            return (on_its_way, is_brought);
        };
        let laid = (place.slides.as_ref()).map(|_| window.laid_at(bounds));
        let within = window.clipped_by();
        let ground = place.grounds.under(&place.path);
        let mut places = place.places.borrow_mut();
        let was = places.get(&place.path).cloned();
        let plays = !crate::motion::reduced(cx);
        let moved = match &place.from {
            Some(Start::Stood(was)) => {
                let comes = place.goes.is_some() && plays;
                let gone = ground.gone_since(&was.ground, window).filter(|_| comes);
                gone.map(|gone| Away {
                    brought: true,
                    ..Away::from(was.stood(window).drawn + gone, bounds)
                })
            }
            Some(Start::Past(side)) => {
                let comes = place.goes.is_some() && plays;
                comes.then(|| Away {
                    by: side.past(within, bounds),
                    size: None,
                    brought: true,
                })
            }
            None => {
                let was = was.as_ref().zip(laid);
                let was = was.filter(|_| plays && !place.folds.step_in(window));
                let was = was.filter(|(was, _)| ground.is_still(&was.ground, window));
                let went = was.and_then(|(was, laid)| Some(was.rests.was_laid_at(window)? - laid));
                let went = went.map(|went| went - point(px(0.), place.taken.get()));
                let went = went.filter(|went| *went != Point::default());
                went.map(|went| {
                    let on_its_way = Away::from(on_its_way, bounds);
                    Away {
                        by: went + on_its_way.by,
                        ..on_its_way
                    }
                })
            }
        };
        if moved.is_some() {
            window.request_animation_frame();
        }
        let now = crate::motion::now(cx);
        let since = match slides {
            Some(_) => now,
            None => window.asked_at(cx),
        };
        let moved = moved.map(|from| SetOff { from, since });
        let moved = moved.or(was.and_then(|was| was.moved));
        let drawn = match &moved {
            Some(off) => off.from.drawn(place.left(off, now), bounds),
            None => on_its_way,
        };
        places.insert(
            place.path.clone(),
            Placed {
                rests: Stood::AsDrawn(window.drawn_bounds(bounds)),
                drawn,
                extent: place.extent,
                ground,
                within,
                over: (place.layer.as_ref())
                    .and_then(|layer| super::deferred::drawn_at(layer, window)),
                moved,
                off: Point::default(),
                painted: Painted::Nowhere,
            },
        );
        let is_brought = moved.map_or(is_brought, |off| off.from.brought);
        (drawn, is_brought)
    }

    fn stands_off(&self, off: Point<Pixels>) {
        let Some(place) = &self.place else {
            return;
        };
        if let Some(placed) = place.places.borrow_mut().get_mut(&place.path) {
            placed.off = off;
        }
    }

    fn is_painted(&self, bounds: Bounds<Pixels>, window: &Window) {
        let Some(place) = &self.place else {
            return;
        };
        if let Some(placed) = place.places.borrow_mut().get_mut(&place.path) {
            placed.painted = match self.posed {
                Some(_) => Painted::In(window.drawn_bounds(bounds + self.at)),
                None => Painted::Over,
            };
        }
    }

    fn has_given_way(&self) -> bool {
        let to = self.gives_way_to.as_ref();
        to.is_some_and(|(to, places)| places.borrow().contains_key(to))
    }

    fn turned(&self, bounds: Bounds<Pixels>, grown: f32, window: &Window) -> TransformationMatrix {
        let (_, scrolled) = self.scrolled;
        let round = self.round.as_ref().map_or(UNTURNED, Round::turned);
        let turn = [
            self.turn[0] * grown * scrolled[0] * round[0],
            self.turn[1] + scrolled[1] + round[1],
        ];
        if turn == UNTURNED {
            return TransformationMatrix::unit();
        }
        let centre = (bounds.center() + self.at).scale(window.scale_factor());
        TransformationMatrix::about(centre, [0.; 2], turn[0], turn[1])
    }
}

impl Posed {
    /// Whether what it holds is drawn as if it were not there.
    fn is_at_rest(&self) -> bool {
        let is_whole = self.cut.is_none() && self.folded.is_none();
        is_whole && self.at == Point::default() && self.turned == TransformationMatrix::unit()
    }

    fn pass(&mut self, window: &mut Window, mut pass: impl FnMut(&mut AnyElement, &mut Window)) {
        let cut = self.cut.map(|bounds| ContentMask { bounds });
        let folded = self.folded.map(|bounds| ContentMask { bounds });
        let (drawn, over, turned) = (&mut self.drawn, &mut self.over, self.turned);
        window.with_content_mask(cut, |window| {
            window.with_element_transform(turned, |window| {
                window.with_content_mask(folded, |window| pass(drawn, window));
                over.iter_mut().for_each(|over| pass(over, window));
            })
        });
    }
}

impl Element for Posed {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn moves_along(&self) -> bool {
        true
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _window: &mut Window,
        _cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.laid, ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let at = self.at;
        self.pass(window, |drawn, window| {
            window.with_element_offset(at, |window| drawn.prepaint(window, cx));
        });
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut (),
        _prepaint: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.pass(window, |drawn, window| drawn.paint(window, cx));
    }
}

impl<E: IntoElement + Styled + 'static> Element for Shifted<E> {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn moves_along(&self) -> bool {
        true
    }

    /// Where it is on its way, it says so as it is prepainted.
    fn shows(&self) -> Shows {
        Shows::Nothing
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut child = self.child.take().expect("an element is laid out once");
        let folds = !crate::motion::reduced(cx);
        if let Some(fold) = self.fold.as_mut().filter(|_| folds) {
            fold.takes(child.style());
        }
        let mut drawn = child.into_any_element();
        let layout = drawn.request_layout(window, cx);
        self.laid = Some((drawn, layout));
        let Some(fold) = self.fold.as_mut().filter(|_| folds) else {
            return (layout, ());
        };
        let frame = fold.holds(layout, window);
        let over = fold.over.as_mut();
        let over = over.map(|over| over.request_layout(window, cx));
        let held = std::iter::once(layout).chain(over);
        (window.request_layout(frame, held, cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        if self.has_given_way() {
            if let Some(ends) = &self.ends {
                ends.set(true);
            }
            return;
        }
        let goes_on = self.round.is_some() || self.ends.is_some();
        let eases = self.fold.as_ref().is_some_and(|fold| fold.takes_time());
        if goes_on || eases {
            window.shows(Shows::Box);
        }
        let (scrolled, _) = self.scrolled;
        let round = (self.round.as_ref()).map_or([0.; 2], |round| round.off(bounds.size));
        let posed = point(
            px(self.by[0] + scrolled[0] + round[0]),
            px(self.by[1] + scrolled[1] + round[1]),
        );
        let folded = (self.fold.as_mut()).and_then(|fold| fold.cut(bounds, window));
        let (drawn_in, is_brought) = self.drawn_in(bounds, window, cx);
        let (grown, middle) = match self.line {
            true => line_in(bounds.size, drawn_in),
            false => (covers(bounds.size, drawn_in.size), drawn_in.center()),
        };
        let at = posed + middle - bounds.center();
        self.at = at;
        self.stands_off(at - point(px(scrolled[0]), px(scrolled[1])));
        let turned = self.turned(bounds, grown, window);
        let (drawn, laid) = self.laid.take().expect("an element is laid out first");
        let resized = (drawn_in.size != bounds.size).then(|| drawn_in + posed);
        let mut posed = Posed {
            drawn,
            over: self.fold.as_mut().and_then(|fold| fold.over.take()),
            laid,
            at,
            turned,
            cut: self.within.or(resized),
            folded: folded.map(|bounds| bounds + at),
        };
        if is_brought || !posed.is_at_rest() {
            window.shows(Shows::Box);
        }
        if let Some(over) = self.over.as_ref().filter(|_| is_brought) {
            let mut posed = posed.into_any_element();
            posed.request_layout(window, cx);
            window.defer_draw(posed, window.element_offset(), 0, over.get());
            return;
        }
        posed.prepaint(None, None, bounds, &mut (), window, cx);
        self.posed = Some(posed);
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut (),
        _prepaint: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.is_painted(bounds, window);
        let round = self.round.as_ref();
        if let Some((round, moves)) = round.and_then(|round| Some((round, round.moves?))) {
            window.moves(round.within(bounds), moves);
        }
        if let Some(posed) = &mut self.posed {
            posed.paint(None, None, bounds, &mut (), &mut (), window, cx);
        }
    }
}

fn mark(at: impl FnOnce(Bounds<Pixels>, &mut Window, &mut App) + 'static) -> Canvas<()> {
    canvas(at, |_, _, _, _| {}).absolute().inset_0()
}

/// Tells `ground` where the box it is in lies.
fn ground_mark(ground: &Rc<Ground>, fitted: bool) -> Canvas<()> {
    let (ground, placed) = (ground.clone(), ground.clone());
    canvas(
        move |bounds, window, _| ground.lies_at(bounds, fitted, window),
        move |_, (), _, _| placed.holds_all(),
    )
    .absolute()
    .inset_0()
}

fn laid_box(bounds: Bounds<Pixels>, window: &Window) -> Bounds<Pixels> {
    Bounds::new(window.laid_at(bounds), bounds.size)
}

fn turn_of(pose: &wire::Pose) -> [f32; 2] {
    [pose.scale.unwrap_or(1.), pose.rotate_turns.unwrap_or(0.)]
}

/// Leaves `node` its looks alone. What it holds that goes on elsewhere under its name keeps that
/// name, so its ghost draws the room it had and not the node a second time.
pub(super) fn inert(node: &mut wire::Node, goes_on: &impl Fn(&String) -> bool) {
    let named = name_of(node).filter(|name| goes_on(name)).cloned();
    if let Some(interactivity) = node.interactivity_mut() {
        let motion = named.map(|name| wire::Motion {
            moves: Some(wire::Moves {
                name: Some(name),
                ..Default::default()
            }),
            ..Default::default()
        });
        *interactivity = wire::Interactivity {
            motion: motion.map(Box::new),
            ..Default::default()
        };
    }
    let children = node.children_mut().iter_mut();
    children.for_each(|child| inert(child, goes_on));
}

fn height_of(node: &wire::Node) -> Option<&wire::Timing> {
    let motion = node.interactivity()?.motion.as_deref()?;
    motion.height.as_ref()
}

fn is_shut(node: &wire::Node) -> bool {
    let closes = height_of(node).is_some_and(|height| height.duration_ms > 0);
    let is_named = node.identity().is_some();
    is_named & closes & node.children().is_empty()
}

pub(super) fn solid(fill: &Option<Fill>) -> Option<Hsla> {
    match fill {
        Some(Fill::Color(background)) => background.as_solid(),
        None => None,
    }
}

pub(super) fn motion_key(path: &AuthoredPath, id: &ElementId) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut key = std::hash::DefaultHasher::new();
    (path, id, "motion").hash(&mut key);
    key.finish()
}

pub(super) fn along(timing: &wire::Timing, alternate: bool, window: &Window) -> (f32, Moves) {
    let lasts = Duration::from_millis(u64::from(timing.duration_ms.max(1)));
    let delay = Duration::from_millis(u64::from(timing.delay_ms));
    let steps = timing.curve.steps.and_then(NonZeroU32::new);
    let (t, moves) = window.round(lasts, delay, steps.filter(|_| !alternate));
    let ease = easing(&timing.curve);
    match (alternate, steps) {
        (true, _) => (ease(1. - (2. * t - 1.).abs()), moves),
        (false, Some(_)) => (t, moves),
        (false, None) => (ease(t), moves),
    }
}

pub(super) fn recolour(mut style: Arc<StyleRefinement>, by: &Recoloured) -> Arc<StyleRefinement> {
    let now = |colour: Option<Hsla>| {
        let same = |(from, _): &&(Hsla, Hsla)| Some(*from) == colour;
        by.iter().find(same).map(|(_, now)| *now)
    };
    if let Some(now) = now(solid(&style.background)) {
        let now = gpui_kit::solid_background(now);
        Arc::make_mut(&mut style).background = Some(Fill::Color(now));
    }
    if let Some(now) = now(style.border_color) {
        Arc::make_mut(&mut style).border_color = Some(now);
    }
    if let Some(now) = now(style.text.color) {
        Arc::make_mut(&mut style).text.color = Some(now);
    }
    style
}

pub(super) fn easing(curve: &wire::Curve) -> Rc<dyn Fn(f32) -> f32> {
    if let Some(steps) = curve.steps.filter(|steps| *steps > 0) {
        let steps = steps as f32;
        return Rc::new(move |t| (t * steps).floor().min(steps) / steps);
    }
    if let Some(damping) = curve.spring_damping {
        return Rc::new(move |t| spring(damping, t));
    }
    if let Some(points) = curve.bezier {
        return Rc::new(move |t| bezier(points, t));
    }
    Rc::new(|t| t)
}

fn of_own(from: &Option<Length>, to: &Option<Length>, side: &Option<Length>) -> Option<f32> {
    let fraction = |length: &Option<Length>| match length {
        Some(Length::Definite(DefiniteLength::Fraction(share))) => Some(*share),
        _ => None,
    };
    if from == to {
        return Some(0.);
    }
    let side = fraction(side).filter(|side| *side > 0.)?;
    Some((fraction(to)? - fraction(from)?) / side)
}

fn reach(curve: &wire::Curve) -> [f32; 2] {
    match (curve.steps, curve.spring_damping, curve.bezier) {
        (Some(1..), _, _) | (_, None, None) => [0., 1.],
        (_, Some(_), _) => [0., 2.],
        (_, None, Some([_, y1, _, y2])) => [y1.min(y2).min(0.), y1.max(y2).max(1.)],
    }
}

fn spring(damping: f32, t: f32) -> f32 {
    if t >= 1. {
        return 1.;
    }
    let damping = damping.clamp(f32::EPSILON, 1.);
    let natural = SETTLED_DECAY / damping;
    let decay = (-damping * natural * t).exp();
    if damping >= 1. {
        return 1. - (1. + natural * t) * decay;
    }
    let damped = natural * (1. - damping * damping).sqrt();
    1. - decay * ((damped * t).cos() + damping * natural / damped * (damped * t).sin())
}

pub(super) fn bezier([x1, y1, x2, y2]: [f32; 4], t: f32) -> f32 {
    if t >= 1. {
        return 1.;
    }
    let (x1, x2) = (x1.clamp(0., 1.), x2.clamp(0., 1.));
    let along = |a: f32, b: f32, u: f32| {
        3. * (1. - u) * (1. - u) * u * a + 3. * (1. - u) * u * u * b + u * u * u
    };
    let (mut low, mut high) = (0f32, 1f32);
    for _ in 0..BISECTIONS {
        let middle = (low + high) / 2.;
        match along(x1, x2, middle) < t {
            true => low = middle,
            false => high = middle,
        }
    }
    along(y1, y2, (low + high) / 2.)
}

fn mix(from: f32, to: f32, t: f32) -> f32 {
    from + (to - from) * t
}

macro_rules! ease_fields {
    ($slot:expr, $from:expr, $to:expr, $t:expr, $mixed:expr, [$($field:ident),+]) => {
        $( eased(&mut $slot.$field, &$from.$field, &$to.$field, $t, $mixed); )+
    };
}

pub(super) fn ease_into(
    style: &mut StyleRefinement,
    from: &StyleRefinement,
    to: &StyleRefinement,
    t: f32,
) {
    let ends = match t >= 1. {
        true => to,
        false => from,
    };
    if from.display != to.display {
        style.display = ends.display;
    }
    if from.visibility != to.visibility {
        style.visibility = ends.visibility;
    }
    if from.box_shadow != to.box_shadow {
        style.box_shadow = ends.box_shadow.clone();
    }
    if from.opacity != to.opacity {
        let opacity = mix(from.opacity.unwrap_or(1.), to.opacity.unwrap_or(1.), t);
        style.opacity = Some(opacity);
    }
    eased(
        &mut style.background,
        &from.background,
        &to.background,
        t,
        fill,
    );
    eased(
        &mut style.border_color,
        &from.border_color,
        &to.border_color,
        t,
        colour,
    );
    eased(
        &mut style.text.color,
        &from.text.color,
        &to.text.color,
        t,
        colour,
    );
    eased(
        &mut style.text.font_size,
        &from.text.font_size,
        &to.text.font_size,
        t,
        size_of_words,
    );
    ease_fields!(
        style.padding,
        from.padding,
        to.padding,
        t,
        definite,
        [top, right, bottom, left]
    );
    ease_fields!(
        style.margin,
        from.margin,
        to.margin,
        t,
        length,
        [top, right, bottom, left]
    );
    ease_fields!(
        style.inset,
        from.inset,
        to.inset,
        t,
        length,
        [top, right, bottom, left]
    );
    ease_fields!(
        style.border_widths,
        from.border_widths,
        to.border_widths,
        t,
        absolute,
        [top, right, bottom, left]
    );
    ease_fields!(
        style.corner_radii,
        from.corner_radii,
        to.corner_radii,
        t,
        absolute,
        [top_left, top_right, bottom_right, bottom_left]
    );
    ease_fields!(style.size, from.size, to.size, t, length, [width, height]);
    ease_fields!(
        style.min_size,
        from.min_size,
        to.min_size,
        t,
        length,
        [width, height]
    );
    ease_fields!(
        style.max_size,
        from.max_size,
        to.max_size,
        t,
        length,
        [width, height]
    );
    ease_fields!(style.gap, from.gap, to.gap, t, definite, [width, height]);
}

fn eased<T: PartialEq>(
    slot: &mut Option<T>,
    from: &Option<T>,
    to: &Option<T>,
    t: f32,
    mixed: fn(&Option<T>, &Option<T>, f32) -> Option<T>,
) {
    if from != to {
        *slot = mixed(from, to, t);
    }
}

fn colour(from: &Option<Hsla>, to: &Option<Hsla>, t: f32) -> Option<Hsla> {
    if t >= 1. {
        return *to;
    }
    let clear = |colour: Hsla| Hsla { a: 0., ..colour };
    let (from, to) = match (from, to) {
        (Some(from), Some(to)) => (*from, *to),
        (None, Some(to)) => (clear(*to), *to),
        (Some(from), None) => (*from, clear(*from)),
        (None, None) => return None,
    };
    let (from, to) = (Rgba::from(from), Rgba::from(to));
    Some(Hsla::from(Rgba {
        r: mix(from.r, to.r, t),
        g: mix(from.g, to.g, t),
        b: mix(from.b, to.b, t),
        a: mix(from.a, to.a, t),
    }))
}

fn fill(from: &Option<Fill>, to: &Option<Fill>, t: f32) -> Option<Fill> {
    if t >= 1. {
        return to.clone();
    }
    let solid = |fill: &Option<Fill>| match fill {
        Some(Fill::Color(background)) => background.as_solid().map(Some),
        None => Some(None),
    };
    match (solid(from), solid(to)) {
        (Some(from_solid), Some(to_solid)) => colour(&from_solid, &to_solid, t)
            .map(|mixed| Fill::Color(gpui_kit::solid_background(mixed))),
        _ => from.clone(),
    }
}

fn pixels(length: AbsoluteLength) -> Option<f32> {
    match length {
        AbsoluteLength::Pixels(pixels) => Some(f32::from(pixels)),
        AbsoluteLength::Rems(rems) => (rems.0 == 0.).then_some(0.),
    }
}

fn in_rems(length: AbsoluteLength) -> Option<f32> {
    match length {
        AbsoluteLength::Pixels(pixels) => (f32::from(pixels) == 0.).then_some(0.),
        AbsoluteLength::Rems(rems) => Some(rems.0),
    }
}

fn absolute(
    from: &Option<AbsoluteLength>,
    to: &Option<AbsoluteLength>,
    t: f32,
) -> Option<AbsoluteLength> {
    if t >= 1. {
        return *to;
    }
    let none = AbsoluteLength::Pixels(px(0.));
    let (a, b) = (from.unwrap_or(none), to.unwrap_or(none));
    if let Some((a, b)) = pixels(a).zip(pixels(b)) {
        return Some(AbsoluteLength::Pixels(px(mix(a, b, t))));
    }
    match in_rems(a).zip(in_rems(b)) {
        Some((a, b)) => Some(AbsoluteLength::Rems(gpui_kit::rems(mix(a, b, t)))),
        None => *from,
    }
}

fn size_of_words(
    from: &Option<AbsoluteLength>,
    to: &Option<AbsoluteLength>,
    t: f32,
) -> Option<AbsoluteLength> {
    match from.is_some() && to.is_some() {
        true => absolute(from, to, t),
        false if t >= 1. => *to,
        false => *from,
    }
}

fn definite(
    from: &Option<DefiniteLength>,
    to: &Option<DefiniteLength>,
    t: f32,
) -> Option<DefiniteLength> {
    if t >= 1. {
        return *to;
    }
    let none = DefiniteLength::Absolute(AbsoluteLength::Pixels(px(0.)));
    match (from.unwrap_or(none), to.unwrap_or(none)) {
        (DefiniteLength::Absolute(a), DefiniteLength::Absolute(b)) => {
            absolute(&Some(a), &Some(b), t).map(DefiniteLength::Absolute)
        }
        (DefiniteLength::Fraction(a), DefiniteLength::Fraction(b)) => {
            Some(DefiniteLength::Fraction(mix(a, b, t)))
        }
        _ => *from,
    }
}

fn length(from: &Option<Length>, to: &Option<Length>, t: f32) -> Option<Length> {
    if t >= 1. {
        return *to;
    }
    match (from, to) {
        (Some(Length::Definite(a)), Some(Length::Definite(b))) => {
            definite(&Some(*a), &Some(*b), t).map(Length::Definite)
        }
        _ => *from,
    }
}

#[cfg(test)]
mod curve_tests {
    use super::*;

    #[test]
    fn every_curve_starts_at_rest_and_ends_arrived() {
        let curves = [
            wire::Curve::default(),
            wire::Curve {
                bezier: Some([0.05, 0.7, 0.1, 1.0]),
                ..Default::default()
            },
            wire::Curve {
                spring_damping: Some(0.6),
                ..Default::default()
            },
            wire::Curve {
                steps: Some(3),
                ..Default::default()
            },
        ];
        for curve in curves {
            let ease = easing(&curve);
            assert!(ease(0.).abs() < 1e-3, "{curve:?}");
            assert_eq!(ease(1.), 1., "{curve:?}");
        }
    }

    #[test]
    fn a_colour_halfway_is_between_its_ends() {
        let red: Hsla = gpui_kit::rgb(0xff0000).into();
        let blue: Hsla = gpui_kit::rgb(0x0000ff).into();
        let half = Rgba::from(colour(&Some(red), &Some(blue), 0.5).unwrap());
        assert!((half.r - 0.5).abs() < 0.02, "{half:?}");
        assert!((half.b - 0.5).abs() < 0.02, "{half:?}");
    }
}

#[cfg(test)]
mod name_tests {
    use super::*;

    fn at(path: &str) -> AuthoredPath {
        let id = |id: &str| wire::ElementIdWire::Name(id.to_owned().into());
        path.split('/').map(id).collect()
    }

    fn names(held: &[(&str, &str)]) -> Names {
        let mut names = Names::default();
        for (name, path) in held {
            names.saw(name, &at(path));
        }
        names
    }

    #[test]
    fn a_name_takes_its_node_and_what_it_holds_to_another_path() {
        let was = names(&[("face", "a/face")]);
        let now = names(&[("face", "b/large")]);
        let across = |path: &str| was.across(&at(path), &now);
        assert_eq!(across("a/face"), Some((at("b/large"), Carried::Itself)));
        assert_eq!(
            across("a/face/dot"),
            Some((at("b/large/dot"), Carried::Along))
        );
        assert_eq!(across("a"), None);
        assert_eq!(was.across(&at("a/face"), &was), None, "it stands still");
        assert_eq!(
            was.across(&at("a/face"), &names(&[])),
            None,
            "its name is gone"
        );
    }

    #[test]
    fn a_name_within_another_goes_by_itself_only_where_its_holder_does_not_take_it() {
        let was = names(&[("row", "a"), ("face", "a/face")]);
        let along = names(&[("row", "b"), ("face", "b/face")]);
        let apart = names(&[("row", "b"), ("face", "c/face")]);
        let across = |now| was.across(&at("a/face"), now);
        assert_eq!(across(&along), Some((at("b/face"), Carried::Along)));
        assert_eq!(across(&apart), Some((at("c/face"), Carried::Itself)));
    }

    #[test]
    fn a_path_a_nearer_name_brought_another_node_to_is_that_nodes_alone() {
        let was = names(&[("row", "a"), ("face", "c/face")]);
        let now = names(&[("row", "b"), ("face", "b/face")]);
        assert_eq!(was.across(&at("a/face"), &now), None);
        let brought = was.across(&at("c/face"), &now);
        assert_eq!(brought, Some((at("b/face"), Carried::Itself)));
    }
}
