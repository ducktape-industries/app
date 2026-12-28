//! What the app draws of Spotlight's Ask: the Search | Ask switch, the line under the field that says
//! whom the question goes to, and the footer. Whom else a person can ask and where their question
//! stands is laid out by the view (`SpotlightView`). That line is never the view's: a view a
//! network serves could name one agent there while the question goes to another.

use super::super::super::super::ink::*;
use super::{Cap, OverlayLayer, footer};
use crate::a11y::Control as _;
use crate::shell::entities::{AskDrawn, Asking, Spotlight, SpotlightMode, SpotlightState};
use ducktape_host::locale::{Tongue, Words};
use gpui_kit::component::input::InputState;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

/// Turns Spotlight to `to`, and says so: the keys stay in the field, whose words alone change.
pub(super) fn to_mode(to: SpotlightMode, spotlight: &Entity<Spotlight>, cx: &mut App) {
    spotlight.update(cx, |spotlight, cx| spotlight.set_mode(to, cx));
    crate::shell::spoken::say(mode_said(to, Tongue::of(cx)), cx);
}

fn mode_said(mode: SpotlightMode, t: Tongue) -> Words {
    match mode {
        SpotlightMode::Search => t.says("Search mode", "검색 모드"),
        SpotlightMode::Ask => t.says("Ask mode", "묻기 모드"),
    }
}

/// The agent an ask goes to, as the chip's name and the field's description say it.
pub(super) fn sends_to(ask: &AskDrawn, t: Tongue) -> Words {
    let words = ask.chip(t);
    t.says(format!("Agent: {words}"), format!("에이전트: {words}"))
}

/// The Search | Ask switch beside the field.
pub(super) fn mode_switch(
    ink: &Ink,
    mode: SpotlightMode,
    tab_switches: bool,
    spotlight: &Entity<Spotlight>,
    input: &Entity<InputState>,
    t: Tongue,
) -> Stateful<Div> {
    let side = |id: &'static str, name: Words, to: SpotlightMode| {
        let on = mode == to;
        let (spotlight, input) = (spotlight.clone(), input.clone());
        let drawn = sans(
            if on { 500 } else { 400 },
            design::type_scale::SECONDARY as f32,
        )
        .h(px(design::height::AVATAR as f32 - 2.))
        .px(px(design::spacing::MD as f32))
        .flex()
        .items_center()
        .when(on, |side| side.bg(ink.raised).text_color(ink.ink))
        .when(!on, |side| side.text_color(ink.muted))
        .child(name);
        let side = div()
            .id(id)
            .control(Role::Button, mode_said(to, t))
            .aria_toggled(on.into())
            .h(px(design::height::HIT as f32))
            .flex()
            .items_center()
            .cursor_pointer()
            .child(drawn)
            .on_click(move |_, window, cx| {
                to_mode(to, &spotlight, cx);
                input.update(cx, |field, cx| field.focus(window, cx));
            });
        match tab_switches {
            true => side,
            false => crate::a11y::keyboard(side, ink.ring(false)),
        }
    };
    div()
        .id("spotlight/mode")
        .control(Role::Group, t.says("Mode", "모드"))
        .when(tab_switches, |switch| {
            switch.aria_keyshortcuts(Cap::Tab.said())
        })
        .flex_none()
        .h(px(design::height::AVATAR as f32))
        .flex()
        .items_center()
        .border_1()
        .border_color(ink.line)
        .child(side(
            "spotlight/search-mode",
            t.says("Search", "검색"),
            SpotlightMode::Search,
        ))
        .child(side(
            "spotlight/ask-mode",
            t.says("Ask", "묻기"),
            SpotlightMode::Ask,
        ))
}

/// What stands in front of an agent's row.
pub(super) fn letter(name: &str) -> SharedString {
    let first = name.chars().next().into_iter();
    first
        .flat_map(char::to_uppercase)
        .collect::<String>()
        .into()
}

/// Ask's footer: the network of the agent asked, or of the one picked while the person chooses.
pub(super) fn foot(
    ask: &AskDrawn,
    picked_on: Option<(String, bool)>,
    choosing: bool,
    tab_switches: bool,
    ink: &Ink,
    t: Tongue,
) -> Div {
    if choosing {
        let verbs = vec![
            (t.says("Choose", "고르기"), vec![Cap::Enter]),
            (t.says("Close", "닫기"), vec![Cap::Escape]),
        ];
        return footer(ink, picked_on, verbs);
    }
    let sends = match ask.agent() {
        Some(_) => t.says("Ask", "묻기"),
        None => t.says("Choose agent", "에이전트 선택"),
    };
    let mut verbs = vec![(sends, vec![Cap::Enter])];
    if tab_switches {
        verbs.push((t.says("Search", "검색"), vec![Cap::Tab]));
    }
    let on = ask.network();
    footer(ink, Some((on.label.clone(), on.connected)), verbs)
}

impl OverlayLayer {
    /// Whom the question goes to, under the field, and the way to another.
    pub(super) fn answers(
        &self,
        ask: &AskDrawn,
        choosing: bool,
        ink: &Ink,
        t: Tongue,
    ) -> Stateful<Div> {
        div()
            .id("spotlight/answers")
            .control(Role::Group, t.says("Who answers", "답하는 에이전트"))
            .aria_keyshortcuts("Down")
            .flex()
            .flex_none()
            .px(px(design::spacing::BLOCK as f32))
            .py(px(design::spacing::SM as f32))
            .child(chip(ink, ask, choosing, &self.spotlight, &self.field, t))
    }

    /// ↵ in Ask: picks an agent while the person chooses one, sends to the chip's agent, or shows
    /// the agents when the chip's network has none.
    pub(in crate::shell::layers::overlays) fn submit_ask(
        &mut self,
        state: &SpotlightState,
        cx: &mut Context<Self>,
    ) {
        let Some(ask) = self.drawn.read(cx).get().ask.clone() else {
            return;
        };
        let sending = matches!(state.asking, Asking::Sending { .. });
        if sending {
            return;
        }
        if state.choosing {
            return self.enter(false, cx);
        }
        match ask.agent() {
            Some((chain, agent)) => {
                let text = state.query.clone();
                (self.app.windows.clone())
                    .update(cx, |windows, cx| windows.ask(chain, agent, text, cx));
            }
            None => {
                (self.spotlight.clone()).update(cx, |spotlight, cx| spotlight.choose(true, cx));
            }
        }
    }
}

fn chip(
    ink: &Ink,
    ask: &AskDrawn,
    choosing: bool,
    spotlight: &Entity<Spotlight>,
    input: &Entity<InputState>,
    t: Tongue,
) -> Stateful<Div> {
    let words = ask.chip(t);
    let (spotlight, input) = (spotlight.clone(), input.clone());
    crate::a11y::Patch::default()
        .has_popup(accesskit::HasPopup::Listbox)
        .on(sans(500, design::type_scale::SECONDARY as f32).id("spotlight/agent"))
        .control(Role::Button, sends_to(ask, t))
        .aria_expanded(choosing)
        .flex()
        .items_center()
        .gap(px(design::spacing::XS as f32))
        .h(px(design::height::CONTROL as f32))
        .px(px(design::spacing::MD as f32))
        .bg(ink.raised)
        .text_color(ink.ink)
        .cursor_pointer()
        .child("\u{2726}")
        .child(words)
        .child(
            sans(400, design::type_scale::CAPTION as f32)
                .text_color(ink.muted)
                .child("\u{25be}"),
        )
        .on_click(move |_, window, cx| {
            spotlight.update(cx, |spotlight, cx| spotlight.choose(!choosing, cx));
            input.update(cx, |field, cx| field.focus(window, cx));
        })
}
