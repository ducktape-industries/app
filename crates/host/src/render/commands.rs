//! What a view asks of the mounted tree: widget commands (`host.widget`:
//! focus, cursor, scroll, a field's edit) on the node at the whole authored
//! path they name, before the draw of the frame they came with or after it,
//! the user-activation mark an event may spend, the entry a dialog gives the
//! keyboard when it opens, and the way back when it closes.

use super::*;

#[derive(Clone, Copy)]
pub(super) enum ScrollRequest {
    Relative(f32, f32),
    Absolute(f32, f32),
    By(f32, f32),
    End,
}

/// Where focus enters a dialog that opens this frame: `entry`, the handle
/// its focus trap tracks. Focus that is not in the dialog at the end of the
/// frame moves to the dialog's first Tab stop, as Tab from the trap would
/// take it ([`tab`]) — so a keyboard is in the dialog it opened, not behind
/// it. Focus the dialog's own content took is left alone.
///
/// Not "focus still where it was": a view that wraps its screen in the
/// overlay only while the dialog is open (chat's Create channel) moves every
/// path under it as it opens, so the opener's host focus handle dies with
/// its path in that frame, and the window takes the keys back to its own
/// root before this runs (`WindowRoot::focus_lost`, shell/layers/root.rs) —
/// focus moved, and nothing in the dialog has it. Nothing inside the dialog
/// tracks `entry` as well: gpui's dispatch tree keys a handle to the last
/// element that tracks it, so the trap would contain no focused node and
/// Tab would leave the dialog.
///
/// On a touch device the keys stop at the dialog itself, whose name is
/// heard then, as in one with no stop: the first stop is
/// often a field, and a focused field brings the soft keyboard up over a
/// sheet nobody has touched yet. The phone's sheets focus nothing as they
/// open (the Expo app's `Field` takes `autoFocus` only where a screen asks);
/// a view that wants its field focused asks for it.
pub fn dialog_entry(entry: &FocusHandle, window: &mut Window, cx: &mut App) {
    let entry = entry.clone();
    window.defer(cx, move |window, cx| {
        if !entry.contains_focused(window, cx) {
            window.focus(&entry, cx);
            if !crate::contract::os().facts().touch_first {
                tab(Some(&entry), true, window, cx);
            }
        }
    });
}

/// Tab's step (`forward`) or Shift-Tab's, as the kit's root takes it for a
/// key press (gpui-base `Root::on_action_tab`): one stop on, and while that
/// leaves `trap`, on round the window's stops until the keys are back in
/// it; with no stop in the trap they stay where they were. A bare
/// `focus_next` is not Tab: gpui orders stops as they paint, a deferred
/// popover's after everything painted in place, so one step from a dialog's
/// trap lands on whatever is drawn after its opener, outside the dialog.
pub fn tab(trap: Option<&FocusHandle>, forward: bool, window: &mut Window, cx: &mut App) {
    let step = |window: &mut Window, cx: &mut App| match forward {
        true => window.focus_next(cx),
        false => window.focus_prev(cx),
    };
    let start = window.focused(cx);
    step(window, cx);
    let Some(trap) = trap else { return };
    let first = window.focused(cx);
    while !trap.contains_focused(window, cx) {
        step(window, cx);
        if window.focused(cx) == first {
            if let Some(start) = &start {
                window.focus(start, cx);
            }
            return;
        }
    }
}

/// Where focus goes when a dialog closes: back to `opener`, what held it
/// before the dialog took it, if focus is in the dialog (`entry`, its trap) as the
/// frame that drops it renders. Focus the view moved elsewhere itself stays
/// there.
///
/// Decided in that render, not after its draw: the draw drops the focused
/// element with the dialog, and a window that takes the keys back to its
/// own root when its focused element vanishes (`WindowRoot::focus_lost`,
/// shell/layers/root.rs) has them on the root by then. Focus moved to the
/// opener before the draw compares focus paths is never lost.
/// Sooner where that frame gives the keys to a dialog it opens in its place
/// (`ViewTree::open_before_the_draw`), which has this opener for its own.
pub fn dialog_exit(
    entry: &FocusHandle,
    opener: WeakFocusHandle,
    window: &mut Window,
    cx: &mut App,
) {
    if entry.contains_focused(window, cx)
        && let Some(opener) = opener.upgrade()
    {
        window.focus(&opener, cx);
    }
}

fn secondary(held: gpui_kit::Modifiers) -> bool {
    match crate::render::key_os() {
        gpui_kit::OperatingSystem::Mac => held.platform,
        _ => held.control,
    }
}

pub(super) fn holding(held: gpui_kit::Modifiers) -> crate::runtime::Holding {
    crate::runtime::Holding {
        secondary: secondary(held),
        shift: held.shift,
        at: None,
    }
}

pub(super) fn given_by(keystroke: &gpui_kit::Keystroke) -> crate::runtime::Gives {
    crate::runtime::Gives {
        fields: keystroke.key == "enter",
        paste: None,
    }
}

fn is_a_named_container(node: &wire::Node) -> bool {
    let named = |container: &view_wire::ContainerNode| container.id.is_some();
    matches!(node, wire::Node::Container(container) if named(container))
}

impl ViewTree {
    /// The host received a real press or key aimed at this tree: a click,
    /// an auxiliary click, a link's press, a key down but Escape, typing in
    /// a native field or editor, assistive technology's press. Nothing a
    /// view sends, no timer, no answer, no hover or scroll comes here.
    pub fn activate(&self) {
        self.activate_holding(gpui_kit::Modifiers::default());
    }

    pub fn activate_holding(&self, held: gpui_kit::Modifiers) {
        self.activate_holding_at(held, None);
    }

    pub fn activate_holding_at(
        &self,
        held: gpui_kit::Modifiers,
        at: Option<gpui_kit::Point<gpui_kit::Pixels>>,
    ) {
        self.activated(held, at, crate::runtime::Gives::THE_FIELDS);
    }

    pub(super) fn activated(
        &self,
        held: gpui_kit::Modifiers,
        at: Option<gpui_kit::Point<gpui_kit::Pixels>>,
        gives: crate::runtime::Gives,
    ) {
        self.gives.set(self.gives.take().and(gives));
        self.held.set(crate::runtime::Holding {
            at: at.map(|at| {
                super::zoom::place_in_view_pixels(
                    (f32::from(at.x), f32::from(at.y)),
                    self.text_scale,
                )
            }),
            ..holding(held)
        });
        self.activation.set(Some(rt::time::Instant::now()));
        if let Some(key) = self.supplies.perf_key {
            crate::perf::count(key, "activations", 1);
        }
    }

    /// With the secondary key held, a press on what leads to `link` opens it and is over: neither its view
    /// nor what is around it hears of it. `false` for any other press, which is the view's own.
    pub(super) fn opens_aside(
        &self,
        link: &str,
        held: gpui_kit::Modifiers,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let is_asked = secondary(held);
        if is_asked {
            cx.emit(super::web::Opened::holding(link.to_owned(), held));
            gpui_kit::base::TextSelection::end(window, cx);
            cx.stop_propagation();
        }
        is_asked
    }

    /// The activation, taken: the seat moves it to the view.
    pub fn take_activation(&self) -> Option<rt::time::Instant> {
        self.activation.take()
    }

    pub fn take_held(&self) -> crate::runtime::Holding {
        self.held.take()
    }

    pub(super) fn paste_key(&self, window: &mut Window) {
        if let Some(read) = window.take_key_paste() {
            let mut gives = self.gives.take();
            gives.paste = Some(read);
            self.gives.set(gives);
        }
    }

    pub(crate) fn take_gives(&self) -> crate::runtime::Gives {
        self.gives.take()
    }

    pub(crate) fn gives_addresses(&mut self) -> Vec<String> {
        (self.fields.values_mut())
            .flat_map(super::inputs::Field::gives_addresses)
            .collect()
    }

    /// See `keys_grant`: the seat mirrors its `keys_free` here.
    /// A dialog that opened while something of the shell's had them, or that the view was left with,
    /// takes them as they come.
    pub fn set_keys_grant(&mut self, keys_grant: bool, cx: &mut Context<Self>) {
        let came = keys_grant && !self.keys_grant;
        self.keys_grant = keys_grant;
        if came {
            let shown: Vec<AuthoredPath> = self.dialogs.keys().cloned().collect();
            for dialog in &shown {
                self.touch(dialog, cx);
            }
            self.dialogs_without_keys = shown.into_iter().collect();
        }
    }

    pub fn with_keys_grant(mut self, keys_grant: bool) -> Self {
        self.keys_grant = keys_grant;
        self
    }

    pub fn execute_widget_command(
        &mut self,
        mut command: wire::WidgetCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<Vec<u8>, String> {
        use wire::WidgetCommand as C;
        command.validate()?;
        match command {
            C::FocusHandle { handle } => {
                if !self.index.has_focus_id(handle) {
                    return Err("focus handle is not mounted".into());
                }
                let focus = (self.view_focus_targets.entry(handle))
                    .or_insert_with(|| cx.focus_handle())
                    .clone();
                focus.focus(window, cx);
            }
            C::FocusPrevious => {
                let trap = gpui_kit::base::active_focus_trap(window, cx);
                tab(trap.as_ref(), false, window, cx)
            }
            C::FocusNext => {
                let trap = gpui_kit::base::active_focus_trap(window, cx);
                tab(trap.as_ref(), true, window, cx)
            }
            C::Replace { ref target, .. }
            | C::TakeIn { ref target, .. }
            | C::Focus { ref target }
            | C::CursorFront { ref target }
            | C::CursorEnd { ref target }
            | C::Cursor { ref target, .. }
            | C::SelectAll { ref target }
            | C::Select { ref target, .. } => self.input_command(target, &command, window, cx)?,
            C::Snap { target, x, y } => {
                self.scroll_command(&target, ScrollRequest::Relative(x, y), cx)?
            }
            C::SnapEnd { target } => self.scroll_command(&target, ScrollRequest::End, cx)?,
            C::ScrollTo { target, x, y } => {
                self.scroll_command(&target, ScrollRequest::Absolute(x, y), cx)?
            }
            C::ScrollBy { target, x, y } => {
                self.scroll_command(&target, ScrollRequest::By(x, y), cx)?
            }
        }
        Ok(wire::encode(&()))
    }

    #[cfg(test)]
    pub(super) fn target_focused(&self, target: &[wire::ElementIdWire], window: &Window) -> bool {
        if let Some((_, handle)) = self.focus_targets.get(target) {
            return handle.is_focused(window);
        }
        self.fields
            .get(target)
            .is_some_and(|field| field.is_focused(window))
    }

    /// Whether `command` needs nothing of the draw of the frame it came with, so that frame is drawn
    /// with it done: a line that comes with the keys has its caret as it comes. Keys asked for by
    /// name or by handle never wait: an ask that did would run after a newer one, of another view
    /// or of a dialog that opened meanwhile, and take the keys back from it.
    pub fn is_done_before_the_draw(&self, command: &wire::WidgetCommand) -> bool {
        use wire::WidgetCommand as C;
        match command {
            C::Replace { target, .. } | C::TakeIn { target, .. } => {
                let field = self.fields.get(target);
                field.is_some_and(|field| field.holds_the_text_of(command))
            }
            C::CursorFront { target }
            | C::CursorEnd { target }
            | C::Cursor { target, .. }
            | C::SelectAll { target }
            | C::Select { target, .. } => {
                let node = self.tree.find(target);
                match self.fields.get(target) {
                    Some(field) => node.is_some_and(|node| field.holds_the_text_in(node)),
                    None => frame::is_a_field(node),
                }
            }
            C::Focus { target } => {
                let node = self.tree.find(target);
                frame::is_a_field(node) || node.is_some_and(is_a_named_container)
            }
            C::FocusHandle { handle } => self.index.has_focus_id(*handle),
            C::FocusPrevious
            | C::FocusNext
            | C::Snap { .. }
            | C::SnapEnd { .. }
            | C::ScrollTo { .. }
            | C::ScrollBy { .. } => false,
        }
    }

    /// Makes the field at `target` that the frame to be drawn brings, for a command that
    /// `is_done_before_the_draw` and names it.
    pub fn mount_before_the_draw(
        &mut self,
        target: &[wire::ElementIdWire],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let tree = self.tree.clone();
        if let Some(node) = tree.find(target) {
            self.mount_field(&target.to_vec(), node, window, cx);
        }
    }

    pub(super) fn input_command(
        &mut self,
        target: &[wire::ElementIdWire],
        command: &wire::WidgetCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        use wire::WidgetCommand as C;
        if matches!(command, C::Focus { .. }) {
            let named = (self.tree.find(target)).filter(|node| is_a_named_container(node));
            let kind = named.map(std::mem::discriminant);
            if let Some(kind) = kind {
                let (_, handle) = self
                    .focus_targets
                    .entry(target.to_vec())
                    .or_insert_with(|| (kind, cx.focus_handle()));
                handle.focus(window, cx);
                self.touch(target, cx);
                return Ok(());
            }
        }
        if let Some(field) = self.fields.get_mut(target) {
            let event = match command {
                C::Focus { .. } => {
                    field.focus(window, cx);
                    None
                }
                C::Replace { .. } | C::TakeIn { .. } => field.ask(command.clone(), window, cx),
                _ => field.cursor_command(command, window, cx),
            };
            if let Some(event) = event {
                cx.emit(event);
            }
            return Ok(());
        }
        Err("the target is no container or field: it takes no focus, edit or caret".into())
    }

    pub(super) fn scroll_command(
        &mut self,
        target: &[wire::ElementIdWire],
        request: ScrollRequest,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        self.follows.remove(target);
        self.told_where(target);
        let Some(handle) = self.scrolls.get(target).map(|scroller| &scroller.handle) else {
            return Err("the target is no scroller with an id".into());
        };
        let zoom = self.text_scale.unwrap_or(1.);
        let maximum = handle.max_offset();
        let next = match request {
            ScrollRequest::End => {
                handle.scroll_to_bottom();
                self.touch(target, cx);
                return Ok(());
            }
            ScrollRequest::Relative(x, y) => {
                point(-px(x * f32::from(maximum.x)), -px(y * f32::from(maximum.y)))
            }
            ScrollRequest::Absolute(x, y) => point(-px(x * zoom), -px(y * zoom)),
            ScrollRequest::By(x, y) => handle.offset() - point(px(x * zoom), px(y * zoom)),
        };
        handle.set_offset(point(
            next.x.clamp(-maximum.x, px(0.0)),
            next.y.clamp(-maximum.y, px(0.0)),
        ));
        self.touch(target, cx);
        Ok(())
    }
}
