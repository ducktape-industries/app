//! A view's op waiting on the person's yes (`runtime::consent`): the
//! front of the queue, in the dialog "Add a device…" asks its yes with.

use super::super::super::ink::*;
use super::{OverlayLayer, dialog_fit, scrim};
use crate::a11y::Control as _;
use crate::a11y::Named as _;
use crate::runtime::consent;
use crate::shell::entities::Overlay;
use gpui_kit::*;

/// The card's usual height, a few lines of description in it: where it
/// hangs in a short window (`dialog_fit`).
const TALL: f32 = 360.;

pub(super) const SIZE: (f32, f32) = (440., TALL);

impl OverlayLayer {
    /// The card for ask `ask`: its title (a change to the person's account
    /// or to the network), what the view asks, the thing it names on a
    /// line of its own (a key's fingerprint, an agent's number) or the
    /// target program's description of the op in a box, Approve and
    /// Cancel: the pieces of `approve`'s second screen, with these
    /// words. Approve lets the op go on to be signed; Cancel, or the dialog
    /// closed any other way (`Windows`), refuses it. The card is the ask's
    /// own (its id is in the dialog's): it shows no other ask's words, and
    /// a press that began on another card is not one on it. In a short
    /// window the description scrolls and Approve stays on screen.
    pub(super) fn consent(&self, ask: u64, window: &Window, cx: &App) -> AnyElement {
        let ink = Ink::of(
            ducktape_host::theme::chosen(cx),
            self.prefs.read(cx).get().dark(),
        );
        let Some((_, words)) = consent::front().filter(|(front, _)| *front == ask) else {
            return div().into_any_element();
        };
        let overlays = self.overlays.entity().clone();
        let answer = move |yes: bool, cx: &mut App| {
            consent::answer(ask, yes);
            let front = consent::front().map(|(id, _)| id);
            overlays.update(cx, |overlays, cx| overlays.follow_consent(front, cx));
        };
        let approved = {
            let answer = answer.clone();
            move |cx: &mut App| answer(true, cx)
        };
        if ducktape_host::contract::os().facts().touch_first {
            return self.consent_sheet(ask, words, approved, answer, window, cx);
        }
        let approve = button_on(
            "consent-approve",
            "Approve",
            Kind::Primary,
            move |click, cx| {
                if consent::counts(click) {
                    approved(cx)
                }
            },
            false,
            &ink,
        );
        let cancel = link_running(
            "consent-cancel",
            "Cancel",
            move |cx| answer(false, cx),
            false,
            &ink,
        );
        let said = SharedString::from(words.said);
        let id = words.id;
        let instruction = crate::a11y::inspected(sans(400, 13.).id("consent-instruction"), || {
            crate::a11y::Native {
                role: Some(Role::Label),
                label: Some(said.clone()),
                ..Default::default()
            }
        })
        .role_named_by_id(Role::Label)
        .aria_value(said.clone())
        .line_height(px(13. * 1.55))
        .text_color(ink.muted)
        .child(
            StyledText::new(said)
                .with_highlights(id.clone().map(|id| (id, HighlightStyle::default())))
                .with_font_family_overrides(
                    id.map(|id| (id, SharedString::from(crate::shell::theme::FAMILY_MONO))),
                ),
        );
        let described = words.described;
        let shown = words.shown.map(|shown| {
            let label = mono(400, if described { 12. } else { 28. })
                .id("consent-shown")
                .control(Role::Label, shown.clone());
            let label = match described {
                true => label
                    .line_height(px(12. * 1.5))
                    .py(px(8.))
                    .px(px(10.))
                    .bg(ink.surface)
                    .border_1()
                    .border_color(ink.line),
                false => label,
            };
            div()
                .id("consent-shown-scroll")
                .min_h_0()
                .overflow_y_scroll()
                .child(crate::a11y::whole(label.child(shown)))
        });
        let title = words.title;
        let focus = self.card.clone();
        let inset = self.inset(window, cx);
        let (top, tall) = dialog_fit(f32::from(window.viewport_size().height), inset, TALL, 84.);
        scrim(
            format!("consent-{ask}"),
            Role::Dialog,
            title,
            Overlay::Consent(ask),
            self.overlays.entity(),
            &self.modal,
            inset,
            &ink,
            |card| {
                let card = card.track_focus(&focus);
                let card = match inset.alone {
                    true => card.size_full(),
                    false => card
                        .mt(px(top))
                        .max_h(px(tall))
                        .w(px(SIZE.0))
                        .max_w_full()
                        .self_start(),
                };
                card.gap(px(18.))
                    .p(px(24.))
                    .child(tag("consent-title", title, &ink))
                    .child(instruction)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .min_h_0()
                            .gap(px(16.))
                            .children(shown)
                            .child(div().flex().child(approve)),
                    )
                    .child(cancel)
                    .into_any_element()
            },
        )
    }

    /// The card under touch: the phone's confirm sheet (mobile
    /// `src/kit/Confirm.tsx`, board 96), docked to the bottom over the
    /// Expo scrim with the Expo sheet's handle: the ask's title as an
    /// eyebrow, "<verb>: <target>", the op's facts, what it takes away,
    /// Cancel and the verb (in danger for one that takes something away),
    /// and the caption on who signs; every size the phone's own. A press on
    /// the scrim closes it, as Cancel does.
    fn consent_sheet(
        &self,
        ask: u64,
        asked: consent::Words,
        approved: impl Fn(&mut App) + 'static,
        answer: impl Fn(bool, &mut App) + 'static,
        window: &Window,
        cx: &App,
    ) -> AnyElement {
        use gpui_kit::component::FocusTrapElement as _;
        let dark = self.prefs.read(cx).get().dark();
        let palette = ducktape_host::theme::chosen(cx).palette(dark);
        let color = ducktape_host::theme::hsla;
        let title = asked.title;
        let body = consent::sheet(asked, palette, approved, answer);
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
        let room = f32::from(window.viewport_size().height) - inset.top;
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
        let overlays = self.overlays.entity().clone();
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
