//! What this device owes the person a word on, as a row of the host's own in the notification centre for as long as it
//! holds, and a toast as it begins: files it does not keep (`disk::unkept`), a failure, so its toast stands while it does;
//! and an account whose one key it may clear, whose toast passes.

use super::{Account, AccountEvent, Toast};
use crate::disk::{Unkept, Why};
use crate::locale::Tongue;
use crate::runtime::notify::{CenterHandle, ONLY_KEY, wall};
use gpui_kit::{App, Context, Entity};
use tokio::sync::watch;

pub(crate) const UNKEPT: &str = "unkept";

pub(crate) fn only_key(chain: &str) -> String {
    format!("{ONLY_KEY}{chain}")
}

fn tell(
    center: &CenterHandle,
    toast: &Entity<Toast>,
    tag: &str,
    [title, body]: [String; 2],
    raise: impl FnOnce(&mut Toast, String, &mut Context<Toast>),
    cx: &mut App,
) {
    let mut held = center.lock();
    if held.host_row_stands(tag) {
        return;
    }
    held.post_host(&title, &body, tag, wall());
    drop(held);
    toast.update(cx, |toast, cx| raise(toast, title, cx));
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
                    let said = not_kept(Tongue::of(cx), &why);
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
        let (tag, network) = (
            only_key(account.seat().chain()),
            account.network().to_owned(),
        );
        match may_go {
            true => tell(
                &center,
                &toast,
                &tag,
                may_clear(Tongue::of(cx), &network),
                Toast::done,
                cx,
            ),
            false => center.lock().withdraw_host(&tag),
        }
    })
    .detach();
}

fn not_kept(t: Tongue, why: &Why) -> [String; 2] {
    let why = match why {
        Why::Full => t.says(
            "it has no storage left for Ducktape.",
            "Ducktape가 쓸 저장 공간이 남아 있지 않습니다.",
        ),
        Why::Said(why) => why.as_str(),
    };
    [
        t.says(
            "Your changes aren't being saved on this device.",
            "바꾼 내용이 이 기기에 저장되지 않고 있습니다.",
        )
        .to_owned(),
        t.says(
            format!("Until this is fixed, what you change may be gone the next time you open Ducktape: {why}"),
            format!("해결될 때까지 바꾸는 내용은 다음에 열 때 사라질 수 있습니다: {why}"),
        ),
    ]
}

fn may_clear(t: Tongue, network: &str) -> [String; 2] {
    [
        t.says(
            format!("Your {network} account has only this browser's key."),
            format!("{network} 계정의 키가 이 브라우저에만 있습니다."),
        ),
        t.says(
            "The browser may clear it, and nobody can bring it back. Open this notice to make a recovery key.",
            "브라우저가 이 키를 지울 수 있고, 지워지면 아무도 되찾아 줄 수 없습니다. 이 알림을 누르면 복구 키를 만들 수 있습니다.",
        )
        .to_owned(),
    ]
}

#[cfg(test)]
mod tests;
