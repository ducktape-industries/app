//! What stays in sight while the scroller it stands in passes it (`wire::Interactivity::stays`), and
//! the title row that goes up into the bar a shell keeps over the view (`wire::TitleRow::rises`).
//! Both follow how far the scroller stands from its start, and nothing else.
use super::*;
use gpui_kit::{
    AbsoluteLength, ContentMask, Overflow, PaintPose, StyleRefinement, TransformationMatrix,
};
use std::cell::Cell;
use std::rc::Rc;

/// The bar a shell keeps over the top of a view.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bar {
    pub height: Pixels,
    /// Where a title in it starts, after what the shell keeps there.
    pub lead: Pixels,
    /// The size of the words of a title in it.
    pub words: Pixels,
    pub middle_of_the_words: Pixels,
}

/// The room a title has across a bar: from its own start to what its row keeps after it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TitleRoom {
    pub from: Pixels,
    pub to: Pixels,
}

/// Where the title row that rises stands.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Risen {
    /// From 0, where it stands under the bar, to 1, where it is in it.
    pub by: f32,
    /// Nothing else stays under it.
    pub alone: bool,
    pub room_as_last_drawn: Option<TitleRoom>,
}

/// The title row that rises, and what it takes along.
#[derive(Clone, PartialEq)]
pub(super) struct Rising {
    scroller: AuthoredPath,
    row: AuthoredPath,
    heading: Option<AuthoredPath>,
    alone: bool,
}

impl Rising {
    pub(super) fn paths(self) -> impl Iterator<Item = AuthoredPath> {
        [self.scroller, self.row].into_iter().chain(self.heading)
    }
}

/// How tall what stays at a scroller's top is, down to one child of it, once all of it is held
/// there.
type Held = Rc<Cell<Pixels>>;

/// What a scroller keeps in sight at its top, as it was last drawn.
#[derive(Clone, Default)]
pub(super) struct Stays {
    last: Option<Held>,
    first_rest: Pixels,
}

impl Stays {
    /// Where the scroller goes to show the content from `top` to `bottom`, all of it or its start,
    /// clear of what stays: the least it can move, and to a place it may rest at.
    pub(super) fn shows(
        &self,
        view: Bounds<Pixels>,
        at: Pixels,
        top: Pixels,
        bottom: Pixels,
    ) -> Pixels {
        let held = (self.last.as_ref()).map_or(px(0.), |held| held.get());
        let clear = view.top() + held;
        let by = match top < clear || bottom - top > view.bottom() - clear {
            true => clear - top,
            false => (view.bottom() - bottom).min(px(0.)),
        };
        if by == px(0.) {
            return at;
        }
        let to = at + by;
        match to < px(0.) && -to < self.first_rest {
            true => -self.first_rest,
            false => to,
        }
    }
}

/// The children of a scroller as they are lowered, from the first that stays on.
pub(super) struct Passing {
    scroller: ScrollHandle,
    above: Option<Held>,
}

impl Passing {
    pub(super) fn of(scroller: ScrollHandle) -> Self {
        Self {
            scroller,
            above: None,
        }
    }

    pub(super) fn child(&mut self, drawn: AnyElement, stays: bool) -> AnyElement {
        if !stays && self.above.is_none() {
            return drawn;
        }
        let sets = stays.then(Held::default);
        let above = self.above.clone();
        if let Some(held) = &sets {
            self.above = Some(held.clone());
        }
        let scroller = self.scroller.clone();
        let passed = Passed {
            drawn,
            scroller,
            above,
            sets,
            cut: None,
        };
        passed.into_any_element()
    }

    pub(super) fn stays(self, first_rest: Pixels) -> Stays {
        Stays {
            last: self.above,
            first_rest,
        }
    }
}

/// A child of a scroller that stays at the end of what stays above it, or goes on under that. It
/// is cut where all of that ends once held, also while some of it is still on its way there, as it
/// then starts further down. So the cut does not move with a scroll, and what it leaves out of
/// sight need not be drawn again.
struct Passed {
    drawn: AnyElement,
    scroller: ScrollHandle,
    above: Option<Held>,
    sets: Option<Held>,
    cut: Option<ContentMask<Pixels>>,
}

impl Element for Passed {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.drawn.request_layout(window, cx), ())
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
        let view = self.scroller.bounds();
        let above = (self.above.as_ref()).map_or(px(0.), |held| held.get());
        let clear = view.top() + above;
        let mut by = px(0.);
        if let Some(held) = &self.sets {
            by = (clear - bounds.top()).max(px(0.));
            held.set(above + bounds.size.height);
        }
        let from = point(view.left(), clear.min(view.bottom()));
        self.cut = Some(ContentMask {
            bounds: Bounds::from_corners(from, view.bottom_right()),
        });
        window.with_content_mask(self.cut, |window| {
            window.with_element_offset(point(px(0.), by), |window| {
                self.drawn.prepaint(window, cx);
            })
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
        window.with_content_mask(self.cut, |window| self.drawn.paint(window, cx));
    }
}

/// Where the title row that rises was last drawn.
#[derive(Clone, Default)]
pub(super) struct LastDrawn {
    heading: Rc<Cell<Pixels>>,
    room: Rc<Cell<Option<TitleRoom>>>,
}

/// How the title row that rises follows its scroller.
#[derive(Clone)]
pub(super) struct Rise {
    bar: Bar,
    scroller: ScrollHandle,
    has_heading: bool,
    last_drawn: LastDrawn,
    /// How far it was as this frame began, which is what the shell drew its bar by.
    told: f32,
    told_room: Option<TitleRoom>,
}

impl Rise {
    fn of(bar: Bar, scroller: ScrollHandle, has_heading: bool, last_drawn: LastDrawn) -> Self {
        let told_room = last_drawn.room.get();
        let mut rise = Self {
            bar,
            scroller,
            has_heading,
            last_drawn,
            told: 0.,
            told_room,
        };
        rise.told = rise.by();
        rise
    }

    fn is_as_told(&self) -> bool {
        self.by() == self.told && self.last_drawn.room.get() == self.told_room
    }

    fn by(&self) -> f32 {
        (-self.scroller.offset().y / self.bar.height).clamp(0., 1.)
    }

    fn lead_drawn(&self, lead: Bounds<Pixels>, across: Pixels) {
        let before_the_title = match self.has_heading {
            true => (self.last_drawn.heading.get() - lead.left() - across).round(),
            false => px(0.),
        };
        self.last_drawn.room.set(Some(TitleRoom {
            from: self.bar.lead + before_the_title,
            to: lead.right() - self.scroller.bounds().left(),
        }));
    }

    /// The row is as tall as the bar, and stands under it while the scroller is at its start.
    pub(super) fn stands_under_the_bar(&self, style: &mut StyleRefinement) {
        let height = Some(self.bar.height.into());
        style.margin.top = height;
        style.size.height = height;
        style.min_size.height = height;
    }
}

/// What a title row that rises takes along.
pub(super) enum Part {
    /// What the row leads with, which goes across to where the bar's title starts.
    Lead,
    /// Its heading, whose words are this size and become the bar's.
    Heading(Option<AbsoluteLength>),
}

/// A part of the title row that rises, moved and scaled by how far the row is.
pub(super) struct RisingPart {
    pub(super) drawn: AnyElement,
    pub(super) rise: Rise,
    pub(super) part: Part,
}

impl RisingPart {
    fn across(&self, bounds: Bounds<Pixels>) -> Pixels {
        match self.part {
            Part::Lead => {
                let title = self.rise.scroller.bounds().left() + self.rise.bar.lead;
                (title - bounds.left()) * (1. - (1. - self.rise.by()).powi(3))
            }
            Part::Heading(_) => px(0.),
        }
    }

    fn shrunk(&self, bounds: Bounds<Pixels>, window: &Window) -> TransformationMatrix {
        let Part::Heading(words) = self.part else {
            return TransformationMatrix::unit();
        };
        let words = words.unwrap_or(window.text_style().font_size);
        let small = self.rise.bar.words / words.to_pixels(window.rem_size());
        let by = self.rise.by();
        let smooth = by * by * (3. - 2. * by);
        let scale = window.scale_factor();
        let start = point(bounds.left(), bounds.center().y).scale(scale);
        let down = (self.rise.bar.middle_of_the_words - self.rise.bar.height / 2.) * smooth;
        let down = down.scale(scale).0;
        PaintPose::about(start, [0., down], 1. - smooth * (1. - small), 0.).transformation
    }
}

impl Element for RisingPart {
    type RequestLayoutState = ();
    type PrepaintState = TransformationMatrix;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.drawn.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> TransformationMatrix {
        let across = self.across(bounds);
        let shrunk = self.shrunk(bounds, window);
        window.with_element_transform(shrunk, |window| {
            window.with_element_offset(point(across, px(0.)), |window| {
                self.drawn.prepaint(window, cx);
            })
        });
        match self.part {
            Part::Heading(_) => self.rise.last_drawn.heading.set(bounds.left()),
            Part::Lead => {
                self.rise.lead_drawn(bounds, across);
                if !self.rise.is_as_told() {
                    window.request_animation_frame();
                }
            }
        }
        shrunk
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut (),
        shrunk: &mut TransformationMatrix,
        window: &mut Window,
        cx: &mut App,
    ) {
        window.with_element_transform(*shrunk, |window| self.drawn.paint(window, cx));
    }
}

pub(super) fn title_row(node: &wire::Node) -> Option<wire::TitleRow> {
    node.interactivity()?.title_row
}

pub(super) fn stays(node: &wire::Node) -> bool {
    node.interactivity().is_some_and(|i| i.stays)
}

fn heading(node: &wire::Node, row: Option<usize>, path: &mut AuthoredPath) -> Option<AuthoredPath> {
    let entered = enter_scope(node, row, path);
    let is_it = (node.interactivity()).is_some_and(|i| i.role == Some(gpui_kit::Role::Heading));
    let found = match is_it && entered {
        true => Some(path.clone()),
        false => (node.children().iter().enumerate())
            .find_map(|(at, child)| heading(child, wire::identity::row(node, at), path)),
    };
    if entered {
        path.pop();
    }
    found
}

impl ViewTree {
    /// The shell keeps `bar` over the top of this view, which fills the screen under it too when
    /// it has a title row that rises ([`Self::risen`]).
    pub fn set_bar(&mut self, bar: Option<Bar>, cx: &mut Context<Self>) {
        if self.title_row.bar == bar {
            return;
        }
        self.title_row.bar = bar;
        let mut rows = self.find_title_row();
        rows.extend(
            self.title_row
                .rising
                .clone()
                .into_iter()
                .flat_map(Rising::paths),
        );
        self.touch_all(&rows, cx);
        cx.notify();
    }

    /// Where the title row that rises stands, between two pages where one moves over the other, or
    /// nothing when the page on top has no such row.
    pub fn risen(&self, cx: &App) -> Option<Risen> {
        let own = self.own_rise()?;
        let Some((other, shows)) = self.page_beside(cx) else {
            return Some(own);
        };
        let beside = other.read(cx).own_rise().unwrap_or_default();
        let room = match (own.room_as_last_drawn, beside.room_as_last_drawn) {
            (Some(own), Some(beside)) => Some(TitleRoom {
                from: own.from + (beside.from - own.from) * shows,
                to: own.to + (beside.to - own.to) * shows,
            }),
            (own, beside) => own.or(beside),
        };
        Some(Risen {
            by: own.by + (beside.by - own.by) * shows,
            alone: own.alone,
            room_as_last_drawn: room,
        })
    }

    fn own_rise(&self) -> Option<Risen> {
        let rising = self.title_row.rising.as_ref()?;
        let by = self.rise().map_or(0., |rise| rise.by());
        Some(Risen {
            by,
            alone: rising.alone,
            room_as_last_drawn: self.title_row.last_drawn.room.get(),
        })
    }

    fn rise(&self) -> Option<Rise> {
        let rising = self.title_row.rising.as_ref()?;
        let scroller = self.scrolls.get(&rising.scroller)?.handle.clone();
        let has_heading = rising.heading.is_some();
        let last_drawn = self.title_row.last_drawn.clone();
        let bar = self.title_row.bar?;
        Some(Rise::of(bar, scroller, has_heading, last_drawn))
    }

    /// How much of this view's top the shell's bar is over.
    pub(super) fn under_the_bar(&self) -> Pixels {
        if let Some(lent) = &self.lent {
            return lent.under_the_bar;
        }
        let bar = self
            .title_row
            .bar
            .filter(|_| self.title_row.rising.is_some());
        bar.map_or(px(0.), |bar| bar.height)
    }

    /// A dialog's `layer`, which fills the view, below the bar over it. While the dialog `holds`
    /// the view, no press goes to what the view draws up there.
    pub(super) fn below_the_bar(&self, layer: AnyElement, holds: bool) -> AnyElement {
        let bar = self.under_the_bar();
        if bar == px(0.) {
            return layer;
        }
        let below = div().absolute().inset_0().top(bar).child(layer);
        let whole = div().absolute().inset_0().child(below);
        match holds {
            true => whole.occlude().into_any_element(),
            false => whole.into_any_element(),
        }
    }

    /// The rise of the container being lowered, when it is the row that rises.
    pub(super) fn row_rise(&self, row: Option<wire::TitleRow>) -> Option<Rise> {
        let rising = self.title_row.rising.as_ref()?;
        let is_it = row.is_some_and(|row| row.rises) && rising.row == self.authored_path;
        is_it.then(|| self.rise()).flatten()
    }

    /// The rise of the container being lowered, when it is the heading of the row that rises.
    pub(super) fn heading_rise(&self) -> Option<Rise> {
        let rising = self.title_row.rising.as_ref()?;
        let is_it = rising.heading.as_ref() == Some(&self.authored_path);
        is_it.then(|| self.rise()).flatten()
    }

    /// Whether the scroller being lowered keeps `child`, its child at `index`, in sight.
    pub(super) fn keeps_in_sight(&self, child: &wire::Node, index: usize) -> bool {
        stays(child) || (index == 0 && self.rising_scroller())
    }

    /// How far from its start the scroller being lowered first rests: its title row is under the
    /// bar or in it, never between the two.
    pub(super) fn first_rest(&self) -> Pixels {
        let bar = self.title_row.bar.filter(|_| self.rising_scroller());
        bar.map_or(px(0.), |bar| bar.height)
    }

    fn rising_scroller(&self) -> bool {
        let rising = self.title_row.rising.as_ref();
        rising.is_some_and(|rising| rising.scroller == self.authored_path)
    }

    pub(super) fn find_rising(&self) -> Option<Rising> {
        let rows = self.index.in_the_pane(&self.tree, index::Kind::TitleRow);
        rows.into_iter().find_map(|row| self.rises(row))
    }

    /// The marked `row`, where it rises: it and its scroller have a name, and it stands first there.
    fn rises(&self, row: wire::Place) -> Option<Rising> {
        let (first, scroller_at) = row.at.split_last()?;
        let (_, scroller) = row.path.split_last()?;
        let is_first = *first == 0 && !scroller.is_empty();
        let is_named = |path: &[wire::ElementIdWire], at: &[u32]| {
            self.tree.at(path).is_some_and(|stands| stands == at)
        };
        let is_it = is_first && is_named(scroller, scroller_at) && is_named(&row.path, &row.at);
        let wire::Node::Container(view_wire::ContainerNode { style, .. }) =
            self.tree.node_at(scroller_at).filter(|_| is_it)?
        else {
            return None;
        };
        let scrolls_down = self.style(*style).overflow.y == Some(Overflow::Scroll);
        let node = self.tree.node_at(&row.at).filter(|_| scrolls_down)?;
        title_row(node).filter(|row| row.rises)?;
        let stays_too = |stays: &wire::Place| {
            let beside = stays.at.split_last();
            beside.is_some_and(|(child, holder)| holder == scroller_at && *child > 0)
        };
        let kept = self.index.all(&self.tree, index::Kind::Stays);
        Some(Rising {
            scroller: scroller.to_vec(),
            heading: (node.children().first()).and_then(|lead| {
                heading(lead, wire::identity::row(node, 0), &mut row.path.clone())
            }),
            alone: !kept.iter().any(stays_too),
            row: row.path,
        })
    }
}
