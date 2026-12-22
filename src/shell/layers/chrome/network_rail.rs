//! The network rail of the Sidebar and MenuBar layouts: a tile for each network this device knows, in the
//! order the person keeps, then Add a network… and Manage networks…. A tile switches; its menu switches or
//! opens the network apart; a tile dropped on another takes that tile's place.

use super::{Chrome, Hang, NetworksDrawn};
use crate::a11y::Control as _;
use crate::shell::entities::{NetworkTile, Overlay, Popover};
use crate::shell::ink::{Ink, mono, sans};
use ducktape_host::render::network_mark;
use ducktape_host::runtime::pictures::NetworkMark;
use ducktape_host::session::{NetworkAction, SWITCHER_TAIL, Surface};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

pub(in crate::shell) const NETWORK_RAIL: f32 = 52.;
const TILE: f32 = 36.;
const GAP: f32 = 8.;
const MARK: f32 = 4.;
const HOVER_MARK: f32 = 18.;
const UNREAD: f32 = 16.;
const UNREAD_SHOWN_UP_TO: usize = 99;
const TIP_HEIGHT: f32 = 47.;
const MENU: f32 = 210.;
const MENU_ROW: f32 = 28.;

#[derive(Clone)]
struct DraggedTile {
    node: String,
    letter: SharedString,
    picture: Option<NetworkMark>,
    fill: Hsla,
    glyph: Hsla,
}

impl Render for DraggedTile {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        sans(500, 13.)
            .size(px(TILE))
            .flex()
            .items_center()
            .justify_center()
            .text_color(self.glyph)
            .child(network_mark(
                self.picture.as_ref(),
                px(TILE),
                div().bg(self.fill).child(self.letter.clone()),
            ))
    }
}

fn unread_shown(unread: usize) -> String {
    match unread {
        0..=UNREAD_SHOWN_UP_TO => unread.to_string(),
        _ => format!("{UNREAD_SHOWN_UP_TO}+"),
    }
}

fn letter_of(name: &str) -> SharedString {
    let first = name.chars().next();
    let letter: String = first
        .map(|first| first.to_uppercase().collect())
        .unwrap_or_default();
    letter.into()
}

impl Chrome {
    pub(super) fn network_rail(
        &mut self,
        drawn: NetworksDrawn,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ink = &Ink::of(ducktape_host::theme::chosen(cx), drawn.dark);
        let tiles: Vec<AnyElement> = (drawn.tiles.iter().enumerate())
            .map(|(at, tile)| self.network_tile(at, tile, drawn.open == Some(at), ink, cx))
            .collect();
        let (windows, from, last, outline) = (
            self.windows.clone(),
            self.session.clone(),
            drawn.tiles.len(),
            ink.ink,
        );
        let end = div()
            .id("network-rail/end")
            .flex_1()
            .min_h(px(GAP))
            .drag_over::<DraggedTile>(move |style, _, _, _| {
                style.border_t_2().border_color(outline)
            })
            .on_drop(move |dragged: &DraggedTile, _, cx| {
                let action = NetworkAction::Move(dragged.node.clone(), last);
                windows.update(cx, |windows, cx| windows.act(action, &from, cx));
            });
        let t = ducktape_host::locale::Tongue::of(cx);
        let tail: Vec<Stateful<Div>> = SWITCHER_TAIL
            .into_iter()
            .map(|action| self.tail_tile(action, ink, t).mx(px(GAP)))
            .collect();
        div()
            .id("network-rail")
            .control(Role::Toolbar, t.says("Networks", "네트워크"))
            .aria_orientation(accesskit::Orientation::Vertical)
            .capture_key_down(|event: &KeyDownEvent, window, cx| {
                let down = match event.keystroke.key.as_str() {
                    "down" => true,
                    "up" => false,
                    _ => return,
                };
                cx.stop_propagation();
                match down {
                    true => window.focus_next(cx),
                    false => window.focus_prev(cx),
                }
            })
            .w(px(NETWORK_RAIL))
            .h_full()
            .flex()
            .flex_col()
            .py(px(GAP))
            .gap(px(GAP))
            .bg(ink.bg)
            .border_r_1()
            .border_color(ink.line)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .gap(px(GAP))
                    .children(tiles)
                    .child(end),
            )
            .child(div().mx(px(GAP)).h(px(1.)).flex_shrink_0().bg(ink.line))
            .children(tail)
            .into_any_element()
    }

    fn network_tile(
        &self,
        at: usize,
        tile: &NetworkTile,
        open: bool,
        ink: &Ink,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let network = &tile.network;
        let current = network.current();
        let menu = Overlay::Menu(Popover::NetworkTile(at));
        let label = network.label();
        let node = network.node().to_owned();
        let letter = letter_of(&network.name);
        let unread = (!current)
            .then_some(tile.unread)
            .filter(|unread| *unread > 0);
        let name = match (current, unread) {
            (true, _) => ducktape_host::locale::Tongue::of(cx).says(
                format!("{label}, current network"),
                format!("{label}, 지금 네트워크"),
            ),
            (false, Some(unread)) => ducktape_host::locale::Tongue::of(cx).says(
                format!("{label}, {unread} unread"),
                format!("{label}, 읽지 않음 {unread}개"),
            ),
            (false, None) => label.clone(),
        };
        let (fill, glyph) = match (current, tile.connecting) {
            (true, _) => (ink.ink, ink.bg),
            (false, true) => (ink.bg, ink.ink),
            (false, false) => (ink.surface, ink.ink),
        };
        let group = SharedString::from(format!("network-tile/{at}"));
        let switch = (network.offers(Surface::Switcher, false).into_iter().next())
            .map(|action| self.on_network(action));
        let (toggle, toggle_by_key) = (self.toggle(menu), self.toggle(menu));
        let (windows, from) = (self.windows.clone(), self.session.clone());
        let (bg, strong, outline) = (ink.bg, ink.strong, ink.ink);
        let dragged = DraggedTile {
            node: node.clone(),
            letter: letter.clone(),
            picture: network.mark.clone(),
            fill,
            glyph,
        };
        let initial = div()
            .bg(fill)
            .when(!current, |initial| {
                initial.group_hover(group.clone(), move |style| style.bg(bg))
            })
            .child(letter);
        let face = crate::a11y::keyboard(
            sans(500, 13.)
                .id(SharedString::from(format!("network-rail/{node}")))
                .control(Role::Button, SharedString::from(name))
                .aria_expanded(open)
                .size(px(TILE))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .text_color(glyph)
                .when(tile.connecting, |face| {
                    face.border_1().border_color(outline)
                })
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    if let Some(switch) = &switch {
                        switch(cx);
                    }
                })
                .when(!current, |face| {
                    face.cursor_pointer()
                        .group_hover(group.clone(), move |style| {
                            style.border_1().border_color(strong)
                        })
                        .on_mouse_down(MouseButton::Right, move |_, _, cx| {
                            cx.stop_propagation();
                            toggle(cx);
                        })
                        .on_key_down(move |event: &KeyDownEvent, _, cx| {
                            let keystroke = &event.keystroke;
                            let menu_key = keystroke.key == "menu";
                            let shift_f10 = keystroke.key == "f10" && keystroke.modifiers.shift;
                            if menu_key | shift_f10 {
                                cx.stop_propagation();
                                toggle_by_key(cx);
                            }
                        })
                })
                .on_drag(dragged, |dragged: &DraggedTile, _, _, cx| {
                    cx.new(|_| dragged.clone())
                })
                .drag_over::<DraggedTile>(move |style, _, _, _| {
                    style.border_t_2().border_color(outline)
                })
                .on_drop(move |dragged: &DraggedTile, _, cx| {
                    let action = NetworkAction::Move(dragged.node.clone(), at);
                    windows.update(cx, |windows, cx| windows.act(action, &from, cx));
                })
                .child(network_mark(network.mark.as_ref(), px(TILE), initial)),
            ink.ink,
        );
        let mark = match current {
            true => div()
                .absolute()
                .left_0()
                .top_0()
                .w(px(MARK))
                .h(px(TILE))
                .bg(ink.ink),
            false => div()
                .absolute()
                .left_0()
                .top(px((TILE - HOVER_MARK) / 2.))
                .w(px(MARK))
                .h(px(HOVER_MARK))
                .bg(ink.muted)
                .invisible()
                .group_hover(group.clone(), |style| style.visible()),
        };
        let badge = unread.map(|unread| {
            sans(500, 11.)
                .absolute()
                .right(px(MARK))
                .top(px(-MARK))
                .h(px(UNREAD))
                .min_w(px(UNREAD))
                .px(px(MARK))
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .bg(ink.ink)
                .text_color(ink.bg)
                .child(unread_shown(unread))
        });
        let tip = deferred(
            div()
                .absolute()
                .left(px(NETWORK_RAIL + MARK))
                .top(px((TILE - TIP_HEIGHT) / 2.))
                .invisible()
                .group_hover(group.clone(), |style| style.visible())
                .flex()
                .flex_col()
                .px(px(10.))
                .py(px(5.))
                .bg(ink.bg)
                .border_1()
                .border_color(ink.line)
                .child(
                    sans(500, 13.)
                        .text_color(ink.ink)
                        .whitespace_nowrap()
                        .child(label),
                )
                .child(
                    mono(400, 12.)
                        .text_color(ink.muted)
                        .whitespace_nowrap()
                        .child(network.node_in_use().host().to_owned()),
                ),
        )
        .with_priority(crate::render::deferred::HOST_BAND + 1);
        let tile_menu = open.then(|| self.tile_menu(at, tile, ink, cx));
        div()
            .group(group)
            .relative()
            .w(px(NETWORK_RAIL))
            .h(px(TILE))
            .flex_shrink_0()
            .flex()
            .pl(px(GAP))
            .child(mark)
            .child(face)
            .children(badge)
            .when(!open, |row| row.child(tip))
            .children(tile_menu)
            .into_any_element()
    }

    fn tail_tile(
        &self,
        action: NetworkAction,
        ink: &Ink,
        t: ducktape_host::locale::Tongue,
    ) -> Stateful<Div> {
        let (id, name, glyph) = match &action {
            NetworkAction::Add => (
                "network-rail/add",
                t.says("Add a network…", "네트워크 추가…"),
                "+",
            ),
            _ => (
                "network-rail/manage",
                t.says("Manage networks…", "네트워크 관리…"),
                "≡",
            ),
        };
        let run = self.on_network(action);
        let surface = ink.surface;
        crate::a11y::keyboard(
            sans(500, 13.)
                .id(id)
                .control(Role::Button, name)
                .size(px(TILE))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .bg(ink.bg)
                .border_1()
                .border_color(ink.strong)
                .text_color(ink.ink)
                .cursor_pointer()
                .hover(move |style| style.bg(surface))
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    run(cx);
                })
                .child(glyph),
            ink.ink,
        )
    }

    fn tile_menu(
        &self,
        at: usize,
        tile: &NetworkTile,
        ink: &Ink,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = ducktape_host::locale::Tongue::of(cx);
        let separable = cfg!(not(target_arch = "wasm32"));
        let surface = ink.surface;
        let label = tile.network.label();
        let rows: Vec<Stateful<Div>> = (tile.network.offers(Surface::Rail, separable).into_iter())
            .filter_map(|action| {
                let (id, words) = match &action {
                    NetworkAction::Switch(_) => ("switch", format!("Switch to {label}")),
                    NetworkAction::Apart(_) => {
                        ("apart", t.says("Open separately", "따로 열기").to_owned())
                    }
                    _ => return None,
                };
                let run = self.on_network(action);
                let overlays = self.overlays.clone();
                let row = sans(400, 13.)
                    .id(SharedString::from(format!("network-tile-menu/{id}")))
                    .control(Role::MenuItem, SharedString::from(words.clone()))
                    .h(px(MENU_ROW))
                    .px(px(10.))
                    .flex()
                    .items_center()
                    .cursor_pointer()
                    .hover(move |style| style.bg(surface))
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        let menu = Overlay::Menu(Popover::NetworkTile(at));
                        overlays.update(cx, |overlays, cx| overlays.close(menu, cx));
                        run(cx);
                    })
                    .child(words);
                Some(crate::a11y::keyboard(row, ink.ink))
            })
            .collect();
        self.hanging(
            "network-tile-menu",
            Role::Menu,
            t.says("Network", "네트워크"),
            Hang::Beside,
            MENU,
            div().py(px(3.)).children(rows),
            ink,
            cx,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{letter_of, unread_shown};

    #[test]
    fn a_tile_counts_up_to_ninety_nine_and_says_more_past_it() {
        assert_eq!(unread_shown(3), "3");
        assert_eq!(unread_shown(99), "99");
        assert_eq!(unread_shown(128), "99+");
    }

    #[test]
    fn a_tile_shows_its_networks_first_letter_upper_cased() {
        assert_eq!(letter_of("duckpond"), "D");
        assert_eq!(letter_of("ärger"), "Ä");
        assert_eq!(letter_of(""), "");
    }
}
