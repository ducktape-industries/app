//! The sheet that ends a network here, drawn in Settings and in the launcher of a founding given
//! up: the plan, the person's confirm, each step's row as it ends, and the buttons each phase takes.

use super::super::entities::{Phase, Teardown, TeardownState};
use super::super::ink::*;
use crate::a11y::Control as _;
use ducktape_host::locale::{Both, Tongue, Words};
use ducktape_teardown::{
    AccountKeys, Ended, Ending, Held, OnChain, Plan, Row, Standing, State, Step, Walk, What, Why,
};
use gpui_kit::*;

const KEPT: Both<&str> = Both::new(
    "Kept: ~/.ducktape and its other workspaces, the app, other profiles and keys.",
    "남는 것: ~/.ducktape와 그 안의 다른 작업 공간, 앱, 다른 프로필과 키.",
);
const UNDONE: Both<&str> = Both::new(
    "Delete the keys anyway; the network's steps stay undone",
    "그래도 키를 지웁니다. 네트워크 쪽 단계는 끝나지 않은 채로 남습니다",
);
const MAY_STOP: Both<&str> = Both::new(
    "Delete it anyway; the network may stop for everyone",
    "그래도 지웁니다. 네트워크가 모두에게 멈출 수 있습니다",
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
                lead: t.says(format!("Only this computer's key folder and device key for {name} go, in this order. Nothing on the network changes, and it keeps running on its own nodes."), format!("이 컴퓨터에 있는 {name}의 키 폴더와 기기 키만 이 순서대로 사라집니다. 네트워크에서는 아무것도 바뀌지 않고, 네트워크는 자기 노드에서 계속 돌아갑니다.")),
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
                format!("Deletes the key this computer signs with on {name}. The network and everyone on it carry on."),
                format!("이 컴퓨터가 {name}에서 서명할 때 쓰는 키를 지웁니다. 네트워크와 그 위의 모든 사람은 그대로입니다."),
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

/// The sheet's parts, which Settings stacks in its pane and the launcher sets in its own frame.
pub(super) struct Sheet {
    pub(super) title: Words,
    pub(super) lead: Words,
    pub(super) body: Vec<AnyElement>,
    pub(super) verbs: Vec<AnyElement>,
}

pub(super) fn sheet(
    state: &TeardownState,
    teardown: &Entity<Teardown>,
    ink: &Ink,
    t: Tongue,
) -> AnyElement {
    let sheet = Sheet::of(state, teardown, ink, t);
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
                .child(crate::a11y::heading(
                    sans(600, 20.).id("teardown-title"),
                    2,
                    sheet.title,
                ))
                .child(
                    crate::a11y::live(
                        note_text(ink.muted).id("teardown-lead"),
                        Role::Status,
                        accesskit::Live::Polite,
                        sheet.lead.clone(),
                    )
                    .child(sheet.lead),
                ),
        )
        .children(sheet.body)
        .child(
            div()
                .flex()
                .justify_end()
                .gap(px(12.))
                .children(sheet.verbs),
        )
        .into_any_element()
}

impl Sheet {
    pub(super) fn of(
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
    let offered = walk.insistable() && phase != Phase::HandingOver;
    let anyway = offered.then(|| anyway(walk, teardown, ink, t));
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
            OnChain::Unreadable(_) => MAY_STOP.said(t),
            _ => UNDONE.said(t),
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

/// The way out of every step that waits or was refused: it is deleted here now, and the network is
/// asked nothing more.
fn anyway(walk: &Walk, teardown: &Entity<Teardown>, ink: &Ink, t: Tongue) -> AnyElement {
    let risk = match walk.let_go() {
        false => t.says(
            "The others may be left without this node, and their network may stop.",
            "남은 사람들은 이 노드 없이 남고, 그 네트워크가 멈출 수 있습니다.",
        ),
        true => t.says(
            "If it won't stop, it may keep running until this computer restarts.",
            "멈추지 않으면 이 컴퓨터를 다시 켤 때까지 돌고 있을 수 있습니다.",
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
                format!("The app is connected to {other}. Switch to this network first, so its node can leave."),
                format!("앱이 지금 {other}에 연결되어 있습니다. 먼저 이 네트워크로 전환해야 노드가 빠질 수 있습니다."),
            ));
        }
        Why::LeavesFirst => t.says(
            "This node runs the network with others now, so it has to leave first.",
            "이 노드는 지금 다른 노드들과 함께 네트워크를 돌리고 있어서, 먼저 네트워크에서 빠져야 합니다.",
        ),
        Why::StillCounted => t.says(
            "The network still counts on this node for a while, so it can't stop yet.",
            "네트워크가 아직 잠시 이 노드에 기대고 있어서 지금은 멈출 수 없습니다.",
        ),
        Why::OthersDecide => t.says(
            "The network's other nodes have to agree before it closes.",
            "네트워크의 다른 노드들도 동의해야 닫힙니다.",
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
        Step::Link(_) => t.says("The link could not be closed.", "연결을 닫지 못했습니다."),
        Step::Model(_) => t.says(
            "The model account could not be removed.",
            "모델 계정을 제거하지 못했습니다.",
        ),
        Step::Leave => t.says(
            "The node could not leave the network.",
            "노드가 네트워크에서 빠지지 못했습니다.",
        ),
        Step::HandOver => t.says(
            "Whether the network still needs this node could not be read.",
            "네트워크에 이 노드가 아직 필요한지 읽지 못했습니다.",
        ),
        Step::Stop(_) => t.says("The node did not stop.", "노드가 멈추지 않았습니다."),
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
            vec![said(
                "teardown-unread",
                t.says(
                    format!("{why} If this node still validates beside others, deleting it can stop the network for everyone, for good."),
                    format!("{why} 이 노드가 다른 검증자와 함께 네트워크를 돌리고 있다면, 지운 뒤에는 네트워크가 모두에게 영영 멈출 수 있습니다."),
                ),
            )]
        }
        OnChain::Read(Standing { links, models, .. }) => {
            let links = links.is_err().then(|| {
                let unread = t.says(
                    "Can't read this network's links. They stay open.",
                    "이 네트워크의 연결을 읽을 수 없습니다. 연결은 열린 채로 남습니다.",
                );
                said("teardown-unread-links", unread)
            });
            let models = models.is_err().then(|| {
                let unread = t.says(
                    "Can't read your model accounts. They stay listed.",
                    "내 모델 계정을 읽을 수 없습니다. 목록에 그대로 남습니다.",
                );
                said("teardown-unread-models", unread)
            });
            links.into_iter().chain(models).collect()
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
                t.says(
                    "Whether the network still counts on this computer's node could not be read.",
                    "네트워크가 이 컴퓨터의 노드에 아직 기대고 있는지 읽지 못했습니다.",
                ),
            ),
            OnChain::Elsewhere | OnChain::Unstarted | OnChain::Read(_) => {
                (words.title.clone(), words.lead.clone())
            }
        },
        (Phase::Waiting, _) => (
            words.under_way.clone(),
            t.says(
                "The next steps wait for the links: the node carries each request until the other network takes it.",
                "다음 단계는 연결을 기다립니다. 상대 네트워크가 요청을 받을 때까지 노드가 요청을 계속 전합니다.",
            ),
        ),
        (Phase::HandingOver, _) => (
            words.under_way.clone(),
            t.says(
                "The network still counts on this node for a while. When that ends, the node stops by itself and the rest goes on. If you close this, the node keeps running, and you can finish when you come back.",
                "네트워크가 아직 잠시 이 노드에 기댑니다. 그 시간이 끝나면 노드가 저절로 멈추고 나머지가 이어집니다. 창을 닫으면 노드는 켜진 채로 있고, 다시 열면 이어서 끝낼 수 있습니다.",
            ),
        ),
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

fn described(step: &Step, t: Tongue) -> (String, Words, Option<Words>) {
    let shown = |path: &std::path::Path| path.display().to_string();
    match step {
        Step::Link(link) => (
            format!("link-{}", link.id),
            t.says(
                format!("Close the link to {}", link.name),
                format!("{}와의 연결 닫기", link.name),
            ),
            Some(t.says(
                format!(
                    "pond@{} · ask its holder first, close once it arrives",
                    link.id
                ),
                format!(
                    "pond@{} · 먼저 상대에게 요청하고, 도착하면 닫습니다",
                    link.id
                ),
            )),
        ),
        Step::Model(model) => (
            format!("model-{}-{}", model.provider, model.name),
            t.says(
                format!("Remove the model account {}", model.name),
                format!("모델 계정 {} 제거", model.name),
            ),
            Some(Words::as_is(model.provider.clone())),
        ),
        Step::Leave => (
            "leave".to_owned(),
            t.says(
                "Take this node out of the network",
                "이 노드를 네트워크에서 빼기",
            ),
            None,
        ),
        Step::HandOver => (
            "hand-over".to_owned(),
            t.says(
                "Wait until the network no longer needs this node",
                "네트워크에 이 노드가 필요 없어질 때까지 기다리기",
            ),
            None,
        ),
        Step::Stop(path) => (
            format!("stop-{}", shown(path)),
            t.says("Stop the node", "노드 멈추기"),
            None,
        ),
        Step::Place(What::Workspace(path)) => (
            format!("workspace-{}", shown(path)),
            t.says("Delete the node's workspace", "노드의 작업 공간 지우기"),
            Some(Words::as_is(shown(path))),
        ),
        Step::Place(What::LetGo(path)) => (
            format!("let-go-{}", shown(path)),
            t.says(
                "Let go of the node; its folder stays",
                "노드를 앱에서 떼어 놓기. 폴더는 그대로 남습니다",
            ),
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

fn folder_of(step: &Step) -> Option<&std::path::Path> {
    match step {
        Step::Place(
            What::Workspace(path) | What::LetGo(path) | What::Keys(path) | What::Halo(path),
        ) => Some(path),
        Step::Place(What::DeviceKey(_))
        | Step::Link(_)
        | Step::Model(_)
        | Step::Leave
        | Step::HandOver
        | Step::Stop(_) => None,
    }
}

fn bytes_of(plan: &Plan, step: &Step) -> Option<u64> {
    let bytes = match step {
        Step::Place(What::Workspace(path)) => {
            let unsaid = plan.untold.workspaces.iter();
            let unsaid = unsaid.map(|unsaid| &unsaid.workspace);
            let mut kept = plan.node.iter().chain(unsaid);
            kept.find(|kept| kept.path == *path).map(|kept| kept.bytes)
        }
        Step::Place(what) => (plan.places.iter())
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

fn line(row: &Row, walk: &Walk, teardown: &Entity<Teardown>, ink: &Ink, t: Tongue) -> AnyElement {
    let (key, what, place) = described(&row.step, t);
    let id = |part: &str| SharedString::from(format!("teardown-{key}-{part}"));
    let told = |part: &str, text: Words, color: Hsla| {
        sans(500, 12.)
            .text_color(color)
            .child(words(id(part), text))
    };
    let passable = walk.passable(row);
    let beside_others = walk.plan.ending() == Ending::Member;
    let ended = match &row.state {
        State::Due | State::Held(_) => None,
        State::Running if passable => None,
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
    let held = match (&row.state, &row.step) {
        (State::Held(held), Step::Link(link)) => Some((link.clone(), held)),
        _ => None,
    };
    let waits = match (&held, &row.state, &row.step) {
        (Some((link, Held::Asked(_))), _, _) => Some((
            t.says(
                format!("Waiting: {} has not taken the request yet", link.name),
                format!(
                    "기다리는 중: {}이(가) 아직 요청을 받지 않았습니다",
                    link.name
                ),
            ),
            ink.muted,
        )),
        (Some((link, Held::Unasked(_))), _, _) => Some((
            t.says(
                format!("Can't ask {}.", link.name),
                format!("{}에 요청할 수 없습니다.", link.name),
            ),
            ink.danger,
        )),
        (None, State::Due, Step::HandOver) => Some((
            t.says(
                "The network counts on it for a while after it leaves.",
                "빠진 뒤에도 잠시 네트워크가 이 노드에 기댑니다.",
            ),
            ink.muted,
        )),
        (None, State::Running, Step::HandOver) => Some((
            t.says(
                "Stopping it now can stop the network for everyone.",
                "지금 멈추면 네트워크가 모두에게 멈출 수 있습니다.",
            ),
            ink.muted,
        )),
        (None, State::Ended(Ended::Refused(why @ Why::InDoubt)), step) => {
            Some((why_refused(step, why, t), ink.muted))
        }
        (None, State::Ended(Ended::Refused(why)), step) => {
            Some((why_refused(step, why, t), ink.danger))
        }
        (None, State::Running, Step::Model(_)) if passable => Some((
            t.says(
                "This node already left, so the network's answer may never come. If you go on, the account may stay listed.",
                "이 노드는 이미 빠져서 네트워크의 답이 오지 않을 수 있습니다. 넘어가면 계정이 목록에 남을 수 있습니다.",
            ),
            ink.muted,
        )),
        (None, State::Running, Step::Model(_) | Step::Leave) if beside_others => Some((
            t.says(
                "No answer comes while the network's other nodes are off.",
                "네트워크의 다른 노드가 꺼져 있으면 답이 오지 않습니다.",
            ),
            ink.muted,
        )),
        _ => None,
    };
    let turning = passable.then(|| spinner(id("running"), ink.muted));
    let under = waits.map(|(text, color)| {
        div()
            .flex()
            .items_center()
            .gap(px(6.))
            .pt(px(4.))
            .children(turning)
            .child(told("under", text, color).min_w_0())
    });
    let held = held.map(|(link, _)| link);
    let close = held.map(|link| {
        let teardown = teardown.clone();
        button(
            id("close"),
            t.says("Close anyway", "그래도 닫기"),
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
    let pass = passable.then(|| {
        let teardown = teardown.clone();
        let label = match &row.step {
            Step::HandOver => t.says("Stop anyway", "그래도 멈추기"),
            _ => t.says("Go on anyway", "그래도 넘어가기"),
        };
        button(
            id("pass"),
            label,
            Kind::Small,
            move |cx| teardown.update(cx, |teardown, cx| teardown.go_on_without_knowing(cx)),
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
        .children(close.or(pass))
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
        Phase::Asking | Phase::Waiting | Phase::HandingOver => vec![cancel(close)],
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
    use ducktape_host::contract::testing::{TestComputer, computer_for_test};
    use ducktape_host::session::{KnownState, NodeRun, known_networks};
    use ducktape_teardown::{
        AccountKeys, Chain, Ended, Ending, Model, OnChain, Place, Plan, Reached, Seat, Standing,
        State, Step, Unsaid, Untold, Walk, What, Why, Workspace,
    };
    use gpui_kit::{TestAppContext, VisualTestContext};
    use std::path::PathBuf;

    const NODE: &str = "http://127.0.0.1:8545";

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
        let home = reached(NODE, "home-net", 1);
        let mut seed = connected_to(&home);
        seed.known = KnownState::reached(vec![home]);
        let (app, mut native) = networks_page(seed, cx);
        press("Open home-net", &mut native);
        (app, computer, native)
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
        let settings = WindowKind::View {
            program: crate::ui::layout::SETTINGS,
        };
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
        let node = Workspace {
            path: PathBuf::from("/nodes/1a2b3c4d"),
            bytes: 1,
            stays: false,
        };
        let (_app, computer, mut native) = home_net_page(Some(node), keys, cx);
        let page = drawn(&mut native);
        assert!(named(&page, "End home-net"), "{page:?}");
        assert!(
            !named(&page, "Remove key for home-net from this computer"),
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

    #[gpui_kit::test]
    fn a_node_kept_here_goes_while_the_app_is_connected_to_another_network(
        cx: &mut TestAppContext,
    ) {
        let keys = What::Keys(PathBuf::from("/remotes/home-net"));
        let path = PathBuf::from("/nodes/1a2b3c4d");
        let node = Workspace {
            path: path.clone(),
            bytes: 1,
            stays: false,
        };
        let computer = computer_for_test(Some(node), vec![keys.clone()]);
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
        let risk = "Delete it anyway; the network may stop for everyone";
        press(risk, &mut native);
        assert!(computer.removed().is_empty(), "deleted before the confirm");
        press("End network", &mut native);
        assert_eq!(computer.removed(), vec![What::Workspace(path), keys]);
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
    fn a_node_in_its_persons_own_folder_is_let_go_and_the_sheet_says_the_folder_stays(
        cx: &mut TestAppContext,
    ) {
        let keys = What::Keys(PathBuf::from("/remotes/home-net"));
        let path = PathBuf::from("/home/person/.ducktape");
        let node = Workspace {
            path: path.clone(),
            bytes: 0,
            stays: true,
        };
        let (_app, computer, mut native) = home_net_page(Some(node), keys.clone(), cx);
        press("End home-net", &mut native);
        let confirming = drawn(&mut native);
        let let_go = "Let go of the node; its folder stays";
        assert!(named(&confirming, let_go), "{confirming:?}");
        let deleted = "Delete the node's workspace";
        assert!(!named(&confirming, deleted), "{confirming:?}");
        press(
            "Delete it anyway; the network may stop for everyone",
            &mut native,
        );
        press("End network", &mut native);
        assert_eq!(computer.removed(), vec![What::LetGo(path), keys]);
    }

    fn home_net() -> Chain {
        Chain {
            name: "home-net".to_owned(),
            founded: 1,
            genesis: None,
        }
    }

    fn leaving(account: AccountKeys, models: Vec<Model>, keys: &What) -> Plan {
        let standing = Standing {
            reached: Reached {
                valset: "valset".to_owned(),
                crosspond: None,
                identity: "identity".to_owned(),
                me: Some(5),
            },
            node_key: vec![1; 32],
            seat: Seat::Leaving,
            links: Ok(Vec::new()),
            models: Ok(models),
        };
        Plan {
            chain: OnChain::Read(standing),
            account,
            node: None,
            places: vec![Place {
                what: keys.clone(),
                present: true,
                bytes: 12_000,
            }],
            untold: Untold::default(),
        }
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
            let walk = Walk::new(leaving(account.clone(), Vec::new(), &keys));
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
        let mut walk = Walk::new(leaving(AccountKeys::Others, Vec::new(), &keys));
        walk.confirm();
        walk.started(0);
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
        assert_eq!(computer.removed(), vec![keys]);
    }

    #[gpui_kit::test]
    fn a_size_and_a_state_stand_at_the_rows_end_whether_or_not_a_step_ran(cx: &mut TestAppContext) {
        let keys = What::Keys(PathBuf::from("/remotes/home-net"));
        let (app, _, mut native) = home_net_page(None, keys.clone(), cx);
        press("Remove key for home-net from this computer", &mut native);
        let mut plan = leaving(AccountKeys::Others, Vec::new(), &keys);
        plan.places.push(Place {
            what: What::DeviceKey("home-net".to_owned()),
            present: true,
            bytes: 0,
        });
        let due = Walk::new(plan);
        let mut under_way = due.clone();
        under_way.confirm();
        under_way.started(0);
        under_way.pass_unknown();
        under_way.started(1);
        under_way.took(1, State::Ended(Ended::Done));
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
        let model = Model {
            provider: "anthropic".to_owned(),
            name: "claude-1".to_owned(),
        };
        let mut asking = Walk::new(leaving(AccountKeys::Others, vec![model], &keys));
        asking.confirm();
        asking.started(0);
        let mut deleting = asking.clone();
        deleting.pass_unknown();
        deleting.started(1);
        deleting.pass_unknown();
        deleting.started(2);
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
        let untold = "This node already left, so the network's answer may never come. If you go on, the account may stay listed.";
        assert!(named(&asking, untold), "{asking:?}");
        press("Go on anyway", &mut native);
        let passed = drawn(&mut native);
        assert!(named(&passed, "Not known"), "{passed:?}");
        assert!(
            computer.removed().is_empty(),
            "deleted before the hand-over"
        );
    }

    fn deletes_it_here_anyway(leave: State, told: &str, cx: &mut TestAppContext) {
        let keys = What::Keys(PathBuf::from("/remotes/home-net"));
        let (app, computer, mut native) = home_net_page(None, keys.clone(), cx);
        press("Remove key for home-net from this computer", &mut native);
        let mut plan = leaving(AccountKeys::Others, Vec::new(), &keys);
        if let OnChain::Read(standing) = &mut plan.chain {
            standing.seat = Seat::Member;
        }
        let mut walk = Walk::new(plan);
        walk.confirm();
        walk.started(0);
        walk.took(0, leave);
        (app.net.teardown).update(&mut native, |teardown, cx| {
            teardown.seed(home_net(), walk, cx)
        });
        let shown = drawn(&mut native);
        let risk = "The others may be left without this node, and their network may stop.";
        assert!(named(&shown, risk), "{shown:?}");
        assert!(named(&shown, told), "{shown:?}");
        assert!(computer.removed().is_empty(), "deleted before the press");
        press("Delete it here anyway", &mut native);
        assert_eq!(computer.removed(), vec![keys]);
    }

    #[gpui_kit::test]
    fn a_leave_no_block_ever_answers_is_left_by_deleting_it_here_anyway(cx: &mut TestAppContext) {
        let silent = "No answer comes while the network's other nodes are off.";
        deletes_it_here_anyway(State::Running, silent, cx);
    }

    #[gpui_kit::test]
    fn a_refused_leave_is_left_by_deleting_it_here_anyway(cx: &mut TestAppContext) {
        let refused = State::Ended(Ended::Refused(Why::Logged));
        let told = "The node could not leave the network. The app's log says why. Settings, About shows where it is.";
        deletes_it_here_anyway(refused, told, cx);
    }

    #[test]
    fn a_refused_step_tells_what_the_person_can_act_on_and_otherwise_only_what_failed() {
        let stop = Step::Stop(PathBuf::from("/nodes/1a2b3c4d"));
        let told = |why| why_refused(&stop, &why, ducktape_host::locale::Tongue::English);
        assert_eq!(
            told(Why::Logged),
            "The node did not stop. The app's log says why. Settings, About shows where it is."
        );
        let connected = told(Why::ConnectedTo("other-net".to_owned()));
        assert!(connected.contains("connected to other-net"), "{connected}");
    }

    #[gpui_kit::test]
    fn a_step_nothing_tells_the_end_of_reads_as_not_known_and_never_as_refused(
        cx: &mut TestAppContext,
    ) {
        let keys = What::Keys(PathBuf::from("/remotes/home-net"));
        let (app, _computer, mut native) = home_net_page(None, keys.clone(), cx);
        press("Remove key for home-net from this computer", &mut native);
        let model = Model {
            provider: "anthropic".to_owned(),
            name: "claude-1".to_owned(),
        };
        let mut walk = Walk::new(leaving(AccountKeys::Others, vec![model], &keys));
        walk.confirm();
        walk.started(0);
        walk.took(0, State::Ended(Ended::Refused(Why::InDoubt)));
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
        let untold = State::Ended(Ended::Refused(Why::InDoubt));
        let told = "Sent, but there was no word on whether it went through.";
        deletes_it_here_anyway(untold, told, cx);
    }

    #[gpui_kit::test]
    fn a_node_that_says_no_network_goes_only_once_the_person_ticks_it(cx: &mut TestAppContext) {
        let keys = What::Keys(PathBuf::from("/remotes/home-net"));
        let (app, computer, mut native) = home_net_page(None, keys.clone(), cx);
        press("Remove key for home-net from this computer", &mut native);
        let path = PathBuf::from("/nodes/9c0d1e2f");
        let unsaid = Unsaid {
            workspace: Workspace {
                path: path.clone(),
                bytes: 1,
                stays: false,
            },
            why: Why::Logged,
        };
        let walk = Walk::new(Plan {
            chain: OnChain::Elsewhere,
            untold: Untold {
                workspaces: vec![unsaid],
                places: Vec::new(),
            },
            ..leaving(AccountKeys::Others, Vec::new(), &keys)
        });
        (app.net.teardown).update(&mut native, |teardown, cx| {
            teardown.seed(home_net(), walk, cx)
        });
        let shown = drawn(&mut native);
        assert!(named(&shown, "Delete the network's keys"), "{shown:?}");
        assert!(!named(&shown, "Stop the node"), "{shown:?}");
        let unchanged = "Only this computer's key folder and device key for home-net go, in this order. Nothing on the network changes, and it keeps running on its own nodes.";
        assert!(named(&shown, unchanged), "{shown:?}");
        let risk = "Delete /nodes/9c0d1e2f too. The network this node ran may stop for everyone, for good.";
        press(risk, &mut native);
        let ticked = drawn(&mut native);
        assert!(named(&ticked, "Stop the node"), "{ticked:?}");
        assert!(!named(&ticked, unchanged), "{ticked:?}");
        let untold = "Everything below goes, in this order. The node you ticked goes without telling its network first.";
        assert!(named(&ticked, untold), "{ticked:?}");
        assert!(!named(&ticked, "Remove key"), "{ticked:?}");
        press("Remove", &mut native);
        assert_eq!(computer.removed(), vec![What::Workspace(path), keys]);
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
