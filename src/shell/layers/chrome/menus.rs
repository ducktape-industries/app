//! The bar's drop-down menus: how the node is and the network's other nodes, the account on this
//! network (a device, recovery words, Lock), and the networks this device knows, one row each. The
//! rows that open a program's page are the programs' own (`runtime::menus`).

use super::{Chrome, CopyRow};
use crate::a11y::Control as _;
use crate::backend::Retype;
use crate::runtime::menus::ProgramRow;
use crate::shell::entities::{
    Account, ChromeDrawn, MenuStates, NodeStates, Overlay, Popover, Session,
};
use crate::shell::ink::{BODY, Ink, SECONDARY, TITLE, mono, sans, words};
use crate::shell::status_bar::pulse;
use ducktape_host::locale::{Tongue, Words};
use ducktape_host::session::{KnownNetwork, Link, NetworkAction, Standing, Surface, switcher_tail};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use noded_client::endpoint::{address_now, has_address};

impl Chrome {
    pub(super) fn node_menu(
        &self,
        ink: &Ink,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = Tongue::of(cx);
        let drawn = self.drawn.read(cx).get().clone();
        let Some(MenuStates::Node(states)) = drawn.menu else {
            return div().into_any_element();
        };
        let breath = pulse(&states.link, drawn.bar.motion, ink, window, cx);
        let retry = match &states.own_node {
            Some(down) => down.press().map(|label| label.said(t)),
            None => (states.link.is_away()).then(|| say!(t, retry_now)),
        };
        let placed = crate::backend::placed(&states.network, &states.connected_rpc);
        let now = crate::runtime::notify::wall();
        let heard = states.heard.map(|heard| {
            div().px(px(16.)).pb(px(10.)).child(
                sans(400, SECONDARY)
                    .text_color(ink.muted)
                    .child(words("last-heard", last_heard(now - heard, t))),
            )
        });
        let copy = has_address(&states.connected_rpc).then(|| {
            let row = CopyRow {
                id: "copy-node".into(),
                label: say!(t, copy_node_address),
                text: address_now(&states.connected_rpc),
                ink: *ink,
            };
            row.into_any_element()
        });
        let retry = retry.map(|label| {
            let press = self.on_session(Session::poll_now);
            let row = self.menu_row("node-retry", label, press, ink);
            row.into_any_element()
        });
        let programs = self.program_rows(Popover::Node, &states.rows, ink, cx);
        let others = self.other_nodes(&states.networks, ink, t);
        let placed_rows = programs.into_iter().chain(others);
        let actions = (retry.into_iter().chain(copy))
            .chain(placed_rows.map(IntoElement::into_any_element))
            .collect::<Vec<_>>();
        let state = div()
            .pb(px(6.))
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .pt(px(14.))
                    .px(px(16.))
                    .pb(px(12.))
                    .child(breath)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(
                                sans(500, BODY).child(words("sync", how_the_node_is(&states, t))),
                            )
                            .child(
                                mono(400, SECONDARY)
                                    .text_color(ink.muted)
                                    .child(words("node", Words::as_is(placed))),
                            ),
                    ),
            )
            .children(heard);
        let body = match actions.is_empty() {
            true => {
                let state = (state.id("node-state"))
                    .control(Role::Group, say!(t, node))
                    .focusable()
                    .tab_stop(true);
                crate::a11y::focus_shown(state, ink.ink).into_any_element()
            }
            false => {
                let menu = div()
                    .id("node-actions")
                    .control(Role::Menu, say!(t, node_actions))
                    .flex()
                    .flex_col()
                    .children(actions);
                state
                    .child(div().h(px(1.)).mb(px(6.)).bg(ink.line))
                    .child(menu)
                    .into_any_element()
            }
        };
        self.popover(Popover::Node, 340., body, ink, window, cx)
    }

    /// The rows the network's programs put in `menu`, each opening its page.
    fn program_rows(
        &self,
        menu: Popover,
        rows: &[ProgramRow],
        ink: &Ink,
        cx: &App,
    ) -> Vec<Stateful<Div>> {
        let t = Tongue::of(cx);
        let row = |its: &ProgramRow| {
            let (net, program, route) = (self.net.clone(), its.program, its.row.route.clone());
            let opens = self.on_windows(move |windows, cx| {
                windows.open_view(&net, program, route.as_deref(), cx)
            });
            let about = its.row.about.as_ref().map(|about| about.said(t));
            self.menu_row(
                its.id(),
                its.row.name.said(t),
                self.closing(Overlay::Menu(menu), opens),
                ink,
            )
            .when_some(about, |row, about| row.aria_description(about))
        };
        rows.iter().map(row).collect()
    }

    fn other_nodes(&self, networks: &[KnownNetwork], ink: &Ink, t: Tongue) -> Vec<Stateful<Div>> {
        let Some(current) = networks.iter().find(|network| network.current()) else {
            return Vec::new();
        };
        current
            .other_nodes()
            .map(|node| {
                self.menu_row(
                    format!("node-use/{}", node.url),
                    say!(t, use_node, node = node.host()),
                    self.on_network(NetworkAction::Switch(node.url.clone())),
                    ink,
                )
            })
            .collect()
    }

    pub(super) fn account_menu(
        &self,
        ink: &Ink,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = Tongue::of(cx);
        let ChromeDrawn { bar, menu } = self.drawn.read(cx).get().clone();
        let Some(MenuStates::Account { retype, rows }) = menu else {
            return div().into_any_element();
        };
        let Standing::Account(number, name) = bar.standing else {
            return div().into_any_element();
        };
        let detail = say!(t, account_number_network, number, network = bar.network);
        let menu = Overlay::Menu(Popover::Account);
        let programs = self.program_rows(Popover::Account, &rows, ink, cx);
        let mut rows = div().flex().flex_col().children(programs);
        if bar.debug {
            rows = rows.child(self.menu_row(
                "account-memory",
                say!(t, memory),
                self.closing(menu, self.on_windows(|windows, cx| windows.open_memory(cx))),
                ink,
            ));
        }
        rows = rows.child(CopyRow {
            id: "copy-account".into(),
            label: say!(t, copy_account_number),
            text: number.to_string(),
            ink: *ink,
        });
        rows = rows
            .child(self.menu_row(
                "add-device",
                say!(t, add_device_dots),
                self.adds_a_device(),
                ink,
            ))
            .child(self.menu_row(
                "recovery-key",
                say!(t, make_recovery_words_dots),
                self.closing(menu, self.on_account(Account::back_up)),
                ink,
            ));
        if let Some(retype) = retype {
            let label = match retype {
                Retype::OpenMessages => say!(t, open_messages_with_your_recovery),
                Retype::Move => say!(t, register_your_recovery_words_again),
            };
            rows = rows.child(self.menu_row(
                "recovery-key-move",
                label,
                self.closing(menu, self.on_account(Account::recover_show)),
                ink,
            ));
        }
        let body = div()
            .flex()
            .flex_col()
            .py(px(6.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .pt(px(10.))
                    .px(px(16.))
                    .pb(px(12.))
                    .child(sans(500, TITLE).child(words("name", Words::as_is(name))))
                    .child(
                        mono(400, SECONDARY)
                            .text_color(ink.muted)
                            .child(words("detail", detail)),
                    )
                    .child(
                        sans(400, SECONDARY)
                            .text_color(ink.muted)
                            .child(words("key", say!(t, signed_in_with_this_devices_key))),
                    ),
            )
            .child(div().h(px(1.)).mb(px(6.)).bg(ink.line))
            .child(
                div()
                    .id("account-actions")
                    .control(Role::Menu, say!(t, account_actions))
                    .flex()
                    .flex_col()
                    .child(rows)
                    .child(div().h(px(1.)).my(px(6.)).bg(ink.line))
                    .child(div().child(self.menu_row(
                        "lock",
                        say!(t, lock),
                        self.closing(menu, self.on_account(Account::lock)),
                        ink,
                    ))),
            );
        self.popover(Popover::Account, 300., body, ink, window, cx)
    }

    pub(super) fn network_menu(
        &self,
        narrow: bool,
        ink: &Ink,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = Tongue::of(cx);
        let states = self.drawn.read(cx).get().menu.clone();
        let Some(MenuStates::Networks(networks, leads_in)) = states else {
            return div().into_any_element();
        };
        let surface = ink.surface;
        let overlays = self.overlays.clone();
        let item = |id: SharedString, role: Role, name: Words, run: Box<dyn Fn(&mut App)>| {
            let overlays = overlays.clone();
            let run = std::cell::Cell::new(Some(run));
            crate::a11y::keyboard(
                div()
                    .id(id)
                    .control(role, name)
                    .cursor_pointer()
                    .hover(move |style| style.bg(surface))
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        if let Some(run) = run.take() {
                            overlays
                                .update(cx, |overlays, cx| overlays.close(Overlay::Network, cx));
                            run(cx);
                        }
                    }),
                ink.ink,
            )
        };
        let rows: Vec<_> = networks
            .iter()
            .map(|network| {
                let current = network.current();
                let node = network.node_in_use();
                let name = match current {
                    true => say!(t, network_current, network = network.label()),
                    false => Words::as_is(network.label()),
                };
                let picked = network.offers(Surface::Switcher, false).into_iter().next();
                let run: Box<dyn Fn(&mut App)> = match picked {
                    Some(action) => Box::new(self.on_network(action)),
                    None => Box::new(|_: &mut App| {}),
                };
                item(
                    SharedString::from(format!("network-menu/{}", node.url)),
                    Role::MenuItemRadio,
                    name,
                    run,
                )
                .aria_toggled(current.into())
                .aria_description(node.host())
                .flex()
                .items_baseline()
                .gap(px(12.))
                .px(px(16.))
                .py(px(12.))
                .border_t_1()
                .border_color(ink.line)
                .child(
                    div()
                        .w(px(110.))
                        .flex_shrink_0()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .child(
                            sans(500, BODY)
                                .text_color(ink.ink)
                                .truncate()
                                .child(network.name.clone()),
                        )
                        .when_some(network.chain_told_apart(), |column, chain| {
                            column.child(
                                sans(400, SECONDARY)
                                    .text_color(ink.muted)
                                    .truncate()
                                    .child(chain),
                            )
                        }),
                )
                .child(
                    mono(400, SECONDARY)
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_color(ink.muted)
                        .child(node.host()),
                )
                .child(
                    mono(400, SECONDARY)
                        .text_color(ink.muted)
                        .children(current.then(|| say!(t, current))),
                )
            })
            .collect();
        let tail = switcher_tail().into_iter().map(|action| {
            let (id, label) = match action {
                NetworkAction::Manage => ("network-menu/manage", say!(t, manage_networks)),
                _ => ("network-menu/add", say!(t, add_network_dots)),
            };
            item(
                id.into(),
                Role::MenuItem,
                label.clone(),
                Box::new(self.on_network(action)),
            )
            .child(
                sans(500, BODY)
                    .h(px(36.))
                    .px(px(18.))
                    .flex()
                    .items_center()
                    .border(px(1.5))
                    .border_color(ink.ink)
                    .text_color(ink.ink)
                    .child(label),
            )
        });
        let tail: Vec<_> = tail.collect();
        let count = networks.len();
        let networks = div()
            .id("network-menu/networks")
            .control(Role::Menu, say!(t, networks))
            .flex()
            .flex_col()
            .border_t_1()
            .border_color(ink.line)
            .child(
                mono(400, SECONDARY)
                    .px(px(16.))
                    .py(px(12.))
                    .text_color(ink.muted)
                    .child(words("network-menu/count", say!(t, networks_count, count))),
            )
            .children(rows)
            .when(!tail.is_empty(), |body| {
                body.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .px(px(16.))
                        .py(px(12.))
                        .gap(px(8.))
                        .border_t_1()
                        .border_color(ink.line)
                        .children(tail),
                )
            });
        let body = self
            .leads_in(Overlay::Network, &leads_in, ink, t)
            .child(networks);
        if self.alone(cx) {
            let name = say!(t, networks);
            return self.alone_card("network-menu", name, body, ink, cx);
        }
        let body = self.menu_rows("network-menu", [body], window, cx);
        self.hanging(
            "network-menu",
            Role::Dialog,
            say!(t, networks),
            super::Hang::From(Anchor::TopLeft),
            if narrow { 300. } else { 400. },
            body,
            ink,
            window,
            cx,
        )
    }
}

fn last_heard(age: i64, t: Tongue) -> Words {
    let age = ago(age, t);
    say!(t, last_heard_ago, age)
}

fn ago(seconds: i64, t: Tongue) -> Words {
    match seconds.max(0) {
        count @ ..60 => say!(t, seconds_ago_short, count),
        seconds @ 60..3_600 => say!(t, minutes_ago_short, count = seconds / 60),
        seconds @ 3_600..86_400 => say!(t, hours_ago_short, count = seconds / 3_600),
        seconds => say!(t, days_ago_short, count = seconds / 86_400),
    }
}

fn how_the_node_is(states: &NodeStates, t: Tongue) -> Words {
    match (&states.own_node, &states.link) {
        (Some(down), _) => down.state(t),
        (None, Link::Connected) => say!(t, in_sync),
        (None, Link::Unheard) => say!(t, connecting),
        (None, Link::Away(silence)) => {
            (silence.caption(&states.network, t)).unwrap_or_else(|| say!(t, reconnecting))
        }
        (None, Link::Disconnected(_) | Link::Unled(_) | Link::Down(_)) => say!(t, disconnected),
    }
}

pub(super) fn node_words_stand_for(states: &NodeStates, now: i64) -> Option<i64> {
    states.heard.map(|heard| ago_stands_for(now - heard))
}

fn ago_stands_for(seconds: i64) -> i64 {
    match seconds {
        ..=0 => 1 - seconds,
        1..60 => 1,
        60..3_600 => 60 - seconds % 60,
        3_600..86_400 => 3_600 - seconds % 3_600,
        _ => 86_400 - seconds % 86_400,
    }
}

#[cfg(test)]
mod tests {
    use super::{ago, ago_stands_for, last_heard};
    use ducktape_host::locale::Tongue;

    #[test]
    fn an_age_stands_until_its_words_are_due_to_change() {
        let said = |age| ago(age, ducktape_host::locale::Tongue::ENGLISH);
        for age in [1, 59, 60, 61, 3_599, 3_600, 7_300, 86_400, 200_000] {
            let stands = ago_stands_for(age);
            assert_eq!(said(age), said(age + stands - 1), "{age}: too long");
            assert_ne!(said(age), said(age + stands), "{age}: too short");
        }
        assert_eq!(ago_stands_for(0), 1, "just now");
        assert_eq!(ago_stands_for(-2), 3, "a clock behind the block's");
    }

    #[test]
    fn a_node_not_answering_says_when_it_was_last_heard() {
        assert_eq!(last_heard(38, Tongue::ENGLISH), "Last heard 38s ago.");
        assert_eq!(last_heard(150, Tongue::ENGLISH), "Last heard 2m ago.");
        assert_eq!(
            last_heard(150, Tongue::brought("ko")),
            "2분 전에 마지막으로 응답했습니다."
        );
        assert_eq!(ago(-1, Tongue::ENGLISH), "0s", "a clock behind");
    }
}
