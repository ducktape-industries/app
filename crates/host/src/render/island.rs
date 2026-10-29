//! A parent-sized scroller or list of a view, drawn as its own cached gpui view: a change
//! elsewhere in the view (a caret's blink, a key) neither lays it out nor paints it, and
//! what its last real draw registered with the tree is registered again while gpui reuses it.

use super::*;
use gpui_kit::{
    AbsoluteLength, AlignItems, AlignSelf, AnyView, DefiniteLength, Display, FlexDirection,
    FlexWrap, Length, Overflow, Position, StyleRefinement, WeakEntity,
};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

#[derive(Clone)]
pub(super) struct Parent {
    style: Arc<StyleRefinement>,
    fixed: (bool, bool),
}

impl Parent {
    pub(super) fn root() -> Self {
        Parent {
            style: Arc::default(),
            fixed: (true, true),
        }
    }

    pub(super) fn below(&self, style: Arc<StyleRefinement>) -> Parent {
        let clips = |overflow: Option<Overflow>| overflow.is_some_and(|o| o != Overflow::Visible);
        let fixed = (
            axis(&style, self, true, clips(style.overflow.x)),
            axis(&style, self, false, clips(style.overflow.y)),
        );
        Parent { style, fixed }
    }
}

fn is_zero(length: Length) -> bool {
    match length {
        Length::Definite(DefiniteLength::Absolute(AbsoluteLength::Pixels(pixels))) => {
            pixels == px(0.)
        }
        Length::Definite(DefiniteLength::Absolute(AbsoluteLength::Rems(rems))) => rems.0 == 0.,
        Length::Definite(DefiniteLength::Fraction(fraction)) => fraction == 0.,
        Length::Auto => false,
    }
}

fn axis(style: &StyleRefinement, parent: &Parent, across: bool, clips: bool) -> bool {
    let (size, outer) = match across {
        true => (style.size.width, parent.fixed.0),
        false => (style.size.height, parent.fixed.1),
    };
    match size {
        Some(Length::Definite(DefiniteLength::Absolute(_))) => true,
        Some(Length::Definite(DefiniteLength::Fraction(_))) => outer,
        _ => outer && sized_by(style, &parent.style, across, clips),
    }
}

fn sized_by(style: &StyleRefinement, parent: &StyleRefinement, across: bool, clips: bool) -> bool {
    match parent.display {
        Some(Display::Flex) => {
            let column = matches!(
                parent.flex_direction,
                Some(FlexDirection::Column | FlexDirection::ColumnReverse)
            );
            match across != column {
                true => {
                    clips
                        && style.flex_grow.is_some_and(|grow| grow > 0.)
                        && style.flex_basis.is_some_and(is_zero)
                }
                false => {
                    parent.flex_wrap.is_none_or(|wrap| wrap == FlexWrap::NoWrap)
                        && style
                            .align_self
                            .is_none_or(|align| align == AlignSelf::Stretch)
                        && parent
                            .align_items
                            .is_none_or(|align| align == AlignItems::Stretch)
                }
            }
        }
        Some(Display::Block) | None => across,
        _ => false,
    }
}

fn fits(style: &StyleRefinement, parent: &Parent, clips: (bool, bool)) -> bool {
    let whole = |size: Option<Length>| !matches!(size, Some(Length::Definite(DefiniteLength::Fraction(fraction))) if fraction != 1.);
    let margin = &style.margin;
    style.position != Some(Position::Absolute)
        && [margin.top, margin.right, margin.bottom, margin.left]
            .into_iter()
            .all(|side| side.is_none_or(is_zero))
        && whole(style.size.width)
        && whole(style.size.height)
        && axis(style, parent, true, clips.0)
        && axis(style, parent, false, clips.1)
}

#[derive(Clone, Default)]
pub(super) struct Journal {
    pub(super) links: Vec<AuthoredPath>,
    pub(super) claims: Vec<AuthoredPath>,
    pub(super) composites: Vec<(AuthoredPath, FocusHandle)>,
    pub(super) pictures: Vec<u64>,
    pub(super) glyphs: Vec<super::svg_limits::Stamped>,
    pub(super) sideways: Vec<Bounds<Pixels>>,
    pub(super) portal: bool,
}

impl Journal {
    fn absorb(&mut self, other: &Journal) {
        self.links.extend(other.links.iter().cloned());
        self.claims.extend(other.claims.iter().cloned());
        self.composites.extend(other.composites.iter().cloned());
        self.pictures.extend(other.pictures.iter().copied());
        self.glyphs.extend(other.glyphs.iter().cloned());
        self.sideways.extend(other.sideways.iter().copied());
        self.portal |= other.portal;
    }
}

thread_local! {
    static OPEN: RefCell<Vec<Journal>> = const { RefCell::new(Vec::new()) };
}

pub(super) fn note(record: impl FnOnce(&mut Journal)) {
    OPEN.with_borrow_mut(|open| {
        if let Some(top) = open.last_mut() {
            record(top);
        }
    });
}

fn open() {
    OPEN.with_borrow_mut(|open| open.push(Journal::default()));
}

fn close() -> Journal {
    let journal = OPEN.with_borrow_mut(|open| open.pop()).unwrap_or_default();
    note(|outer| outer.absorb(&journal));
    journal
}

#[derive(Default)]
pub(super) struct Island {
    pending: Option<AnyElement>,
    frame: (Option<Display>, Option<FlexDirection>),
    rendered: bool,
    entry: Option<u64>,
    paragraphs: u64,
    kept: Journal,
    #[cfg(test)]
    pub(super) renders: u64,
}

impl Render for Island {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        #[cfg(test)]
        {
            self.renders += 1;
        }
        self.rendered = true;
        let mut frame = div().size_full();
        frame.style().display = self.frame.0;
        frame.style().flex_direction = self.frame.1;
        frame.children(self.pending.take())
    }
}

struct IslandSlot {
    island: Entity<Island>,
    view: AnyElement,
    tree: WeakEntity<ViewTree>,
    order: Rc<Cell<u64>>,
    images: super::pictures::SharedRasters,
    evictions: u64,
}

impl IntoElement for IslandSlot {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

impl Element for IslandSlot {
    type RequestLayoutState = ();
    type PrepaintState = bool;

    fn id(&self) -> Option<ElementId> {
        None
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
        (self.view.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        let entry = self.order.get();
        let stale = {
            let island = self.island.read(cx);
            island.entry != Some(entry)
                || island.kept.portal
                || self.images.borrow().evictions() != self.evictions
        };
        if stale {
            window.invalidate_view_now(self.island.entity_id());
        }
        open();
        self.view.prepaint(window, cx);
        let fresh = close();
        let drawn = self.order.get() - entry;
        let reused = self.island.update(cx, |island, _| {
            island.pending = None;
            match std::mem::take(&mut island.rendered) {
                true => {
                    island.entry = Some(entry);
                    island.paragraphs = drawn;
                    island.kept = fresh;
                    None
                }
                false => Some((island.paragraphs, island.kept.clone())),
            }
        });
        let Some((paragraphs, kept)) = reused else {
            return true;
        };
        self.order.set(entry + paragraphs);
        note(|outer| outer.absorb(&kept));
        if let Some(tree) = self.tree.upgrade() {
            tree.update(cx, |tree, cx| tree.replay(&kept, window, cx));
        }
        false
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        rendered: &mut bool,
        window: &mut Window,
        cx: &mut App,
    ) {
        open();
        self.view.paint(window, cx);
        let fresh = close();
        if *rendered {
            self.island
                .update(cx, |island, _| island.kept.absorb(&fresh));
        }
    }
}

pub(super) struct Marker;

impl Render for Marker {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

impl ViewTree {
    pub(super) fn islands_changed(
        &mut self,
        root: &wire::Node,
        styles_kept: bool,
    ) -> Option<Vec<Entity<Island>>> {
        let pictures_moved = std::mem::take(&mut self.pictures_moved);
        if !styles_kept || pictures_moved || self.page_motion.is_some() || self.islands.is_empty() {
            return None;
        }
        let mut held = HashMap::new();
        commands::walk_authored_paths(&self.root, None, &mut Vec::new(), &mut |node, path| {
            if self.islands.contains_key(path) {
                held.insert(path.clone(), node);
            }
        });
        let mut changed = Vec::new();
        commands::walk_authored_paths(root, None, &mut Vec::new(), &mut |node, path| {
            if let Some(island) = self.islands.get(path)
                && held.get(path).is_none_or(|was| *was != node)
            {
                changed.push(island.clone());
            }
        });
        Some(changed)
    }

    pub(super) fn island(
        &mut self,
        node: &wire::Node,
        parent: &Parent,
        element: AnyElement,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (style, clips) = match node {
            wire::Node::Container(view_wire::ContainerNode { style, .. }) => {
                let style = self.style(*style);
                let clips = (
                    style.overflow.x == Some(Overflow::Scroll),
                    style.overflow.y == Some(Overflow::Scroll),
                );
                if !(clips.0 || clips.1) {
                    return element;
                }
                (style, clips)
            }
            wire::Node::List {
                style,
                sizing: wire::ListSizingBehavior::Auto,
                ..
            } => (self.style(*style), (true, true)),
            _ => return element,
        };
        if !fits(&style, parent, clips) {
            return element;
        }
        let path = self.authored_path.clone();
        let island = self
            .islands
            .entry(path.clone())
            .or_insert_with(|| cx.new(|_| Island::default()))
            .clone();
        let frame = (parent.style.display, parent.style.flex_direction);
        island.update(cx, |island, _| {
            island.pending = Some(element);
            island.frame = frame;
        });
        if !self.within {
            window.invalidate_view_now(island.entity_id());
        }
        self.islands_drawn.insert(path);
        IslandSlot {
            view: AnyView::from(island.clone())
                .cached((*style).clone())
                .into_any_element(),
            island,
            tree: cx.entity().downgrade(),
            order: self.selection_order.clone(),
            evictions: self.images.borrow().evictions(),
            images: self.images.clone(),
        }
        .into_any_element()
    }

    fn replay(&mut self, kept: &Journal, window: &Window, cx: &mut App) {
        for path in &kept.links {
            if let Some(links) = self.links.get_mut(path) {
                links.drawn = true;
            }
        }
        self.claiming.extend(kept.claims.iter().cloned());
        self.composites.extend(kept.composites.iter().cloned());
        {
            let mut images = self.images.borrow_mut();
            for hash in &kept.pictures {
                images.stamp(*hash);
            }
        }
        super::svg_limits::stamp(window, &kept.glyphs, cx);
        self.sideways.extend(&kept.sideways);
    }
}
