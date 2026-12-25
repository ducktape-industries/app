//! Settings › Networks' section for this computer's node of a network, run by the app or down and
//! started outside it (its state, Stop, Restart or what brings it back, why it failed, and the port
//! devices come in by from outside), and the switch that has the OS open the app at login.
use super::networks::eyebrow;
use super::setting;
use crate::shell::ink::{self, Ink, sans};
use ducktape_host::contract::Door;
use ducktape_host::locale::{Both, Tongue, Words};
use ducktape_host::session::{Down, LocalNodes, LocalNodesShown, NodeRun, StopWhy};
use gpui_kit::*;
use noded_client::endpoint::host_of;
use noded_client::wire::OnRouter;
use std::path::{Path, PathBuf};

const LOGIN: Both<&str> = Both::new("Open Ducktape at login", "로그인할 때 Ducktape 열기");
const LOGIN_HINT: Both<&str> = Both::new(
    "Opens Ducktape without a window when you log in, so a node that stopped while it was closed runs again.",
    "로그인하면 창 없이 Ducktape를 열어, 앱이 닫혀 있는 동안 멈춘 노드가 다시 돌아가게 합니다.",
);

type Act = fn(&mut LocalNodes, PathBuf, &mut Context<LocalNodes>);
type Offered = (Both<&'static str>, Act);

pub(super) fn login(shown: &LocalNodesShown, ink: &Ink, t: Tongue) -> Option<Div> {
    ducktape_host::contract::os().login_item()?;
    let on = matches!(shown.login, Some(Ok(true)));
    let switch = ink::switch(
        "settings/login",
        LOGIN.said(t),
        on,
        sent(move |nodes, cx| nodes.set_login(!on, cx)),
        ink,
    );
    let unread = match &shown.login {
        Some(Err(why)) => Some(ink::undone(
            "settings/login/refused",
            t.says(
                format!("Not done: {}", why.of(t)),
                format!("하지 못했습니다: {}", why.of(t)),
            ),
            ink.danger,
        )),
        _ => None,
    };
    let row = setting(LOGIN.said(t), LOGIN_HINT.said(t), switch, ink);
    Some(div().flex().flex_col().child(row).children(unread))
}

pub(super) fn unlisted(shown: &LocalNodesShown, ink: &Ink, t: Tongue) -> Option<Div> {
    let why = shown.unlisted.as_ref()?.of(t);
    let said = t.says(
        format!("This computer's nodes can't be read: {why}"),
        format!("이 컴퓨터의 노드를 읽지 못했습니다: {why}"),
    );
    Some(ink::note("settings/node/unlisted", said, ink.danger).py(px(8.)))
}

pub(super) fn unnamed(shown: &LocalNodesShown, ink: &Ink, t: Tongue) -> Vec<Div> {
    let ungiven = shown.ungiven.as_ref().map(|why| {
        let why = why.of(t);
        t.says(
            format!("A ducktape of its own could not be fetched: {why}. Opening Networks again tries once more."),
            format!("전용 ducktape를 받지 못했습니다: {why}. 네트워크 설정을 다시 열면 한 번 더 받습니다."),
        )
    });
    let unnamed = shown.unnamed.iter().map(|(workspace, why)| {
        let (at, why) = (workspace.display(), why.of(t));
        let said = t.says(
            format!("The network of the node in {at} isn't known: {why}"),
            format!("{at}의 노드가 어느 네트워크의 것인지 알 수 없습니다: {why}"),
        );
        let bring_back = shown.down.get(workspace).and_then(bring_back);
        let press = bring_back.map(|offered| button(workspace, offered, ink, t));
        (said, press)
    });
    let ungiven = ungiven.map(|said| (said, None));
    unnamed
        .chain(ungiven)
        .enumerate()
        .map(|(at, (said, press))| {
            let said = ink::note(("settings/node/unnamed", at), said, ink.danger);
            div()
                .flex()
                .items_center()
                .gap(px(12.))
                .py(px(8.))
                .child(said.flex_1().min_w_0())
                .children(press)
        })
        .collect()
}

pub(super) fn section(
    workspace: &Path,
    run: &NodeRun,
    down: Option<&Down>,
    door: Option<&Door>,
    ink: &Ink,
    t: Tongue,
) -> Div {
    let (title, detail, color) = state(run, ink, t);
    let waits = matches!(
        run,
        NodeRun::Starting
            | NodeRun::Stopping { .. }
            | NodeRun::Renewing(_)
            | NodeRun::TakingOver { .. }
    );
    let said = div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .gap(px(2.))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(
                    sans(500, 14.)
                        .text_color(color)
                        .child(ink::status("settings/node/state", title)),
                )
                .children(waits.then(|| ink::spinner("settings/node/waiting", color))),
        )
        .children(detail.map(|detail| {
            let detail = ink::words("settings/node/detail", detail);
            sans(400, 13.).text_color(ink.muted).child(detail)
        }))
        .children(match run {
            NodeRun::Running { address, .. } => Some(answers_at(address, ink, t)),
            _ => None,
        });
    let line = div()
        .flex()
        .items_center()
        .gap(px(12.))
        .py(px(12.))
        .border_b_1()
        .border_color(ink.line)
        .child(said)
        .children(actions(workspace, run, down, ink, t));
    let mut rows = vec![
        eyebrow(t.says("This computer's node", "이 컴퓨터의 노드"), ink),
        line,
    ];
    if let NodeRun::Running {
        refused: Some(why), ..
    } = run
    {
        rows.push(ink::undone(
            "settings/node/refused",
            t.says(
                format!("Not stopped: {}", why.of(t)),
                format!("멈추지 못했습니다: {}", why.of(t)),
            ),
            ink.danger,
        ));
    }
    let more = match down {
        Some(Down::Failed(failure)) => failure.more(t),
        Some(Down::Apart(outside)) => [vec![outside.how(t)], outside.more(t)].concat(),
        _ => Vec::new(),
    };
    let more = more.into_iter().enumerate();
    rows.extend(more.map(|(nth, more)| {
        let more = ink::words(("settings/node/more", nth), more);
        sans(400, 13.).text_color(ink.muted).py(px(8.)).child(more)
    }));
    rows.extend(door.map(|door| way_in(door, ink, t)));
    div().flex().flex_col().children(rows)
}

fn answers_at(address: &str, ink: &Ink, t: Tongue) -> Div {
    let host = host_of(address);
    let name = t.says(
        format!("Copy the address of this computer's node, {host}"),
        format!("이 컴퓨터의 노드 주소 {host} 복사"),
    );
    let host = Words::as_is(host.to_owned());
    sans(400, 13.)
        .text_color(ink.muted)
        .min_w_0()
        .flex()
        .items_baseline()
        .gap(px(6.))
        .child(div().flex_none().child(ink::words(
            "settings/node/detail",
            t.says("Answers at", "주소"),
        )))
        .child(ink::copyable("settings/node/address", host, address.to_owned(), ink).named(name))
}

fn way_in(door: &Door, ink: &Ink, t: Tongue) -> Div {
    let color = match door.router {
        OnRouter::Asking => ink.muted,
        _ => ink.ink,
    };
    let (title, details) = said_of(door, t);
    let line = |(nth, said): (usize, Words)| {
        sans(400, 13.)
            .text_color(ink.muted)
            .child(ink::words(("settings/node/way-in", nth), said))
    };
    div()
        .flex()
        .flex_col()
        .gap(px(2.))
        .py(px(12.))
        .child(
            sans(500, 14.)
                .text_color(color)
                .child(ink::status("settings/node/door", title)),
        )
        .children(details.into_iter().enumerate().map(line))
}

const STILL_REACHED: Both<&str> =
    Both::new("Most places still connect.", "대개는 그래도 이어집니다.");

fn said_of(door: &Door, t: Tongue) -> (Words, Vec<Words>) {
    let port = door.port;
    let still = STILL_REACHED.said(t);
    let by_hand = t.says(
        format!(
            "Where one doesn't, forward UDP {port} to this computer in your router's settings."
        ),
        format!(
            "이어지지 않는 곳이 있으면 공유기 설정에서 UDP {port}번을 이 컴퓨터로 보내 주세요."
        ),
    );
    match &door.router {
        OnRouter::Open { port } => (
            t.says(
                "Your router opened a way in from outside",
                "공유기가 밖에서 들어오는 문을 열었습니다",
            ),
            vec![t.says(
                format!("Your devices outside come straight in at UDP {port}. A device this node doesn't know gets nothing."),
                format!("밖에 있는 내 기기가 UDP {port}번으로 바로 들어옵니다. 모르는 기기는 아무것도 받지 못합니다."),
            )],
        ),
        OnRouter::Asking => (
            t.says(
                "Asking your router for a way in",
                "공유기에 문을 열어 달라고 묻는 중",
            ),
            Vec::new(),
        ),
        OnRouter::Unneeded => (
            t.says(
                "Open to the outside by itself",
                "밖에서 바로 들어올 수 있습니다",
            ),
            vec![t.says(
                format!("This computer has an internet address of its own, so no router is asked. A firewall has to let UDP {port} in."),
                format!("이 컴퓨터는 자기 인터넷 주소가 있어 공유기에 묻지 않습니다. 방화벽을 쓰면 UDP {port}번을 열어 주세요."),
            )],
        ),
        OnRouter::Refused { why } => (
            t.says(
                "Your router opened no way in",
                "공유기가 문을 열어 주지 않았습니다",
            ),
            vec![
                Words::joined([still, by_hand], " "),
                t.says(format!("Reason: {why}"), format!("이유: {why}")),
            ],
        ),
        OnRouter::Behind => (
            t.says(
                "Another router stands before yours",
                "공유기 앞에 공유기가 하나 더 있습니다",
            ),
            vec![t.says(
                format!("It belongs to your building or carrier, so yours can open no way in. {still}"),
                format!("건물이나 통신사의 것이라, 내 공유기로는 밖에서 들어오는 문을 열 수 없습니다. {still}"),
            )],
        ),
        OnRouter::Unasked => (
            t.says("Your router isn't asked", "공유기에 묻지 않습니다"),
            vec![t.says(
                format!("node.toml says router_port = false. {still} {by_hand}"),
                format!("node.toml에 router_port = false로 적혀 있습니다. {still} {by_hand}"),
            )],
        ),
    }
}

fn state(run: &NodeRun, ink: &Ink, t: Tongue) -> (Words, Option<Words>, Hsla) {
    let plain = |said: Words, color: Hsla| (said, None, color);
    match run {
        NodeRun::Starting => plain(t.says("Starting", "시작하는 중"), ink.muted),
        NodeRun::Renewing(percent) | NodeRun::TakingOver { percent, .. } => (
            t.says("Updating", "새 버전으로 바꾸는 중"),
            Some(t.says(
                format!("Getting the newest node: {percent}%."),
                format!("최신 노드를 받는 중: {percent}%."),
            )),
            ink.muted,
        ),
        NodeRun::Running { .. } => plain(t.says("Running", "실행 중"), ink.ink),
        NodeRun::Stopping {
            why: StopWhy::Restart,
            ..
        } => plain(t.says("Restarting", "다시 시작하는 중"), ink.muted),
        NodeRun::Stopping { .. } => plain(t.says("Stopping", "멈추는 중"), ink.muted),
        NodeRun::Stopped => (
            t.says("Stopped by you", "내가 멈춤"),
            Some(t.says(
                "It stays stopped until you start it.",
                "다시 시작할 때까지 멈춰 있습니다.",
            )),
            ink.ink,
        ),
        NodeRun::Apart(outside) => {
            let said = outside.said.as_ref().map(|said| said.of(t).clone());
            let color = match said {
                Some(_) => ink.danger,
                None => ink.ink,
            };
            (t.says("Not running", "꺼짐"), said, color)
        }
        NodeRun::Failed { said, .. } => (
            t.says("Failed", "실패"),
            Some(said.of(t).clone()),
            ink.danger,
        ),
    }
}

fn bring_back(down: &Down) -> Option<Offered> {
    down.press()
        .map(|label| (label, LocalNodes::bring_back as Act))
}

fn actions(
    workspace: &Path,
    run: &NodeRun,
    down: Option<&Down>,
    ink: &Ink,
    t: Tongue,
) -> Vec<AnyElement> {
    let offered: Vec<Offered> = match run {
        NodeRun::Running { .. } => vec![
            (Both::new("Stop", "멈춤"), LocalNodes::stop as Act),
            (
                Both::new("Restart", "다시 시작"),
                LocalNodes::restart as Act,
            ),
        ],
        NodeRun::Starting
        | NodeRun::Stopping { .. }
        | NodeRun::Stopped
        | NodeRun::Failed { .. }
        | NodeRun::Renewing(_)
        | NodeRun::Apart(_)
        | NodeRun::TakingOver { .. } => down.and_then(bring_back).into_iter().collect(),
    };
    (offered.into_iter())
        .map(|offered| button(workspace, offered, ink, t))
        .collect()
}

fn button(workspace: &Path, (label, act): Offered, ink: &Ink, t: Tongue) -> AnyElement {
    let workspace = workspace.to_path_buf();
    let id = SharedString::from(format!(
        "settings/node/{}/{}",
        label.of(Tongue::English),
        workspace.display()
    ));
    let press = sent(move |nodes, cx| act(nodes, workspace.clone(), cx));
    ink::button(id, label.said(t), ink::Kind::Small, press, false, ink)
}

fn sent(
    run: impl Fn(&mut LocalNodes, &mut Context<LocalNodes>) + 'static,
) -> impl Fn(&mut App) + 'static {
    move |cx: &mut App| {
        if let Some(nodes) = LocalNodes::of(cx) {
            nodes.update(cx, |nodes, cx| run(nodes, cx));
        }
    }
}
