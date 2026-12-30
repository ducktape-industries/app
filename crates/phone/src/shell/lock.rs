//! The row in Settings of this phone's own lock over the app. The launcher locks (`phone/ios/Lock.swift`): it keeps whether
//! the lock is on, asks the phone's owner, and says how it stands, so a press here only asks it. While it is closed the
//! person sees none of what is drawn, so no program is in front of them (`Root::place`).

use super::Root;
use super::look::Palette;
use super::row::{Line, Row};
use crate::os::{Lock, LockAsksFor, LockStands};
use ducktape_host::haptics::Pressed as _;
use ducktape_host::locale::Tongue;
use gpui_kit::{Context, Div, Stateful};

/// Drawn again as the lock moves: its row, and whether a program is in front.
pub(super) fn follow(cx: &mut Context<Root>) {
    let moves = crate::os::lock_moves();
    cx.spawn(async move |root, cx| {
        while moves.recv().await.is_ok() {
            if root.update(cx, |_, cx| cx.notify()).is_err() {
                return;
            }
        }
    })
    .detach();
}

pub(super) fn is_closed() -> bool {
    crate::os::lock().is_some_and(|lock| lock.is_closed)
}

pub(super) fn row(palette: Palette, cx: &mut Context<Root>) -> Option<Stateful<Div>> {
    let t = Tongue::of(cx);
    let Lock {
        stands, asks_for, ..
    } = crate::os::lock()?;
    let (icon, title) = match asks_for {
        LockAsksFor::Face => ("icons/scan-face.svg", say!(t, unlock_with_face_id)),
        LockAsksFor::Finger => (
            "icons/fingerprint-pattern.svg",
            say!(t, unlock_with_touch_id),
        ),
        LockAsksFor::Passcode => ("icons/lock-keyhole.svg", say!(t, unlock_with_passcode)),
    };
    let row = Row::new("account/lock", icon, title, palette);
    let is_on = match stands {
        LockStands::On => true,
        LockStands::Off => false,
        LockStands::NoPasscode => {
            let open = Line::new(say!(t, phone_has_no_passcode), palette.danger());
            return Some(row.lines([open]).words());
        }
    };
    let row = row.under(say!(t, each_time_you_open_ducktape));
    Some(
        row.switch(is_on)
            .on_press(move |_, _, _| crate::os::keep_lock(!is_on)),
    )
}
