//! The sidebar's column: down the left of the Sidebar layout's console, and the whole of the control center. The
//! network's name, why its node is away or refused the app (`refused.rs`), Search, the `sidebar` program's view in its
//! slot, and a footer: each but the slot a cached part, so the program's view waking draws none of them.

use super::{
    Bar, Chrome, ChromeFrame, HeadDrawn, NETWORK_RAIL, Observed, Overlay, Popover,
    SIDEBAR_FOOTER_HEIGHT, away_in_words, item, sidebar_fitted, sidebar_width,
};
use crate::a11y::Control as _;
use crate::runtime::Seat;
use crate::shell::ink::{self, BODY, Ink, sans};
use crate::shell::{layout, theme};
use ducktape_host::locale::{Tongue, Words};
use ducktape_host::motion::loading_circle;
use ducktape_host::session::{Link, Silence};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

const TURNING: f32 = 12.;
/// The room the network's name has around it as a button, so that its letters stand where a word alone would.
const NAME_INSET: f32 = 8.;
const NAME_TALL: f32 = 26.;
/// What the longest name leaves of a head that is the window's title bar, to move the window by.
const HOLD: f32 = 40.;

/// Why `network`'s node does not answer, over the rows and across them, once that is known.
fn why_it_is_away(network: &str, silence: &Silence, ink: &Ink, t: Tongue) -> Option<Stateful<Div>> {
    let said = silence.caption_in_full(network, t)?;
    let why = silence.why(network, t)?;
    let row = away_in_words(Some(said), ink, t).id("sidebar/away");
    let row = row.px(px(14.)).py(px(8.)).flex_shrink_0();
    Some(row.aria_description(why.clone()).tooltip(ink::tip(why)))
}

impl Chrome {
    pub(super) fn sidebar(
        &mut self,
        frame: ChromeFrame,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ink = &Ink::of(ducktape_host::theme::chosen(cx), frame.dark);
        let beside_a_desk = frame.layout == crate::shell::layouts::DrawnLayout::Sidebar;
        let silent = (frame.silence.as_ref())
            .and_then(|(network, silence)| why_it_is_away(network, silence, ink, Tongue::of(cx)));
        let room = self.refused_room(ink, window, cx);
        let (down, taken) = room
            .as_ref()
            .map_or((0., 0.), |room| (room.down, room.taken));
        let row = |height| {
            StyleRefinement::default()
                .w_full()
                .h(px(height))
                .flex_shrink_0()
        };
        div()
            .id("sidebar")
            .control(
                Role::Navigation,
                say!(Tongue::of(cx), networks_and_programs),
            )
            .size_full()
            .flex()
            .flex_col()
            .when(beside_a_desk, |column| {
                column.border_r_1().border_color(ink.line)
            })
            .bg(ink.bg)
            .child(AnyView::from(self.head.clone()).cached(row(super::BAR)))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .child(
                        AnyView::from(self.networks.clone()).cached(
                            StyleRefinement::default()
                                .w(px(NETWORK_RAIL))
                                .h_full()
                                .flex_shrink_0(),
                        ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .children(silent)
                            .child(
                                div().flex_1().min_h_0().relative().overflow_hidden().child(
                                    div()
                                        .absolute()
                                        .left_0()
                                        .right_0()
                                        .top(px(down))
                                        .bottom(px(taken - down))
                                        .flex()
                                        .flex_col()
                                        .child(
                                            AnyView::from(self.find.clone())
                                                .cached(row(super::BAR)),
                                        )
                                        .child(div().h(px(1.)).flex_shrink_0().bg(ink.line))
                                        .child(self.slot(frame.hosted, cx)),
                                ),
                            )
                            .child(
                                AnyView::from(self.tools.clone())
                                    .cached(row(SIDEBAR_FOOTER_HEIGHT)),
                            ),
                    ),
            )
            .children(room.map(|room| room.card))
            .children(beside_a_desk.then(|| self.sidebar_grip(cx)))
            .into_any_element()
    }

    pub(super) fn sidebar_head(
        &mut self,
        drawn: HeadDrawn,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ink = Ink::of(ducktape_host::theme::chosen(cx), drawn.dark);
        let t = Tongue::of(cx);
        let lights = theme::traffic_lights(window);
        div()
            .relative()
            .size_full()
            .flex()
            .items_center()
            .gap(px(8.))
            .pl(px(lights.unwrap_or(14.) - NAME_INSET))
            .when(lights.is_some(), |head| head.pr(px(HOLD)))
            .child(self.name(&drawn, &ink, window, cx))
            .children(drawn.away.map(|link| {
                let circle = loading_circle(px(TURNING), ink.muted);
                let said = match &link {
                    Link::Down(down) => Some(away_in_words(Some(down.state(t)), &ink, t)),
                    Link::Away(Silence::Unexplained) => Some(away_in_words(None, &ink, t)),
                    _ => None,
                };
                (div().flex().flex_shrink_0().items_center().gap(px(6.)))
                    .child(circle)
                    .children(said)
            }))
            .into_any_element()
    }

    /// The network's name, and what leads there under it while it is pressed.
    fn name(&self, drawn: &HeadDrawn, ink: &Ink, window: &Window, cx: &mut Context<Self>) -> Div {
        let (t, open) = (Tongue::of(cx), drawn.open.is_some());
        let network = Words::as_is(drawn.network.clone());
        let button = item(
            "sidebar/network",
            say!(t, network_network, network = drawn.network),
            open,
            Some(accesskit::HasPopup::Dialog),
            self.toggle(Overlay::Menu(Popover::LeadsIn)),
            ink,
        )
        .aria_expanded(open)
        .h(px(NAME_TALL))
        .px(px(NAME_INSET))
        .gap(px(6.))
        .flex_shrink(1.)
        .min_w_0()
        .child(sans(500, BODY).min_w_0().truncate().child(network))
        .child(ink::icon("icons/chevron-down.svg", ink.muted).size(px(12.)));
        let card = (drawn.open.as_ref()).map(|shown| self.leads_in_card(shown, ink, window, cx));
        div()
            .relative()
            .min_w_0()
            .flex()
            .items_center()
            .child(button)
            .children(card)
    }

    pub(super) fn sidebar_search(
        &mut self,
        dark: bool,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ink = Ink::of(ducktape_host::theme::chosen(cx), dark);
        (self.search(super::Shows::Words, &ink, cx).w_full())
            .px(px(14.))
            .justify_between()
            .into_any_element()
    }

    pub(super) fn sidebar_foot(
        &mut self,
        bar: Bar,
        ink: &Ink,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = Tongue::of(cx);
        let foot = |(button, menu): (Stateful<Div>, Option<AnyElement>)| {
            Self::footed(button.h_full().px(px(8.)), menu)
        };
        div()
            .size_full()
            .flex()
            .items_center()
            .pl(px(6.))
            .pr(px(4.))
            .border_t_1()
            .border_color(ink.line)
            .children(self.menu_backdrop(&bar, window, cx))
            .child(foot(self.bell(&bar, ink, window, cx)))
            .child(foot(self.node(&bar, None, ink, window, cx)))
            .child(match self.who(&bar, false, ink, window, cx) {
                Some((who, menu)) => foot((who.flex_1().min_w_0().overflow_hidden(), menu))
                    .flex_1()
                    .min_w_0(),
                None => div().flex_1().min_w_0(),
            })
            .child(self.gear(ink, t).h_full())
            .into_any_element()
    }

    /// The seat in the slot is drawn by the column itself, so the column is drawn as the seat moves.
    pub(super) fn slot_follows(&mut self, cx: &mut Context<Self>) {
        let hosted = self.frame.read(cx).get().hosted.clone();
        let seated = hosted.and_then(|(instance, seat)| Some((instance, seat?)));
        let followed = self.slot_seat.as_ref().map(|(instance, _)| *instance);
        if followed == seated.as_ref().map(|(instance, _)| *instance) {
            return;
        }
        self.slot_seat = seated.map(|(instance, seat)| (instance, Observed::new(&seat, cx)));
        self.slot_keys_follow(cx);
    }

    /// The person's keys came into the slot, or left it.
    pub(super) fn slot_met(&mut self, has_the_keys: bool, cx: &mut Context<Self>) {
        self.slot_has_the_keys = has_the_keys;
        self.slot_keys_follow(cx);
    }

    /// The slot's view moves the keys only while they are in it (`Seat::keys_free`), as a page does:
    /// asked from anywhere else, it would take them out of what the person writes in a pane.
    pub(super) fn slot_keys_follow(&self, cx: &mut Context<Self>) {
        let is_uncovered = self.overlays.read(cx).get().is_none();
        let keys_free = self.slot_has_the_keys && is_uncovered;
        let home = is_uncovered.then(|| self.slot_keys.clone().into());
        if let Some((_, seat)) = &self.slot_seat {
            (seat.entity()).update(cx, |seat, cx| seat.set_keys_free_in(home, keys_free, cx));
        }
    }

    fn slot(
        &self,
        hosted: Option<(u64, Option<Entity<Seat>>)>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let column = div()
            .id("sidebar-slot")
            .debug_selector(|| "sidebar-slot".to_owned())
            .flex_1()
            .min_h_0()
            .w_full()
            .relative()
            .overflow_hidden();
        let Some((_, seat)) = hosted else {
            return column;
        };
        let sidebar = self.sidebar.clone();
        let measure = canvas(
            move |bounds, window, cx| {
                let body = (f32::from(bounds.size.width), f32::from(bounds.size.height));
                let moved = sidebar
                    .read(cx)
                    .hosted()
                    .is_some_and(|hosted| hosted.body != Some(body));
                if moved {
                    window.on_next_frame(move |_, cx| {
                        sidebar.update(cx, |slot, cx| slot.measured(body, cx))
                    });
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_full();
        let drawn = seat.map(|seat| {
            let drawn = super::super::panes::seat_element(&seat, cx);
            ducktape_host::render::on_the_way(self.slot_keys.clone(), drawn)
        });
        column.child(measure).children(drawn)
    }

    fn sidebar_grip(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let cursor = CursorStyle::ResizeLeftRight;
        let grip = crate::shell::pane_drag::grip(
            cx.entity(),
            self.sidebar_held.map(|_| cursor),
            |this: &mut Chrome, to, window, cx| {
                let Some((from, start)) = this.sidebar_held else {
                    return;
                };
                let prefs = this.prefs.clone();
                match to {
                    Some((x, _)) => {
                        let room = f32::from(window.viewport_size().width);
                        let width = dragged(start, x - from, room);
                        prefs.update(cx, |prefs, cx| prefs.drag_sidebar_width(width, cx));
                    }
                    None => {
                        this.sidebar_held = None;
                        cx.notify();
                        let width = sidebar_width(prefs.read(cx).get(), window);
                        prefs.update(cx, |prefs, cx| prefs.set_sidebar_width(width, cx));
                    }
                }
            },
        );
        div()
            .id("sidebar-grip")
            .absolute()
            .top_0()
            .bottom_0()
            .right_0()
            .w(px(layout::GRAB))
            .block_mouse_except_scroll()
            .cursor(cursor)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    let start = sidebar_width(this.prefs.read(cx).get(), window);
                    this.sidebar_held = Some((event.position.x.into(), start));
                    cx.notify();
                }),
            )
            .child(grip)
    }
}

fn dragged(start: f32, by: f32, room: f32) -> f32 {
    sidebar_fitted(start + by, room)
}

#[cfg(test)]
mod grip_tests {
    use super::super::{NETWORK_RAIL, SIDEBAR};
    use super::{dragged, layout, sidebar_fitted};

    #[test]
    fn a_kept_width_gives_way_to_a_narrower_window() {
        let room = NETWORK_RAIL + SIDEBAR + layout::MIN_WIDTH + 200.;
        assert_eq!(sidebar_fitted(1500., room), SIDEBAR + 200.);
        assert_eq!(sidebar_fitted(1500., SIDEBAR), SIDEBAR);
        assert_eq!(sidebar_fitted(SIDEBAR + 50., room), SIDEBAR + 50.);
    }

    #[test]
    fn a_dragged_sidebar_stays_between_its_own_width_and_the_desks_least() {
        let room = NETWORK_RAIL + SIDEBAR + layout::MIN_WIDTH + 200.;
        assert_eq!(dragged(SIDEBAR, 80., room), SIDEBAR + 80.);
        assert_eq!(dragged(SIDEBAR + 80., -500., room), SIDEBAR);
        assert_eq!(dragged(SIDEBAR, 5000., room), SIDEBAR + 200.);
        assert_eq!(dragged(SIDEBAR, 80., SIDEBAR), SIDEBAR);
    }
}
