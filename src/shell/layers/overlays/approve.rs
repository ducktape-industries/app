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
        let t = ducktape_host::locale::Tongue::of(cx);
        let entity = self.account.clone();
        let Some(DialogShown::Approve(account)) = self.states(cx).map(|states| states.shown) else {
            return div().into_any_element();
        };
        let ink = Ink::of(ducktape_host::theme::chosen(cx), self.dark(cx));
        let failed = (account.approve.why()).map(|why| said(why).of(t).clone());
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
                    true => t.says("Close", "닫기"),
                    false => t.says("Cancel", "취소"),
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
                        label: t.says("Code", "코드"),
                        hint: None,
                        private: false,
                        error: failed,
                        size: 15.,
                    },
                    cx,
                );
                let focused = self.approve_code.focused(window, cx);
                (
                    t.says(
                        "On the new device, choose \"Add this device from another device\". Type the code it shows.",
                        "새 기기에서 \"다른 기기에서 이 기기 추가\"를 고르고, 거기 나온 코드를 입력하세요.",
                    ),
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(16.))
                        .child(field(
                            "approve-code-label",
                            t.says("Code", "코드"),
                            field_box(code, focused, false, 44., &ink)
                                .font_family(super::super::super::theme::FAMILY_MONO)
                                .into_any_element(),
                            error,
                            &ink,
                        )),
                    button(
                        "approve-find",
                        t.says("Next", "다음"),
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
                t.says(
                    "Approve only if the new device shows these same characters. It can then write as your account.",
                    "새 기기에 똑같은 글자가 보일 때만 승인하세요. 승인하면 그 기기가 내 계정으로 쓸 수 있습니다.",
                ),
                div()
                    .flex()
                    .flex_col()
                    .gap(px(16.))
                    .child(print(fingerprint))
                    .children(error),
                button(
                    "approve-confirm",
                    t.says("Approve", "승인"),
                    Kind::Primary,
                    move |cx| entity.update(cx, Account::approve_confirm),
                    Press::busy(account.busy),
                    &ink,
                ),
            ),
            Approving::Sent(fingerprint) => (
                t.says(
                    "Approved. The new device joins by itself. If it says the code does not match, type the code again.",
                    "승인했습니다. 새 기기는 저절로 들어옵니다. 새 기기에 코드가 맞지 않는다고 나오면 코드를 다시 입력하세요.",
                ),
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
                                t.says("Waiting for the new device", "새 기기를 기다리는 중"),
                            )))
                            .child(ink::spinner("approve-waiting-spinner", ink.ink)),
                    ),
                button(
                    "approve-again",
                    t.says("Type the code again", "코드 다시 입력"),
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
            t.says("Add a device", "기기 추가"),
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
                    t.says("Add a device", "기기 추가"),
                    ink.ink,
                );
                let body = body
                    .gap(px(18.))
                    .p(px(24.))
                    .child(sans(600, 16.).flex_shrink_0().child(ink::words(
                        "approve-title",
                        t.says("Add a device", "기기 추가"),
                    )))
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
