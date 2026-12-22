//! The settings page that ends a network here: the plan, the person's
//! confirm, each step's row as it ends, and the buttons each phase takes.

use super::super::entities::{Phase, Teardown, TeardownRow, TeardownState, TeardownStep};
use super::super::ink::*;
use crate::a11y::Control as _;
use ducktape_host::locale::Tongue;
use ducktape_teardown::{Ended, Ending, OnChain, Plan, What};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

const KEPT: &str = "Kept: ~/.ducktape and its other workspaces, ~/.local/bin/ducktape, the app, other profiles and keys.";
const UNDONE: &str = "Delete the keys anyway; the network's steps stay undone";
const KEPT_KO: &str =
    "남는 것: ~/.ducktape와 그 안의 다른 작업 공간, ~/.local/bin/ducktape, 앱, 다른 프로필과 키.";
const UNDONE_KO: &str = "그래도 키를 지웁니다. 네트워크 쪽 단계는 끝나지 않은 채로 남습니다";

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
    fn of(ending: Ending, name: &str, t: Tongue) -> Words {
        match ending {
            Ending::Node => Words {
                title: t.says(format!("End {name}"), format!("{name} 끝내기")),
                lead: t.says("Everything below goes, in this order. Nothing changes until you press End network.", "아래 항목이 이 순서대로 모두 사라집니다. 네트워크 끝내기를 누르기 전에는 아무것도 바뀌지 않습니다.").to_owned(),
                act: t.says("End network", "네트워크 끝내기"),
                under_way: t.says(format!("Ending {name}"), format!("{name} 끝내는 중")),
                ended: t.says(format!("Ended {name}"), format!("{name}을(를) 끝냈습니다")),
                again: t.says("End again", "다시 끝내기"),
                cannot: t.says(format!("Can't end {name}"), format!("{name}을(를) 끝낼 수 없습니다")),
            },
            Ending::Validator => Words {
                title: t.says(format!("Remove {name} from this computer"), format!("이 컴퓨터에서 {name} 제거")),
                lead: t.says("The network keeps running on its other validators. This computer's part goes, in this order.", "네트워크는 다른 검증자들 위에서 계속 돌아갑니다. 이 컴퓨터가 맡던 부분만 이 순서대로 사라집니다.").to_owned(),
                act: t.says("Remove", "제거"),
                under_way: t.says(format!("Removing {name} from this computer"), format!("이 컴퓨터에서 {name} 제거 중")),
                ended: t.says(format!("Removed {name} from this computer"), format!("이 컴퓨터에서 {name}을(를) 제거했습니다")),
                again: t.says("Remove again", "다시 제거"),
                cannot: t.says(format!("Can't remove {name} from this computer"), format!("이 컴퓨터에서 {name}을(를) 제거할 수 없습니다")),
            },
            Ending::Keys => Words {
                title: t.says(format!("Remove the key for {name} from this computer"), format!("이 컴퓨터에서 {name} 키 제거")),
                lead: t.says(format!("Only this computer's key folder and device key for {name} go, in this order. Nothing on the network changes, and it keeps running on its own nodes."), format!("이 컴퓨터에 있는 {name}의 키 폴더와 기기 키만 이 순서대로 사라집니다. 네트워크에서는 아무것도 바뀌지 않고, 네트워크는 자기 노드에서 계속 돌아갑니다.")),
                act: t.says("Remove key", "키 제거"),
                under_way: t.says(format!("Removing the key for {name}"), format!("{name} 키 제거 중")),
                ended: t.says(format!("Removed the key for {name}"), format!("{name} 키를 제거했습니다")),
                again: t.says("Remove again", "다시 제거"),
                cannot: t.says(format!("Can't remove the key for {name}"), format!("{name} 키를 제거할 수 없습니다")),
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

pub(super) fn offered(ending: Ending, name: &str, t: Tongue) -> Offered {
    let next = t.says(
        "The next page shows every step before anything happens.",
        "다음 화면에서 무엇이든 일어나기 전에 모든 단계를 보여 드립니다.",
    );
    let (title, hint, label) = match ending {
        Ending::Node => (
            format!("End {name}"),
            t.says(
                format!("Its node runs on this computer. Ending it stops that node and deletes what it keeps here. {next}"),
                format!("이 네트워크의 노드가 이 컴퓨터에서 돌아갑니다. 끝내면 그 노드를 멈추고 여기 보관된 것을 지웁니다. {next}"),
            ),
            t.says("End…", "끝내기…"),
        ),
        Ending::Validator => (
            t.says("Remove from this computer", "이 컴퓨터에서 제거").to_owned(),
            t.says(
                format!("{name} keeps running on its other validators; only this computer's part goes. {next}"),
                format!("{name}은(는) 다른 검증자들 위에서 계속 돌아가고, 이 컴퓨터가 맡던 부분만 사라집니다. {next}"),
            ),
            t.says("Remove…", "제거…"),
        ),
        Ending::Keys => (
            t.says("Remove this computer's key", "이 컴퓨터의 키 제거").to_owned(),
            t.says(
                format!("Deletes the key this computer signs with on {name}. The network and everyone on it carry on."),
                format!("이 컴퓨터가 {name}에서 서명할 때 쓰는 키를 지웁니다. 네트워크와 그 위의 모든 사람은 그대로입니다."),
            ),
            t.says("Remove key…", "키 제거…"),
        ),
    };
    Offered {
        title,
        hint,
        label,
        name: Words::of(ending, name, t).title,
    }
}

pub(super) fn sheet(
    state: &TeardownState,
    teardown: &Entity<Teardown>,
    ink: &Ink,
    t: Tongue,
) -> AnyElement {
    let plan = match &state.plan {
        Some(Ok(plan)) => Some(plan),
        _ => None,
    };
    let name = plan.map_or_else(
        || t.says("this network", "이 네트워크").to_owned(),
        |plan| plan.ends.name.clone(),
    );
    let said = Words::of(state.ending(), &name, t);
    let (title, lead) = titled(state, &said, t);
    let unread = plan.and_then(|plan| match &plan.chain {
        OnChain::Unreadable(why) => Some(why.clone()),
        _ => None,
    });
    let waiting = state.phase == Phase::Waiting;
    let stated = state.rows.iter().any(|row| row.ended.is_some());
    let drawn = |row: &&TeardownRow| on_the_network(&row.step);
    let network: Vec<AnyElement> = (state.rows.iter().filter(drawn))
        .map(|row| line(row, plan, waiting, stated, teardown, ink, t))
        .collect();
    let computer: Vec<AnyElement> = (state.rows.iter().filter(|row| !drawn(row)))
        .map(|row| line(row, plan, waiting, stated, teardown, ink, t))
        .collect();
    let network = match &unread {
        Some(why) => Some(section(
            "teardown-network",
            t.says("On the network", "네트워크에서"),
            vec![note(
                "teardown-unread",
                t.says(
                    format!("Can't read: {why} These steps stay undone, and once the keys are deleted nobody can do them."),
                    format!("읽을 수 없습니다: {why} 이 단계들은 끝나지 않은 채로 남고, 키가 지워지면 아무도 할 수 없게 됩니다."),
                ),
                ink.danger,
            )
            .py(px(12.))
            .into_any_element()],
            ink,
        )),
        None => (!network.is_empty())
            .then(|| section("teardown-network", t.says("On the network", "네트워크에서"), network, ink)),
    };
    let computer = (!computer.is_empty()).then(|| {
        section(
            "teardown-computer",
            t.says("On this computer", "이 컴퓨터에서"),
            computer,
            ink,
        )
    });
    let confirming = state.phase == Phase::Confirming;
    let check = (unread.is_some() && confirming)
        .then(|| undone_check(state.undone_confirmed, teardown, ink, t));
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
        .child(note("teardown-kept", t.says(KEPT, KEPT_KO), ink.muted))
        .children(check)
        .child(
            div()
                .flex()
                .justify_end()
                .gap(px(12.))
                .children(verbs(state, &said, teardown, ink, t)),
        )
        .into_any_element()
}

fn titled(state: &TeardownState, words: &Words, t: Tongue) -> (String, String) {
    match (state.phase, &state.plan) {
        (Phase::Reading, _) | (_, None) => (
            words.title.clone(),
            t.says(
                "Reading what this touches. Nothing changes yet.",
                "무엇이 영향을 받는지 읽는 중입니다. 아직 아무것도 바뀌지 않습니다.",
            )
            .to_owned(),
        ),
        (_, Some(Err(why))) => (words.cannot.clone(), why.clone()),
        (Phase::Confirming, Some(Ok(plan))) => match &plan.chain {
            OnChain::Unreadable(_) => (
                words.title.clone(),
                t.says(
                    "The node on this computer does not answer, so what the network holds is not known.",
                    "이 컴퓨터의 노드가 응답하지 않아 네트워크에 무엇이 남아 있는지 알 수 없습니다.",
                )
                .to_owned(),
            ),
            OnChain::Elsewhere | OnChain::Read(_) => (words.title.clone(), words.lead.clone()),
        },
        (Phase::Waiting, _) => (
            words.under_way.clone(),
            t.says(
                "The next steps wait for the links: the node carries each request until the other network takes it.",
                "다음 단계는 연결을 기다립니다. 상대 네트워크가 요청을 받을 때까지 노드가 요청을 계속 전합니다.",
            )
            .to_owned(),
        ),
        (Phase::Running | Phase::Closed, _) => (
            words.under_way.clone(),
            t.says("Each step runs in this order.", "각 단계가 이 순서대로 진행됩니다.").to_owned(),
        ),
        (Phase::Ended, _) => match state.all_gone() {
            true => (
                words.ended.clone(),
                t.says("Everything below is gone.", "아래 항목이 모두 사라졌습니다.").to_owned(),
            ),
            false => (
                words.under_way.clone(),
                t.says(
                    format!("A step was refused. {} once its reason is gone; only what is left comes back.", words.again),
                    format!("거절된 단계가 있습니다. 이유가 해소되면 '{}'를 누르세요. 남은 단계만 다시 진행합니다.", words.again),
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

fn described(step: &TeardownStep, t: Tongue) -> (String, String, String) {
    let shown = |path: &std::path::Path| path.display().to_string();
    match step {
        TeardownStep::Link(link, _) => (
            format!("link-{}", link.id),
            t.says(
                format!("Close the link to {}", link.name),
                format!("{}와의 연결 닫기", link.name),
            ),
            t.says(
                format!(
                    "pond@{} · ask its holder first, close once it arrives",
                    link.id
                ),
                format!(
                    "pond@{} · 먼저 상대에게 요청하고, 도착하면 닫습니다",
                    link.id
                ),
            ),
        ),
        TeardownStep::Model(model) => (
            format!("model-{}-{}", model.provider, model.name),
            t.says(
                format!("Remove the model account {}", model.name),
                format!("모델 계정 {} 제거", model.name),
            ),
            t.says(
                format!("{} · its node drops the credential", model.provider),
                format!("{} · 노드가 자격 증명을 버립니다", model.provider),
            ),
        ),
        TeardownStep::Leave => (
            "leave".to_owned(),
            t.says(
                "Take this node out of the validators",
                "이 노드를 검증자에서 빼기",
            )
            .to_owned(),
            t.says(
                "valset leave · the others keep the network running",
                "valset leave · 나머지 검증자가 네트워크를 계속 돌립니다",
            )
            .to_owned(),
        ),
        TeardownStep::Stop => (
            "stop".to_owned(),
            t.says("Stop the node", "노드 멈추기").to_owned(),
            t.says("stop the node · halo too", "노드 멈춤 · halo도 함께")
                .to_owned(),
        ),
        TeardownStep::Place(What::Workspace(path)) => (
            format!("workspace-{}", shown(path)),
            t.says("Delete the node's workspace", "노드의 작업 공간 지우기")
                .to_owned(),
            shown(path),
        ),
        TeardownStep::Place(What::Keys(path)) => (
            format!("keys-{}", shown(path)),
            t.says("Delete the network's keys", "네트워크 키 지우기")
                .to_owned(),
            shown(path),
        ),
        TeardownStep::Place(What::DeviceKey(name)) => (
            format!("device-key-{name}"),
            t.says("Delete the device key", "기기 키 지우기").to_owned(),
            t.says(format!("keychain · {name}"), format!("키체인 · {name}")),
        ),
        TeardownStep::Place(What::Halo(path)) => (
            format!("halo-{}", shown(path)),
            t.says(
                "Stop and delete this computer's halo",
                "이 컴퓨터의 halo 멈추고 지우기",
            )
            .to_owned(),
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
    t: Tongue,
) -> AnyElement {
    let (key, what, place) = described(&row.step, t);
    let size = plan.and_then(|plan| bytes_of(plan, &row.step)).map(sized);
    let id = |part: &str| SharedString::from(format!("teardown-{key}-{part}"));
    let told = |text: String, color: Hsla| {
        sans(500, 12.)
            .text_color(color)
            .child(words(id("state"), text))
    };
    let ended = row.ended.as_ref().map(|ended| match ended {
        Ended::Done => told(t.says("Done", "완료").to_owned(), ink.ok),
        Ended::Gone => told(t.says("Gone", "사라짐").to_owned(), ink.faint),
        Ended::Refused(why) => told(
            t.says(format!("Refused: {why}"), format!("거절됨: {why}")),
            ink.danger,
        ),
    });
    let held = match (&row.ended, &row.step) {
        (None, TeardownStep::Link(link, Some(_))) if waiting => Some(link.clone()),
        _ => None,
    };
    let under = held.as_ref().map(|link| {
        told(
            t.says(
                format!("Waiting: {} has not taken the request yet", link.name),
                format!(
                    "기다리는 중: {}이(가) 아직 요청을 받지 않았습니다",
                    link.name
                ),
            ),
            ink.muted,
        )
        .pt(px(4.))
    });
    let close = held.map(|link| {
        let teardown = teardown.clone();
        button(
            id("close"),
            t.says("Close without knowing", "모른 채 닫기"),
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

fn undone_check(on: bool, teardown: &Entity<Teardown>, ink: &Ink, t: Tongue) -> AnyElement {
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
            .control(Role::CheckBox, t.says(UNDONE, UNDONE_KO))
            .aria_toggled(on.into())
            .flex()
            .items_center()
            .gap(px(10.))
            .cursor_pointer()
            .on_click(move |_, _, cx| {
                teardown.update(cx, |teardown, cx| teardown.confirm_undone(!on, cx))
            })
            .child(mark)
            .child(sans(400, 13.).child(t.says(UNDONE, UNDONE_KO))),
        ink.ink,
    )
    .into_any_element()
}

fn verbs(
    state: &TeardownState,
    words: &Words,
    teardown: &Entity<Teardown>,
    ink: &Ink,
    t: Tongue,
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
            cancel(t.says("Cancel", "취소")),
            button(
                "teardown-end",
                words.act,
                Kind::Danger,
                on(Teardown::end),
                press,
                ink,
            ),
        ],
        Phase::Waiting => vec![cancel(t.says("Close", "닫기"))],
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
            std::iter::once(cancel(t.says("Close", "닫기")))
                .chain(again)
                .collect()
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
        seed.known = ducktape_host::session::KnownState::reached(vec![RecentEndpoint {
            url: NODE.to_owned(),
            network: "home-net".to_owned(),
            founded: 1,
            genesis: None,
            signed_in: false,
        }]);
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
            let words = Words::of(ending, "home-net", ducktape_host::locale::Tongue::English);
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
