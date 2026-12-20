//! A window held by the keyboard (⌘⇧M, or "Move or size window" in Search):
//! the arrows move it and, with Alt (Option on a Mac), size it from its
//! right and bottom edges; Return or Space keeps it where it is, Escape
//! puts it back as it was, and any other key, a press, something opening
//! over the desk or the OS window losing the keys keeps it. Whether a
//! window is held is the model's (`Layout::held`); this file gives it the
//! keys while it is, and hands them back to what had them. ⌘⇧↩ fills the
//! desk with the window in front, or puts every window back, as a double
//! press on its title bar does.
//! The chords are the window's (`WindowRoot`); the hold on the keys is
//! the `PaneLayer`'s, brought in line with the model after every draw.
use super::layers::PaneLayer;
use super::*;
use gpui_kit::{Context, Window};

const ARROW_MOVE_PIXELS: f32 = 8.;
const FAR: f32 = 32.;

pub(super) struct Holding {
    own: gpui_kit::FocusHandle,
    previous: Option<gpui_kit::FocusHandle>,
}

pub(super) fn hold_words(
    rail: &[crate::runtime::RailRow],
    program: &str,
    t: ducktape_host::locale::Tongue,
) -> String {
    let (size, keep) = match super::keys::mac_labels() {
        true => ("Option", "Return"),
        false => ("Alt", "Enter"),
    };
    let label = panes::label(rail, program, t);
    match t {
        ducktape_host::locale::Tongue::English => format!(
            "Moving {label} window. Arrows move, Shift further, {size} sizes, {keep} keeps, Escape puts back"
        ),
        ducktape_host::locale::Tongue::Korean => format!(
            "{label} 창을 옮기는 중입니다. 화살표로 옮기고, Shift는 더 멀리, {size}는 크기 조절, {keep}는 그대로 두기, Escape는 되돌리기"
        ),
    }
}

pub(super) fn keep_key() -> &'static str {
    match super::keys::mac_labels() {
        true => "Return",
        false => "Enter",
    }
}

impl WindowRoot {
    pub(super) fn desk_pane(&self, cx: &gpui_kit::App) -> Option<usize> {
        let layout = self.layout(cx);
        let pane = layout.panes.get(layout.focused)?;
        (self.desk_keys(cx) && pane.frame.is_some()).then_some(layout.focused)
    }

    pub(super) fn fill_pane(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.desk_pane(cx).is_none() {
            return;
        }
        if self.layout(cx).held.is_some() {
            self.hold_message(PaneMessage::Release { keep: true }, cx);
        }
        self.pane_message(PaneMessage::Fill, window, cx);
    }

    pub(super) fn snap_pane(
        &mut self,
        side: layout::Side,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.desk_pane(cx).is_none() {
            return;
        }
        if self.layout(cx).held.is_some() {
            self.hold_message(PaneMessage::Release { keep: true }, cx);
        }
        self.pane_message(PaneMessage::Snap(side), window, cx);
    }

    pub(super) fn hold_pane(&mut self, cx: &mut Context<Self>) {
        if let Some(index) = self.desk_pane(cx) {
            self.hold_message(PaneMessage::Hold(index), cx);
        }
    }

    pub(super) fn hold_message(&mut self, message: PaneMessage, cx: &mut Context<Self>) {
        self.desk.update(cx, |desk, cx| desk.moved_by(message, cx));
        cx.notify();
    }
}

impl PaneLayer {
    fn hold_message(&self, message: PaneMessage, cx: &mut gpui_kit::App) {
        let _ = self
            .window
            .update(cx, |desk, cx| desk.hold_message(message, cx));
    }

    pub(super) fn sync_hold(
        &mut self,
        layout: &layout::Layout,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let held = layout
            .held
            .filter(|_| self.kind == crate::shell::WindowKind::Console);
        let own = held
            .and_then(|held| self.pane_keys.get(&held.instance))
            .map(|(own, _)| own.clone());
        match (own, &self.holding) {
            (None, None) => {}
            (None, Some(_)) => self.restore_keys_if_hold_still_has_them(window, cx),
            (Some(own), None) => {
                self.holding = Some(Holding {
                    own: own.clone(),
                    previous: window.focused(cx),
                });
                own.focus(window, cx);
            }
            (Some(own), Some(_)) => {
                if !own.is_focused(window) {
                    self.hold_message(PaneMessage::Release { keep: true }, cx);
                }
            }
        }
    }

    fn restore_keys_if_hold_still_has_them(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Holding { own, previous }) = self.holding.take() else {
            return;
        };
        let Some(previous) = previous else {
            return;
        };
        if own.is_focused(window) {
            previous.focus(window, cx);
        }
        let _ = self.window.update(cx, |root, cx| {
            if let Some(layer) = &root.overlay_layer {
                layer.update(cx, |layer, _| {
                    if layer.refocus.as_ref() == Some(&own) {
                        layer.refocus = Some(previous);
                    }
                });
            }
        });
    }

    pub(super) fn held_key(
        &mut self,
        index: usize,
        event: &gpui_kit::KeyDownEvent,
        cx: &mut Context<Self>,
    ) {
        let stroke = &event.keystroke;
        let modifiers = stroke.modifiers;
        let step = match modifiers.shift {
            true => FAR,
            false => ARROW_MOVE_PIXELS,
        };
        let by = match stroke.key.as_str() {
            "left" => Some((-step, 0.)),
            "right" => Some((step, 0.)),
            "up" => Some((0., -step)),
            "down" => Some((0., step)),
            _ => None,
        };
        match (stroke.key.as_str(), by) {
            (_, Some(by)) if !modifiers.control && !modifiers.platform => {
                cx.stop_propagation();
                let sides = match (modifiers.alt, by.0 != 0.) {
                    (false, _) => pane_drag::Sides::NONE,
                    (true, true) => pane_drag::Sides::RIGHT,
                    (true, false) => pane_drag::Sides::BOTTOM,
                };
                let layout = self.layout(cx);
                if let Some(drag) = pane_drag::Drag::of(
                    &layout,
                    self.desk.read(cx).network(),
                    index,
                    sides,
                    (0., 0.),
                ) {
                    let frame = drag.frame(by);
                    self.hold_message(PaneMessage::Frame(index, frame), cx);
                }
            }
            ("enter" | "space", _) => {
                cx.stop_propagation();
                self.hold_message(PaneMessage::Release { keep: true }, cx);
            }
            ("escape", _) => {
                cx.stop_propagation();
                self.hold_message(PaneMessage::Release { keep: false }, cx);
            }
            _ => self.hold_message(PaneMessage::Release { keep: true }, cx),
        }
    }
}
