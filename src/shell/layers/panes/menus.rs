//! The two menus of a pane's strip: every window the pane can turn to, and what else is done with the one it
//! shows (`PaneAction::listed`). Text size steps leave the menu open for the next press.

use super::super::super::entities::{Overlay, Popover, StripDrawn};
use super::super::super::ink::{BODY, Copies, Ink, SECONDARY, sans};
use super::super::super::{PaneMessage, WindowKind};
use super::super::hung;
use super::tabs::{chord_of, drawn_icon, icon};
use super::{PaneAction, Strip};
use crate::a11y::Control as _;
use ducktape_host::locale::{Tongue, Words};
use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

const WIDTH: f32 = 292.;
const ROW: f32 = 32.;

/// One choice in the list of tabs or the window menu.
struct Row {
    menu: Popover,
    known_as: String,
    icon: Option<Icon>,
    words: Words,
    name: Words,
    chord: Option<String>,
    picked: Option<bool>,
    is_off: bool,
    is_a_step: bool,
}

pub(super) fn opener(button: Stateful<Div>, hung: Vec<AnyElement>, ink: &Ink) -> AnyElement {
    let is_open = !hung.is_empty();
    let button = button
        .aria_expanded(is_open)
        .when(is_open, |button| button.bg(ink.surface).text_color(ink.ink));
    let button = crate::a11y::Patch::default()
        .has_popup(accesskit::HasPopup::Menu)
        .on(button);
    div()
        .relative()
        .flex_shrink_0()
        .child(button)
        .children(hung)
        .into_any_element()
}

impl Strip {
    pub(super) fn toggle(&self, menu: Popover, cx: &mut App) {
        self.overlays
            .update(cx, |overlays, cx| overlays.toggle(Overlay::Menu(menu), cx));
    }

    pub(super) fn more(
        &self,
        shown: &StripDrawn,
        copies: Option<&Copies>,
        ink: &Ink,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let menu = Popover::Window(shown.instance);
        let says_it_copied = copies.filter(|_| shown.on_desk);
        let button = self.pane_button(PaneAction::More, says_it_copied, ink, cx);
        let rows = (shown.open == Some(menu)).then(|| {
            let actions = PaneAction::listed(shown).into_iter();
            let rows = actions.map(|action| self.action(shown, action, copies, ink, cx));
            let rows = rows.collect();
            self.hung(menu, rows, ink, window, cx)
        });
        opener(button, rows.unwrap_or_default(), ink)
    }

    fn action(
        &self,
        shown: &StripDrawn,
        action: PaneAction,
        copies: Option<&Copies>,
        ink: &Ink,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (id, words, glyph) = action.parts(&shown.label, shown.content, Tongue::of(cx));
        let row = Row {
            menu: Popover::Window(shown.instance),
            known_as: format!("pane/{}/{id}", shown.index),
            icon: Some(Icon::new(glyph)),
            name: words.clone(),
            words,
            chord: action.chord(cx).filter(|_| shown.focused),
            picked: None,
            is_off: action.is_off(shown),
            is_a_step: action.is_a_step(),
        };
        let copies = copies.cloned();
        self.row(row, ink, cx, move |strip, window, cx| {
            strip.act(action, copies.as_ref(), window, cx)
        })
    }

    pub(super) fn listed(
        &self,
        shown: &StripDrawn,
        nth: usize,
        ink: &Ink,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let tab = &shown.tabs[nth];
        let (other, menu) = (tab.index, Popover::Tabs(shown.instance));
        let row = Row {
            menu,
            known_as: format!("{}/{other}", menu.id()),
            icon: icon(tab),
            words: tab.said(),
            name: tab.name(),
            chord: chord_of(shown, nth, cx),
            picked: Some(other == shown.index),
            is_off: false,
            is_a_step: false,
        };
        self.row(row, ink, cx, move |strip, window, cx| {
            strip.pane_message(PaneMessage::Focus(other), window, cx)
        })
    }

    fn row(
        &self,
        row: Row,
        ink: &Ink,
        cx: &mut Context<Self>,
        run: impl Fn(&Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> AnyElement {
        let is_picked = row.picked == Some(true);
        let role = match row.picked {
            Some(_) => Role::MenuItemRadio,
            None => Role::MenuItem,
        };
        let (weight, tone) = match is_picked {
            true => (500, ink.ink),
            false => (400, ink.muted),
        };
        let (surface, menu) = (ink.surface, Overlay::Menu(row.menu));
        let drawn = sans(weight, BODY)
            .id(SharedString::from(row.known_as.clone()))
            .control_known_as(row.known_as.into(), role, row.name)
            .when_some(row.picked, |drawn, picked| {
                drawn.aria_toggled(picked.into())
            })
            .when_some(row.chord.clone(), |drawn, chord| {
                drawn.aria_keyshortcuts(chord)
            })
            .h(px(ROW))
            .px(px(8.))
            .flex()
            .items_center()
            .gap(px(8.))
            .when(row.is_off, |drawn| drawn.opacity(0.3))
            .when(!row.is_off, |drawn| {
                let press = cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    if !row.is_a_step {
                        this.overlays
                            .update(cx, |overlays, cx| overlays.close(menu, cx));
                    }
                    run(this, window, cx);
                });
                drawn
                    .cursor_pointer()
                    .hover(move |drawn| drawn.bg(surface))
                    .on_click(press)
            })
            .children((row.icon).map(|icon| drawn_icon(icon).text_color(tone)))
            .child(div().flex_1().min_w_0().truncate().child(row.words))
            .children(is_picked.then(|| Icon::new(IconName::Check).size(px(15.))))
            .children(row.chord.map(|chord| {
                crate::a11y::said_otherwise(sans(400, SECONDARY))
                    .min_w(px(40.))
                    .flex_shrink_0()
                    .text_color(ink.muted)
                    .child(chord)
            }));
        crate::a11y::Patch {
            disabled: row.is_off,
            ..Default::default()
        }
        .on(crate::a11y::keyboard(drawn, ink.ink))
        .into_any_element()
    }

    pub(super) fn hung(
        &self,
        menu: Popover,
        rows: Vec<AnyElement>,
        ink: &Ink,
        window: &Window,
        cx: &App,
    ) -> Vec<AnyElement> {
        let Some(keys) = &self.menu else {
            return Vec::new();
        };
        let room = f32::from(window.viewport_size().height) - 2. * (hung::MARGIN + hung::EDGE);
        let rows = div()
            .id("rows")
            .max_h(px(room.max(0.)))
            .overflow_y_scroll()
            .shows_what_keys_reach()
            .p(px(4.))
            .children(rows);
        let name = menu.name(Tongue::of(cx));
        let card = hung::card(menu.id(), Role::Menu, name, WIDTH, rows, ink, window);
        let held = keys.clone();
        let arrows = move |event: &KeyDownEvent, window: &mut Window, cx: &mut App| {
            if let Some(down) = hung::arrow(event) {
                hung::walk(&held, down, window, cx);
            }
        };
        let corner = hung::corner(keys, arrows, |_, _| {});
        let corner = corner.bottom(px(-4.)).right_0();
        let has_a_window_of_its_own = self.kind != WindowKind::Console;
        let under = has_a_window_of_its_own.then(|| {
            let overlays = self.overlays.clone();
            let close = move |cx: &mut App| {
                overlays.update(cx, |overlays, cx| overlays.close(Overlay::Menu(menu), cx));
            };
            hung::backdrop(menu.id(), Point::default(), close, window)
        });
        let hung = hung::hang(corner, Anchor::TopRight, card);
        under.into_iter().chain([hung]).collect()
    }
}
