//! The one ask whether the OS opens Ducktape at login, over the console's desk once a node runs
//! here and nothing else is open there; either answer is kept, so it is not asked again.
use super::{DIALOG_EDGE, OverlayLayer};
use crate::a11y::Control as _;
use crate::shell::ink::{self, Ink, sans};
use ducktape_host::locale::{Both, Tongue};
use ducktape_host::session::LocalNodes;
use gpui_kit::*;

const TITLE: Both<&str> = Both::new(
    "Open Ducktape when you log in?",
    "로그인할 때 Ducktape를 열까요?",
);
const SAID: Both<&str> = Both::new(
    "Your node runs apart from Ducktape. When you log in, Ducktape opens without a window and starts the node again if it stopped. You can change this in Settings › Networks.",
    "노드는 Ducktape와 따로 돌아갑니다. 로그인하면 Ducktape가 창 없이 열리고, 노드가 멈춰 있으면 다시 시작합니다. 설정 › 네트워크에서 바꿀 수 있습니다.",
);

impl OverlayLayer {
    pub(super) fn open_at_login(&self, cx: &App) -> AnyElement {
        let t = Tongue::of(cx);
        let dark = self.dark(cx);
        let ink = Ink::of(ducktape_host::theme::chosen(cx), dark);
        let answer = |open_at_login: bool| {
            move |cx: &mut App| {
                if let Some(nodes) = LocalNodes::of(cx) {
                    nodes.update(cx, |nodes, cx| nodes.answer_login(open_at_login, cx));
                }
            }
        };
        let not_now = ink::button(
            "open-at-login/not-now",
            t.says("Not now", "나중에"),
            ink::Kind::Secondary,
            answer(false),
            false,
            &ink,
        );
        let open = ink::button(
            "open-at-login/open",
            t.says("Open at login", "로그인할 때 열기"),
            ink::Kind::Primary,
            answer(true),
            false,
            &ink,
        );
        let card = div()
            .id("open-at-login")
            .control(Role::Dialog, TITLE.said(t))
            .occlude()
            .flex()
            .flex_col()
            .gap(px(12.))
            .p(px(24.))
            .w(px(492.))
            .max_w_full()
            .max_h_full()
            .bg(ink.bg)
            .text_color(ink.ink)
            .border_1()
            .border_color(ink.line)
            .child(crate::a11y::heading(
                sans(600, 16.).id("open-at-login/title"),
                2,
                TITLE.said(t),
            ))
            .child(
                crate::a11y::scrolls(
                    div().id("open-at-login/body").min_h_0().overflow_y_scroll(),
                    Role::Group,
                    TITLE.said(t),
                    ink.ink,
                )
                .child(
                    sans(400, 13.)
                        .line_height(px(13. * 1.5))
                        .text_color(ink.muted)
                        .child(ink::words("open-at-login/said", SAID.said(t))),
                ),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .flex()
                    .flex_wrap()
                    .justify_end()
                    .gap(px(8.))
                    .child(not_now)
                    .child(open),
            );
        div()
            .absolute()
            .inset_0()
            .occlude()
            .bg(gpui_kit::black().opacity(if dark { 0.55 } else { 0.4 }))
            .flex()
            .items_center()
            .justify_center()
            .p(px(DIALOG_EDGE))
            .child(crate::a11y::modal(card))
            .into_any_element()
    }
}
