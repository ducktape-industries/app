//! "Add a device…": approving another device onto the account.

use super::super::super::entities::Account;
use super::super::super::ink::{self, *};
use super::super::fields::TextField;
use super::{OverlayLayer, scrim};
use crate::a11y::Control as _;
use crate::shell::entities::{DialogShown, Overlay};
use gpui_kit::*;

impl OverlayLayer {
    pub(super) fn approve(&self, window: &mut Window, cx: &App) -> AnyElement {
        let t = ducktape_host::locale::Tongue::of(cx);
        let entity = self.account.clone();
        let Some(DialogShown::Approve(account)) = self.states(cx).map(|states| states.shown) else {
            return div().into_any_element();
        };
        let ink = Ink::of(ducktape_host::theme::chosen(cx), self.dark(cx));
        let failed = (!account.error.is_empty()).then(|| account.error.of(t).clone());
        let error = failed
            .clone()
            .map(|error| alert("approve-error", error, &ink));
        let (said, fields) = match &account.approve {
            None => {
                let code = self.approve_code.input(
                    "approve-code",
                    TextField {
                        label: t.says("Code", "코드"),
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
                            field_box(code, focused, ink.field, 44., &ink)
                                .font_family(super::super::super::theme::FAMILY_MONO)
                                .into_any_element(),
                            error,
                            &ink,
                        ))
                        .child(div().flex().child(button(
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
                            account.busy,
                            &ink,
                        ))),
                )
            }
            Some(fingerprint) => (
                t.says(
                    "Approve only if the new device shows these same characters. It can then write as your account.",
                    "새 기기에 똑같은 글자가 보일 때만 승인하세요. 승인하면 그 기기가 내 계정으로 쓸 수 있습니다.",
                ),
                div()
                    .flex()
                    .flex_col()
                    .gap(px(16.))
                    .child(crate::a11y::whole(
                        mono(400, 28.)
                            .id("approve-fingerprint")
                            .control(Role::Label, ducktape_host::locale::Words::as_is(fingerprint.clone()))
                            .child(fingerprint.clone()),
                    ))
                    .children(error)
                    .child(div().flex().child(button(
                        "approve-confirm",
                        t.says("Approve", "승인"),
                        Kind::Primary,
                        move |cx| entity.update(cx, Account::approve_confirm),
                        account.busy,
                        &ink,
                    ))),
            ),
        };
        let cancel = {
            let overlays = self.overlays.clone();
            link_running(
                "approve-cancel",
                t.says("Cancel", "취소"),
                move |cx| overlays.update(cx, |overlays, cx| overlays.close(Overlay::Approve, cx)),
                false,
                &ink,
            )
        };
        let inset = self.inset(window, cx);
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
                    false => card.mt(px(84.)).w(px(440.)).max_w_full().self_start(),
                };
                card.gap(px(18.))
                    .p(px(24.))
                    .child(tag(
                        "approve-title",
                        t.says("Add a device", "기기 추가"),
                        &ink,
                    ))
                    .child(ink::note("approve-instruction", said, ink.muted))
                    .child(fields)
                    .child(cancel)
                    .into_any_element()
            },
        )
    }
}
