//! The sidebar's column: down the left of the Sidebar layout's console, and the whole of the control center. The
//! network's name, why its node refused the app (`refused.rs`), Search, the `sidebar` program's view in its slot, and a
//! footer: each but the slot a cached part, so the program's view waking draws none of them.

use super::{
    Bar, Chrome, ChromeFrame, HeadDrawn, NETWORK_RAIL, Observed, SIDEBAR_FOOTER_HEIGHT,
    away_in_words, drag_handle, sidebar_fitted, sidebar_width,
};
use crate::a11y::Control as _;
use crate::runtime::Seat;
use crate::shell::ink::{Ink, sans, words};
use crate::shell::{layout, theme};
use ducktape_host::locale::Words;
use ducktape_host::motion::loading_circle;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

const TURNING: f32 = 12.;

impl Chrome {
    pub(super) fn sidebar(
        &mut self,
        frame: ChromeFrame,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ink = &Ink::of(ducktape_host::theme::chosen(cx), frame.dark);
        let beside_a_desk = frame.layout == crate::shell::layouts::DrawnLayout::Sidebar;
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
                ducktape_host::locale::Tongue::of(cx)
                    .says("Networks and programs", "네트워크와 프로그램"),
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
        let t = ducktape_host::locale::Tongue::of(cx);
        let titlebar = theme::traffic_lights(window);
        div()
            .relative()
            .size_full()
            .flex()
            .items_center()
            .gap(px(8.))
            .pl(px(titlebar.unwrap_or(14.)))
            .child(
                sans(500, 13.)
                    .min_w_0()
                    .text_color(ink.ink)
                    .truncate()
                    .child(words("sidebar/network", Words::as_is(drawn.network))),
            )
            .children(away_in_words(drawn.reached_for, &ink, t).map(|words| {
                let circle = loading_circle(px(TURNING), ink.muted);
                (div().flex().flex_shrink_0().items_center().gap(px(6.)))
                    .child(circle)
                    .child(words)
            }))
            .child(drag_handle("sidebar-handle", titlebar))
            .into_any_element()
    }

    pub(super) fn sidebar_search(
        &mut self,
        dark: bool,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ink = Ink::of(ducktape_host::theme::chosen(cx), dark);
        self.search(
            super::Shows::Words,
            &ink,
            ducktape_host::locale::Tongue::of(cx),
        )
        .w_full()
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
        let t = ducktape_host::locale::Tongue::of(cx);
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
        if let Some((_, seat)) = &self.slot_seat {
            (seat.entity()).update(cx, |seat, cx| seat.set_keys_free(keys_free, cx));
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
        let this = cx.entity();
        let follow = canvas(
            |_, _, _| {},
            move |_, _, window, _| {
                crate::shell::pane_drag::follow_pointer(
                    this,
                    window,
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
                                let width = sidebar_width(prefs.read(cx).get(), window);
                                prefs.update(cx, |prefs, cx| prefs.set_sidebar_width(width, cx));
                            }
                        }
                    },
                )
            },
        )
        .absolute()
        .size_0();
        div()
            .id("sidebar-grip")
            .absolute()
            .top_0()
            .bottom_0()
            .right_0()
            .w(px(layout::GRAB))
            .cursor(CursorStyle::ResizeLeftRight)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    let start = sidebar_width(this.prefs.read(cx).get(), window);
                    this.sidebar_held = Some((event.position.x.into(), start));
                }),
            )
            .child(follow)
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
