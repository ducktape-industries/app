//! The Sheet node: a panel over a scrim that covers its view's whole body, docked to the bottom
//! and dragged between its detents under a body narrower than `docks_below`, a modal at a wider one,
//! which opens in the middle and keeps its top there as what it holds changes. The view owns whether
//! it is open: a drag down, a press on the handle or the scrim, and Escape only ask it. A docked one
//! that comes as another goes takes its place: it goes on from where that one was, and what is behind
//! the two stays as dark as it is.
use super::sensors::Hand;
use super::*;
use crate::haptics::Pressed as _;
use crate::locale::Tongue;
use crate::motion::{self, Tween};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    ClickEvent, DefiniteLength, GestureTuning, PanWay, Refineable as _, TouchDragEvent, TouchPhase,
    TouchThrow, relative,
};
use std::cell::Cell;
use std::rc::Rc;
use view_wire::methods::Haptic;

#[derive(Default)]
pub(super) struct SheetState {
    rest: usize,
    /// The heights it rests at, lowest first; its child's alone when it has no detents.
    rests: Vec<Pixels>,
    /// The body its heights are of, [`Stance::body`].
    body: Option<Pixels>,
    /// How high the room it is laid out in was last. That glides with a keyboard, so it is not the body the view is told of.
    laid: Pixels,
    drag: Option<Drag>,
    moving: Option<Moving>,
    drawn: Option<Stance>,
    moves: bool,
    top: Top,
}

/// How far over the middle of its room a modal's top was drawn last.
type Top = Rc<Cell<Option<Pixels>>>;

/// How far over the middle of its room a modal `tall` high has its top: where it had it, while the
/// room still holds it there, else where it stands in the middle.
fn over_the_middle(had: Option<Pixels>, tall: Pixels, room: Pixels) -> Pixels {
    let half = room / 2.;
    let holds = |top: &Pixels| *top <= half && tall - *top <= half;
    had.filter(holds).unwrap_or(tall / 2.)
}

/// The room a modal stands in, which draws it with its top where it was.
struct Standing {
    modal: AnyElement,
    laid: Option<LayoutId>,
    top: Top,
}

impl Element for Standing {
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
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let modal = self.modal.request_layout(window, cx);
        self.laid = Some(modal);
        let mut room = div().size_full().min_h_0().flex().flex_col();
        room = room.items_center().justify_center();
        let mut style = gpui_kit::Style::default();
        style.refine(room.style());
        (window.request_layout(style, [modal], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        room: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let Some(modal) = self.laid.map(|modal| window.layout_bounds(modal)) else {
            return;
        };
        let top = over_the_middle(self.top.get(), modal.size.height, room.size.height);
        self.top.set(Some(top));
        let moved = point(px(0.), room.center().y - top - modal.top());
        window.with_element_offset(moved, |window| self.modal.prepaint(window, cx));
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
        self.modal.paint(window, cx);
    }
}

/// How much of a sheet is up from the body's bottom, and how opaque it is.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Up {
    by: Pixels,
    opacity: f32,
}

impl Up {
    fn whole(by: Pixels) -> Self {
        Self { by, opacity: 1. }
    }
}

/// A sheet as it is drawn: its panel is `tall`, and what is not up of it is under the edge.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Stance {
    up: Up,
    tall: Pixels,
    /// How much of the scrim's black lies over what is behind it.
    shade: f32,
    /// How high the body was that these heights are of, as the view was last told it; `None` for a sheet as tall as
    /// what it holds. The room there is may be another by now, as a keyboard comes or goes.
    body: Option<Pixels>,
}

/// What a height of the body that `was` is multiplied by to be the same share of the one that `is`.
fn grown(was: Option<Pixels>, is: Option<Pixels>) -> f32 {
    match (was, is) {
        (Some(was), Some(is)) if was > px(0.) => is / was,
        _ => 1.,
    }
}

impl Stance {
    /// Under its lowest detent it goes down whole, and is squeezed no further.
    fn standing(up: Up, lowest: Pixels, body: Option<Pixels>) -> Self {
        let tall = up.by.max(lowest);
        let share = f32::from(up.by) / f32::from(tall).max(1.);
        Self {
            up,
            tall,
            shade: up.opacity * share.min(1.),
            body,
        }
    }

    fn sunk(&self) -> DefiniteLength {
        self.of_the_room(self.tall - self.up.by)
    }

    fn tall(&self) -> DefiniteLength {
        self.of_the_room(self.tall)
    }

    /// A height of its body, as the same share of the room it is laid out in.
    fn of_the_room(&self, height: Pixels) -> DefiniteLength {
        match self.body {
            Some(body) => relative(height / body.max(px(1.))),
            None => height.into(),
        }
    }
}

#[derive(Clone, Copy)]
enum Toward {
    Rest,
    /// Down whole, as tall as it was.
    Gone {
        tall: Pixels,
    },
}

#[derive(Clone, Copy)]
struct Moving {
    from: Up,
    shade: f32,
    toward: Toward,
    tween: Tween,
    /// [`Stance::body`] of its heights.
    body: Option<Pixels>,
}

impl Moving {
    fn coming(from: Option<Stance>, body: Option<Pixels>, window: &Window, cx: &App) -> Self {
        let tween = Tween::start(motion::idiom().sheet, cx).as_asked(window, cx);
        let opacity = match tween.motion.slides {
            true => 1.,
            false => 0.,
        };
        let hidden = Up {
            by: px(0.),
            opacity,
        };
        let came = Self {
            from: from.map_or(hidden, |from| from.up),
            shade: from.map_or(0., |from| from.shade),
            toward: Toward::Rest,
            tween,
            body: from.map_or(body, |from| from.body),
        };
        came.in_a(body)
    }

    /// The same way in a `body` that is higher or lower by now.
    fn in_a(mut self, body: Option<Pixels>) -> Self {
        let by = grown(self.body, body);
        self.from.by *= by;
        if let Toward::Gone { tall } = &mut self.toward {
            *tall *= by;
        }
        self.body = body;
        self
    }

    fn going(from: Stance, cx: &App) -> Self {
        Self {
            from: from.up,
            shade: from.shade,
            toward: Toward::Gone { tall: from.tall },
            tween: Tween::start(motion::idiom().sheet, cx),
            body: from.body,
        }
    }

    fn goes(&self) -> bool {
        matches!(self.toward, Toward::Gone { .. })
    }

    fn at(&self, progress: f32, rest: Pixels) -> Up {
        let slides = self.tween.motion.slides;
        let to = match (self.toward, slides) {
            (Toward::Rest, _) => Up::whole(rest),
            (Toward::Gone { .. }, true) => Up {
                by: px(0.),
                opacity: self.from.opacity,
            },
            (Toward::Gone { .. }, false) => Up {
                by: self.from.by,
                opacity: 0.,
            },
        };
        let from = match slides {
            true => self.from.by,
            false => to.by,
        };
        Up {
            by: from + (to.by - from) * progress,
            opacity: self.from.opacity + (to.opacity - self.from.opacity) * progress,
        }
    }

    fn drawn(&self, progress: f32, rest: Pixels, lowest: Pixels) -> Stance {
        let up = self.at(progress, rest);
        let (tall, settled) = match self.toward {
            Toward::Rest => (up.by.max(lowest), 1.),
            Toward::Gone { tall } => (tall, 0.),
        };
        let shade = self.shade + (settled - self.shade) * progress;
        Stance {
            up,
            tall,
            shade: shade.clamp(0., 1.),
            body: self.body,
        }
    }
}

/// What a hand on the sheet has done so far.
#[derive(Clone, Copy, PartialEq)]
enum Done {
    /// It came down on the handle and went nowhere.
    Pressed,
    Dragged,
}

/// A hand holds a sheet by where its top is under the top of its room. That top of the room stays put as a keyboard
/// comes or goes, and on a phone the pull down that moves a sheet puts the keyboard away: the sheet stays under the hand.
struct Drag {
    hand: Hand,
    done: Done,
    /// Where the sheet's top was under the room's as the hand came down.
    taken: Pixels,
    began: Point<Pixels>,
    at: Point<Pixels>,
}

impl Drag {
    /// Where the hand has the sheet's top under the top of a `room` this high. It takes it no higher than its `highest`
    /// detent, and a room that grew since leaves the top where it was taken.
    fn top(&self, room: Pixels, highest: Pixels) -> Pixels {
        let ceiling = self.taken.min(room - highest);
        (self.taken + (self.at.y - self.began.y)).max(ceiling)
    }

    fn moved(&mut self, to: Point<Pixels>) {
        self.at = to;
        let gone = (to - self.began).magnitude();
        if gone > f64::from(GestureTuning::default().touch_slop) {
            self.done = Done::Dragged;
        }
    }
}

pub(super) struct Leaving {
    pub(super) copied: super::copies::Copied,
    styles: super::DrawnStyles,
    pub(super) path: AuthoredPath,
    moving: Moving,
}

impl Leaving {
    fn drawn(&self, progress: f32) -> Stance {
        self.moving.drawn(progress, px(0.), px(0.))
    }
}

impl SheetState {
    pub(super) fn moves(&self) -> bool {
        self.moves
    }

    pub(super) fn leave(
        &self,
        node: &wire::Node,
        styles: &super::DrawnStyles,
        path: &AuthoredPath,
        typed: &super::copies::Typed,
        cx: &App,
    ) -> Option<Leaving> {
        let drawn = self.drawn?;
        let under_way = self.moving.filter(Moving::goes);
        Some(Leaving {
            copied: super::copies::Copied::of(node.clone(), path, typed),
            styles: styles.clone(),
            path: path.clone(),
            moving: under_way.unwrap_or_else(|| Moving::going(drawn, cx)),
        })
    }

    #[cfg(test)]
    pub(super) fn rest(&self) -> usize {
        self.rest
    }

    #[cfg(test)]
    pub(super) fn shade(&self) -> Option<f32> {
        self.drawn.map(|drawn| drawn.shade)
    }

    fn goes(&self) -> bool {
        self.moving.as_ref().is_some_and(Moving::goes)
    }

    fn is_up(&self) -> bool {
        self.moves && self.drawn.is_some()
    }

    fn awaits_its_height(&self) -> bool {
        self.moves && self.rests.is_empty()
    }

    fn grows(&self) -> bool {
        self.rest + 1 < self.rests.len()
    }

    fn highest(&self) -> Pixels {
        self.rests.last().copied().unwrap_or_default()
    }

    fn resting(&self) -> Option<Pixels> {
        self.rests.get(self.rest).or(self.rests.last()).copied()
    }

    fn measured(&mut self, tall: Pixels) {
        self.rests = vec![tall];
        if !self.moves {
            self.drawn = Some(self.standing(tall, tall));
        }
    }

    fn standing(&self, up: Pixels, lowest: Pixels) -> Stance {
        Stance::standing(Up::whole(up), lowest, self.body)
    }

    /// The view was told of a `body` this high, and what is up of the sheet is the same share of it, unless a hand holds
    /// it ([`Drag`]).
    fn stand_in(&mut self, body: Pixels, detents: &[f32]) {
        self.body = Some(body);
        self.moving = self.moving.map(|moving| moving.in_a(self.body));
        self.rests = detents.iter().map(|share| body * *share).collect();
    }

    fn draw(&mut self, comes_from: Option<Stance>, window: &Window, cx: &App) -> Option<Stance> {
        let is_new = self.drawn.is_none() && self.moving.is_none();
        let has_ended = |moving: &Moving| moving.tween.done(motion::now(cx));
        self.moving = match self.moving.filter(|_| self.moves) {
            None => {
                (self.moves && is_new).then(|| Moving::coming(comes_from, self.body, window, cx))
            }
            Some(moving) if !has_ended(&moving) => Some(moving),
            Some(moving) => (moving.goes()).then(|| Moving::coming(None, self.body, window, cx)),
        };
        let moving = (self.moving).map(|moving| (moving, moving.tween.frame(window, cx)));
        let (rest, lowest) = (self.resting()?, *self.rests.first()?);
        let drawn = match (&self.drag, moving) {
            (Some(drag), _) => self.standing(self.up_under(drag), lowest),
            (None, Some((moving, progress))) => moving.drawn(progress, rest, lowest),
            (None, None) => self.standing(rest, lowest),
        };
        self.drawn = Some(drawn);
        self.drawn
    }

    fn hold(&mut self, hand: Hand, done: Done, at: Point<Pixels>) {
        let Some(drawn) = self.drawn.filter(|_| !self.goes()) else {
            return;
        };
        self.moving = None;
        self.drag = Some(Drag {
            hand,
            done,
            taken: self.laid - drawn.up.by * grown(drawn.body, Some(self.laid)),
            began: at,
            at,
        });
    }

    fn held_at(&self, by: Hand) -> Option<Point<Pixels>> {
        let drag = self.drag.as_ref().filter(|drag| drag.hand == by)?;
        Some(drag.at)
    }

    /// What is up of it under `drag`, as a height of its body. One with detents is drawn by its share of the room it is
    /// laid out in, so that share of where the hand has it is what is kept.
    fn up_under(&self, drag: &Drag) -> Pixels {
        let highest = self.highest() * grown(self.body, Some(self.laid));
        let up = (self.laid - drag.top(self.laid, highest)).max(px(0.));
        up * grown(Some(self.laid), self.body)
    }

    fn up_under_the_hand(&self) -> Option<Pixels> {
        self.drag.as_ref().map(|drag| self.up_under(drag))
    }

    /// Where a hand holds its top under the top of its room, and how high it is there at least.
    fn held(&self) -> Option<(Pixels, Pixels)> {
        let drag = self.drag.as_ref()?;
        let in_the_room = grown(self.body, Some(self.laid));
        let lowest = self.rests.first().copied().unwrap_or_default();
        let top = drag.top(self.laid, self.highest() * in_the_room);
        Some((top, lowest * in_the_room))
    }

    /// Whether it is drawn higher than its lowest rest is, as one as tall as what it holds is on its way down from where a
    /// hand left it in a room that grew.
    fn is_drawn_higher(&self) -> bool {
        let lowest = self.rests.first().zip(self.drawn);
        lowest.is_some_and(|(lowest, drawn)| drawn.tall > *lowest)
    }

    fn follow(&mut self, hand: Hand, to: Point<Pixels>) -> bool {
        let was = self.up_under_the_hand();
        let Some(drag) = self.drag.as_mut().filter(|drag| drag.hand == hand) else {
            return false;
        };
        drag.moved(to);
        self.up_under_the_hand() != was
    }

    fn give_back(&mut self, hand: Hand, cx: &App) -> bool {
        let Some(drag) = self.drag.take_if(|drag| drag.hand == hand) else {
            return false;
        };
        self.move_on(self.up_under(&drag), Toward::Rest, 0., cx);
        true
    }

    fn let_go(
        &mut self,
        hand: Hand,
        thrown: Option<TouchThrow>,
        closes: bool,
        cx: &App,
    ) -> Option<LetGo> {
        let drag = self.drag.take_if(|drag| drag.hand == hand)?;
        let up = self.up_under(&drag);
        let (speed, travel) = thrown.map_or((0., px(0.)), |thrown| {
            (-thrown.velocity.y, -thrown.travel.y)
        });
        let rest = match closes && drag.done == Done::Pressed {
            true => None,
            false => lands(up, travel, &self.rests, closes),
        };
        self.rest = rest.unwrap_or(0);
        let lowest = self.rests.first().copied().unwrap_or_default();
        let tall = self.standing(up, lowest).tall;
        let (toward, let_go) = match rest {
            Some(_) => (Toward::Rest, LetGo::Rests),
            None => (Toward::Gone { tall }, LetGo::Closes),
        };
        self.move_on(up, toward, speed, cx);
        Some(let_go)
    }

    fn move_on(&mut self, from: Pixels, toward: Toward, speed: f32, cx: &App) {
        let to = match toward {
            Toward::Rest => self.resting().unwrap_or(from),
            Toward::Gone { .. } => px(0.),
        };
        let way = f32::from(to - from);
        let rests = matches!(toward, Toward::Rest);
        let stands = rests && (way == 0. || motion::reduced(cx));
        let speed = match way == 0. {
            true => 0.,
            false => speed / way,
        };
        let lowest = self.rests.first().copied().unwrap_or_default();
        self.moving = (self.moves && !stands).then(|| Moving {
            from: Up::whole(from),
            shade: self.standing(from, lowest).shade,
            toward,
            tween: Tween::thrown(0., 1., speed, motion::idiom().sheet, cx),
            body: self.body,
        });
    }
}

#[derive(Clone, Copy, PartialEq)]
enum LetGo {
    Rests,
    Closes,
}

/// A docked sheet as its hands know it: where it is, and what asks its view to close it.
#[derive(Clone)]
struct Grab {
    path: AuthoredPath,
    dismiss: Option<u32>,
}

const WIDEST: f32 = design::width::COMPACT_BELOW as f32;
pub(super) const HANDLE_BAND: f32 = 20.;
/// The hairline along a docked sheet's top. What is laid over the panel's inside stops short of it.
const EDGE: f32 = 1.;
const HANDLE: (f32, f32) = (32., 4.);
const SCRIM: (f32, f32) = (0.4, 0.55);

/// A sheet's Close: a centred one's lies over its scrim, a docked one's over its handle, which hears a
/// hand's press itself. It is the last stop of the Tab key in the sheet, so the keys come first to what
/// the sheet holds as it opens.
fn close(cx: &Context<ViewTree>) -> Stateful<Div> {
    let close = div()
        .id(host_id("sheet-close"))
        .absolute()
        .inset_0()
        .role(gpui_kit::Role::Button)
        .aria_label(say!(Tongue::of(cx), close))
        .tab_index(1);
    crate::a11y::keyboard(close, crate::a11y::ink(cx))
}

fn handle(
    sheet: &Grab,
    close: Option<Stateful<Div>>,
    palette: design::Palette,
    cx: &Context<ViewTree>,
) -> AnyElement {
    let (view, dragged) = (cx.entity().downgrade(), sheet.clone());
    let finger = canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |_, hitbox, window, _| {
            window.on_mouse_event(move |event: &TouchDragEvent, phase, window, cx| {
                if !phase.bubble() {
                    return;
                }
                if event.phase == TouchPhase::Started {
                    let begins = hitbox.is_hovered(window) && !window.default_prevented();
                    if !begins {
                        return;
                    }
                    window.prevent_default();
                    cx.stop_propagation();
                }
                let thrown = window.touch_throw();
                let _ = view.update(cx, |this, cx| {
                    this.sheet_dragged(&dragged, event, thrown, cx)
                });
            });
        },
    )
    .absolute()
    .inset_0();
    let pressed = sheet.clone();
    div()
        .id(host_id("sheet-handle"))
        .relative()
        .child(finger)
        .children(close)
        .flex_none()
        .h(px(HANDLE_BAND))
        .w_full()
        .flex()
        .items_center()
        .justify_center()
        .cursor(CursorStyle::ResizeUpDown)
        .child(
            div()
                .w(px(HANDLE.0))
                .h(px(HANDLE.1))
                .rounded(px(HANDLE.1 / 2.))
                .bg(crate::theme::hsla(palette.border_strong)),
        )
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                cx.stop_propagation();
                this.sheet_held(&pressed, Hand::Pointer, Done::Pressed, event.position);
            }),
        )
        .into_any_element()
}

fn followed_by_the_pointer(sheet: &Grab, cx: &Context<ViewTree>) -> AnyElement {
    let (view, sheet) = (cx.entity().downgrade(), sheet.clone());
    canvas(
        |_, _, _| (),
        move |_, _, window, _| {
            let (moving, moved) = (view.clone(), sheet.clone());
            window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                if phase != gpui_kit::DispatchPhase::Capture {
                    return;
                }
                let _ = moving.update(cx, |this, cx| {
                    this.sheet_followed(&moved, Hand::Pointer, event.position, cx)
                });
            });
            window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                let is_a_release =
                    phase == gpui_kit::DispatchPhase::Capture && event.button == MouseButton::Left;
                if !is_a_release {
                    return;
                }
                let _ = view.update(cx, |this, cx| {
                    this.sheet_let_go(&sheet, Hand::Pointer, None, cx)
                });
            });
        },
    )
    .absolute()
    .size_0()
    .into_any_element()
}

impl ViewTree {
    fn sheet_held(&mut self, sheet: &Grab, hand: Hand, done: Done, at: Point<Pixels>) {
        if let Some(state) = self.sheets.get_mut(&sheet.path) {
            state.hold(hand, done, at);
        }
    }

    fn sheet_followed(
        &mut self,
        sheet: &Grab,
        hand: Hand,
        to: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let state = self.sheets.get_mut(&sheet.path);
        if state.is_some_and(|state| state.follow(hand, to)) {
            self.touch(&sheet.path, cx);
        }
    }

    fn sheet_given_back(&mut self, sheet: &Grab, hand: Hand, cx: &mut Context<Self>) {
        let state = self.sheets.get_mut(&sheet.path);
        if state.is_some_and(|state| state.give_back(hand, cx)) {
            self.touch(&sheet.path, cx);
        }
    }

    fn sheet_let_go(
        &mut self,
        sheet: &Grab,
        hand: Hand,
        thrown: Option<TouchThrow>,
        cx: &mut Context<Self>,
    ) {
        let closes = sheet.dismiss.is_some();
        let state = self.sheets.get_mut(&sheet.path);
        let Some(let_go) = state.and_then(|state| state.let_go(hand, thrown, closes, cx)) else {
            return;
        };
        let asked = sheet.dismiss.filter(|_| let_go == LetGo::Closes);
        if let Some(message) = asked {
            self.activate();
            crate::haptics::play(Haptic::Touch);
            cx.emit(wire::Event::Message(message));
        }
        self.touch(&sheet.path, cx);
    }

    fn sheet_dragged(
        &mut self,
        sheet: &Grab,
        event: &TouchDragEvent,
        thrown: Option<TouchThrow>,
        cx: &mut Context<Self>,
    ) {
        let (hand, at) = (Hand::Finger, event.position);
        match event.phase {
            TouchPhase::Started => self.sheet_held(sheet, hand, Done::Pressed, at),
            TouchPhase::Moved => self.sheet_followed(sheet, hand, at, cx),
            TouchPhase::Ended => {
                self.sheet_followed(sheet, hand, at, cx);
                self.sheet_let_go(sheet, hand, thrown, cx);
            }
            TouchPhase::Cancelled => self.sheet_given_back(sheet, hand, cx),
        }
    }

    fn sheet_panned(
        &mut self,
        sheet: &Grab,
        event: &gpui_kit::ScrollEvent,
        thrown: Option<TouchThrow>,
        cx: &mut Context<Self>,
    ) {
        let hand = Hand::Finger;
        if event.touch_phase == TouchPhase::Started {
            self.sheet_held(sheet, hand, Done::Dragged, event.position);
        }
        let state = self.sheets.get(&sheet.path);
        let Some(at) = state.and_then(|state| state.held_at(hand)) else {
            return;
        };
        let to = at + point(px(0.), event.delta.pixel_delta(px(1.)).y);
        match event.touch_phase {
            TouchPhase::Started | TouchPhase::Moved => self.sheet_followed(sheet, hand, to, cx),
            TouchPhase::Ended => {
                self.sheet_followed(sheet, hand, to, cx);
                self.sheet_let_go(sheet, hand, thrown, cx);
            }
            TouchPhase::Cancelled => self.sheet_given_back(sheet, hand, cx),
        }
    }

    pub(super) fn sheet(
        &mut self,
        node: &wire::Node,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let wire::Node::Sheet {
            id,
            label,
            style,
            detents,
            docks_below,
            on_dismiss,
            child,
        } = node
        else {
            unreachable!()
        };
        let style = self.style(*style);
        let path = self.authored_path.clone();
        self.owned().goes_by_the_body = true;
        let body = match &self.lent {
            Some(lent) => &lent.body,
            None => &self.supplies.body,
        };
        let mut body = body.get().unwrap_or_else(|| window.viewport_size());
        body.height = (body.height - self.under_the_bar()).max(px(0.));
        let (body_width_in_view_pixels, _) = super::zoom::viewport_in_view_pixels(
            f32::from(body.width),
            f32::from(body.height),
            self.text_scale,
        );
        let docks_below = docks_below.map_or(design::width::COMPACT_BELOW, f64::from);
        let compact = f64::from(body_width_in_view_pixels) < docks_below;
        let palette = crate::theme::palette(cx);
        let moves = compact && crate::contract::os().facts().touch_first;
        let leaving = self.leaving_at;
        let gives_way = self.leaving.as_ref().filter(|_| leaving.is_none());
        let comes_from =
            gives_way.map(|left| left.drawn(left.moving.tween.at(window.asked_at(cx))));
        let turns_back = gives_way.is_some_and(|left| left.path == path);
        let fitted = detents.is_empty();
        let (drawn, goes, grows, held, higher) = match leaving {
            Some(drawn) => (Some(drawn), true, false, None, false),
            None => {
                let state = self.sheets.entry(path.clone()).or_default();
                state.moves = moves;
                if !fitted {
                    state.stand_in(body.height, detents);
                }
                let drawn = state.draw(comes_from, window, cx);
                let (held, higher) = (state.held(), state.is_drawn_higher());
                let answer = (drawn, state.goes(), state.grows(), held, higher);
                if turns_back || drawn.is_some() {
                    self.leaving = None;
                }
                answer
            }
        };
        let (sunk, shade) = match (drawn, moves) {
            (Some(drawn), _) => (drawn.sunk(), drawn.shade),
            (None, true) => (relative(1.), 0.),
            (None, false) => (px(0.).into(), 1.),
        };
        let named = label.as_deref().is_some_and(|label| !label.is_empty());
        let (content, own) =
            self.in_own_portal(true, |this| this.held_by_a_sheet(node, child, window, cx));
        let dismiss = (!goes).then_some(*on_dismiss).flatten();
        let grab = Grab {
            path: path.clone(),
            dismiss,
        };
        let pulled = moves && !goes;
        let way = match grows {
            true => PanWay::UpOrDown,
            false => PanWay::Down,
        };
        let close = dismiss.map(|message| {
            let close = close(cx).on_click(cx.listener(move |this, press: &ClickEvent, _, cx| {
                let the_handle_hears_it = compact && !press.is_keyboard();
                if !the_handle_hears_it {
                    this.activate();
                    crate::haptics::play(Haptic::Touch);
                    cx.emit(wire::Event::Message(message));
                }
            }));
            self.named(close)
        });
        let (on_the_handle, on_the_scrim) = match compact {
            true => (close, None),
            false => (None, close),
        };
        let faded = drawn.map(|drawn| drawn.up.opacity).filter(|it| *it < 1.);
        let mut panel = div()
            .id(host_id("sheet-panel"))
            .relative()
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(crate::theme::hsla(palette.background))
            .text_color(crate::theme::hsla(palette.foreground))
            .refine_style(&style)
            .occlude();
        if compact {
            let (view, measured) = (cx.entity().downgrade(), path.clone());
            // One as tall as what it holds is as high as that, unless a hand has it or left it higher.
            let by_what_it_holds = fitted && held.is_none() && !higher;
            let measure = by_what_it_holds.then(|| {
                canvas(
                    move |bounds, _, cx| {
                        let _ = view.update(cx, |this, _| {
                            if let Some(state) = this.sheets.get_mut(&measured) {
                                state.measured(bounds.size.height + px(EDGE));
                            }
                        });
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0()
            });
            let tall = drawn.filter(|_| !by_what_it_holds && held.is_none());
            let tall = tall.map(|drawn| drawn.tall());
            let panned = grab.clone();
            panel = panel
                .w_full()
                .when_some(tall, |panel, tall| panel.h(tall))
                .max_h(relative(1.))
                .flex_none()
                .border_t(px(EDGE))
                .border_color(crate::theme::hsla(palette.border_strong))
                .top(sunk)
                .when_some(faded, |panel, faded| panel.opacity(faded))
                .when(pulled, |panel| {
                    panel.on_pan(
                        way,
                        cx.listener(move |this, event: &gpui_kit::ScrollEvent, window, cx| {
                            this.sheet_panned(&panned, event, window.touch_throw(), cx)
                        }),
                    )
                })
                .child(handle(&grab, on_the_handle, palette, cx))
                .child(followed_by_the_pointer(&grab, cx))
                .children(measure);
        } else {
            panel = panel
                .w_full()
                .max_w(px(WIDEST))
                .max_h(body.height)
                .when(crate::contract::os().facts().touch_first, |panel| {
                    panel.child(div().flex_none().h(px(HANDLE_BAND)))
                });
        }
        let panel = panel
            .child(self.motions.ground_mark(&path, fitted))
            .child(content)
            .when(goes, |panel| {
                panel.child(div().absolute().inset_0().occlude())
            });
        let nested = has_named_overlay(child);
        let home_bar = self.home_bar();
        // A held one reaches from where the hand has its top to the foot of the room, wherever that is by now. The
        // layer goes on under the home bar, and an absolute panel's foot is the layer's, so it ends that much short.
        let panel = panel.when_some(held, |panel, (top, lowest)| {
            let panel = panel.absolute().left_0().right_0().top(top);
            panel.bottom(home_bar).min_h(lowest)
        });
        #[cfg(any(test, feature = "test-support"))]
        let panel = {
            use gpui_kit::test::TestSupportExt as _;
            panel.test_support()
        };
        let room = compact.then(|| {
            let (view, laid) = (cx.entity().downgrade(), path.clone());
            canvas(
                move |bounds, _, cx| {
                    let _ = view.update(cx, |this, _| {
                        if let Some(state) = this.sheets.get_mut(&laid) {
                            state.laid = bounds.size.height;
                        }
                    });
                },
                |_, _, _, _| {},
            )
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .bottom(home_bar)
        });
        let under_the_home_bar = (compact && home_bar > px(0.)).then(|| {
            let mut goes_on = div();
            goes_on.style().background = style.background.clone();
            goes_on
                .relative()
                .top(sunk)
                .w_full()
                .flex_none()
                .h(home_bar)
                .mb(-home_bar)
                .when(style.background.is_none(), |it| {
                    it.bg(crate::theme::hsla(palette.background))
                })
                .when_some(faded, |it, faded| it.opacity(faded))
                .occlude()
        });
        let scrim = div()
            .id(host_id("sheet-scrim"))
            .absolute()
            .inset_0()
            .bg(rgb(0x000000))
            .opacity(match gpui_kit::component::Theme::global(cx).is_dark() {
                true => SCRIM.1 * shade,
                false => SCRIM.0 * shade,
            })
            .when(pulled, |scrim| {
                scrim.on_pan(
                    way,
                    cx.listener(move |this, event: &gpui_kit::ScrollEvent, window, cx| {
                        this.sheet_panned(&grab, event, window.touch_throw(), cx)
                    }),
                )
            })
            .when_some(dismiss.filter(|_| compact), |scrim, message| {
                scrim.on_press(cx.listener(move |this, _, _, cx| {
                    this.activate();
                    cx.emit(wire::Event::Message(message))
                }))
            });
        let layer = div()
            .id(native_id(id))
            .absolute()
            .inset_0()
            .flex()
            .flex_col()
            .child(scrim)
            .children(on_the_scrim);
        let layer = match compact {
            true => layer.justify_end().children(room).child(panel),
            false => {
                let state = self.sheets.get(&path);
                let top = state.map(|state| state.top.clone()).unwrap_or_default();
                let modal = panel.into_any_element();
                let laid = None;
                layer.p(px(16.)).child(Standing { modal, laid, top })
            }
        };
        let mut layer = layer.children(under_the_home_bar).children(own);
        super::screen::go_on_under(layer.style(), home_bar, window.rem_size());
        let layer = match leaving {
            Some(_) => crate::a11y::leaving(layer).into_any_element(),
            None => {
                let layer = layer.occlude();
                self.dialog(path, named, nested, layer, dismiss, node, window, cx)
            }
        };
        let layer = self.below_the_bar(layer, leaving.is_none());
        self.owned().placed_in_an_outer_layer = true;
        let tree = cx.entity_id();
        let layer = super::pointer::lifted(tree, layer);
        match self.over_the_tree() {
            Some(portal) => deferred::over_tree(layer, tree, &portal)
                .showing(node)
                .into_any_element(),
            None => layer,
        }
    }

    /// Whether the frame that came shut the sheet that was up, which now goes down.
    pub(super) fn shuts_a_sheet(&self) -> bool {
        !self.index.has_a_sheet() && self.sheets.values().any(SheetState::is_up)
    }

    /// Whether another sheet stands where the last one did: one as tall as what it holds does once
    /// that is measured, in its first drawing. One that came in a part of the tree that is drawn after
    /// this is asked has no state yet, and is told by its node.
    fn its_place_is_taken(&self) -> bool {
        let sheets = self.index.all(&self.tree, index::Kind::Sheet);
        let stands = |sheet: &wire::Place| match self.sheets.get(&sheet.path) {
            Some(state) => !state.awaits_its_height(),
            None => matches!(
                self.tree.node_at(&sheet.at),
                Some(wire::Node::Sheet { detents, .. }) if !detents.is_empty()
            ),
        };
        !sheets.is_empty() && sheets.iter().all(stands)
    }

    fn sheet_leaves(&self, cx: &App) -> bool {
        let still_leaves = |leaving: &Leaving| !leaving.moving.tween.done(motion::now(cx));
        self.leaving.as_ref().is_some_and(still_leaves)
    }

    pub(super) fn leaving_sheet(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if self.leaving.is_none() || self.its_place_is_taken() {
            return None;
        }
        let leaves = self.sheet_leaves(cx);
        let mut leaving = self.leaving.take().filter(|_| leaves)?;
        let going = leaving.drawn(leaving.moving.tween.frame(window, cx));
        let mut path = leaving.path.clone();
        if wire::identity::segment(leaving.copied.root().identity().cloned(), None).is_some() {
            path.pop();
        }
        let path = std::mem::replace(&mut self.authored_path, path);
        let index = std::mem::take(&mut self.render_index);
        std::mem::swap(&mut self.styles, &mut leaving.styles);
        self.leaving_at = Some(going);
        let drawn = self.lowering(super::boundary::Lowering::Whole, |this| {
            this.drawing_a_copy(&leaving.copied, |this| {
                this.node(leaving.copied.root(), window, cx)
            })
        });
        self.leaving_at = None;
        std::mem::swap(&mut self.styles, &mut leaving.styles);
        self.render_index = index;
        self.authored_path = path;
        self.leaving = Some(leaving);
        Some(drawn)
    }
}

/// Which of its `rests` a sheet let go of at `up` goes to when its throw would carry it `travel`
/// further up: of the places next to it, the one nearest to where that ends, so that one throw
/// passes none. Its body's bottom is one when it `closes`, and going there is `None`.
fn lands(up: Pixels, travel: Pixels, rests: &[Pixels], closes: bool) -> Option<usize> {
    let bottom = closes.then_some((None, px(0.)));
    let places = (bottom.into_iter())
        .chain((rests.iter().enumerate()).map(|(at, height)| (Some(at), *height)));
    let is_next = |to: Pixels| {
        let passes = |place: &Pixels| up.min(to) < *place && *place < up.max(to);
        !rests.iter().any(passes)
    };
    let from_its_end = |to: Pixels| f32::from((up + travel - to).abs());
    let place = places
        .filter(|(_, to)| is_next(*to))
        .min_by(|(_, a), (_, b)| from_its_end(*a).total_cmp(&from_its_end(*b)));
    place.map_or(Some(0), |(rest, _)| rest)
}

#[cfg(test)]
mod lands_tests {
    use super::*;

    const RESTS: [Pixels; 2] = [px(480.), px(800.)];

    fn let_go(up: f32, travel: f32) -> Option<usize> {
        lands(px(up), px(travel), &RESTS, true)
    }

    #[test]
    fn let_go_still_it_goes_to_the_nearest_detent_or_closes() {
        assert_eq!(let_go(470., 0.), Some(0));
        assert_eq!(let_go(700., 0.), Some(1));
        assert_eq!(let_go(250., 0.), Some(0));
        assert_eq!(let_go(230., 0.), None);
        assert_eq!(let_go(0., 0.), None);
    }

    #[test]
    fn thrown_it_goes_the_way_it_was_thrown_and_passes_no_detent() {
        assert_eq!(let_go(500., 200.), Some(1));
        assert_eq!(let_go(480., 2000.), Some(1));
        assert_eq!(let_go(780., -200.), Some(0));
        assert_eq!(let_go(780., -2000.), Some(0));
        assert_eq!(let_go(460., -300.), None);
        assert_eq!(let_go(480., -2000.), None);
        assert_eq!(let_go(40., 2000.), Some(0));
    }

    #[test]
    fn a_sheet_nothing_closes_stays_at_its_lowest_detent() {
        assert_eq!(lands(px(100.), px(-2000.), &RESTS, false), Some(0));
    }
}
