//! The Connect screen, first in the launcher: a node address, the nodes
//! reached before, and why the last try did not land.

use super::super::super::entities::{Founding, Progress};
use super::super::super::ink::{self, *};
use super::super::super::theme;
use super::super::fields::TextField;
use super::{Footer, LauncherLayer, LauncherScreen, closing, row, step_rows};
use crate::a11y::Control as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

impl LauncherLayer {
    pub(super) fn connect(&self, window: &mut Window, cx: &App) -> AnyElement {
        let session = self.session.read(cx).get();
        let known = self.known.read(cx).get();
        let ink = Ink::of(
            ducktape_host::theme::chosen(cx),
            self.prefs.read(cx).get().dark(),
        );
        let note = [&session.endpoint_error, &session.unreached, &session.error]
            .into_iter()
            .find(|note| !note.is_empty())
            .cloned();
        let input = self.fields.endpoint.input(
            "endpoint",
            TextField {
                label: "Node address or access info".into(),
                private: false,
                error: note.clone(),
                size: 15.,
            },
            cx,
        );
        let focused = self.fields.endpoint.focused(window, cx);
        let border = match note {
            Some(_) => ink.danger,
            None => ink.field,
        };
        let below = match (&note, session.connecting) {
            (Some(note), _) => Some(alert("connect-error", note.clone(), &ink)),
            (None, true) => {
                let reaching = [row(
                    format!("Reaching {}", session.reaching),
                    "Waiting for the node to answer",
                    Progress::Running,
                )];
                Some(
                    crate::a11y::live(
                        div().id("connect-status"),
                        Role::Status,
                        accesskit::Live::Polite,
                        format!("Reaching {}…", session.reaching),
                    )
                    .children(step_rows(&reaching, &ink))
                    .into_any_element(),
                )
            }
            (None, false) => None,
        };
        let form = field(
            "endpoint-label",
            "Node address or access info",
            field_box(input, focused, border, 44., &ink)
                .font_family(theme::FAMILY_MONO)
                .into_any_element(),
            below,
            &ink,
        );
        let networks = ducktape_host::session::networks_of(known, session);
        let rows = networks.iter().map(|network| {
            let entry = network.node_in_use();
            let pick_windows = self.windows.clone();
            let pick_target = entry.url.clone();
            let forget_session = self.session.entity().clone();
            let forget_target = entry.url.clone();
            let name = network.name.clone();
            let danger = ink.danger;
            let pick = div()
                .id(SharedString::from(format!("recent/{}", entry.url)))
                .control(Role::Button, SharedString::from(entry.label()))
                .cursor_pointer()
                .flex_1()
                .min_w_0()
                .flex()
                .items_baseline()
                .gap(px(16.))
                .hover(|style| style.opacity(0.7))
                .on_click(move |_, _, cx| {
                    let target = pick_target.clone();
                    pick_windows.update(cx, |windows, cx| windows.switch(target, cx))
                })
                .child(
                    div()
                        .w(px(120.))
                        .flex_shrink_0()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .child(sans(500, 15.).truncate().child(name))
                        .when_some(network.chain_told_apart(), |cell, chain| {
                            cell.child(sans(400, 12.).text_color(ink.muted).truncate().child(chain))
                        }),
                )
                .child(
                    mono(400, 13.)
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_color(ink.muted)
                        .child(entry.host().to_owned()),
                );
            let forget = div()
                .id(SharedString::from(format!("forget/{}", entry.url)))
                .control(
                    Role::Button,
                    SharedString::from(format!("Forget {}", entry.url)),
                )
                .cursor_pointer()
                .flex_shrink_0()
                .child(
                    sans(400, 16.)
                        .text_color(ink.muted)
                        .hover(move |style| style.text_color(danger))
                        .child("×"),
                )
                .on_click(move |_, _, cx| {
                    forget_session.update(cx, |session, cx| session.forget(&forget_target, cx))
                });
            div()
                .flex()
                .items_baseline()
                .gap(px(16.))
                .py(px(12.))
                .border_b_1()
                .border_color(ink.line)
                .child(crate::a11y::keyboard(pick, ink.ink))
                .child(crate::a11y::keyboard(forget, ink.ink))
        });
        let recent = (!known.recent_endpoints.is_empty()).then(|| {
            div()
                .id("recent")
                .flex()
                .flex_col()
                .child(
                    tag("recent-title", "Recent", &ink)
                        .pb(px(8.))
                        .border_b_1()
                        .border_color(ink.line),
                )
                .children(rows)
                .into_any_element()
        });
        let set_up = closing(
            [ink::link_running(
                "set-up-node",
                "Set up a new node",
                self.on_founding(Founding::open),
                false,
                &ink,
            )],
            &ink,
        )
        .into_any_element();
        let caption = match known.recent_endpoints.is_empty() {
            true => "No network yet.",
            false => "A node, drawn in characters.",
        };
        let connect = ink::button(
            "connect",
            match session.connecting {
                true => "Connecting…",
                false => "Connect",
            },
            Kind::Primary,
            {
                let session = self.session.entity().clone();
                self.on_windows(move |windows, cx| windows.connect_typed(&session, cx))
            },
            Press::busy(session.connecting),
            &ink,
        );
        self.frame(
            LauncherScreen {
                id: "connect",
                caption: caption.into(),
                now: None,
                footer: Footer {
                    nudge: session
                        .connecting
                        .then(|| "Moves on by itself when the node answers.".into()),
                    actions: vec![connect],
                    ..Footer::default()
                },
                label: "Network".into(),
                headline: "Connect to a network".into(),
                lead: Some("Any node on it will do. The node serves the programs you use and keeps your account.".into()),
                body: std::iter::once(form.into_any_element())
                    .chain(recent)
                    .chain(std::iter::once(set_up))
                    .collect(),
            },
            window,
            cx,
        )
    }
}
