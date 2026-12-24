//! Settings › Networks' section for this computer's node of a network, which the app runs apart
//! from itself (its state, Stop, Restart or what brings it back, and why it failed), and the switch that has the
//! OS open the app at login.
use super::networks::eyebrow;
use super::setting;
use crate::shell::ink::{self, Ink, sans};
use ducktape_host::locale::{Both, Tongue, Words};
use ducktape_host::session::{Down, LocalNodes, LocalNodesShown, NodeRun, StopWhy};
use gpui_kit::*;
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
        Some(Err(why)) => Some(
            ink::note(
                "settings/login/refused",
                t.says(
                    format!("Not done: {}", why.of(t)),
                    format!("하지 못했습니다: {}", why.of(t)),
                ),
                ink.danger,
            )
            .py(px(8.)),
        ),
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
    ink: &Ink,
    t: Tongue,
) -> Div {
    let (title, detail, color) = state(run, ink, t);
    let waits = matches!(
        run,
        NodeRun::Starting | NodeRun::Stopping { .. } | NodeRun::Renewing(_)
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
                .child(sans(500, 14.).text_color(color).child(title))
                .children(waits.then(|| ink::spinner("settings/node/waiting", color))),
        )
        .children(detail.map(|detail| sans(400, 13.).text_color(ink.muted).child(detail)));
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
        rows.push(
            ink::note(
                "settings/node/refused",
                t.says(
                    format!("Not stopped: {}", why.of(t)),
                    format!("멈추지 못했습니다: {}", why.of(t)),
                ),
                ink.danger,
            )
            .py(px(8.)),
        );
    }
    if let Some(Down::Failed(failure)) = down {
        let more = failure.more(t).into_iter();
        rows.extend(more.map(|more| sans(400, 13.).text_color(ink.muted).py(px(8.)).child(more)));
    }
    div().flex().flex_col().children(rows)
}

fn state(run: &NodeRun, ink: &Ink, t: Tongue) -> (Words, Option<Words>, Hsla) {
    let plain = |said: Words, color: Hsla| (said, None, color);
    match run {
        NodeRun::Starting => plain(t.says("Starting", "시작하는 중"), ink.muted),
        NodeRun::Renewing(percent) => (
            t.says("Updating", "새 버전으로 바꾸는 중"),
            Some(t.says(
                format!("Getting the newest node: {percent}%."),
                format!("최신 노드를 받는 중: {percent}%."),
            )),
            ink.muted,
        ),
        NodeRun::Running { address, .. } => {
            let at = address.trim_start_matches("http://");
            (
                t.says("Running", "실행 중"),
                Some(t.says(format!("Answers at {at}"), format!("{at}에서 응답"))),
                ink.ink,
            )
        }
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
        | NodeRun::Renewing(_) => down.and_then(bring_back).into_iter().collect(),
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
