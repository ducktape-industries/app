//! The bar's drop-down menus: the node's status (height, epoch, hashes, the network's other nodes),
//! the account on this network (its settings and views, the quickchat agent, a device, Lock), and
//! the networks this device knows, one row each. Plus the formatters they read by.

use super::Chrome;
use crate::a11y::Control as _;
use crate::shell::entities::{Account, Founding, Overlay, Popover, QuickchatChoice, Session};
use crate::shell::ink::{Ink, mono, sans, words};
use crate::shell::status_bar::pulse;
use ducktape_host::session::{Link, NetworkAction, SWITCHER_TAIL, Standing, Surface, networks_of};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

impl Chrome {
    pub(super) fn node_menu(
        &self,
        ink: &Ink,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let drawn = self.drawn.read(cx).get().clone();
        let Some(states) = drawn.menu else {
            return div().into_any_element();
        };
        let breath = pulse(&states.session.link, drawn.bar.motion, ink, window, cx);
        let (session, chain) = (&states.session, &states.chain);
        let ok = session.link == Link::Connected;
        let host = noded_client::endpoint::host_of(&session.connected_rpc).to_owned();
        let now = crate::runtime::notify::wall();
        let (block_age, heard_age) = (now - chain.block_seen, now - chain.heard);
        let row = |key: &'static str, value: String, code: bool| {
            div()
                .flex()
                .justify_between()
                .items_baseline()
                .px(px(16.))
                .py(px(7.))
                .child(sans(400, 13.).text_color(ink.muted).child(words(key, key)))
                .child(
                    match code {
                        true => mono(400, 13.),
                        false => sans(400, 13.),
                    }
                    .text_color(ink.ink)
                    .child(words(SharedString::from(format!("{key}/value")), value)),
                )
        };
        let mut rows = vec![];
        if let Some(node) = &chain.node {
            for (key, value, code) in node_facts(node, block_age, ok) {
                rows.push(row(key, value, code));
                if key == "Epoch" {
                    rows.push(
                        div()
                            .mx(px(16.))
                            .mt(px(2.))
                            .mb(px(8.))
                            .h(px(2.))
                            .bg(ink.line)
                            .child(div().h_full().w(relative(epoch_share(node))).bg(ink.ink)),
                    );
                }
            }
        }
        let heard = match (ok, &chain.node) {
            (false, Some(node)) => Some(
                div().px(px(16.)).pb(px(10.)).child(
                    sans(400, 13.)
                        .text_color(ink.muted)
                        .child(last_heard(node.height, heard_age)),
                ),
            ),
            _ => None,
        };
        let copy = {
            let url = session.connected_rpc.clone();
            self.menu_row(
                "copy-node",
                "Copy node address",
                move |cx| cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(url.clone())),
                ink,
            )
        };
        let body = div()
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
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(sans(500, 15.).child(words(
                                "sync",
                                match &session.link {
                                    Link::Connected => "In sync",
                                    Link::Reconnecting => "Reconnecting",
                                    Link::Disconnected(_) => "Disconnected",
                                },
                            )))
                            .child(
                                mono(400, 12.)
                                    .text_color(ink.muted)
                                    .child(words("node", format!("{} · {host}", session.network))),
                            ),
                    ),
            )
            .children(heard)
            .child(div().h(px(1.)).mb(px(6.)).bg(ink.line))
            .children(rows)
            .child(div().h(px(1.)).my(px(6.)).bg(ink.line))
            .child(
                div()
                    .id("node-actions")
                    .control(Role::Menu, "Node actions")
                    .flex()
                    .flex_col()
                    .children((!ok).then(|| {
                        self.menu_row(
                            "node-retry",
                            "Retry now",
                            self.on_session(Session::poll_now),
                            ink,
                        )
                    }))
                    .child(copy)
                    .children(self.role_view(abi::role::VALIDATORS, cx).map(|view| {
                        self.menu_row(
                            "node-view",
                            "This node…",
                            self.closing(
                                Overlay::Menu(Popover::Node),
                                self.on_windows(move |windows, cx| {
                                    windows.open_view(view, Some("here"), cx)
                                }),
                            ),
                            ink,
                        )
                    }))
                    .child({
                        let founding = self.founding.clone();
                        self.menu_row(
                            "node-models",
                            "Models on this node…",
                            move |cx| founding.update(cx, Founding::open_models),
                            ink,
                        )
                    })
                    .children(self.other_nodes(ink, cx)),
            );
        self.popover(Popover::Node, 340., body, ink, window, cx)
    }

    fn other_nodes(&self, ink: &Ink, cx: &mut Context<Self>) -> Vec<Stateful<Div>> {
        let Some(states) = self.drawn.read(cx).get().menu.clone() else {
            return Vec::new();
        };
        let networks = networks_of(&states.known, &states.session);
        let Some(current) = networks.into_iter().find(|network| network.current()) else {
            return Vec::new();
        };
        current
            .other_nodes()
            .map(|node| {
                self.menu_row(
                    format!("node-use/{}", node.url),
                    format!("Use {}", node.host()),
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
        let bar = self.drawn.read(cx).get().bar.clone();
        let Standing::Account(number, name) = bar.standing else {
            return div().into_any_element();
        };
        let detail = format!("account {number} · {}", bar.network);
        let menu = Overlay::Menu(Popover::Account);
        let words_to_move = self
            .drawn
            .read(cx)
            .get()
            .menu
            .as_ref()
            .is_some_and(|states| states.account.recovery_to_move);
        let account_view = self.role_view(abi::role::PROGRAMS, cx);
        let opens = |program: &'static str, route: Option<&'static str>| {
            self.closing(
                menu,
                self.on_windows(move |windows, cx| windows.open_view(program, route, cx)),
            )
        };
        let mut rows = div().flex().flex_col().children(account_view.map(|view| {
            self.menu_row(
                "account-view",
                "Account settings",
                opens(view, Some("account")),
                ink,
            )
        }));
        let account_group = bar.rows.iter().filter(|row| {
            let ships_a_view = row.ships == crate::runtime::Ships::View;
            row.in_settings() & ships_a_view & (Some(row.program) != account_view)
        });
        for row in account_group {
            let id = format!("account-view/{}", crate::runtime::slug(row.program));
            rows = rows.child(self.menu_row(id, row.label.clone(), opens(row.program, None), ink));
        }
        let states = self.drawn.read(cx).get().menu.clone();
        let quickchat = states
            .map(|states| self.quickchat_agent(&states.quickchat, &states.session.chain, ink, cx));
        rows = rows.children(quickchat);
        if bar.debug {
            rows = rows.child(self.menu_row(
                "account-memory",
                "Memory",
                self.closing(menu, self.on_windows(|windows, cx| windows.open_memory(cx))),
                ink,
            ));
        }
        rows = rows.child(self.menu_row(
            "copy-account",
            "Copy account number",
            move |cx| {
                cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(number.to_string()))
            },
            ink,
        ));
        rows = rows
            .child(self.menu_row(
                "add-device",
                "Add a device…",
                {
                    let open = self.overlaying(|overlays, cx| overlays.open(Overlay::Approve, cx));
                    let forget = self.on_account(Account::approve_open);
                    move |cx: &mut App| {
                        open(cx);
                        forget(cx);
                    }
                },
                ink,
            ))
            .child(self.menu_row(
                "recovery-key",
                "Make a recovery key…",
                self.closing(menu, self.on_account(Account::recovery_key_make)),
                ink,
            ));
        if words_to_move {
            rows = rows.child(self.menu_row(
                "recovery-key-move",
                "Move your recovery key…",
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
                    .child(sans(500, 16.).child(words("name", name)))
                    .child(
                        mono(400, 12.)
                            .text_color(ink.muted)
                            .child(words("detail", detail)),
                    )
                    .child(
                        sans(400, 13.)
                            .text_color(ink.muted)
                            .child(words("key", "This device's key, kept by the system")),
                    ),
            )
            .child(div().h(px(1.)).mb(px(6.)).bg(ink.line))
            .child(
                div()
                    .id("account-actions")
                    .control(Role::Menu, "Account actions")
                    .flex()
                    .flex_col()
                    .child(rows)
                    .child(div().h(px(1.)).my(px(6.)).bg(ink.line))
                    .child(div().child(self.menu_row(
                        "lock",
                        "Lock",
                        self.closing(menu, self.on_account(Account::lock)),
                        ink,
                    ))),
            );
        self.popover(Popover::Account, 300., body, ink, window, cx)
    }

    fn role_view(&self, role: &str, cx: &App) -> Option<&'static str> {
        let drawn = self.drawn.read(cx).get();
        let node = drawn.menu.as_ref()?.chain.node.as_ref()?;
        let program = crate::runtime::intern(node.roles.bound(role).ok()?);
        let ships_a_view = |row: &&crate::runtime::RailRow| {
            row.program == program && row.ships == crate::runtime::Ships::View
        };
        drawn
            .bar
            .rows
            .iter()
            .find(ships_a_view)
            .map(|row| row.program)
    }

    fn quickchat_agent(
        &self,
        choice: &QuickchatChoice,
        chain: &str,
        ink: &Ink,
        cx: &mut Context<Self>,
    ) -> Div {
        let said = |id: &'static str, text: SharedString, color: Hsla| {
            div().px(px(16.)).py(px(8.)).child(
                sans(400, 13.)
                    .id(id)
                    .control(Role::Label, text.clone())
                    .text_color(color)
                    .child(text),
            )
        };
        let agents = match &choice.answering {
            None => {
                let reading = "Reading the agents that answer you…".into();
                return said("account-quickchat/reading", reading, ink.muted);
            }
            Some(Err(why)) => {
                let unread = format!("The agents that answer you could not be read: {why}");
                return said("account-quickchat/unread", unread.into(), ink.danger);
            }
            Some(Ok(agents)) => agents.clone(),
        };
        if agents.is_empty() {
            let none = "No agent on this network answers you yet.".into();
            return said("account-quickchat/none", none, ink.muted);
        }
        let chosen = (agents.iter())
            .find(|agent| Some(agent.number) == choice.chosen)
            .map_or_else(|| "Choose…".to_owned(), |agent| agent.name.clone());
        let open = self.quickchat_open;
        let surface = ink.surface;
        let field = crate::a11y::keyboard(
            sans(400, 14.)
                .id("account-quickchat")
                .control(Role::ComboBox, "Quickchat agent")
                .h(px(36.))
                .px(px(16.))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(12.))
                .cursor_pointer()
                .hover(move |style| style.bg(surface))
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                    cx.stop_propagation();
                    this.quickchat_open = !this.quickchat_open;
                    cx.notify();
                }))
                .child("Quickchat agent")
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .px(px(8.))
                        .h(px(26.))
                        .border_1()
                        .border_color(ink.strong)
                        .text_color(ink.ink)
                        .child(words("account-quickchat/chosen", chosen))
                        .child(sans(400, 11.).text_color(ink.muted).child(match open {
                            true => "▴",
                            false => "▾",
                        })),
                ),
            ink.ink,
        );
        let options = open.then(|| {
            let options = agents.into_iter().map(|agent| {
                let on = Some(agent.number) == choice.chosen;
                let (prefs, chain, number) = (self.prefs.clone(), chain.to_owned(), agent.number);
                let pick = cx.listener(move |this, _: &ClickEvent, _, cx| {
                    cx.stop_propagation();
                    this.quickchat_open = false;
                    prefs.update(cx, |prefs, cx| {
                        prefs.set_quickchat_agent(&chain, number, cx)
                    });
                    cx.notify();
                });
                let name = SharedString::from(agent.name);
                crate::a11y::keyboard(
                    sans(if on { 500 } else { 400 }, 14.)
                        .id(SharedString::from(format!("account-quickchat/{number}")))
                        .control(Role::ListBoxOption, name.clone())
                        .aria_selected(on)
                        .h(px(32.))
                        .pl(px(28.))
                        .pr(px(16.))
                        .flex()
                        .items_center()
                        .cursor_pointer()
                        .text_color(match on {
                            true => ink.ink,
                            false => ink.muted,
                        })
                        .hover(move |style| style.bg(surface))
                        .on_click(pick)
                        .child(name),
                    ink.ink,
                )
            });
            div()
                .id("account-quickchat/options")
                .control(Role::ListBox, "Quickchat agents")
                .flex()
                .flex_col()
                .children(options)
        });
        let hint = sans(400, 12.)
            .px(px(16.))
            .pb(px(6.))
            .text_color(ink.muted)
            .child("New quickchats on this network start with this agent.");
        div()
            .flex()
            .flex_col()
            .child(field)
            .children(options)
            .child(hint)
    }

    pub(super) fn network_menu(
        &self,
        narrow: bool,
        ink: &Ink,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(states) = self.drawn.read(cx).get().menu.clone() else {
            return div().into_any_element();
        };
        let session = &states.session;
        let surface = ink.surface;
        let overlays = self.overlays.clone();
        let item = |id: SharedString, role: Role, name: String, run: Box<dyn Fn(&mut App)>| {
            let overlays = overlays.clone();
            let run = std::cell::Cell::new(Some(run));
            crate::a11y::keyboard(
                div()
                    .id(id)
                    .control(role, SharedString::from(name))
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
        let networks = networks_of(&states.known, session);
        let rows: Vec<_> = networks
            .iter()
            .map(|network| {
                let current = network.current();
                let node = network.node_in_use();
                let name = match current {
                    true => format!("{} (current)", network.label()),
                    false => network.label(),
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
                            sans(500, 15.)
                                .text_color(ink.ink)
                                .truncate()
                                .child(network.name.clone()),
                        )
                        .when_some(network.chain_told_apart(), |column, chain| {
                            column
                                .child(sans(400, 12.).text_color(ink.muted).truncate().child(chain))
                        }),
                )
                .child(
                    mono(400, 13.)
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_color(ink.muted)
                        .child(node.host().to_owned()),
                )
                .child(mono(400, 12.).text_color(ink.muted).child(if current {
                    "Current"
                } else {
                    ""
                }))
            })
            .collect();
        let tail = SWITCHER_TAIL.map(|action| {
            let (id, label) = match action {
                NetworkAction::Manage => ("network-menu/manage", "Manage networks…"),
                _ => ("network-menu/add", "Add a network…"),
            };
            item(
                id.into(),
                Role::MenuItem,
                label.into(),
                Box::new(self.on_network(action)),
            )
            .child(
                sans(500, 14.)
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
        let count = networks.len();
        let body = div()
            .flex()
            .flex_col()
            .child(
                mono(400, 12.)
                    .px(px(16.))
                    .py(px(12.))
                    .text_color(ink.muted)
                    .child(format!("Networks · {count}")),
            )
            .children(rows)
            .child(
                div()
                    .flex()
                    .px(px(16.))
                    .py(px(12.))
                    .gap(px(8.))
                    .border_t_1()
                    .border_color(ink.line)
                    .children(tail),
            );
        if self.alone(cx) {
            return self.alone_card("network-menu", Role::Menu, "Networks", body, ink);
        }
        self.hanging(
            "network-menu",
            Role::Menu,
            "Networks",
            super::Hang::From(Anchor::TopLeft),
            if narrow { 300. } else { 400. },
            body,
            ink,
            cx,
        )
    }
}

fn comma_grouped_count(number: u64) -> String {
    let digits = number.to_string();
    let mut out = String::new();
    for (nth, digit) in digits.chars().enumerate() {
        if nth > 0 && (digits.len() - nth).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

fn short_hex(bytes: &[u8]) -> String {
    let hex = noded_client::hex::hex_encode(bytes);
    match hex.len() > 14 {
        true => format!("{}…{}", &hex[..8], &hex[hex.len() - 4..]),
        false => hex,
    }
}

fn node_facts(
    node: &crate::backend::NodeStatus,
    block_age: i64,
    answering: bool,
) -> Vec<(&'static str, String, bool)> {
    let mut facts = vec![("Height", comma_grouped_count(node.height), true)];
    if answering {
        let last = match block_age {
            ..=0 => "just now".to_owned(),
            age => format!("{} ago", ago(age)),
        };
        facts.push(("Last block", last, false));
    }
    facts.push((
        "Block time",
        format!("{:.1} s", node.block_time_ms as f64 / 1000.),
        false,
    ));
    let (into, of) = epoch_into(node);
    facts.extend([
        ("Epoch", format!("{} · {into} / {of}", node.epoch), true),
        ("Tip", short_hex(&node.tip), true),
        ("State root", short_hex(&node.root.0), true),
        ("Node identity", short_hex(&node.identity), true),
        ("Contract version", node.contract.to_string(), true),
        ("Chain founded", founding_timestamp_as_day(node.time), false),
    ]);
    facts
}

fn epoch_into(node: &crate::backend::NodeStatus) -> (u64, u64) {
    match node.epoch_length {
        0 => (0, 0),
        length => ((node.height + 1) % length, length),
    }
}

fn epoch_share(node: &crate::backend::NodeStatus) -> f32 {
    match epoch_into(node) {
        (_, 0) => 0.,
        (into, of) => into as f32 / of as f32,
    }
}

fn last_heard(height: u64, heard_age: i64) -> String {
    format!(
        "Last heard at block {}, {} ago. The numbers below are what it said then.",
        comma_grouped_count(height),
        ago(heard_age)
    )
}

fn ago(seconds: i64) -> String {
    match seconds.max(0) {
        seconds @ ..60 => format!("{seconds}s"),
        seconds @ 60..3_600 => format!("{}m", seconds / 60),
        seconds @ 3_600..86_400 => format!("{}h", seconds / 3_600),
        seconds => format!("{}d", seconds / 86_400),
    }
}

fn founding_timestamp_as_day(time: u64) -> String {
    crate::runtime::day(match time > 100_000_000_000 {
        true => time / 1000,
        false => time,
    })
}

#[cfg(test)]
mod tests {
    use super::{
        ago, comma_grouped_count, epoch_into, founding_timestamp_as_day, last_heard, node_facts,
        short_hex,
    };

    #[test]
    fn node_numbers_read_short() {
        assert_eq!(comma_grouped_count(6230), "6,230");
        assert_eq!(comma_grouped_count(999), "999");
        assert_eq!(comma_grouped_count(1_000_000), "1,000,000");
        assert_eq!(short_hex(&[0xab; 32]), "abababab…abab");
        assert_eq!(short_hex(&[1, 2]), "0102");
        assert_eq!(founding_timestamp_as_day(0), "1 Jan 1970");
        assert_eq!(founding_timestamp_as_day(1_790_121_600), "23 Sep 2026");
        assert_eq!(founding_timestamp_as_day(1_790_121_600_000), "23 Sep 2026");
    }

    fn node() -> crate::backend::NodeStatus {
        crate::backend::NodeStatus {
            network: "testkit".into(),
            time: 1_790_121_600_000,
            block_time_ms: 1000,
            epoch_length: 64,
            height: 4295,
            tip: [0xb2; 32],
            root: abi::Root([0x41; 32]),
            epoch: 67,
            identity: vec![0x24; 32],
            contract: 1,
            genesis: [0; 32],
            roles: crate::backend::test_roles(),
        }
    }

    #[test]
    fn the_popover_says_what_nodes_says() {
        let facts: Vec<(&str, String)> = node_facts(&node(), 0, true)
            .into_iter()
            .map(|(key, value, _)| (key, value))
            .collect();
        let expected = [
            ("Height", "4,295"),
            ("Last block", "just now"),
            ("Block time", "1.0 s"),
            ("Epoch", "67 · 8 / 64"),
            ("Tip", "b2b2b2b2…b2b2"),
            ("State root", "41414141…4141"),
            ("Node identity", "24242424…2424"),
            ("Contract version", "1"),
            ("Chain founded", "23 Sep 2026"),
        ];
        let expected: Vec<(&str, String)> = expected
            .iter()
            .map(|(key, value)| (*key, value.to_string()))
            .collect();
        assert_eq!(facts, expected);
        let closed = crate::backend::NodeStatus {
            height: 4351,
            epoch: 68,
            ..node()
        };
        assert_eq!(epoch_into(&closed), (0, 64));
    }

    #[test]
    fn a_node_not_answering_says_when_it_was_last_heard() {
        let keys: Vec<&str> = node_facts(&node(), 38, false)
            .into_iter()
            .map(|(key, _, _)| key)
            .collect();
        assert!(!keys.contains(&"Last block"), "{keys:?}");
        assert_eq!(
            last_heard(4295, 38),
            "Last heard at block 4,295, 38s ago. The numbers below are what it said then."
        );
        assert_eq!(node_facts(&node(), 13, true)[1].1, "13s ago");
        assert!(last_heard(4295, 150).starts_with("Last heard at block 4,295, 2m ago."));
        assert_eq!(ago(-1), "0s");
    }
}
