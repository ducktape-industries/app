//! A text field of the phone's shell: its words over the box, the box, and what stands under it. The
//! whole of it is one node, so a screen reader hears its name, what is typed in it, and why what is
//! typed is refused, and no word around a field is said apart from it.

use super::look::{self, Palette};
use ducktape_host::a11y::{self, Control as _, Patch};
use ducktape_host::contract::Keyboard;
use ducktape_host::letters::Lettered as _;
use ducktape_host::locale::Words;
use ducktape_host::soft_keyboard;
use gpui_kit::accesskit::Live;
use gpui_kit::component::RoleOverride;
use gpui_kit::component::input::{Input, InputMode, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AccessibleAction, App, Div, Entity, Focusable as _, FontWeight, InteractiveElement as _,
    ParentElement as _, Role, SharedString, Stateful, StatefulInteractiveElement as _, Styled as _,
    Window, div, px,
};

pub struct Field<'a> {
    pub input: &'a Entity<InputState>,
    /// The keyboard a tap on it brings up.
    pub keys: Keyboard,
    pub id: &'static str,
    pub label: Words,
    /// What it shows while it is empty.
    pub placeholder: Option<Words>,
    pub mono: bool,
    pub focused: bool,
    /// Whether its form refuses it empty.
    pub required: bool,
    /// Whether it holds a secret: the app's test door masks it.
    pub private: bool,
    pub under: Under,
}

/// What a field says beside its name.
pub enum Under {
    Nothing,
    Hint(Words),
    /// Why what is typed was refused, under the field.
    Refused(Words),
    /// Why what is typed was refused, which the page draws itself.
    RefusedOnThePage(Words),
}

impl Under {
    fn said(&self) -> Option<&Words> {
        match self {
            Self::Nothing => None,
            Self::Hint(said) | Self::Refused(said) => Some(said),
            Self::RefusedOnThePage(said) => Some(said),
        }
    }

    fn refuses(&self) -> bool {
        match self {
            Self::Nothing | Self::Hint(_) => false,
            Self::Refused(_) => true,
            Self::RefusedOnThePage(_) => true,
        }
    }
}

/// The keys go to `input`, and the keyboard comes up again where they are there already.
fn taken(input: &Entity<InputState>, keys: Keyboard, window: &mut Window, cx: &mut App) {
    match input.read(cx).focus_handle(cx).is_focused(window) {
        true => soft_keyboard::raise(input.entity_id(), keys, window),
        false => input.update(cx, |input, cx| input.focus(window, cx)),
    }
}

impl Field<'_> {
    /// The field with its words over it.
    pub fn drawn(self, palette: Palette, cx: &App) -> a11y::TextField<InputMode> {
        let label = palette
            .text(look::SECONDARY, FontWeight::NORMAL, palette.muted())
            .mb(px(look::gap::XS))
            .child(self.label.clone());
        let id = self.id;
        let caption = |ink| {
            palette
                .text(look::SECONDARY, FontWeight::NORMAL, ink)
                .mt(px(look::gap::XS))
        };
        let under = match &self.under {
            Under::Hint(said) => Some(caption(palette.muted()).child(said.clone())),
            Under::Refused(said) => {
                let alert = div()
                    .id(SharedString::from(format!("{id}/problem")))
                    .debug_selector(move || format!("{id}/problem"));
                let alert = a11y::live(alert, Role::Alert, Live::Assertive, said.clone());
                Some(caption(palette.danger()).child(alert.child(said.clone())))
            }
            Under::Nothing => None,
            Under::RefusedOnThePage(_) => None,
        };
        let boxed = self.boxed(palette);
        let whole = div().flex().flex_col().child(label).child(boxed);
        self.spoken(whole.children(under), cx)
    }

    #[cfg_attr(
        not(target_arch = "wasm32"),
        expect(
            clippy::disallowed_methods,
            reason = "a field is typed in: a press puts its caret, as in a view's field"
        )
    )]
    fn tapped(&self) -> Stateful<Div> {
        let (id, keys, input) = (self.id, self.keys, self.input.clone());
        div()
            .id(SharedString::from(format!("{id}/box")))
            .debug_selector(move || id.to_owned())
            .flex()
            .items_center()
            .on_click(move |_, window, cx| taken(&input, keys, window, cx))
    }

    fn typed(&self, palette: Palette) -> Input {
        let (face, role) = match self.mono {
            true => (ducktape_host::fonts::FAMILY_MONO, look::SECONDARY),
            false => (ducktape_host::fonts::FAMILY_UI, look::BODY),
        };
        Input::new(self.input)
            .appearance(false)
            .font_family(face)
            .set_in(palette.letters().of(role))
            .py_0()
            .px_0()
            .role(RoleOverride::Presentational)
    }

    /// The box alone, which a tap puts the keys in. What holds it says it ([`Self::spoken`]).
    pub fn boxed(&self, palette: Palette) -> Stateful<Div> {
        let (edge, thick) = palette.field_edge(self.under.refuses(), self.focused);
        self.tapped()
            .min_h(px(look::CONTROL))
            .px(px(look::gap::LG - (thick - 1.)))
            .border(px(thick))
            .border_color(edge)
            .bg(palette.background())
            .child(self.typed(palette))
    }

    pub fn ruled(&self, number: Div, palette: Palette) -> Stateful<Div> {
        let refused = self.under.refuses();
        let (edge, thick) = palette.field_edge(refused, self.focused);
        let typed = match refused {
            true => self.typed(palette).text_color(edge),
            false => self.typed(palette),
        };
        let marked = (refused | self.focused).then(|| {
            div()
                .absolute()
                .inset_0()
                .border(px(thick))
                .border_color(edge)
        });
        self.tapped()
            .relative()
            .min_h(px(look::HIT))
            .px(px(look::gap::LG))
            .bg(palette.background())
            .child(number)
            .child(div().flex_1().min_w_0().child(typed))
            .children(marked)
    }

    /// `drawn`, which holds the field's box, as the field's one node.
    pub fn spoken(self, drawn: Div, cx: &App) -> a11y::TextField<InputMode> {
        let (tapped, keys) = (self.input.clone(), self.keys);
        let node = a11y::text_field(self.id, self.input, drawn);
        let said = self.under.said().cloned().map(SharedString::from);
        let patch = Patch {
            required: self.required,
            class_name: self.private.then_some(a11y::AX_PRIVATE),
            ..Patch::default()
        };
        let patch = match self.under.refuses() {
            true => patch.invalid(),
            false => patch,
        };
        patch.on(node
            .control(Role::TextInput, self.label)
            .aria_value(self.input.read(cx).value().to_string())
            .when_some(self.placeholder, |node, words| {
                node.aria_placeholder(SharedString::from(words))
            })
            .when_some(said, |node, said| node.aria_description(said))
            .on_a11y_action(AccessibleAction::Click, move |_, window, cx| {
                taken(&tapped, keys, window, cx)
            }))
    }
}
