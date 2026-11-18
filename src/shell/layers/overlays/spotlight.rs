//! ⌘K: search the programs, the networks and the things to do.

use super::super::super::ink::*;
use super::super::fields;
use super::{OverlayLayer, card_edge, dialog_fit, run, scrim};
use crate::a11y::Control as _;
use crate::shell::entities::{Overlay, Spot};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

#[cfg(target_os = "macos")]
const ANOTHER: &str = "⌘↵ for a new window";
#[cfg(not(target_os = "macos"))]
const ANOTHER: &str = "ctrl ↵ for a new window";

impl OverlayLayer {
    pub(super) fn spotlight(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let ink = Ink::of(
            ducktape_host::theme::chosen(cx),
            self.prefs.read(cx).get().dark(),
        );
        let input = self.field.clone();
        let field = fields::bare("spotlight", &input, 20., false, cx);
        let rows = self.rows(cx);
        let count = rows.len();
        let pick = self
            .spotlight
            .read(cx)
            .get()
            .pick
            .min(count.saturating_sub(1));
        let headless = self.app.windows.read(cx).headless();
        let another = rows
            .get(pick)
            .and_then(|row| match row.spot {
                Spot::Open(program) => Some(Spot::Another(program)),
                _ => None,
            })
            .filter(|_| headless);
        let (runner, entities) = (self.overlays.entity().clone(), self.app.clone());
        let alone = self.inset(window, cx).alone;
        let mut list = div()
            .id("spotlight-rows")
            .control(Role::ListBox, "Results")
            .when(!alone, |list| list.max_h(px(380.)))
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.spotlight_rows)
            .py(px(6.));
        let mut children = 0;
        let mut at = Vec::with_capacity(count);
        let chords = crate::shell::chords();
        let mut group = "";
        for (nth, row) in rows.into_iter().enumerate() {
            if row.group != group {
                group = row.group;
                if nth > 0 {
                    list = list.child(div().mt(px(6.)).mb(px(6.)).h(px(1.)).bg(ink.line));
                    children += 1;
                }
                children += 1;
                list = list.child(
                    sans(500, 12.)
                        .text_color(ink.muted)
                        .px(px(16.))
                        .py(px(6.))
                        .child(group),
                );
            }
            let (overlays, app) = (self.overlays.entity().clone(), self.app.clone());
            let spot = row.spot.clone();
            let held = row.held;
            let picked = nth == pick;
            let chord = chords
                .iter()
                .find(|(name, _)| *name == row.title)
                .map(|(_, chord)| chord.clone());
            let hint = match (picked, held || matches!(row.spot, Spot::Switch(_))) {
                (false, _) => "",
                (true, true) => "switch ↵",
                (true, false) => "↵",
            };
            at.push(if nth == 0 { 0 } else { children });
            children += 1;
            list = list.child(
                sans(400, 13.)
                    .id(SharedString::from(format!("spotlight/{nth}")))
                    .control(Role::ListBoxOption, SharedString::from(row.title.clone()))
                    .aria_selected(picked)
                    .when(picked, |row| row.aria_active_descendant())
                    .when_some(chord, |row, chord| row.aria_keyshortcuts(chord))
                    .flex()
                    .items_baseline()
                    .gap(px(12.))
                    .px(px(16.))
                    .py(px(10.))
                    .cursor_pointer()
                    .when(picked, |row| row.bg(ink.surface))
                    .on_click(move |_, _, cx| run(&overlays, &app, Some(spot.clone()), cx))
                    .child(
                        sans(if picked { 500 } else { 400 }, 15.)
                            .text_color(ink.ink)
                            .child(row.title),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(ink.muted)
                            .child(row.meta),
                    )
                    .when(held, |line| {
                        line.child(
                            sans(500, 11.)
                                .flex_none()
                                .px(px(6.))
                                .rounded(px(4.))
                                .border_1()
                                .border_color(ink.line)
                                .text_color(ink.muted)
                                .child("Open window"),
                        )
                    })
                    .child(sans(400, 12.).text_color(ink.muted).child(hint)),
            );
        }
        if count == 0 {
            list = list.child(
                sans(400, 14.)
                    .px(px(16.))
                    .py(px(12.))
                    .text_color(ink.muted)
                    .child("Nothing here by that name."),
            );
        }
        let combo = crate::a11y::combo_box("spotlight/search", &input.read(cx).focus_handle(cx), {
            let input = input.clone();
            move |value, window, cx| {
                input.update(cx, |input, cx| input.replace_all(value, window, cx))
            }
        })
        .aria_label("Search")
        .aria_value(input.read(cx).value().to_string())
        .aria_expanded(count > 0)
        .flex()
        .flex_col()
        .min_h_0();
        let native = || {
            fields::inspected(
                &input,
                Some(Role::EditableComboBox),
                Some("Search".into()),
                false,
                cx,
            )
        };
        let combo = crate::a11y::inspected(combo, native);
        let popped = alone && cfg!(target_os = "macos");
        let focused = input.read(cx).focus_handle(cx).is_focused(window);
        let header = div()
            .h(px(tall(56.)))
            .flex_shrink_0()
            .px(px(16.))
            .flex()
            .items_center()
            .border_b_1()
            .border_color(match popped && focused {
                true => ink.ring(false),
                false => ink.line,
            })
            .gap(px(12.))
            .child(div().flex_1().child(field))
            .child(mono(400, 12.).text_color(ink.muted).child("esc"));
        let header = crate::a11y::around_field(header, focused && !popped, ink.ring(false));
        let spotlight = self.spotlight.entity().clone();
        let scroll = self.spotlight_rows.clone();
        let (top, tall) = dialog_fit(
            f32::from(window.viewport_size().height),
            self.inset(window, cx),
            490.,
            84.,
        );
        scrim(
            "spotlight",
            Role::Dialog,
            "Search",
            Overlay::Spotlight,
            self.overlays.entity(),
            &self.modal,
            self.inset(window, cx),
            &ink,
            |card| {
                let card = match alone {
                    true => card
                        .relative()
                        .w_full()
                        .max_h(px(crate::shell::windows::SPOTLIGHT_SIZE.1))
                        .self_start()
                        .child(fit_window(
                            self.spotlight_fit.clone(),
                            card_edge(Overlay::Spotlight, true),
                        )),
                    false => card
                        .mt(px(top))
                        .max_h(px(tall))
                        .w(px(600.))
                        .max_w_full()
                        .h_auto()
                        .self_start(),
                };
                card.capture_key_down(move |event: &KeyDownEvent, _, cx| {
                    let secondary = event.keystroke.modifiers.secondary(cx);
                    let down = match (event.keystroke.key.as_str(), secondary) {
                        ("enter", true) => match another.clone() {
                            Some(spot) => {
                                cx.stop_propagation();
                                return run(&runner, &entities, Some(spot), cx);
                            }
                            None => return,
                        },
                        ("up", _) => false,
                        ("down", _) => true,
                        _ => return,
                    };
                    let to = match down {
                        false => pick.saturating_sub(1),
                        true => (pick + 1).min(count.saturating_sub(1)),
                    };
                    if let Some(child) = at.get(to) {
                        scroll.scroll_to_item(*child);
                    }
                    cx.stop_propagation();
                    spotlight.update(cx, |spotlight, cx| spotlight.move_pick(down, count, cx));
                })
                .child(combo.child(header).child(list))
                .child(
                    sans(400, 12.)
                        .flex_shrink_0()
                        .flex()
                        .gap(px(20.))
                        .px(px(16.))
                        .py(px(10.))
                        .border_t_1()
                        .border_color(ink.line)
                        .text_color(ink.muted)
                        .child("↑ ↓ to move")
                        .child(match headless {
                            true => "↵ to switch or open",
                            false => "↵ to open",
                        })
                        .when(headless, |footer| footer.child(ANOTHER))
                        .child("esc to close"),
                )
                .into_any_element()
            },
        )
    }
}

fn fit_window(asked: std::rc::Rc<std::cell::Cell<Option<Pixels>>>, edge: f32) -> impl IntoElement {
    canvas(
        move |bounds, window, _| {
            let tall = bounds.size.height + px(2. * edge);
            if asked.get() == Some(tall) {
                return;
            }
            asked.set(Some(tall));
            window.on_next_frame(move |window, cx| {
                let at = window.bounds();
                let to = Bounds::new(at.origin, size(at.size.width, tall));
                if let Err(error) = crate::shell::windows::set_bounds(window, to, cx) {
                    tracing::warn!(target: "ducktape::app", reason = "set_bounds_failed", %error, "Spotlight kept its height");
                }
            });
        },
        |_, _, _, _| {},
    )
    .absolute()
    .size_full()
}
