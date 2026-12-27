//! What a person carries over the console (`render::pointer::Hand`), drawn: its words by the
//! pointer, and over the desk the place it would open in. From the moment it is picked up that
//! place rests at the side of a pane nearest the pointer and the other sides and the strips that would
//! take it are marked, so where it can go shows before the pointer is anywhere near. Over the desk the
//! place stands a little within what a letting go there would take, over a strip along it, and goes
//! from side to side with the pointer. Let go there it opens there, on a strip or in a pane's middle as
//! a tab of that pane, and the place, being taken, is shown no more, wherever it was on its way to; let
//! go anywhere else, or with Escape, it goes back. Along the strip it is in already a tab takes the
//! place of the one it is over, so the place stands over that one.
//!
//! What can be carried says so itself: a node of a view by its address, a pane by its strip. Where
//! it may land is the layout's (`Layout::offer`), and opening it is `Windows::open_link_at`'s.
use super::super::entities::{Derived, Desk, Entities, Overlay, Overlays, WindowEntities, Windows};
use super::super::ink::{Ink, sans};
use super::super::{PaneMessage, WindowKey, WindowRoot, layout};
use super::panes::Rows;
use crate::render::pointer::{Carried, Hand, LetGo, Load};
use ducktape_host::locale::Tongue;
use ducktape_host::motion::{Curve, FADE, Motion, Tween, now};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use layout::{Axis, Becomes, Frame, Moving, Spot};
use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

const GOES: Motion = Motion {
    duration: Duration::from_millis(250),
    curve: Curve::Bezier([0.05, 0.7, 0.1, 1.]),
    slides: true,
};
/// How far in from the edges it is shown over the place stands, and the marks with it.
const MARGIN: f32 = 10.;
const MARGIN_ON_A_STRIP: f32 = 3.;
const REST_DEEP: f32 = 0.32;
const MARK_LONG: f32 = 44.;
const MARK_THICK: f32 = 4.;
const CHIP_WIDE: f32 = 250.;
const CHIP_TALL: f32 = 30.;
const CHIP_AWAY: f32 = 10.;

/// Where the desk's page begins in the window, as the pane layer last measured it.
pub(in crate::shell) type Page = Rc<Cell<Point<Pixels>>>;

/// The place or tab it would be: `lit` once it is over it, `moves` where a pane goes there from
/// elsewhere on the desk.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Place {
    at: Frame,
    lit: f32,
    moves: bool,
    becomes: Becomes,
}

impl Place {
    fn between(self, to: Place, share: f32) -> Place {
        let part = |from: f32, to: f32| from + (to - from) * share;
        Place {
            at: Frame {
                x: part(self.at.x, to.at.x),
                y: part(self.at.y, to.at.y),
                w: part(self.at.w, to.at.w),
                h: part(self.at.h, to.at.h),
            },
            lit: part(self.lit, to.lit),
            moves: to.moves,
            becomes: to.becomes,
        }
    }
}

/// The place on its way from one side to another, coming or going.
struct Cover {
    from: Place,
    to: Place,
    goes: Tween,
    fades: Tween,
    leaving: bool,
}

impl Cover {
    fn at(&self, share: f32) -> Place {
        match self.goes.motion.slides {
            true => self.from.between(self.to, share),
            false => self.to,
        }
    }
}

pub(in crate::shell) struct CarriedLayer {
    key: WindowKey,
    windows: Entity<Windows>,
    window: WeakEntity<WindowRoot>,
    hand: Entity<Hand>,
    desk: Entity<Desk>,
    overlays: Entity<Overlays>,
    dark: Entity<Derived<bool>>,
    page: Page,
    rows: Rows,
    cover: Option<Cover>,
    lifted: Option<Tween>,
    escapes: Option<Subscription>,
    _subscriptions: [Subscription; 4],
}

fn takes(
    load: &Load,
    key: WindowKey,
    (windows, desk, overlays): &(Entity<Windows>, Entity<Desk>, Entity<Overlays>),
    cx: &App,
) -> bool {
    let holds_the_window = matches!(
        overlays.read(cx).get(),
        Some(Overlay::Approve | Overlay::Consent(_) | Overlay::Settings(_))
    );
    if holds_the_window {
        return false;
    }
    match load {
        Load::Own(_) => desk.read(cx).get().panes.len() > 1,
        Load::Address(link) => windows.read(cx).opens_in_a_pane(key, link, cx).is_some(),
    }
}

impl CarriedLayer {
    pub(in crate::shell) fn new(
        app: &Entities,
        key: WindowKey,
        own: &WindowEntities,
        (page, rows): (Page, Rows),
        root: WeakEntity<WindowRoot>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (desk, overlays) = (own.desk.clone(), own.overlays.clone());
        let asked = (app.windows.clone(), desk.clone(), overlays.clone());
        let hand = cx.new(|_| Hand::new(move |load, cx| takes(load, key, &asked, cx)));
        let subscriptions = [
            cx.observe(&hand, |this, _, cx| this.moved(cx)),
            cx.observe(&desk, |_, _, cx| cx.notify()),
            cx.observe(&overlays, |this, _, cx| this.covered(cx)),
            cx.subscribe_in(&hand, window, |this, _, LetGo(carried), window, cx| {
                this.let_go(carried, window, cx)
            }),
        ];
        Self {
            key,
            windows: app.windows.clone(),
            window: root,
            hand,
            desk,
            overlays,
            dark: own.dark.clone(),
            page,
            rows,
            cover: None,
            lifted: None,
            escapes: None,
            _subscriptions: subscriptions,
        }
    }

    pub(in crate::shell) fn hand(&self) -> &Entity<Hand> {
        &self.hand
    }

    fn moved(&mut self, cx: &mut Context<Self>) {
        let carrying = self.hand.read(cx).carried().is_some();
        let just_lifted = carrying && self.lifted.is_none();
        if just_lifted {
            if let Some(open) = *self.overlays.read(cx).get() {
                (self.overlays).update(cx, |overlays, cx| overlays.close(open, cx));
            }
            self.lifted = Some(Tween::start(FADE, cx));
            let hand = self.hand.clone();
            self.escapes = Some(cx.intercept_keystrokes(move |event, _, cx| {
                let escapes = event.keystroke.key == "escape";
                if escapes {
                    cx.stop_propagation();
                    hand.update(cx, |hand, cx| hand.put_back(cx));
                }
            }));
        }
        if !carrying {
            (self.lifted, self.escapes) = (None, None);
        }
        cx.notify();
    }

    /// A dialog that opens while something is carried covers every place it could go to.
    fn covered(&mut self, cx: &mut Context<Self>) {
        let covered = self.overlays.read(cx).get().is_some();
        if covered & self.lifted.is_some() {
            self.hand.update(cx, |hand, cx| hand.put_back(cx));
        }
    }

    fn on_the_page(&self, at: Point<Pixels>) -> (f32, f32) {
        let at = at - self.page.get();
        (at.x.into(), at.y.into())
    }

    /// Where the strips drew their tabs, as the layout asks it.
    fn tab_at(&self, window: &Window) -> impl Fn(u64, f32) -> Option<(u64, Frame)> {
        let page = self.page.get();
        move |shown, across| {
            let (tab, at) = self.rows.tab_at(shown, page.x + px(across), window)?;
            let over = Frame {
                x: (at.origin.x - page.x).into(),
                y: (at.origin.y - page.y).into(),
                w: at.size.width.into(),
                h: at.size.height.into(),
            };
            Some((tab, over))
        }
    }

    fn let_go(&mut self, carried: &Carried, window: &mut Window, cx: &mut Context<Self>) {
        if carried.on_its_ground {
            return;
        }
        let layout = self.desk.read(cx).get();
        let at = self.on_the_page(carried.at);
        let moving = self.moving(&carried.load, cx);
        let landing = moving.and_then(|moving| layout.landing(at, moving, &self.tab_at(window)));
        let Some(landing) = landing else {
            return;
        };
        self.cover = None;
        match &carried.load {
            Load::Own(instance) => {
                let panes = &layout.panes;
                let index = panes.iter().position(|pane| pane.instance == *instance);
                let Some(index) = index else {
                    return;
                };
                let _ = self.window.update(cx, |root, cx| {
                    root.pane_message(PaneMessage::Put(index, landing), window, cx)
                });
            }
            Load::Address(link) => {
                let key = self.key;
                self.windows.update(cx, |windows, cx| {
                    if let Some(on) = windows.net_of(key) {
                        windows.open_link_at(&on, link, landing, key, cx)
                    }
                });
            }
        }
    }

    fn moving(&self, load: &Load, cx: &App) -> Option<Moving> {
        match load {
            Load::Own(instance) => Some(Moving::Pane(*instance)),
            Load::Address(link) => {
                let least = self.windows.read(cx).opens_in_a_pane(self.key, link, cx);
                least.map(Moving::New)
            }
        }
    }

    fn place(offer: &layout::Offer, moves: bool) -> Option<Place> {
        let over = |spot: Spot| (spot.over.inset(None, margin(spot.becomes), 1.), 1., spot);
        let at_rest = |spot: Spot| {
            let side = spot.landing.side;
            let rests = spot.over.inset(side, margin(spot.becomes), REST_DEEP);
            (rests, 0., spot)
        };
        let shown = offer.landing.map(over);
        let (at, lit, spot) = shown.or_else(|| offer.nearest.map(at_rest))?;
        Some(Place {
            at,
            lit,
            moves,
            becomes: spot.becomes,
        })
    }

    fn cover_goes_to(&mut self, wanted: Option<Place>, cx: &App) {
        let at = now(cx);
        match (wanted, &mut self.cover) {
            (Some(to), None) => {
                self.cover = Some(Cover {
                    from: to,
                    to,
                    goes: Tween::start(GOES, cx),
                    fades: Tween::start(FADE, cx),
                    leaving: false,
                })
            }
            (Some(to), Some(cover)) => {
                if cover.leaving {
                    cover.leaving = false;
                    cover.fades = Tween::between(cover.fades.at(at), 1., FADE, cx);
                }
                if cover.to != to {
                    cover.from = cover.at(cover.goes.at(at));
                    cover.to = to;
                    cover.goes = Tween::start(GOES, cx);
                    if !cover.goes.motion.slides {
                        cover.fades = Tween::start(FADE, cx);
                    }
                }
            }
            (None, Some(cover)) if !cover.leaving => {
                cover.leaving = true;
                cover.fades = Tween::between(cover.fades.at(at), 0., FADE, cx);
            }
            (None, _) => {}
        }
        let gone = (self.cover.as_ref()).is_some_and(|cover| cover.leaving && cover.fades.done(at));
        if gone {
            self.cover = None;
        }
    }
}

pub(super) fn mixed(from: Hsla, to: Hsla, share: f32) -> Hsla {
    from.blend(to.opacity(share))
}

fn margin(becomes: Becomes) -> f32 {
    match becomes.is_on_a_strip() {
        true => MARGIN_ON_A_STRIP,
        false => MARGIN,
    }
}

fn framed(at: Frame) -> Div {
    (div().absolute().left(px(at.x)).top(px(at.y)))
        .w(px(at.w))
        .h(px(at.h))
}

fn drawn_place(place: Place, t: Tongue, ink: &Ink) -> Div {
    let Place {
        at,
        lit,
        moves,
        becomes,
    } = place;
    let words = match (becomes, moves) {
        (Becomes::Place | Becomes::OneOfItsRow, false) => t.says("Open it here", "여기에 열기"),
        (Becomes::Place | Becomes::OneOfItsRow, true) => t.says("Move it here", "여기로 옮기기"),
        (Becomes::Tab { .. }, false) => t.says("Open it as a tab", "탭으로 열기"),
        (Becomes::Tab { .. }, true) => t.says("Move it here as a tab", "탭으로 옮기기"),
    };
    let size = match becomes.is_on_a_strip() {
        true => 13.,
        false => 15.,
    };
    framed(at)
        .debug_selector(|| "carried/place".into())
        .bg(mixed(ink.bg, ink.ink, 0.1 + 0.06 * lit).opacity(0.84))
        .border(px(1. + lit))
        .border_color(mixed(ink.strong, ink.ink, lit))
        .flex()
        .items_center()
        .justify_center()
        .overflow_hidden()
        .child(
            sans(600, size)
                .text_color(mixed(ink.muted, ink.ink, lit))
                .child(words),
        )
}

/// A bar at the side of a pane that would take it, or a line round a strip that would.
fn mark(spot: &Spot, ink: &Ink) -> Div {
    let Some(side) = spot.landing.side else {
        let round = spot.over.inset(None, margin(spot.becomes), 1.);
        return framed(round).border_1().border_color(ink.strong);
    };
    let edge = spot.over.inset(Some(side), MARGIN, 0.);
    let (across, down) = (edge.x + edge.w / 2., edge.y + edge.h / 2.);
    let half = MARK_LONG / 2.;
    let at = match (side, side.axis()) {
        (layout::Side::Left, _) => (edge.x, down - half),
        (layout::Side::Right, _) => (edge.x + edge.w - MARK_THICK, down - half),
        (layout::Side::Top, _) => (across - half, edge.y),
        (layout::Side::Bottom, _) => (across - half, edge.y + edge.h - MARK_THICK),
    };
    let (w, h) = match side.axis() {
        Axis::Across => (MARK_THICK, MARK_LONG),
        Axis::Down => (MARK_LONG, MARK_THICK),
    };
    let bar = framed(Frame {
        x: at.0,
        y: at.1,
        w,
        h,
    });
    bar.rounded(px(2.)).bg(ink.strong)
}

/// Nothing it passes lights up or says its tip over what is carried. The view that moves it by itself
/// is not under this, since it hears the pointer.
fn nothing_under_it_is_hovered() -> Div {
    (div().absolute().top_0().left_0())
        .size_full()
        .block_mouse_except_scroll()
}

fn chip(carried: &Carried, ink: &Ink) -> impl IntoElement {
    let held = div()
        .debug_selector(|| "carried/chip".into())
        .max_w(px(CHIP_WIDE))
        .h(px(CHIP_TALL))
        .px(px(8.))
        .flex()
        .items_center()
        .gap(px(8.))
        .border_1()
        .border_color(ink.strong)
        .bg(mixed(ink.bg, ink.ink, 0.07))
        .text_color(ink.ink)
        .children(carried.glyph(px(16.)))
        .child(
            sans(400, 13.)
                .min_w_0()
                .truncate()
                .child(carried.words.clone()),
        );
    let away = point(px(CHIP_AWAY), px(CHIP_AWAY));
    anchored()
        .position(carried.at + away)
        .snap_to_window_with_margin(px(8.))
        .child(held)
}

impl Render for CarriedLayer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let carried = self.hand.read(cx).carried().cloned();
        let over_the_desk = carried.as_ref().and_then(|carried| {
            let moving = self.moving(&carried.load, cx)?;
            let at = self.on_the_page(carried.at);
            let layout = self.desk.read(cx).get();
            layout.offer(at, moving, &self.tab_at(window))
        });
        let offer = over_the_desk.filter(|offer| {
            let its_view_has_it = carried
                .as_ref()
                .is_some_and(|carried| carried.on_its_ground);
            let its_view_moves_it = its_view_has_it & offer.landing.is_some();
            !its_view_moves_it
        });
        let place = offer.as_ref().and_then(|offer| {
            let moves = match carried.as_ref()?.load {
                Load::Own(pane) => !self
                    .desk
                    .read(cx)
                    .get()
                    .is_a_tab_at(pane, offer.nearest?.landing),
                Load::Address(_) => false,
            };
            Self::place(offer, moves)
        });
        self.cover_goes_to(place, cx);
        if carried.is_none() && self.cover.is_none() {
            return div().absolute().into_any_element();
        }
        let ink = Ink::of(ducktape_host::theme::chosen(cx), *self.dark.read(cx).get());
        let t = Tongue::of(cx);
        let cover = self.cover.as_ref().map(|cover| {
            let place = cover.at(cover.goes.frame(window, cx));
            drawn_place(place, t, &ink).opacity(cover.fades.frame(window, cx))
        });
        let shown = self.lifted.map_or(0., |lifted| lifted.frame(window, cx));
        let under_the_pointer = offer.as_ref().and_then(|offer| offer.landing?.landing.at);
        let marks = offer.iter().flat_map(|offer| &offer.others);
        let marks = marks.map(|spot| {
            let elsewhere = under_the_pointer.is_some() && spot.landing.at != under_the_pointer;
            let faint = match elsewhere {
                true => 0.5,
                false => 0.9,
            };
            mark(spot, &ink).opacity(faint * shown)
        });
        let page = self.page.get();
        let page = div()
            .absolute()
            .left(page.x)
            .top(page.y)
            .right_0()
            .bottom_0()
            .children(marks)
            .children(cover);
        let chip = (carried.as_ref())
            .filter(|carried| !carried.on_its_ground)
            .map(|carried| div().opacity(shown).child(chip(carried, &ink)));
        let closed_hand = canvas(
            |_, _, _| {},
            |_, _, window, _| window.set_window_cursor_style(CursorStyle::ClosedHand),
        );
        let is_the_desks = (carried.as_ref()).is_some_and(|carried| !carried.on_its_ground);
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .child(page)
            .when(carried.is_some(), |layer| layer.child(closed_hand))
            .when(is_the_desks, |layer| {
                layer.child(nothing_under_it_is_hovered())
            })
            .children(chip)
            .into_any_element()
    }
}
