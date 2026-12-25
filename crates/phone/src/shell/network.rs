//! One network's page over the Settings tab: going to it, its settings and nodes, what this phone checks on it, and
//! forgetting it, with the sheets a node's menu and forgetting open. A page and a sheet name their network by `key`.

use super::drawn::AccountDrawn;
use super::look::{self, Palette};
use super::sheet::{self, Sheet};
use super::{Page, Root, about, account, direct, join, networks, notifications};
use ducktape_host::a11y::Control as _;
use ducktape_host::backend::has_address;
use ducktape_host::haptics::Pressed as _;
use ducktape_host::locale::{Phrase, Tongue, Words};
use ducktape_host::runtime::intern;
use ducktape_host::session::{
    Direct, KnownNetwork, Link, NetworkAction, NetworkPage, SessionState, networks_of,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Div, FontWeight, InteractiveElement as _, IntoElement as _,
    ParentElement as _, Role, Stateful, StatefulInteractiveElement as _, Styled as _, Window, div,
    px, svg,
};

const HERO: f32 = 56.;

/// What names `network` while its page or sheet is open: its chain, else a node of it.
pub(super) fn key(network: &KnownNetwork) -> &'static str {
    let named = network.chain();
    intern(&named.unwrap_or_else(|| network.node().to_owned()))
}

/// How the network in hand fails to answer, while it does.
pub(super) fn trouble(network: &KnownNetwork, session: &SessionState, t: Tongue) -> Option<Words> {
    let link = network.current().then_some(&session.link)?;
    match link {
        Link::Reconnecting => Some(t.says(
            "Not answering, trying again",
            "응답이 없어 다시 연결하는 중",
        )),
        Link::Connected | Link::Offline | Link::Disconnected(_) | Link::Down(_) => {
            link.lost().map(|why| {
                t.says(
                    format!("Disconnected: {}", why.of(Tongue::English)),
                    format!("연결 끊김: {}", why.of(Tongue::Korean)),
                )
            })
        }
    }
}

/// How a page names the node at `url`: its address, or that only access info leads to it.
fn node_name(url: &str, t: Tongue) -> Words {
    match has_address(url) {
        true => Words::as_is(join::host_of(url).to_owned()),
        false => t.says("Node reached by access info", "접속 정보로 연결하는 노드"),
    }
}

/// A switch to one of the page's nodes: the node being reached, and the one last not reached and why.
struct Going {
    to: Option<String>,
    missed: Option<(String, Phrase)>,
}

impl Going {
    fn on(network: &KnownNetwork, drawn: &SessionState, failed: Option<&(String, Phrase)>) -> Self {
        let to = Some(&drawn.reaching).filter(|url| network.holds(url));
        let failed = failed.filter(|(url, _)| network.holds(url));
        let reach = Some(&drawn.unreached).filter(|said| !said.is_empty());
        let missed = match to {
            Some(url) => reach.map(|said| (url, said)),
            None => failed.map(|(url, why)| (url, reach.unwrap_or(why))),
        };
        Self {
            to: to.cloned(),
            missed: missed.map(|(url, why)| (url.clone(), why.clone())),
        }
    }

    fn reaching(&self, network: &KnownNetwork, t: Tongue) -> Option<Words> {
        let url = self.to.as_deref()?;
        let at = match has_address(url) {
            true => join::host_of(url).to_owned(),
            false => network.label(),
        };
        Some(join::reaching(&at, t))
    }

    fn is_to(&self, node: &str) -> bool {
        self.to.as_deref() == Some(node)
    }

    fn missed(&self, node: &str) -> Option<&Phrase> {
        let missed = self.missed.as_ref().filter(|(url, _)| url == node);
        missed.map(|(_, why)| why)
    }
}

impl Root {
    pub(super) fn known_network(&self, named: &str, cx: &App) -> Option<KnownNetwork> {
        let drawn = self.drawn.account(cx);
        networks_of(&drawn.known, &drawn.networks)
            .into_iter()
            .find(|network| key(network) == named)
    }

    fn drawn_network(&self, named: &str, cx: &App) -> Option<KnownNetwork> {
        let left = || self.network_left.clone().filter(|left| key(left) == named);
        self.known_network(named, cx).or_else(left)
    }

    pub(super) fn show_network(&mut self, named: &'static str, cx: &mut Context<Self>) {
        self.unreached = None;
        notifications::look_again(cx);
        let network = self.known_network(named, cx);
        if network.is_some_and(|network| network.current()) {
            let session = self.shared.session.clone();
            session.update(cx, |session, cx| session.hear_door(cx));
        }
        self.push_page(Page::Network(named), cx);
    }

    /// A switch that waits for a way to `node` to open while the page it was asked on is up.
    fn switch_on_page(&mut self, node: String, cx: &mut Context<Self>) {
        let session = self.shared.session.clone();
        session.update(cx, |session, cx| {
            if session.switch(node, cx) {
                session.waits_for_its_way(true, cx);
            }
        });
    }

    /// Whether the page on top is of the network `node` is of, so a switch to it is told there.
    pub(super) fn tells_of(&self, node: &str, cx: &App) -> bool {
        let Page::Network(named) = self.page(cx) else {
            return false;
        };
        let network = self.known_network(named, cx);
        network.is_some_and(|network| network.holds(node))
    }

    fn forget_network(&mut self, named: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        self.close_sheet(cx);
        let Some(network) = self.known_network(named, cx) else {
            return;
        };
        if self.page(cx) == Page::Network(named) {
            self.pop_page(cx);
        }
        if network.current() {
            (self.join.clone()).update(cx, |join, cx| join.start_over(window, cx));
        }
        let node = network.node().to_owned();
        self.network_left = Some(network);
        let session = self.shared.session.clone();
        session.update(cx, |session, cx| session.forget_network(&node, cx));
    }

    pub(super) fn network_page(
        &self,
        named: &'static str,
        ends_above: gpui_kit::Pixels,
        palette: Palette,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let network = self.drawn_network(named, cx)?;
        let t = Tongue::of(cx);
        let drawn = self.drawn.account(cx);
        let going = Going::on(&network, &drawn.networks, self.unreached.as_ref());
        let settings = self.shared.rail.read(cx).network_page();
        let settings = settings
            .filter(|_| network.current())
            .map(|page| settings_row(page, palette, cx));
        let body = div()
            .id("network")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .pb(ends_above)
            .child(hero(&network, &drawn.networks, palette, t))
            .children(switch(&network, &going, palette, cx))
            .child(div().h(px(1.)).bg(palette.border()))
            .children(notifications::whole(&network, palette, cx))
            .children(settings)
            .children(network.verifying.map(|on| verify(on, palette, cx)))
            .child(about::section(t.says("Nodes", "노드"), None, palette))
            .children(self.nodes(&network, drawn, &going, palette, cx))
            .child(forget(named, palette, cx));
        let back = cx.listener(|root, _, _, cx| root.pop_page(cx));
        let page = div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(look::header("network/back", back, palette, t))
            .child(body);
        Some(page)
    }

    fn nodes(
        &self,
        network: &KnownNetwork,
        drawn: &AccountDrawn,
        going: &Going,
        palette: Palette,
        cx: &Context<Self>,
    ) -> Vec<Stateful<Div>> {
        let view = self.shared.rail.read(cx).computers_page();
        let rows = |node: &ducktape_host::backend::RecentEndpoint| {
            let url = intern(&node.url);
            let in_use = network.in_hand.as_deref() == Some(url);
            if !in_use {
                return vec![other_node(url, network, going, palette, cx)];
            }
            let mut rows = vec![node_in_use(url, view, palette, cx)];
            rows.extend(reached_by(url, drawn, palette, Tongue::of(cx)));
            rows
        };
        network.nodes.iter().flat_map(rows).collect()
    }

    pub(super) fn forget_sheet(
        &self,
        named: &'static str,
        palette: Palette,
        cx: &Context<Self>,
    ) -> Option<(Words, AnyElement)> {
        let network = self.drawn_network(named, cx)?;
        let t = Tongue::of(cx);
        let name = network.label();
        let title = t.says(
            format!("Forget {name}?"),
            format!("{name} 네트워크를 잊을까요?"),
        );
        let (english, korean) = match network.current() {
            true => (
                format!("This phone leaves {name} and drops its nodes and notification choices."),
                format!(
                    "이 휴대폰이 {name} 네트워크에서 나가고, 저장해 둔 노드와 알림 설정을 지웁니다."
                ),
            ),
            false => (
                format!("This phone drops the nodes and notification choices it keeps for {name}."),
                format!("이 휴대폰에 저장해 둔 {name} 네트워크의 노드와 알림 설정을 지웁니다."),
            ),
        };
        let said = t.says(
            format!(
                "{english} The network, your account on it and this phone's key stay, so you can join again."
            ),
            format!(
                "{korean} 네트워크와 내 계정, 이 휴대폰의 키는 그대로 남아 언제든 다시 참여할 수 있습니다."
            ),
        );
        let forget = t.says("Forget this network", "이 네트워크 잊기");
        let forget = join::button(
            "forget/yes",
            forget,
            join::Kind::Danger,
            None,
            false,
            palette,
        )
        .w_full()
        .on_press(cx.listener(move |root, _, window, cx| root.forget_network(named, window, cx)));
        let cancel = t.says("Cancel", "취소");
        let cancel = join::button(
            "forget/cancel",
            cancel,
            join::Kind::Quiet,
            None,
            false,
            palette,
        )
        .w_full()
        .on_press(cx.listener(|root, _, _, cx| root.close_sheet(cx)));
        let said = look::text(look::SECONDARY, FontWeight::NORMAL, palette.muted())
            .mb(px(look::gap::BLOCK))
            .child(said);
        let body = div()
            .flex()
            .flex_col()
            .pt(px(look::gap::BLOCK))
            .pb(px(look::gap::SM))
            .px(px(look::GUTTER))
            .child(said)
            .child(forget)
            .child(cancel);
        let content = div()
            .child(sheet::title(title.clone(), palette))
            .child(body);
        Some((title, content.into_any_element()))
    }
}

fn hero(network: &KnownNetwork, session: &SessionState, palette: Palette, t: Tongue) -> Div {
    let name = network.label();
    let founded = (network.founded > 0).then(|| {
        let day = account::day(network.founded, t);
        let said = t.says(format!("Founded {day}"), format!("{day}에 만듦"));
        (said, palette.muted())
    });
    let trouble = trouble(network, session, t).map(|said| (said, palette.danger()));
    let under = trouble
        .or(founded)
        .map(|(said, ink)| look::text(look::SECONDARY, FontWeight::NORMAL, ink).child(said));
    let mark = networks::mark(&name, &network.mark, HERO, palette);
    let title = look::text(look::HEADING, FontWeight::MEDIUM, palette.foreground());
    let words = div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(look::gap::XXS))
        .child(title.child(Words::as_is(name)))
        .children(under);
    div()
        .flex()
        .items_center()
        .gap(px(look::gap::LG))
        .p(px(look::GUTTER))
        .child(mark)
        .child(words)
        .when(network.current(), |hero| {
            hero.child(account::badge(t.says("Current", "현재"), palette))
        })
}

fn switch(
    network: &KnownNetwork,
    going: &Going,
    palette: Palette,
    cx: &Context<Root>,
) -> Option<Div> {
    if network.current() {
        return None;
    }
    let t = Tongue::of(cx);
    let reaching = going.reaching(network, t);
    let busy = reaching.is_some();
    let label = reaching.unwrap_or_else(|| t.says("Switch to this network", "이 네트워크로 전환"));
    let node = network.node().to_owned();
    let press = cx.listener(move |root, _, _, cx| root.switch_on_page(node.clone(), cx));
    let button = join::button(
        "network/switch",
        label,
        join::Kind::Primary,
        None,
        busy,
        palette,
    )
    .w_full()
    .when(!busy, |button| button.on_press(press));
    let missed = going.missed.as_ref();
    let block = div()
        .flex()
        .flex_col()
        .gap(px(look::gap::SM))
        .px(px(look::GUTTER))
        .pb(px(look::GUTTER))
        .child(button)
        .children(missed.map(|(_, why)| unreached(why, palette, t)));
    Some(block)
}

fn unreached(why: &Phrase, palette: Palette, t: Tongue) -> Div {
    let said = why.of(t).clone();
    let alert = div()
        .id("network/unreached")
        .debug_selector(|| "network/unreached".to_owned())
        .control(Role::Alert, said.clone())
        .child(said);
    look::text(look::CAPTION, FontWeight::NORMAL, palette.danger()).child(alert)
}

fn settings_row(page: NetworkPage, palette: Palette, cx: &Context<Root>) -> Stateful<Div> {
    let t = Tongue::of(cx);
    let title = page.title(t);
    let holds = page.holds(t).map(|holds| account::caption(holds, palette));
    let icon = match page {
        NetworkPage::Settings(_) => "icons/sliders-horizontal.svg",
        NetworkPage::Logo(_) => "icons/image.svg",
    };
    let row = account::row("network/settings", icon, title.clone(), holds, palette);
    account::opens(row, title, palette).on_press(cx.listener(move |root, _, _, cx| {
        root.open(page.program(), cx);
    }))
}

fn verify(on: bool, palette: Palette, cx: &Context<Root>) -> Stateful<Div> {
    let t = Tongue::of(cx);
    let title = t.says("Verify everything", "모두 직접 확인");
    let said = t.says(
        "On: this phone checks everything itself, and downloads more. Off: it trusts this node.",
        "켜면 이 휴대폰이 모두 직접 확인하고, 더 많이 내려받습니다. 끄면 이 노드를 믿습니다.",
    );
    let said = Some(account::caption(said, palette));
    let icon = "icons/shield-check.svg";
    account::row("network/verification", icon, title.clone(), said, palette)
        .control(Role::Switch, title)
        .aria_toggled(on.into())
        .active(|style| style.opacity(look::PRESSED))
        .child(account::toggle(on, palette))
        .on_press(
            cx.listener(move |root, _, window, cx| {
                root.act(NetworkAction::Verify(!on), window, cx)
            }),
        )
}

fn node_id(url: &str) -> &'static str {
    intern(&format!("network/node/{url}"))
}

fn node_in_use(
    url: &'static str,
    view: Option<&'static str>,
    palette: Palette,
    cx: &Context<Root>,
) -> Stateful<Div> {
    let t = Tongue::of(cx);
    let name = node_name(url, t);
    let said = t.says("Its storage and traffic", "저장 공간과 통신량");
    let said = view.map(|_| account::caption(said, palette));
    let row = account::row(
        node_id(url),
        "icons/server.svg",
        name.clone(),
        said,
        palette,
    )
    .child(account::badge(t.says("In use", "사용 중"), palette));
    let Some(view) = view else { return row };
    account::opens(row, name, palette)
        .on_press(cx.listener(move |root, _, _, cx| root.open_at(view, "here", cx)))
}

fn reached_by(url: &str, drawn: &AccountDrawn, palette: Palette, t: Tongue) -> Vec<Stateful<Div>> {
    let direct = drawn.networks.direct.as_ref();
    let own = direct.filter(|direct| **direct == Direct::Open || !has_address(url));
    let heard = drawn.known.door(url);
    own.map(|direct| direct::rows(direct, heard, palette, t))
        .unwrap_or_default()
}

fn other_node(
    url: &'static str,
    network: &KnownNetwork,
    going: &Going,
    palette: Palette,
    cx: &Context<Root>,
) -> Stateful<Div> {
    let t = Tongue::of(cx);
    let name = node_name(url, t);
    let reaching = going.reaching(network, t).filter(|_| going.is_to(url));
    let reaching = reaching.map(|said| account::caption(said, palette));
    let missed = going.missed(url).map(|why| unreached(why, palette, t));
    let told = network.current() && (reaching.is_some() || missed.is_some());
    let said = told.then(|| {
        let said = div().flex().flex_col();
        said.children(reaching).children(missed)
    });
    let row = account::row(
        node_id(url),
        "icons/server.svg",
        name.clone(),
        said,
        palette,
    );
    let goes_with_its_network = network.nodes.len() == 1;
    if goes_with_its_network {
        return row;
    }
    let menu = svg()
        .path("icons/ellipsis.svg")
        .size(px(look::ICON_ROW))
        .flex_none()
        .text_color(palette.muted());
    row.child(menu)
        .control(Role::Button, name)
        .active(|style| style.opacity(look::PRESSED))
        .on_press(cx.listener(move |root, _, _, cx| root.show(Sheet::Node(url), cx)))
}

fn forget(named: &'static str, palette: Palette, cx: &Context<Root>) -> Stateful<Div> {
    let t = Tongue::of(cx);
    let title = t.says("Forget this network…", "이 네트워크 잊기…");
    let said = t.says(
        "Only on this phone. The network and your account stay.",
        "이 휴대폰에서만 지웁니다. 네트워크와 내 계정은 그대로입니다.",
    );
    let ink = palette.danger();
    account::row_with_lead(
        "network/forget",
        account::lead("icons/trash.svg", account::LEAD, ink),
        account::named(title.clone(), FontWeight::NORMAL, ink),
        Some(account::caption(said, palette)),
        palette,
    )
    .mt(px(look::gap::XL))
    .border_t_1()
    .control(Role::Button, title)
    .active(|style| style.opacity(look::PRESSED))
    .on_press(cx.listener(move |root, _, _, cx| root.show(Sheet::ForgetNetwork(named), cx)))
}

pub(super) fn node_sheet(
    url: &'static str,
    palette: Palette,
    cx: &Context<Root>,
) -> (Words, AnyElement) {
    let t = Tongue::of(cx);
    let name = node_name(url, t);
    let switch = t.says("Switch to this node", "이 노드로 전환");
    let icon = Some("icons/arrow-left-right.svg");
    let switch = sheet::row("node/switch", icon, switch, None, palette).on_press(cx.listener(
        move |root, _, _, cx| {
            root.close_sheet(cx);
            root.switch_on_page(url.to_owned(), cx);
        },
    ));
    let forget = t.says("Forget this node", "이 노드 잊기");
    let forget = sheet::danger_row("node/forget", "icons/trash.svg", forget, palette).on_press(
        cx.listener(move |root, _, window, cx| {
            root.close_sheet(cx);
            root.act(NetworkAction::Forget(url.to_owned()), window, cx);
        }),
    );
    let content = div()
        .child(sheet::title(name.clone(), palette))
        .child(switch)
        .child(forget);
    (name, content.into_any_element())
}
