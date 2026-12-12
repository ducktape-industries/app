//! Settings › Networks' section for this computer's node of a network, which the app runs apart
//! from itself (its state, Stop, Restart or Start, and why it failed), and the switch that has the
//! OS open the app at login.
use super::networks::eyebrow;
use super::setting;
use crate::shell::ink::{self, Ink, sans};
use ducktape_host::session::{LocalNodes, LocalNodesShown, NodeRun, StopWhy};
use gpui_kit::*;
use std::path::{Path, PathBuf};

const LOGIN: &str = "Open Ducktape at login";
const LOGIN_HINT: &str = "Opens Ducktape without a window when you log in, so a node that stopped while it was closed runs again.";

type Act = fn(&mut LocalNodes, PathBuf, &mut Context<LocalNodes>);

pub(super) fn login(shown: &LocalNodesShown, ink: &Ink) -> Option<Div> {
    ducktape_host::contract::os().login_item()?;
    let on = matches!(shown.login, Some(Ok(true)));
    let switch = ink::switch(
        "settings/login",
        LOGIN,
        on,
        sent(move |nodes, cx| nodes.set_login(!on, cx)),
        ink,
    );
    let unread = match &shown.login {
        Some(Err(why)) => Some(
            ink::note(
                "settings/login/refused",
                format!("Not done: {why}"),
                ink.danger,
            )
            .py(px(8.)),
        ),
        _ => None,
    };
    let row = setting(LOGIN, LOGIN_HINT, switch, ink);
    Some(div().flex().flex_col().child(row).children(unread))
}

pub(super) fn section(workspace: &Path, run: &NodeRun, ink: &Ink) -> Div {
    let (title, detail, color) = state(run, ink);
    let said = div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .gap(px(2.))
        .child(sans(500, 14.).text_color(color).child(title))
        .children(detail.map(|detail| sans(400, 13.).text_color(ink.muted).child(detail)));
    let line = div()
        .flex()
        .items_center()
        .gap(px(12.))
        .py(px(12.))
        .border_b_1()
        .border_color(ink.line)
        .child(said)
        .children(actions(workspace, run, ink));
    let mut rows = vec![eyebrow("This computer's node", ink), line];
    match run {
        NodeRun::Running {
            refused: Some(why), ..
        } => rows.push(
            ink::note(
                "settings/node/refused",
                format!("Not stopped: {why}"),
                ink.danger,
            )
            .py(px(8.)),
        ),
        NodeRun::Failed { log: Some(log), .. } => rows.push(
            sans(400, 13.)
                .text_color(ink.muted)
                .py(px(8.))
                .child(format!("Its log: {}", log.display())),
        ),
        _ => {}
    }
    div().flex().flex_col().children(rows)
}

fn state(run: &NodeRun, ink: &Ink) -> (String, Option<String>, Hsla) {
    let plain = |said: &str, color: Hsla| (said.to_owned(), None, color);
    match run {
        NodeRun::Starting => plain("Starting…", ink.muted),
        NodeRun::Running { address, .. } => {
            let at = address.trim_start_matches("http://");
            (
                "Running".to_owned(),
                Some(format!("Answers at {at}")),
                ink.ink,
            )
        }
        NodeRun::Stopping {
            why: StopWhy::Restart,
            ..
        } => plain("Restarting…", ink.muted),
        NodeRun::Stopping {
            why: StopWhy::Update,
            ..
        }
        | NodeRun::Updating => plain("Updating to the new release…", ink.muted),
        NodeRun::Stopping { .. } => plain("Stopping…", ink.muted),
        NodeRun::Stopped => (
            "Stopped by you".to_owned(),
            Some("It stays stopped until you start it.".to_owned()),
            ink.ink,
        ),
        NodeRun::Failed { said, .. } => ("Failed".to_owned(), Some(said.clone()), ink.danger),
    }
}

fn actions(workspace: &Path, run: &NodeRun, ink: &Ink) -> Vec<AnyElement> {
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
        ink::button(id, label, ink::Kind::Small, press, false, ink)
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
