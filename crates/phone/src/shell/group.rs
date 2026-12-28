//! A group of views, as their manifests name it: its tile on Home, a face of its first views'
//! glyphs over the group's name, and its page, the group's views as Home's tiles under a way back.

use super::look::{self, Palette, Spoken as _};
use super::{Root, home};
use ducktape_host::a11y::{self, Control as _};
use ducktape_host::haptics::Pressed as _;
use ducktape_host::locale::{Tongue, Words};
use ducktape_host::runtime::{RailRow, group_said};
use gpui_kit::{
    Context, Div, FontWeight, InteractiveElement as _, ParentElement as _, Role, SharedString,
    Stateful, StatefulInteractiveElement as _, Styled as _, div, px, relative,
};
use std::collections::BTreeMap;
use view_wire::manifest::Tint;

const FACE: f32 = 60.;
const MINI: f32 = 22.;

pub fn tile(
    group: &'static str,
    members: &[&RailRow],
    palette: Palette,
    cx: &mut Context<Root>,
) -> Stateful<Div> {
    let tile_id = format!("home/group/{}", ducktape_host::runtime::slug(group));
    let (ground, _) = palette.tint(Tint::None);
    let t = Tongue::of(cx);
    let said = group_said(members, t);
    let face = members.iter().take(4).fold(
        div()
            .size(px(FACE))
            .flex_none()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_center()
            .gap(px(look::gap::XXS))
            .p(px((FACE - 2. * MINI - look::gap::XXS) / 2.))
            .bg(ground),
        |face, row| face.child(home::glyph(row, MINI, MINI / 2., palette, t)),
    );
    let names = members.iter().map(|row| row.label.said(t));
    let holds = SharedString::from(Words::joined(names, ", "));
    let tile = div()
        .id(SharedString::from(tile_id.clone()))
        .debug_selector(move || tile_id.clone())
        .control(Role::Button, said.clone())
        .aria_description(holds)
        .w(relative(1. / home::tiles_in_a_row(palette)))
        .flex()
        .flex_col()
        .items_center()
        .gap(px(look::gap::SM))
        .pt(px(look::gap::SM))
        .pb(px(look::gap::MD))
        .px(px(look::gap::XXS))
        .active(|style| style.opacity(look::PRESSED))
        .child(face)
        .child(
            palette
                .line(look::SECONDARY, FontWeight::NORMAL, palette.foreground())
                .max_w_full()
                .text_center()
                .child(said),
        )
        .on_press(cx.listener(move |root, _, window, cx| {
            window.blur(cx);
            root.show_group(group, cx);
        }));
    a11y::keyboard(tile, palette.foreground())
}

pub fn page(
    members: &[&RailRow],
    badges: &BTreeMap<&'static str, i64>,
    palette: Palette,
    cx: &mut Context<Root>,
) -> Div {
    let back = cx.listener(|root, _, _, cx| root.pop_page(cx));
    let bar = palette.in_a_bar();
    let t = Tongue::of(cx);
    let header = look::header("group/back", back, palette, t).child(
        bar.line(look::HEADING, FontWeight::MEDIUM, palette.foreground())
            .flex_1()
            .min_w_0()
            .heads("group/title", 1, group_said(members, t)),
    );
    let tiles: Vec<Stateful<Div>> = members
        .iter()
        .map(|row| {
            let news = badges.get(row.program).is_some_and(|count| *count > 0);
            home::tile(row, "group", news, palette, cx)
        })
        .collect();
    div().flex().flex_col().child(header).child(
        div()
            .id("group")
            .flex()
            .flex_wrap()
            .px(px(look::gap::SM))
            .py(px(look::gap::LG))
            .children(tiles),
    )
}
