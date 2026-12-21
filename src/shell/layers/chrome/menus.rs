//! The bar's drop-down menus: the node's status (height, epoch, hashes, the network's other nodes),
//! the account on this network (its settings and views, the quickchat agent, a device, Lock), and
//! the networks this device knows, one row each. Plus the formatters they read by.

use super::Chrome;
use crate::a11y::Control as _;
use crate::shell::entities::{Account, Founding, Overlay, Popover, Session};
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
        let t = ducktape_host::locale::Tongue::of(cx);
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
                .child(
                    sans(400, 13.)
                        .text_color(ink.muted)
                        .child(words(key, fact_label(key, t))),
                )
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
            for (key, value, code) in node_facts(node, block_age, ok, t) {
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
        let heard =
            match (ok, &chain.node) {
                (false, Some(node)) => Some(div().px(px(16.)).pb(px(10.)).child(
                    sans(400, 13.).text_color(ink.muted).child(last_heard(
                        node.height,
                        heard_age,
                        t,
                    )),
                )),
                _ => None,
            };
        let copy = {
            let url = session.connected_rpc.clone();
            self.menu_row(
                "copy-node",
                t.says("Copy node address", "노드 주소 복사"),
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
                                    Link::Connected => t.says("In sync", "동기화됨"),
                                    Link::Reconnecting => {
                                        t.says("Reconnecting", "다시 연결하는 중")
                                    }
                                    Link::Disconnected(_) => t.says("Disconnected", "연결 끊김"),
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
                    .control(Role::Menu, t.says("Node actions", "노드 작업"))
                    .flex()
                    .flex_col()
                    .children((!ok).then(|| {
                        self.menu_row(
                            "node-retry",
                            t.says("Retry now", "지금 다시 시도"),
                            self.on_session(Session::poll_now),
                            ink,
                        )
                    }))
                    .child(copy)
                    .children(self.role_view(abi::role::VALIDATORS, cx).map(|view| {
                        self.menu_row(
                            "node-view",
                            t.says("This node…", "이 노드…"),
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
                            t.says("Models on this node…", "이 노드의 모델…"),
                            move |cx| founding.update(cx, Founding::open_models),
                            ink,
                        )
                    })
                    .children(self.other_nodes(ink, cx)),
            );
        self.popover(Popover::Node, 340., body, ink, window, cx)
    }

    fn other_nodes(&self, ink: &Ink, cx: &mut Context<Self>) -> Vec<Stateful<Div>> {
        let t = ducktape_host::locale::Tongue::of(cx);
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
                    t.says(
                        format!("Use {}", node.host()),
                        format!("{} 사용", node.host()),
                    ),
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
        let t = ducktape_host::locale::Tongue::of(cx);
        let bar = self.drawn.read(cx).get().bar.clone();
        let Standing::Account(number, name) = bar.standing else {
            return div().into_any_element();
        };
        let detail = t.says(
            format!("account {number} · {}", bar.network),
            format!("계정 {number} · {}", bar.network),
        );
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
                t.says("Account settings", "계정 설정"),
                opens(view, Some("account")),
                ink,
            )
        }));
        let account_group = bar.rows.iter().filter(|row| {
            let ships_a_view = row.ships == crate::runtime::Ships::View;
            let in_settings = row.door == crate::runtime::Door::Settings;
            in_settings & ships_a_view & (Some(row.program) != account_view)
        });
        for row in account_group {
            let id = format!("account-view/{}", crate::runtime::slug(row.program));
            rows = rows.child(self.menu_row(id, row.label.clone(), opens(row.program, None), ink));
        }
        if bar.debug {
            rows = rows.child(self.menu_row(
                "account-memory",
                t.says("Memory", "메모리"),
                self.closing(menu, self.on_windows(|windows, cx| windows.open_memory(cx))),
                ink,
            ));
        }
        rows = rows.child(self.menu_row(
            "copy-account",
            t.says("Copy account number", "계정 번호 복사"),
            move |cx| {
                cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(number.to_string()))
            },
            ink,
        ));
        rows = rows
            .child(self.menu_row(
                "add-device",
                t.says("Add a device…", "기기 추가…"),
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
                t.says("Make a recovery key…", "복구 키 만들기…"),
                self.closing(menu, self.on_account(Account::recovery_key_make)),
                ink,
            ));
        if words_to_move {
            rows = rows.child(self.menu_row(
                "recovery-key-move",
                t.says("Move your recovery key…", "복구 키 옮기기…"),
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
                    .child(sans(400, 13.).text_color(ink.muted).child(words(
                        "key",
                        t.says(
                            "This device's key, kept by the system",
                            "시스템이 보관하는 이 기기의 키",
                        ),
                    ))),
            )
            .child(div().h(px(1.)).mb(px(6.)).bg(ink.line))
            .child(
                div()
                    .id("account-actions")
                    .control(Role::Menu, t.says("Account actions", "계정 작업"))
                    .flex()
                    .flex_col()
                    .child(rows)
                    .child(div().h(px(1.)).my(px(6.)).bg(ink.line))
                    .child(div().child(self.menu_row(
                        "lock",
                        t.says("Lock", "잠그기"),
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

    pub(super) fn network_menu(
        &self,
        narrow: bool,
        ink: &Ink,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = ducktape_host::locale::Tongue::of(cx);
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
                    t.says("Current", "현재")
                } else {
                    ""
                }))
            })
            .collect();
        let tail = SWITCHER_TAIL.map(|action| {
            let (id, label) = match action {
                NetworkAction::Manage => (
                    "network-menu/manage",
                    t.says("Manage networks…", "네트워크 관리…"),
                ),
                _ => (
                    "network-menu/add",
                    t.says("Add a network…", "네트워크 추가…"),
                ),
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
                    .child(t.says(format!("Networks · {count}"), format!("네트워크 · {count}"))),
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
            return self.alone_card(
                "network-menu",
                Role::Menu,
                t.says("Networks", "네트워크"),
                body,
                ink,
            );
        }
        self.hanging(
            "network-menu",
            Role::Menu,
            t.says("Networks", "네트워크"),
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
    t: ducktape_host::locale::Tongue,
) -> Vec<(&'static str, String, bool)> {
    let mut facts = vec![("Height", comma_grouped_count(node.height), true)];
    if answering {
        let last = match block_age {
            ..=0 => t.says("just now", "방금").to_owned(),
            age => t.says(
                format!("{} ago", ago(age, t)),
                format!("{} 전", ago(age, t)),
            ),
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

fn last_heard(height: u64, heard_age: i64, t: ducktape_host::locale::Tongue) -> String {
    let (height, age) = (comma_grouped_count(height), ago(heard_age, t));
    t.says(
        format!(
            "Last heard at block {height}, {age} ago. The numbers below are what it said then."
        ),
        format!(
            "{age} 전 블록 {height}에서 마지막으로 응답했습니다. 아래 숫자는 그때 알려 준 값입니다."
        ),
    )
}

fn fact_label(key: &'static str, t: ducktape_host::locale::Tongue) -> &'static str {
    let korean = match key {
        "Height" => "높이",
        "Last block" => "마지막 블록",
        "Block time" => "블록 시간",
        "Epoch" => "에포크",
        "Tip" => "최신 블록",
        "State root" => "상태 루트",
        "Node identity" => "노드 식별자",
        "Contract version" => "계약 버전",
        "Chain founded" => "체인 시작일",
        _ => key,
    };
    t.says(key, korean)
}

fn ago(seconds: i64, t: ducktape_host::locale::Tongue) -> String {
    let (count, unit) = match seconds.max(0) {
        seconds @ ..60 => (seconds, t.says("s", "초")),
        seconds @ 60..3_600 => (seconds / 60, t.says("m", "분")),
        seconds @ 3_600..86_400 => (seconds / 3_600, t.says("h", "시간")),
        seconds => (seconds / 86_400, t.says("d", "일")),
    };
    format!("{count}{unit}")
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
        let facts: Vec<(&str, String)> =
            node_facts(&node(), 0, true, ducktape_host::locale::Tongue::English)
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
        let keys: Vec<&str> =
            node_facts(&node(), 38, false, ducktape_host::locale::Tongue::English)
                .into_iter()
                .map(|(key, _, _)| key)
                .collect();
        assert!(!keys.contains(&"Last block"), "{keys:?}");
        assert_eq!(
            last_heard(4295, 38, ducktape_host::locale::Tongue::English),
            "Last heard at block 4,295, 38s ago. The numbers below are what it said then."
        );
        assert_eq!(
            node_facts(&node(), 13, true, ducktape_host::locale::Tongue::English)[1].1,
            "13s ago"
        );
        assert!(
            last_heard(4295, 150, ducktape_host::locale::Tongue::English)
                .starts_with("Last heard at block 4,295, 2m ago.")
        );
        assert_eq!(ago(-1, ducktape_host::locale::Tongue::English), "0s");
    }
}
