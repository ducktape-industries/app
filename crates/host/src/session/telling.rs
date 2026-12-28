//! What this device owes the person a word on, as a row of the host's own in the notification centre for as long as it
//! holds, whatever its toast does: files it does not keep (`disk::unkept`), a failure, so its toast goes once it was
//! read or every file is kept; an account whose one key it may clear, whose toast passes; a founder's account whose one
//! key is here; and once another computer joins, a copy of the first node's key.

use super::{
    Account, AccountEvent, Arrived, Chain, Founding, KeySettled, LocalNodes, Toast, on_runtime,
};
use crate::disk::{Unkept, Why};
use crate::locale::Phrase;
use crate::runtime::notify::{CenterHandle, Entry, FOUNDER_KEY, NODE_KEY, ONLY_KEY, wall};
use gpui_kit::{App, Context, Entity};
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
    held.post_host_unless_it_stands(title, body, tag, wall())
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
        Why::Full => phrase!(it_has_no_storage_left),
        Why::Said(said) => said.clone(),
    };
    [
        phrase!(your_changes_arent_being_saved),
        phrase!(until_this_is_fixed_what, why),
    ]
}

fn may_clear(network: &str) -> [Phrase; 2] {
    [
        phrase!(your_network_account_has_only, network),
        phrase!(browser_may_clear_it_and),
    ]
}

fn only_here(network: &str) -> [Phrase; 2] {
    [
        phrase!(key_of_your_network_account, network),
        phrase!(lose_device_and_account_is),
    ]
}

fn only_this_computer(network: &str) -> [Phrase; 2] {
    [
        phrase!(key_of_your_network_account_is, network),
        phrase!(it_may_not_come_along),
    ]
}

fn worth_a_copy(network: &str) -> [Phrase; 2] {
    [
        phrase!(another_computer_joined_network_save, network),
        phrase!(with_copy_computers_that_remain),
    ]
}

#[cfg(test)]
mod tests;
