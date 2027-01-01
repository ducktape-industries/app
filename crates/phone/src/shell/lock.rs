//! This phone's own lock over the app. The launcher locks (`phone/ios/Lock.swift`) and says whether it covers the app; what
//! its person chose of it is theirs to change on the page of how this phone checks that it is them (`check`), which opens by
//! itself once and stands in Settings as a row. While it is closed the person sees none of what is drawn, so no program is
//! in front of them (`Root::place`).

use super::look::Palette;
use super::row::Row;
use super::{Page, Root};
use ducktape_host::backend::{self, guard};
use ducktape_host::haptics::Pressed as _;
use ducktape_host::locale::Tongue;
use ducktape_host::runtime::pages;
use ducktape_host::session::Standing;
use gpui_kit::{Context, Div, Stateful};

/// Drawn again as the lock moves, for whether a program is in front. What is asked once is asked as the person
/// is back at the app, and as what they chose moves.
pub(super) fn follow(cx: &mut Context<Root>) {
    let moves = crate::os::lock_moves();
    cx.spawn(async move |root, cx| {
        while moves.recv().await.is_ok() {
            let moved = root.update(cx, |root, cx| {
                asks_once(root, cx);
                cx.notify();
            });
            if moved.is_err() {
                return;
            }
        }
    })
    .detach();
    let mut chosen = guard::follow();
    cx.spawn(async move |root, cx| {
        while chosen.changed().await.is_ok() {
            if root.update(cx, asks_once).is_err() {
                return;
            }
        }
    })
    .detach();
}

/// Opens the page of how this phone checks its person, once: whoever has not chosen yet reads there what this phone does by
/// itself, and can have it another way. Never over anything they are at, nor before they have an account to approve as.
pub(super) fn asks_once(root: &mut Root, cx: &mut Context<Root>) {
    if !has_to_ask(root, cx) {
        return;
    }
    cx.spawn(async move |root, cx| {
        let here = guard::here(None).await;
        let has_a_say = here.chosen.at_open.is_some() && !here.ways.is_empty();
        if here.is_chosen || !has_a_say {
            return;
        }
        let asked = root.update(cx, |root, cx| {
            if has_to_ask(root, cx) {
                backend::asked_how_it_checks();
                root.show_checks(cx);
            }
        });
        // the window closed meanwhile: the next one asks
        asked.unwrap_or_default();
    })
    .detach();
}

fn has_to_ask(root: &Root, cx: &Context<Root>) -> bool {
    let is_at_a_tab = matches!(root.page(cx), Page::Root(_)) && root.sheet.is_none();
    let has_time = is_at_a_tab && !root.card_blocked() && !is_closed();
    let account = root.shared.account.read(cx).get().standing();
    let has_an_account = matches!(account, Standing::Account(..));
    has_time && has_an_account && !backend::has_asked_how_it_checks()
}

pub(super) fn is_closed() -> bool {
    crate::os::lock_is_closed()
}

/// Opens the page, where there is one.
pub(super) fn row(palette: Palette, cx: &mut Context<Root>) -> Option<Stateful<Div>> {
    let t = Tongue::of(cx);
    let pages::Named { name, beside, .. } = pages::check()?;
    let row = Row::new(
        "account/check",
        "icons/lock-keyhole.svg",
        name.said(t),
        palette,
    );
    let row = row.under(beside.said(t)).opens();
    Some(row.on_press(cx.listener(|root, _, _, cx| root.show_checks(cx))))
}
