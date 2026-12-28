//! The one ask whether the OS opens Ducktape at login, over the console's desk once a node runs
//! here and nothing else is open there; either answer is kept, so it is not asked again.
use super::{DIALOG_EDGE, OverlayLayer};
use crate::a11y::Control as _;
use crate::shell::ink::{self, Ink, sans};
use ducktape_host::locale::{Phrase, Tongue};
use ducktape_host::session::LocalNodes;
use gpui_kit::*;

const TITLE: Phrase = crate::sentences::open_ducktape_when_you_log;
const SAID: Phrase = crate::sentences::your_node_runs_apart_from;

impl OverlayLayer {
    pub(super) fn open_at_login(&self, cx: &App) -> AnyElement {
        let t = Tongue::of(cx).asking();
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
            say!(t, not_now),
            ink::Kind::Secondary,
            answer(false),
            false,
            &ink,
        );
        let open = ink::button(
            "open-at-login/open",
            say!(t, open_at_login),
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
