//! The settings page that ends a network here: the plan, the person's
//! confirm, each step's row as it ends, and the buttons each phase takes.

use super::super::entities::{Phase, Teardown, TeardownRow, TeardownState, TeardownStep};
use super::super::ink::*;
use crate::a11y::Control as _;
use ducktape_teardown::{Ended, Ending, OnChain, Plan, What};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

const KEPT: &str = "Kept: ~/.ducktape and its other workspaces, ~/.local/bin/ducktape, the app, other profiles and keys.";
const UNDONE: &str = "Delete the keys anyway; the network's steps stay undone";

/// What the sheet and the network's row say for one ending.
struct Words {
    title: String,
    lead: String,
    act: &'static str,
    under_way: String,
    ended: String,
    again: &'static str,
    cannot: String,
}

impl Words {
    fn of(ending: Ending, name: &str) -> Words {
        match ending {
            Ending::Node => Words {
                title: format!("End {name}"),
                lead: "Everything below goes, in this order. Nothing changes until you press End network.".to_owned(),
                act: "End network",
                under_way: format!("Ending {name}"),
                ended: format!("Ended {name}"),
                again: "End again",
                cannot: format!("Can't end {name}"),
            },
            Ending::Validator => Words {
                title: format!("Remove {name} from this computer"),
                lead: "The network keeps running on its other validators. This computer's part goes, in this order.".to_owned(),
                act: "Remove",
                under_way: format!("Removing {name} from this computer"),
                ended: format!("Removed {name} from this computer"),
                again: "Remove again",
                cannot: format!("Can't remove {name} from this computer"),
            },
            Ending::Keys => Words {
                title: format!("Remove the key for {name} from this computer"),
                lead: format!("Only this computer's key folder and device key for {name} go, in this order. Nothing on the network changes, and it keeps running on its own nodes."),
                act: "Remove key",
                under_way: format!("Removing the key for {name}"),
                ended: format!("Removed the key for {name}"),
                again: "Remove again",
                cannot: format!("Can't remove the key for {name}"),
            },
        }
    }
}

/// What a network's page offers for one ending: its row's title and hint, and the button that
/// opens the sheet, with the name it is read by.
pub(super) struct Offered {
    pub(super) title: String,
    pub(super) hint: String,
    pub(super) label: &'static str,
    pub(super) name: String,
}

pub(super) fn offered(ending: Ending, name: &str) -> Offered {
    const NEXT: &str = "The next page shows every step before anything happens.";
    let (title, hint, label) = match ending {
        Ending::Node => (
            format!("End {name}"),
            format!(
                "Its node runs on this computer. Ending it stops that node and deletes what it keeps here. {NEXT}"
            ),
            "End…",
        ),
        Ending::Validator => (
            "Remove from this computer".to_owned(),
            format!(
                "{name} keeps running on its other validators; only this computer's part goes. {NEXT}"
            ),
            "Remove…",
        ),
        Ending::Keys => (
            "Remove this computer's key".to_owned(),
            format!(
                "Deletes the key this computer signs with on {name}. The network and everyone on it carry on."
            ),
            "Remove key…",
        ),
    };
    Offered {
        title,
        hint,
        label,
        name: Words::of(ending, name).title,
    }
}

pub(super) fn sheet(state: &TeardownState, teardown: &Entity<Teardown>, ink: &Ink) -> AnyElement {
    let plan = match &state.plan {
        Some(Ok(plan)) => Some(plan),
        _ => None,
    };
    let name = plan.map_or_else(|| "this network".to_owned(), |plan| plan.ends.name.clone());
    let said = Words::of(state.ending(), &name);
    let (title, lead) = titled(state, &said);
    let unread = plan.and_then(|plan| match &plan.chain {
        OnChain::Unreadable(why) => Some(why.clone()),
        _ => None,
    });
    let waiting = state.phase == Phase::Waiting;
    let stated = state.rows.iter().any(|row| row.ended.is_some());
    let drawn = |row: &&TeardownRow| on_the_network(&row.step);
    let network: Vec<AnyElement> = (state.rows.iter().filter(drawn))
        .map(|row| line(row, plan, waiting, stated, teardown, ink))
        .collect();
    let computer: Vec<AnyElement> = (state.rows.iter().filter(|row| !drawn(row)))
        .map(|row| line(row, plan, waiting, stated, teardown, ink))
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
            .py(px(12.))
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
        .flex()
        .flex_col()
        .gap(px(24.))
        .text_color(ink.ink)
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(sans(600, 20.).child(words("teardown-title", title)))
                .child(note("teardown-lead", lead, ink.muted)),
        )
        .children(network)
        .children(computer)
        .child(note("teardown-kept", KEPT, ink.muted))
        .children(check)
        .child(
            div()
                .flex()
                .justify_end()
                .gap(px(12.))
                .children(verbs(state, &said, teardown, ink)),
        )
        .into_any_element()
}

fn titled(state: &TeardownState, words: &Words) -> (String, String) {
    match (state.phase, &state.plan) {
        (Phase::Reading, _) | (_, None) => (
            words.title.clone(),
            "Reading what this touches. Nothing changes yet.".to_owned(),
        ),
        (_, Some(Err(why))) => (words.cannot.clone(), why.clone()),
        (Phase::Confirming, Some(Ok(plan))) => match &plan.chain {
            OnChain::Unreadable(_) => (
                words.title.clone(),
                "The node on this computer does not answer, so what the network holds is not known.".to_owned(),
            ),
            OnChain::Elsewhere | OnChain::Read(_) => (words.title.clone(), words.lead.clone()),
        },
        (Phase::Waiting, _) => (
            words.under_way.clone(),
            "The next steps wait for the links: the node carries each request until the other network takes it.".to_owned(),
        ),
        (Phase::Running | Phase::Closed, _) => (
            words.under_way.clone(),
            "Each step runs in this order.".to_owned(),
        ),
        (Phase::Ended, _) => match state.all_gone() {
            true => (words.ended.clone(), "Everything below is gone.".to_owned()),
            false => (
                words.under_way.clone(),
                format!(
                    "A step was refused. {} once its reason is gone; only what is left comes back.",
                    words.again
                ),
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
        .gap(px(6.))
        .child(
            sans(600, 11.)
                .text_color(ink.muted)
                .child(words(id, head.to_uppercase())),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .border_t_1()
                .border_color(ink.line)
                .children(rows),
        )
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
            "stop the node · halo too".to_owned(),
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
        TeardownStep::Place(What::Halo(path)) => (
            format!("halo-{}", shown(path)),
            "Stop and delete this computer's halo".to_owned(),
            shown(path),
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
    stated: bool,
    teardown: &Entity<Teardown>,
    ink: &Ink,
) -> AnyElement {
    let (key, what, place) = described(&row.step);
    let size = plan.and_then(|plan| bytes_of(plan, &row.step)).map(sized);
    let id = |part: &str| SharedString::from(format!("teardown-{key}-{part}"));
    let told = |text: String, color: Hsla| {
        sans(500, 12.)
            .text_color(color)
            .child(words(id("state"), text))
    };
    let ended = row.ended.as_ref().map(|ended| match ended {
        Ended::Done => told("Done".to_owned(), ink.ok),
        Ended::Gone => told("Gone".to_owned(), ink.faint),
        Ended::Refused(why) => told(format!("Refused: {why}"), ink.danger),
    });
    let held = match (&row.ended, &row.step) {
        (None, TeardownStep::Link(link, Some(_))) if waiting => Some(link.clone()),
        _ => None,
    };
    let under = held.as_ref().map(|link| {
        told(
            format!("Waiting: {} has not taken the request yet", link.name),
            ink.muted,
        )
        .pt(px(4.))
    });
    let close = held.map(|link| {
        let teardown = teardown.clone();
        button(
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
        )
    });
    let column = stated.then(|| {
        div()
            .w(px(240.))
            .flex_shrink_0()
            .flex()
            .justify_end()
            .children(ended)
    });
    div()
        .flex()
        .items_center()
        .gap(px(24.))
        .py(px(12.))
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
                )
                .children(under),
        )
        .children(size.map(|size| {
            mono(400, 12.)
                .w(px(64.))
                .flex_shrink_0()
                .flex()
                .justify_end()
                .text_color(ink.muted)
                .child(words(id("size"), size))
        }))
        .children(column)
        .children(close)
        .into_any_element()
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
    words: &Words,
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
    match state.phase {
        Phase::Reading | Phase::Confirming => vec![
            cancel("Cancel"),
            button(
                "teardown-end",
                words.act,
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
                    words.again,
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
    use super::{Words, sized};
    use crate::shell::WindowKind;
    use crate::shell::entities::{Entities, Phase, SettingsPage};
    use crate::shell::layers::tests::{Seed, drawn, named, open_console, press};
    use ducktape_host::backend::RecentEndpoint;
    use ducktape_host::contract::testing::{TestComputer, computer_for_test};
    use ducktape_teardown::{Ending, What, Workspace};
    use gpui_kit::{TestAppContext, VisualTestContext};
    use std::path::PathBuf;

    const NODE: &str = "http://127.0.0.1:8545";

    fn home_net_page(
        node: Option<Workspace>,
        keys: What,
        cx: &mut TestAppContext,
    ) -> (Entities, &'static TestComputer, VisualTestContext) {
        let computer = computer_for_test(node, vec![keys]);
        let mut seed = Seed::boot();
        seed.known.recent_endpoints = vec![RecentEndpoint {
            url: NODE.to_owned(),
            network: "home-net".to_owned(),
            founded: 1,
            genesis: None,
            signed_in: false,
        }];
        seed.session.connected_rpc = NODE.to_owned();
        seed.session.network = "home-net".to_owned();
        seed.session.founded = 1;
        let (app, _, _, mut console) = open_console(seed, cx);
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
        press("Open home-net", &mut native);
        (app, computer, native)
    }

    #[gpui_kit::test]
    fn a_network_no_node_here_runs_offers_removing_its_key_and_removes_only_this_computers_key(
        cx: &mut TestAppContext,
    ) {
        let keys = What::Keys(PathBuf::from("/remotes/home-net"));
        let (app, computer, mut native) = home_net_page(None, keys.clone(), cx);
        let page = drawn(&mut native);
        let remove_key = "Remove the key for home-net from this computer";
        assert!(named(&page, remove_key), "{page:?}");
        assert!(!named(&page, "End home-net"), "{page:?}");
        press(remove_key, &mut native);
        let confirming = drawn(&mut native);
        assert!(named(&confirming, remove_key), "{confirming:?}");
        assert!(
            named(
                &confirming,
                "Only this computer's key folder and device key for home-net go, in this order. Nothing on the network changes, and it keeps running on its own nodes."
            ),
            "{confirming:?}"
        );
        assert!(
            named(&confirming, "Delete the network's keys"),
            "{confirming:?}"
        );
        assert!(!named(&confirming, "Stop the node"), "{confirming:?}");
        assert!(
            computer.removed().is_empty(),
            "something was deleted before the confirm"
        );
        press("Remove key", &mut native);
        assert_eq!(computer.removed(), vec![keys]);
        let closed = (app.net.teardown)
            .read_with(&native, |teardown, _| teardown.get().phase == Phase::Closed);
        assert!(closed, "a teardown that ended every place closes its sheet");
    }

    #[gpui_kit::test]
    fn a_network_whose_node_runs_here_offers_end_and_its_sheet_stops_that_node(
        cx: &mut TestAppContext,
    ) {
        let keys = What::Keys(PathBuf::from("/remotes/home-net"));
        let node = Workspace {
            path: PathBuf::from("/nodes/1a2b3c4d"),
            bytes: 1,
        };
        let (_app, computer, mut native) = home_net_page(Some(node), keys, cx);
        let page = drawn(&mut native);
        assert!(named(&page, "End home-net"), "{page:?}");
        assert!(
            !named(&page, "Remove the key for home-net from this computer"),
            "{page:?}"
        );
        press("End home-net", &mut native);
        let confirming = drawn(&mut native);
        assert!(named(&confirming, "End home-net"), "{confirming:?}");
        assert!(named(&confirming, "Stop the node"), "{confirming:?}");
        assert!(named(&confirming, "End network"), "{confirming:?}");
        assert!(
            computer.removed().is_empty(),
            "something was deleted before the confirm"
        );
    }

    #[test]
    fn each_ending_names_its_title_and_the_button_that_does_it() {
        let shown = |ending| {
            let words = Words::of(ending, "home-net");
            (words.title, words.act)
        };
        assert_eq!(
            shown(Ending::Node),
            ("End home-net".to_owned(), "End network")
        );
        assert_eq!(
            shown(Ending::Validator),
            ("Remove home-net from this computer".to_owned(), "Remove")
        );
        assert_eq!(
            shown(Ending::Keys),
            (
                "Remove the key for home-net from this computer".to_owned(),
                "Remove key"
            )
        );
    }

    #[test]
    fn sizes_read_in_the_largest_unit_under_a_thousand() {
        assert_eq!(sized(12), "12 B");
        assert_eq!(sized(12_000), "12.0 KB");
        assert_eq!(sized(86_400_000), "86.4 MB");
        assert_eq!(sized(1_400_000_000), "1.4 GB");
    }
}
