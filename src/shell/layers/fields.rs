//! The native text fields the shell's layers type into, as an element over
//! a field's state (`bare`). Each field is made with the layer that draws
//! it and owns what is typed: every change goes out from its event
//! (`NativeInput::new`), a letter still being composed as any other, and
//! nothing is written into it at a draw. What
//! the model resets without typing (a password wiped as its step goes, the
//! address rewritten to the node reached) the layer writes into the field
//! from its observers; a field of something kept follows it by itself (`shows`).

use super::super::entities::{Derived, Reads};
use crate::a11y::Named as _;
use design::type_scale::Step;
use ducktape_host::letters::Lettered as _;
use ducktape_host::locale::Words;
use gpui_kit::component::input::{InputEvent, InputMode, InputState};
use gpui_kit::{
    App, AppContext as _, Context, Entity, Focusable as _, Hsla, IntoElement as _, Role,
    Styled as _, Subscription, TextAlign, Window,
};
use std::cell::Cell;
use std::rc::Rc;

pub(in crate::shell) struct NativeInput {
    pub(in crate::shell) state: Entity<InputState>,
    role: Role,
    _events: Subscription,
    _leaves: [Option<Subscription>; 2],
    _shows: Option<(Entity<Derived<String>>, Subscription)>,
}

pub(in crate::shell) struct TextField {
    pub(in crate::shell) label: Words,
    pub(in crate::shell) private: bool,
    pub(in crate::shell) hint: Option<Words>,
    pub(in crate::shell) error: Option<Words>,
    pub(in crate::shell) step: Step,
}

impl NativeInput {
    pub(in crate::shell) fn new<V: 'static>(
        placeholder: Words,
        masked: bool,
        on_change: impl Fn(&mut V, String, &mut Context<V>) + 'static,
        on_enter: impl Fn(&mut V, &mut Context<V>) + 'static,
        window: &mut Window,
        cx: &mut Context<V>,
    ) -> Self {
        let state = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(placeholder)
                .masked(masked)
        });
        let events = cx.subscribe_in(&state, window, move |this, input, event, _, cx| {
            match event {
                InputEvent::PressEnter { .. } => on_enter(this, cx),
                InputEvent::Change => {
                    let text = input.read(cx).value().to_string();
                    on_change(this, text, cx);
                }
                _ => {}
            }
            cx.notify();
        });
        Self {
            state,
            role: match masked {
                true => Role::PasswordInput,
                false => Role::TextInput,
            },
            _events: events,
            _leaves: [None, None],
            _shows: None,
        }
    }

    /// The field says what is kept, now and as that moves from elsewhere, unless a person has the
    /// keys in it.
    pub(in crate::shell) fn shows<V: 'static>(
        self,
        kept: impl Fn(&Reads) -> String + 'static,
        window: &mut Window,
        cx: &mut Context<V>,
    ) -> Self {
        let kept = cx.new(|cx| Derived::new(kept, cx));
        self.set(kept.read(cx).get().clone(), window, cx);
        let state = self.state.clone();
        let follows = cx.observe_in(&kept, window, move |_, kept, window, cx| {
            let is_typed_in = state.read(cx).focus_handle(cx).is_focused(window);
            if !is_typed_in {
                let kept = kept.read(cx).get().clone();
                state.update(cx, |state, cx| state.set_value(kept, window, cx));
            }
        });
        Self {
            _shows: Some((kept, follows)),
            ..self
        }
    }

    /// What is done with what a person typed once the keys leave the field or its window goes, as a
    /// setting is kept without Enter.
    pub(in crate::shell) fn on_leave<V: 'static>(
        self,
        leave: fn(&mut V, &mut App),
        cx: &mut Context<V>,
    ) -> Self {
        let typed = Rc::new(Cell::new(false));
        let left = {
            let typed = typed.clone();
            move |this: &mut V, cx: &mut App| {
                if typed.take() {
                    leave(this, cx)
                }
            }
        };
        let gone = cx.on_release(left.clone());
        let leaves = cx.subscribe(&self.state, move |this, _, event, cx| match event {
            InputEvent::Change => typed.set(true),
            InputEvent::Blur => {
                left(this, cx);
                cx.notify()
            }
            _ => {}
        });
        Self {
            _leaves: [Some(leaves), Some(gone)],
            ..self
        }
    }

    pub(in crate::shell) fn wipe(&self, window: &mut Window, cx: &mut gpui_kit::App) {
        self.set(String::new(), window, cx);
    }

    pub(in crate::shell) fn set(&self, text: String, window: &mut Window, cx: &mut gpui_kit::App) {
        if *self.state.read(cx).value() != *text {
            self.state
                .update(cx, |state, cx| state.set_value(text, window, cx));
        }
    }

    pub(in crate::shell) fn hint(
        &self,
        placeholder: Words,
        window: &mut Window,
        cx: &mut gpui_kit::App,
    ) {
        self.state.update(cx, |state, cx| {
            state.set_placeholder(placeholder, window, cx)
        });
    }

    pub(in crate::shell) fn focus(&self, window: &mut Window, cx: &mut gpui_kit::App) {
        self.state.update(cx, |state, cx| state.focus(window, cx));
    }

    pub(in crate::shell) fn focused(&self, window: &Window, cx: &gpui_kit::App) -> bool {
        self.state.read(cx).focus_handle(cx).is_focused(window)
    }

    pub(in crate::shell) fn numeric(self) -> Self {
        Self {
            role: Role::SpinButton,
            ..self
        }
    }

    pub(in crate::shell) fn input(
        &self,
        key: &'static str,
        field: TextField,
        cx: &gpui_kit::App,
    ) -> gpui_kit::AnyElement {
        self.field(key, field, cx).into_any_element()
    }

    pub(in crate::shell) fn field(
        &self,
        key: &'static str,
        field: TextField,
        cx: &gpui_kit::App,
    ) -> crate::a11y::TextField<InputMode> {
        typed_in(key, &self.state, self.role, None, field, cx)
    }
}

pub(in crate::shell) fn typed_in(
    key: &'static str,
    state: &Entity<InputState>,
    role: Role,
    lit: Option<Hsla>,
    field: TextField,
    cx: &gpui_kit::App,
) -> crate::a11y::TextField<InputMode> {
    use gpui_kit::StatefulInteractiveElement as _;
    let TextField {
        label,
        private,
        hint,
        error,
        step,
    } = field;
    let masked = role == Role::PasswordInput;
    let native = || {
        inspected(
            state,
            Some(role),
            Some(label.clone().into()),
            masked || private,
            cx,
        )
    };
    let element =
        crate::a11y::inspected(bare(key, state, step, role, lit), native).aria_label(label);
    let element = match masked {
        true => element,
        false => element.aria_value(state.read(cx).value().to_string()),
    };
    let mut patch = crate::a11y::Patch::default().required();
    if private {
        patch = patch.class_name(crate::a11y::AX_PRIVATE);
    }
    if error.is_some() {
        patch = patch.invalid();
    }
    let element = match error.or(hint) {
        Some(told) => element.aria_description(told),
        None => element,
    };
    patch.on(element.role_named_by_id(role))
}

pub(in crate::shell) fn bare(
    key: &'static str,
    state: &Entity<InputState>,
    step: Step,
    role: Role,
    lit: Option<Hsla>,
) -> crate::a11y::TextField<InputMode> {
    use gpui_kit::component::input::{Input, InputContentType};
    let input = Input::new(state)
        .id(key)
        .appearance(false)
        .set_in(step.pointer())
        .line_height(gpui_kit::relative(1.4))
        .py_0()
        .px_0();
    let input = match lit {
        Some(lit) => input.text_color(lit),
        None => input,
    };
    let input = match role {
        Role::PasswordInput => input.content_type(InputContentType::Password),
        Role::SpinButton => input.text_align(TextAlign::Center),
        _ => input,
    };
    crate::a11y::text_field(
        gpui_kit::SharedString::from(format!("{key}/field")),
        state,
        input.role(gpui_kit::component::RoleOverride::Presentational),
    )
}

pub(in crate::shell) fn inspected(
    state: &Entity<InputState>,
    role: Option<gpui_kit::Role>,
    label: Option<gpui_kit::SharedString>,
    hidden: bool,
    cx: &gpui_kit::App,
) -> crate::a11y::Native {
    let set = state.clone();
    crate::a11y::Native {
        role,
        label,
        known_as: None,
        value: (!hidden).then(|| state.read(cx).value().to_string()),
        focus: Some(gpui_kit::Focusable::focus_handle(state.read(cx), cx)),
        private: false,
        set_value: Some(std::rc::Rc::new(
            move |value: String, window: &mut Window, cx: &mut gpui_kit::App| {
                set.update(cx, |state, cx| state.replace_all(value, window, cx))
            },
        )),
    }
}
