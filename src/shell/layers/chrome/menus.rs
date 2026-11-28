//! The bar's drop-down menus: the node's status (height, epoch, hashes),
//! the account (copy the number, add a device, a recovery key, Lock), and
//! the networks this device has reached, switched to without a trip through
//! Connect. Plus the number, hash and date formatters they read by.

use super::Chrome;
use crate::a11y::Control as _;
use crate::shell::entities::{Account, Founding, Overlay, Popover, Session};
use crate::shell::ink::{Ink, mono, sans, words};
use crate::shell::status_bar::pulse;
use ducktape_host::session::Link;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

impl Chrome {
    pub(super) fn node_menu(
        &self,
        ink: &Ink,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let link = self.session.read(cx).get().link.clone();
        let breath = pulse(&link, self.prefs.read(cx).get().motion, ink, window, cx);
        let (session, chain) = (self.session.read(cx).get(), self.chain.read(cx));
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
                    .child({
                        let founding = self.founding.clone();
                        self.menu_row(
                            "node-models",
                            "Models on this node…",
                            move |cx| founding.update(cx, Founding::open_models),
                            ink,
                        )
                    })
                    .child(self.menu_row(
                        "node-switch",
                        "Switch node…",
                        self.overlaying(|overlays, cx| overlays.open(Overlay::Network, cx)),
                        ink,
                    )),
            );
        self.popover(Popover::Node, 340., body, ink, window, cx)
    }

    pub(super) fn account_menu(
        &self,
        ink: &Ink,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (account, network) = (
            self.account.read(cx).get().account.clone(),
            self.session.read(cx).get().network.clone(),
        );
        let (name, number) = match &account {
            Some(Some((number, name))) => (name.clone(), Some(*number)),
            _ => ("Signed in".to_owned(), None),
        };
        let detail = match number {
            Some(number) => format!("account {number} · {network}"),
            None => network,
        };
        let menu = Overlay::Menu(Popover::Account);
        let account_view = self
            .chain
            .read(cx)
            .node
            .as_ref()
            .and_then(|node| node.roles.bound(abi::role::PROGRAMS).ok())
            .map(|program| crate::runtime::intern(program));
        let mut rows = div().flex().flex_col().children(account_view.map(|view| {
            self.menu_row(
                "account-view",
                "Account",
                self.closing(
                    menu,
                    self.on_windows(move |windows, cx| {
                        let page = crate::shell::entities::SettingsPage::View {
                            program: view,
                            route: Some("account"),
                        };
                        windows.open_settings(Some(page), cx)
                    }),
                ),
                ink,
            )
        }));
        if self.prefs.read(cx).get().debug {
            rows = rows.child(self.menu_row(
                "account-memory",
                "Memory",
                self.closing(menu, self.on_windows(|windows, cx| windows.open_memory(cx))),
                ink,
            ));
        }
        if let Some(number) = number {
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
                        let open =
                            self.overlaying(|overlays, cx| overlays.open(Overlay::Approve, cx));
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
                    .child(
                        div()
                            .child(self.menu_row(
                                "lock",
                                "Lock",
                                self.closing(menu, self.on_account(Account::lock)),
                                ink,
                            ))
                            .child(self.menu_row(
                                "disconnect",
                                "Switch node…",
                                self.overlaying(|overlays, cx| overlays.open(Overlay::Network, cx)),
                                ink,
                            )),
                    ),
            );
        self.popover(Popover::Account, 300., body, ink, window, cx)
    }

    pub(super) fn network_menu(
        &self,
        narrow: bool,
        ink: &Ink,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let session = self.session.read(cx).get();
        let surface = ink.surface;
        let overlays = self.overlays.entity().clone();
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
        let rows: Vec<_> = session
            .recent_endpoints
            .iter()
            .map(|entry| {
                let current = entry.url == session.connected_rpc;
                let name = match current {
                    true => format!("{} (current)", entry.label()),
                    false => entry.label(),
                };
                let network = entry.name();
                let separately = cfg!(not(target_arch = "wasm32"))
                    && crate::shell::apart::separable(entry, &session.chain).is_some();
                let apart = separately.then(|| {
                    let open = self.on_windows({
                        let url = entry.url.clone();
                        move |windows, cx| windows.open_apart(url.clone(), cx)
                    });
                    let overlays = overlays.clone();
                    crate::a11y::keyboard(
                        div()
                            .id(SharedString::from(format!(
                                "network-menu/apart/{}",
                                entry.url
                            )))
                            .control(
                                Role::Button,
                                SharedString::from(format!("Open {network} separately")),
                            )
                            .cursor_pointer()
                            .flex_shrink_0()
                            .child(sans(500, 13.).text_color(ink.ink).child("Open separately"))
                            .on_click(move |_, _, cx| {
                                cx.stop_propagation();
                                overlays.update(cx, |overlays, cx| {
                                    overlays.close(Overlay::Network, cx)
                                });
                                open(cx);
                            }),
                        ink.ink,
                    )
                });
                item(
                    SharedString::from(format!("network-menu/{}", entry.url)),
                    Role::MenuItemRadio,
                    name,
                    Box::new({
                        let url = entry.url.clone();
                        self.on_windows(move |windows, cx| windows.switch(url.clone(), cx))
                    }),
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
                        .child(sans(500, 15.).text_color(ink.ink).truncate().child(network))
                        .when(entry.other_chain, |column| {
                            column.child(sans(400, 12.).text_color(ink.muted).child("Other chain"))
                        }),
                )
                .child(
                    mono(400, 13.)
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_color(ink.muted)
                        .child(entry.host().to_owned()),
                )
                .child(mono(400, 12.).text_color(ink.muted).child(if current {
                    "Current"
                } else {
                    ""
                }))
                .when_some(apart, |row, apart| row.child(apart))
            })
            .collect();
        let add = item(
            "network-menu/add".into(),
            Role::MenuItem,
            "Add a network".into(),
            Box::new(self.on_windows(|windows, cx| windows.leave(cx))),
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
                .child("Add a network"),
        );
        let count = session.recent_endpoints.len();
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
                    .border_t_1()
                    .border_color(ink.line)
                    .child(add),
            );
        if self.alone(cx) {
            return self.alone_card("network-menu", Role::Menu, "Networks", body, ink);
        }
        self.hanging(
            "network-menu",
            Role::Menu,
            "Networks",
            Anchor::TopLeft,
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
