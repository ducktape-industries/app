//! What this device owes the person a word on, as a row of the host's own in the notification centre for as long as it
//! holds, whatever its toast does: files it does not keep (`disk::unkept`), a failure, so its toast goes once it was
//! read or every file is kept; an account whose one key it may clear, whose toast passes; a founder's account whose one
//! key is here; and once another computer joins, a copy of the first node's key.

use super::{
    Account, AccountEvent, Arrived, Chain, Founding, KeySettled, LocalNodes, Toast, on_runtime,
};
use crate::disk::{Unkept, Why};
use crate::locale::{Phrase, phrase};
use crate::runtime::notify::{CenterHandle, Entry, FOUNDER_KEY, NODE_KEY, ONLY_KEY, wall};
use gpui_kit::{App, Context, Entity};
use noded_client::words::because;
use std::path::Path;
use tokio::sync::watch;

pub(crate) const UNKEPT: &str = "unkept";

pub(crate) fn only_key(chain: &str) -> String {
    format!("{ONLY_KEY}{chain}")
}

fn founder_key(chain: &str) -> String {
    format!("{FOUNDER_KEY}{chain}")
}

fn node_key(network: &str, key: &Path) -> String {
    format!("{NODE_KEY}{network}/{}", key.display())
}

fn post(center: &CenterHandle, tag: &str, [title, body]: [Phrase; 2]) -> bool {
    let mut held = center.lock();
    let stands = held.host_row_stands(tag);
    if !stands {
        held.post_host(title, body, tag, wall());
    }
    !stands
}

fn tell(
    center: &CenterHandle,
    toast: &Entity<Toast>,
    tag: &str,
    said: [Phrase; 2],
    raise: impl FnOnce(&mut Toast, Phrase, &mut Context<Toast>),
    cx: &mut App,
) {
    let title = said[0].clone();
    if post(center, tag, said) {
        toast.update(cx, |toast, cx| raise(toast, title, cx));
    }
}

pub(crate) fn follow_unkept(
    mut unkept: watch::Receiver<Unkept>,
    center: CenterHandle,
    toast: Entity<Toast>,
    cx: &mut App,
) {
    cx.spawn(async move |cx| {
        loop {
            let why = unkept.borrow_and_update().values().next().cloned();
            match why {
                Some(why) => cx.update(|cx| {
                    let said = not_kept(&why);
                    let raise = |toast: &mut Toast, said, cx: &mut Context<Toast>| {
                        toast.failing(UNKEPT, said, cx)
                    };
                    tell(&center, &toast, UNKEPT, said, raise, cx)
                }),
                None => {
                    center.lock().withdraw_host(UNKEPT);
                    toast.update(cx, |toast, cx| toast.mended(UNKEPT, cx));
                }
            }
            if unkept.changed().await.is_err() {
                return;
            }
        }
    })
    .detach();
}

pub(super) fn follow_account(
    account: &Entity<Account>,
    center: CenterHandle,
    toast: Entity<Toast>,
    cx: &mut App,
) {
    cx.subscribe(account, move |account, event: &AccountEvent, cx| {
        let AccountEvent::OnlyKeyMayGo(may_go) = event else {
            return;
        };
        let account = account.read(cx);
        let chain = account.seat().chain();
        let (only, founders) = (only_key(chain), founder_key(chain));
        let network = account.network().to_owned();
        let elsewhere = account.holds_key_elsewhere();
        match may_go {
            true => {
                let founders_stands = center.lock().host_row_stands(&founders);
                if !founders_stands {
                    tell(&center, &toast, &only, may_clear(&network), Toast::done, cx);
                }
            }
            false => {
                let mut center = center.lock();
                center.withdraw_host(&only);
                if elsewhere {
                    center.withdraw_host(&founders);
                }
            }
        }
    })
    .detach();
}

pub(super) fn follow_founding(
    founding: &Entity<Founding>,
    account: &Entity<Account>,
    nodes: &Entity<LocalNodes>,
    center: CenterHandle,
    cx: &mut App,
) {
    let (account, nodes) = (account.clone(), nodes.clone());
    cx.subscribe(founding, move |_, arrived: &Arrived, cx| {
        let account = account.read(cx);
        if !account.holds_key_elsewhere() {
            let chain = account.seat().chain();
            let said = match arrived.node {
                Some(_) => only_this_computer(&arrived.network),
                None => only_here(&arrived.network),
            };
            post(&center, &founder_key(chain), said);
            center.lock().withdraw_host(&only_key(chain));
        }
        if let Some(workspace) = arrived.node.clone() {
            nodes.update(cx, |nodes, cx| nodes.founded(workspace, cx));
        }
    })
    .detach();
}

pub(super) fn follow_members(
    chain: &Entity<Chain>,
    account: &Entity<Account>,
    nodes: &Entity<LocalNodes>,
    center: CenterHandle,
    cx: &mut App,
) {
    let (account, nodes) = (account.clone(), nodes.clone());
    let mut asked = None;
    cx.observe(chain, move |chain, cx| {
        let Some(node) = &chain.read(cx).node else {
            return;
        };
        let of_epoch = ((node.network.clone(), node.time), node.epoch);
        let (network, _) = &of_epoch;
        let untold = nodes.read(cx).untold_key(network).is_some();
        let asks = untold & (asked.as_ref() != Some(&of_epoch));
        if !asks {
            return;
        }
        let network = network.clone();
        asked = Some(of_epoch);
        let client = account.read(cx).client();
        let (nodes, center) = (nodes.clone(), center.clone());
        cx.spawn(async move |cx| {
            let heard = on_runtime(async move { client.network().await }).await;
            if let Ok(heard) = heard {
                let members = heard.members.len();
                cx.update(|cx| members_heard(&nodes, &center, &network, members, cx));
            }
        })
        .detach();
    })
    .detach();
}

pub(super) fn members_heard(
    nodes: &Entity<LocalNodes>,
    center: &CenterHandle,
    network: &(String, u64),
    members: usize,
    cx: &mut App,
) {
    let alone = members < 2;
    if alone {
        return;
    }
    let Some((workspace, key)) = nodes.read(cx).untold_key(network) else {
        return;
    };
    let (name, _) = network;
    post(center, &node_key(name, &key), worth_a_copy(name));
    nodes.update(cx, |nodes, cx| nodes.key_told(workspace, cx));
}

pub(super) fn follow_nodes(nodes: &Entity<LocalNodes>, center: CenterHandle, cx: &mut App) {
    cx.subscribe(nodes, move |_, KeySettled(settled): &KeySettled, _| {
        let of_it = |entry: &Entry| {
            entry
                .opens_node_key()
                .is_some_and(|(_, key)| key == settled)
        };
        center.lock().withdraw_host_where(of_it)
    })
    .detach();
}

fn not_kept(why: &Why) -> [Phrase; 2] {
    let why = match why {
        Why::Full => phrase(
            "it has no storage left for Ducktape.",
            "Ducktape가 쓸 저장 공간이 남아 있지 않습니다.",
        ),
        Why::Said(said) => said.clone(),
    };
    [
        phrase(
            "Your changes aren't being saved on this device.",
            "바꾼 내용이 이 기기에 저장되지 않고 있습니다.",
        ),
        because(
            "Until this is fixed, what you change may be gone the next time you open Ducktape",
            "해결될 때까지 바꾸는 내용은 다음에 열 때 사라질 수 있습니다",
            &why,
        ),
    ]
}

fn may_clear(network: &str) -> [Phrase; 2] {
    [
        phrase(
            format!("Your {network} account has only this browser's key."),
            format!("{network} 계정의 키가 이 브라우저에만 있습니다."),
        ),
        phrase(
            "The browser may clear it, and nobody can bring it back. Open this notice to write down recovery words.",
            "브라우저가 이 키를 지울 수 있고, 지워지면 아무도 되찾아 줄 수 없습니다. 이 알림을 누르면 복구 단어를 만들 수 있습니다.",
        ),
    ]
}

fn only_here(network: &str) -> [Phrase; 2] {
    [
        phrase(
            format!("The key of your {network} account is on this device alone."),
            format!("{network} 계정의 키가 이 기기에만 있습니다."),
        ),
        phrase(
            "Lose the device, and the account is gone. Open this notice to write down recovery words.",
            "기기를 잃으면 계정도 사라집니다. 이 알림을 누르면 복구 단어를 적을 수 있습니다.",
        ),
    ]
}

fn only_this_computer(network: &str) -> [Phrase; 2] {
    [
        phrase(
            format!("The key of your {network} account is on this computer alone."),
            format!("{network} 계정의 키가 이 컴퓨터에만 있습니다."),
        ),
        phrase(
            "It may not come along to a new computer or back from a backup. Open this notice to write down recovery words.",
            "새 컴퓨터로 옮기거나 백업에서 되살릴 때 따라오지 않을 수 있습니다. 이 알림을 누르면 복구 단어를 적을 수 있습니다.",
        ),
    ]
}

fn worth_a_copy(network: &str) -> [Phrase; 2] {
    [
        phrase(
            format!("Another computer joined {network}. Save a copy of the node’s key."),
            format!("{network}에 컴퓨터가 한 대 늘었습니다. 노드 키의 사본을 저장해 두세요."),
        ),
        phrase(
            "With the copy, the computers that remain can carry the network on, even if the one it started on is lost.",
            "처음 만든 컴퓨터를 잃어도, 사본이 있으면 남은 컴퓨터에서 네트워크를 이어 갈 수 있습니다.",
        ),
    ]
}

#[cfg(test)]
mod tests;
