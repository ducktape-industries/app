//! Settings › Networks' section for this computer's node of a network, which the app runs apart
//! from itself (its state, Stop, Restart or Start, and why it failed), and the switch that has the
//! OS open the app at login.
use super::setting;
use crate::shell::ink::{self, Ink, mono, sans};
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
    let head = sans(600, 11.)
        .text_color(ink.muted)
        .pt(px(16.))
        .child("THIS COMPUTER'S NODE");
    let (said, color) = state(run, ink);
    let line = div()
        .flex()
        .items_center()
        .gap(px(12.))
        .child(
            mono(400, 13.)
                .flex_1()
                .min_w_0()
                .text_color(color)
                .child(said),
        )
        .children(actions(workspace, run, ink));
    let mut rows = vec![head, line];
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
            mono(400, 12.)
                .text_color(ink.muted)
                .child(format!("Its log: {}", log.display())),
        ),
        _ => {}
    }
    div().flex().flex_col().gap(px(8.)).children(rows)
}

fn state(run: &NodeRun, ink: &Ink) -> (String, Hsla) {
    match run {
        NodeRun::Starting => ("Starting…".to_owned(), ink.muted),
        NodeRun::Running { address, .. } => {
            let at = address.trim_start_matches("http://");
            (format!("Running · answers at {at}"), ink.ink)
        }
        NodeRun::Stopping {
            why: StopWhy::Restart,
            ..
        } => ("Restarting…".to_owned(), ink.muted),
        NodeRun::Stopping {
            why: StopWhy::Update,
            ..
        } => ("Updating to the new release…".to_owned(), ink.muted),
        NodeRun::Updating => ("Updating to the new release…".to_owned(), ink.muted),
        NodeRun::Stopping { .. } => ("Stopping…".to_owned(), ink.muted),
        NodeRun::Stopped => (
            "Stopped by you. It stays stopped until you start it.".to_owned(),
            ink.muted,
        ),
        NodeRun::Failed { said, .. } => (format!("Failed: {said}"), ink.danger),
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
