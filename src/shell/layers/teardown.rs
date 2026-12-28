//! The sheet that ends a network here, drawn in Settings and in the launcher of a founding given
//! up: the plan, the person's confirm, each step's row as it ends, and the buttons each phase takes.

use super::super::entities::{Phase, Teardown, TeardownState};
use super::super::ink::*;
use super::sheet::Sheet;
use crate::a11y::Control as _;
use ducktape_host::locale::{Both, Tongue, Words};
use ducktape_host::teardown::{
    AccountKeys, Ended, Ending, OnChain, Plan, Risk, Row, Standing, State, Step, Walk, What, Why,
    Workspace,
};
use gpui_kit::*;

const KEPT: Both<&str> = Both::new(
    "Kept: ~/.ducktape and its other workspaces, files you put in the node's or halo's folder, the app, other profiles and keys.",
    "남는 것: ~/.ducktape와 그 안의 다른 작업 공간, 노드나 halo 폴더에 직접 넣어 둔 파일, 앱, 다른 프로필과 키.",
);
const LINKS_STAY: Both<&str> = Both::new(
    "End it anyway; the other networks keep showing their link to it",
    "그래도 끝냅니다. 다른 네트워크에는 이 네트워크와의 연결이 계속 보입니다",
);
const MAY_STOP: Both<&str> = Both::new(
    "Delete it anyway; the network may stop for everyone",
    "그래도 지웁니다. 네트워크가 모두에게 멈출 수 있습니다",
);
const STAYS_LISTED: Both<&str> = Both::new(
    "Delete it anyway; the network may go on listing this computer",
    "그래도 지웁니다. 네트워크 목록에 이 컴퓨터가 계속 남을 수 있습니다",
);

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
                title: t.says(format!("End {name}"), format!("{name} 끝내기")),
                lead: t.says("Everything below goes, in this order. Nothing changes until you press End network.", "아래 항목이 이 순서대로 모두 사라집니다. 네트워크 끝내기를 누르기 전에는 아무것도 바뀌지 않습니다."),
                act: t.says("End network", "네트워크 끝내기"),
                under_way: t.says(format!("Ending {name}"), format!("{name} 끝내는 중")),
                ended: t.says(format!("Ended {name}"), format!("{name}을(를) 끝냈습니다")),
                again: t.says("End again", "다시 끝내기"),
                cannot: t.says(format!("Can't end {name}"), format!("{name}을(를) 끝낼 수 없습니다")),
            },
            Ending::Member => Said {
                title: t.says(format!("Remove {name} from this computer"), format!("이 컴퓨터에서 {name} 제거")),
                lead: t.says("The network keeps running on its other nodes. This computer's part goes, in this order.", "네트워크는 다른 노드들 위에서 계속 돌아갑니다. 이 컴퓨터가 맡던 부분만 이 순서대로 사라집니다."),
                act: t.says("Remove", "제거"),
                under_way: t.says(format!("Removing {name} from this computer"), format!("이 컴퓨터에서 {name} 제거 중")),
                ended: t.says(format!("Removed {name} from this computer"), format!("이 컴퓨터에서 {name}을(를) 제거했습니다")),
                again: t.says("Remove again", "다시 제거"),
                cannot: t.says(format!("Can't remove {name} from this computer"), format!("이 컴퓨터에서 {name}을(를) 제거할 수 없습니다")),
            },
            Ending::Keys => Said {
                title: t.says(format!("Remove the key for {name} from this computer"), format!("이 컴퓨터에서 {name} 키 제거")),
                lead: t.says("Everything below goes from this computer, in this order. Nothing on the network changes, and it keeps running on its own nodes.", "아래 항목이 이 컴퓨터에서 이 순서대로 모두 사라집니다. 네트워크에서는 아무것도 바뀌지 않고, 네트워크는 자기 노드에서 계속 돌아갑니다."),
                act: t.says("Remove key", "키 제거"),
                under_way: t.says(format!("Removing the key for {name}"), format!("{name} 키 제거 중")),
                ended: t.says(format!("Removed the key for {name}"), format!("{name} 키를 제거했습니다")),
                again: t.says("Remove again", "다시 제거"),
                cannot: t.says(format!("Can't remove the key for {name}"), format!("{name} 키를 제거할 수 없습니다")),
            },
        }
    }

    /// The words for what the sheet's walk does. A ticked node goes too, so it removes more than a key.
    fn on_the_sheet(state: &TeardownState, name: &str, t: Tongue) -> Said {
        let a_node_goes_untold = state.walk().is_some_and(Walk::takes_untold);
        match a_node_goes_untold {
            true => Said {
                lead: t.says("Everything below goes, in this order. The node you ticked goes without telling its network first.", "아래 항목이 이 순서대로 모두 사라집니다. 고른 노드는 네트워크에 먼저 알리지 못하고 지웁니다."),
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
    let next = t.says(
        "The next page shows every step before anything happens.",
        "다음 화면에서 무엇이든 일어나기 전에 모든 단계를 보여 드립니다.",
    );
    let (title, hint, label) = match ending {
        Ending::Node => (
            t.says(format!("End {name}"), format!("{name} 끝내기")),
            t.says(
                format!("Its node runs on this computer. Ending it stops that node and takes the network off this computer. {next}"),
                format!("이 네트워크의 노드가 이 컴퓨터에서 돌아갑니다. 끝내면 그 노드를 멈추고 이 컴퓨터에서 네트워크를 없앱니다. {next}"),
            ),
            t.says("End…", "끝내기…"),
        ),
        Ending::Member => (
            t.says("Remove from this computer", "이 컴퓨터에서 제거"),
            t.says(
                format!("{name} keeps running on its other nodes; only this computer's part goes. {next}"),
                format!("{name}은(는) 다른 노드들 위에서 계속 돌아가고, 이 컴퓨터가 맡던 부분만 사라집니다. {next}"),
            ),
            t.says("Remove…", "제거…"),
        ),
        Ending::Keys => (
            t.says("Remove this computer's key", "이 컴퓨터의 키 제거"),
            t.says(
                format!("Deletes the key this computer signs with on {name}. An account with no other device or recovery key can't be used again by anyone. {next}"),
                format!("이 컴퓨터가 {name}에서 서명할 때 쓰는 키를 지웁니다. 다른 기기나 복구 키가 없는 계정은 누구도 다시 쓸 수 없습니다. {next}"),
            ),
            t.says("Remove key…", "키 제거…"),
        ),
    };
    let name = match ending {
        Ending::Keys => t.says(
            format!("Remove key for {name} from this computer"),
            format!("이 컴퓨터에서 {name} 키 제거"),
        ),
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
    let name = state.ends.as_ref().map_or_else(
        || t.says("this network", "이 네트워크"),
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
    let network = (!network.is_empty()).then(|| {
        section(
            "teardown-network",
            t.says("On the network", "네트워크에서"),
            network,
            ink,
        )
    });
    let mut computer = key_note(&walk.plan.account, name, ink, t);
    computer.extend(untold_notes(&walk.plan, ink, t));
    computer.extend(drawn(false));
    let computer = (!computer.is_empty()).then(|| {
        section(
            "teardown-computer",
            t.says("On this computer", "이 컴퓨터에서"),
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
            true => t.says(
                format!("Stop the node in {shown} too; its folder stays. The network it ran may stop for everyone."),
                format!("{shown}의 노드도 멈춥니다. 폴더는 그대로 남습니다. 이 노드로 돌아가던 네트워크는 모두에게 멈출 수 있습니다."),
            ),
            false => t.says(
                format!("Delete {shown} too. The network this node ran may stop for everyone, for good."),
                format!("{shown}도 지웁니다. 이 노드로 돌아가던 네트워크는 모두에게 영영 멈출 수 있습니다."),
            ),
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
        Risk::LinksStay => t.says(
            "The other networks keep showing their link to this one until someone there closes it.",
            "다른 네트워크에는 그쪽에서 누군가 닫을 때까지 이 네트워크와의 연결이 계속 보입니다.",
        ),
        Risk::NetworkStops => t.says(
            "The others may be left without this node, and their network may stop.",
            "남은 사람들은 이 노드 없이 남고, 그 네트워크가 멈출 수 있습니다.",
        ),
        Risk::StaysListed => t.says(
            "The network may go on listing this computer.",
            "네트워크 목록에 이 컴퓨터가 계속 남을 수 있습니다.",
        ),
        Risk::NodeStays => t.says(
            "The node would not go, so it and its files may stay on this computer.",
            "노드가 지워지지 않아서, 노드와 그 파일이 이 컴퓨터에 남을 수 있습니다.",
        ),
    };
    let teardown = teardown.clone();
    let delete = button(
        "teardown-anyway",
        t.says("Delete it here anyway", "그래도 이 컴퓨터에서 지우기"),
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
    let unsaid = (!plan.untold.workspaces.is_empty()).then(|| {
        said(
            "teardown-unsaid",
            t.says(
                "This computer keeps a node, but which network it belongs to can't be told.",
                "어느 네트워크의 것인지 알 수 없는 노드가 이 컴퓨터에 있습니다.",
            ),
        )
    });
    let unlisted = (!plan.untold.places.is_empty()).then(|| {
        said(
            "teardown-unlisted",
            t.says(
                "A part of it could not be looked up, so that part stays on this computer.",
                "찾지 못한 것이 있습니다. 그것은 이 컴퓨터에 남습니다.",
            ),
        )
    });
    unsaid.into_iter().chain(unlisted).collect()
}

/// What a reason tells the person beyond that something failed.
fn told_by(why: &Why, t: Tongue) -> Option<Words> {
    let told = match why {
        Why::ConnectedTo(other) => {
            return Some(t.says(
                format!("The app is connected to {other}. Pick this network in Search first, so its links can close."),
                format!("앱이 지금 {other}에 연결되어 있습니다. 먼저 검색에서 이 네트워크를 골라야 연결을 닫을 수 있습니다."),
            ));
        }
        Why::LeavesFirst => t.says(
            "This node runs the network with others now, so it has to leave first.",
            "이 노드는 지금 다른 노드들과 함께 네트워크를 돌리고 있어서, 먼저 네트워크에서 빠져야 합니다.",
        ),
        Why::LastNow => t.says(
            "Every other validator has left, so the network would end with this node.",
            "다른 검증자가 모두 빠져서, 이 노드가 없어지면 네트워크도 끝납니다.",
        ),
        Why::HaloOff => t.says(
            "This computer's halo for this network isn't running. Open the network from Search with its halo on, so this computer can leave it.",
            "이 네트워크에서 쓰는 이 컴퓨터의 halo가 돌고 있지 않습니다. 검색에서 이 네트워크를 열고 halo를 켜 두어야 이 컴퓨터가 네트워크에서 빠질 수 있습니다.",
        ),
        Why::HaloAway => t.says(
            "This computer's halo can't connect to this network right now.",
            "지금은 이 컴퓨터의 halo가 이 네트워크에 연결할 수 없습니다.",
        ),
        Why::NotAllowed => t.says(
            "This computer doesn't let the app delete it. Check the folder's permissions.",
            "이 컴퓨터가 앱이 지우는 것을 막았습니다. 폴더의 권한을 확인해 주세요.",
        ),
        Why::InDoubt => t.says(
            "Sent, but there was no word on whether it went through.",
            "보냈지만 반영됐는지 확인하지 못했습니다.",
        ),
        Why::Logged => return None,
    };
    Some(told)
}

fn why_refused(step: &Step, why: &Why, t: Tongue) -> Words {
    let failed = match step {
        Step::Links => t.says("The links could not be closed.", "연결을 닫지 못했습니다."),
        Step::Leave => t.says(
            "This computer could not leave the network.",
            "이 컴퓨터가 네트워크에서 빠지지 못했습니다.",
        ),
        Step::Node(_) => t.says(
            "The node could not be taken off this computer.",
            "노드를 이 컴퓨터에서 없애지 못했습니다.",
        ),
        Step::Place(_) => t.says(
            "This computer could not delete it.",
            "이 컴퓨터에서 지우지 못했습니다.",
        ),
    };
    told_by(why, t).unwrap_or_else(|| {
        let logged = t.says(
            "The app's log says why. Settings, About shows where it is.",
            "까닭은 앱 로그에 있습니다. 로그가 있는 곳은 설정의 정보에 나옵니다.",
        );
        Words::joined([failed, logged], " ")
    })
}

fn unread_notes(plan: &Plan, ink: &Ink, t: Tongue) -> Vec<AnyElement> {
    let said =
        |id: &'static str, text: Words| note(id, text, ink.danger).py(px(12.)).into_any_element();
    match &plan.chain {
        OnChain::Unreadable(why) => {
            let unread = t.says("Can't read the network.", "네트워크를 읽을 수 없습니다.");
            let why = told_by(why, t).unwrap_or(unread);
            let unread = match plan.node.is_some() {
                true => t.says(
                    format!("{why} If this node still validates beside others, deleting it can stop the network for everyone, for good."),
                    format!("{why} 이 노드가 다른 검증자와 함께 네트워크를 돌리고 있다면, 지운 뒤에는 네트워크가 모두에게 영영 멈출 수 있습니다."),
                ),
                false => t.says(
                    format!("{why} If this computer is still in it, the network goes on listing it."),
                    format!("{why} 이 컴퓨터가 아직 들어 있다면, 네트워크 목록에 계속 남습니다."),
                ),
            };
            vec![said("teardown-unread", unread)]
        }
        OnChain::Read(Standing { links: Ok(_), .. }) => Vec::new(),
        OnChain::Read(Standing {
            links: Err(why), ..
        }) => {
            let unread = t.says(
                "Can't read this network's links. They stay open.",
                "이 네트워크의 연결을 읽을 수 없습니다. 연결은 열린 채로 남습니다.",
            );
            let why = told_by(why, t).unwrap_or(unread);
            vec![said("teardown-unread-links", why)]
        }
        OnChain::Elsewhere | OnChain::Unstarted => Vec::new(),
    }
}

fn key_note(account: &AccountKeys, name: &str, ink: &Ink, t: Tongue) -> Vec<AnyElement> {
    let (text, color) = match account {
        AccountKeys::Unneeded | AccountKeys::Others => return Vec::new(),
        AccountKeys::Only => (
            t.says(
                format!("This computer keeps the only key of your account on {name}. Once it is deleted, nobody can use that account again."),
                format!("{name}에서 쓰는 내 계정의 유일한 키가 이 컴퓨터에 있습니다. 지우면 그 계정은 누구도 다시 쓸 수 없습니다."),
            ),
            ink.danger,
        ),
        AccountKeys::Unread(_) => (
            t.says(
                format!("Can't tell whether your account on {name} has another key. If it has none, nobody can use it again."),
                format!("{name}의 내 계정에 다른 키가 있는지 알 수 없습니다. 다른 키가 없다면 그 계정은 누구도 다시 쓸 수 없습니다."),
            ),
            ink.danger,
        ),
    };
    let note = note("teardown-key", text, color).py(px(12.));
    vec![note.into_any_element()]
}

fn titled(state: &TeardownState, words: &Said, t: Tongue) -> (Words, Words) {
    match (state.phase(), &state.walk) {
        (Phase::Reading, _) | (_, None) => (
            words.title.clone(),
            t.says(
                "Reading what this touches. Nothing changes yet.",
                "무엇이 영향을 받는지 읽는 중입니다. 아직 아무것도 바뀌지 않습니다.",
            ),
        ),
        (_, Some(Err(_))) => (
            words.cannot.clone(),
            t.says(
                "This computer's nodes could not be read, so nothing was changed.",
                "이 컴퓨터의 노드를 읽지 못해서 아무것도 바꾸지 않았습니다.",
            ),
        ),
        (Phase::Confirming, Some(Ok(walk))) => match &walk.plan.chain {
            OnChain::Unreadable(_) => (
                words.title.clone(),
                match walk.plan.node.is_some() {
                    true => t.says(
                        "Whether the network still counts on this computer's node could not be read.",
                        "네트워크가 이 컴퓨터의 노드에 아직 기대고 있는지 읽지 못했습니다.",
                    ),
                    false => t.says(
                        "Whether this computer is still in the network could not be read.",
                        "이 컴퓨터가 아직 네트워크에 들어 있는지 읽지 못했습니다.",
                    ),
                },
            ),
            OnChain::Elsewhere | OnChain::Unstarted | OnChain::Read(_) => {
                (words.title.clone(), words.lead.clone())
            }
        },
        (Phase::Waiting, Some(Ok(walk))) => (words.under_way.clone(), waits_for(walk, t)),
        (Phase::Asking | Phase::Running | Phase::Closed, _) => (
            words.under_way.clone(),
            t.says("Each step runs in this order.", "각 단계가 이 순서대로 진행됩니다."),
        ),
        (Phase::Ended, _) => match state.all_gone() {
            true => (
                words.ended.clone(),
                t.says("Everything below is gone.", "아래 항목이 모두 사라졌습니다."),
            ),
            false => (words.under_way.clone(), not_all_gone(state, &words.again, t)),
        },
    }
}

fn waits_for(walk: &Walk, t: Tongue) -> Words {
    match walk.under_way().map(|row| &row.step) {
        Some(Step::Links) => t.says(
            "The links are closed. The node stays on until the other networks have heard it.",
            "연결을 닫았습니다. 다른 네트워크가 그 소식을 들을 때까지 노드를 켜 둡니다.",
        ),
        _ => t.says(
            "The network still counts on this node for a while. When that ends, the node stops by itself and the rest goes on. If you close this, the node keeps running, and you can finish when you come back.",
            "네트워크가 아직 잠시 이 노드에 기댑니다. 그 시간이 끝나면 노드가 저절로 멈추고 나머지가 이어집니다. 창을 닫으면 노드는 켜진 채로 있고, 다시 열면 이어서 끝낼 수 있습니다.",
        ),
    }
}

fn not_all_gone(state: &TeardownState, again: &str, t: Tongue) -> Words {
    match state.walk().and_then(Walk::blocked_by) {
        Some(Why::InDoubt) => t.says(
            format!("Stopped, because one step could not be confirmed. Press {again} and it is checked first."),
            format!("한 단계를 확인하지 못해 멈췄습니다. '{again}'를 누르면 먼저 확인합니다."),
        ),
        Some(_) => t.says(
            format!("A step was refused, so nothing after it ran. Press {again} once its reason is gone."),
            format!("거절된 단계가 있어 그 뒤는 실행하지 않았습니다. 이유가 해소되면 '{again}'를 누르세요."),
        ),
        None => t.says(
            format!("A part of it could not be deleted. Press {again} once its reason is gone."),
            format!("지우지 못한 것이 있습니다. 이유가 해소되면 '{again}'를 누르세요."),
        ),
    }
}

fn section(id: &'static str, head: Words, rows: Vec<AnyElement>, ink: &Ink) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(px(6.))
        .child(
            sans(600, 11.)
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
            t.says(
                "Close the links to other networks",
                "다른 네트워크와의 연결 닫기",
            ),
            Some(Words::as_is(listed(
                plan.links().iter().map(|link| &link.name),
            ))),
        ),
        Step::Leave => (
            "leave".to_owned(),
            t.says(
                "Take this computer out of the network",
                "이 컴퓨터를 네트워크에서 빼기",
            ),
            None,
        ),
        Step::Node(path) => (
            format!("node-{}", shown(path)),
            match workspace_of(plan, step).is_some_and(|workspace| workspace.stays) {
                true => t.says(
                    "Stop the node; its folder stays",
                    "노드 멈추기. 폴더는 그대로 남습니다",
                ),
                false => t.says(
                    "Stop the node and delete its files",
                    "노드를 멈추고 파일 지우기",
                ),
            },
            Some(Words::as_is(shown(path))),
        ),
        Step::Place(What::Keys(path)) => (
            format!("keys-{}", shown(path)),
            t.says("Delete the network's keys", "네트워크 키 지우기"),
            Some(Words::as_is(shown(path))),
        ),
        Step::Place(What::DeviceKey(name)) => (
            format!("device-key-{name}"),
            t.says("Delete the device key", "기기 키 지우기"),
            Some(t.says(format!("keychain · {name}"), format!("키체인 · {name}"))),
        ),
        Step::Place(What::Halo(path)) => (
            format!("halo-{}", shown(path)),
            t.says(
                "Stop and delete this computer's halo",
                "이 컴퓨터의 halo 멈추고 지우기",
            ),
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
        Step::Place(What::DeviceKey(_)) | Step::Links | Step::Leave => None,
    }
}

fn bytes_of(plan: &Plan, step: &Step) -> Option<u64> {
    let bytes = match step {
        Step::Node(_) => workspace_of(plan, step).map(|workspace| workspace.bytes),
        Step::Place(what) => (plan.places.iter())
            .find(|place| place.what == *what)
            .map(|place| place.bytes),
        Step::Links | Step::Leave => None,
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

/// What stands under a step's row: what it ends beyond what it says, whom it waits for and what going on leaves
/// behind, or why it was refused.
fn under(row: &Row, ink: &Ink, t: Tongue) -> Option<(Words, Hsla)> {
    let told = match (&row.state, &row.step) {
        (State::Due, Step::Leave) => t.says(
            "What it does for the network ends too, such as builds it runs and AI accounts signed in on it.",
            "이 컴퓨터가 네트워크에서 맡던 일도 끝납니다. 여기서 돌던 빌드와 여기에 로그인한 AI 계정이 그렇습니다.",
        ),
        (State::Running, Step::Leave) => t.says(
            "No answer comes while the network's other nodes are off.",
            "네트워크의 다른 노드가 꺼져 있으면 답이 오지 않습니다.",
        ),
        (State::Waits(names), Step::Links) => {
            let who = listed(names.iter());
            match names.len() {
                0 | 1 => t.says(
                    format!("{who} has not heard yet. If you go on, it keeps showing the link until someone there closes it."),
                    format!("{who}에는 아직 닿지 않았습니다. 그냥 넘어가면 그쪽에서 누군가 닫을 때까지 연결이 계속 보입니다."),
                ),
                _ => t.says(
                    format!("{who} have not heard yet. If you go on, they keep showing the link until someone there closes it."),
                    format!("{who}에는 아직 닿지 않았습니다. 그냥 넘어가면 그쪽에서 누군가 닫을 때까지 연결이 계속 보입니다."),
                ),
            }
        }
        (State::Waits(_), _) => t.says(
            "Stopping it now can stop the network for everyone.",
            "지금 멈추면 네트워크가 모두에게 멈출 수 있습니다.",
        ),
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
        sans(500, 12.)
            .text_color(color)
            .child(words(id(part), text))
    };
    let waits = matches!(row.state, State::Waits(_));
    let ended = match &row.state {
        State::Due | State::Waits(_) => None,
        State::Running => Some(div().child(spinner(id("running"), ink.muted))),
        State::Ended(ended) => {
            let (text, color) = match ended {
                Ended::Done => (t.says("Done", "완료"), ink.ok),
                Ended::Gone => (t.says("Gone", "사라짐"), ink.muted),
                Ended::Unknown | Ended::Refused(Why::InDoubt) => {
                    (t.says("Not known", "확인하지 못함"), ink.muted)
                }
                Ended::Skipped => (t.says("Not done", "하지 않음"), ink.muted),
                Ended::Refused(_) => (t.says("Refused", "거절됨"), ink.danger),
            };
            Some(told("state", text, color))
        }
    };
    let turning = waits.then(|| spinner(id("running"), ink.muted));
    let under = under(row, ink, t).map(|(text, color)| {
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
            Step::Links => t.says("Go on anyway", "그래도 넘어가기"),
            _ => t.says("Stop anyway", "그래도 멈추기"),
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
            sans(500, 14.)
                .flex_1()
                .min_w_0()
                .child(words(id("what"), what)),
        )
        .children(ended);
    let size = bytes_of(&walk.plan, &row.step).map(|bytes| {
        mono(400, 12.)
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
        let place = mono(400, 12.)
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
            .child(sans(400, 13.).min_w_0().child(said)),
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
    let close = t.says("Close", "닫기");
    let phase = state.phase();
    let ready = (state.walk()).is_some_and(|walk| !walk.needs_undone_confirmed());
    let press = match (phase, ready) {
        (Phase::Reading, _) => Press::Busy,
        (_, true) => Press::Ready,
        (_, false) => Press::Off,
    };
    match phase {
        Phase::Reading | Phase::Confirming => vec![
            cancel(t.says("Cancel", "취소")),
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
    use super::{Said, Words, sized, why_refused};
    use crate::shell::WindowKind;
    use crate::shell::entities::{Entities, Phase, SettingsPage};
    use crate::shell::layers::tests::{Seed, drawn, named, open_console, press};
    use ducktape_host::backend::RecentEndpoint;
    use ducktape_host::contract::testing::{TestComputer, computer_counted, computer_for_test};
    use ducktape_host::session::{KnownState, NodeRun, known_networks};
    use ducktape_host::teardown::{
        AccountKeys, Chain, Counted, Ended, Ending, Link, OnChain, Place, Plan, Standing, Step,
        Told, Unsaid, Untold, Walk, What, Why, Workspace,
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
        let native = VisualTestContext::from_window(handle, &console);
        (app, native)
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
        let told = |step, why| why_refused(&step, &why, ducktape_host::locale::Tongue::English);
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
            let words = Said::of(ending, "home-net", ducktape_host::locale::Tongue::English);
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
