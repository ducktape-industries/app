//! A fresh view over the desk. The frame, identity, dismissal and keys belong to the window.

use super::super::super::ink::{Ink, label};
use super::super::panes::fitted_seat_element;
use super::{DIALOG_EDGE, OverlayLayer, card_edge, scrim};
use crate::a11y::Control as _;
use crate::shell::entities::{DialogShown, Overlay};
use ducktape_host::locale::Tongue;
use gpui_kit::*;

pub(super) const SIZE: (f32, f32) = (420., 560.);
const HEADER: f32 = 44.;

impl OverlayLayer {
    pub(super) fn card_keys_follow(&mut self, cx: &mut Context<Self>) {
        let shown = match self
            .drawn
            .read(cx)
            .get()
            .states
            .as_ref()
            .map(|states| &states.shown)
        {
            Some(DialogShown::Card(_, Some(view))) => Some(view.seat.clone()),
            _ => None,
        };
        if self.link_seat == shown {
            return;
        }
        if let Some(old) = self.link_seat.take() {
            old.update(cx, |seat, cx| seat.set_keys_free(false, cx));
        }
        if let Some(seat) = &shown {
            let home = Some(self.modal.clone().into());
            seat.update(cx, |seat, cx| seat.set_keys_free_in(home, true, cx));
        }
        self.link_seat = shown;
    }

    pub(super) fn link_card(&self, id: u64, window: &Window, cx: &App) -> AnyElement {
        let Some(hosted) = self.overlays.read(cx).card().filter(|it| it.instance == id) else {
            return div().into_any_element();
        };
        let Some(DialogShown::Card(names, drawn)) = self.states(cx).map(|states| states.shown)
        else {
            return div().into_any_element();
        };
        let name = names.title();
        let overlay = Overlay::Card(id);
        let inset = self.inset(window, cx);
        let (wide, high) = self.room(window);
        let edge = 2. * card_edge(overlay, inset.alone);
        let margin = if inset.alone { 0. } else { 2. * DIALOG_EDGE };
        let width = (wide - inset.left - margin).clamp(0., SIZE.0);
        let room = (high - inset.top - margin - edge - HEADER).max(0.);
        let body = ((width - edge).max(0.), room);
        if hosted.body != Some(body) {
            let overlays = self.overlays.clone();
            window.on_next_frame(move |_, cx| {
                overlays.update(cx, |it, cx| it.measure_card(id, body, cx))
            });
        }
        let ink = Ink::of(ducktape_host::theme::chosen(cx), self.dark(cx));
        let overlays = self.overlays.clone();
        let surface = ink.surface;
        let close = crate::a11y::keyboard(
            div()
                .id(("link-close", id))
                .control(Role::Button, say!(Tongue::of(cx), close))
                .size(px(36.))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .text_color(ink.muted)
                .hover(move |style| style.bg(surface))
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    overlays.update(cx, |it, cx| it.close(overlay, cx));
                })
                .child(gpui_kit::component::Icon::new(gpui_kit::assets::IconName::X).size(px(16.))),
            ink.ink,
        );
        let head = div()
            .flex_none()
            .h(px(HEADER))
            .pl(px(16.))
            .pr(px(4.))
            .flex()
            .items_center()
            .border_b_1()
            .border_color(ink.line)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(label("link-owner", names.program, &ink).truncate())
                    .child(
                        label("link-network", names.network, &ink)
                            .text_color(ink.muted)
                            .truncate(),
                    ),
            )
            .child(close);
        let view = drawn.map(|drawn| fitted_seat_element(&drawn.seat, cx));
        let content = div()
            .id(("link-body", id))
            .min_h(px(184_f32.min(room)))
            .max_h(px(room))
            .overflow_y_scroll()
            .children(view);
        scrim(
            format!("link-card-{id}"),
            Role::Dialog,
            name,
            overlay,
            &self.overlays,
            &self.modal,
            inset,
            &ink,
            |card| {
                card.w(px(width))
                    .max_w_full()
                    .self_center()
                    .overflow_hidden()
                    .child(head)
                    .child(content)
                    .into_any_element()
            },
        )
    }
}
