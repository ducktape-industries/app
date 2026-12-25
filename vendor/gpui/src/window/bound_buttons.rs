//! A mouse's side button is a stroke of the key table, as a key is, under the name [`MouseButton::stroke`]
//! gives it. A press a binding takes is that binding's alone: no mouse listener hears it, its release, or
//! that it is down while the mouse moves.

use super::Window;
use crate::{
    App, Keystroke, MouseButton, MouseDownEvent, MouseMoveEvent, NavigationDirection, PlatformInput,
};

impl MouseButton {
    /// The name a key table binds this button by, `None` for one that acts on what it points at.
    pub fn stroke(&self) -> Option<&'static str> {
        match self {
            Self::Left | Self::Right | Self::Middle => None,
            Self::Navigate(NavigationDirection::Back) => Some("mouseback"),
            Self::Navigate(NavigationDirection::Forward) => Some("mouseforward"),
        }
    }
}

impl Window {
    /// Gives a side button's press to the binding that has it, and says whether `event` ends there.
    pub(super) fn is_taken_by_a_binding(
        &mut self,
        event: &mut PlatformInput,
        cx: &mut App,
    ) -> bool {
        match event {
            PlatformInput::MouseDown(press) => self.gives_a_binding(press, cx),
            PlatformInput::MouseUp(release) => self.lets_go(release.button),
            PlatformInput::MouseMove(moved) => {
                self.hides_the_taken(moved);
                false
            }
            _ => false,
        }
    }

    fn gives_a_binding(&mut self, press: &MouseDownEvent, cx: &mut App) -> bool {
        self.lets_go(press.button);
        let Some(name) = press.button.stroke() else {
            return false;
        };
        if self.invalidator.is_dirty() {
            self.draw(cx).clear(cx);
        }
        let stroke = Keystroke {
            modifiers: press.modifiers,
            key: name.to_owned(),
            key_char: None,
        };
        let focused = self.focus_node_id_in_rendered_frame(self.focus);
        let tree = &self.rendered_frame.dispatch_tree;
        let (bindings, ..) = tree.bindings_for_input(&[stroke], &tree.dispatch_path(focused));
        let is_taken = bindings.iter().any(|binding| {
            self.dispatch_action_on_node(focused, binding.action.as_ref(), cx);
            !cx.propagate_event
        });
        if is_taken {
            self.taken_buttons.push(press.button);
        }
        is_taken
    }

    fn lets_go(&mut self, button: MouseButton) -> bool {
        let taken = self.taken_buttons.len();
        self.taken_buttons.retain(|held| *held != button);
        self.taken_buttons.len() < taken
    }

    fn hides_the_taken(&self, moved: &mut MouseMoveEvent) {
        let is_taken = |button: &MouseButton| self.taken_buttons.contains(button);
        moved.pressed_button = moved.pressed_button.filter(|button| !is_taken(button));
    }
}
