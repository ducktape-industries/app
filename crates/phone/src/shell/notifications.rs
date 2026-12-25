//! What Settings says of notifications: what this phone lets through of no network's, once, and of each network what
//! keeps its own from coming, in a word in the list and whole on its page.

use super::look::{self, Palette};
use super::stack::{Stack, Tab};
use super::{Phone, Root, account};
use ducktape_host::a11y::Control as _;
use ducktape_host::haptics::Pressed as _;
use ducktape_host::locale::{Tongue, Words};
use ducktape_host::session::KnownNetwork;
use gpui_kit::{
    App, Context, Div, Entity, FontWeight, InteractiveElement as _, ParentElement as _, Role,
    Stateful, StatefulInteractiveElement as _, Styled as _, Subscription, div, px,
};
use push::Refused;

/// What is said of them drawn again as it moves, and looked at again each time Settings opens.
pub(super) fn follow(stack: &Entity<Stack>, cx: &mut Context<Root>) -> Vec<Subscription> {
    let Some(phone) = cx.try_global::<Phone>() else {
        return Vec::new();
    };
    let registrar = phone.registrar.clone();
    let mut on = stack.read(cx).tab();
    let opens = cx.observe(stack, move |_, stack, cx| {
        let was = std::mem::replace(&mut on, stack.read(cx).tab());
        let opened = (was != on) & (on == Tab::Account);
        if opened {
            look_again(cx);
        }
    });
    let moves = cx.observe(&registrar, |_, _, cx| cx.notify());
    vec![opens, moves]
}

pub(super) fn look_again(cx: &mut Context<Root>) {
    let Some(phone) = cx.try_global::<Phone>() else {
        return;
    };
    let registrar = phone.registrar.clone();
    registrar.update(cx, |registrar, cx| registrar.look_again(cx));
}

pub(super) fn refused(palette: Palette, cx: &App) -> Vec<Stateful<Div>> {
    let Some(phone) = cx.try_global::<Phone>() else {
        return Vec::new();
    };
    let refused = phone.registrar.read(cx).refused(Tongue::of(cx));
    let boxed = |(at, refused)| refusal(at, refused, palette);
    refused.into_iter().enumerate().map(boxed).collect()
}

fn refusal(at: usize, refused: Refused, palette: Palette) -> Stateful<Div> {
    let press = refused.press.map(|(words, allow)| {
        look::text(look::SECONDARY, FontWeight::MEDIUM, palette.foreground())
            .id(("account/notifications/allow", at))
            .debug_selector(move || format!("account/notifications/{at}/allow"))
            .control(Role::Button, words.clone())
            .h(px(look::SMALL_BUTTON))
            .mt(px(look::gap::SM))
            .px(px(look::gap::LG))
            .flex()
            .items_center()
            .border_1()
            .border_color(palette.foreground())
            .bg(palette.background())
            .active(|style| style.opacity(look::PRESSED))
            .child(words)
            .on_press(move |_, _, _| allow())
    });
    let title = look::text(look::BODY, FontWeight::SEMIBOLD, palette.foreground());
    let body = look::text(look::SECONDARY, FontWeight::NORMAL, palette.foreground());
    div()
        .id(("account/notifications", at))
        .debug_selector(move || format!("account/notifications/{at}"))
        .mx(px(look::GUTTER))
        .mb(px(look::gap::LG))
        .p(px(look::GUTTER))
        .flex()
        .flex_col()
        .items_start()
        .gap(px(look::gap::XXS))
        .bg(palette.surface_raised())
        .child(title.child(refused.title))
        .child(body.child(refused.body))
        .children(press)
}

pub(super) fn brief(network: &KnownNetwork, cx: &App) -> Option<Words> {
    let registrar = cx.try_global::<Phone>()?.registrar.read(cx);
    registrar.own(network)?.brief(Tongue::of(cx))
}

pub(super) fn whole(network: &KnownNetwork, palette: Palette, cx: &App) -> Option<Stateful<Div>> {
    let registrar = cx.try_global::<Phone>()?.registrar.read(cx);
    let notices = registrar.own(network)?;
    let t = Tongue::of(cx);
    let said = account::caption(notices.says(t), palette);
    let said = match notices.brief(t) {
        Some(_) => said
            .text_color(palette.danger())
            .debug_selector(|| "network/notifications/wrong".to_owned()),
        None => said,
    };
    let row = account::row(
        "network/notifications",
        "icons/bell.svg",
        t.says("Notifications", "알림"),
        Some(said),
        palette,
    );
    Some(row)
}
