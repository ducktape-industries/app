//! The title bar of a window whose top the app draws itself (`OsFacts::draws_the_title_bar`). The system leaves that
//! strip to the app whole, so what moves the window is said here alone: a press on the strip that nothing drawn there
//! takes, as it strays. What takes a press for its own says so with `prevent_default`, or has it in the window's hand.
use super::theme;
use crate::render::pointer;
use gpui_kit::*;
use std::cell::Cell;
use std::rc::Rc;

#[derive(Clone, Default)]
pub(super) struct TitleBar {
    pressed_at: Rc<Cell<Option<Point<Pixels>>>>,
}

impl TitleBar {
    /// Stands before all else its window draws, so that it hears of a press after everything has.
    pub(super) fn moves_the_window(
        &self,
        tall: f32,
        pressed_twice: fn(&Window),
    ) -> impl IntoElement + use<> {
        let pressed_at = self.pressed_at.clone();
        let hears = move |_: Bounds<Pixels>, (): (), window: &mut Window, _: &mut App| {
            if theme::traffic_lights(window).is_none() {
                return;
            }
            let held_at = pressed_at.clone();
            window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                pressed_at.set(None);
                let is_taken = window.default_prevented() | pointer::has_the_press(window, cx);
                let is_on_the_strip = event.position.y < px(tall);
                let is_the_windows = (phase == DispatchPhase::Bubble)
                    & (event.button == MouseButton::Left)
                    & is_on_the_strip
                    & !is_taken;
                match event.click_count {
                    _ if !is_the_windows => {}
                    2 => pressed_twice(window),
                    _ => pressed_at.set(Some(event.position)),
                }
            });
            window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, _| {
                let Some(from) = held_at.get().filter(|_| phase == DispatchPhase::Capture) else {
                    return;
                };
                let is_down = event.pressed_button == Some(MouseButton::Left);
                let is_still_a_press = is_down & !pointer::strays(from, event.position);
                if is_still_a_press {
                    return;
                }
                held_at.set(None);
                if is_down {
                    window.start_window_move();
                }
            });
        };
        canvas(|_, _, _| (), hears).absolute().size_0()
    }
}
