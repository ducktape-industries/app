//! The software keyboard: one for the whole app, up for the field that raised it last. Every field raises it and
//! lets it go here, a view's and the shell's own alike, so none takes down what another has just raised. After a
//! finger's press or a key the window takes it down itself, once the answer left the keys elsewhere
//! (`Window::still_types`).

use crate::contract::{Keyboard, SoftKeyboard, os};
use gpui_kit::{App, EntityId, Window};
use std::cell::Cell;

thread_local! {
    static UP_FOR: Cell<Option<EntityId>> = const { Cell::new(None) };
}

pub fn raise(field: EntityId, keys: Keyboard, window: &Window) {
    UP_FOR.set(Some(field));
    os().soft_keyboard(window, SoftKeyboard::Show(keys));
}

/// `field` gave up the keys: the keyboard goes down unless what took them raises it.
pub fn let_go(field: EntityId, window: &mut Window, cx: &mut App) {
    window.defer(cx, move |window, _| {
        let is_still_its = UP_FOR.get() == Some(field);
        if is_still_its & !window.still_types() {
            lower(window);
        }
    });
}

pub fn lower(window: &Window) {
    UP_FOR.set(None);
    os().soft_keyboard(window, SoftKeyboard::Hide);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contract::testing::soft_keyboard_asked_for_test;
    use gpui_kit::{AppContext as _, TestAppContext};

    #[gpui_kit::test]
    fn the_keyboard_goes_down_only_for_the_field_it_is_up_for(cx: &mut TestAppContext) {
        let [a, b] = [cx.new(|_| ()), cx.new(|_| ())].map(|field| field.entity_id());
        let cx = cx.add_empty_window();
        cx.update(|window, cx| {
            raise(a, Keyboard::default(), window);
            let_go(a, window, cx);
        });
        assert_eq!(soft_keyboard_asked_for_test(), ["show", "hide"]);
        cx.update(|window, cx| {
            raise(a, Keyboard::default(), window);
            let_go(a, window, cx);
            raise(b, Keyboard::default(), window);
        });
        assert_eq!(soft_keyboard_asked_for_test(), ["show", "show"]);
        cx.update(|window, cx| {
            let_go(b, window, cx);
            lower(window);
        });
        assert_eq!(soft_keyboard_asked_for_test(), ["hide"]);
    }
}
