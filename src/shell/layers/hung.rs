//! The card, backdrop and keyboard navigation of a menu. A window shares one focus handle among
//! its menus (`Chrome::menu`). `OverlayLayer` focuses it on open; `Chrome` closes the menu on blur.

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

pub(super) fn backdrop(
    id: &'static str,
    at: Point<Pixels>,
    close: impl Fn(&mut App) + 'static,
    window: &Window,
) -> AnyElement {
    let viewport = window.viewport_size();
    let cover = div()
        .id(SharedString::from(format!("{id}-backdrop")))
        .w((viewport.width - at.x).max(px(0.)))
        .h((viewport.height - at.y).max(px(0.)))
        .occlude()
        .on_click(move |_, _, cx| close(cx));
    deferred(anchored().position(at).child(cover))
        .with_priority(crate::render::deferred::HOST_BAND + 1)
        .into_any_element()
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
