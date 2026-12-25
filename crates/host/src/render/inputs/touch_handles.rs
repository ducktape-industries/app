//! A held selection where the input engine owns touch editing (a touch browser): the kit draws a
//! one-line field's handles and none for a growing one, so a growing field's are drawn here. No edit
//! menu shows over either, and the kit's own is shut as it opens.
//! The handles' layer lies over the window only while a touch selection stands: a field with a layer
//! there is drawn with the whole window.

use super::*;
use gpui_base::{SelectionEdge, TouchHandle};
use gpui_kit::{Hitbox, TouchDragEvent, TouchPhase, deferred};

struct Handle {
    edge: SelectionEdge,
    caret: Bounds<Pixels>,
    hitbox: Hitbox,
}

pub(super) fn shut_the_kits_menu(engine: &Engine, cx: &mut App) {
    let open = engine!(engine, |state| state.read(cx).touch_selection())
        .is_some_and(|held| held.dragging().is_none() && held.is_menu_open());
    if open {
        engine!(engine, |state| state
            .update(cx, |state, cx| state.close_edit_menu(cx)));
    }
}

pub(super) fn layer(engine: &Engine, cx: &App) -> Option<AnyElement> {
    let Engine::Area(state) = engine else {
        return None;
    };
    state.read(cx).touch_selection()?;
    let (laid, painted) = (state.clone(), state.clone());
    let handles = canvas(
        move |_, window, cx| lay_out_handles(&laid, window, cx),
        move |_, handles, window, cx| {
            paint_handles(&handles, window, cx);
            follow_drags(&handles, &painted, window);
        },
    )
    .absolute()
    .size_0();
    Some(
        deferred(handles)
            .with_priority(gpui_base::POPUP_PRIORITY)
            .into_any_element(),
    )
}

fn lay_out_handles(
    state: &Entity<TextareaState>,
    window: &mut Window,
    cx: &mut App,
) -> Vec<Handle> {
    let Some(held) = state.read(cx).touch_selection() else {
        return Vec::new();
    };
    if held.is_empty() {
        return Vec::new();
    }
    let on_screen = Bounds::new(Point::default(), window.viewport_size());
    [SelectionEdge::Start, SelectionEdge::End]
        .into_iter()
        .filter(|edge| held.is_edge_visible(*edge))
        .map(|edge| (edge, held.edge(edge)))
        .filter(|(_, caret)| on_screen.contains(&caret.origin))
        .map(|(edge, caret)| Handle {
            edge,
            caret,
            hitbox: window.insert_hitbox(
                TouchHandle::hit_bounds(edge, caret),
                HitboxBehavior::BlockMouse,
            ),
        })
        .collect()
}

fn paint_handles(handles: &[Handle], window: &mut Window, cx: &mut App) {
    let color = gpui_kit::component::ActiveTheme::theme(cx)
        .selection
        .alpha(1.);
    for handle in handles {
        TouchHandle::paint(handle.edge, handle.caret, color, window);
    }
}

fn follow_drags(handles: &[Handle], state: &Entity<TextareaState>, window: &mut Window) {
    for handle in handles {
        let (hitbox, edge, grabbed) = (handle.hitbox.clone(), handle.edge, state.clone());
        window.on_mouse_event(move |event: &TouchDragEvent, phase, window, cx| {
            let begins = phase.bubble()
                && event.phase == TouchPhase::Started
                && !window.default_prevented()
                && hitbox.is_hovered(window);
            if !begins {
                return;
            }
            window.prevent_default();
            cx.stop_propagation();
            grabbed.update(cx, |state, cx| {
                state.begin_edge_drag(edge, event.position, cx)
            });
        });
        let (hitbox, edge, grabbed) = (handle.hitbox.clone(), handle.edge, state.clone());
        window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
            let begins =
                phase.bubble() && event.button == MouseButton::Left && hitbox.is_hovered(window);
            if !begins {
                return;
            }
            cx.stop_propagation();
            grabbed.update(cx, |state, cx| {
                state.begin_edge_drag(edge, event.position, cx)
            });
        });
    }
    let dragging = {
        let state = state.clone();
        move |cx: &App| {
            state
                .read(cx)
                .touch_selection()
                .and_then(|held| held.dragging())
                .is_some()
        }
    };
    let (dragged, moved) = (state.clone(), dragging.clone());
    window.on_mouse_event(move |event: &TouchDragEvent, phase, _, cx| {
        let follows = phase.bubble() && event.phase != TouchPhase::Started && moved(cx);
        if !follows {
            return;
        }
        cx.stop_propagation();
        dragged.update(cx, |state, cx| match event.phase {
            TouchPhase::Moved => state.update_edge_drag(event.position, cx),
            _ => state.end_edge_drag(cx),
        });
    });
    let (dragged, moved) = (state.clone(), dragging.clone());
    window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
        let follows =
            phase.bubble() && event.pressed_button == Some(MouseButton::Left) && moved(cx);
        if !follows {
            return;
        }
        dragged.update(cx, |state, cx| state.update_edge_drag(event.position, cx));
    });
    let dragged = state.clone();
    window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
        let lets_go = phase.bubble() && event.button == MouseButton::Left && dragging(cx);
        if !lets_go {
            return;
        }
        dragged.update(cx, |state, cx| state.end_edge_drag(cx));
    });
}
