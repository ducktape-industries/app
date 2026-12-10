//! The one ask whether the OS opens Ducktape at login, over the console's desk once a node runs
//! here and nothing else is open there; either answer is kept, so it is not asked again.
use super::OverlayLayer;
use crate::a11y::Control as _;
use crate::shell::ink::{self, Ink, sans};
use ducktape_host::session::LocalNodes;
use gpui_kit::*;

const TITLE: &str = "Open Ducktape when you log in?";
const SAID: &str = "Your node runs apart from Ducktape. When you log in, Ducktape opens without a window and starts the node again if it stopped. You can change this in Settings › Networks.";

impl OverlayLayer {
    pub(super) fn open_at_login(&self, cx: &App) -> AnyElement {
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
            "Not now",
            ink::Kind::Secondary,
            answer(false),
            false,
            &ink,
        );
        let open = ink::button(
            "open-at-login/open",
            "Open at login",
            ink::Kind::Primary,
            answer(true),
            false,
            &ink,
        );
        let card = div()
            .id("open-at-login")
            .control(Role::Dialog, TITLE)
            .occlude()
            .flex()
            .flex_col()
            .gap(px(12.))
            .p(px(24.))
            .w(px(492.))
            .max_w_full()
            .bg(ink.bg)
            .text_color(ink.ink)
            .border_1()
            .border_color(ink.line)
            .rounded(px(10.))
            .child(sans(600, 16.).child(TITLE))
            .child(
                sans(400, 13.)
                    .line_height(px(13. * 1.5))
                    .text_color(ink.muted)
                    .child(SAID),
            )
            .child(
                div()
                    .flex()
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
            .child(crate::a11y::modal(card))
            .into_any_element()
    }
}
