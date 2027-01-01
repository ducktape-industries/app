//! A view's op waiting on the person's yes (`runtime::consent`): the ask
//! this window shows (`Windows::sync_consent`), in a dialog, or under touch in a sheet.

use super::super::super::ink::*;
use super::{OverlayLayer, dialog_fit, scrim};
use crate::a11y::Control as _;
use crate::runtime::consent;
use crate::shell::entities::Overlay;
use gpui_kit::*;

/// The card's usual height: where it hangs in a short window (`dialog_fit`).
const TALL: f32 = 340.;

pub(super) const SIZE: (f32, f32) = (440., TALL);

impl OverlayLayer {
    pub(super) fn question(&self, known_as: impl Into<ElementId>, cx: &App) -> consent::Question {
        consent::Question {
            known_as: known_as.into(),
            is_in_sight: !self.drawn.read(cx).get().question_may_be_covered,
        }
    }

    pub(super) fn once_in_sight<F: Fn(&mut App)>(&self, approved: F) -> impl Fn(&mut App) + use<F> {
        let (windows, key) = (self.app.windows.clone(), self.key);
        move |cx| match windows.read(cx).another_may_cover(key, cx) {
            true => windows.update(cx, |windows, cx| windows.bring_in_sight(key, cx)),
            false => approved(cx),
        }
    }

    /// The card for ask `ask`. Confirm lets the op go on to be signed; Cancel, or the dialog
    /// closed any other way (`Windows`), refuses it. The card is the ask's
    /// own (its id is in the dialog's): it shows no other ask's words, and
    /// a press that began on another card is not one on it. In a short
    /// window the words scroll and Confirm stays on screen.
    pub(super) fn consent(&self, ask: u64, window: &Window, cx: &App) -> AnyElement {
        let t = ducktape_host::locale::Tongue::of(cx);
        let dark = self.dark(cx);
        let Some(words) = consent::words_of(ask) else {
            return div().into_any_element();
        };
        let title = words.said(t).head.clone();
        let windows = self.app.windows.clone();
        let answer = move |answer: consent::Answer, cx: &mut App| {
            consent::answer(ask, answer);
            windows.update(cx, |windows, cx| windows.sync_consent(cx));
        };
        let approved = {
            let answer = answer.clone();
            self.once_in_sight(move |cx: &mut App| answer(consent::Answer::Yes, cx))
        };
        let theme = ducktape_host::theme::chosen(cx);
        let touch = ducktape_host::contract::os().facts().touch_first;
        let letters = ducktape_host::session::text_scale(None, cx).unwrap_or(1.);
        let hand = match touch {
            true => consent::Hand::Finger { letters },
            false => consent::Hand::Pointer,
        };
        let question = self.question(("consent-card", ask), cx);
        let palette = theme.palette(dark);
        let body = consent::card(question, &words, hand, palette, t, approved, answer);
        if touch {
            return self.consent_sheet(ask, title, body, window, cx);
        }
        let ink = Ink::of(theme, dark);
        let focus = self.card.clone();
        let inset = self.inset(window, cx);
        let (top, tall) = dialog_fit(self.room(window).1, inset, TALL, 84.);
        scrim(
            format!("consent-{ask}"),
            Role::Dialog,
            title,
            Overlay::Consent(ask),
            &self.overlays,
            &self.modal,
            inset,
            &ink,
            |card| {
                let card = card.track_focus(&focus);
                match inset.alone {
                    true => card.size_full().child(body.size_full()),
                    false => card
                        .mt(px(top))
                        .max_h(px(tall))
                        .w(px(SIZE.0))
                        .max_w_full()
                        .self_start()
                        .child(body),
                }
                .into_any_element()
            },
        )
    }

    /// The card under touch, docked to the bottom over the
    /// Expo scrim with the Expo sheet's handle. A press on
    /// the scrim closes it, as Cancel does.
    fn consent_sheet(
        &self,
        ask: u64,
        title: ducktape_host::locale::Words,
        body: Stateful<Div>,
        window: &Window,
        cx: &App,
    ) -> AnyElement {
        use gpui_kit::component::FocusTrapElement as _;
        let dark = self.dark(cx);
        let palette = ducktape_host::theme::chosen(cx).palette(dark);
        let color = ducktape_host::theme::hsla;
        let handle = div()
            .flex_none()
            .h(px(20.))
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .w(px(32.))
                    .h(px(4.))
                    .rounded(px(2.))
                    .bg(color(palette.border_strong)),
            );
        let inset = self.inset(window, cx);
        let room = self.room(window).1 - inset.top;
        let panel = div()
            .id(SharedString::from(format!("consent-{ask}")))
            .control(Role::Dialog, title)
            .track_focus(&self.card)
            .occlude()
            .flex()
            .flex_col()
            .w_full()
            .max_h(px(room))
            .bg(color(palette.background))
            .text_color(color(palette.foreground))
            .border_t_1()
            .border_color(color(palette.border_strong))
            .child(handle)
            .child(body);
        let backdrop_id = SharedString::from(format!("consent-{ask}-backdrop"));
        let overlays = self.overlays.clone();
        div()
            .id(backdrop_id.clone())
            .absolute()
            .top(px(inset.top))
            .left(px(inset.left))
            .right_0()
            .bottom_0()
            .occlude()
            .bg(gpui_kit::black().opacity(if dark { 0.55 } else { 0.4 }))
            .flex()
            .flex_col()
            .justify_end()
            .on_click(move |_, _, cx| {
                overlays.update(cx, |overlays, cx| overlays.close(Overlay::Consent(ask), cx));
            })
            .child(crate::a11y::modal(panel))
            .focus_trap(backdrop_id, &self.modal)
            .into_any_element()
    }
}
