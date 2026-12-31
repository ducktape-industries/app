//! The sheet that ends a network here, drawn in Settings and in the launcher of a founding given
//! up: the plan, the person's confirm, each step's row as it ends, and the buttons each phase takes.

use super::super::entities::{Phase, Teardown, TeardownState};
use super::super::ink::*;
use super::sheet::Sheet;
use crate::a11y::Control as _;
use ducktape_host::locale::{Phrase, Tongue, Words};
use ducktape_host::teardown::{
    AccountKeys, Ended, Ending, Hears, OnChain, Plan, Risk, Row, Standing, State, Step, Walk, What,
    Why, Workspace,
};
use gpui_kit::*;

const KEPT: Phrase = crate::sentences::kept_ducktape_and_its_other;
const LINKS_STAY: Phrase = crate::sentences::end_it_anyway_other_networks;
const NOBODY_IS_TOLD: Phrase = crate::sentences::end_it_anyway_nobody_in;
const MAY_STOP: Phrase = crate::sentences::delete_it_anyway_network_may;
const STAYS_LISTED: Phrase = crate::sentences::delete_it_anyway_network_may_go;

/// What the sheet and the network's row say for one ending.
struct Said {
    title: Words,
    lead: Words,
    act: Words,
    under_way: Words,
    ended: Words,
    again: Words,
    cannot: Words,
}

impl Said {
    fn of(ending: Ending, name: &str, t: Tongue) -> Said {
        match ending {
            Ending::Node => Said {
                title: say!(t, end_name, name),
                lead: say!(t, everything_below_happens_in_this),
                act: say!(t, end_network),
                under_way: say!(t, ending_name, name),
                ended: say!(t, ended_name, name),
                again: say!(t, end_again),
                cannot: say!(t, cant_end_name, name),
            },
            Ending::Member => Said {
                title: say!(t, remove_name_from_this_computer, name),
                lead: say!(t, network_keeps_running_on_its),
                act: say!(t, remove),
                under_way: say!(t, removing_name_from_this_computer, name),
                ended: say!(t, removed_name_from_this_computer, name),
                again: say!(t, remove_again),
                cannot: say!(t, cant_remove_name_from_this, name),
            },
            Ending::Keys => Said {
                title: say!(t, remove_key_for_name_from, name),
                lead: say!(t, everything_below_goes_from_this),
                act: say!(t, remove_key),
                under_way: say!(t, removing_key_for_name, name),
                ended: say!(t, removed_key_for_name, name),
                again: say!(t, remove_again),
                cannot: say!(t, cant_remove_key_for_name, name),
            },
        }
    }

    /// The words for what the sheet's walk does. A ticked node goes too, so it removes more than a key.
    fn on_the_sheet(state: &TeardownState, name: &str, t: Tongue) -> Said {
        let a_node_goes_untold = state.walk().is_some_and(Walk::takes_untold);
        match a_node_goes_untold {
            true => Said {
                lead: say!(t, everything_below_goes_in_this_order),
                ..Said::of(Ending::Member, name, t)
            },
            false => Said::of(state.ending(), name, t),
        }
    }
}

/// What a network's page offers for one ending: its row's title and hint, and the button that
/// opens the sheet, with the name it is read by.
pub(super) struct Offered {
    pub(super) title: Words,
    pub(super) hint: Words,
    pub(super) label: Words,
    pub(super) name: Words,
}

pub(super) fn offered(ending: Ending, name: &str, t: Tongue) -> Offered {
    let t = t.asking();
    let next = phrase!(next_page_shows_every_step);
    let (title, hint, label) = match ending {
        Ending::Node => (
            say!(t, end_name, name),
            say!(t, its_node_runs_on_this, next),
            say!(t, end),
        ),
        Ending::Member => (
            say!(t, remove_from_this_computer),
            say!(t, name_keeps_running_on_its, name, next),
            say!(t, remove_dots),
        ),
        Ending::Keys => (
            say!(t, remove_this_computers_key),
            say!(t, deletes_key_this_computer_signs, name, next),
            say!(t, remove_key_dots),
        ),
    };
    let name = match ending {
        Ending::Keys => say!(t, remove_key_for_name_from_this, name),
        Ending::Node | Ending::Member => Said::of(ending, name, t).title,
    };
    Offered {
        title,
        hint,
        label,
        name,
    }
}

pub(super) fn sheet(
    state: &TeardownState,
    teardown: &Entity<Teardown>,
    ink: &Ink,
    t: Tongue,
) -> Sheet {
    let t = t.asking();
    let name = state.ends.as_ref().map_or_else(
        || say!(t, this_network),
        |ends| Words::as_is(ends.name.clone()),
    );
    let said = Said::on_the_sheet(state, &name, t);
    let (title, lead) = titled(state, &said, t);
    Sheet {
        title,
        lead,
        body: body(state, &name, teardown, ink, t),
        verbs: verbs(state, &said, teardown, ink, t),
    }
}

fn body(
    state: &TeardownState,
    name: &str,
    teardown: &Entity<Teardown>,
    ink: &Ink,
    t: Tongue,
) -> Vec<AnyElement> {
    let Some(walk) = state.walk() else {
        return Vec::new();
    };
    let phase = state.phase();
    let drawn = |on_the_chain: bool| -> Vec<AnyElement> {
        let rows = walk.rows.iter();
        let rows = rows.filter(|row| row.step.on_the_network() == on_the_chain);
        rows.map(|row| line(row, walk, teardown, ink, t)).collect()
    };
    let mut network = unread_notes(&walk.plan, ink, t);
    network.extend(drawn(true));
    let network = (!network.is_empty())
        .then(|| section("teardown-network", say!(t, on_network), network, ink));
    let mut computer = key_note(&walk.plan.account, name, ink, t);
    computer.extend(untold_notes(&walk.plan, ink, t));
    computer.extend(drawn(false));
    let computer = (!computer.is_empty()).then(|| {
        section(
            "teardown-computer",
            say!(t, on_this_computer),
            computer,
            ink,
        )
    });
    let kept = note("teardown-kept", KEPT.said(t), ink.muted).into_any_element();
    let asked = match phase {
        Phase::Confirming => checks(walk, teardown, ink, t),
        _ => Vec::new(),
    };
    let risk = walk.insistable().filter(|_| phase != Phase::Waiting);
    let anyway = risk.map(|risk| anyway(risk, teardown, ink, t));
    network
        .into_iter()
        .chain(computer)
        .chain(std::iter::once(kept))
        .chain(asked)
        .chain(anyway)
        .collect()
}

fn checks(walk: &Walk, teardown: &Entity<Teardown>, ink: &Ink, t: Tongue) -> Vec<AnyElement> {
    let undone = walk.plan.unread().then(|| {
        let said = match &walk.plan.chain {
            OnChain::Unreadable(_) if walk.plan.node.is_some() => MAY_STOP.said(t),
            OnChain::Unreadable(_) => STAYS_LISTED.said(t),
            _ if walk.plan.leaves_all_untold() => NOBODY_IS_TOLD.said(t),
            _ => LINKS_STAY.said(t),
        };
        let on = walk.undone_confirmed();
        check(
            "teardown-undone",
            said,
            on,
            move |teardown, cx| teardown.confirm_undone(!on, cx),
            teardown,
            ink,
        )
    });
    let unsaid = walk.plan.untold.workspaces.iter().map(|unsaid| {
        let path = unsaid.workspace.path.clone();
        let shown = path.display().to_string();
        let on = walk.takes(&path);
        let takes = match unsaid.workspace.stays {
            true => say!(t, stop_node_in_shown_too, shown),
            false => say!(t, delete_shown_too_network_this, shown),
        };
        check(
            format!("teardown-take-{shown}"),
            takes,
            on,
            move |teardown, cx| teardown.take(&path, !on, cx),
            teardown,
            ink,
        )
    });
    undone.into_iter().chain(unsaid).collect()
}

/// The way out of every step that waits or was refused: on to deleting it here without that step, for the `risk` said
/// beside it.
fn anyway(risk: Risk, teardown: &Entity<Teardown>, ink: &Ink, t: Tongue) -> AnyElement {
    let risk = match risk {
        Risk::LinksStay => say!(t, other_networks_keep_showing_their),
        Risk::SomebodyUntold => say!(t, whoever_was_not_told_keeps),
        Risk::NetworkStops => say!(t, others_may_be_left_without),
        Risk::StaysListed => say!(t, network_may_go_on_listing),
        Risk::NodeStays => say!(t, node_would_not_go_so),
    };
    let teardown = teardown.clone();
    let delete = button(
        "teardown-anyway",
        say!(t, delete_it_here_anyway),
        Kind::Danger,
        move |cx| teardown.update(cx, |teardown, cx| teardown.delete_here(cx)),
        false,
        ink,
    );
    let risk = note("teardown-anyway-risk", risk, ink.muted);
    div()
        .flex()
        .items_center()
        .gap(px(24.))
        .child(risk.flex_1().min_w_0())
        .child(delete)
        .into_any_element()
}

fn untold_notes(plan: &Plan, ink: &Ink, t: Tongue) -> Vec<AnyElement> {
    let said = |id: &'static str, text: Words| {
        let told = note(id, text, ink.danger);
        told.py(px(12.)).into_any_element()
    };
    let unsaid = (!plan.untold.workspaces.is_empty())
        .then(|| said("teardown-unsaid", say!(t, this_computer_keeps_node_but)));
    let unlisted = (!plan.untold.places.is_empty())
        .then(|| said("teardown-unlisted", say!(t, part_of_it_could_not)));
    unsaid.into_iter().chain(unlisted).collect()
}

/// What a reason tells the person beyond that something failed.
pub(super) fn told_by(why: &Why, t: Tongue) -> Option<Words> {
    let told = match why {
        Why::ConnectedTo(other) => {
            return Some(say!(t, app_is_connected_to_other, other));
        }
        Why::LeavesFirst => say!(t, this_node_runs_network_with),
        Why::LastNow => say!(t, every_other_computer_that_keeps),
        Why::HaloOff => say!(t, this_computers_halo_for_this),
        Why::HaloAway => say!(t, this_computers_halo_cant_connect),
        Why::NotAllowed => say!(t, this_computer_doesnt_let_app),
        Why::OthersApprove => say!(t, your_approval_is_in_others),
        Why::InDoubt => say!(t, sent_but_there_was_no),
        Why::Logged => return None,
    };
    Some(told)
}

fn why_refused(step: &Step, why: &Why, t: Tongue) -> Words {
    let failed = match step {
        Step::Links => say!(t, links_could_not_be_closed),
        Step::Tell => say!(t, people_in_it_could_not),
        Step::Leave => say!(t, this_computer_could_not_leave),
        Step::Node(_) => say!(t, node_could_not_be_taken),
        Step::Place(_) => say!(t, this_computer_could_not_delete),
    };
    told_by(why, t).unwrap_or_else(|| {
        let logged = say!(t, apps_log_says_why_settings);
        Words::joined([failed, logged], " ")
    })
}

fn unread_notes(plan: &Plan, ink: &Ink, t: Tongue) -> Vec<AnyElement> {
    let said =
        |id: &'static str, text: Words| note(id, text, ink.danger).py(px(12.)).into_any_element();
    match &plan.chain {
        OnChain::Unreadable(why) => {
            let unread = say!(t, cant_read_network);
            let why = told_by(why, t).unwrap_or(unread);
            let unread = match plan.node.is_some() {
                true => say!(t, why_if_this_node_still, why),
                false => say!(t, why_if_this_computer_is, why),
            };
            vec![said("teardown-unread", unread)]
        }
        OnChain::Read(Standing { links: Ok(_), .. }) => Vec::new(),
        OnChain::Read(Standing {
            links: Err(why), ..
        }) => {
            let unread = say!(t, cant_read_this_networks_links);
            let why = told_by(why, t).unwrap_or(unread);
            let untold = (plan.leaves_all_untold()).then(|| say!(t, nobody_in_it_is_told));
            let why = Words::joined([Some(why), untold].into_iter().flatten(), " ");
            vec![said("teardown-unread-links", why)]
        }
        OnChain::Elsewhere | OnChain::Unstarted => Vec::new(),
    }
}

fn key_note(account: &AccountKeys, name: &str, ink: &Ink, t: Tongue) -> Vec<AnyElement> {
    let (text, color) = match account {
        AccountKeys::Unneeded | AccountKeys::Others => return Vec::new(),
        AccountKeys::Only => (say!(t, this_computer_keeps_only_key, name), ink.danger),
        AccountKeys::Unread(_) => (say!(t, cant_tell_whether_your_account, name), ink.danger),
    };
    let note = note("teardown-key", text, color).py(px(12.));
    vec![note.into_any_element()]
}

fn titled(state: &TeardownState, words: &Said, t: Tongue) -> (Words, Words) {
    match (state.phase(), &state.walk) {
        (Phase::Reading, _) | (_, None) => (
            words.title.clone(),
            say!(t, reading_what_this_touches_nothing),
        ),
        (_, Some(Err(_))) => (
            words.cannot.clone(),
            say!(t, this_computers_nodes_could_not_be),
        ),
        (Phase::Confirming, Some(Ok(walk))) => match &walk.plan.chain {
            OnChain::Unreadable(_) => (
                words.title.clone(),
                match walk.plan.node.is_some() {
                    true => say!(t, whether_network_still_counts_on),
                    false => say!(t, whether_this_computer_is_still),
                },
            ),
            OnChain::Elsewhere | OnChain::Unstarted | OnChain::Read(_) => {
                (words.title.clone(), words.lead.clone())
            }
        },
        (Phase::Waiting, Some(Ok(walk))) => (words.under_way.clone(), waits_for(walk, t)),
        (Phase::Asking | Phase::Running | Phase::Closed, _) => {
            (words.under_way.clone(), say!(t, each_step_runs_in_this))
        }
        (Phase::Ended, _) => match state.all_gone() {
            true => (words.ended.clone(), say!(t, everything_below_is_gone)),
            false => (
                words.under_way.clone(),
                not_all_gone(state, &words.again, t),
            ),
        },
    }
}

fn waits_for(walk: &Walk, t: Tongue) -> Words {
    match walk.under_way().map(|row| &row.step) {
        Some(Step::Links) => say!(t, links_are_closed_node_stays),
        Some(Step::Tell) => say!(t, everyone_in_it_is_being),
        _ => say!(t, network_still_counts_on_this),
    }
}

fn not_all_gone(state: &TeardownState, again: &Words, t: Tongue) -> Words {
    match state.walk().and_then(Walk::blocked_by) {
        Some(Why::InDoubt) => say!(t, stopped_because_one_step_could, again),
        Some(_) => say!(t, step_was_refused_so_nothing, again),
        None => say!(t, part_of_it_could_not_be, again),
    }
}

fn section(id: &'static str, head: Words, rows: Vec<AnyElement>, ink: &Ink) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(px(6.))
        .child(
            sans(600, SECONDARY)
                .text_color(ink.muted)
                .child(capitals(id, head)),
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

/// The node workspace a step takes off, as the plan read it.
fn workspace_of<'a>(plan: &'a Plan, step: &Step) -> Option<&'a Workspace> {
    let Step::Node(path) = step else {
        return None;
    };
    let unsaid = plan.untold.workspaces.iter();
    let unsaid = unsaid.map(|unsaid| &unsaid.workspace);
    let mut kept = plan.node.iter().chain(unsaid);
    kept.find(|kept| kept.path == *path)
}

fn described(step: &Step, plan: &Plan, t: Tongue) -> (String, Words, Option<Words>) {
    let shown = |path: &std::path::Path| path.display().to_string();
    match step {
        Step::Links => (
            "links".to_owned(),
            say!(t, close_links_to_other_networks),
            Some(Words::as_is(listed(
                plan.links().iter().map(|link| &link.name),
            ))),
        ),
        Step::Tell => ("tell".to_owned(), say!(t, tell_everyone_in_it), None),
        Step::Leave => ("leave".to_owned(), say!(t, take_this_computer_out_of), None),
        Step::Node(path) => (
            format!("node-{}", shown(path)),
            match workspace_of(plan, step).is_some_and(|workspace| workspace.stays) {
                true => say!(t, stop_node_its_folder_stays),
                false => say!(t, stop_node_and_delete_its),
            },
            Some(Words::as_is(shown(path))),
        ),
        Step::Place(What::Keys(path)) => (
            format!("keys-{}", shown(path)),
            say!(t, delete_networks_keys),
            Some(Words::as_is(shown(path))),
        ),
        Step::Place(What::DeviceKey(name)) => (
            format!("device-key-{name}"),
            say!(t, delete_device_key),
            Some(say!(t, keychain_name, name)),
        ),
        Step::Place(What::Halo(path)) => (
            format!("halo-{}", shown(path)),
            say!(t, stop_and_delete_this_computers),
            Some(Words::as_is(shown(path))),
        ),
    }
}

fn listed<'a>(names: impl Iterator<Item = &'a String>) -> String {
    let names: Vec<&str> = names.map(String::as_str).collect();
    names.join(", ")
}

fn folder_of(step: &Step) -> Option<&std::path::Path> {
    match step {
        Step::Node(path) | Step::Place(What::Keys(path) | What::Halo(path)) => Some(path),
        Step::Place(What::DeviceKey(_)) | Step::Links | Step::Tell | Step::Leave => None,
    }
}

fn bytes_of(plan: &Plan, step: &Step) -> Option<u64> {
    let bytes = match step {
        Step::Node(_) => workspace_of(plan, step).map(|workspace| workspace.bytes),
        Step::Place(what) => (plan.places.iter())
            .find(|place| place.what == *what)
            .map(|place| place.bytes),
        Step::Links | Step::Tell | Step::Leave => None,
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

fn who_hears(hears: &Hears, t: Tongue) -> Words {
    let Hears::People { named, more } = hears else {
        return say!(t, your_other_devices_say_that);
    };
    let who = listed(named.iter());
    match (named.len(), more) {
        (0, _) => say!(t, everyone_in_it_sees_that),
        (1, 0) => say!(t, who_sees_that_you_ended, who),
        (_, 0) => say!(t, who_see_that_you_ended, who),
        (_, more) => say!(t, who_and_more_others_see, who, more),
    }
}

/// What stands under a step's row: what it ends beyond what it says, whom it waits for and what going on leaves
/// behind, or why it was refused.
fn under(row: &Row, plan: &Plan, ink: &Ink, t: Tongue) -> Option<(Words, Hsla)> {
    let told = match (&row.state, &row.step) {
        (State::Due | State::Running, Step::Tell) => who_hears(plan.hears()?, t),
        (State::Waits(_), Step::Tell) => say!(t, phones_hear_it_a_little),
        (State::Due, Step::Leave) => say!(t, what_it_does_for_network),
        (State::Running, Step::Leave) => say!(t, no_answer_comes_while_networks),
        (State::Waits(names), Step::Links) => {
            let who = listed(names.iter());
            match names.len() {
                0 | 1 => say!(t, who_has_not_heard_yet, who),
                _ => say!(t, who_have_not_heard_yet, who),
            }
        }
        (State::Waits(_), _) => say!(t, stopping_it_now_can_stop),
        (State::Ended(Ended::Refused(why)), step) => {
            let color = match why {
                Why::InDoubt => ink.muted,
                _ => ink.danger,
            };
            return Some((why_refused(step, why, t), color));
        }
        (State::Due | State::Running | State::Ended(_), _) => return None,
    };
    Some((told, ink.muted))
}

fn line(row: &Row, walk: &Walk, teardown: &Entity<Teardown>, ink: &Ink, t: Tongue) -> AnyElement {
    let (key, what, place) = described(&row.step, &walk.plan, t);
    let id = |part: &str| SharedString::from(format!("teardown-{key}-{part}"));
    let told = |part: &str, text: Words, color: Hsla| {
        sans(500, SECONDARY)
            .text_color(color)
            .child(words(id(part), text))
    };
    let waits = matches!(row.state, State::Waits(_));
    let ended = match &row.state {
        State::Due | State::Waits(_) => None,
        State::Running => Some(div().child(spinner(id("running"), ink.muted))),
        State::Ended(ended) => {
            let (text, color) = match ended {
                Ended::Done => (say!(t, done), ink.ok),
                Ended::Gone => (say!(t, gone), ink.muted),
                Ended::Unknown | Ended::Refused(Why::InDoubt) => (say!(t, not_known), ink.muted),
                Ended::Skipped => (say!(t, not_done), ink.muted),
                Ended::Refused(_) => (say!(t, refused), ink.danger),
            };
            Some(told("state", text, color))
        }
    };
    let turning = waits.then(|| spinner(id("running"), ink.muted));
    let under = under(row, &walk.plan, ink, t).map(|(text, color)| {
        div()
            .flex()
            .items_center()
            .gap(px(6.))
            .pt(px(4.))
            .children(turning)
            .child(told("under", text, color).min_w_0())
    });
    let pass = waits.then(|| {
        let teardown = teardown.clone();
        let label = match &row.step {
            Step::Links | Step::Tell => say!(t, go_on_anyway),
            _ => say!(t, stop_anyway),
        };
        button(
            id("pass"),
            label,
            Kind::Small,
            move |cx| teardown.update(cx, |teardown, cx| teardown.go_on(cx)),
            false,
            ink,
        )
    });
    let head = div()
        .flex()
        .items_center()
        .gap(px(24.))
        .child(
            sans(500, BODY)
                .flex_1()
                .min_w_0()
                .child(words(id("what"), what)),
        )
        .children(ended);
    let size = bytes_of(&walk.plan, &row.step).map(|bytes| {
        mono(400, SECONDARY)
            .text_color(ink.muted)
            .child(words(id("size"), Words::as_is(sized(bytes))))
    });
    let place = place.map(|place| {
        let place = match folder_of(&row.step) {
            Some(folder) => {
                let whole = folder.display().to_string();
                copyable(id("where"), place, whole, ink).into_any_element()
            }
            None => (div().min_w_0().truncate())
                .child(words(id("where"), place))
                .into_any_element(),
        };
        let place = mono(400, SECONDARY)
            .flex_1()
            .min_w_0()
            .flex()
            .text_color(ink.muted)
            .child(place);
        div().flex().gap(px(24.)).child(place).children(size)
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
                .child(head)
                .children(place)
                .children(under),
        )
        .children(pass)
        .into_any_element()
}

fn check(
    id: impl Into<SharedString>,
    said: Words,
    on: bool,
    press: impl Fn(&mut Teardown, &mut Context<Teardown>) + 'static,
    teardown: &Entity<Teardown>,
    ink: &Ink,
) -> AnyElement {
    let id = id.into();
    let teardown = teardown.clone();
    let mark = check_mark(on, ink);
    crate::a11y::keyboard(
        div()
            .id(id)
            .control(Role::CheckBox, said.clone())
            .aria_toggled(on.into())
            .flex()
            .items_center()
            .gap(px(10.))
            .cursor_pointer()
            .on_click(move |_, _, cx| teardown.update(cx, |teardown, cx| press(teardown, cx)))
            .child(mark)
            .child(sans(400, BODY).min_w_0().child(said)),
        ink.ink,
    )
    .into_any_element()
}

fn verbs(
    state: &TeardownState,
    words: &Said,
    teardown: &Entity<Teardown>,
    ink: &Ink,
    t: Tongue,
) -> Vec<AnyElement> {
    let on = |act: fn(&mut Teardown, &mut Context<Teardown>)| {
        let teardown = teardown.clone();
        move |cx: &mut App| teardown.update(cx, act)
    };
    let cancel = |label: Words| {
        button(
            "teardown-close",
            label,
            Kind::Secondary,
            on(Teardown::close),
            false,
            ink,
        )
    };
    let close = say!(t, close);
    let phase = state.phase();
    let ready = (state.walk()).is_some_and(|walk| !walk.needs_undone_confirmed());
    let press = match ready {
        true => Press::Ready,
        false => Press::Off,
    };
    match phase {
        Phase::Reading => vec![cancel(say!(t, cancel))],
        Phase::Confirming => vec![
            cancel(say!(t, cancel)),
            button(
                "teardown-end",
                words.act.clone(),
                Kind::Danger,
                on(Teardown::end),
                press,
                ink,
            ),
        ],
        Phase::Asking | Phase::Waiting => vec![cancel(close)],
        Phase::Running | Phase::Closed => Vec::new(),
        Phase::Ended => {
            let again = (!state.all_gone()).then(|| {
                button(
                    "teardown-again",
                    words.again.clone(),
                    Kind::Primary,
                    on(Teardown::again),
                    false,
                    ink,
                )
            });
            std::iter::once(cancel(close)).chain(again).collect()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Ink, Said, TeardownState, Tongue, Words, sheet, sized, why_refused};
    use crate::shell::WindowKind;
    use crate::shell::entities::{Entities, Phase, SettingsPage};
    use crate::shell::layers::tests::{Seed, drawn, named, open_console, press};
    use ducktape_host::backend::RecentEndpoint;
    use ducktape_host::contract::testing::{TestComputer, computer_counted, computer_for_test};
    use ducktape_host::session::{KnownState, NodeRun, known_networks};
    use ducktape_host::teardown::{
        AccountKeys, Chain, Counted, Ended, Ending, Hears, Link, OnChain, Place, Plan, Standing,
        Step, Told, Unsaid, Untold, Walk, What, Why, Workspace,
    };
    use gpui_kit::{TestAppContext, VisualTestContext};
    use std::path::PathBuf;

    const NODE: &str = "http://127.0.0.1:8545";
    const STOPS: &str = "Stop the node and delete its files";

    fn node_at(path: &str) -> Workspace {
        Workspace {
            path: PathBuf::from(path),
            bytes: 1,
            stays: false,
        }
    }

    fn reached(url: &str, network: &str, founded: u64) -> RecentEndpoint {
        RecentEndpoint {
            url: url.to_owned(),
            network: network.to_owned(),
            founded,
            genesis: None,
            signed_in: false,
        }
    }

    fn home_net_page(
        node: Option<Workspace>,
        keys: What,
        cx: &mut TestAppContext,
    ) -> (Entities, &'static TestComputer, VisualTestContext) {
        let computer = computer_for_test(node, vec![keys]);
        let (app, native) = home_net_opened(cx);
        (app, computer, native)
    }

    fn home_net_opened(cx: &mut TestAppContext) -> (Entities, VisualTestContext) {
        let home = reached(NODE, "home-net", 1);
        let mut seed = connected_to(&home);
        seed.known = KnownState::reached(vec![home]);
        let (app, mut native) = networks_page(seed, cx);
        press("Open home-net", &mut native);
        (app, native)
    }

    fn connected_to(node: &RecentEndpoint) -> Seed {
        let mut seed = Seed::boot();
        seed.session.connected_rpc = node.url.clone();
        seed.session.network = node.network.clone();
        seed.session.founded = node.founded;
        seed
    }

    fn networks_page(seed: Seed, cx: &mut TestAppContext) -> (Entities, VisualTestContext) {
        let (app, _, _, mut console) = open_console(seed, cx);
        app.windows.update(&mut console, |windows, cx| {
            windows.open_settings(Some(SettingsPage::Networks), cx)
        });
        console.run_until_parked();
        let settings = WindowKind::View(crate::ui::layout::Content::Settings);
        let handle = app.windows.read_with(&console, |windows, _| {
            let (key, _) = (windows.by_window().iter())
                .find(|(_, own)| own.kind == settings)
                .expect("Settings opens in a window of its own");
            windows.handles()[key]
        });
        let mut native = VisualTestContext::from_window(handle, &console);
        native.update(|window, _| window.activate_window());
        native.run_until_parked();
        (app, native)
    }

    /// How many buttons the open sheet has while its plan is still read, and once it asks.
    fn offered_while_it_reads(app: &Entities, native: &mut VisualTestContext) -> [usize; 2] {
        let teardown = &app.net.teardown;
        native.update(|_, cx| {
            let asks = teardown.read(cx).get().clone();
            let reads = TeardownState {
                walk: None,
                ..asks.clone()
            };
            let (ink, t) = (
                Ink::of(ducktape_host::theme::chosen(cx), false),
                Tongue::of(cx),
            );
            [reads, asks].map(|state| sheet(&state, teardown, &ink, t).verbs.len())
        })
    }

    #[gpui_kit::test]
    fn a_network_no_node_here_runs_offers_removing_its_key_and_removes_only_this_computers_key(
        cx: &mut TestAppContext,
    ) {
        let keys = What::Keys(PathBuf::from("/remotes/home-net"));
        let (app, computer, mut native) = home_net_page(None, keys.clone(), cx);
        let page = drawn(&mut native);
        let remove_key = "Remove key for home-net from this computer";
        let sheet = "Remove the key for home-net from this computer";
        assert!(named(&page, remove_key), "{page:?}");
        assert!(!named(&page, "End home-net"), "{page:?}");
        press(remove_key, &mut native);
        let confirming = drawn(&mut native);
        assert!(named(&confirming, sheet), "{confirming:?}");
        assert!(
            named(
                &confirming,
                "Everything below goes from this computer, in this order. Nothing on the network changes, and it keeps running on its own nodes."
            ),
            "{confirming:?}"
        );
        assert!(
            named(&confirming, "Delete the network's keys"),
            "{confirming:?}"
        );
        assert!(!named(&confirming, STOPS), "{confirming:?}");
        assert!(
            computer.removed().is_empty(),
            "something was deleted before the confirm"
        );
        assert_eq!(offered_while_it_reads(&app, &mut native), [1, 2]);
        press("Remove key", &mut native);
        assert_eq!(computer.removed(), vec![Step::Place(keys)]);
        let closed = (app.net.teardown).read_with(&native, |teardown, _| {
            teardown.get().phase() == Phase::Closed
        });
        assert!(closed, "a teardown that ended every place closes its sheet");
    }

    #[gpui_kit::test]
    fn a_network_whose_node_runs_here_offers_end_and_its_sheet_stops_that_node(
        cx: &mut TestAppContext,
    ) {
        let keys = What::Keys(PathBuf::from("/remotes/home-net"));
        let node = node_at("/nodes/1a2b3c4d");
        let computer = computer_counted(Counted::Last, Some(node), vec![keys]);
        let (_app, mut native) = home_net_opened(cx);
        let page = drawn(&mut native);
        assert!(named(&page, "End home-net"), "{page:?}");
        assert!(
            !named(&page, "Remove key for home-net from this computer"),
            "{page:?}"
        );
        press("End home-net", &mut native);
        let confirming = drawn(&mut native);
        assert!(named(&confirming, "End home-net"), "{confirming:?}");
        assert!(named(&confirming, STOPS), "{confirming:?}");
        assert!(named(&confirming, "End network"), "{confirming:?}");
        assert!(
            computer.removed().is_empty(),
            "something was deleted before the confirm"
        );
    }

    #[gpui_kit::test]
    fn a_node_kept_here_goes_while_the_app_is_connected_to_another_network(
        cx: &mut TestAppContext,
    ) {
        let keys = What::Keys(PathBuf::from("/remotes/home-net"));
        let node = node_at("/nodes/1a2b3c4d");
        let path = node.path.clone();
        let computer = computer_counted(Counted::In, Some(node), vec![keys.clone()]);
        let other = reached("http://127.0.0.1:8546", "other-net", 2);
        let (app, mut native) = networks_page(connected_to(&other), cx);
        let known = app.known.clone();
        known.update(&mut native, |known, cx| {
            known.note(reached(NODE, "home-net", 1), None, cx);
            known.note(other, None, cx);
        });
        let nodes = app.common.local_nodes.clone();
        let network = ("home-net".to_owned(), 1);
        nodes.update(&mut native, |nodes, cx| {
            nodes.seed(path.clone(), network, NodeRun::Stopped, cx)
        });
        press("Open home-net", &mut native);
        press("End home-net", &mut native);
        assert!(computer.removed().is_empty(), "deleted before the confirm");
        press("Remove", &mut native);
        let gone = vec![Step::Node(path), Step::Place(keys)];
        assert_eq!(computer.removed(), gone);
        let left = known.read_with(&native, |known, _| known_networks(&known.get().networks));
        let names: Vec<&str> = left.iter().map(|network| network.name.as_str()).collect();
        assert_eq!(names, ["other-net"], "the ended network stays in the list");
    }

    #[gpui_kit::test]
    fn a_node_started_outside_ducktape_offers_its_start_and_only_this_computers_key_to_remove(
        cx: &mut TestAppContext,
    ) {
        let keys = What::Keys(PathBuf::from("/remotes/home-net"));
        let (app, _, mut native) = home_net_page(None, keys, cx);
        let nodes = app.common.local_nodes.clone();
        let outside = ducktape_host::session::Outside {
            said: Some(ducktape_host::locale::Phrase::as_is(
                "it does not run protocol 4",
            )),
            log: None,
            untaken: None,
        };
        let network = ("home-net".to_owned(), 1);
        let folder = PathBuf::from("/home/person/.ducktape");
        nodes.update(&mut native, |nodes, cx| {
            nodes.seed(folder.clone(), network, NodeRun::Apart(outside), cx)
        });
        let page = drawn(&mut native);
        for said in [
            "it does not run protocol 4",
            "It was started outside Ducktape. Once you start it here, Ducktape keeps it running.",
            "Remove key for home-net from this computer",
        ] {
            assert!(named(&page, said), "{said}: {page:?}");
        }
        assert!(!named(&page, "End home-net"), "{page:?}");
        press("Update and start", &mut native);
        let run = nodes.read_with(&native, |nodes, _| nodes.runs().get(&folder).cloned());
        let taking = matches!(run, Some(NodeRun::TakingOver { percent: 0, .. }));
        assert!(taking, "{run:?}");
    }

    #[gpui_kit::test]
    fn a_node_in_its_persons_own_folder_stops_and_the_sheet_says_the_folder_stays(
        cx: &mut TestAppContext,
    ) {
        let keys = What::Keys(PathBuf::from("/remotes/home-net"));
        let path = PathBuf::from("/home/person/.ducktape");
        let node = Workspace {
            path: path.clone(),
            bytes: 0,
            stays: true,
        };
        let computer = computer_counted(Counted::In, Some(node), vec![keys.clone()]);
        let (_app, mut native) = home_net_opened(cx);
        press("End home-net", &mut native);
        let confirming = drawn(&mut native);
        let stays = "Stop the node; its folder stays";
        assert!(named(&confirming, stays), "{confirming:?}");
        assert!(!named(&confirming, STOPS), "{confirming:?}");
        press("Remove", &mut native);
        let gone = vec![Step::Node(path), Step::Place(keys)];
        assert_eq!(computer.removed(), gone);
    }

    fn home_net() -> Chain {
        Chain {
            name: "home-net".to_owned(),
            founded: 1,
            genesis: None,
        }
    }

    fn node() -> Step {
        Step::Node(PathBuf::from("/nodes/1a2b3c4d"))
    }

    fn counted(counted: Counted, account: AccountKeys, keys: &What) -> Plan {
        Plan {
            network: home_net(),
            chain: OnChain::Read(Standing {
                counted,
                links: Ok(Vec::new()),
                hears: Ok(None),
            }),
            account,
            node: Some(node_at("/nodes/1a2b3c4d")),
            places: vec![Place {
                what: keys.clone(),
                present: true,
                bytes: 12_000,
            }],
            untold: Untold::default(),
        }
    }

    fn leaving(keys: &What) -> Plan {
        counted(Counted::Awaited, AccountKeys::Others, keys)
    }

    fn under_way(plan: Plan) -> Walk {
        let mut walk = Walk::new(plan);
        walk.confirm();
        walk.started(0);
        walk
    }

    #[gpui_kit::test]
    fn the_sheet_says_when_the_key_it_deletes_may_be_the_accounts_last(cx: &mut TestAppContext) {
        let keys = What::Keys(PathBuf::from("/remotes/home-net"));
        let (app, computer, mut native) = home_net_page(None, keys.clone(), cx);
        press("Remove key for home-net from this computer", &mut native);
        let only = "This computer keeps the only key of your account on home-net. Once it is deleted, nobody can use that account again.";
        let unread = "Can't tell whether your account on home-net has another key. If it has none, nobody can use it again.";
        let told = [
            (AccountKeys::Only, (true, false)),
            (AccountKeys::Unread(Why::Logged), (false, true)),
            (AccountKeys::Others, (false, false)),
        ];
        for (account, expected) in told {
            let walk = Walk::new(counted(Counted::Awaited, account.clone(), &keys));
            (app.net.teardown).update(&mut native, |teardown, cx| {
                teardown.seed(home_net(), walk, cx)
            });
            let shown = drawn(&mut native);
            let said = (named(&shown, only), named(&shown, unread));
            assert_eq!(said, expected, "{account:?}: {shown:?}");
        }
        assert!(computer.removed().is_empty());
    }

    #[gpui_kit::test]
    fn a_node_still_voting_shows_its_wait_and_goes_on_early_only_when_pressed(
        cx: &mut TestAppContext,
    ) {
        let keys = What::Keys(PathBuf::from("/remotes/home-net"));
        let (app, computer, mut native) = home_net_page(None, keys.clone(), cx);
        press("Remove key for home-net from this computer", &mut native);
        let mut walk = under_way(leaving(&keys));
        walk.told(0, Told::Waits(Vec::new()));
        (app.net.teardown).update(&mut native, |teardown, cx| {
            teardown.seed(home_net(), walk, cx)
        });
        let waiting = drawn(&mut native);
        let risk = "Stopping it now can stop the network for everyone.";
        assert!(named(&waiting, risk), "{waiting:?}");
        assert!(
            computer.removed().is_empty(),
            "deleted while it still votes"
        );
        press("Stop anyway", &mut native);
        assert_eq!(computer.removed(), vec![node(), Step::Place(keys)]);
    }

    #[gpui_kit::test]
    fn a_size_and_a_state_stand_at_the_rows_end_whether_or_not_a_step_ran(cx: &mut TestAppContext) {
        let keys = What::Keys(PathBuf::from("/remotes/home-net"));
        let (app, _, mut native) = home_net_page(None, keys.clone(), cx);
        press("Remove key for home-net from this computer", &mut native);
        let mut plan = leaving(&keys);
        plan.places.push(Place {
            what: What::DeviceKey("home-net".to_owned()),
            present: true,
            bytes: 0,
        });
        let due = Walk::new(plan);
        let mut under_way = due.clone();
        under_way.confirm();
        under_way.started(0);
        under_way.took(0, Ended::Unknown);
        under_way.started(1);
        under_way.took(1, Ended::Done);
        let mut shown = |walk| {
            (app.net.teardown).update(&mut native, |teardown, cx| {
                teardown.seed(home_net(), walk, cx)
            });
            drawn(&mut native)
        };
        let ends_at = |shown: &[(String, String, [f32; 4])], told: &str| {
            let row = shown.iter().find(|(_, name, _)| name == told);
            let (_, _, [_, _, right, _]) = row.unwrap_or_else(|| panic!("no {told} in {shown:?}"));
            *right
        };
        let (before, after) = (shown(due), shown(under_way));
        let edge = ends_at(&before, "12.0 KB");
        for told in ["12.0 KB", "Done", "Not known"] {
            let off = (ends_at(&after, told) - edge).abs();
            assert!(off < 1., "{told} stands {off} px off the edge: {after:?}");
        }
    }

    #[gpui_kit::test]
    fn a_step_the_network_answers_can_be_left_and_one_on_this_computer_runs_to_its_end(
        cx: &mut TestAppContext,
    ) {
        let keys = What::Keys(PathBuf::from("/remotes/home-net"));
        let (app, computer, mut native) = home_net_page(None, keys.clone(), cx);
        press("Remove key for home-net from this computer", &mut native);
        let asking = under_way(counted(Counted::In, AccountKeys::Others, &keys));
        let mut deleting = asking.clone();
        deleting.took(0, Ended::Done);
        deleting.started(1);
        let mut shown = |walk| {
            (app.net.teardown).update(&mut native, |teardown, cx| {
                teardown.seed(home_net(), walk, cx)
            });
            drawn(&mut native)
        };
        let closes = |shown: &[(String, String, [f32; 4])]| {
            let close = |(role, name, _): &&(String, String, [f32; 4])| {
                (role.as_str(), name.as_str()) == ("Button", "Close")
            };
            shown.iter().filter(close).count()
        };
        let deleting = shown(deleting);
        let asking = shown(asking);
        assert_eq!(closes(&asking), closes(&deleting) + 1, "{asking:?}");
        assert!(computer.removed().is_empty());
    }

    #[gpui_kit::test]
    fn a_network_that_never_hears_its_link_closed_is_gone_on_without_only_when_pressed(
        cx: &mut TestAppContext,
    ) {
        let keys = What::Keys(PathBuf::from("/remotes/home-net"));
        let (app, computer, mut native) = home_net_page(None, keys.clone(), cx);
        press("Remove key for home-net from this computer", &mut native);
        let mut plan = counted(Counted::Last, AccountKeys::Unneeded, &keys);
        plan.chain = OnChain::Read(Standing {
            counted: Counted::Last,
            links: Ok(["pond-house", "lakeside"].map(linked).to_vec()),
            hears: Ok(None),
        });
        let due = Walk::new(plan.clone());
        let mut walk = under_way(plan);
        walk.told(0, Told::Waits(vec!["lakeside".to_owned()]));
        let mut shown = |walk| {
            (app.net.teardown).update(&mut native, |teardown, cx| {
                teardown.seed(home_net(), walk, cx)
            });
            drawn(&mut native)
        };
        let before = shown(due);
        assert!(named(&before, "pond-house, lakeside"), "{before:?}");
        let waiting = shown(walk);
        let unheard = "lakeside has not heard yet. If you go on, it keeps showing the link until someone there closes it.";
        assert!(named(&waiting, unheard), "{waiting:?}");
        assert!(!named(&waiting, "Delete it here anyway"), "{waiting:?}");
        assert!(computer.removed().is_empty(), "gone before the press");
        press("Go on anyway", &mut native);
        assert_eq!(computer.removed(), vec![node(), Step::Place(keys)]);
    }

    #[gpui_kit::test]
    fn everyone_in_a_network_that_ends_is_named_and_the_node_stays_while_they_are_told(
        cx: &mut TestAppContext,
    ) {
        let keys = What::Keys(PathBuf::from("/remotes/home-net"));
        let (app, computer, mut native) = home_net_page(None, keys.clone(), cx);
        press("Remove key for home-net from this computer", &mut native);
        let mut plan = counted(Counted::Last, AccountKeys::Unneeded, &keys);
        plan.chain = OnChain::Read(Standing {
            counted: Counted::Last,
            links: Ok(Vec::new()),
            hears: Ok(Some(Hears::People {
                named: ["Jun", "Bora", "Sol"].map(str::to_owned).to_vec(),
                more: 4,
            })),
        });
        let due = Walk::new(plan.clone());
        let mut walk = under_way(plan);
        walk.told(0, Told::Waits(Vec::new()));
        let mut shown = |walk| {
            (app.net.teardown).update(&mut native, |teardown, cx| {
                teardown.seed(home_net(), walk, cx)
            });
            drawn(&mut native)
        };
        let before = shown(due);
        let who = "Jun, Bora, Sol and 4 others see that you ended it, and when.";
        assert!(named(&before, "Tell everyone in it"), "{before:?}");
        assert!(named(&before, who), "{before:?}");
        let waiting = shown(walk);
        let stays = "Everyone in it is being told. The node stays on until they have heard it.";
        assert!(named(&waiting, stays), "{waiting:?}");
        assert!(computer.removed().is_empty(), "gone before they heard it");
        press("Go on anyway", &mut native);
        assert_eq!(computer.removed(), vec![node(), Step::Place(keys)]);
    }

    fn linked(name: &str) -> Link {
        Link {
            id: 1,
            name: name.to_owned(),
            closed: false,
        }
    }

    fn deletes_it_here_anyway(leave: Option<Ended>, told: &str, cx: &mut TestAppContext) {
        let keys = What::Keys(PathBuf::from("/remotes/home-net"));
        let (app, computer, mut native) = home_net_page(None, keys.clone(), cx);
        press("Remove key for home-net from this computer", &mut native);
        let mut walk = under_way(counted(Counted::In, AccountKeys::Others, &keys));
        if let Some(ended) = leave {
            walk.took(0, ended);
        }
        (app.net.teardown).update(&mut native, |teardown, cx| {
            teardown.seed(home_net(), walk, cx)
        });
        let shown = drawn(&mut native);
        let risk = "The others may be left without this node, and their network may stop.";
        assert!(named(&shown, risk), "{shown:?}");
        assert!(named(&shown, told), "{shown:?}");
        assert!(computer.removed().is_empty(), "deleted before the press");
        press("Delete it here anyway", &mut native);
        assert_eq!(computer.removed(), vec![node(), Step::Place(keys)]);
    }

    #[gpui_kit::test]
    fn a_computer_that_keeps_only_a_halo_is_told_that_the_network_may_list_it(
        cx: &mut TestAppContext,
    ) {
        let halo = What::Halo(PathBuf::from("/halos/home-net-1"));
        let (app, _, mut native) = home_net_page(None, halo.clone(), cx);
        press("Remove home-net from this computer", &mut native);
        let mut only_a_halo = counted(Counted::In, AccountKeys::Unneeded, &halo);
        only_a_halo.node = None;
        let mut unread = only_a_halo.clone();
        unread.chain = OnChain::Unreadable(Why::HaloAway);
        let mut shown = |walk| {
            (app.net.teardown).update(&mut native, |teardown, cx| {
                teardown.seed(home_net(), walk, cx)
            });
            drawn(&mut native)
        };
        let leaving = shown(under_way(only_a_halo));
        let listed = "The network may go on listing this computer.";
        assert!(named(&leaving, listed), "{leaving:?}");
        let unread = shown(Walk::new(unread));
        let ticks = "Delete it anyway; the network may go on listing this computer";
        assert!(named(&unread, ticks), "{unread:?}");
        let away = "This computer's halo can't connect to this network right now. If this computer is still in it, the network goes on listing it.";
        assert!(named(&unread, away), "{unread:?}");
        let node = "Whether the network still counts on this computer's node could not be read.";
        assert!(!named(&unread, node), "{unread:?}");
    }

    #[gpui_kit::test]
    fn a_leave_no_block_ever_answers_is_left_by_deleting_it_here_anyway(cx: &mut TestAppContext) {
        let silent = "No answer comes while the network's other nodes are off.";
        deletes_it_here_anyway(None, silent, cx);
    }

    #[gpui_kit::test]
    fn a_refused_leave_is_left_by_deleting_it_here_anyway(cx: &mut TestAppContext) {
        let refused = Some(Ended::Refused(Why::Logged));
        let told = "This computer could not leave the network. The app's log says why. Settings, About shows where it is.";
        deletes_it_here_anyway(refused, told, cx);
    }

    #[test]
    fn a_refused_step_tells_what_the_person_can_act_on_and_otherwise_only_what_failed() {
        let told = |step, why| why_refused(&step, &why, ducktape_host::locale::Tongue::ENGLISH);
        assert_eq!(
            told(node(), Why::Logged),
            "The node could not be taken off this computer. The app's log says why. Settings, About shows where it is."
        );
        let connected = told(Step::Links, Why::ConnectedTo("other-net".to_owned()));
        assert!(connected.contains("connected to other-net"), "{connected}");
    }

    #[gpui_kit::test]
    fn a_step_nothing_tells_the_end_of_reads_as_not_known_and_never_as_refused(
        cx: &mut TestAppContext,
    ) {
        let keys = What::Keys(PathBuf::from("/remotes/home-net"));
        let (app, _computer, mut native) = home_net_page(None, keys.clone(), cx);
        press("Remove key for home-net from this computer", &mut native);
        let mut walk = under_way(counted(Counted::In, AccountKeys::Others, &keys));
        walk.took(0, Ended::Refused(Why::InDoubt));
        (app.net.teardown).update(&mut native, |teardown, cx| {
            teardown.seed(home_net(), walk, cx)
        });
        let shown = drawn(&mut native);
        assert!(named(&shown, "Not known"), "{shown:?}");
        assert!(!named(&shown, "Refused"), "{shown:?}");
        let untold = "Sent, but there was no word on whether it went through.";
        assert!(named(&shown, untold), "{shown:?}");
        let stopped = "Stopped, because one step could not be confirmed. Press Remove again and it is checked first.";
        assert!(named(&shown, stopped), "{shown:?}");
    }

    #[gpui_kit::test]
    fn a_step_nothing_tells_the_end_of_is_left_by_deleting_it_here_anyway(cx: &mut TestAppContext) {
        let untold = Some(Ended::Refused(Why::InDoubt));
        let told = "Sent, but there was no word on whether it went through.";
        deletes_it_here_anyway(untold, told, cx);
    }

    #[gpui_kit::test]
    fn a_node_that_says_no_network_goes_only_once_the_person_ticks_it(cx: &mut TestAppContext) {
        let keys = What::Keys(PathBuf::from("/remotes/home-net"));
        let (app, computer, mut native) = home_net_page(None, keys.clone(), cx);
        press("Remove key for home-net from this computer", &mut native);
        let unsaid = Unsaid {
            workspace: node_at("/nodes/9c0d1e2f"),
            why: Why::Logged,
        };
        let walk = Walk::new(Plan {
            chain: OnChain::Elsewhere,
            node: None,
            untold: Untold {
                workspaces: vec![unsaid],
                places: Vec::new(),
            },
            ..leaving(&keys)
        });
        (app.net.teardown).update(&mut native, |teardown, cx| {
            teardown.seed(home_net(), walk, cx)
        });
        let shown = drawn(&mut native);
        assert!(named(&shown, "Delete the network's keys"), "{shown:?}");
        assert!(!named(&shown, STOPS), "{shown:?}");
        let unchanged = "Everything below goes from this computer, in this order. Nothing on the network changes, and it keeps running on its own nodes.";
        assert!(named(&shown, unchanged), "{shown:?}");
        let risk = "Delete /nodes/9c0d1e2f too. The network this node ran may stop for everyone, for good.";
        press(risk, &mut native);
        let ticked = drawn(&mut native);
        assert!(named(&ticked, STOPS), "{ticked:?}");
        assert!(!named(&ticked, unchanged), "{ticked:?}");
        let untold = "Everything below goes, in this order. The node you ticked goes without telling its network first.";
        assert!(named(&ticked, untold), "{ticked:?}");
        assert!(!named(&ticked, "Remove key"), "{ticked:?}");
        press("Remove", &mut native);
        let unsaid = Step::Node(PathBuf::from("/nodes/9c0d1e2f"));
        assert_eq!(computer.removed(), vec![unsaid, Step::Place(keys)]);
    }

    #[test]
    fn each_ending_names_its_title_and_the_button_that_does_it() {
        let shown = |ending| {
            let words = Said::of(ending, "home-net", ducktape_host::locale::Tongue::ENGLISH);
            (words.title, words.act)
        };
        assert_eq!(
            shown(Ending::Node),
            (Words::as_is("End home-net"), Words::as_is("End network"))
        );
        assert_eq!(
            shown(Ending::Member),
            (
                Words::as_is("Remove home-net from this computer"),
                Words::as_is("Remove")
            )
        );
        assert_eq!(
            shown(Ending::Keys),
            (
                Words::as_is("Remove the key for home-net from this computer"),
                Words::as_is("Remove key")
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
