//! Settings › Networks' section for this computer's node of a network, which the app runs apart
//! from itself (its state, Stop, Restart or Start, and why it failed), and the switch that has the
//! OS open the app at login.
use super::networks::eyebrow;
use super::setting;
use crate::shell::ink::{self, Ink, sans};
use ducktape_host::locale::Tongue;
use ducktape_host::session::{LocalNodes, LocalNodesShown, NodeRun, StopWhy};
use gpui_kit::*;
use std::path::{Path, PathBuf};

const LOGIN: &str = "Open Ducktape at login";
const LOGIN_HINT: &str = "Opens Ducktape without a window when you log in, so a node that stopped while it was closed runs again.";
const LOGIN_KO: &str = "로그인할 때 Ducktape 열기";
const LOGIN_HINT_KO: &str =
    "로그인하면 창 없이 Ducktape를 열어, 앱이 닫혀 있는 동안 멈춘 노드가 다시 돌아가게 합니다.";

type Act = fn(&mut LocalNodes, PathBuf, &mut Context<LocalNodes>);

pub(super) fn login(shown: &LocalNodesShown, ink: &Ink, t: Tongue) -> Option<Div> {
    ducktape_host::contract::os().login_item()?;
    let on = matches!(shown.login, Some(Ok(true)));
    let switch = ink::switch(
        "settings/login",
        t.says(LOGIN, LOGIN_KO),
        on,
        sent(move |nodes, cx| nodes.set_login(!on, cx)),
        ink,
    );
    let unread = match &shown.login {
        Some(Err(why)) => Some(
            ink::note(
                "settings/login/refused",
                t.says(
                    format!("Not done: {why}"),
                    format!("하지 못했습니다: {why}"),
                ),
                ink.danger,
            )
            .py(px(8.)),
        ),
        _ => None,
    };
    let row = setting(
        t.says(LOGIN, LOGIN_KO),
        t.says(LOGIN_HINT, LOGIN_HINT_KO),
        switch,
        ink,
    );
    Some(div().flex().flex_col().child(row).children(unread))
}

pub(super) fn section(workspace: &Path, run: &NodeRun, ink: &Ink, t: Tongue) -> Div {
    let (title, detail, color) = state(run, ink, t);
    let waits = matches!(
        run,
        NodeRun::Starting | NodeRun::Stopping { .. } | NodeRun::Updating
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
                .children(waits.then(|| ink::in_progress("settings/node/waiting", color))),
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
        .children(actions(workspace, run, ink, t));
    let mut rows = vec![
        eyebrow(t.says("This computer's node", "이 컴퓨터의 노드"), ink),
        line,
    ];
    match run {
        NodeRun::Running {
            refused: Some(why), ..
        } => rows.push(
            ink::note(
                "settings/node/refused",
                t.says(
                    format!("Not stopped: {why}"),
                    format!("멈추지 못했습니다: {why}"),
                ),
                ink.danger,
            )
            .py(px(8.)),
        ),
        NodeRun::Failed { log: Some(log), .. } => rows.push(
            sans(400, 13.)
                .text_color(ink.muted)
                .py(px(8.))
                .child(t.says(
                    format!("Its log: {}", log.display()),
                    format!("로그: {}", log.display()),
                )),
        ),
        _ => {}
    }
    div().flex().flex_col().children(rows)
}

fn state(run: &NodeRun, ink: &Ink, t: Tongue) -> (String, Option<String>, Hsla) {
    let plain = |said: &str, color: Hsla| (said.to_owned(), None, color);
    match run {
        NodeRun::Starting => plain(t.says("Starting", "시작하는 중"), ink.muted),
        NodeRun::Running { address, .. } => {
            let at = address.trim_start_matches("http://");
            (
                t.says("Running", "실행 중").to_owned(),
                Some(t.says(format!("Answers at {at}"), format!("{at}에서 응답"))),
                ink.ink,
            )
        }
        NodeRun::Stopping {
            why: StopWhy::Restart,
            ..
        } => plain(t.says("Restarting", "다시 시작하는 중"), ink.muted),
        NodeRun::Stopping {
            why: StopWhy::Update,
            ..
        }
        | NodeRun::Updating => plain(
            t.says("Updating to the new release", "새 릴리스로 업데이트하는 중"),
            ink.muted,
        ),
        NodeRun::Stopping { .. } => plain(t.says("Stopping", "멈추는 중"), ink.muted),
        NodeRun::Stopped => (
            t.says("Stopped by you", "내가 멈춤").to_owned(),
            Some(
                t.says(
                    "It stays stopped until you start it.",
                    "다시 시작할 때까지 멈춰 있습니다.",
                )
                .to_owned(),
            ),
            ink.ink,
        ),
        NodeRun::Failed { said, .. } => (
            t.says("Failed", "실패").to_owned(),
            Some(said.clone()),
            ink.danger,
        ),
    }
}

fn actions(workspace: &Path, run: &NodeRun, ink: &Ink, t: Tongue) -> Vec<AnyElement> {
    let offered: Vec<(&'static str, Act)> = match run {
        NodeRun::Running { .. } => vec![
            ("Stop", LocalNodes::stop as Act),
            ("Restart", LocalNodes::restart as Act),
        ],
        NodeRun::Stopped | NodeRun::Failed { .. } => vec![("Start", LocalNodes::restart as Act)],
        NodeRun::Starting | NodeRun::Stopping { .. } | NodeRun::Updating => Vec::new(),
    };
    let button = |(label, act): (&'static str, Act)| {
        let workspace = workspace.to_path_buf();
        let id = SharedString::from(format!("settings/node/{label}/{}", workspace.display()));
        let press = sent(move |nodes, cx| act(nodes, workspace.clone(), cx));
        let shown = match label {
            "Stop" => t.says("Stop", "멈춤"),
            "Restart" => t.says("Restart", "다시 시작"),
            _ => t.says("Start", "시작"),
        };
        ink::button(id, shown, ink::Kind::Small, press, false, ink)
    };
    offered.into_iter().map(button).collect()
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
