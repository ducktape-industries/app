//! The Connect screen, first in the launcher: a network's link or a node's address, the networks
//! reached before, each forgotten once asked where it may be, and why the last
//! try did not land.

use super::super::super::entities::{Forgets, Founding, NetworkShown, Progress};
use super::super::super::ink::{self, *};
use super::super::super::theme;
use super::super::fields::TextField;
use super::super::sheet::{Answers, forgetting};
use super::{Footer, LauncherLayer, LauncherScreen, closing, row, step_rows};
use crate::a11y::Control as _;
use ducktape_host::locale::{Tongue, Words};
use ducktape_host::session::{Entry, KnownNetwork, LocalNodesShown, OPENED_BY};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

impl LauncherLayer {
    fn asks_to_forget(&mut self, asked: Option<NetworkShown>, cx: &mut Context<Self>) {
        (self.overlays).update(cx, |overlays, cx| overlays.ask_in_the_launcher(asked, cx));
        cx.notify();
    }

    fn forget_screen(
        &self,
        networks: &[KnownNetwork],
        nodes: &LocalNodesShown,
        window: &mut Window,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let NetworkShown { place, forgets } = self.overlays.read(cx).asked_in_the_launcher()?;
        let network = (networks.iter())
            .find(|network| network.place().is(place))
            .filter(|network| nodes.may_forget(network))?;
        let t = Tongue::of(cx);
        let ink = Ink::of(
            ducktape_host::theme::chosen(cx),
            self.prefs.read(cx).get().dark(),
        );
        let over = || {
            let this = cx.weak_entity();
            Box::new(move |cx: &mut App| {
                let _ = this.update(cx, |this, cx| this.asks_to_forget(None, cx));
            })
        };
        let answers = Answers {
            windows: self.windows.clone(),
            from: self.session.entity().clone(),
            kept: over(),
            gone: over(),
        };
        let sheet = forgetting(network, (*forgets)?, answers, &ink, t);
        let screen = LauncherScreen {
            id: "forget",
            caption: Words::as_is(network.label()),
            now: None,
            footer: Footer {
                actions: sheet.verbs,
                ..Footer::default()
            },
            label: say!(t, network),
            headline: sheet.title,
            lead: Some(sheet.lead),
            body: sheet.body,
        };
        Some(self.frame(screen, window, cx))
    }

    pub(super) fn connect(&self, window: &mut Window, cx: &Context<Self>) -> AnyElement {
        let t = Tongue::of(cx);
        let session = self.session.read(cx).get();
        let known = self.known.read(cx).get();
        let networks = ducktape_host::session::networks_of(known, session);
        let nodes = self.nodes.read(cx).shown();
        if let Some(asked) = self.forget_screen(&networks, &nodes, window, cx) {
            return asked;
        }
        let reaching = known.named(&session.reaching);
        let reaching = reaching.said(t);
        let ink = Ink::of(
            ducktape_host::theme::chosen(cx),
            self.prefs.read(cx).get().dark(),
        );
        let note = [&session.endpoint_error, &session.unreached, &session.error]
            .into_iter()
            .find(|note| !note.is_empty())
            .map(|note| note.said(t));
        let input = self.fields.endpoint.input(
            "endpoint",
            TextField {
                label: OPENED_BY.asked.said(t),
                hint: None,
                private: false,
                error: note.clone(),
                step: BODY,
            },
            cx,
        );
        let focused = self.fields.endpoint.focused(window, cx);
        let below = match (&note, session.connecting) {
            (Some(note), _) => Some(alert("connect-error", note.clone(), &ink)),
            (None, true) => {
                let steps = [row(
                    say!(t, reaching_reaching, reaching),
                    say!(t, waiting_for_node_to_answer),
                    Progress::Running,
                )];
                Some(
                    crate::a11y::live(
                        div().id("connect-status"),
                        Role::Status,
                        accesskit::Live::Polite,
                        say!(t, reaching_dots, reaching),
                    )
                    .children(step_rows(&steps, &ink, t))
                    .into_any_element(),
                )
            }
            (None, false) => None,
        };
        let form = field(
            "endpoint-label",
            OPENED_BY.asked.said(t),
            field_box(input, focused, note.is_some(), 44., &ink)
                .font_family(theme::FAMILY_MONO)
                .into_any_element(),
            below,
            &ink,
        );
        let rows = networks.iter().map(|network| {
            let entry = network.node_in_use();
            let pick_windows = self.windows.clone();
            let pick_target = entry.url.clone();
            let forgets = network.place();
            let name = network.name.clone();
            let danger = ink.danger;
            let pick = ink::reaching(div())
                .id(SharedString::from(format!("recent/{}", entry.url)))
                .control(Role::Button, Words::as_is(entry.label()))
                .when_some(network.chain_told_apart(), |pick, chain| {
                    pick.aria_description(chain)
                })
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
                        .debug_selector({
                            let url = entry.url.clone();
                            move || format!("recent-name/{url}")
                        })
                        .min_w(px(120.))
                        .max_w(relative(0.6))
                        .flex_shrink_0()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .child(sans(500, BODY).truncate().child(name))
                        .when_some(network.chain_told_apart(), |cell, chain| {
                            cell.child(
                                sans(400, SECONDARY)
                                    .text_color(ink.muted)
                                    .truncate()
                                    .child(chain),
                            )
                        }),
                )
                .child(
                    mono(400, SECONDARY)
                        .debug_selector({
                            let url = entry.url.clone();
                            move || format!("recent-address/{url}")
                        })
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_color(ink.muted)
                        .child(entry.host()),
                );
            let forget = ink::reaching(div())
                .px(px(2. * REACH))
                .mx(px(-2. * REACH))
                .id(SharedString::from(format!("forget/{}", entry.url)))
                .control(
                    Role::Button,
                    say!(t, forget_network, network = network.label()),
                )
                .cursor_pointer()
                .flex_shrink_0()
                .child(sans(400, BODY).child(on_the_line(
                    icon("icons/x.svg", ink.muted).hover(move |style| style.text_color(danger)),
                )))
                .on_click(cx.listener(move |this, _, _, cx| {
                    let place = forgets.clone();
                    let forgets = Some(Forgets::of(&place, this.windows.read(cx), cx));
                    this.asks_to_forget(Some(NetworkShown { place, forgets }), cx)
                }));
            div()
                .flex()
                .items_baseline()
                .gap(px(16.))
                .py(px(12.))
                .border_b_1()
                .border_color(ink.line)
                .child(crate::a11y::keyboard(pick, ink.ink))
                .when(nodes.may_forget(network), |row| {
                    row.child(crate::a11y::keyboard(forget, ink.ink))
                })
        });
        let recent = (!known.networks.is_empty()).then(|| {
            div()
                .id("recent")
                .flex()
                .flex_col()
                .child(
                    tag("recent-title", say!(t, recent), &ink)
                        .pb(px(8.))
                        .border_b_1()
                        .border_color(ink.line),
                )
                .children(rows)
                .into_any_element()
        });
        let set_up = match self.founding.read(cx).entry() {
            Entry::New => say!(t, set_up_new_node),
            Entry::GoOn(None) => say!(t, go_on_founding_your_network),
            Entry::GoOn(Some(network)) => say!(t, go_on_founding_network, network),
        };
        let set_up = closing(
            [ink::link_running(
                "set-up-node",
                set_up,
                self.on_founding(Founding::open),
                false,
                &ink,
            )],
            &ink,
        )
        .into_any_element();
        let caption = match known.networks.is_empty() {
            true => say!(t, no_network_yet),
            false => say!(t, node_drawn_in_characters),
        };
        let connect = ink::button(
            "connect",
            match session.connecting {
                true => say!(t, connecting),
                false => say!(t, connect),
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
                caption,
                now: None,
                footer: Footer {
                    nudge: session.connecting.then(|| say!(t, moves_on_by_itself_when)),
                    actions: vec![connect],
                    ..Footer::default()
                },
                label: say!(t, network),
                headline: say!(t, connect_to_network),
                lead: Some(OPENED_BY.hint.said(t)),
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
