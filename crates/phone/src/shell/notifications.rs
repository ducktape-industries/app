//! What Settings says of notifications: what this phone lets through of no network's, once, and of each network what
//! keeps its own from coming, in a word in the list and whole on its page.

use super::look::{self, Labelled as _, Palette};
use super::row::{Line, Row};
use super::stack::{Stack, Tab};
use super::{Phone, Root};
use ducktape_host::a11y::{self, Control as _};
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
        let drawn = palette
            .text(look::SECONDARY, FontWeight::MEDIUM, palette.foreground())
            .min_h(px(look::SMALL_BUTTON))
            .px(px(look::gap::LG))
            .flex()
            .items_center()
            .border_1()
            .border_color(palette.foreground())
            .bg(palette.background())
            .child(words.clone());
        let over_and_under = (look::HIT - look::SMALL_BUTTON) / 2.;
        let press = div()
            .id(("account/notifications/allow", at))
            .debug_selector(move || format!("account/notifications/{at}/allow"))
            .control(Role::Button, words)
            .min_h(px(look::HIT))
            .mt(px(look::gap::SM - over_and_under))
            .mb(px(-over_and_under))
            .flex()
            .items_center()
            .active(|style| style.opacity(look::PRESSED))
            .child(drawn)
            .on_press(move |_, _, _| allow());
        a11y::keyboard(press, palette.foreground())
    });
    let whole = Words::joined([refused.title.clone(), refused.body.clone()], ". ");
    let title = palette.text(look::BODY, FontWeight::SEMIBOLD, palette.foreground());
    let body = palette.text(look::SECONDARY, FontWeight::NORMAL, palette.foreground());
    let said = div()
        .id(("account/notifications/said", at))
        .label(whole)
        .w_full()
        .flex()
        .flex_col()
        .gap(px(look::gap::XXS))
        .child(title.child(refused.title))
        .child(body.child(refused.body));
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
        .child(said)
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
    let said = match notices.brief(t) {
        Some(_) => Line::new(notices.says(t), palette.danger())
            .at("network/notifications/wrong".to_owned()),
        None => Line::new(notices.says(t), palette.muted()),
    };
    let title = t.says("Notifications", "알림");
    let row = Row::new("network/notifications", "icons/bell.svg", title, palette).lines([said]);
    Some(row.words())
}
