//! Settings › Networks' section for this computer's node of a network, run by the app or down and
//! started outside it (its state, Stop, Restart or what brings it back, why it failed, the port
//! devices come in by from outside, and where to allow the ones inside), and the switch that has the OS
//! open the app at login.
use super::networks::eyebrow;
use super::setting;
use crate::shell::ink::{self, BODY, Ink, SECONDARY, sans};
use ducktape_host::contract::{Door, LOCAL_NETWORK_ON_A_MAC};
use ducktape_host::locale::{Phrase, Tongue, Words};
use ducktape_host::session::{Down, LocalNodes, LocalNodesShown, NodeRun, StopWhy};
use gpui_kit::*;
use noded_client::endpoint::host_of;
use noded_client::wire::OnRouter;
use std::path::{Path, PathBuf};

const LOGIN: Phrase = crate::sentences::open_ducktape_at_login;
const LOGIN_HINT: Phrase = crate::sentences::opens_ducktape_without_window_when;

/// The page Local Network is on: macOS opens no address of that one's own.
const PRIVACY_AND_SECURITY: &str = "x-apple.systempreferences:com.apple.preference.security";

type Act = fn(&mut LocalNodes, PathBuf, &mut Context<LocalNodes>);
type Offered = (Phrase, Act);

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
            say!(t, not_done_because, why = why.said(t)),
            ink.danger,
        )),
        _ => None,
    };
    let row = setting(LOGIN.said(t), LOGIN_HINT.said(t), switch, ink);
    Some(div().flex().flex_col().child(row).children(unread))
}

pub(super) fn unlisted(shown: &LocalNodesShown, ink: &Ink, t: Tongue) -> Option<Div> {
    let why = shown.unlisted.as_ref()?.said(t);
    let said = say!(t, this_computers_nodes_cant_be, why);
    Some(ink::note("settings/node/unlisted", said, ink.danger).py(px(8.)))
}

pub(super) fn unnamed(shown: &LocalNodesShown, ink: &Ink, t: Tongue) -> Vec<Div> {
    let ungiven = shown.ungiven.as_ref().map(|why| {
        let why = why.said(t);
        say!(t, ducktape_of_its_own_could, why)
    });
    let unnamed = shown.unnamed.iter().map(|(workspace, why)| {
        let (at, why) = (workspace.display(), why.said(t));
        let said = say!(t, network_of_node_in_at, at, why);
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
            | NodeRun::ComingUp { .. }
            | NodeRun::Stopping { .. }
            | NodeRun::Renewing { .. }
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
                    sans(500, BODY)
                        .text_color(color)
                        .child(ink::status("settings/node/state", title)),
                )
                .children(waits.then(|| ink::spinner("settings/node/waiting", color))),
        )
        .children(detail.map(|detail| {
            let detail = ink::words("settings/node/detail", detail);
            sans(400, SECONDARY).text_color(ink.muted).child(detail)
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
    let mut rows = vec![eyebrow(say!(t, this_computers_node), ink), line];
    if let NodeRun::Running {
        refused: Some(why), ..
    }
    | NodeRun::ComingUp {
        refused: Some(why), ..
    } = run
    {
        rows.push(ink::undone(
            "settings/node/refused",
            say!(t, not_stopped_because, why = why.said(t)),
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
        sans(400, SECONDARY)
            .text_color(ink.muted)
            .py(px(8.))
            .child(more)
    }));
    rows.extend(door.map(|door| way_in(door, ink, t)));
    let is_kept_from_beside = door.is_some_and(|door| door.kept_from_beside);
    rows.extend(is_kept_from_beside.then(|| kept_from_beside(ink, t)));
    div().flex().flex_col().children(rows)
}

fn answers_at(address: &str, ink: &Ink, t: Tongue) -> Div {
    let host = host_of(address);
    let name = say!(t, copy_address_of_this_computers, host);
    let host = Words::as_is(host.to_owned());
    sans(400, SECONDARY)
        .text_color(ink.muted)
        .min_w_0()
        .flex()
        .items_baseline()
        .gap(px(6.))
        .child(
            div()
                .flex_none()
                .child(ink::words("settings/node/detail", say!(t, answers_at))),
        )
        .child(ink::copyable("settings/node/address", host, address.to_owned(), ink).named(name))
}

fn way_in(door: &Door, ink: &Ink, t: Tongue) -> Div {
    let color = match door.router {
        OnRouter::Asking => ink.muted,
        _ => ink.ink,
    };
    let (title, details) = said_of(door, t);
    let line = |(nth, said): (usize, Words)| {
        sans(400, SECONDARY)
            .text_color(ink.muted)
            .child(ink::words(("settings/node/way-in", nth), said))
    };
    div()
        .flex()
        .flex_col()
        .gap(px(2.))
        .py(px(12.))
        .child(
            sans(500, BODY)
                .text_color(color)
                .child(ink::status("settings/node/door", title)),
        )
        .children(details.into_iter().enumerate().map(line))
}

fn kept_from_beside(ink: &Ink, t: Tongue) -> Div {
    let title = say!(t, macos_is_blocking_your_devices);
    let allow = say!(t, turn_on_ducktape_node_in, page = LOCAL_NETWORK_ON_A_MAC);
    let said = div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .gap(px(2.))
        .child(
            sans(500, BODY)
                .text_color(ink.ink)
                .child(ink::status("settings/node/beside", title)),
        )
        .child(
            sans(400, SECONDARY)
                .text_color(ink.muted)
                .child(ink::words("settings/node/allow", allow)),
        );
    let open = ink::button(
        "settings/node/local-network",
        say!(t, open_settings),
        ink::Kind::Small,
        |cx: &mut App| cx.open_url(PRIVACY_AND_SECURITY),
        false,
        ink,
    );
    div()
        .flex()
        .items_center()
        .gap(px(12.))
        .py(px(12.))
        .border_t_1()
        .border_color(ink.line)
        .child(said)
        .child(open)
}

const STILL_REACHED: Phrase = crate::sentences::most_places_still_connect;

fn said_of(door: &Door, t: Tongue) -> (Words, Vec<Words>) {
    let port = door.port;
    let still = STILL_REACHED.said(t);
    let by_hand = say!(t, where_one_doesnt_forward_udp, port);
    match &door.router {
        OnRouter::Open { port } => (
            say!(t, your_router_opened_way_in),
            vec![say!(t, your_devices_outside_come_straight, port)],
        ),
        OnRouter::Asking => (say!(t, asking_your_router_for_way), Vec::new()),
        OnRouter::Unneeded => (
            say!(t, open_to_outside_by_itself),
            vec![say!(t, this_computer_has_internet_address, port)],
        ),
        OnRouter::Refused { why } => (
            say!(t, your_router_opened_no_way),
            vec![
                Words::joined([still, by_hand], " "),
                say!(t, reason_why, why),
            ],
        ),
        OnRouter::Behind => (
            say!(t, another_router_stands_before_yours),
            vec![say!(t, it_belongs_to_your_building, still)],
        ),
        OnRouter::Unasked => (
            say!(t, your_router_isnt_asked),
            vec![say!(t, node_toml_says_router_port_false, still, by_hand)],
        ),
    }
}

fn state(run: &NodeRun, ink: &Ink, t: Tongue) -> (Words, Option<Words>, Hsla) {
    let plain = |said: Words, color: Hsla| (said, None, color);
    match run {
        NodeRun::Starting => plain(say!(t, starting), ink.muted),
        NodeRun::ComingUp { .. } => (
            say!(t, starting),
            Some(say!(t, it_has_started_and_has)),
            ink.muted,
        ),
        NodeRun::Renewing { percent, .. } | NodeRun::TakingOver { percent, .. } => (
            say!(t, updating),
            Some(say!(t, getting_newest_node_percent, percent)),
            ink.muted,
        ),
        NodeRun::Running { .. } => plain(say!(t, running), ink.ink),
        NodeRun::Stopping {
            why: StopWhy::Restart,
            ..
        } => plain(say!(t, restarting), ink.muted),
        NodeRun::Stopping { .. } => plain(say!(t, stopping), ink.muted),
        NodeRun::Stopped => (
            say!(t, stopped_by_you),
            Some(say!(t, it_stays_stopped_until_you)),
            ink.ink,
        ),
        NodeRun::Apart(outside) => {
            let said = outside.said.as_ref().map(|said| said.said(t));
            let color = match said {
                Some(_) => ink.danger,
                None => ink.ink,
            };
            (say!(t, not_running), said, color)
        }
        NodeRun::Failed { said, .. } => (say!(t, failed), Some(said.said(t)), ink.danger),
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
    let stop: Offered = (crate::sentences::stop, LocalNodes::stop);
    let offered: Vec<Offered> = match run {
        NodeRun::Running { .. } => vec![
            stop,
            (crate::sentences::restart, LocalNodes::restart as Act),
        ],
        NodeRun::ComingUp { .. } => std::iter::once(stop)
            .chain(down.and_then(bring_back))
            .collect(),
        NodeRun::Starting
        | NodeRun::Stopping { .. }
        | NodeRun::Stopped
        | NodeRun::Failed { .. }
        | NodeRun::Renewing { .. }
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
        label.english(),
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
