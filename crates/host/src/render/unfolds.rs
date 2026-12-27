//! What a person opens in place comes into sight: `aria.expanded` says which control they opened, and
//! what then comes after it is what it holds. Where nothing does and what stood before it changed, it
//! went down under what it opened, which begins where it stood. The control stays under the press,
//! whatever closes above it: pressed in the upper half of its scroller as it is, in the lower half but
//! for what the opened needs to be seen. That lasts until the person does anything else, or something
//! else says where the scroller stands ([`ViewTree::lets_go_of`]): what is held takes up what came or
//! went above the control, and never where another sent it. Where what is under the control ends too
//! soon to hold it there, it comes back as that grows.
use super::*;
use crate::runtime::Reveal;
use gpui_base::ScrollbarHandle as _;
use gpui_kit::{AnyElement, WeakEntity};
use std::cell::Cell;
use std::ops::{Range, RangeInclusive};
use std::rc::Rc;
use wire::Node;

/// How far from its place what is held may stand and not move its scroller: less than a pixel of any
/// screen, for what opens or closes slowly at its end goes by one of them at a time.
const STAYS_WITHIN: Pixels = px(0.1);

#[derive(Default)]
pub(super) struct Unfolds {
    act: Option<Act>,
    open: Option<Open>,
}

enum Act {
    Press(Press),
    Key,
}

/// A press of the node at `path`, in the layer that begins at `layer`: how high it was, and how high
/// the node's top was then.
pub(super) struct Press {
    pub(super) path: AuthoredPath,
    pub(super) layer: usize,
    pub(super) y: Option<Pixels>,
    pub(super) top: Option<Pixels>,
}

struct Open {
    control: AuthoredPath,
    layer: usize,
    scroller: Option<AuthoredPath>,
    goes: Goes,
    /// Where what a list shows of its rows begins and ends, in the drawing now made.
    view: Range<Pixels>,
    /// How far under its place the control was held up, as that was drawn last, for what the scroller
    /// holds ended there.
    short: Pixels,
    /// How it went to take up what came or went above the control, and how after that was drawn.
    took_up: Went,
    went: Went,
    /// How far into what the scroller holds the layout had the control as it was drawn last, where one
    /// layout has both.
    laid: Option<Pixels>,
    head: Head,
    body: Body,
}

/// Where the control was drawn last, and what the layout of the drawing now made has it as.
#[derive(Clone, Default)]
struct Head {
    at: accessibility::PressedAt,
    laid: Rc<Cell<Option<LayoutId>>>,
}

/// Which way the scroller last went between two frames of the view. It turns once, as something above
/// the control closes and then what it holds opens: what is above may be as tall as the scroller is
/// scrolled (`wire::Follows`), and turned by its own moves it could go to and fro for ever.
#[derive(Default)]
struct Went {
    down: Option<bool>,
    has_turned: bool,
}

/// How the scroller goes along with what was opened in it.
#[derive(Clone, Copy)]
enum Goes {
    /// So that the control stays this far under where the view of it begins, or, where it `rises`,
    /// goes up from there by the least that shows what it opened.
    Holding { at: Pixels, rises: bool },
    /// To show what was opened from the control on, by the least move.
    FromIt,
    /// To show it from where the control stood: this far into what is scrolled, or into its row of a
    /// list.
    FromWhereItStood(Pixels),
}

/// Where what a control opened stands.
enum Opened {
    After(Came),
    Over,
    /// In a flowing frame, over its control or not.
    InAFrame {
        is_over: bool,
    },
}

#[derive(Clone, Copy, PartialEq)]
enum Body {
    /// What a flowing frame says it opened.
    AsToldBy,
    /// The control alone: it is held as it is, or stands under what it opened.
    Itself,
    /// What ends at the foot of the node here.
    Until(Foot),
    /// The rows after the control's own, in the list that scrolls them.
    Rows(Foot),
}

impl Press {
    fn is_high_in(&self, view: &Bounds<Pixels>) -> bool {
        self.y.is_some_and(|y| y < view.center().y)
    }
}

impl Opened {
    fn is_over(&self) -> bool {
        matches!(self, Self::Over | Self::InAFrame { is_over: true })
    }
}

/// The node `after` the one that holds the control `above` levels up, and `even_rows` under it.
#[derive(Clone, Copy, PartialEq)]
struct Foot {
    above: usize,
    after: usize,
    even_rows: usize,
}

struct Came {
    foot: Foot,
    list: Option<AuthoredPath>,
}

impl Came {
    /// Whether it is rows of its own of the list that scrolls them, at `scroller`.
    fn is_rows_of(&self, scroller: Option<&AuthoredPath>) -> bool {
        self.list.is_some() && self.list.as_ref() == scroller
    }
}

/// What held a control some levels up in a frame, what holds it there now, and which child of each
/// it is in.
struct Level<'a> {
    was: &'a Node,
    from_was: usize,
    now: &'a Node,
    from: usize,
}

impl<'a> Level<'a> {
    fn of(
        (was, stood): (&'a wire::Held, &[u32]),
        (now, stands): (&'a wire::Held, &[u32]),
        above: usize,
    ) -> Option<Self> {
        let (from_was, was_at) = stood.get(..stood.len().checked_sub(above)?)?.split_last()?;
        let (from, now_at) = stands
            .get(..stands.len().checked_sub(above)?)?
            .split_last()?;
        Some(Self {
            was: was.node_at(was_at)?,
            from_was: *from_was as usize,
            now: now.node_at(now_at)?,
            from: *from as usize,
        })
    }

    fn holds_it_apart(&self) -> bool {
        (self.now.children().get(self.from)).is_none_or(boundary::layers)
    }

    /// What came after the control, as how many children on it begins and ends. A row that is new to
    /// the tree alone, under the last the view had sent, did not come.
    fn came(&self) -> Option<RangeInclusive<usize>> {
        let (was, now) = (
            self.was.children().get(self.from_was + 1..)?,
            self.now.children().get(self.from + 1..)?,
        );
        let came = came(was, now)?;
        let is_sent_whole = match self.was {
            Node::List { item_count, .. } => {
                let last = self.was.children().len().checked_sub(1);
                let last = last.and_then(|last| wire::identity::row(self.was, last));
                last.is_none_or(|last| last + 1 == *item_count)
            }
            _ => true,
        };
        let is_told = is_sent_whole || *came.start() < was.len();
        is_told.then(|| came.start() + 1..=came.end() + 1)
    }

    /// Whether what stands before the control is other than what stood there.
    fn is_under_another(&self) -> bool {
        let before = |held: &'a Node, to: usize| held.children().get(..to).map(in_flow);
        let (was, now) = (before(self.was, self.from_was), before(self.now, self.from));
        was.zip(now).is_some_and(|(was, now)| {
            let nodes = |held: Vec<(usize, &'a Node)>| held.into_iter().map(|(_, node)| node);
            !nodes(was).eq(nodes(now))
        })
    }

    fn even_rows(&self) -> Option<(usize, usize)> {
        match (self.was, self.now) {
            (Node::UniformList { count: was, .. }, Node::UniformList { count, .. }) => {
                Some((*was, *count))
            }
            _ => None,
        }
    }
}

/// Those of `nodes` that take room among them, each with its place there: none that floats over them.
fn in_flow(nodes: &[Node]) -> Vec<(usize, &Node)> {
    let nodes = nodes.iter().enumerate();
    nodes.filter(|(_, node)| !boundary::layers(node)).collect()
}

/// The run of `now` that did not stand in `was`.
fn came(was: &[Node], now: &[Node]) -> Option<RangeInclusive<usize>> {
    fn is_named_as(was: &Node, now: &Node) -> bool {
        let kind = std::mem::discriminant::<Node>;
        kind(was) == kind(now) && was.identity() == now.identity()
    }
    let (was, now) = (in_flow(was), in_flow(now));
    let is_the_same = |at: usize, by: usize| {
        let now = now[by].1;
        (was.get(at)).is_some_and(|(_, was)| is_named_as(was, now))
    };
    let stood = |at: usize, by: usize| {
        let was_empty = was
            .get(at)
            .is_some_and(|(_, was)| was.children().is_empty());
        let is_filled = was_empty && !now[by].1.children().is_empty();
        is_the_same(at, by) && !is_filled
    };
    let first = (0..now.len()).find(|at| !stood(*at, *at))?;
    let next = match is_the_same(first, first) {
        true => first + 1,
        false => (first + 1..now.len())
            .find(|by| stood(first, *by))
            .unwrap_or(now.len()),
    };
    Some(now[first].0..=now[next - 1].0)
}

impl Went {
    fn may_go(&mut self, down: bool) -> bool {
        let turns = self.down.is_some_and(|last| last != down);
        let may = !(turns && self.has_turned);
        if may {
            (self.down, self.has_turned) = (Some(down), self.has_turned | turns);
        }
        may
    }
}

/// Where a control stays that was pressed at `at`, in a view `room` tall that is `clear` from there
/// on. One that `rises` makes room for what it opened, down to `tall` under its top.
fn stays_at(at: Pixels, rises: bool, tall: Pixels, room: Pixels, clear: Pixels) -> Pixels {
    let hidden = at + tall - room;
    let above = (at - clear).max(px(0.));
    match rises {
        true => at - hidden.clamp(px(0.), above),
        false => at,
    }
}

impl Foot {
    fn at_first(level: &Level<'_>, above: usize) -> Option<Self> {
        if let Some((was, count)) = level.even_rows() {
            let even_rows = count.checked_sub(was).filter(|came| *came > 0)?;
            return Some(Self {
                above,
                after: 0,
                even_rows,
            });
        }
        let came = level.came()?;
        let is_a_list = matches!(level.now, Node::List { .. });
        let is_under_it = !is_a_list || *came.start() == 1;
        is_under_it.then(|| Self {
            above,
            after: *came.end(),
            even_rows: 0,
        })
    }

    /// The same as more of what was opened comes: right after what came before, or in its place.
    fn goes_on(mut self, level: &Level<'_>) -> Self {
        if let Some((was, count)) = level.even_rows() {
            self.even_rows = (self.even_rows + count).saturating_sub(was);
            return self;
        }
        let of_it = level.came().filter(|came| *came.start() <= self.after + 1);
        if let Some(came) = of_it {
            self.after = *came.end();
        }
        self
    }

    fn at(self, tree: &wire::Held, control: &AuthoredPath) -> Option<Vec<u32>> {
        let mut at = tree.at(control)?;
        at.truncate(at.len().checked_sub(self.above)?);
        *at.last_mut()? += self.after as u32;
        tree.node_at(&at).is_some().then_some(at)
    }
}

impl Body {
    fn goes_on(self, was: &wire::Held, now: &wire::Held, control: &AuthoredPath) -> Option<Self> {
        let (stood, stands) = (was.at(control)?, now.at(control)?);
        let next = |foot: Foot| {
            let level = Level::of((was, &stood), (now, &stands), foot.above)?;
            let foot = foot.goes_on(&level);
            foot.at(now, control).map(|_| foot)
        };
        match self {
            Self::AsToldBy | Self::Itself => Some(self),
            Self::Until(foot) => next(foot).map(Self::Until),
            Self::Rows(foot) => next(foot).map(Self::Rows),
        }
    }
}

impl ViewTree {
    /// The view, a row or a field says where the scroller at `path` stands. What was opened there is
    /// held no longer.
    pub(super) fn lets_go_of(&mut self, path: &[wire::ElementIdWire]) {
        let is_of_it = |open: &mut Open| open.scroller.as_deref() == Some(path);
        self.unfolds.open.take_if(is_of_it);
        if let Some(follow) = self.follows.get_mut(path) {
            follow.no_further = None;
        }
    }

    pub(super) fn goes_along_with_what_opened(&self, scroller: &[wire::ElementIdWire]) -> bool {
        let open = self.unfolds.open.as_ref();
        open.is_some_and(|open| open.scroller.as_deref() == Some(scroller))
    }

    /// The list at `path` stands where its rows set anew have it, however far the control was from its
    /// place before.
    pub(super) fn is_set_anew(&mut self, path: &[wire::ElementIdWire]) {
        if self.goes_along_with_what_opened(path) {
            self.stands_short_by(px(0.));
        }
    }

    /// The list at `path` goes to a row that came after its last. One that holds a control where it is
    /// does so too, but for a row of what that opened.
    pub(super) fn follows_a_new_row(&mut self, path: &[wire::ElementIdWire]) {
        let goes_there = self.unfolds.open.as_ref().is_some_and(|open| {
            let is_of_what_it_opened = match open.body {
                Body::Rows(foot) => self.ends_the_list(path, &open.control, foot),
                _ => false,
            };
            matches!(open.goes, Goes::Holding { .. }) && !is_of_what_it_opened
        });
        if goes_there {
            self.lets_go_of(path);
        }
    }

    fn ends_the_list(
        &self,
        list: &[wire::ElementIdWire],
        control: &AuthoredPath,
        foot: Foot,
    ) -> bool {
        let row = control
            .get(..=list.len())
            .and_then(|row| self.tree.row(row));
        let count = self
            .variable_lists
            .get(list)
            .map(|list| list.state.item_count());
        row.map(|row| row + foot.after + 1) == count
    }

    /// The person does something, and what they opened before keeps still from here on.
    pub(super) fn acts(&mut self, by_a_key: bool) {
        self.acted = true;
        self.unfolds = Unfolds {
            act: by_a_key.then_some(Act::Key),
            open: None,
        };
        for follow in self.follows.values_mut() {
            follow.no_further = None;
        }
    }

    /// The node at `path`, whose top is at `top`, is pressed at `y`, where each is known. What holds
    /// it hears the same press after it.
    pub(super) fn pressed(
        &mut self,
        path: &AuthoredPath,
        layer: usize,
        y: Option<Pixels>,
        top: Option<Pixels>,
    ) {
        let act = self.unfolds.act.as_ref();
        let is_heard =
            matches!(act, Some(Act::Press(inner)) if inner.path.starts_with(path.as_slice()));
        if !is_heard {
            let path = path.clone();
            self.unfolds.act = Some(Act::Press(Press {
                path,
                layer,
                y,
                top,
            }));
        }
    }

    pub(super) fn unfolds_arrive(&mut self, was: &wire::Held, cx: &mut Context<Self>) {
        let now = self.tree.clone();
        if let Some(mut open) = self.unfolds.open.take() {
            let body = open.body.goes_on(was, &now, &open.control);
            self.unfolds.open = body.map(|body| {
                (open.body, open.took_up, open.went) = (body, Went::default(), Went::default());
                open
            });
        }
        let Some(press) = self.opened_by(was, &now) else {
            return;
        };
        self.unfolds.act = None;
        if let Some(opened) = self.what_opened(was, &now, &press.path) {
            self.opens(press, opened, was, cx);
        }
    }

    /// The control the person's last act opened in this frame.
    fn opened_by(&self, was: &wire::Held, now: &wire::Held) -> Option<Press> {
        let says = |tree: &wire::Held, path: &[wire::ElementIdWire]| {
            let aria = &tree.find(path)?.interactivity()?.aria;
            aria.expanded.filter(|_| aria.has_popup.is_none())
        };
        let opens = |path: &&[wire::ElementIdWire]| {
            says(was, path) == Some(false) && says(now, path) == Some(true)
        };
        let around = |path: &AuthoredPath| {
            let mut holders = (1..=path.len()).rev().map(|end| &path[..end]);
            holders.find(opens).map(<[_]>::to_vec)
        };
        match self.unfolds.act.as_ref()? {
            Act::Press(press) => {
                let path = around(&press.path)?;
                let top = press.top.filter(|_| path == press.path);
                Some(Press {
                    path,
                    top,
                    ..*press
                })
            }
            Act::Key => self.revealed.values().find_map(|row| {
                Some(Press {
                    path: around(&row.path)?,
                    layer: row.layer,
                    y: None,
                    top: None,
                })
            }),
        }
    }

    fn what_opened(
        &self,
        was: &wire::Held,
        now: &wire::Held,
        control: &AuthoredPath,
    ) -> Option<Opened> {
        let (stood, stands) = (was.at(control)?, now.at(control)?);
        for above in 0..stands.len() {
            let level = Level::of((was, &stood), (now, &stands), above)?;
            if level.holds_it_apart() {
                return None;
            }
            if let Some(foot) = Foot::at_first(&level, above) {
                let list = match level.now {
                    Node::List { path, .. } => Some(path.clone()),
                    _ => None,
                };
                return Some(Opened::After(Came { foot, list }));
            }
            if variable_list::is_a_list(level.now) {
                return None;
            }
            if level.is_under_another() {
                return Some(Opened::Over);
            }
            if self.scrolls_down(level.now) {
                return None;
            }
        }
        None
    }

    /// The nearest scroller over `path` that goes along, and what it shows. A list as tall as its
    /// rows leaves that to the one it stands in.
    fn goes_along_over(
        &self,
        path: &[wire::ElementIdWire],
        layer: usize,
    ) -> Option<(AuthoredPath, Bounds<Pixels>)> {
        (layer..path.len()).rev().find_map(|end| {
            let key = &path[..end];
            let handle = self.vertical_scroll(key)?;
            let grows = self.variable_lists.get(key).is_some_and(|list| {
                let is_whole = list.state.max_offset_for_scrollbar().y <= px(0.);
                list.grows_with_its_rows && is_whole
            });
            (!grows).then(|| (key.to_vec(), self.in_view(key, handle)))
        })
    }

    /// Goes along with what `press` opened, `drawn` being the tree as it was drawn then.
    fn opens(&mut self, press: Press, opened: Opened, drawn: &wire::Held, cx: &mut Context<Self>) {
        let over = self.goes_along_over(&press.path, press.layer);
        let within = over.as_ref().map_or(press.layer, |(key, _)| key.len() + 1);
        self.pauses_the_lists_under(&press.path, within);
        let goes = match &over {
            Some((key, view)) => self.goes_by(&press, &opened, (key, view), drawn),
            None if press.layer > 0 => None,
            None => {
                cx.emit(Reveal::Opens {
                    y: press.y.map(f32::from),
                    top: press.top.map(f32::from),
                    is_over: opened.is_over(),
                });
                Some(Goes::FromIt)
            }
        };
        let is_held = matches!(goes, Some(Goes::Holding { .. }));
        let stays_still = |(_, view): &&(AuthoredPath, _)| is_held || press.is_high_in(view);
        if let Some((key, _)) = over.as_ref().filter(stays_still) {
            self.keeps_still(key);
        }
        let Some(goes) = goes else {
            return;
        };
        let scroller = over.map(|(key, _)| key);
        let laid = scroller.as_ref().and_then(|key| self.was_laid(&press, key));
        if let Some(key) = scroller.as_ref().filter(|_| is_held && laid.is_some()) {
            self.touch_from(key, &press.path, cx);
            self.touch_owners(cx, |owned| owned.slides);
        }
        let body = match opened {
            Opened::InAFrame { .. } => Body::AsToldBy,
            Opened::Over => Body::Itself,
            Opened::After(came) if came.is_rows_of(scroller.as_ref()) => Body::Rows(came.foot),
            Opened::After(_) if matches!(goes, Goes::Holding { rises: false, .. }) => Body::Itself,
            Opened::After(came) => Body::Until(came.foot),
        };
        self.unfolds.open = Some(Open {
            control: press.path,
            layer: press.layer,
            scroller,
            goes,
            view: px(0.)..px(0.),
            short: px(0.),
            took_up: Went::default(),
            went: Went::default(),
            laid,
            head: Head::default(),
            body,
        });
    }

    /// How the scroller at `key`, which shows `view`, goes along with what `press` opened in it. What
    /// a control opened over it, pressed in the upper half, begins in sight as it is. One that goes
    /// with its end does so as long as the control is in sight.
    fn goes_by(
        &self,
        press: &Press,
        opened: &Opened,
        (key, view): (&AuthoredPath, &Bounds<Pixels>),
        drawn: &wire::Held,
    ) -> Option<Goes> {
        let begins = self.view_of(key)?.start;
        let is_high = press.is_high_in(view);
        if opened.is_over() {
            let holds_from = match self.variable_lists.get(key) {
                Some(list) => {
                    let row = drawn.row(press.path.get(..=key.len())?)?;
                    list.state.item_begins(row)?
                }
                None => begins + self.last_drawn_at(key)?,
            };
            let stood = press.top? - holds_from;
            return (!is_high).then_some(Goes::FromWhereItStood(stood));
        }
        let goes_with_its_end = match self.variable_lists.get(key) {
            Some(list) => list.state.is_following_tail(),
            None => self.goes_with_its_end(key),
        };
        let is_rows = matches!(opened, Opened::After(came) if came.is_rows_of(Some(key)));
        let goes_down = !is_high && (goes_with_its_end || is_rows);
        let held = press.top.filter(|_| !goes_down);
        Some(match held {
            Some(top) => Goes::Holding {
                at: top - begins,
                rises: !is_high,
            },
            None => Goes::FromIt,
        })
    }

    /// How far into what the scroller at `key` holds the control was as it was pressed, where one layout
    /// has both: a list lays out each of its rows by itself.
    fn was_laid(&self, press: &Press, key: &AuthoredPath) -> Option<Pixels> {
        let is_a_list = |path: &[wire::ElementIdWire]| {
            self.variable_lists.contains_key(path) || self.uniform_lists.contains_key(path)
        };
        let mut around = (key.len()..press.path.len()).map(|end| &press.path[..end]);
        if around.any(is_a_list) {
            return None;
        }
        let handle = self.down_handle(key)?;
        let off = self.off_its_place(&press.path, key.len()).y;
        Some(press.top? - off - handle.bounds().top() - self.last_drawn_at(key)?)
    }

    /// Where what the scroller at `key` shows of what it holds begins and ends.
    fn view_of(&self, key: &AuthoredPath) -> Option<Range<Pixels>> {
        let view = self.in_view(key, self.vertical_scroll(key)?);
        Some(match self.variable_lists.get(key) {
            Some(list) => {
                let room = list.state.room_for_items();
                room.start..room.end.min(view.bottom())
            }
            None => view.top()..view.bottom(),
        })
    }

    /// The offset the scroller at `key` was last drawn at. One that goes along with its end may have
    /// gone on since.
    fn last_drawn_at(&self, key: &AuthoredPath) -> Option<Pixels> {
        let follow = self.follows.get(key).filter(|follow| follow.following);
        match follow {
            Some(follow) => Some(follow.drawn),
            None => Some(self.vertical_scroll(key)?.offset().y),
        }
    }

    /// What a flowing frame opens by `press`, at the path of the frame, over its control or not, as
    /// it says so.
    pub(super) fn opens_in_a_frame(&mut self, press: Press, is_over: bool, cx: &mut Context<Self>) {
        let drawn = self.tree.clone();
        self.opens(press, Opened::InAFrame { is_over }, &drawn, cx);
    }

    /// The lists over `path` from there on, each as tall as its rows, leave the control where it is.
    fn pauses_the_lists_under(&self, path: &[wire::ElementIdWire], from: usize) {
        let lists = (from..path.len()).filter_map(|end| self.variable_lists.get(&path[..end]));
        lists.for_each(|list| list.state.pause_following_tail());
    }

    fn keeps_still(&mut self, scroller: &AuthoredPath) {
        if let Some(list) = self.variable_lists.get(scroller) {
            list.state.pause_following_tail();
        }
        let stands = (self.down_handle(scroller)).map(|handle| -handle.offset().y);
        if let Some(follow) = self.follows.get_mut(scroller) {
            follow.no_further = stands;
        }
    }

    /// The rows a list shows for what was opened in it, and from how far into the first: down to its
    /// last where it follows its end. One that holds the control where it is follows nothing, also
    /// where something closed and its end came to it.
    pub(super) fn rows_opened(
        &self,
        list: &AuthoredPath,
        state: &ListState,
    ) -> Option<(RangeInclusive<usize>, Pixels)> {
        let is_of_it = |open: &&Open| open.scroller.as_ref() == Some(list);
        let open = self.unfolds.open.as_ref().filter(is_of_it)?;
        let (after, into) = match (open.goes, open.body) {
            (Goes::Holding { .. }, _) => {
                state.pause_following_tail();
                return None;
            }
            (Goes::FromWhereItStood(into), _) => (0, into),
            (Goes::FromIt, Body::Rows(foot)) => (foot.after, px(0.)),
            (Goes::FromIt, _) => return None,
        };
        let first = self.tree.row(open.control.get(..=list.len())?)?;
        let last = match state.is_following_tail() {
            true => state.item_count().checked_sub(1)?,
            false => first + after,
        };
        Some((first..=last, into))
    }

    /// `element`, drawn of `node`, telling where it stands if it is the control the person opened
    /// something by, or where that ends.
    pub(super) fn unfolding(
        &self,
        node: &Node,
        entered_scope: bool,
        element: AnyElement,
        cx: &Context<Self>,
    ) -> AnyElement {
        let of_the_tree = self.copied.is_none();
        let Some(open) = self.unfolds.open.as_ref().filter(|_| of_the_tree) else {
            return element;
        };
        let is_held = matches!(open.goes, Goes::Holding { .. });
        let part = |element, is| {
            let (tree, head) = (cx.entity().downgrade(), open.head.clone());
            Part {
                element,
                tree,
                head,
                is,
            }
            .into_any_element()
        };
        let is_at = |path: &AuthoredPath| entered_scope && *path == self.authored_path;
        if is_held && open.scroller.as_ref().is_some_and(is_at) {
            let taken = self.motions.taken.clone();
            return part(element, Is::Scroller { taken });
        }
        let foot = match open.body {
            Body::Itself => None,
            Body::Rows(_) if is_held => None,
            Body::Until(foot) => Some(foot),
            Body::AsToldBy | Body::Rows(_) => return element,
        };
        let is_the_control = is_at(&open.control);
        let element = match is_the_control {
            true => part(element, Is::Control),
            false => element,
        };
        let is_here = |foot: Foot| {
            let at = foot.at(&self.tree, &open.control);
            let foot = at.and_then(|at| self.tree.node_at(&at));
            foot.is_some_and(|it| std::ptr::eq(it, node))
        };
        match foot.map_or(is_the_control, is_here) {
            true => {
                let is = Is::Foot {
                    of: open.control.clone(),
                    is_the_control: foot.is_none(),
                    even_rows: foot.map_or(0, |foot| foot.even_rows),
                };
                part(element, is)
            }
            false => element,
        }
    }

    /// Has the scroller take up what came or went above the control since that was last drawn, in the
    /// drawing now made, whose layout has the control `laid` into what the scroller holds, and go on to
    /// where the control stays, as far as what it holds now reaches. How far that went along with what
    /// came or went.
    fn takes_up(&mut self, laid: Option<Pixels>, cx: &mut Context<Self>) -> Option<Pixels> {
        let open = self.unfolds.open.as_mut()?;
        let was = std::mem::replace(&mut open.laid, laid);
        let came = (laid.zip(was)).map_or(px(0.), |(laid, was)| laid - was);
        let (key, control) = (open.scroller.clone()?, open.control.clone());
        if came != px(0.) {
            let (tree, key) = (cx.entity().downgrade(), key.clone());
            cx.defer(move |cx| {
                let _ = tree.update(cx, |tree, cx| tree.touch_from(&key, &control, cx));
            });
        }
        let short = open.short;
        let by = Some(came + short).filter(|by| by.abs() >= STAYS_WITHIN)?;
        let stands = self.vertical_scroll(&key)?.offset().y;
        let gone = self.goes_to(&key, stands - by, |open| &mut open.took_up)?;
        Some(gone + short)
    }

    /// The scroller of what was opened stands at `bounds` in the drawing now made.
    fn is_drawn_at(&mut self, bounds: Bounds<Pixels>) {
        let Some(open) = self.unfolds.open.as_mut() else {
            return;
        };
        let scroller = open.scroller.as_ref();
        if let Some(list) = scroller.and_then(|key| self.variable_lists.get(key)) {
            let (above, below) = list.padded;
            open.view = bounds.top() + above..bounds.bottom() - below;
        }
    }

    /// Draws the scroller at `key` again and all from there down to the control, so that one layout is
    /// asked for both.
    fn touch_from(
        &mut self,
        key: &AuthoredPath,
        control: &[wire::ElementIdWire],
        cx: &mut Context<Self>,
    ) {
        self.touch(key, cx);
        self.touch_down_to(control, cx);
    }

    /// Takes the scroller at `key` to `to`, or next to it where it may not rest there, and holds it
    /// there where it goes along with its end. How far that was, if it may go that way.
    fn goes_to(
        &mut self,
        key: &AuthoredPath,
        to: Pixels,
        went: impl FnOnce(&mut Open) -> &mut Went,
    ) -> Option<Pixels> {
        let stays = (self.scrolls.get(key)).map_or_else(Default::default, |it| it.stays.clone());
        let to = stays.rests(to.min(px(0.)));
        let stands = self.vertical_scroll(key)?.offset();
        let by = to - stands.y;
        let went = went(self.unfolds.open.as_mut()?);
        if by == px(0.) || !went.may_go(by < px(0.)) {
            return None;
        }
        match self.variable_lists.get(key) {
            Some(list) => list.state.scroll_by(-by),
            None => (self.vertical_scroll(key)?).set_offset(point(stands.x, to)),
        }
        if let Some(limit) = (self.follows.get_mut(key)).and_then(|it| it.no_further.as_mut()) {
            *limit = -to;
        }
        Some(by)
    }

    fn drawn_open(
        &mut self,
        control: &AuthoredPath,
        (top, bottom): (Pixels, Pixels),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let is_it = |open: &&Open| open.control == *control;
        let Some(open) = self.unfolds.open.as_ref().filter(is_it) else {
            return;
        };
        let scroller = open.scroller.as_ref();
        if let Some(list) = scroller.filter(|key| self.variable_lists.contains_key(*key)) {
            let off = self.off_its_place(control, list.len()).y;
            let (top, bottom) = match open.goes {
                Goes::Holding { at, rises } => {
                    let view = open.view.clone();
                    let room = view.end - view.start;
                    let begins = top - stays_at(at, rises, bottom - top, room, px(0.));
                    self.stands_short_by(begins - view.start);
                    (begins, begins + window.viewport_size().height)
                }
                Goes::FromIt => (top - off, bottom - off),
                Goes::FromWhereItStood(_) => return,
            };
            let (top, bottom) = (point(px(0.), top), point(px(0.), bottom));
            window.request_autoscroll(Bounds::from_corners(top, bottom));
            return;
        }
        let opened = Reveal::Opened {
            top: f32::from(top),
            bottom: f32::from(bottom),
            drawn_top: f32::from(top),
        };
        let (tree, control, layer) = (cx.entity().downgrade(), control.clone(), open.layer);
        cx.defer(move |cx| {
            let _ = tree.update(cx, |tree, cx| {
                tree.reveal_around(&control, layer, opened, cx);
            });
        });
    }

    /// Has the scroller go along with what the control at `path` opened, which rests from `top` to
    /// `bottom` as last drawn, with the control's top at `drawn_top`, if the person did nothing since.
    pub(super) fn follows_the_opened(
        &mut self,
        path: &[wire::ElementIdWire],
        (top, bottom): (Pixels, Pixels),
        drawn_top: Pixels,
        cx: &mut Context<Self>,
    ) {
        let is_it = |open: &&Open| open.control == path;
        let Some(open) = self.unfolds.open.as_ref().filter(is_it) else {
            return;
        };
        let (scroller, goes) = (open.scroller.clone(), open.goes);
        let from = scroller.as_ref().map_or(0, Vec::len);
        let off = self.off_its_place(path, from).y;
        let (top, bottom) = (top - off, bottom - off);
        let Some(key) = scroller else {
            let opened = Reveal::Opened {
                top: f32::from(top),
                bottom: f32::from(bottom),
                drawn_top: f32::from(drawn_top),
            };
            return cx.emit(opened);
        };
        let moved = match goes {
            Goes::Holding { at, rises } => {
                self.takes_back(&key, drawn_top, bottom - top, (at, rises))
            }
            Goes::FromIt => self.shows_the_opened(&key, top, bottom),
            Goes::FromWhereItStood(from) => self.shows_from(&key, from, bottom),
        };
        if moved {
            self.touch_from(&key, path, cx);
        }
    }

    fn stands_short_by(&mut self, short: Pixels) {
        if let Some(open) = self.unfolds.open.as_mut() {
            open.short = short.max(px(0.));
        }
    }

    /// Has the scroller go as far as the control, last drawn with its top at `top` and what it opened
    /// down to `tall` under that, is from where it stays ([`stays_at`]).
    fn takes_back(
        &mut self,
        key: &AuthoredPath,
        top: Pixels,
        tall: Pixels,
        (at, rises): (Pixels, bool),
    ) -> bool {
        let Some((view, drawn)) = self.view_of(key).zip(self.last_drawn_at(key)) else {
            return false;
        };
        let clear = (self.scrolls.get(key)).map_or(px(0.), |it| it.stays.held());
        let at = stays_at(at, rises, tall, view.end - view.start, clear);
        let by = top - view.start - at;
        let Some(handle) = self.vertical_scroll(key) else {
            return false;
        };
        let end = handle.content_size().height - handle.viewport_bounds().size.height;
        let (to, end) = (drawn - by, -end.max(px(0.)));
        self.stands_short_by(match self.goes_with_its_end(key) {
            true => px(0.),
            false => end - to,
        });
        let is_off = by.abs() >= STAYS_WITHIN;
        is_off && (self.goes_to(key, to.max(end), |open| &mut open.went)).is_some()
    }

    /// Shows what a control opened over it, from where that stood, `from` into what the scroller
    /// holds. A list does so as it is laid out ([`Self::rows_opened`]).
    fn shows_from(&mut self, key: &AuthoredPath, from: Pixels, bottom: Pixels) -> bool {
        if self.variable_lists.contains_key(key) {
            return false;
        }
        let stands = self.view_of(key).zip(self.last_drawn_at(key));
        stands.is_some_and(|(view, drawn)| {
            self.shows_the_opened(key, view.start + drawn + from, bottom)
        })
    }

    fn shows_the_opened(&mut self, key: &AuthoredPath, top: Pixels, bottom: Pixels) -> bool {
        if let Some(list) = self.variable_lists.get(key) {
            let stands = list.state.offset().y;
            let view = self.in_view(key, &list.state);
            let goes = stands - stays::Stays::default().shows(view, stands, top, bottom);
            list.state.scroll_by(goes);
            return goes != px(0.);
        }
        if self.goes_with_its_end(key) {
            return self.goes_no_further(key, top);
        }
        (self.vertical_scroll(key)).is_some_and(|handle| self.show_row(key, handle, top, bottom))
    }

    fn goes_with_its_end(&self, key: &AuthoredPath) -> bool {
        self.follows.get(key).is_some_and(|it| it.following)
    }

    /// Has a scroller that goes along with its end stop where what was drawn at `top` is at the top.
    fn goes_no_further(&mut self, key: &AuthoredPath, top: Pixels) -> bool {
        let Some((scroller, follow)) = self.scrolls.get(key).zip(self.follows.get(key)) else {
            return false;
        };
        let handle = scroller.handle.clone();
        let view = self.in_view(key, &handle);
        let below = top + view.size.height * 2.;
        let furthest = scroller.stays.shows(view, follow.drawn, top, below);
        if let Some(follow) = self.follows.get_mut(key) {
            follow.no_further = Some(-furthest);
        }
        let offset = handle.offset();
        let is_past_it = offset.y < furthest;
        if is_past_it {
            handle.set_offset(point(offset.x, furthest));
        }
        is_past_it
    }
}

/// A node with a part in what a person opened, as it is drawn.
struct Part {
    element: AnyElement,
    tree: WeakEntity<ViewTree>,
    head: Head,
    is: Is,
}

enum Is {
    Control,
    /// What `of` opened, or the last of it, or that control itself.
    Foot {
        of: AuthoredPath,
        is_the_control: bool,
        even_rows: usize,
    },
    /// What holds the control where it is, and tells what slides in it how far that `taken` it.
    Scroller {
        taken: Rc<Cell<Pixels>>,
    },
}

impl Part {
    /// From the top of the control to the foot of what it opened, whose last is at `bounds`, unless
    /// that stands beside it.
    fn opened(
        &self,
        bounds: Bounds<Pixels>,
        window: &Window,
    ) -> Option<(&AuthoredPath, (Pixels, Pixels))> {
        let Is::Foot {
            of,
            is_the_control,
            even_rows,
        } = &self.is
        else {
            return None;
        };
        let head = self.head.at.get()?.now(window);
        let bottom = bounds.bottom() + bounds.size.height * *even_rows as f32;
        let is_beside = bounds.top() < head.center().y;
        let is_told = *is_the_control || *even_rows > 0 || !is_beside;
        is_told.then_some((of, (head.top(), bottom)))
    }
}

impl Element for Part {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn moves_along(&self) -> bool {
        matches!(self.is, Is::Control)
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        if matches!(self.is, Is::Scroller { .. }) {
            self.head.laid.set(None);
        }
        let laid = self.element.request_layout(window, cx);
        if matches!(self.is, Is::Control) {
            self.head.laid.set(Some(laid));
        }
        (laid, ())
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
        if let Is::Scroller { taken } = &self.is {
            let laid = self.head.laid.get();
            let laid = laid.map(|it| window.layout_bounds(it).top() - bounds.top());
            let gone = self.tree.update(cx, |tree, cx| {
                tree.is_drawn_at(bounds);
                tree.takes_up(laid, cx)
            });
            let around = taken.replace(gone.ok().flatten().unwrap_or_default());
            self.element.prepaint(window, cx);
            taken.set(around);
            return;
        }
        if matches!(self.is, Is::Control) {
            self.head.at.set(Some(window.drawn_bounds(bounds)));
        }
        self.element.prepaint(window, cx);
        if let Some((control, drawn)) = self.opened(bounds, window) {
            let _ = self.tree.update(cx, |tree, cx| {
                tree.drawn_open(control, drawn, window, cx);
            });
        }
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
        self.element.paint(window, cx);
    }
}
