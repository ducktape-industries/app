//! What a menu hangs by, whichever layer draws its button: its card, the corner it hangs from, which holds
//! its keys, and how the arrows and Tab go through its rows. A window has one handle for its menus' keys
//! (`Chrome::menu`): `OverlayLayer` puts them in it as one opens, and `Chrome` closes the one they leave.

use super::super::ink::Ink;
use super::super::keys;
use crate::a11y::Control as _;
use ducktape_host::locale::Words;
use gpui_kit::*;

pub(super) const EDGE: f32 = 1.;
pub(super) const MARGIN: f32 = 8.;

pub(super) fn card(
    id: &'static str,
    role: Role,
    name: Words,
    width: f32,
    body: impl IntoElement,
    ink: &Ink,
    window: &Window,
) -> Stateful<Div> {
    let room = f32::from(window.viewport_size().width) - 2. * MARGIN;
    div()
        .id(id)
        .debug_selector(move || id.to_owned())
        .control(role, name)
        .occlude()
        .flex()
        .flex_col()
        .bg(ink.bg)
        .text_color(ink.ink)
        .border(px(EDGE))
        .border_color(ink.line)
        .shadow_lg()
        .w(px(width.min(room.max(0.))))
        .child(body)
}

/// `arrows` hears a key before the row that holds the keys, and `tabbed` that Tab went on.
pub(super) fn corner(
    menu: &FocusHandle,
    arrows: impl Fn(&KeyDownEvent, &mut Window, &mut App) + 'static,
    tabbed: impl Fn(&mut Window, &mut App) + Clone + 'static,
) -> Div {
    let tabbed_back = tabbed.clone();
    div()
        .absolute()
        .size_0()
        .track_focus(menu)
        .capture_key_down(arrows)
        .key_context(keys::MENU)
        .on_action(move |_: &keys::MenuTab, window, cx| {
            step(true, window, cx);
            tabbed(window, cx);
        })
        .on_action(move |_: &keys::MenuTabBack, window, cx| {
            step(false, window, cx);
            tabbed_back(window, cx);
        })
}

/// Whether an arrow that goes through a menu goes down it.
pub(super) fn arrow(event: &KeyDownEvent) -> Option<bool> {
    match event.keystroke.key.as_str() {
        "down" => Some(true),
        "up" => Some(false),
        _ => None,
    }
}

/// The keys to the next control of the menu `held` holds, or the one before, and never out of it.
pub(super) fn walk(held: &FocusHandle, down: bool, window: &mut Window, cx: &mut App) {
    cx.stop_propagation();
    let had = window.focused(cx);
    step(down, window, cx);
    let stays_in = held.contains_focused(window, cx);
    if let Some(had) = had.filter(|_| !stays_in) {
        had.focus(window, cx);
    }
}

fn step(down: bool, window: &mut Window, cx: &mut App) {
    match down {
        true => window.focus_next(cx),
        false => window.focus_prev(cx),
    }
}

pub(super) fn hang(corner: Div, anchor: Anchor, card: impl IntoElement) -> AnyElement {
    let placed = anchored()
        .anchor(anchor)
        .snap_to_window_with_margin(px(MARGIN))
        .child(card);
    deferred(corner.child(placed))
        .with_priority(crate::render::deferred::HOST_BAND + 2)
        .into_any_element()
}
