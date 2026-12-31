//! A node's `wire::Interactivity` onto a gpui element: focus and tab order, one
//! listener per handler the view set emitting its `wire::Event`, the keys the view
//! consumes, the `KeyUp` owed to a node the keyboard left, and a long press.

use super::gpui_of::view::ToWire;
use super::{AuthoredPath, ViewTree};
use gpui_kit::{
    AnyElement, App, Context, DispatchPhase, Entity, FocusHandle, Global, IntoElement,
    KeyDownEvent, KeyUpEvent, Keystroke, KeystrokeEvent, LongPressEvent, ModifiersChangedEvent,
    MouseButton, MouseDownEvent, MouseExitEvent, MouseMoveEvent, MousePressureEvent, MouseUpEvent,
    PanWay, PinchEvent, ScrollEvent, StatefulInteractiveElement, Subscription, TouchPhase,
    WeakEntity, Window,
};
use std::rc::Rc;
use std::sync::Arc;
use view_wire as wire;

pub(super) fn drawn(
    styles: &super::DrawnStyles,
    id: wire::StyleId,
    scale: Option<f32>,
) -> gpui_kit::StyleRefinement {
    Arc::unwrap_or_clone(super::scaled(styles.share(id), scale))
}

pub(super) fn apply<E: StatefulInteractiveElement>(
    mut element: E,
    interactivity: &wire::Interactivity,
    styles: &super::DrawnStyles,
    scale: Option<f32>,
    focus_handle: Option<FocusHandle>,
    path: Option<&AuthoredPath>,
    cx: &mut Context<ViewTree>,
) -> E {
    if let Some(value) = interactivity.tab_stop {
        element = element.tab_stop(value);
    }
    if let Some(value) = interactivity.tab_index {
        element = element.tab_index(value as isize);
    }
    if interactivity.tab_group {
        element = element.tab_group();
    }
    if let Some(handle) = focus_handle.as_ref() {
        element = element.track_focus(handle);
    }
    if let Some(style) = interactivity.focus {
        let style = drawn(styles, style, scale);
        element = element.focus(move |_| style);
    }
    if let Some(style) = interactivity.in_focus {
        let style = drawn(styles, style, scale);
        element = element.in_focus(move |_| style);
    }
    if let Some(style) = interactivity.focus_visible {
        let worn = drawn(styles, style, scale);
        let unfocused = &element.interactivity().base_style;
        let style = crate::a11y::with_the_apps_ring(worn, unfocused, cx);
        element = element.focus_visible(move |_| style);
    }
    if let Some(group) = &interactivity.group {
        element = element.group(group.clone());
    }
    // a finger leaves no hover: on a touch device gpui would keep the
    // hover where the last tap landed, so a view's hover look is not drawn
    // there (its pressed look, `active`, is)
    let hovers = || !crate::contract::os().facts().touch_first;
    if let Some(style) = interactivity.hover.filter(|_| hovers()) {
        let style = drawn(styles, style, scale);
        element = element.hover(move |_| style);
    }
    if let Some(group) = interactivity.group_hover.as_ref().filter(|_| hovers()) {
        let style = drawn(styles, group.style, scale);
        element = element.group_hover(group.group.clone(), move |_| style);
    }
    if let Some(group) = &interactivity.group_active {
        let style = drawn(styles, group.style, scale);
        element = element.group_active(group.group.clone(), move |_| style);
    }
    if interactivity.occlude {
        element = element.occlude();
    }
    if interactivity.block_mouse_except_scroll {
        element = element.block_mouse_except_scroll();
    }
    element = apply_mouse(element, interactivity, cx);
    element = apply_keyboard(element, interactivity, path, cx);
    element = apply_misc(element, interactivity, styles, scale, cx);
    element
}

fn apply_mouse<E: StatefulInteractiveElement>(
    mut element: E,
    interactivity: &wire::Interactivity,
    cx: &mut Context<ViewTree>,
) -> E {
    if let Some(handler) = interactivity.on_mouse_down {
        element =
            element.on_any_mouse_down(cx.listener(move |_, event: &MouseDownEvent, _, cx| {
                cx.emit(wire::Event::MouseDown {
                    handler,
                    phase: wire::DispatchPhase::Bubble,
                    event: event.to_wire(),
                });
            }));
    }
    if let Some(handler) = interactivity.capture_mouse_down {
        element =
            element.capture_any_mouse_down(cx.listener(move |_, event: &MouseDownEvent, _, cx| {
                cx.emit(wire::Event::MouseDown {
                    handler,
                    phase: wire::DispatchPhase::Capture,
                    event: event.to_wire(),
                });
            }));
    }
    if let Some(handler) = interactivity.on_mouse_down_out {
        element =
            element.on_mouse_down_out(cx.listener(move |_, event: &MouseDownEvent, _, cx| {
                cx.emit(wire::Event::MouseDownOut {
                    handler,
                    event: event.to_wire(),
                });
            }));
    }
    if let Some(handler) = interactivity.on_mouse_up {
        for button in MouseButton::all() {
            element = element.on_mouse_up(
                button,
                cx.listener(move |_, event: &MouseUpEvent, _, cx| {
                    cx.emit(wire::Event::MouseUp {
                        handler,
                        phase: wire::DispatchPhase::Bubble,
                        event: event.to_wire(),
                    });
                }),
            );
        }
    }
    if let Some(handler) = interactivity.capture_mouse_up {
        element =
            element.capture_any_mouse_up(cx.listener(move |_, event: &MouseUpEvent, _, cx| {
                cx.emit(wire::Event::MouseUp {
                    handler,
                    phase: wire::DispatchPhase::Capture,
                    event: event.to_wire(),
                });
            }));
    }
    if let Some(handler) = interactivity.on_mouse_up_out {
        for button in MouseButton::all() {
            element = element.on_mouse_up_out(
                button,
                cx.listener(move |_, event: &MouseUpEvent, _, cx| {
                    cx.emit(wire::Event::MouseUpOut {
                        handler,
                        event: event.to_wire(),
                    });
                }),
            );
        }
    }
    if let Some(handler) = interactivity.on_mouse_pressure {
        element =
            element.on_mouse_pressure(cx.listener(move |_, event: &MousePressureEvent, _, cx| {
                cx.emit(wire::Event::MousePressure {
                    handler,
                    phase: wire::DispatchPhase::Bubble,
                    event: event.to_wire(),
                });
            }));
    }
    if let Some(handler) = interactivity.capture_mouse_pressure {
        element = element.capture_mouse_pressure(cx.listener(
            move |_, event: &MousePressureEvent, _, cx| {
                cx.emit(wire::Event::MousePressure {
                    handler,
                    phase: wire::DispatchPhase::Capture,
                    event: event.to_wire(),
                });
            },
        ));
    }
    if let Some(handler) = interactivity.on_mouse_move {
        element = element.on_mouse_move(cx.listener(move |_, event: &MouseMoveEvent, _, cx| {
            cx.emit(wire::Event::MouseMove {
                handler,
                phase: wire::DispatchPhase::Bubble,
                event: event.to_wire(),
            });
        }));
    }
    if let Some(handler) = interactivity.on_mouse_exit {
        element = element.on_mouse_exit(cx.listener(move |_, event: &MouseExitEvent, _, cx| {
            cx.emit(wire::Event::MouseExit {
                handler,
                phase: wire::DispatchPhase::Bubble,
                event: event.to_wire(),
            });
        }));
    }
    if let Some(handler) = interactivity.on_scroll_wheel {
        let hears = cx.listener(move |_, event: &ScrollEvent, _, cx| {
            cx.emit(wire::Event::ScrollWheel {
                handler,
                phase: wire::DispatchPhase::Bubble,
                event: event.to_wire(),
            });
        });
        element = match interactivity.pans {
            None => element.on_scroll(hears),
            Some(wire::Pans::Left) => element.on_pan(PanWay::Left, hears),
            Some(wire::Pans::Right) => element.on_pan(PanWay::Right, hears),
            Some(wire::Pans::Down) => element.on_pan(PanWay::Down, hears),
        };
    }
    if let Some(handler) = interactivity.on_pinch {
        element = element.on_pinch(cx.listener(move |_, event: &PinchEvent, _, cx| {
            cx.emit(wire::Event::Pinch {
                handler,
                phase: wire::DispatchPhase::Bubble,
                event: event.to_wire(),
            });
        }));
    }
    if let Some(handler) = interactivity.capture_pinch {
        element = element.capture_pinch(cx.listener(move |_, event: &PinchEvent, _, cx| {
            cx.emit(wire::Event::Pinch {
                handler,
                phase: wire::DispatchPhase::Capture,
                event: event.to_wire(),
            });
        }));
    }
    element
}

/// A key the person pressed in the view activates it, as a click does;
/// Escape does not (the web's user-activation rule: a dismissal grants nothing).
pub(super) fn mark_key(tree: &ViewTree, event: &KeyDownEvent) {
    if event.keystroke.key != "escape" {
        let gives = super::commands::given_by(&event.keystroke);
        tree.activated(event.keystroke.modifiers, None, gives);
    }
}

fn taken_now() -> u64 {
    super::host_clock_micros(rt::time::Instant::now())
}

fn apply_keyboard<E: StatefulInteractiveElement>(
    mut element: E,
    interactivity: &wire::Interactivity,
    path: Option<&AuthoredPath>,
    cx: &mut Context<ViewTree>,
) -> E {
    // a node that listens for keys coming up is owed the KeyUp of every key
    // it heard go down, whatever takes the keyboard from it first (`HeldKey`)
    let listens_up = interactivity.on_key_up.is_some() || interactivity.capture_key_up.is_some();
    let holds = path.filter(|_| listens_up).cloned();
    let own_focus = interactivity.focus_handle;
    let own_path = path.cloned();
    let taken = TakenKeys::of(interactivity).map(Rc::new);
    if let Some(handler) = interactivity.on_key_down {
        let holds = holds.clone();
        let own_path = own_path.clone();
        let taken = taken.clone();
        element =
            element.on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                if window.default_prevented() {
                    return;
                }
                mark_key(this, event);
                let inside = !this.holds_the_keyboard(own_path.as_ref(), own_focus, window);
                if !inside {
                    this.paste_key(window);
                }
                let typing = is_typing(cx);
                let press = (&event.keystroke, !inside, typing);
                let takes = taken.as_ref().is_some_and(|keys| keys.holds(press));
                if takes {
                    this.keep_keys_waiting(window, cx);
                }
                cx.emit(wire::Event::KeyDown {
                    handler,
                    phase: wire::DispatchPhase::Bubble,
                    event: wire::interactivity::KeyDown {
                        at_micros: taken_now(),
                        inside,
                        typing,
                        ..event.to_wire()
                    },
                });
                if let Some(path) = &holds {
                    this.hold(path, own_focus, &event.keystroke, window, cx);
                }
            }));
    }
    if let Some(handler) = interactivity.capture_key_down {
        let holds = holds.clone();
        let own_path = own_path.clone();
        let taken = taken.clone();
        element =
            element.capture_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                if window.default_prevented() {
                    return;
                }
                mark_key(this, event);
                let inside = !this.holds_the_keyboard(own_path.as_ref(), own_focus, window);
                if !inside {
                    this.paste_key(window);
                }
                let typing = is_typing(cx);
                let press = (&event.keystroke, !inside, typing);
                let takes = taken.as_ref().is_some_and(|keys| keys.holds(press));
                if takes {
                    this.keep_keys_waiting(window, cx);
                }
                cx.emit(wire::Event::KeyDown {
                    handler,
                    phase: wire::DispatchPhase::Capture,
                    event: wire::interactivity::KeyDown {
                        at_micros: taken_now(),
                        inside,
                        typing,
                        ..event.to_wire()
                    },
                });
                if let Some(path) = &holds {
                    this.hold(path, own_focus, &event.keystroke, window, cx);
                }
            }));
    }
    if let Some(handler) = interactivity.on_key_up {
        let holds = holds.clone();
        element = element.on_key_up(cx.listener(move |this, event: &KeyUpEvent, _, cx| {
            if let Some(path) = &holds {
                this.came_up(path, &event.keystroke.key);
            }
            cx.emit(wire::Event::KeyUp {
                handler,
                phase: wire::DispatchPhase::Bubble,
                event: wire::interactivity::KeyUp {
                    at_micros: taken_now(),
                    ..event.to_wire()
                },
            });
        }));
    }
    if let Some(handler) = interactivity.capture_key_up {
        element = element.capture_key_up(cx.listener(move |this, event: &KeyUpEvent, _, cx| {
            if let Some(path) = &holds {
                this.came_up(path, &event.keystroke.key);
            }
            cx.emit(wire::Event::KeyUp {
                handler,
                phase: wire::DispatchPhase::Capture,
                event: wire::interactivity::KeyUp {
                    at_micros: taken_now(),
                    ..event.to_wire()
                },
            });
        }));
    }
    if let Some(handler) = interactivity.on_modifiers_changed {
        element = element.on_modifiers_changed(cx.listener(
            move |_, event: &ModifiersChangedEvent, _, cx| {
                cx.emit(wire::Event::ModifiersChanged {
                    handler,
                    event: wire::interactivity::ModifiersChanged {
                        at_micros: taken_now(),
                        ..event.to_wire()
                    },
                });
            },
        ));
    }
    // the keys the view consumes stop here once this node's own
    // listeners (and gpui's keyboard click, which notes Enter and Space
    // first) have heard them, as gpui's `cx.stop_propagation()` in them
    // would; the sanitizer refused a frame with a key gpui cannot read
    if let Some(taken) = taken {
        element =
            element.on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                if window.default_prevented() {
                    return;
                }
                let is_its_own = this.holds_the_keyboard(own_path.as_ref(), own_focus, window);
                let press = (&event.keystroke, is_its_own, is_typing(cx));
                if taken.holds(press) {
                    cx.stop_propagation();
                }
            }));
    }
    element
}

fn parsed(keys: &[wire::gpui::SharedString]) -> Vec<Keystroke> {
    keys.iter()
        .filter_map(|key| Keystroke::parse_with_os(key, super::key_os()).ok())
        .collect()
}

/// The keys a node takes with the keyboard anywhere in it, then only at rest, and on itself alone.
#[derive(Clone)]
struct TakenKeys {
    within: Vec<Keystroke>,
    at_rest: Vec<Keystroke>,
    own: Vec<Keystroke>,
}

impl TakenKeys {
    fn of(interactivity: &wire::Interactivity) -> Option<Self> {
        let within = parsed(&interactivity.consumes_keys);
        let at_rest = parsed(&interactivity.consumes_keys_at_rest);
        let own = parsed(&interactivity.consumes_own_keys);
        let takes_none = within.is_empty() && at_rest.is_empty() && own.is_empty();
        (!takes_none).then_some(Self {
            within,
            at_rest,
            own,
        })
    }

    fn takes_within(&self, stroke: &Keystroke, typing: bool) -> bool {
        takes(&self.within, stroke) || (!typing && takes(&self.at_rest, stroke))
    }

    fn holds(&self, (stroke, is_its_own, typing): (&Keystroke, bool, bool)) -> bool {
        self.takes_within(stroke, typing) || (is_its_own && takes(&self.own, stroke))
    }
}

fn takes(keys: &[Keystroke], stroke: &Keystroke) -> bool {
    keys.iter()
        .any(|key| key.key == stroke.key && key.modifiers == stroke.modifiers)
}

/// The trees that hear a press ahead of its dispatch, and whether it falls in a field, in any of them.
struct Keys {
    trees: Vec<WeakEntity<ViewTree>>,
    typing: bool,
    _heard: Subscription,
}

impl Global for Keys {}

fn is_typing(cx: &App) -> bool {
    cx.try_global::<Keys>().is_some_and(|keys| keys.typing)
}

fn key_down(event: &KeystrokeEvent, window: &mut Window, cx: &mut App) {
    let keys = cx.global_mut::<Keys>();
    keys.trees.retain(|tree| tree.upgrade().is_some());
    let trees: Vec<Entity<ViewTree>> = keys.trees.iter().filter_map(WeakEntity::upgrade).collect();
    let keystroke = &event.keystroke;
    let mut read = trees.iter().map(|tree| tree.read(cx));
    let typing = read.any(|tree| tree.is_typed_in(window, cx));
    cx.global_mut::<Keys>().typing = typing;
    let mut held = false;
    for tree in &trees {
        held |= tree.update(cx, |tree, cx| {
            tree.field_key(keystroke, &event.context_stack, window, cx)
        });
    }
    if held {
        return;
    }
    let mut taker: Option<(Entity<ViewTree>, Consumer)> = None;
    for tree in &trees {
        for consumer in tree.read(cx).holding(keystroke, window, cx) {
            let outer = taker
                .as_ref()
                .is_some_and(|(_, inner)| !inner.way.contains(&consumer.way, window));
            if !outer {
                taker = Some((tree.clone(), consumer));
            }
        }
    }
    let Some((tree, taker)) = taker else {
        return;
    };
    let bound = !(cx.key_bindings().borrow())
        .bindings_for_input(std::slice::from_ref(keystroke), &event.context_stack)
        .0
        .is_empty();
    if !bound {
        return;
    }
    tree.update(cx, |tree, cx| tree.consumed(&taker, keystroke, window, cx));
    window.prevent_default();
    cx.stop_propagation();
}

/// A node that takes keys ahead of the app, wherever on `way` through it the keyboard is.
#[derive(Clone)]
pub(super) struct Consumer {
    way: FocusHandle,
    own: Option<u64>,
    path: Option<AuthoredPath>,
    keys: TakenKeys,
    capture: Option<u32>,
    bubble: Option<u32>,
    holds: Option<AuthoredPath>,
    /// Of a layer, what shuts it.
    dismiss: Option<u32>,
}

impl ViewTree {
    pub(super) fn holds_the_keyboard(
        &self,
        path: Option<&AuthoredPath>,
        own: Option<u64>,
        window: &Window,
    ) -> bool {
        let by_path =
            (path.and_then(|path| self.focus_targets.get(path))).map(|(_, handle)| handle);
        let by_view = own.and_then(|id| self.view_focus_targets.get(&id));
        by_path
            .into_iter()
            .chain(by_view)
            .any(|handle| handle.is_focused(window))
    }

    pub(super) fn keep_keys_waiting(&self, window: &mut Window, cx: &mut Context<Self>) {
        let hold = window.hold_keyboard(cx);
        cx.emit(super::InputTaken(hold));
    }

    pub(super) fn hear_keystrokes(&mut self, cx: &mut Context<Self>) {
        if self.hears_keys {
            return;
        }
        self.hears_keys = true;
        if !cx.has_global::<Keys>() {
            let heard = cx.intercept_keystrokes(key_down);
            cx.set_global(Keys {
                trees: Vec::new(),
                typing: false,
                _heard: heard,
            });
        }
        let tree = cx.entity().downgrade();
        cx.global_mut::<Keys>().trees.push(tree);
    }

    pub(super) fn takes_keys_on_the_way(
        &mut self,
        node: &wire::Node,
        told: Option<FocusHandle>,
        cx: &mut Context<Self>,
    ) -> Option<FocusHandle> {
        let Some(interactivity) = node.interactivity() else {
            return told;
        };
        let Some(keys) = TakenKeys::of(interactivity) else {
            return told;
        };
        let way = told.unwrap_or_else(|| cx.focus_handle());
        let listens_up =
            interactivity.on_key_up.is_some() || interactivity.capture_key_up.is_some();
        let path = (node.identity().is_some()).then(|| self.authored_path.clone());
        self.owned().consumers.push(Consumer {
            way: way.clone(),
            own: interactivity.focus_handle,
            holds: path.clone().filter(|_| listens_up),
            path,
            keys,
            capture: interactivity.capture_key_down,
            bubble: interactivity.on_key_down,
            dismiss: None,
        });
        self.hear_keystrokes(cx);
        Some(way)
    }

    /// `layer`, which Escape shuts with the keys in it, ahead of the app and of what it floats from.
    pub(super) fn shut_by_escape(
        &mut self,
        layer: AnyElement,
        dismiss: u32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let way = cx.focus_handle();
        self.owned().consumers.push(Consumer {
            way: way.clone(),
            own: None,
            path: None,
            keys: TakenKeys {
                within: vec![Keystroke::parse("escape").expect("a key")],
                at_rest: Vec::new(),
                own: Vec::new(),
            },
            capture: None,
            bubble: None,
            holds: None,
            dismiss: Some(dismiss),
        });
        self.hear_keystrokes(cx);
        super::keys::on_the_way(way, layer)
    }

    pub(super) fn dismissed_by_a_key(
        &self,
        dismiss: u32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.keep_keys_waiting(window, cx);
        cx.emit(wire::Event::Message(dismiss));
    }

    fn holding(&self, keystroke: &Keystroke, window: &Window, cx: &App) -> Vec<Consumer> {
        (self.holds().iter())
            .flat_map(|owned| owned.borrow().consumers.clone())
            .filter(|consumer| {
                let takes_within = consumer.keys.takes_within(keystroke, is_typing(cx))
                    && consumer.way.contains_focused(window, cx);
                let takes_as_its_own = takes(&consumer.keys.own, keystroke)
                    && self.holds_the_keyboard(consumer.path.as_ref(), consumer.own, window);
                takes_within || takes_as_its_own
            })
            .collect()
    }

    fn consumed(
        &mut self,
        taker: &Consumer,
        keystroke: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(dismiss) = taker.dismiss {
            return self.dismissed_by_a_key(dismiss, window, cx);
        }
        let down = KeyDownEvent {
            keystroke: keystroke.clone(),
            is_held: false,
            prefer_character_input: false,
        };
        mark_key(self, &down);
        let inside = !self.holds_the_keyboard(taker.path.as_ref(), taker.own, window);
        if !inside {
            self.paste_key(window);
        }
        let typing = is_typing(cx);
        let phases = [
            (taker.capture, wire::DispatchPhase::Capture),
            (taker.bubble, wire::DispatchPhase::Bubble),
        ];
        for (handler, phase) in phases {
            if let Some(handler) = handler {
                self.keep_keys_waiting(window, cx);
                cx.emit(wire::Event::KeyDown {
                    handler,
                    phase,
                    event: wire::interactivity::KeyDown {
                        at_micros: taken_now(),
                        inside,
                        typing,
                        ..down.to_wire()
                    },
                });
            }
        }
        if let Some(path) = &taker.holds {
            self.hold(path, taker.own, keystroke, window, cx);
        }
    }
}

/// A key a node heard go down and has not heard come up. gpui hands a
/// `KeyUp` only to the keyboard's path as it is when the key comes up, so
/// a node the keyboard left meanwhile (focus moved out of it, or the
/// window went to the back) would never hear it: the host tells it then
/// ([`ViewTree::lift`]), once.
pub(super) struct HeldKey {
    /// The node, by its own path: found again in the tree to be told.
    path: AuthoredPath,
    /// The stroke that went down, which the `KeyUp` carries back.
    keystroke: Keystroke,
    /// Fires as the keyboard leaves the focus that put the node on its path.
    _focus_out: Subscription,
    /// Fires as the window goes to the back. gpui tells that as focus
    /// leaving too, but only in a frame drawn while the window is at the
    /// back, and a minimized or covered window draws none before it is in
    /// front again (as `Windows::activation` lets a desk's hold go).
    _to_back: Subscription,
}

impl ViewTree {
    /// `keystroke` went down in the node at `path`, whose view focus
    /// handle is `own`: held until it comes up there or the keyboard
    /// leaves the node. A repeat of a held key holds nothing more.
    fn hold(
        &mut self,
        path: &AuthoredPath,
        own: Option<u64>,
        keystroke: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let same = |held: &HeldKey| held.path == *path && held.keystroke.key == keystroke.key;
        if self.held_keys.iter().any(same) {
            return;
        }
        // the handle the node tracks (a container focused by path tracks
        // that one over the view's), else the focused one, which is in it:
        // the keyboard leaves the node as it leaves that handle
        let focus = self
            .focus_targets
            .get(path)
            .map(|(_, handle)| handle.clone())
            .or_else(|| own.and_then(|id| self.view_focus_targets.get(&id).cloned()))
            .or_else(|| window.focused(cx));
        let Some(focus) = focus else {
            return;
        };
        let at = path.clone();
        let focus_out = cx.on_focus_out(&focus, window, move |this, _, _, cx| {
            this.lift(Some(&at), cx)
        });
        let to_back = cx.observe_window_activation(window, move |this, window, cx| {
            if !window.is_window_active() {
                this.lift(None, cx)
            }
        });
        self.held_keys.push(HeldKey {
            path: path.clone(),
            keystroke: keystroke.clone(),
            _focus_out: focus_out,
            _to_back: to_back,
        });
    }

    /// `key` came up in the node at `path`, which heard it: nothing is owed.
    fn came_up(&mut self, path: &AuthoredPath, key: &str) {
        self.held_keys
            .retain(|held| held.path != *path || held.keystroke.key != key);
    }

    /// The keyboard left the node at `path` (every node, for `None`) with
    /// keys down in it: each comes up, all at the one moment it left, on the
    /// key-up handlers the node has in the tree now (a listener the view
    /// dropped and set again has a new route), capture first as gpui calls
    /// them. A node no longer in the tree hears nothing.
    pub(super) fn lift(&mut self, path: Option<&AuthoredPath>, cx: &mut Context<Self>) {
        for key_up in self.release_keys_held_at(path) {
            cx.emit(key_up);
        }
    }

    pub(crate) fn release_held_keys(&mut self) -> Vec<wire::Event> {
        self.release_keys_held_at(None)
    }

    fn release_keys_held_at(&mut self, path: Option<&AuthoredPath>) -> Vec<wire::Event> {
        let lifted_at = taken_now();
        let (lifted, kept): (Vec<HeldKey>, Vec<HeldKey>) = std::mem::take(&mut self.held_keys)
            .into_iter()
            .partition(|held| path.is_none_or(|path| held.path == *path));
        self.held_keys = kept;
        lifted
            .into_iter()
            .flat_map(|held| self.key_ups(&held.path, held.keystroke, lifted_at))
            .collect()
    }

    fn key_ups(
        &self,
        path: &AuthoredPath,
        keystroke: Keystroke,
        at_micros: u64,
    ) -> Vec<wire::Event> {
        let named = self.tree.find(path);
        let named = named.filter(|node| node.identity().is_some());
        let handlers = named.and_then(wire::Node::interactivity).map(|listens| {
            [
                (listens.capture_key_up, wire::DispatchPhase::Capture),
                (listens.on_key_up, wire::DispatchPhase::Bubble),
            ]
        });
        let event = wire::interactivity::KeyUp {
            at_micros,
            ..ToWire::<wire::interactivity::KeyUp>::to_wire(&KeyUpEvent { keystroke })
        };
        handlers
            .into_iter()
            .flatten()
            .filter_map(|(handler, phase)| {
                handler.map(|handler| wire::Event::KeyUp {
                    handler,
                    phase,
                    event: event.clone(),
                })
            })
            .collect()
    }
}

fn apply_misc<E: StatefulInteractiveElement>(
    mut element: E,
    interactivity: &wire::Interactivity,
    styles: &super::DrawnStyles,
    scale: Option<f32>,
    cx: &mut Context<ViewTree>,
) -> E {
    if let Some(handler) = interactivity.on_hover {
        element = element.on_hover(cx.listener(move |_, hovered, _, cx| {
            cx.emit(wire::Event::Hover {
                handler,
                hovered: *hovered,
            });
        }));
    }
    element = element.hover_listener_mode(match interactivity.hover_listener_mode {
        wire::HoverListenerMode::InputModalityAware => {
            gpui_kit::HoverListenerMode::InputModalityAware
        }
        wire::HoverListenerMode::InputModalityIndependent => {
            gpui_kit::HoverListenerMode::InputModalityIndependent
        }
    });
    if let Some(handler) = interactivity.on_file_drop_exit {
        element = element.on_file_drop_exit(cx.listener(move |_, _, _, cx| {
            cx.emit(wire::Event::FileDropExit { handler });
        }));
    }
    // files the OS drags in arrive as gpui's `ExternalPaths` drag: a drop
    // is the person's own gesture, and the seat opens the files for the
    // view (`super::Dropped`)
    if let Some(handler) = interactivity.on_file_drop {
        element = element.on_drop(cx.listener(
            move |this, paths: &gpui_kit::ExternalPaths, _, cx| {
                this.activate();
                cx.emit(super::Dropped {
                    handler,
                    paths: paths.paths().to_vec(),
                });
            },
        ));
    }
    if let Some(style) = interactivity.file_drag_over {
        let style = drawn(styles, style, scale);
        element = element.drag_over::<gpui_kit::ExternalPaths>(move |_, _, _, _| style.clone());
    }
    if let Some(handler) = interactivity.on_aux_click {
        element = element.on_aux_click(cx.listener(
            move |this, event: &gpui_kit::ClickEvent, _, cx| {
                this.activate();
                cx.emit(wire::Event::AuxClick {
                    handler,
                    event: event.to_wire(),
                });
            },
        ));
    }
    element
}

/// A zero-paint canvas over a node that hears aux clicks: a finger held on
/// it is that click, as `TouchClickEvent::long_press` says (touch's twin of
/// the right button), which gpui recognizes but hands to no aux-click
/// listener. The press is claimed, so no tap follows it and nothing under
/// the node hears it.
pub(super) fn long_press(
    handler: u32,
    follows: Follows,
    cx: &mut Context<ViewTree>,
) -> impl IntoElement + use<> {
    use gpui_kit::Styled as _;
    let view = cx.entity().downgrade();
    gpui_kit::canvas(
        |bounds, window, cx| {
            let hitbox = window.insert_hitbox(bounds, gpui_kit::HitboxBehavior::Normal);
            super::pointer::holds_long_press(&hitbox, super::pointer::Holds::All, window, cx);
            hitbox
        },
        move |_, hitbox, window, _| {
            window.on_mouse_event(move |event: &LongPressEvent, phase, window, cx| {
                if phase != DispatchPhase::Bubble {
                    return;
                }
                if event.phase != TouchPhase::Started {
                    follow(&view, &follows, event, window, cx);
                    return;
                }
                if window.default_prevented() || !hitbox.is_hovered(window) {
                    return;
                }
                let held = (event, Some(follows.at.clone()));
                takes_the_hold(&view, handler, held, window, cx);
            });
        },
    )
    .moving_along()
    .showing(gpui_kit::Shows::Nothing)
    .absolute()
    .inset_0()
}

/// The finger held down is the aux click of `handler`: no tap follows it and nothing under what took
/// it hears it. A node that took it, not words of a text, hears the finger move and lift.
pub(super) fn takes_the_hold(
    view: &WeakEntity<ViewTree>,
    handler: u32,
    (event, by): (&LongPressEvent, Option<Pressed>),
    window: &mut Window,
    cx: &mut App,
) {
    let Some(tree) = view.upgrade() else {
        return;
    };
    window.prevent_default();
    window.capture_long_press(&tree);
    cx.stop_propagation();
    let click = gpui_kit::ClickEvent::Touch(gpui_kit::TouchClickEvent {
        position: event.start_position,
        tap_count: 1,
        long_press: true,
    });
    tree.update(cx, |this, cx| {
        this.activate();
        this.long_pressed = by;
        cx.emit(wire::Event::AuxClick {
            handler,
            event: click.to_wire(),
        });
    });
}

#[derive(Clone, PartialEq)]
pub(super) struct Pressed {
    pub(super) path: AuthoredPath,
    pub(super) id: gpui_kit::ElementId,
}

pub(super) struct Follows {
    pub(super) at: Pressed,
    pub(super) moves: Option<u32>,
    pub(super) ups: Option<u32>,
    pub(super) cancel: Option<u32>,
}

fn follow(
    view: &gpui_kit::WeakEntity<ViewTree>,
    follows: &Follows,
    event: &LongPressEvent,
    window: &mut Window,
    cx: &mut App,
) {
    let Some(tree) = view.upgrade() else {
        return;
    };
    if !window.has_long_press_capture(&tree) {
        return;
    }
    tree.update(cx, |this, cx| {
        if this.long_pressed.as_ref() != Some(&follows.at) {
            return;
        }
        match event.phase {
            TouchPhase::Started => {}
            TouchPhase::Moved => {
                if let Some(handler) = follows.moves {
                    let moved = MouseMoveEvent {
                        position: event.position,
                        pressed_button: Some(MouseButton::Left),
                        modifiers: Default::default(),
                    };
                    cx.emit(wire::Event::MouseMove {
                        handler,
                        phase: wire::DispatchPhase::Bubble,
                        event: moved.to_wire(),
                    });
                }
            }
            TouchPhase::Ended | TouchPhase::Cancelled => {
                this.long_pressed = None;
                if let (TouchPhase::Cancelled, Some(handler)) = (event.phase, follows.cancel) {
                    cx.emit(wire::Event::PressCancel { handler });
                    return;
                }
                let position = match event.phase {
                    TouchPhase::Ended => event.position,
                    _ => event.start_position,
                };
                if let Some(handler) = follows.ups {
                    let up = MouseUpEvent {
                        button: MouseButton::Left,
                        position,
                        modifiers: Default::default(),
                        click_count: 1,
                    };
                    cx.emit(wire::Event::MouseUp {
                        handler,
                        phase: wire::DispatchPhase::Bubble,
                        event: up.to_wire(),
                    });
                }
            }
        }
    });
}
