//! The screen a tree's pane stands in, whose clock and home bar the pane keeps clear of. A modal
//! marked `wire::Interactivity::full_bleed` is drawn over all of it (view-wire's README, wire level
//! 97), and a page that ends in a scroller goes on under the home bar, its last row clear of it.
use super::*;
use gpui_kit::{
    DefiniteLength, Display, Edges, EntityId, FlexDirection, Length, Position, StyleRefinement,
};
use std::cell::Cell;
use std::rc::Rc;

#[derive(Clone, PartialEq)]
pub(super) struct Screen {
    pub(super) portal: deferred::Portal,
    past: Edges<Pixels>,
    marked: Rc<Cell<Option<wire::FullBleed>>>,
}

impl Screen {
    fn beyond(past: Edges<Pixels>, marked: Rc<Cell<Option<wire::FullBleed>>>) -> Option<Self> {
        marked.set(None);
        (past != Edges::default()).then(|| Self {
            portal: Default::default(),
            past,
            marked,
        })
    }

    pub(super) fn element(&self) -> AnyElement {
        let past = self.past;
        div()
            .absolute()
            .top(-past.top)
            .right(-past.right)
            .bottom(-past.bottom)
            .left(-past.left)
            .child(deferred::Portaled(self.portal.clone(), None))
            .into_any_element()
    }
}

#[derive(Default)]
pub(super) struct Standing {
    past: Edges<Pixels>,
    marked: Rc<Cell<Option<wire::FullBleed>>>,
    pads: bool,
    home_bar: Pixels,
    foot: Option<Foot>,
}

/// The last thing down a page that has a name, and whether it scrolls in all the room it is given.
#[derive(Clone, Debug, PartialEq)]
struct Foot {
    at: AuthoredPath,
    scrolls: bool,
}

fn length(length: Option<DefiniteLength>, rem: Pixels) -> Pixels {
    match length {
        Some(DefiniteLength::Absolute(length)) => length.to_pixels(rem),
        Some(DefiniteLength::Fraction(_)) | None => px(0.),
    }
}

fn takes_the_room_it_is_given(style: &StyleRefinement) -> bool {
    let grows = style.flex_grow.is_some_and(|grow| grow > 0.);
    grows || matches!(style.size.height, Some(Length::Definite(_)))
}

fn has_length(length: DefiniteLength) -> bool {
    match length {
        DefiniteLength::Absolute(length) => length.to_pixels(px(1.)) != px(0.),
        DefiniteLength::Fraction(share) => share != 0.,
    }
}

fn stands_off_below(style: &StyleRefinement) -> bool {
    match style.margin.bottom {
        Some(Length::Definite(margin)) => has_length(margin),
        Some(Length::Auto) => true,
        None => false,
    }
}

fn lays_side_by_side(style: &StyleRefinement) -> bool {
    match style.display {
        None | Some(Display::Block | Display::None) => false,
        Some(Display::Flex) => style.flex_direction != Some(FlexDirection::Column),
        Some(Display::Grid) => true,
    }
}

pub(super) fn end_clear_of(style: &mut StyleRefinement, under: Pixels, rem: Pixels) {
    if under > px(0.) {
        style.padding.bottom = Some((length(style.padding.bottom, rem) + under).into());
    }
}

/// Lets what fills a box go on `under` it, its content ending where the box does.
pub(super) fn go_on_under(style: &mut StyleRefinement, under: Pixels, rem: Pixels) {
    if under == px(0.) {
        return;
    }
    let own = match style.inset.bottom {
        Some(Length::Definite(own)) => length(Some(own), rem),
        Some(Length::Auto) | None => px(0.),
    };
    style.inset.bottom = Some((own - under).into());
    end_clear_of(style, under, rem);
}

/// The room a scroller is given, for it to go on under the home bar from there.
pub(super) fn room_over_the_home_bar(
    scroller: &mut StyleRefinement,
    under: Pixels,
    rem: Pixels,
) -> Div {
    let mut room = div();
    *room.style() = super::uniform::room(scroller);
    room.style().position.get_or_insert(Position::Relative);
    scroller.position = Some(Position::Absolute);
    let whole: Option<Length> = Some(px(0.).into());
    (
        scroller.inset.top,
        scroller.inset.left,
        scroller.inset.right,
    ) = (whole, whole, whole);
    go_on_under(scroller, under, rem);
    room
}

/// `drawn`, which fills the box it is in, cut `below` that box and not at its end.
pub(super) fn cut_below(drawn: Div, below: Pixels) -> Div {
    if below == px(0.) {
        return drawn.overflow_hidden();
    }
    let cut = div()
        .absolute()
        .inset_0()
        .bottom(-below)
        .pb(below)
        .overflow_hidden();
    div().relative().size_full().child(cut.child(drawn))
}

impl ViewTree {
    /// How much of the screen below this view the system's home bar alone stands in: none of it
    /// while a keyboard does.
    pub fn set_home_bar(&mut self, home_bar: Pixels, cx: &mut Context<Self>) {
        if self.stands.home_bar != home_bar {
            self.stands.home_bar = home_bar;
            self.touch_every_owner(cx);
            cx.notify();
        }
    }

    pub(super) fn own_home_bar(&self) -> Pixels {
        self.stands.home_bar
    }

    /// The home bar below the layer this view draws in.
    pub(super) fn home_bar(&self) -> Pixels {
        (self.lent.as_ref()).map_or(self.stands.home_bar, |lent| lent.home_bar)
    }

    /// How far the scroller at `path` goes on under the home bar.
    pub(super) fn goes_under(&self, path: &[wire::ElementIdWire]) -> Pixels {
        let foot = self.stands.foot.as_ref();
        match foot.is_some_and(|foot| foot.scrolls && foot.at == path) {
            true => self.stands.home_bar,
            false => px(0.),
        }
    }

    /// How much of the screen is below the page at `path`, when it goes down to the home bar.
    pub(super) fn below_the_page(&self, path: &[wire::ElementIdWire]) -> Pixels {
        let foot = self.stands.foot.as_ref();
        match foot.is_some_and(|foot| foot.at.starts_with(path)) {
            true => self.stands.home_bar,
            false => px(0.),
        }
    }

    pub(super) fn find_the_foot(&mut self, now: Option<EntityId>, cx: &mut Context<Self>) {
        let foot = (self.stands.home_bar > px(0.)).then(|| self.foot());
        let was = std::mem::replace(&mut self.stands.foot, foot.flatten());
        if was == self.stands.foot {
            return;
        }
        let tree = cx.entity_id();
        for foot in [&was, &self.stands.foot].into_iter().flatten() {
            let owner = self.owner_of_path(&foot.at).unwrap_or(tree);
            if owner != now.unwrap_or(tree) {
                App::notify(cx, owner);
            }
        }
    }

    fn foot(&self) -> Option<Foot> {
        let (mut path, mut node, mut row) = (AuthoredPath::new(), self.tree.root(), None);
        let mut last_named = None;
        loop {
            let named = enter_scope(node, row, &mut path);
            if named {
                last_named = Some(path.clone());
            }
            let Some(style) = node.style().map(|style| &self.styles[style]) else {
                break;
            };
            let scrolls = match node {
                wire::Node::Container(_) => style.overflow.y == Some(gpui_kit::Overflow::Scroll),
                wire::Node::List { sizing, .. } => *sizing == wire::ListSizingBehavior::Auto,
                wire::Node::UniformList { sizing, .. } => {
                    *sizing == wire::list::UniformListSizing::Auto
                }
                _ => false,
            };
            if scrolls {
                let scrolls = named && takes_the_room_it_is_given(style);
                return Some(Foot { at: path, scrolls });
            }
            let Some((at, child)) = self.last_down(node, style) else {
                break;
            };
            row = wire::identity::row(node, at);
            node = child;
        }
        last_named.map(|at| Foot { at, scrolls: false })
    }

    fn last_down<'a>(
        &self,
        node: &'a wire::Node,
        style: &StyleRefinement,
    ) -> Option<(usize, &'a wire::Node)> {
        let down_to_its_end = match node {
            wire::Node::Container(_) => !style.padding.bottom.is_some_and(has_length),
            wire::Node::Overlay { .. } | wire::Node::Sensor { .. } => true,
            _ => false,
        };
        if !down_to_its_end {
            return None;
        }
        let style_of = |child: &wire::Node| match child {
            wire::Node::Overlay { .. } => None,
            child => child.style().map(|style| &self.styles[style]),
        };
        let takes_no_room = |child: &wire::Node| {
            matches!(child, wire::Node::Space)
                || style_of(child).is_some_and(|style| {
                    style.position == Some(Position::Absolute)
                        || style.display == Some(Display::None)
                })
        };
        let mut from_the_end = (node.children().iter().enumerate())
            .rev()
            .filter(|(at, child)| !boundary::floats(node, *at) && !takes_no_room(child));
        let (at, last) = from_the_end.next()?;
        let alone = !lays_side_by_side(style) || from_the_end.next().is_none();
        let ends_there = alone && !style_of(last).is_some_and(stands_off_below);
        ends_there.then_some((at, last))
    }

    pub fn set_screen_past(&mut self, past: Edges<Pixels>, cx: &mut Context<Self>) {
        if self.stands.past != past {
            self.stands.past = past;
            cx.notify();
        }
    }

    pub fn full_bleed(&self) -> Option<wire::FullBleed> {
        self.stands.marked.get()
    }

    pub(super) fn own_screen(&self) -> Option<Screen> {
        Screen::beyond(self.stands.past, self.stands.marked.clone())
    }

    /// How far past its own box this view may draw, on each side.
    pub(super) fn goes_past(&self) -> Edges<Pixels> {
        Edges {
            bottom: self.stands.past.bottom.max(self.stands.home_bar),
            ..self.stands.past
        }
    }

    pub(super) fn taken_to_the_edges(&mut self, modal: &wire::Node) -> Option<deferred::Portal> {
        let mark = modal.interactivity()?.full_bleed?;
        let screen = self.screen.as_ref()?;
        screen.marked.set(Some(mark));
        self.stands.pads = true;
        Some(screen.portal.clone())
    }

    pub(super) fn pad_past(&mut self, style: &mut Arc<StyleRefinement>, window: &Window) {
        let Some(screen) = (self.screen.as_ref()).filter(|_| self.stands.pads) else {
            return;
        };
        self.stands.pads = false;
        let rem = window.rem_size();
        let padding = &mut Arc::make_mut(style).padding;
        for (side, past) in [
            (&mut padding.top, screen.past.top),
            (&mut padding.right, screen.past.right),
            (&mut padding.bottom, screen.past.bottom),
            (&mut padding.left, screen.past.left),
        ] {
            *side = Some((length(*side, rem) + past).into());
        }
    }
}
