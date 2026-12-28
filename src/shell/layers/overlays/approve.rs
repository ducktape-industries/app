//! "Add a device…": approving another device onto the account.

use super::super::super::entities::Account;
use super::super::super::ink::{self, *};
use super::super::fields::TextField;
use super::{OverlayLayer, dialog_fit, scrim};
use crate::a11y::Control as _;
use crate::shell::entities::{DialogShown, Overlay};
use ducktape_host::session::Approving;
use gpui_kit::*;
use noded_client::join::said;

const TALL: f32 = 300.;

impl OverlayLayer {
    pub(super) fn approve(&self, window: &mut Window, cx: &App) -> AnyElement {
        let t = ducktape_host::locale::Tongue::of(cx).asking();
        let entity = self.account.clone();
        let Some(DialogShown::Approve(account)) = self.states(cx).map(|states| states.shown) else {
            return div().into_any_element();
        };
        let ink = Ink::of(ducktape_host::theme::chosen(cx), self.dark(cx));
        let failed = (account.approve.why()).map(|why| said(why).said(t));
        let error = failed
            .clone()
            .map(|error| alert("approve-error", error, &ink));
        let print = |fingerprint: &String| {
            crate::a11y::whole(
                mono(400, 28.)
                    .id("approve-fingerprint")
                    .control(
                        Role::Label,
                        ducktape_host::locale::Words::as_is(fingerprint.clone()),
                    )
                    .child(fingerprint.clone()),
            )
        };
        let done = matches!(account.approve, Approving::Sent(_));
        let cancel = {
            let overlays = self.overlays.clone();
            button(
                "approve-cancel",
                match done {
                    true => say!(t, close),
                    false => say!(t, cancel),
                },
                Kind::Secondary,
                move |cx| overlays.update(cx, |overlays, cx| overlays.close(Overlay::Approve, cx)),
                false,
                &ink,
            )
        };
        let (said, fields, act) = match &account.approve {
            Approving::Code(_) => {
                let code = self.approve_code.input(
                    "approve-code",
                    TextField {
                        label: say!(t, code),
                        hint: None,
                        private: false,
                        error: failed,
                        size: 15.,
                    },
                    cx,
                );
                let focused = self.approve_code.focused(window, cx);
                (
                    say!(t, on_new_device_choose_add),
                    div().flex().flex_col().gap(px(16.)).child(field(
                        "approve-code-label",
                        say!(t, code),
                        field_box(code, focused, false, 44., &ink)
                            .font_family(super::super::super::theme::FAMILY_MONO)
                            .into_any_element(),
                        error,
                        &ink,
                    )),
                    button(
                        "approve-find",
                        say!(t, next),
                        Kind::Primary,
                        {
                            let code = self.approve_code.state.clone();
                            move |cx| {
                                let code = code.read(cx).value().to_string();
                                entity.update(cx, |account, cx| account.approve_find(code, cx))
                            }
                        },
                        Press::busy(account.busy),
                        &ink,
                    ),
                )
            }
            Approving::Found(fingerprint, _) => (
                say!(t, approve_only_if_new_device),
                div()
                    .flex()
                    .flex_col()
                    .gap(px(16.))
                    .child(print(fingerprint))
                    .children(error),
                button(
                    "approve-confirm",
                    say!(t, approve),
                    Kind::Primary,
                    move |cx| entity.update(cx, Account::approve_confirm),
                    Press::busy(account.busy),
                    &ink,
                ),
            ),
            Approving::Sent(fingerprint) => (
                say!(t, approved_new_device_joins_by),
                div()
                    .flex()
                    .flex_col()
                    .gap(px(16.))
                    .child(print(fingerprint))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .py(px(12.))
                            .border_t_1()
                            .border_b_1()
                            .border_color(ink.line)
                            .child(sans(500, 15.).child(ink::words(
                                "approve-waiting",
                                say!(t, waiting_for_new_device),
                            )))
                            .child(ink::spinner("approve-waiting-spinner", ink.ink)),
                    ),
                button(
                    "approve-again",
                    say!(t, type_code_again),
                    Kind::Secondary,
                    move |cx| entity.update(cx, Account::approve_again),
                    false,
                    &ink,
                ),
            ),
        };
        let inset = self.inset(window, cx);
        let (top, tall) = dialog_fit(self.room(window).1, inset, TALL, 84.);
        scrim(
            "approve",
            Role::Dialog,
            say!(t, add_device),
            Overlay::Approve,
            &self.overlays,
            &self.modal,
            inset,
            &ink,
            |card| {
                let card = match inset.alone {
                    true => card.size_full(),
                    false => (card.mt(px(top)).max_h(px(tall)))
                        .w(px(440.))
                        .max_w_full()
                        .self_start(),
                };
                let body = crate::a11y::scrolls(
                    div()
                        .id("approve/body")
                        .min_h_0()
                        .flex()
                        .flex_col()
                        .overflow_y_scroll(),
                    Role::Group,
                    say!(t, add_device),
                    ink.ink,
                );
                let body = body
                    .gap(px(18.))
                    .p(px(24.))
                    .child(
                        sans(600, 16.)
                            .flex_shrink_0()
                            .child(ink::words("approve-title", say!(t, add_device))),
                    )
                    .child(div().flex_shrink_0().child(ink::note(
                        "approve-instruction",
                        said,
                        ink.muted,
                    )))
                    .child(fields.flex_shrink_0())
                    .child(
                        div()
                            .flex_shrink_0()
                            .flex()
                            .flex_wrap()
                            .justify_end()
                            .gap(px(8.))
                            .child(cancel)
                            .child(act),
                    );
                card.child(body).into_any_element()
            },
        )
    }
}
