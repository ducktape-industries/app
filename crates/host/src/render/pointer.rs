//! The window's pointer router: one listener per pointer event, and what it decides: the text a
//! left drag selects in the scope it began in (the nearest scroller or overlay, else the view's
//! pane), which takes the window's keys so Copy reaches it, what a left drag carries instead
//! (`carry`), and which view tooltip is open.
use super::boundary::{Order, Reading};
use super::*;
use gpui_kit::{
    DispatchPhase, DrawnBounds, EntityId, Global, Hitbox, HitboxBehavior, InputEvent as _,
    LongPressEvent, MouseButton, MouseDownEvent, MouseExitEvent, MouseMoveEvent, MouseUpEvent,
    ScrollDelta, ScrollEvent, TextLayout, TouchPhase, WeakEntity, WindowId,
};
use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::ops::Range;
use std::rc::{Rc, Weak};

mod carry;
pub use carry::{Carried, Hand, LetGo, Load, lifts, strays, with_a_hand};
pub(super) use carry::{Laid, LiftSpec};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) struct NodeKey {
    tree: EntityId,
    path: AuthoredPath,
    place: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) enum ScopeKey {
    Pane(EntityId),
    Node(NodeKey),
}

impl ScopeKey {
    fn tree(&self) -> EntityId {
        match self {
            Self::Pane(tree) => *tree,
            Self::Node(key) => key.tree,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mark {
    Scope,
    /// A press on it is its own: no text is selected by it.
    Claim,
    /// A press on it and every move after it are its own: nothing around it is carried by it.
    Keeps,
    /// It hears the pointer's moves and its release: it moves what is in it by itself.
    Follows,
    Surface,
}

fn follows(node: &wire::Node) -> Option<Mark> {
    let heard = node.interactivity()?;
    (heard.on_mouse_move.is_some() && heard.on_mouse_up.is_some()).then_some(Mark::Follows)
}

fn mark_of(node: &wire::Node, styles: &super::DrawnStyles) -> Option<Mark> {
    let consumes = node
        .interactivity()
        .is_some_and(|interactivity| interactivity.consumes_click);
    match node {
        wire::Node::Field { .. } | wire::Node::ResizeHandle { .. } => Some(Mark::Keeps),
        _ if consumes => Some(Mark::Claim),
        wire::Node::UniformList { .. } | wire::Node::List { .. } | wire::Node::Overlay { .. } => {
            Some(Mark::Scope)
        }
        wire::Node::Container(view_wire::ContainerNode { style, .. }) => {
            let style = &styles[*style];
            let scroll = Some(gpui_kit::Overflow::Scroll);
            (style.overflow.x == scroll || style.overflow.y == scroll).then_some(Mark::Scope)
        }
        _ => None,
    }
}

impl ViewTree {
    pub(super) fn marked(
        &self,
        node: &wire::Node,
        entered: bool,
        place: u64,
        child: AnyElement,
        cx: &Context<Self>,
    ) -> AnyElement {
        let marks = [mark_of(node, &self.styles), follows(node)];
        marks.into_iter().flatten().fold(child, |child, mark| {
            let key = ScopeKey::Node(NodeKey {
                tree: cx.entity_id(),
                path: self.authored_path.clone(),
                place: if entered { 0 } else { place },
            });
            Marked { mark, key, child }.into_any_element()
        })
    }
}

impl ViewTree {
    pub(super) fn tipped(
        &self,
        spec: TipSpec,
        entered: bool,
        place: u64,
        child: AnyElement,
        cx: &Context<Self>,
    ) -> AnyElement {
        let key = NodeKey {
            tree: cx.entity_id(),
            path: self.authored_path.clone(),
            place: if entered { 0 } else { place },
        };
        Tipped {
            key,
            tree: cx.entity().downgrade(),
            spec,
            child,
        }
        .into_any_element()
    }
}

pub(super) fn holds_long_press(hitbox: &Hitbox, holds: Holds, window: &mut Window, cx: &mut App) {
    let Some(router) = router(window, cx).filter(|router| !router.borrow().covering) else {
        return;
    };
    let fresh = || Hold {
        hitbox: hitbox.clone(),
        holds: holds.clone(),
    };
    let (hold, new) = kept("long-press-hold".into(), window, fresh);
    *hold.borrow_mut() = fresh();
    if new {
        router.borrow_mut().holds.push(Rc::downgrade(&hold));
    }
}

pub(super) fn surface(tree: EntityId, child: AnyElement) -> AnyElement {
    TipSurface { tree, child }.into_any_element()
}

pub(super) fn pane(tree: EntityId, child: AnyElement) -> AnyElement {
    Marked {
        mark: Mark::Scope,
        key: ScopeKey::Pane(tree),
        child,
    }
    .into_any_element()
}

pub(super) fn lifted(tree: EntityId, child: AnyElement) -> AnyElement {
    Marked {
        mark: Mark::Surface,
        key: ScopeKey::Pane(tree),
        child,
    }
    .into_any_element()
}

#[derive(Clone)]
struct Region {
    mark: Mark,
    key: ScopeKey,
    depth: usize,
    trees: Vec<EntityId>,
    hitbox: Hitbox,
}

#[derive(Clone)]
pub(super) struct TipSpec {
    pub(super) request: u32,
    pub(super) hoverable: bool,
    pub(super) text: Option<TextLayout>,
}

struct TipSource {
    tree: WeakEntity<ViewTree>,
    spec: TipSpec,
    before_what_it_holds: Hitbox,
    hitbox: Hitbox,
}

struct Surface {
    tree: EntityId,
    hitbox: Hitbox,
}

/// Where in a hitbox a held finger is not the tooltip's of what is around it.
#[derive(Clone)]
pub(super) enum Holds {
    All,
    Beside(TextLayout, Vec<Range<usize>>),
    On(TextLayout, Vec<Range<usize>>),
}

impl Holds {
    fn at(&self, position: Point<Pixels>) -> bool {
        let is_on = |layout: &TextLayout, words: &[Range<usize>]| {
            let index = layout.index_for_position(position);
            index.is_ok_and(|index| words.iter().any(|words| words.contains(&index)))
        };
        match self {
            Holds::All => true,
            Holds::Beside(layout, words) => !is_on(layout, words),
            Holds::On(layout, words) => is_on(layout, words),
        }
    }
}

struct Hold {
    hitbox: Hitbox,
    holds: Holds,
}

#[derive(Clone)]
struct OpenTip {
    tree: WeakEntity<ViewTree>,
    request: u32,
    character: Option<u32>,
    hoverable: bool,
}

impl OpenTip {
    fn same(&self, other: &Self) -> bool {
        (self.tree.entity_id(), self.request, self.character)
            == (other.tree.entity_id(), other.request, other.character)
    }
}

pub(super) struct Participant {
    id: u64,
    scope: Option<ScopeKey>,
    order: Order,
    hitbox: Hitbox,
    at: DrawnBounds,
    text: SharedString,
    layout: TextLayout,
    view: EntityId,
    painted: Option<Range<usize>>,
}

#[derive(Clone, Debug, PartialEq)]
struct Spot {
    id: u64,
    order: Reading,
    index: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Selection {
    scope: ScopeKey,
    anchor: Spot,
    cursor: Spot,
}

/// `Held` is a press on something that can be carried, which a move lifts; `Carrying` has it, pressed
/// at `from`. One pressed `in_a_field` is carried without the field hearing it, which would select.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Gesture {
    #[default]
    Idle,
    Held {
        at: Point<Pixels>,
        in_a_field: bool,
    },
    Carrying {
        from: Point<Pixels>,
        in_a_field: bool,
    },
    Selecting {
        at: Point<Pixels>,
        moved: bool,
    },
}

enum Input<'a> {
    Press(&'a MouseDownEvent, Option<Carried>),
    Move(&'a MouseMoveEvent),
    Release,
    Wheel,
    Frame,
    Exit,
    Drawn,
    LongPress(&'a LongPressEvent, DispatchPhase),
}

#[derive(Default)]
struct Effects {
    notify: Vec<EntityId>,
    scroll: Option<(Point<Pixels>, Point<Pixels>)>,
    arm: bool,
    tip: TipChange,
    claim: bool,
    keys: bool,
    carry: Option<carry::Step>,
}

type Rows = Vec<Rc<RefCell<Participant>>>;

type TipChange = Option<(Option<OpenTip>, Option<OpenTip>)>;

#[derive(Default)]
pub struct Router {
    regions: Vec<Weak<RefCell<Region>>>,
    /// Each by its id, which is higher than all before it.
    participants: Vec<(u64, Weak<RefCell<Participant>>)>,
    #[cfg(test)]
    went_through_all: usize,
    next_id: u64,
    gesture: Gesture,
    selection: Option<Selection>,
    took: bool,
    armed: bool,
    selects: bool,
    tips: Vec<Weak<RefCell<TipSource>>>,
    surfaces: Vec<Weak<RefCell<Surface>>>,
    holds: Vec<Weak<RefCell<Hold>>>,
    covering: bool,
    open: Option<OpenTip>,
    held: bool,
    keys: Option<FocusHandle>,
    hand: Option<WeakEntity<Hand>>,
    sources: Vec<Weak<RefCell<carry::Source>>>,
    in_hand: Option<Carried>,
}

impl Router {
    fn step(&mut self, input: Input, window: &Window) -> Effects {
        match input {
            Input::Press(event, held) => {
                let effects = self.press(event, held, window);
                Effects {
                    tip: self.pressed_off(window),
                    ..effects
                }
            }
            Input::Move(event) => {
                let effects = self.moved(event, window);
                let carrying = matches!(self.gesture, Gesture::Carrying { .. });
                Effects {
                    tip: match carrying {
                        true => self.left_window(),
                        false => self.hovered(window),
                    },
                    ..effects
                }
            }
            Input::Release => self.release(),
            Input::Wheel => self.wheeled(),
            Input::Frame => self.frame(window),
            Input::Exit => Effects {
                tip: self.left_window(),
                ..Effects::default()
            },
            Input::Drawn => Effects {
                tip: match self.open.is_some() {
                    true => self.hovered(window),
                    false => None,
                },
                ..Effects::default()
            },
            Input::LongPress(event, phase) => self.long_pressed(event, phase, window),
        }
    }

    fn regions(&mut self) -> Vec<Rc<RefCell<Region>>> {
        self.regions.retain(|region| region.strong_count() > 0);
        self.regions.iter().filter_map(Weak::upgrade).collect()
    }

    fn live(&mut self) -> Rows {
        #[cfg(test)]
        {
            self.went_through_all += 1;
        }
        let rows = self.participants.iter();
        rows.filter_map(|(_, row)| row.upgrade()).collect()
    }

    fn row(&self, id: u64) -> Option<Rc<RefCell<Participant>>> {
        let at = self.participants.binary_search_by_key(&id, |(id, _)| *id);
        self.participants[at.ok()?].1.upgrade()
    }

    /// Those that are gone make room, and are looked for once there is no more of it: every text that
    /// comes would go through all there are otherwise.
    fn takes_in(&mut self, id: u64, row: &Rc<RefCell<Participant>>) {
        let rows = &mut self.participants;
        if rows.len() == rows.capacity() {
            rows.retain(|(_, row)| row.strong_count() > 0);
            rows.reserve(rows.len());
        }
        rows.push((id, Rc::downgrade(row)));
    }

    fn rows(&mut self, scope: &ScopeKey) -> Rows {
        let mut rows: Rows = self
            .live()
            .into_iter()
            .filter(|row| row.borrow().scope.as_ref() == Some(scope))
            .collect();
        rows.sort_by_cached_key(|row| {
            let row = row.borrow();
            (row.order.now(), row.id)
        });
        rows
    }

    fn visible(&mut self, scope: &ScopeKey) -> Option<Bounds<Pixels>> {
        self.regions().into_iter().find_map(|region| {
            let region = region.borrow();
            (region.mark == Mark::Scope && region.key == *scope).then(|| visible(&region.hitbox))
        })
    }

    fn scope_at(&mut self, window: &Window) -> (Option<ScopeKey>, Option<Spot>) {
        let hovered = self.live().into_iter().find(|row| {
            let row = row.borrow();
            row.scope.is_some() && row.hitbox.is_hovered(window)
        });
        if let Some(row) = hovered {
            let row = row.borrow();
            let at = window.mouse_position();
            let spot = Spot {
                id: row.id,
                order: row.order.now(),
                index: caret(&row.text, &row.layout, at),
            };
            return (row.scope.clone(), Some(spot));
        }
        let innermost = self
            .regions()
            .into_iter()
            .filter(|region| {
                let region = region.borrow();
                region.mark == Mark::Scope && region.hitbox.is_hovered(window)
            })
            .max_by_key(|region| region.borrow().depth);
        (innermost.map(|region| region.borrow().key.clone()), None)
    }

    fn press(&mut self, event: &MouseDownEvent, held: Option<Carried>, window: &Window) -> Effects {
        let before = self.selection.clone();
        self.took = false;
        let regions = self.regions();
        let presses = |mark: Mark| {
            let mut regions = regions.iter().map(|region| region.borrow());
            regions.any(|region| region.mark == mark && region.hitbox.is_hovered(window))
        };
        let in_a_field = presses(Mark::Keeps);
        let claimed = in_a_field || presses(Mark::Claim);
        self.in_hand = held;
        if self.in_hand.is_some() {
            self.gesture = Gesture::Held {
                at: event.position,
                in_a_field,
            };
            if !claimed {
                self.selection = None;
            }
            return self.views_painted_otherwise_than(&before);
        }
        if claimed {
            self.gesture = Gesture::Idle;
            return Effects::default();
        }
        let (scope, on_text) = self.scope_at(window);
        let bounds = scope.as_ref().and_then(|scope| self.visible(scope));
        let (Some(scope), Some(bounds)) = (scope, bounds) else {
            self.gesture = Gesture::Idle;
            self.selection = None;
            return self.views_painted_otherwise_than(&before);
        };
        let rows = self.rows(&scope);
        let cursor = spot_at(clamp(event.position, bounds), &rows, window);
        self.selection = match (event.click_count, cursor, on_text) {
            (1, Some(cursor), _) => {
                let anchor = before
                    .as_ref()
                    .filter(|held| event.modifiers.shift && held.scope == scope)
                    .map_or_else(|| cursor.clone(), |held| held.anchor.clone());
                Some(Selection {
                    scope,
                    anchor,
                    cursor,
                })
            }
            (1, None, _) | (_, _, None) => None,
            (clicks, _, Some(on)) => around(&rows, &on, clicks).map(|(anchor, cursor)| Selection {
                scope,
                anchor,
                cursor,
            }),
        };
        self.gesture = match event.click_count {
            1 => Gesture::Selecting {
                at: event.position,
                moved: false,
            },
            _ => Gesture::Idle,
        };
        let words_taken = event.click_count > 1 && !self.text().is_empty();
        Effects {
            keys: words_taken,
            ..self.views_painted_otherwise_than(&before)
        }
    }

    fn moved(&mut self, event: &MouseMoveEvent, window: &Window) -> Effects {
        let is_down = event.pressed_button == Some(MouseButton::Left);
        match self.gesture {
            Gesture::Idle => Effects::default(),
            Gesture::Held { .. } | Gesture::Carrying { .. } => self.carry(event.position, is_down),
            Gesture::Selecting { .. } if !is_down => self.release(),
            Gesture::Selecting { .. } => {
                self.gesture = Gesture::Selecting {
                    at: event.position,
                    moved: true,
                };
                self.follow(event.position, window)
            }
        }
    }

    fn follow(&mut self, at: Point<Pixels>, window: &Window) -> Effects {
        let before = self.selection.clone();
        let Some(selection) = before.clone() else {
            return Effects::default();
        };
        let Some(bounds) = self.visible(&selection.scope) else {
            return Effects::default();
        };
        let rows = self.rows(&selection.scope);
        let inside = clamp(at, bounds);
        if let Some(cursor) = spot_at(inside, &rows, window) {
            self.selection = Some(Selection {
                cursor,
                ..selection
            });
        }
        let mut effects = self.views_painted_otherwise_than(&before);
        let past = at - inside;
        if past != Point::default() {
            effects.scroll = Some((bounds.center(), past));
            effects.arm = true;
        }
        effects
    }

    fn release(&mut self) -> Effects {
        let Gesture::Selecting { moved, .. } = self.gesture else {
            return self.let_go(carry::Step::LetGo);
        };
        self.gesture = Gesture::Idle;
        let before = self.selection.clone();
        let taken = !self.text().is_empty();
        self.took = moved && taken;
        if !taken {
            self.selection = None;
        }
        Effects {
            keys: taken,
            ..self.views_painted_otherwise_than(&before)
        }
    }

    fn frame(&mut self, window: &Window) -> Effects {
        self.armed = false;
        match self.gesture {
            Gesture::Selecting { at, .. } => self.follow(at, window),
            _ => Effects::default(),
        }
    }

    fn wheeled(&self) -> Effects {
        Effects {
            arm: matches!(self.gesture, Gesture::Selecting { .. }),
            ..Effects::default()
        }
    }

    fn tip_at(&mut self, window: &Window) -> Option<OpenTip> {
        self.source_at(window).map(|(_, tip)| tip)
    }

    fn source_at(&mut self, window: &Window) -> Option<(usize, OpenTip)> {
        self.tips.retain(|source| source.strong_count() > 0);
        let at = window.mouse_position();
        let hovered = self
            .tips
            .iter()
            .filter_map(Weak::upgrade)
            .filter_map(|source| {
                let source = source.borrow();
                if !source.hitbox.is_hovered(window) {
                    return None;
                }
                let character = match &source.spec.text {
                    Some(layout) => Some(u32::try_from(layout.index_for_position(at).ok()?).ok()?),
                    None => None,
                };
                let tip = OpenTip {
                    tree: source.tree.clone(),
                    request: source.spec.request,
                    character,
                    hoverable: source.spec.hoverable,
                };
                Some((window.hitbox_index(source.before_what_it_holds.id)?, tip))
            });
        hovered.max_by_key(|(order, _)| *order)
    }

    fn held_at(&mut self, window: &Window) -> Option<usize> {
        self.holds.retain(|hold| hold.strong_count() > 0);
        self.holds
            .iter()
            .filter_map(Weak::upgrade)
            .filter_map(|hold| {
                let hold = hold.borrow();
                let holds =
                    hold.hitbox.is_hovered(window) && hold.holds.at(window.mouse_position());
                holds.then(|| window.hitbox_index(hold.hitbox.id)).flatten()
            })
            .max()
    }

    fn over_surface(&mut self, window: &Window) -> bool {
        let Some(tree) = self.open.as_ref().map(|open| open.tree.entity_id()) else {
            return false;
        };
        self.surfaces.retain(|surface| surface.strong_count() > 0);
        self.surfaces
            .iter()
            .filter_map(Weak::upgrade)
            .any(|surface| {
                let surface = surface.borrow();
                surface.tree == tree && surface.hitbox.is_hovered(window)
            })
    }

    fn over_open(&mut self, window: &Window) -> bool {
        self.open.as_ref().is_some_and(|open| open.hoverable) && self.over_surface(window)
    }

    fn under_its_tip(&mut self, window: &Window) -> bool {
        let Some(open) = self.open.clone() else {
            return false;
        };
        if !self.over_surface(window) {
            return false;
        }
        let at = window.mouse_position();
        self.tips.retain(|source| source.strong_count() > 0);
        self.tips.iter().filter_map(Weak::upgrade).any(|source| {
            let source = source.borrow();
            let its_own = source.tree.entity_id() == open.tree.entity_id()
                && source.spec.request == open.request;
            its_own && visible(&source.hitbox).contains(&at)
        })
    }

    fn tip_to(&mut self, wanted: Option<OpenTip>) -> TipChange {
        let same = match (&self.open, &wanted) {
            (Some(open), Some(wanted)) => open.same(wanted),
            (open, wanted) => open.is_none() && wanted.is_none(),
        };
        let closed = std::mem::replace(&mut self.open, wanted.clone());
        (!same).then_some((closed, wanted))
    }

    fn hovered(&mut self, window: &Window) -> TipChange {
        let kept_open = self.held || self.over_open(window) || self.under_its_tip(window);
        if kept_open {
            return None;
        }
        let wanted = self.tip_at(window);
        self.tip_to(wanted)
    }

    fn pressed_off(&mut self, window: &Window) -> TipChange {
        let plain = self.open.as_ref().is_some_and(|open| !open.hoverable);
        let closes = plain && !self.held && !self.over_surface(window);
        match closes {
            true => self.tip_to(None),
            false => None,
        }
    }

    fn left_window(&mut self) -> TipChange {
        match self.held {
            true => None,
            false => self.tip_to(None),
        }
    }

    fn long_pressed(
        &mut self,
        event: &LongPressEvent,
        phase: DispatchPhase,
        window: &Window,
    ) -> Effects {
        match (&event.phase, phase) {
            (TouchPhase::Started, DispatchPhase::Capture) => {
                let Some((order, wanted)) = self.source_at(window) else {
                    return Effects::default();
                };
                let aux_inside = self.held_at(window).is_some_and(|held| held > order);
                if aux_inside {
                    return Effects::default();
                }
                self.held = true;
                Effects {
                    tip: self.tip_to(Some(wanted)),
                    claim: true,
                    ..Effects::default()
                }
            }
            (TouchPhase::Ended | TouchPhase::Cancelled, DispatchPhase::Capture) if self.held => {
                self.held = false;
                Effects {
                    tip: self.tip_to(None),
                    ..Effects::default()
                }
            }
            _ => Effects::default(),
        }
    }

    fn text(&mut self) -> String {
        let Some(selection) = self.selection.clone() else {
            return String::new();
        };
        let (start, end) = self.ends(&selection);
        self.rows(&selection.scope)
            .iter()
            .filter_map(|row| {
                let row = row.borrow();
                covered(&start, &end, &(row.order.now(), row.id), &row.text)
                    .map(|range| row.text[range].to_owned())
            })
            .filter(|text| !text.trim().is_empty())
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn range_of(&self, row: &Participant) -> Option<Range<usize>> {
        let selection = self.selection.as_ref()?;
        if row.scope.as_ref() != Some(&selection.scope) {
            return None;
        }
        let (start, end) = self.ends(selection);
        covered(&start, &end, &(row.order.now(), row.id), &row.text)
    }

    /// Asked of every text as it is painted, so it goes through none of the others.
    fn painted(&self, participant: u64) -> Option<Range<usize>> {
        let row = self.row(participant)?;
        let range = self.range_of(&row.borrow());
        row.borrow_mut().painted = range.clone();
        range
    }

    fn ends(&self, selection: &Selection) -> (At, At) {
        let Selection {
            scope,
            anchor,
            cursor,
        } = selection;
        let from = self.resolve(anchor, &cursor.order, scope);
        let to = self.resolve(cursor, &anchor.order, scope);
        match from <= to {
            true => (from, to),
            false => (to, from),
        }
    }

    /// Where `spot` is now. With its text gone from the scope, it is before or after all the scope has.
    fn resolve(&self, spot: &Spot, other: &Reading, scope: &ScopeKey) -> At {
        let row = self.row(spot.id);
        if let Some(row) = row.filter(|row| row.borrow().scope.as_ref() == Some(scope)) {
            let row = row.borrow();
            return (
                (row.order.now(), row.id),
                row.text.floor_char_boundary(spot.index),
            );
        }
        match spot.order <= *other {
            true => ((Vec::new(), 0), 0),
            false => ((vec![u64::MAX], u64::MAX), usize::MAX),
        }
    }

    fn views_painted_otherwise_than(&mut self, before: &Option<Selection>) -> Effects {
        if *before == self.selection {
            return Effects::default();
        }
        let selection = self.selection.clone();
        let ends = (selection.as_ref()).map(|selection| self.ends(selection));
        let mut notify = Vec::new();
        for row in self.live() {
            let row = row.borrow();
            let inside = (selection.as_ref())
                .is_some_and(|selection| row.scope.as_ref() == Some(&selection.scope));
            let ends = ends.as_ref().filter(|_| inside);
            let range = ends.and_then(|(start, end)| {
                covered(start, end, &(row.order.now(), row.id), &row.text)
            });
            let tells = range != row.painted && !notify.contains(&row.view);
            if tells {
                notify.push(row.view);
            }
        }
        Effects {
            notify,
            ..Effects::default()
        }
    }
}

fn visible(hitbox: &Hitbox) -> Bounds<Pixels> {
    hitbox.bounds.intersect(&hitbox.content_mask.bounds)
}

fn clamp(at: Point<Pixels>, bounds: Bounds<Pixels>) -> Point<Pixels> {
    at.clamp(&bounds.origin, &bounds.bottom_right())
}

fn spot_at(at: Point<Pixels>, rows: &Rows, window: &Window) -> Option<Spot> {
    let spot = |row: &Participant, index| Spot {
        id: row.id,
        order: row.order.now(),
        index,
    };
    if let Some(row) = rows
        .iter()
        .find(|row| row.borrow().at.now(window).contains(&at))
    {
        let row = row.borrow();
        let at = at - row.at.scrolled(window);
        return Some(spot(&row, caret(&row.text, &row.layout, at)));
    }
    let top = |row: &Rc<RefCell<Participant>>| row.borrow().at.now(window).top();
    let above = rows.iter().rev().find(|row| top(row) <= at.y);
    match above {
        None => rows.first().map(|row| spot(&row.borrow(), 0)),
        Some(row) => {
            let row = row.borrow();
            let bounds = row.at.now(window);
            let before = at.y < bounds.bottom() && at.x < bounds.left();
            Some(spot(&row, if before { 0 } else { row.text.len() }))
        }
    }
}

fn caret(text: &str, layout: &TextLayout, at: Point<Pixels>) -> usize {
    if text.len() != layout.len() {
        return 0;
    }
    let (height, right) = (layout.line_height(), layout.bounds().right());
    let mut row_end = None;
    for (offset, glyph) in text.char_indices() {
        let held = layout.inline_element_at(offset);
        if held.as_ref().is_some_and(|held| held.start < offset) {
            continue;
        }
        let Some(start) = layout.letter_position(offset) else {
            continue;
        };
        if at.y < start.y || at.y >= start.y + height {
            continue;
        }
        let next = held.map_or(offset + glyph.len_utf8(), |held| held.end);
        let end = layout
            .position_for_index(next)
            .filter(|end| end.y == start.y)
            .map_or(right, |end| end.x);
        if at.x < start.x + (end - start.x) / 2. {
            return offset;
        }
        row_end = Some(next);
    }
    row_end.unwrap_or(if at.y < layout.bounds().top() {
        0
    } else {
        text.len()
    })
}

fn around(rows: &Rows, on: &Spot, clicks: usize) -> Option<(Spot, Spot)> {
    let row = rows.iter().find(|row| row.borrow().id == on.id)?;
    let row = row.borrow();
    let range = match clicks {
        2 => word_at(&row.text, &row.layout, on.index),
        _ => line_at(&row.text, on.index),
    };
    (!range.is_empty()).then_some((
        Spot {
            index: range.start,
            ..on.clone()
        },
        Spot {
            index: range.end,
            ..on.clone()
        },
    ))
}

fn word_at(text: &str, layout: &TextLayout, index: usize) -> Range<usize> {
    let before = || layout.inline_element_at(index.checked_sub(1)?);
    if let Some(drawn_as_one) = layout.inline_element_at(index).or_else(before) {
        return drawn_as_one;
    }
    let word = |at: usize, glyph: char| {
        (glyph.is_alphanumeric() || glyph == '_') && layout.inline_element_at(at).is_none()
    };
    let start = text[..index]
        .char_indices()
        .rev()
        .take_while(|(at, glyph)| word(*at, *glyph))
        .last()
        .map_or(index, |(at, _)| at);
    let end = text[index..]
        .char_indices()
        .take_while(|(at, glyph)| word(index + at, *glyph))
        .last()
        .map_or(index, |(at, glyph)| index + at + glyph.len_utf8());
    match (start == end, text[index..].chars().next()) {
        (true, Some(glyph)) => index..index + glyph.len_utf8(),
        _ => start..end,
    }
}

fn line_at(text: &str, index: usize) -> Range<usize> {
    let start = text[..index].rfind('\n').map_or(0, |at| at + 1);
    let end = text[index..].find('\n').map_or(text.len(), |at| index + at);
    start..end
}

type At = ((Reading, u64), usize);

fn covered(start: &At, end: &At, row: &(Reading, u64), text: &str) -> Option<Range<usize>> {
    if *row < start.0 || *row > end.0 {
        return None;
    }
    let from = if *row == start.0 {
        text.floor_char_boundary(start.1)
    } else {
        0
    };
    let to = if *row == end.0 {
        text.floor_char_boundary(end.1)
    } else {
        text.len()
    };
    (from < to).then_some(from..to)
}

#[cfg(test)]
mod covered_tests {
    use super::covered;

    #[test]
    fn rows_sharing_an_order_each_keep_their_own_ends() {
        let (long, short) = ((vec![5], 1), (vec![5], 2));
        let start = (long.clone(), 8);
        let end = (long.clone(), 12);
        let letters = "0123456789abcdef";
        assert_eq!(covered(&start, &end, &long, letters), Some(8..12));
        assert_eq!(covered(&start, &end, &short, "abc"), None);
        let across = (short.clone(), 2);
        assert_eq!(covered(&start, &across, &long, letters), Some(8..16));
        assert_eq!(covered(&start, &across, &short, "abc"), Some(0..2));
    }

    #[test]
    fn an_end_past_its_row_stops_at_the_row_and_a_char_boundary() {
        let row = (vec![3], 7);
        let covered = |from, to, text| {
            let (start, end) = ((row.clone(), from), (row.clone(), to));
            covered(&start, &end, &row, text)
        };
        assert_eq!(covered(1, 40, "héllo"), Some(1..6));
        assert_eq!(covered(2, 6, "héllo"), Some(1..6));
        assert_eq!(covered(40, 50, "abc"), None);
    }
}

#[derive(Default)]
struct Routers(HashMap<WindowId, Weak<RefCell<Router>>>);

impl Global for Routers {}

pub fn region_at(
    at: Point<Pixels>,
    window: &Window,
    cx: &App,
) -> Option<(&'static str, EntityId, Option<AuthoredPath>)> {
    let regions = router(window, cx)?.borrow_mut().regions();
    let innermost = |marks: &[Mark]| {
        regions
            .iter()
            .filter(|region| {
                let region = region.borrow();
                marks.contains(&region.mark) && region.hitbox.is_hovered_at(at, window)
            })
            .max_by_key(|region| region.borrow().depth)
    };
    let (kind, region) = match innermost(&[Mark::Claim, Mark::Keeps]) {
        Some(region) => ("claim", region),
        None => ("scope", innermost(&[Mark::Scope])?),
    };
    let region = region.borrow();
    Some(match &region.key {
        ScopeKey::Pane(tree) => (kind, *tree, None),
        ScopeKey::Node(key) => (kind, key.tree, Some(key.path.clone())),
    })
}

pub(super) fn presses_in(tree: EntityId, at: Point<Pixels>, window: &Window, cx: &App) -> bool {
    let Some(router) = router(window, cx) else {
        return false;
    };
    let regions = router.borrow_mut().regions();
    regions.iter().any(|region| {
        let region = region.borrow();
        region.trees.contains(&tree) && region.hitbox.is_hovered_at(at, window)
    })
}

fn router(window: &Window, cx: &App) -> Option<Rc<RefCell<Router>>> {
    cx.try_global::<Routers>()?
        .0
        .get(&window.window_handle().window_id())?
        .upgrade()
}

fn kept<T: 'static>(
    id: ElementId,
    window: &mut Window,
    make: impl FnOnce() -> T,
) -> (Rc<RefCell<T>>, bool) {
    window.with_global_id(id, |global_id, window| {
        window.with_element_state::<Rc<RefCell<T>>, _>(global_id, |held, _| match held {
            Some(held) => ((held.clone(), false), held),
            None => {
                let made = Rc::new(RefCell::new(make()));
                ((made.clone(), true), made)
            }
        })
    })
}

fn element_id(mark: Mark, key: &ScopeKey) -> ElementId {
    let mut hasher = std::hash::DefaultHasher::new();
    key.hash(&mut hasher);
    let name = match mark {
        Mark::Scope => "selection-scope",
        Mark::Claim | Mark::Keeps => "selection-claim",
        Mark::Follows => "follows-the-pointer",
        Mark::Surface => "lifted-surface",
    };
    ElementId::NamedInteger(name.into(), hasher.finish())
}

pub(super) fn register(
    paragraph: &ElementId,
    order: &Order,
    hitbox: &Hitbox,
    text: &SharedString,
    layout: &TextLayout,
    window: &mut Window,
    cx: &mut App,
) -> Option<u64> {
    let router = router(window, cx).filter(|router| router.borrow().selects)?;
    let scope = Scopes::around(window).0.pop();
    let view = window.current_view();
    let at = window.drawn_bounds(hitbox.bounds);
    let made = || Participant {
        id: 0,
        scope: scope.clone(),
        order: order.clone(),
        hitbox: hitbox.clone(),
        at,
        text: text.clone(),
        layout: layout.clone(),
        view,
        painted: None,
    };
    let (row, new) = kept(paragraph.clone(), window, made);
    let mut router = router.borrow_mut();
    let mut held = row.borrow_mut();
    if new {
        held.id = router.next_id;
        router.next_id += 1;
        router.takes_in(held.id, &row);
    }
    held.scope = scope;
    held.order = order.clone();
    held.view = view;
    held.hitbox = hitbox.clone();
    held.at = at;
    held.text = text.clone();
    held.layout = layout.clone();
    Some(held.id)
}

/// The scopes around what is drawn now, outermost first.
#[derive(Clone, Default)]
pub(super) struct Scopes(Vec<ScopeKey>);

impl Scopes {
    pub(super) fn around(window: &Window) -> Self {
        let scopes = window.provided::<Self>();
        scopes.map_or_else(Self::default, |scopes| (*scopes).clone())
    }

    pub(super) fn around_tree(tree: EntityId, window: &Window) -> Self {
        let mut scopes = Self::around(window);
        let own = (scopes.0.iter()).position(|scope| *scope == ScopeKey::Pane(tree));
        scopes.0.truncate(own.unwrap_or(scopes.0.len()));
        scopes
    }

    fn and(mut self, scope: ScopeKey) -> Self {
        self.0.push(scope);
        self
    }
}

/// A region of the window that is `mark`, for as long as the element being laid out is there.
fn stands(
    mark: Mark,
    key: &ScopeKey,
    hitbox: Hitbox,
    router: &Rc<RefCell<Router>>,
    window: &mut Window,
) {
    let scopes = Scopes::around(window);
    let trees = scopes.0.iter().map(ScopeKey::tree).chain([key.tree()]);
    let stood = Region {
        mark,
        key: key.clone(),
        depth: scopes.0.len(),
        trees: trees.collect(),
        hitbox,
    };
    let (region, new) = kept(element_id(mark, key), window, || stood.clone());
    *region.borrow_mut() = stood;
    if new {
        router.borrow_mut().regions.push(Rc::downgrade(&region));
    }
}

/// A scroll bar lies over the end of what it scrolls, and a pointer's press on its track is the bar's:
/// nothing under it is carried by it. A finger's is what lies under it, so a phone's bars do not say this.
pub(super) fn keeps_its_track(
    axis: gpui_kit::Axis,
    track: &Hitbox,
    window: &mut Window,
    cx: &mut App,
) {
    let Some(router) = router(window, cx) else {
        return;
    };
    let within = Scopes::around(window).0.pop();
    let within = within.unwrap_or(ScopeKey::Pane(window.current_view()));
    let its_own = match axis {
        gpui_kit::Axis::Vertical => "down",
        gpui_kit::Axis::Horizontal => "across",
    };
    window.with_id(its_own, |window| {
        stands(Mark::Keeps, &within, track.clone(), &router, window)
    });
}

pub(super) fn painted(participant: u64, window: &Window, cx: &App) -> Option<Range<usize>> {
    router(window, cx)?.borrow().painted(participant)
}

/// How often all there are were gone through since this was last asked.
#[cfg(test)]
pub(super) fn went_through_all(window: &Window, cx: &App) -> usize {
    let router = router(window, cx).expect("a layer that selects");
    std::mem::take(&mut router.borrow_mut().went_through_all)
}

pub(super) fn took(window: &Window, cx: &App) -> Option<bool> {
    router(window, cx)
        .filter(|router| router.borrow().selects)
        .map(|router| router.borrow().took)
}

/// The press under way is on what can be carried, or on words it selects.
pub fn has_the_press(window: &Window, cx: &App) -> bool {
    router(window, cx).is_some_and(|router| router.borrow().gesture != Gesture::Idle)
}

pub fn selected_text(window: &mut Window, cx: &mut App) -> String {
    router(window, cx)
        .map(|router| router.borrow_mut().text())
        .unwrap_or_default()
}

pub fn copy(window: &mut Window, cx: &mut App) {
    let text = selected_text(window, cx);
    if text.is_empty() {
        cx.propagate();
        return;
    }
    #[expect(
        clippy::disallowed_methods,
        reason = "the words picked stay picked, and nothing says that they were copied"
    )]
    cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(text));
}

fn apply(router: &Rc<RefCell<Router>>, effects: Effects, window: &mut Window, cx: &mut App) {
    for view in effects.notify {
        cx.notify(view);
    }
    if let Some((position, past)) = effects.scroll {
        window.defer(cx, move |window, cx| {
            let wheel = ScrollEvent {
                position,
                delta: ScrollDelta::Pixels(point(-past.x, -past.y)),
                ..Default::default()
            };
            window.dispatch_event(wheel.to_platform_input(), cx);
        });
    }
    if effects.arm && !std::mem::replace(&mut router.borrow_mut().armed, true) {
        let router = router.clone();
        window.on_next_frame(move |window, cx| route(&router, Input::Frame, window, cx));
    }
    if let Some((closed, opened)) = effects.tip {
        if let Some(closed) = closed {
            let _ = closed.tree.update(cx, |tree, cx| tree.tip_hide(cx));
        }
        if let Some(opened) = opened {
            let at = window.mouse_position();
            let _ = opened.tree.update(cx, |tree, cx| {
                tree.tip_show(opened.request, opened.character, at, cx)
            });
        }
    }
    if effects.keys {
        let keys = router.borrow().keys.clone();
        if let Some(keys) = keys {
            keys.focus(window, cx);
        }
    }
    if effects.claim {
        window.prevent_default();
        cx.stop_propagation();
    }
    if let Some(step) = effects.carry {
        carry::step(router, step, cx);
    }
}

fn route(router: &Rc<RefCell<Router>>, input: Input, window: &mut Window, cx: &mut App) {
    let effects = router.borrow_mut().step(input, window);
    apply(router, effects, window, cx);
}

fn listen(router: &Rc<RefCell<Router>>, window: &mut Window) {
    let pressed = router.clone();
    window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
        if phase == DispatchPhase::Capture && event.button == MouseButton::Left {
            let held = carry::pressed(&pressed, event, window, cx);
            route(&pressed, Input::Press(event, held), window, cx);
        }
    });
    let moving = router.clone();
    window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
        if phase == DispatchPhase::Capture {
            route(&moving, Input::Move(event), window, cx);
        }
    });
    let released = router.clone();
    window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
        if phase == DispatchPhase::Capture && event.button == MouseButton::Left {
            route(&released, Input::Release, window, cx);
        }
    });
    let wheeled = router.clone();
    window.on_mouse_event(move |_: &ScrollEvent, phase, window, cx| {
        if phase == DispatchPhase::Capture {
            route(&wheeled, Input::Wheel, window, cx);
        }
    });
    let exited = router.clone();
    window.on_mouse_event(move |_: &MouseExitEvent, phase, window, cx| {
        if phase == DispatchPhase::Capture {
            route(&exited, Input::Exit, window, cx);
        }
    });
    let held = router.clone();
    window.on_mouse_event(move |event: &LongPressEvent, phase, window, cx| {
        route(&held, Input::LongPress(event, phase), window, cx);
    });
}

struct Marked {
    mark: Mark,
    key: ScopeKey,
    child: AnyElement,
}

impl Element for Marked {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn moves_along(&self) -> bool {
        self.mark != Mark::Scope
    }

    fn shows(&self) -> gpui_kit::Shows {
        gpui_kit::Shows::Nothing
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.child.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let Some(router) = router(window, cx) else {
            self.child.prepaint(window, cx);
            return;
        };
        let surface = self.mark == Mark::Surface;
        if surface {
            self.child.prepaint(window, cx);
        }
        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
        let (mark, key) = (self.mark, self.key.clone());
        stands(mark, &key, hitbox, &router, window);
        match mark {
            Mark::Surface => {}
            Mark::Scope => {
                let scopes = Scopes::around(window).and(key);
                window.provide(scopes, |window| self.child.prepaint(window, cx));
            }
            Mark::Claim | Mark::Keeps | Mark::Follows => {
                self.child.prepaint(window, cx);
            }
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child.paint(window, cx);
    }
}

struct Tipped {
    key: NodeKey,
    tree: WeakEntity<ViewTree>,
    spec: TipSpec,
    child: AnyElement,
}

impl Element for Tipped {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn moves_along(&self) -> bool {
        true
    }

    fn shows(&self) -> gpui_kit::Shows {
        gpui_kit::Shows::Nothing
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.child.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let router = router(window, cx).filter(|router| !router.borrow().covering);
        let Some(router) = router else {
            self.child.prepaint(window, cx);
            return;
        };
        let begins = Bounds::new(bounds.origin, Default::default());
        let begins = window.insert_hitbox(begins, HitboxBehavior::Normal);
        self.child.prepaint(window, cx);
        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
        let fresh = || TipSource {
            tree: self.tree.clone(),
            spec: self.spec.clone(),
            before_what_it_holds: begins.clone(),
            hitbox: hitbox.clone(),
        };
        let (source, new) = kept(tip_id(&self.key), window, fresh);
        *source.borrow_mut() = fresh();
        if new {
            router.borrow_mut().tips.push(Rc::downgrade(&source));
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child.paint(window, cx);
    }
}

fn tip_id(key: &NodeKey) -> ElementId {
    let mut hasher = std::hash::DefaultHasher::new();
    key.hash(&mut hasher);
    ElementId::NamedInteger("tip-source".into(), hasher.finish())
}

struct TipSurface {
    tree: EntityId,
    child: AnyElement,
}

impl Element for TipSurface {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn moves_along(&self) -> bool {
        true
    }

    fn shows(&self) -> gpui_kit::Shows {
        gpui_kit::Shows::Nothing
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.child.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let Some(router) = router(window, cx) else {
            self.child.prepaint(window, cx);
            return;
        };
        let outer = std::mem::replace(&mut router.borrow_mut().covering, true);
        self.child.prepaint(window, cx);
        router.borrow_mut().covering = outer;
        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
        let tree = self.tree;
        let fresh = || Surface {
            tree,
            hitbox: hitbox.clone(),
        };
        let (surface, new) = kept("tip-surface".into(), window, fresh);
        *surface.borrow_mut() = fresh();
        if new {
            router.borrow_mut().surfaces.push(Rc::downgrade(&surface));
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child.paint(window, cx);
    }
}

pub struct Layer;

pub struct TipLayer;

impl IntoElement for Layer {
    type Element = Routing;
    fn into_element(self) -> Routing {
        Routing {
            selects: true,
            hand: None,
        }
    }
}

impl IntoElement for TipLayer {
    type Element = Routing;
    fn into_element(self) -> Routing {
        Routing {
            selects: false,
            hand: None,
        }
    }
}

pub struct Routing {
    selects: bool,
    hand: Option<WeakEntity<Hand>>,
}

impl Element for Routing {
    type RequestLayoutState = ();
    type PrepaintState = Rc<RefCell<Router>>;

    fn id(&self) -> Option<ElementId> {
        Some("pointer-router".into())
    }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (
            window.request_layout(gpui_kit::Style::default(), [], cx),
            (),
        )
    }

    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Rc<RefCell<Router>> {
        let id = id.expect("the router layer has an id");
        let router = window.with_element_state::<Rc<RefCell<Router>>, _>(id, |held, _| {
            let router = held.unwrap_or_default();
            (router.clone(), router)
        });
        let window_id = window.window_handle().window_id();
        let known = cx
            .try_global::<Routers>()
            .and_then(|routers| routers.0.get(&window_id))
            .and_then(Weak::upgrade)
            .is_some_and(|known| Rc::ptr_eq(&known, &router));
        if !known {
            let routers = &mut cx.default_global::<Routers>().0;
            routers.retain(|_, held| held.strong_count() > 0);
            routers.insert(window_id, Rc::downgrade(&router));
        }
        router.borrow_mut().selects = self.selects;
        router.borrow_mut().hand = self.hand.clone();
        if self.selects {
            let keys = (router.borrow_mut().keys)
                .get_or_insert_with(|| cx.focus_handle())
                .clone();
            window.set_focus_handle(&keys, cx);
        }
        router
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        router: &mut Rc<RefCell<Router>>,
        window: &mut Window,
        cx: &mut App,
    ) {
        listen(router, window);
        if router.borrow().open.is_some() {
            let router = router.clone();
            window.defer(cx, move |window, cx| {
                route(&router, Input::Drawn, window, cx)
            });
        }
    }
}
