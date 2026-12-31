//! The launcher's first choice: start a network or open an invite. The invite and
//! address forms ask the same Session, which also names the attempt and any refusal.

use super::super::super::entities::{Forgets, Founding, NetworkShown, Progress};
use super::super::super::ink::{self, *};
use super::super::super::theme;
use super::super::fields::TextField;
use super::super::sheet::{Answers, forgetting};
use super::{Footer, LauncherLayer, LauncherScreen, closing, row, step_rows};
use crate::a11y::Control as _;
use ducktape_host::backend::READS_ACCESS;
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

    pub(super) fn show_invite(
        &mut self,
        invite: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let t = Tongue::of(cx);
        self.invite = invite;
        let field = &self.fields.endpoint;
        let hint = match invite {
            true => say!(t, invite_example),
            false => OPENED_BY.example.said(t),
        };
        field.hint(hint, window, cx);
        if self.shown == super::Screen::Connect {
            self.session.entity().update(cx, |session, cx| {
                if session.get().connecting {
                    session.disconnect(cx);
                }
                session.set_endpoint(String::new(), cx);
            });
            if invite {
                field.focus(window, cx);
            } else {
                window.blur(cx);
            }
        }
        cx.notify();
    }

    fn press_endpoint(&self, cx: &App) -> Press {
        let session = self.session.read(cx).get();
        match session.connecting {
            true => Press::Busy,
            false => Press::from(self.invite && session.endpoint.trim().is_empty()),
        }
    }

    pub(super) fn submit_endpoint(&self, cx: &mut App) {
        if self.press_endpoint(cx) == Press::Ready {
            self.windows.update(cx, |windows, cx| {
                windows.connect_typed(self.session.entity(), cx)
            });
        }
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
        let label = match self.invite {
            true => say!(t, invite_link),
            false => OPENED_BY.asked.said(t),
        };
        let input = self.fields.endpoint.input(
            "endpoint",
            TextField {
                label: label.clone(),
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
        let caption = match networks.is_empty() {
            true => say!(t, no_network_yet),
            false => say!(t, node_drawn_in_characters),
        };
        let input =
            field_box(input, focused, note.is_some(), 44., &ink).font_family(theme::FAMILY_MONO);
        let verb = match (session.connecting, self.invite) {
            (true, _) => say!(t, connecting),
            (_, true) => say!(t, continue_),
            _ => say!(t, connect),
        };
        let quiet = READS_ACCESS && !self.invite;
        let kind = if quiet {
            Kind::Secondary
        } else {
            Kind::Primary
        };
        let connect = ink::drawn(
            "connect".into(),
            verb.clone(),
            verb,
            kind,
            cx.listener(|this, _, _, cx| this.submit_endpoint(cx)),
            self.press_endpoint(cx),
            &ink,
        )
        .when(quiet, |button| button.border_1().border_color(ink.field))
        .into_any_element();
        let nudge = session.connecting.then(|| say!(t, moves_on_by_itself_when));
        if self.invite {
            let back = say!(t, back);
            let button = ink::drawn(
                "invite-back".into(),
                crate::a11y::said_otherwise(div()).child(format!("← {back}")),
                back,
                Kind::Secondary,
                cx.listener(|this, _, window, cx| this.show_invite(false, window, cx)),
                Press::Ready,
                &ink,
            );
            let below = below.or_else(|| {
                Some(
                    ink::note("invite-hint", say!(t, ask_for_invite), ink.muted).into_any_element(),
                )
            });
            return self.frame(
                LauncherScreen {
                    id: "invite",
                    caption,
                    now: None,
                    footer: Footer {
                        links: vec![button.into_any_element()],
                        nudge,
                        actions: vec![connect],
                        ..Footer::default()
                    },
                    label: say!(t, invite),
                    headline: say!(t, join_with_invite),
                    lead: Some(say!(t, paste_invite)),
                    body: vec![
                        field(
                            "endpoint-label",
                            label,
                            input.into_any_element(),
                            below,
                            &ink,
                        )
                        .into_any_element(),
                    ],
                },
                window,
                cx,
            );
        }
        let rows = networks.iter().map(|network| {
            let entry = network.node_in_use();
            let pick_windows = self.windows.clone();
            let pick_target = entry.url.clone();
            let forgets = network.place();
            let name = network.name.clone();
            let danger = ink.danger;
            let chain = network.chain_told_apart().map(Words::as_is);
            let over = network.ended.as_ref().map(|_| network.beside(t));
            let about = Words::joined([chain, over].into_iter().flatten(), ". ");
            let pick = ink::reaching(div())
                .id(SharedString::from(format!("recent/{}", entry.url)))
                .control(Role::Button, Words::as_is(entry.label()))
                .when(!about.is_empty(), |pick| pick.aria_description(about))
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
                        .child(network.beside(t)),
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
        let recent = (!networks.is_empty()).then(|| {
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
        let entry = self.founding.read(cx).entry();
        let start = match entry {
            Entry::New if READS_ACCESS => say!(t, start_network),
            Entry::New => say!(t, set_up_new_node),
            Entry::GoOn(None) => say!(t, go_on_founding_your_network),
            Entry::GoOn(Some(network)) => say!(t, go_on_founding_network, network),
        };
        let session = self.session.entity().clone();
        let found = self.on_founding(Founding::open);
        let open = move |cx: &mut App| {
            if session.read(cx).get().connecting {
                session.update(cx, |session, cx| session.disconnect(cx));
            }
            found(cx);
        };
        let mut screen = LauncherScreen {
            id: "connect",
            caption,
            now: None,
            footer: Footer::default(),
            label: say!(t, network),
            headline: say!(t, connect_to_network),
            lead: None,
            body: Vec::new(),
        };
        if READS_ACCESS {
            let first = networks.is_empty();
            if first {
                screen.headline = say!(t, welcome_to_ducktape);
                screen.lead = Some(say!(t, network_explained));
            }
            let about = match entry {
                Entry::New => say!(t, make_your_own),
                Entry::GoOn(_) => say!(t, unfinished_here),
            };
            let choices = div()
                .flex()
                .gap(px(16.))
                .mt(px(8.))
                .child(
                    choice("set-up-node", "icons/plus.svg", start, about, first, &ink)
                        .on_click(move |_, _, cx| open(cx)),
                )
                .child(
                    choice(
                        "join-invite",
                        "icons/mail-open.svg",
                        say!(t, join_with_invite),
                        say!(t, sent_an_invite),
                        first,
                        &ink,
                    )
                    .on_click(
                        cx.listener(|this, _, window, cx| this.show_invite(true, window, cx)),
                    ),
                );
            let address = div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .mt(px(8.))
                .border_t_1()
                .border_color(ink.line)
                .pt(px(20.))
                .child(ink::note(
                    "endpoint-label",
                    say!(t, or_enter_address),
                    ink.muted,
                ))
                .child(
                    div()
                        .flex()
                        .gap(px(12.))
                        .child(input.flex_1().min_w_0())
                        .child(connect),
                )
                .children(below)
                .children(nudge.map(|said| ink::note("nudge", said, ink.muted)));
            screen.body.extend(recent);
            screen.body.push(choices.into_any_element());
            screen.body.push(address.into_any_element());
        } else {
            let set_up = ink::link_running("set-up-node", start, open, false, &ink);
            screen.lead = Some(OPENED_BY.hint.said(t));
            screen.body.push(
                field(
                    "endpoint-label",
                    label,
                    input.into_any_element(),
                    below,
                    &ink,
                )
                .into_any_element(),
            );
            screen.body.extend(recent);
            screen.body.push(closing([set_up], &ink).into_any_element());
            screen.footer.nudge = nudge;
            screen.footer.actions.push(connect);
        }
        self.frame(screen, window, cx)
    }
}

fn choice(
    id: &'static str,
    glyph: &'static str,
    name: Words,
    about: Words,
    first: bool,
    ink: &Ink,
) -> Stateful<Div> {
    let (line, edge) = if first {
        (1.5, ink.ink)
    } else {
        (1., ink.field)
    };
    let surface = ink.surface;
    let button = div()
        .id(id)
        .control(Role::Button, name.clone())
        .aria_description(SharedString::from(about.clone()))
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .border(px(line))
        .border_color(edge)
        .p(px(20. - line))
        .cursor_pointer()
        .hover(move |style| style.bg(surface))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .mb(px(28.))
                .child(icon(glyph, ink.ink).size(px(20.)))
                .child(icon("icons/arrow-right.svg", ink.muted).size(px(18.))),
        )
        .child(sans(500, TITLE).child(name))
        .child(ink::note_text(ink.muted).mt(px(4.)).child(about));
    crate::a11y::keyboard(button, ink.ink)
}
