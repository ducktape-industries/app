//! The screen that ends a network here, as the teardown canvas draws it: the plan, the person's
//! confirm, each step's row as it ends, and the buttons each phase takes.

use super::super::entities::{Phase, Teardown, TeardownRow, TeardownState, TeardownStep};
use super::super::ink::*;
use crate::a11y::Control as _;
use ducktape_teardown::{Ended, OnChain, Plan, What};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

const KEPT: &str = "Kept: ~/.ducktape and its other workspaces, ~/.local/bin/ducktape, the app, other profiles and keys.";
const UNDONE: &str = "Delete the keys anyway; the network's steps stay undone";

pub(super) fn sheet(state: &TeardownState, teardown: &Entity<Teardown>, ink: &Ink) -> AnyElement {
    let plan = match &state.plan {
        Some(Ok(plan)) => Some(plan),
        _ => None,
    };
    let leaves = plan.is_some_and(leaves_validators);
    let name = plan.map_or_else(|| "this network".to_owned(), |plan| plan.ends.name.clone());
    let (title, lead) = titled(state, leaves, &name);
    let unread = plan.and_then(|plan| match &plan.chain {
        OnChain::Unreadable(why) => Some(why.clone()),
        _ => None,
    });
    let waiting = state.phase == Phase::Waiting;
    let drawn = |row: &&TeardownRow| on_the_network(&row.step);
    let network: Vec<AnyElement> = (state.rows.iter().filter(drawn))
        .map(|row| line(row, plan, waiting, teardown, ink))
        .collect();
    let computer: Vec<AnyElement> = (state.rows.iter().filter(|row| !drawn(row)))
        .map(|row| line(row, plan, waiting, teardown, ink))
        .collect();
    let network = match &unread {
        Some(why) => Some(section(
            "teardown-network",
            "On the network",
            vec![note(
                "teardown-unread",
                format!("Can't read: {why} These steps stay undone, and once the keys are deleted nobody can do them."),
                ink.danger,
            )
            .into_any_element()],
            ink,
        )),
        None => (!network.is_empty())
            .then(|| section("teardown-network", "On the network", network, ink)),
    };
    let computer = (!computer.is_empty())
        .then(|| section("teardown-computer", "On this computer", computer, ink));
    let confirming = state.phase == Phase::Confirming;
    let check = (unread.is_some() && confirming)
        .then(|| undone_check(state.undone_confirmed, teardown, ink));
    div()
        .w_full()
        .max_w(px(760.))
        .flex()
        .flex_col()
        .gap(px(16.))
        .p(px(24.))
        .border_1()
        .border_color(ink.line)
        .rounded(px(12.))
        .bg(ink.surface)
        .text_color(ink.ink)
        .child(sans(600, 18.).child(words("teardown-title", title)))
        .child(note("teardown-lead", lead, ink.muted))
        .children(network)
        .children(computer)
        .child(note("teardown-kept", KEPT, ink.muted))
        .children(check)
        .child(
            div()
                .flex()
                .justify_end()
                .gap(px(12.))
                .children(verbs(state, leaves, teardown, ink)),
        )
        .into_any_element()
}

fn leaves_validators(plan: &Plan) -> bool {
    match &plan.chain {
        OnChain::Read(standing) => standing.leaves(),
        _ => false,
    }
}

fn titled(state: &TeardownState, leaves: bool, name: &str) -> (String, String) {
    match (state.phase, &state.plan) {
        (Phase::Reading, _) | (_, None) => (
            format!("End {name}"),
            "Reading what ending it touches. Nothing changes yet.".to_owned(),
        ),
        (_, Some(Err(why))) => (format!("Can't end {name}"), why.clone()),
        (Phase::Confirming, Some(Ok(plan))) => match (&plan.chain, leaves) {
            (_, true) => (
                format!("Remove {name} from this computer"),
                "The network keeps running on its other validators. This computer's part goes, in this order.".to_owned(),
            ),
            (OnChain::Unreadable(_), false) => (
                format!("End {name}"),
                "The node on this computer does not answer, so what the network holds is not known.".to_owned(),
            ),
            (_, false) => (
                format!("End {name}"),
                "Everything below goes, in this order. Nothing changes until you press End network.".to_owned(),
            ),
        },
        (Phase::Waiting, _) => (
            format!("Ending {name}"),
            "The next steps wait for the links: the node carries each request until the other network takes it.".to_owned(),
        ),
        (Phase::Running | Phase::Closed, _) => (
            format!("Ending {name}"),
            "Each step runs in this order.".to_owned(),
        ),
        (Phase::Ended, _) => match state.all_gone() {
            true => (format!("Ended {name}"), "Everything below is gone.".to_owned()),
            false => (
                format!("Ending {name}"),
                "A step was refused. End again once its reason is gone; only what is left comes back.".to_owned(),
            ),
        },
    }
}

fn on_the_network(step: &TeardownStep) -> bool {
    matches!(
        step,
        TeardownStep::Link(..) | TeardownStep::Model(_) | TeardownStep::Leave
    )
}

fn section(id: &'static str, head: &'static str, rows: Vec<AnyElement>, ink: &Ink) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(px(4.))
        .child(
            sans(600, 11.)
                .text_color(ink.muted)
                .child(words(id, head.to_uppercase())),
        )
        .children(rows)
        .into_any_element()
}

fn described(step: &TeardownStep) -> (String, String, String) {
    let shown = |path: &std::path::Path| path.display().to_string();
    match step {
        TeardownStep::Link(link, _) => (
            format!("link-{}", link.id),
            format!("Close the link to {}", link.name),
            format!(
                "pond@{} · ask its holder first, close once it arrives",
                link.id
            ),
        ),
        TeardownStep::Model(model) => (
            format!("model-{}-{}", model.provider, model.name),
            format!("Remove the model account {}", model.name),
            format!("{} · its node drops the credential", model.provider),
        ),
        TeardownStep::Leave => (
            "leave".to_owned(),
            "Take this node out of the validators".to_owned(),
            "valset leave · the others keep the network running".to_owned(),
        ),
        TeardownStep::Stop => (
            "stop".to_owned(),
            "Stop the node".to_owned(),
            "service uninstall · halo too".to_owned(),
        ),
        TeardownStep::Place(What::Workspace(path)) => (
            format!("workspace-{}", shown(path)),
            "Delete the node's workspace".to_owned(),
            shown(path),
        ),
        TeardownStep::Place(What::Keys(path)) => (
            format!("keys-{}", shown(path)),
            "Delete the network's keys".to_owned(),
            shown(path),
        ),
        TeardownStep::Place(What::DeviceKey(name)) => (
            format!("device-key-{name}"),
            "Delete the device key".to_owned(),
            format!("keychain · {name}"),
        ),
    }
}

fn bytes_of(plan: &Plan, step: &TeardownStep) -> Option<u64> {
    let bytes = match step {
        TeardownStep::Place(What::Workspace(_)) => plan.node.as_ref().map(|node| node.bytes),
        TeardownStep::Place(what) => (plan.places.iter())
            .find(|place| place.what == *what)
            .map(|place| place.bytes),
        _ => None,
    };
    bytes.filter(|bytes| *bytes > 0)
}

fn sized(bytes: u64) -> String {
    let mut size = bytes as f64;
    let mut unit = "B";
    for next in ["KB", "MB", "GB", "TB"] {
        if size < 1000. {
            break;
        }
        size /= 1000.;
        unit = next;
    }
    match unit {
        "B" => format!("{bytes} B"),
        _ => format!("{size:.1} {unit}"),
    }
}

fn line(
    row: &TeardownRow,
    plan: Option<&Plan>,
    waiting: bool,
    teardown: &Entity<Teardown>,
    ink: &Ink,
) -> AnyElement {
    let (key, what, place) = described(&row.step);
    let size = plan.and_then(|plan| bytes_of(plan, &row.step)).map(sized);
    let id = |part: &str| SharedString::from(format!("teardown-{key}-{part}"));
    let told = |text: String, color: Hsla| {
        sans(500, 12.)
            .flex_shrink_0()
            .text_color(color)
            .child(words(id("state"), text))
            .into_any_element()
    };
    let state = match (&row.ended, &row.step) {
        (Some(Ended::Done), _) => Some(told("Done".to_owned(), ink.ok)),
        (Some(Ended::Gone), _) => Some(told("Gone".to_owned(), ink.faint)),
        (Some(Ended::Refused(why)), _) => Some(told(format!("Refused: {why}"), ink.danger)),
        (None, TeardownStep::Link(link, Some(_))) if waiting => {
            let teardown = teardown.clone();
            let link = link.clone();
            let close = button(
                id("close"),
                "Close without knowing",
                Kind::Small,
                move |cx| {
                    teardown.update(cx, |teardown, cx| {
                        teardown.close_without_knowing(link.id, cx)
                    })
                },
                false,
                ink,
            );
            Some(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .flex_shrink_0()
                    .child(told(
                        format!(
                            "Waiting: {} has not taken the request yet",
                            link_name(&row.step)
                        ),
                        ink.muted,
                    ))
                    .child(close)
                    .into_any_element(),
            )
        }
        (None, _) => None,
    };
    div()
        .flex()
        .items_center()
        .gap(px(12.))
        .py(px(8.))
        .border_b_1()
        .border_color(ink.line)
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .child(sans(500, 14.).child(words(id("what"), what)))
                .child(
                    mono(400, 12.)
                        .text_color(ink.muted)
                        .truncate()
                        .child(words(id("where"), place)),
                ),
        )
        .children(size.map(|size| {
            mono(400, 12.)
                .flex_shrink_0()
                .text_color(ink.muted)
                .child(words(id("size"), size))
        }))
        .children(state)
        .into_any_element()
}

fn link_name(step: &TeardownStep) -> String {
    match step {
        TeardownStep::Link(link, _) => link.name.clone(),
        _ => String::new(),
    }
}

fn undone_check(on: bool, teardown: &Entity<Teardown>, ink: &Ink) -> AnyElement {
    let teardown = teardown.clone();
    let mark = div()
        .size(px(16.))
        .flex_shrink_0()
        .border(px(1.5))
        .border_color(ink.strong)
        .rounded(px(3.))
        .when(on, |mark| mark.bg(ink.ink));
    crate::a11y::keyboard(
        div()
            .id("teardown-undone")
            .control(Role::CheckBox, UNDONE)
            .aria_toggled(on.into())
            .flex()
            .items_center()
            .gap(px(10.))
            .cursor_pointer()
            .on_click(move |_, _, cx| {
                teardown.update(cx, |teardown, cx| teardown.confirm_undone(!on, cx))
            })
            .child(mark)
            .child(sans(400, 13.).child(UNDONE)),
        ink.ink,
    )
    .into_any_element()
}

fn verbs(
    state: &TeardownState,
    leaves: bool,
    teardown: &Entity<Teardown>,
    ink: &Ink,
) -> Vec<AnyElement> {
    let on = |act: fn(&mut Teardown, &mut Context<Teardown>)| {
        let teardown = teardown.clone();
        move |cx: &mut App| teardown.update(cx, act)
    };
    let cancel = |label: &'static str| {
        button(
            "teardown-close",
            label,
            Kind::Secondary,
            on(Teardown::close),
            false,
            ink,
        )
    };
    let planned = matches!(state.plan, Some(Ok(_)));
    let ready = planned && !state.needs_undone_confirmed();
    let press = match (state.phase, ready) {
        (Phase::Reading, _) => Press::Busy,
        (_, true) => Press::Ready,
        (_, false) => Press::Off,
    };
    let act = match leaves {
        true => "Remove",
        false => "End network",
    };
    match state.phase {
        Phase::Reading | Phase::Confirming => vec![
            cancel("Cancel"),
            button(
                "teardown-end",
                act,
                Kind::Danger,
                on(Teardown::end),
                press,
                ink,
            ),
        ],
        Phase::Waiting => vec![cancel("Close")],
        Phase::Running | Phase::Closed => Vec::new(),
        Phase::Ended => {
            let again = (!state.all_gone()).then(|| {
                button(
                    "teardown-again",
                    "End again",
                    Kind::Primary,
                    on(Teardown::again),
                    false,
                    ink,
                )
            });
            std::iter::once(cancel("Close")).chain(again).collect()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::sized;
    use crate::shell::WindowKind;
    use crate::shell::entities::{Phase, SettingsPage};
    use crate::shell::layers::tests::{Seed, frame, natives, open_console};
    use ducktape_teardown::{Chain, What};
    use gpui_kit::{TestAppContext, VisualTestContext};
    use std::path::PathBuf;

    fn drawn(native: &mut VisualTestContext) -> Vec<(String, String, [f32; 4])> {
        frame(native);
        native.update(|window, cx| {
            let nodes = natives("shell", window, cx);
            let at = |node: &serde_json::Value, n: usize| {
                node["bounds"][n].as_f64().unwrap_or(0.) as f32
            };
            (nodes.as_array().into_iter().flatten())
                .map(|node| {
                    let role = node["role"].as_str().unwrap_or_default().to_owned();
                    let name = node["name"].as_str().unwrap_or_default().to_owned();
                    (
                        role,
                        name,
                        [at(node, 0), at(node, 1), at(node, 2), at(node, 3)],
                    )
                })
                .collect()
        })
    }

    fn named(drawn: &[(String, String, [f32; 4])], name: &str) -> bool {
        drawn.iter().any(|(_, shown, _)| shown == name)
    }

    fn press(name: &str, native: &mut VisualTestContext) {
        let shown = drawn(native);
        let button = shown
            .iter()
            .find(|(role, shown, _)| role == "Button" && shown == name);
        let Some((_, _, [left, top, right, bottom])) = button else {
            panic!("no {name} button in {shown:?}");
        };
        let middle = gpui_kit::point(
            gpui_kit::px((left + right) / 2.),
            gpui_kit::px((top + bottom) / 2.),
        );
        native.simulate_click(middle, gpui_kit::Modifiers::none());
        frame(native);
    }

    #[gpui_kit::test]
    fn the_sheet_shows_the_plan_and_once_confirmed_deletes_each_place_and_closes(
        cx: &mut TestAppContext,
    ) {
        let keys = What::Keys(PathBuf::from("/remotes/home-net"));
        let computer = ducktape_host::contract::testing::computer_for_test(vec![keys.clone()]);
        let (app, _, _, mut console) = open_console(Seed::boot(), cx);
        app.windows.update(&mut console, |windows, cx| {
            windows.open_settings(Some(SettingsPage::Networks), cx)
        });
        console.run_until_parked();
        let settings = WindowKind::View {
            program: crate::ui::layout::SETTINGS,
        };
        let handle = app.windows.read_with(&console, |windows, _| {
            let (key, _) = (windows.by_window().iter())
                .find(|(_, own)| own.kind == settings)
                .expect("Settings opens in a window of its own");
            windows.handles()[key]
        });
        let mut native = VisualTestContext::from_window(handle, &console);
        let chain = Chain {
            name: "home-net".to_owned(),
            founded: 1,
        };
        app.net
            .teardown
            .update(&mut native, |teardown, cx| teardown.open(chain, cx));
        let confirming = drawn(&mut native);
        assert!(named(&confirming, "End home-net"), "{confirming:?}");
        assert!(
            named(&confirming, "Delete the network's keys"),
            "{confirming:?}"
        );
        assert!(
            computer.removed().is_empty(),
            "something was deleted before the confirm"
        );
        press("End network", &mut native);
        assert_eq!(computer.removed(), vec![keys]);
        let closed = (app.net.teardown)
            .read_with(&native, |teardown, _| teardown.get().phase == Phase::Closed);
        assert!(closed, "a teardown that ended every place closes its sheet");
    }

    #[test]
    fn sizes_read_in_the_largest_unit_under_a_thousand() {
        assert_eq!(sized(12), "12 B");
        assert_eq!(sized(12_000), "12.0 KB");
        assert_eq!(sized(86_400_000), "86.4 MB");
        assert_eq!(sized(1_400_000_000), "1.4 GB");
    }
}
