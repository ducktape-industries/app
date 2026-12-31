//! The network rail beside the sidebar and under the bar: a tile for each network this device knows, in the person's
//! order, then Add a network… and Manage networks…. A tile switches, its menu opens a new window on it, and one dropped
//! on another takes its place. The tile in use opens its network’s page; its mark breathes while that is reached
//! for, hops as it is back, and may stand elsewhere. A network that is over has a faint mark, and its tile in use shows
//! how it ended.

use super::{Chrome, Hang, NetworksDrawn};
use crate::a11y::Control as _;
use crate::shell::entities::{NetworkTile, Overlay, Popover};
use crate::shell::ink::{BODY, Ink, SECONDARY, mono, sans};
use crate::shell::shortcuts::{self, Does};
use crate::shell::spoken;
use design::type_scale::Step;
use ducktape_host::locale::{Tongue, Words};
use ducktape_host::motion::{self, Curve};
use ducktape_host::render::{Worn, breathing, mark_place, network_mark};
use ducktape_host::runtime::notify::OpensIn;
use ducktape_host::session::{KnownNetwork, NetworkAction, Surface, switcher_tail};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::time::Duration;

/// What moves the network with the keys, and whether down its list.
const MOVES: [(Does, bool); 2] = [(Does::NetworkUp, false), (Does::NetworkDown, true)];

pub(in crate::shell) const NETWORK_RAIL: f32 = 52.;
pub(super) const TILE: f32 = 36.;
const GAP: f32 = 8.;
const MARK: f32 = 4.;
const HOVER_MARK: f32 = 18.;
const FAINT: f32 = 0.45;
const UNREAD: f32 = 16.;
const UNREAD_SHOWN_UP_TO: usize = 99;
const TIP_HEIGHT: f32 = 47.;
const MENU: f32 = 210.;
const MENU_ROW: f32 = 28.;
const MOVES_UP: i32 = 0;
const MOVES_DOWN: i32 = 1;
const OPENS_ITS_MENU: i32 = 2;
const HOPS: [(Duration, f32); 2] = [
    (Duration::from_millis(260), 6.),
    (Duration::from_millis(160), 1.5),
];

/// Moves a network's tile one place, down its list or up it.
type Moves = std::rc::Rc<dyn Fn(bool, &mut App)>;

#[derive(Clone)]
struct DraggedTile {
    node: String,
    letter: SharedString,
    picture: Worn,
    fill: Hsla,
    glyph: Hsla,
}

impl Render for DraggedTile {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        sans(500, BODY)
            .size(px(TILE))
            .flex()
            .items_center()
            .justify_center()
            .text_color(self.glyph)
            .child(network_mark(
                &self.picture,
                px(TILE),
                crate::a11y::said_otherwise(div())
                    .bg(self.fill)
                    .child(self.letter.clone()),
            ))
    }
}

fn unread_shown(unread: usize) -> String {
    match unread {
        0..=UNREAD_SHOWN_UP_TO => unread.to_string(),
        _ => format!("{UNREAD_SHOWN_UP_TO}+"),
    }
}

/// Where in the sidebar the tile `at` this place stands, under the network's name.
pub(super) fn tile_at(at: usize) -> [f32; 2] {
    [GAP, GAP + at as f32 * (TILE + GAP)]
}

/// The mark of the network in use, as its tile wears it.
pub(super) fn worn(network: &KnownNetwork, ink: &Ink) -> Div {
    worn_at(network, TILE, BODY, ink)
}

pub(in crate::shell::layers) fn worn_at(
    network: &KnownNetwork,
    side: f32,
    step: Step,
    ink: &Ink,
) -> Div {
    let is_over = network.ended.is_some();
    let (fill, glyph) = match is_over {
        true => (ink.surface, ink.ink),
        false => (ink.ink, ink.bg),
    };
    let initial = crate::a11y::said_otherwise(div())
        .bg(fill)
        .child(letter_of(&network.name));
    sans(500, step)
        .size(px(side))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .text_color(glyph)
        .when(is_over, |mark| mark.opacity(FAINT))
        .child(network_mark(&network.mark, px(side), initial))
}

fn tile_group(at: usize) -> SharedString {
    format!("network-tile/{at}").into()
}

/// A tile's fill and its letter's ink.
fn inks(tile: &NetworkTile, ink: &Ink) -> (Hsla, Hsla) {
    match (tile.network.current(), tile.connecting) {
        (true, _) => (ink.ink, ink.bg),
        (false, true) => (ink.bg, ink.ink),
        (false, false) => (ink.surface, ink.ink),
    }
}

/// How high the mark is over its tile so long after its network was reached again; none once it stands.
fn hopped(since: Duration) -> Option<f32> {
    let mut into = since;
    for (lasts, high) in HOPS {
        if into < lasts {
            let way = into.as_secs_f32() / lasts.as_secs_f32();
            let falls = Curve::Accelerate.at((2. * way - 1.).abs(), lasts);
            return Some(high * (1. - falls));
        }
        into -= lasts;
    }
    None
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
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ink = &Ink::of(ducktape_host::theme::chosen(cx), drawn.dark);
        let hop = self.hop(window, cx);
        let tiles: Vec<AnyElement> = (drawn.tiles.iter().enumerate())
            .map(|(at, tile)| {
                let face = self.tile_face(at, &drawn, hop, ink, window, cx);
                let keys = (self.tiles.entry(tile.network.node().to_owned()))
                    .or_insert_with(|| cx.focus_handle().tab_stop(true))
                    .clone();
                self.network_tile(at, &drawn, face, keys, ink, window, cx)
            })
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
        let t = Tongue::of(cx);
        let tail: Vec<Stateful<Div>> = switcher_tail()
            .into_iter()
            .map(|action| self.tail_tile(action, ink, t).mx(px(GAP)))
            .collect();
        div()
            .id("network-rail")
            .control(Role::Toolbar, say!(t, networks))
            .aria_orientation(accesskit::Orientation::Vertical)
            .capture_key_down(|event: &KeyDownEvent, window, cx| {
                let down = match event.keystroke.key.as_str() {
                    "down" => true,
                    "up" => false,
                    _ => return,
                };
                let moves_it = MOVES
                    .into_iter()
                    .any(|(moves, _)| shortcuts::hears(moves, &event.keystroke, cx));
                if moves_it {
                    return;
                }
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
            .pb(px(GAP))
            .gap(px(GAP))
            .bg(ink.bg)
            .border_r_1()
            .border_color(ink.line)
            .child(
                div()
                    .id("network-rail/tiles")
                    .debug_selector(|| "network-rail/tiles".into())
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .shows_what_keys_reach()
                    .pt(px(GAP))
                    .flex()
                    .flex_col()
                    .gap(px(GAP))
                    .children(tiles)
                    .child(end),
            )
            .when(!tail.is_empty(), |rail| {
                rail.child(div().mx(px(GAP)).h(px(1.)).flex_shrink_0().bg(ink.line))
                    .children(tail)
            })
            .into_any_element()
    }

    fn hop(&mut self, window: &Window, cx: &App) -> f32 {
        let since = self
            .reached_again
            .map(|then| motion::now(cx).saturating_duration_since(then));
        let high = since.and_then(hopped);
        match high {
            Some(_) => window.request_animation_frame(),
            None => self.reached_again = None,
        }
        high.unwrap_or_default()
    }

    fn tile_face(
        &self,
        at: usize,
        drawn: &NetworksDrawn,
        hop: f32,
        ink: &Ink,
        window: &Window,
        cx: &App,
    ) -> AnyElement {
        let tile = &drawn.tiles[at];
        let network = &tile.network;
        let stepped = self.stepped_out.as_ref();
        if tile.awaits_the_mark || stepped.is_some_and(|stepped| stepped.left(network)) {
            return mark_place(px(TILE), ink.line).into_any_element();
        }
        if !network.current() {
            let bg = ink.bg;
            let initial = div()
                .bg(inks(tile, ink).0)
                .group_hover(tile_group(at), move |style| style.bg(bg))
                .child(letter_of(&network.name));
            let mark = network_mark(&network.mark, px(TILE), initial);
            return match &network.ended {
                Some(_) => div().opacity(FAINT).child(mark).into_any_element(),
                None => mark,
            };
        }
        let (its_network, its_ink) = (network.clone(), *ink);
        let mark = move || worn(&its_network, &its_ink).into_any_element();
        let mark = breathing(mark, tile.reached_for && drawn.motion, window, cx);
        (div().relative().top(px(-hop)))
            .child(mark)
            .child(self.landing.in_its_place())
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments, reason = "one tile and where it stands")]
    fn network_tile(
        &self,
        at: usize,
        drawn: &NetworksDrawn,
        face: AnyElement,
        keys: FocusHandle,
        ink: &Ink,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = Tongue::of(cx);
        let (tile, count) = (&drawn.tiles[at], drawn.tiles.len());
        let network = &tile.network;
        let current = network.current();
        let open = drawn.open == Some(at);
        let menu = Overlay::Menu(Popover::NetworkTile(at));
        let label = network.label();
        let node = network.node().to_owned();
        let unread = (!current)
            .then_some(tile.unread)
            .filter(|unread| *unread > 0);
        let stands = match (current, tile.connecting) {
            (true, _) => Some(say!(t, current_network)),
            (false, true) => Some(say!(t, connecting_in_text)),
            (false, false) => None,
        };
        let waits = unread.map(|count| say!(t, count_unread, count));
        let over = network.ended.as_ref().map(|_| say!(t, ended));
        let name = [Some(Words::as_is(label.clone())), stands, over, waits];
        let name = Words::joined(name.into_iter().flatten(), ", ");
        let beside = network.beside(t);
        let (fill, glyph) = inks(tile, ink);
        let group = tile_group(at);
        let switch = (network.offers(Surface::Switcher, false).into_iter().next())
            .map(|action| self.on_network(action));
        let about: Box<dyn Fn(&mut App)> = match &network.ended {
            Some(_) => Box::new(self.shows_the_end()),
            None => Box::new(self.about_network()),
        };
        let (toggle, toggle_by_key, toggle_as_asked) =
            (self.toggle(menu), self.toggle(menu), self.toggle(menu));
        let moves = self.moves(network, [at, count], t);
        let (moves_by_key, moves_as_asked) = (moves.clone(), moves);
        let mut offered = Vec::new();
        if at > 0 {
            offered.push((MOVES_UP, say!(t, move_up).to_string()));
        }
        if at + 1 < count {
            offered.push((MOVES_DOWN, say!(t, move_down).to_string()));
        }
        if !current {
            offered.push((OPENS_ITS_MENU, say!(t, open_its_menu).to_string()));
        }
        let told = keys.is_focused(window) && window.last_input_was_keyboard();
        let (windows, from) = (self.windows.clone(), self.session.clone());
        let (strong, outline) = (ink.strong, ink.ink);
        let dragged = DraggedTile {
            node: node.clone(),
            letter: letter_of(&network.name),
            picture: network.mark.clone(),
            fill,
            glyph,
        };
        let face = crate::a11y::keyboard(
            sans(500, BODY)
                .id(SharedString::from(format!("network-rail/{node}")))
                .control(Role::Button, name)
                .aria_description(beside.clone())
                .track_focus(&keys)
                .on_a11y_action(
                    AccessibleAction::CustomAction,
                    move |data, _, cx| match data {
                        Some(accesskit::ActionData::CustomAction(MOVES_UP)) => {
                            moves_as_asked(false, cx)
                        }
                        Some(accesskit::ActionData::CustomAction(MOVES_DOWN)) => {
                            moves_as_asked(true, cx)
                        }
                        Some(accesskit::ActionData::CustomAction(OPENS_ITS_MENU)) => {
                            toggle_as_asked(cx)
                        }
                        _ => {}
                    },
                )
                .on_key_down(move |event: &KeyDownEvent, _, cx| {
                    let mut moves = MOVES.into_iter();
                    let moves =
                        moves.find(|(moves, _)| shortcuts::hears(*moves, &event.keystroke, cx));
                    if let Some((_, down)) = moves {
                        cx.stop_propagation();
                        moves_by_key(down, cx);
                    }
                })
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
                    match &switch {
                        Some(switch) => switch(cx),
                        None if current => about(cx),
                        None => {}
                    }
                })
                .cursor_pointer()
                .when(!current, |face| {
                    face.group_hover(group.clone(), move |style| {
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
                .child(face),
            ink.ink,
        );
        let face = crate::a11y::Patch {
            custom_actions: offered,
            busy: tile.connecting,
            ..Default::default()
        }
        .on(face);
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
            crate::a11y::said_otherwise(sans(500, SECONDARY))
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
            crate::a11y::said_otherwise(div())
                .absolute()
                .left(px(NETWORK_RAIL + MARK))
                .top(px((TILE - TIP_HEIGHT) / 2.))
                .when(!told, |tip| {
                    tip.invisible()
                        .group_hover(group.clone(), |style| style.visible())
                })
                .flex()
                .flex_col()
                .px(px(10.))
                .py(px(5.))
                .bg(ink.bg)
                .border_1()
                .border_color(ink.line)
                .child(
                    sans(500, BODY)
                        .text_color(ink.ink)
                        .whitespace_nowrap()
                        .child(label),
                )
                .child(
                    mono(400, SECONDARY)
                        .text_color(ink.muted)
                        .whitespace_nowrap()
                        .child(beside),
                ),
        )
        .with_priority(crate::render::deferred::HOST_BAND + 1);
        let hangs = open.then(|| self.tile_menu(at, tile, ink, window, cx));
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
            .when(hangs.is_none(), |row| row.child(tip))
            .children(hangs)
            .into_any_element()
    }

    /// Moves `network` one place down its list, or up it, and says where it stands.
    fn moves(&self, network: &KnownNetwork, [at, count]: [usize; 2], t: Tongue) -> Moves {
        let (windows, from) = (self.windows.clone(), self.session.clone());
        let (node, label) = (network.node().to_owned(), network.label());
        std::rc::Rc::new(move |down, cx| {
            let to = match down {
                true => at + 1,
                false => at.wrapping_sub(1),
            };
            if to >= count {
                return;
            }
            let goes_before = to + usize::from(down);
            let action = NetworkAction::Move(node.clone(), goes_before);
            windows.update(cx, |windows, cx| windows.act(action, &from, cx));
            let place = to + 1;
            let said = say!(t, label_place_of_count, label, place, count);
            spoken::say(said, cx);
        })
    }

    fn tail_tile(&self, action: NetworkAction, ink: &Ink, t: Tongue) -> Stateful<Div> {
        let (id, name, glyph) = match &action {
            NetworkAction::Add => ("network-rail/add", say!(t, add_network_dots), "+"),
            _ => ("network-rail/manage", say!(t, manage_networks), "≡"),
        };
        let run = self.on_network(action);
        let surface = ink.surface;
        crate::a11y::keyboard(
            sans(500, BODY)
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
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = Tongue::of(cx);
        let separable = cfg!(not(target_arch = "wasm32"));
        let surface = ink.surface;
        let label = tile.network.label();
        let rows: Vec<Stateful<Div>> = (tile.network.offers(Surface::Rail, separable).into_iter())
            .filter_map(|action| {
                let (id, words) = match &action {
                    NetworkAction::Switch(_) => ("switch", say!(t, switch_to_label, label)),
                    NetworkAction::Apart(_) => ("apart", OpensIn::NewWindow.said(t)),
                    _ => return None,
                };
                let run = self.on_network(action);
                let overlays = self.overlays.clone();
                let row = sans(400, BODY)
                    .id(SharedString::from(format!("network-tile-menu/{id}")))
                    .control(Role::MenuItem, words.clone())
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
            say!(t, network),
            Hang::Beside,
            MENU,
            div().py(px(3.)).children(rows),
            ink,
            window,
            cx,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{hopped, letter_of, unread_shown};

    #[test]
    fn a_mark_whose_network_is_back_hops_twice_and_stands() {
        let high = |ms| hopped(std::time::Duration::from_millis(ms));
        assert_eq!((high(0), high(130)), (Some(0.), Some(6.)));
        assert!(high(260).unwrap() < 0.1 && high(340).unwrap() > 1.);
        assert_eq!(high(420), None);
    }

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
