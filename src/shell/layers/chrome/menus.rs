//! The bar's drop-down menus: the node's status (height, epoch, hashes, the network's other nodes),
//! the account on this network (inviting someone, its settings and views, a device, Lock), and
//! the networks this device knows, one row each. Plus the formatters they read by.

use super::{Chrome, CopyRow};
use crate::a11y::Control as _;
use crate::backend::Retype;
use crate::shell::entities::{
    Account, ChromeDrawn, MenuStates, NodeStates, Overlay, Popover, Session,
};
use crate::shell::ink::{self, Ink, mono, sans, words};
use crate::shell::status_bar::pulse;
use ducktape_host::locale::{Tongue, Words};
use ducktape_host::session::{KnownNetwork, Link, NetworkAction, Standing, Surface, switcher_tail};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use noded_client::endpoint::has_address;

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
        let chain = &states.chain;
        let ok = states.link == Link::Connected;
        let retry = match &states.own_node {
            Some(down) => down.press().map(|label| label.said(t)),
            None => (!ok).then(|| t.says("Retry now", "지금 다시 시도")),
        };
        let placed = crate::backend::placed(&states.network, &states.connected_rpc);
        let now = crate::runtime::notify::wall();
        let (block_age, heard_age) = (now - chain.block_seen, now - chain.heard);
        let row = |key: Fact, value: Told| {
            let id = key.id();
            let value_id = SharedString::from(format!("{id}/value"));
            let (code, value) = match value {
                Told::Words(said) => (false, words(value_id, said).into_any_element()),
                Told::Number(said) => (true, words(value_id, said).into_any_element()),
                Told::Hex(whole) => {
                    let (said, shown) = (key.said(t), short_hex(&whole));
                    let name = t.says(
                        format!("Copy {said}, {shown}"),
                        format!("{said} {shown} 복사"),
                    );
                    let value = ink::copyable(value_id, Words::as_is(shown), whole, ink);
                    (true, value.named(name).into_any_element())
                }
            };
            div()
                .flex()
                .justify_between()
                .items_baseline()
                .px(px(16.))
                .py(px(7.))
                .child(
                    sans(400, 13.)
                        .text_color(ink.muted)
                        .child(words(id, key.said(t))),
                )
                .child(
                    match code {
                        true => mono(400, 13.),
                        false => sans(400, 13.),
                    }
                    .text_color(ink.ink)
                    .child(value),
                )
        };
        let mut rows = vec![];
        if let Some(node) = &chain.node {
            for (key, value) in node_facts(node, block_age, ok, t) {
                rows.push(row(key, value));
                if key == Fact::Epoch {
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
                        .child(words("last-heard", last_heard(node.height, heard_age, t))),
                ),
            ),
            _ => None,
        };
        let copy = has_address(&states.connected_rpc).then(|| {
            let row = CopyRow {
                id: "copy-node".into(),
                label: t.says("Copy node address", "노드 주소 복사"),
                text: states.connected_rpc.clone(),
                ink: *ink,
            };
            row.into_any_element()
        });
        let retry = retry.map(|label| {
            let press = self.on_session(Session::poll_now);
            let row = self.menu_row("node-retry", label, press, ink);
            row.into_any_element()
        });
        let view = states.view.map(|view| {
            let net = self.net.clone();
            let row = self.menu_row(
                "node-view",
                t.says("This node…", "이 노드…"),
                self.closing(
                    Overlay::Menu(Popover::Node),
                    self.on_windows(move |windows, cx| {
                        windows.open_view(&net, view, Some("here"), cx)
                    }),
                ),
                ink,
            );
            row.into_any_element()
        });
        let others = self.other_nodes(&states.networks, ink, t).into_iter();
        let actions = (retry.into_iter().chain(copy).chain(view))
            .chain(others.map(IntoElement::into_any_element))
            .collect::<Vec<_>>();
        let facts = div()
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
                            .child(sans(500, 15.).child(words("sync", how_the_node_is(&states, t))))
                            .child(
                                mono(400, 12.)
                                    .text_color(ink.muted)
                                    .child(words("node", Words::as_is(placed))),
                            ),
                    ),
            )
            .children(heard)
            .child(div().h(px(1.)).mb(px(6.)).bg(ink.line))
            .children(rows);
        let body = match (actions.is_empty(), chain.node.is_some()) {
            (true, true) => facts.into_any_element(),
            (true, false) => {
                let facts = (facts.id("node-facts"))
                    .control(Role::Group, t.says("Node facts", "노드 정보"))
                    .focusable()
                    .tab_stop(true);
                crate::a11y::focus_shown(facts, ink.ink).into_any_element()
            }
            (false, _) => {
                let menu = div()
                    .id("node-actions")
                    .control(Role::Menu, t.says("Node actions", "노드 작업"))
                    .flex()
                    .flex_col()
                    .children(actions);
                facts
                    .child(div().h(px(1.)).my(px(6.)).bg(ink.line))
                    .child(menu)
                    .into_any_element()
            }
        };
        self.popover(Popover::Node, 340., body, ink, window, cx)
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
        let t = Tongue::of(cx);
        let ChromeDrawn { bar, menu } = self.drawn.read(cx).get().clone();
        let Some(MenuStates::Account {
            retype,
            view: account_view,
            others,
        }) = menu
        else {
            return div().into_any_element();
        };
        let Standing::Account(number, name) = bar.standing else {
            return div().into_any_element();
        };
        let detail = t.says(
            format!("account {number} · {}", bar.network),
            format!("계정 {number} · {}", bar.network),
        );
        let menu = Overlay::Menu(Popover::Account);
        let opens = |program: &'static str, route: Option<&'static str>| {
            let net = self.net.clone();
            self.closing(
                menu,
                self.on_windows(move |windows, cx| windows.open_view(&net, program, route, cx)),
            )
        };
        let mut rows = div().flex().flex_col();
        if let Some(view) = account_view {
            let sections = [
                (
                    "account-invite",
                    t.says("Invite someone…", "사람 초대…"),
                    "invites",
                ),
                (
                    "account-view",
                    t.says("Account settings", "계정 설정"),
                    "account",
                ),
            ];
            for (id, label, route) in sections {
                rows = rows.child(self.menu_row(id, label, opens(view, Some(route)), ink));
            }
        }
        for (program, label) in others {
            let id = format!("account-view/{}", crate::runtime::slug(program));
            let label = label.said(t);
            rows = rows.child(self.menu_row(id, label, opens(program, None), ink));
        }
        if bar.debug {
            rows = rows.child(self.menu_row(
                "account-memory",
                t.says("Memory", "메모리"),
                self.closing(menu, self.on_windows(|windows, cx| windows.open_memory(cx))),
                ink,
            ));
        }
        rows = rows.child(CopyRow {
            id: "copy-account".into(),
            label: t.says("Copy account number", "계정 번호 복사"),
            text: number.to_string(),
            ink: *ink,
        });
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
                t.says("Make recovery words…", "복구 단어 만들기…"),
                self.closing(menu, self.on_account(Account::back_up)),
                ink,
            ));
        if let Some(retype) = retype {
            let label = match retype {
                Retype::OpenMessages => t.says(
                    "Open messages with your recovery words…",
                    "복구 단어로 메시지도 열 수 있게 하기…",
                ),
                Retype::Move => t.says(
                    "Register your recovery words again…",
                    "복구 단어 다시 등록…",
                ),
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
                    .child(sans(500, 16.).child(words("name", Words::as_is(name))))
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

    pub(super) fn network_menu(
        &self,
        narrow: bool,
        ink: &Ink,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = Tongue::of(cx);
        let Some(MenuStates::Networks(networks)) = self.drawn.read(cx).get().menu.clone() else {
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
                    true => t.says(
                        format!("{} (current)", network.label()),
                        format!("{}(현재)", network.label()),
                    ),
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
                .aria_description(node.host().to_owned())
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
                .child(
                    mono(400, 12.)
                        .text_color(ink.muted)
                        .children(current.then(|| t.says("Current", "현재"))),
                )
            })
            .collect();
        let tail = switcher_tail().into_iter().map(|action| {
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
                label.clone(),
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
        let tail: Vec<_> = tail.collect();
        let count = networks.len();
        let body = div()
            .flex()
            .flex_col()
            .child(
                mono(400, 12.)
                    .px(px(16.))
                    .py(px(12.))
                    .text_color(ink.muted)
                    .child(words(
                        "network-menu/count",
                        t.says(format!("Networks · {count}"), format!("네트워크 · {count}")),
                    )),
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
        if self.alone(cx) {
            return self.alone_card(
                "network-menu",
                Role::Menu,
                t.says("Networks", "네트워크"),
                body,
                ink,
                cx,
            );
        }
        let body = self.menu_rows("network-menu", [body], window, cx);
        self.hanging(
            "network-menu",
            Role::Menu,
            t.says("Networks", "네트워크"),
            super::Hang::From(Anchor::TopLeft),
            if narrow { 300. } else { 400. },
            body,
            ink,
            window,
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

fn short_hex(hex: &str) -> String {
    match hex.len() > 14 {
        true => format!("{}…{}", &hex[..8], &hex[hex.len() - 4..]),
        false => hex.to_owned(),
    }
}

/// What the node popover tells of a node, one row each.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fact {
    Height,
    LastBlock,
    BlockTime,
    Epoch,
    Tip,
    StateRoot,
    NodeIdentity,
    ContractVersion,
    ChainFounded,
}

impl Fact {
    fn id(self) -> &'static str {
        match self {
            Fact::Height => "height",
            Fact::LastBlock => "last-block",
            Fact::BlockTime => "block-time",
            Fact::Epoch => "epoch",
            Fact::Tip => "tip",
            Fact::StateRoot => "state-root",
            Fact::NodeIdentity => "node-identity",
            Fact::ContractVersion => "contract-version",
            Fact::ChainFounded => "chain-founded",
        }
    }

    fn said(self, t: Tongue) -> Words {
        match self {
            Fact::Height => t.says("Height", "높이"),
            Fact::LastBlock => t.says("Last block", "마지막 블록"),
            Fact::BlockTime => t.says("Block time", "블록 시간"),
            Fact::Epoch => t.says("Epoch", "에포크"),
            Fact::Tip => t.says("Tip", "최신 블록"),
            Fact::StateRoot => t.says("State root", "상태 루트"),
            Fact::NodeIdentity => t.says("Node identity", "노드 식별자"),
            Fact::ContractVersion => t.says("Contract version", "계약 버전"),
            Fact::ChainFounded => t.says("Chain founded", "체인 시작일"),
        }
    }
}

/// How a fact is told: in words, as a number, or as hex, which is read by its ends and copied whole.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Told {
    Words(Words),
    Number(Words),
    Hex(String),
}

fn node_facts(
    node: &crate::backend::NodeStatus,
    block_age: i64,
    answering: bool,
    t: Tongue,
) -> Vec<(Fact, Told)> {
    let number = |said: String| Told::Number(Words::as_is(said));
    let hex = |bytes: &[u8]| Told::Hex(noded_client::hex::hex_encode(bytes));
    let mut facts = vec![(Fact::Height, number(comma_grouped_count(node.height)))];
    if answering {
        let last = match block_age {
            ..=0 => t.says("just now", "방금"),
            age => t.says(
                format!("{} ago", ago(age, t)),
                format!("{} 전", ago(age, t)),
            ),
        };
        facts.push((Fact::LastBlock, Told::Words(last)));
    }
    let seconds = format!("{:.1}", node.block_time_ms as f64 / 1000.);
    facts.push((
        Fact::BlockTime,
        Told::Words(t.says(format!("{seconds} s"), format!("{seconds}초"))),
    ));
    let (into, of) = epoch_into(node);
    let epoch = format!("{} · {into} / {of}", node.epoch);
    facts.extend([
        (Fact::Epoch, number(epoch)),
        (Fact::Tip, hex(&node.tip)),
        (Fact::StateRoot, hex(&node.root.0)),
        (Fact::NodeIdentity, hex(&node.identity)),
        (Fact::ContractVersion, number(node.contract.to_string())),
        (
            Fact::ChainFounded,
            Told::Words(founding_timestamp_as_day(node.time, t)),
        ),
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

fn last_heard(height: u64, heard_age: i64, t: Tongue) -> Words {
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

fn ago(seconds: i64, t: Tongue) -> String {
    let (count, unit) = match seconds.max(0) {
        seconds @ ..60 => (seconds, t.says("s", "초")),
        seconds @ 60..3_600 => (seconds / 60, t.says("m", "분")),
        seconds @ 3_600..86_400 => (seconds / 3_600, t.says("h", "시간")),
        seconds => (seconds / 86_400, t.says("d", "일")),
    };
    format!("{count}{unit}")
}

fn how_the_node_is(states: &NodeStates, t: Tongue) -> Words {
    match (&states.own_node, &states.link) {
        (Some(down), _) => down.state(t),
        (None, Link::Connected) => t.says("In sync", "동기화됨"),
        (None, Link::Reconnecting) => t.says("Reconnecting", "다시 연결하는 중"),
        (None, Link::Offline | Link::Disconnected(_) | Link::Down(_)) => {
            t.says("Disconnected", "연결 끊김")
        }
    }
}

pub(super) fn node_words_stand_for(states: &NodeStates, now: i64) -> Option<i64> {
    states.chain.node.as_ref()?;
    let since = match states.link {
        Link::Connected => states.chain.block_seen,
        _ => states.chain.heard,
    };
    Some(ago_stands_for(now - since))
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

fn founding_timestamp_as_day(time: u64, t: Tongue) -> Words {
    crate::runtime::day(
        match time > 100_000_000_000 {
            true => time / 1000,
            false => time,
        },
        t,
    )
}

#[cfg(test)]
mod tests {
    use super::{
        Fact, Told, ago, ago_stands_for, comma_grouped_count, epoch_into,
        founding_timestamp_as_day, last_heard, node_facts, short_hex,
    };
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
    fn node_numbers_read_short() {
        assert_eq!(comma_grouped_count(6230), "6,230");
        assert_eq!(comma_grouped_count(999), "999");
        assert_eq!(comma_grouped_count(1_000_000), "1,000,000");
        assert_eq!(short_hex(&"ab".repeat(32)), "abababab…abab");
        assert_eq!(short_hex("0102"), "0102");
        assert_eq!(founding_timestamp_as_day(0, Tongue::ENGLISH), "1 Jan 1970");
        assert_eq!(
            founding_timestamp_as_day(1_790_121_600, Tongue::ENGLISH),
            "23 Sep 2026"
        );
        assert_eq!(
            founding_timestamp_as_day(1_790_121_600_000, Tongue::ENGLISH),
            "23 Sep 2026"
        );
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

    fn told(facts: Vec<(Fact, Told)>) -> Vec<(Fact, String)> {
        let read = |value| match value {
            Told::Words(said) | Told::Number(said) => said.to_string(),
            Told::Hex(whole) => short_hex(&whole),
        };
        let facts = facts.into_iter();
        facts.map(|(fact, value)| (fact, read(value))).collect()
    }

    #[test]
    fn the_popover_says_what_nodes_says() {
        let expected = [
            (Fact::Height, "4,295"),
            (Fact::LastBlock, "just now"),
            (Fact::BlockTime, "1.0 s"),
            (Fact::Epoch, "67 · 8 / 64"),
            (Fact::Tip, "b2b2b2b2…b2b2"),
            (Fact::StateRoot, "41414141…4141"),
            (Fact::NodeIdentity, "24242424…2424"),
            (Fact::ContractVersion, "1"),
            (Fact::ChainFounded, "23 Sep 2026"),
        ];
        let expected = expected.map(|(fact, value)| (fact, value.to_owned()));
        let facts = told(node_facts(&node(), 0, true, Tongue::ENGLISH));
        assert_eq!(facts, expected);
        let korean = told(node_facts(&node(), 0, true, Tongue::brought("ko")));
        assert_eq!(korean[1], (Fact::LastBlock, "방금".to_owned()));
        assert_eq!(korean[2], (Fact::BlockTime, "1.0초".to_owned()));
        assert_eq!(Fact::Height.said(Tongue::brought("ko")), "높이");
        let closed = crate::backend::NodeStatus {
            height: 4351,
            epoch: 68,
            ..node()
        };
        assert_eq!(epoch_into(&closed), (0, 64));
    }

    #[test]
    fn a_node_not_answering_says_when_it_was_last_heard() {
        let facts = told(node_facts(&node(), 38, false, Tongue::ENGLISH));
        assert!(facts.iter().all(|(fact, _)| *fact != Fact::LastBlock));
        assert_eq!(
            last_heard(4295, 38, Tongue::ENGLISH),
            "Last heard at block 4,295, 38s ago. The numbers below are what it said then."
        );
        assert_eq!(
            told(node_facts(&node(), 13, true, Tongue::ENGLISH))[1].1,
            "13s ago"
        );
        assert!(
            last_heard(4295, 150, Tongue::ENGLISH)
                .starts_with("Last heard at block 4,295, 2m ago.")
        );
        assert_eq!(ago(-1, Tongue::ENGLISH), "0s");
    }
}
