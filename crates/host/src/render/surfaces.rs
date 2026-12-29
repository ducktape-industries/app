//! The Overlay node: a base plus an optional modal layer (dialog, popover,
//! backdrop, focus trap), laid over the view's layer. An anchored modal is
//! also dismissed by a press anywhere in the window outside what it draws. One
//! its layer aligns is laid down the layer's height, not across its width, so a
//! share of its height that a part of it asks for is of the height it was given.
//! One marked `full_bleed` stands on a ground of its own: nothing is drawn under
//! it here, so the base is seen where it draws nothing.
use super::*;
use crate::render::native_id;
use gpui_kit::prelude::FluentBuilder as _;
use view_wire::methods::Haptic;

/// A dialog on the screen: where the keys enter it, and what they go back to as it closes, which is
/// what had them as it first took them (`entered`), or as it opened while it has not.
pub(super) struct ShownDialog {
    pub(super) entry: FocusHandle,
    pub(super) opener: Option<WeakFocusHandle>,
    entered: bool,
}

impl ViewTree {
    pub(super) fn overlay(
        &mut self,
        node: &wire::Node,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let wire::Node::Overlay {
            id,
            label,
            children,
            style,
            on_dismiss,
        } = node
        else {
            unreachable!()
        };
        let style = self.style(*style);
        let path = self.authored_path.clone();
        let origin = super::anchored::Base::default();
        let mut element = div().id(native_id(id)).relative().size_full();
        if let Some(base) = children.first() {
            element = element.child(self.node(base, window, cx));
        }
        if let Some(modal) = children.get(1) {
            let named = named_overlay(label, children);
            let nested = has_named_overlay(modal);
            let shown = match modal {
                wire::Node::Deferred { content, .. } => &**content,
                modal => modal,
            };
            let anchored = matches!(shown, wire::Node::Anchored { .. });
            let fills = (shown.style()).is_some_and(|shown| fills(&self.style(shown)));
            let priority = match modal {
                wire::Node::Deferred { priority, .. } => *priority,
                _ => 0,
            };
            let taken_to_the_edges = self.taken_to_the_edges(shown);
            let under = match (&taken_to_the_edges, &self.portal) {
                (None, Some(_)) => self.home_bar(),
                _ => px(0.),
            };
            let placed = taken_to_the_edges
                .or_else(|| self.portal.clone())
                .map(|portal| (portal, priority));
            self.owned().placed_in_an_outer_layer |= placed.is_some();
            let lowered = match placed {
                Some(_) => shown,
                None => modal,
            };
            let has_its_own_ground =
                (shown.interactivity()).is_some_and(|modal| modal.full_bleed.is_some());
            let shaded = !has_its_own_ground & shades(anchored, &style);
            let shade = shaded.then(|| {
                div()
                    .id(host_id("backdrop"))
                    .absolute()
                    .inset_0()
                    .bg(rgb(0x000000))
                    .opacity(0.5)
            });
            let mut layer = laid_down(
                div()
                    .id(host_id("layer"))
                    .absolute()
                    .inset_0()
                    .refine_style(&style)
                    .flex()
                    .occlude(),
            );
            super::screen::go_on_under(layer.style(), under, window.rem_size());
            if named {
                layer = layer.on_scroll(|_, _, cx| cx.stop_propagation());
            }
            let popup = super::anchored::Shown::default();
            if let Some(message) = on_dismiss {
                let message = *message;
                layer = layer.on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        this.activate();
                        crate::haptics::play(Haptic::Touch);
                        cx.emit(wire::Event::Message(message))
                    }),
                );
                if anchored {
                    let popup = popup.clone();
                    layer = layer.on_mouse_down_out(cx.listener(
                        move |_, event: &MouseDownEvent, _, cx| {
                            let on_the_popup =
                                (popup.get()).is_some_and(|shown| shown.contains(&event.position));
                            if !on_the_popup {
                                cx.emit(wire::Event::Message(message))
                            }
                        },
                    ));
                }
            }
            let around = self.overlay_base.replace(origin.clone());
            let popup_around =
                std::mem::replace(&mut self.popup_shown, anchored.then(|| popup.clone()));
            let (drawn, own) = self.in_own_portal(named || placed.is_some(), |this| {
                this.over(|this| this.node(lowered, window, cx))
            });
            self.overlay_base = around;
            self.popup_shown = popup_around;
            let colours = gpui_kit::component::Theme::global(cx).color_tokens();
            let content = div()
                .flex()
                .flex_col()
                .min_w_0()
                .min_h_0()
                .max_w_full()
                .max_h_full()
                .when(!has_its_own_ground, |content| content.bg(colours.surface))
                .text_color(colours.surface_foreground)
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(drawn);
            let content = match fills {
                true => content.size_full(),
                false => content,
            };
            let ground_below = (fills && under > px(0.)).then(|| {
                let ground = crate::theme::hsla(crate::theme::palette(cx).background);
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .h(under)
                    .bg(ground)
            });
            let layer = layer.children(shade).children(ground_below);
            let layer = self.dialog(
                path,
                named,
                nested,
                layer.child(content).children(own),
                *on_dismiss,
                node,
                window,
                cx,
            );
            let layer = self.below_the_bar(layer, true);
            let layer = match placed {
                Some((portal, priority)) => {
                    let lifted = super::pointer::lifted(cx.entity_id(), layer);
                    let rank = super::deferred::overlay(priority);
                    super::deferred::over_layer(lifted, rank, &portal)
                        .showing(modal)
                        .into_any_element()
                }
                None => layer,
            };
            element = element.child(layer);
        }
        super::anchored::Based(element.into_any_element(), origin).into_any_element()
    }

    /// A dialog that has the keys as the view gets them keeps them (see `dialogs_without_keys`).
    pub(super) fn a_dialog_keeps_the_keys(&mut self, window: &Window, cx: &App) {
        if self.dialogs_without_keys.is_empty() {
            return;
        }
        let mut entries = self.dialogs.values().map(|dialog| &dialog.entry);
        if entries.any(|entry| entry.contains_focused(window, cx)) {
            self.dialogs_without_keys.clear();
        }
    }

    /// Opens the dialog that the frame to be drawn brings around what `command`, which
    /// `is_done_before_the_draw`, gives the keys to: they go back to what has them now.
    pub fn open_before_the_draw(
        &mut self,
        command: &wire::WidgetCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let around = self.dialog_around(command);
        let Some(path) = around.filter(|path| !self.dialogs.contains_key(path)) else {
            return;
        };
        self.keys_leave_what_went(window, cx);
        let opened = ShownDialog {
            entry: cx.focus_handle(),
            opener: window.focused(cx).map(|held| held.downgrade()),
            entered: true,
        };
        self.dialogs.insert(path, opened);
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "one dialog for the overlay and the sheet: each passes its own layer and node"
    )]
    pub(super) fn dialog(
        &mut self,
        path: AuthoredPath,
        named: bool,
        nested: bool,
        layer: Stateful<Div>,
        dismiss: Option<u32>,
        node: &wire::Node,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if named && nested {
            self.dialogs.remove(&path);
        }
        let opened = named && !self.dialogs.contains_key(&path);
        let comes_back = self.dialogs_without_keys.remove(&path);
        let takes_keys = self.keys_grant && (opened || comes_back);
        let entry = (named && !nested).then(|| {
            let held = window.focused(cx).map(|held| held.downgrade());
            let dialog = self.dialogs.entry(path).or_insert_with(|| ShownDialog {
                entry: cx.focus_handle(),
                opener: held.clone(),
                entered: false,
            });
            let enters = takes_keys && !std::mem::replace(&mut dialog.entered, true);
            if enters {
                dialog.opener = held;
            }
            dialog.entry.clone()
        });
        if let Some(entry) = entry.as_ref().filter(|_| takes_keys) {
            dialog_entry(entry, window, cx);
        }
        let layer = escape(layer, dismiss, cx);
        let dialog = match named {
            true => {
                let dialog = crate::a11y::modal(self.named(announce(layer, accessible(node))));
                match entry {
                    Some(entry) => dialog
                        .focus_trap(host_id("focus-trap-container"), &entry)
                        .into_any_element(),
                    None => dialog.into_any_element(),
                }
            }
            false => layer.into_any_element(),
        };
        match dismiss {
            Some(message) => self.shut_by_escape(dialog, message, cx),
            None => dialog,
        }
    }
}

fn escape<E: gpui_kit::InteractiveElement>(
    element: E,
    dismiss: Option<u32>,
    cx: &mut Context<ViewTree>,
) -> E {
    match dismiss {
        Some(message) => {
            element.on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    cx.stop_propagation();
                    this.dismissed_by_a_key(message, window, cx);
                }
            }))
        }
        None => element,
    }
}

pub(super) fn fills(style: &gpui_kit::StyleRefinement) -> bool {
    let full = Some(gpui_kit::Length::Definite(gpui_kit::relative(1.)));
    style.size.width == full && style.size.height == full
}

fn laid_down(mut layer: Stateful<Div>) -> Stateful<Div> {
    use gpui_kit::{AlignItems, FlexDirection, JustifyContent};
    let style = layer.style();
    if !matches!(style.flex_direction, None | Some(FlexDirection::Row)) {
        return layer;
    }
    let down = match style.align_items {
        None | Some(AlignItems::Stretch) => return layer,
        Some(AlignItems::Start | AlignItems::FlexStart | AlignItems::Baseline) => {
            JustifyContent::Start
        }
        Some(AlignItems::Center) => JustifyContent::Center,
        Some(AlignItems::End | AlignItems::FlexEnd) => JustifyContent::End,
    };
    let across = match style.justify_content {
        Some(JustifyContent::End | JustifyContent::FlexEnd) => AlignItems::End,
        Some(
            JustifyContent::Center | JustifyContent::SpaceAround | JustifyContent::SpaceEvenly,
        ) => AlignItems::Center,
        _ => AlignItems::Start,
    };
    style.flex_direction = Some(FlexDirection::Column);
    style.align_items = Some(across);
    style.justify_content = Some(down);
    layer
}

fn shades(anchored: bool, style: &gpui_kit::StyleRefinement) -> bool {
    let asked = style
        .background
        .as_ref()
        .and_then(|fill| fill.color())
        .and_then(|background| background.as_solid())
        .is_some_and(|color| color.a > 0.);
    !anchored && !asked
}

#[cfg(test)]
mod shade_tests {
    use gpui_kit::{Styled as _, hsla};

    #[test]
    fn only_a_bare_dialog_is_shaded() {
        let bare = gpui_kit::StyleRefinement::default();
        let clear = gpui_kit::StyleRefinement::default().bg(hsla(0., 0., 0., 0.));
        let dim = gpui_kit::StyleRefinement::default().bg(hsla(0., 0., 0., 0.55));
        assert!(!super::shades(true, &bare));
        assert!(!super::shades(true, &clear));
        assert!(super::shades(false, &bare));
        assert!(super::shades(false, &clear));
        assert!(!super::shades(false, &dim));
    }
}
