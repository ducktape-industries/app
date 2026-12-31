//! The pointer-shaped nodes: ResizeHandle (a divider with a `grip` and a
//! drag) and Sensor (tells its child's bounds when it comes into view and
//! when they change).
use super::gpui_of::view::ToWire as _;
use super::sideways::TakesDrags;
use super::*;
use crate::render::native_id;
use gpui_kit::{TouchDragEvent, TouchPhase};

pub(super) struct SensorState {
    pub(super) told: Option<Bounds<Pixels>>,
    pub(super) on_bounds: Option<u32>,
}

pub(super) fn grip_reach(cursor: CursorStyle) -> (f32, f32) {
    let grab = crate::render::GRAB;
    match cursor {
        CursorStyle::ResizeLeftRight
        | CursorStyle::ResizeColumn
        | CursorStyle::ResizeLeft
        | CursorStyle::ResizeRight => (grab, 0.),
        CursorStyle::ResizeUpDown
        | CursorStyle::ResizeRow
        | CursorStyle::ResizeUp
        | CursorStyle::ResizeDown => (0., grab),
        _ => (grab, grab),
    }
}

/// What holds a thing that is dragged.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Hand {
    Pointer,
    Finger,
}

pub(super) struct Grasp {
    hand: Hand,
    at: Point<Pixels>,
}

/// A resize handle as its hands know it: where it is, and what its view hears of them.
#[derive(Clone)]
struct Handle {
    path: AuthoredPath,
    on_mouse_down: Option<u32>,
    on_press: Option<u32>,
    on_drag: Option<u32>,
    on_release: Option<u32>,
    holds: bool,
}

/// What a pointer takes a handle by. It holds the pointer until the button is up: the pointer goes
/// ahead of the line that is drawn after it, and comes to nothing it passes over.
fn grip(
    handle: Handle,
    is_held: bool,
    cursor: CursorStyle,
    cx: &Context<ViewTree>,
) -> impl IntoElement + use<> {
    let hand = Hand::Pointer;
    let (x, y) = grip_reach(cursor);
    let view = cx.entity().downgrade();
    canvas(
        move |bounds, window, _| {
            let hitbox = window.insert_hitbox(bounds, HitboxBehavior::BlockMouseExceptScroll);
            if is_held {
                window.capture_pointer(hitbox.id);
            }
            hitbox
        },
        move |_, hitbox, window, _| {
            window.set_cursor_style(cursor, &hitbox);
            let (grasped, taken) = (view.clone(), handle.clone());
            window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                let is_a_press =
                    phase == gpui_kit::DispatchPhase::Capture && event.button == MouseButton::Left;
                if !is_a_press || !hitbox.is_hovered(window) {
                    return;
                }
                cx.stop_propagation();
                window.capture_pointer(hitbox.id);
                let _ = grasped.update(cx, |this, cx| this.handle_grasped(&taken, hand, event, cx));
            });
            let (moving, pulled) = (view.clone(), handle.clone());
            window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                if phase != gpui_kit::DispatchPhase::Capture {
                    return;
                }
                let _ = moving.update(cx, |this, cx| match event.pressed_button {
                    Some(MouseButton::Left) => {
                        this.handle_pulled(&pulled, hand, event.position, cx)
                    }
                    _ => this.handle_released(&pulled, hand, cx),
                });
            });
            window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                let is_a_release =
                    phase == gpui_kit::DispatchPhase::Capture && event.button == MouseButton::Left;
                if !is_a_release {
                    return;
                }
                let _ = view.update(cx, |this, cx| this.handle_released(&handle, hand, cx));
            });
        },
    )
    .absolute()
    .left(px(-x))
    .right(px(-x))
    .top(px(-y))
    .bottom(px(-y))
}

/// A finger takes a handle by the box its view drew: the grip's reach past it is a pointer's, and
/// a finger that lands there scrolls what it is on.
fn finger(
    handle: Handle,
    goes_sideways: bool,
    owner: super::boundary::Standing,
    cx: &Context<ViewTree>,
) -> impl IntoElement + use<> {
    let view = cx.entity().downgrade();
    canvas(
        move |bounds, window, _| {
            let at = window.drawn_bounds(bounds);
            owner.drags_sideways(goes_sideways.then_some(TakesDrags { at, only: None }));
            window.insert_hitbox(bounds, HitboxBehavior::Normal)
        },
        move |_, hitbox, window, _| {
            window.on_mouse_event(move |event: &TouchDragEvent, phase, window, cx| {
                if !phase.bubble() {
                    return;
                }
                if event.phase == TouchPhase::Started {
                    let begins = hitbox.is_hovered(window) && !window.default_prevented();
                    if !begins {
                        return;
                    }
                    window.prevent_default();
                    cx.stop_propagation();
                }
                let (hand, at) = (Hand::Finger, event.position);
                let _ = view.update(cx, |this, cx| match event.phase {
                    TouchPhase::Started => {
                        let taken = MouseDownEvent {
                            button: MouseButton::Left,
                            position: at,
                            modifiers: Default::default(),
                            click_count: 1,
                            first_mouse: false,
                        };
                        this.handle_grasped(&handle, hand, &taken, cx)
                    }
                    TouchPhase::Moved => this.handle_pulled(&handle, hand, at, cx),
                    TouchPhase::Ended => {
                        this.handle_pulled(&handle, hand, at, cx);
                        this.handle_released(&handle, hand, cx);
                    }
                    TouchPhase::Cancelled => this.handle_released(&handle, hand, cx),
                });
            });
        },
    )
    .absolute()
    .inset_0()
}

impl ViewTree {
    /// Takes hold of a handle. Its view hears where: the press goes no further than its grip.
    fn handle_grasped(
        &mut self,
        handle: &Handle,
        hand: Hand,
        event: &MouseDownEvent,
        cx: &mut Context<Self>,
    ) {
        let at = event.position;
        self.drags.insert(handle.path.clone(), Grasp { hand, at });
        if handle.holds {
            self.holding = Some(Holding::at(handle.path.clone()));
        }
        if let Some(message) = handle.on_press {
            cx.emit(wire::Event::Message(message));
        }
        if let Some(handler) = handle.on_mouse_down {
            cx.emit(wire::Event::MouseDown {
                handler,
                phase: wire::DispatchPhase::Bubble,
                event: event.to_wire(),
            });
        }
    }

    fn handle_pulled(
        &mut self,
        handle: &Handle,
        hand: Hand,
        to: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let grasp = self.drags.get_mut(&handle.path);
        let Some(grasp) = grasp.filter(|grasp| grasp.hand == hand) else {
            return;
        };
        let delta = to - grasp.at;
        grasp.at = to;
        if delta == Point::default() {
            return;
        }
        if let Some(holding) = self.held(&handle.path) {
            holding.moved += delta;
            self.touch(&handle.path, cx);
            return;
        }
        if let Some(handler) = handle.on_drag {
            cx.emit(wire::Event::Drag {
                handler,
                dx: f32::from(delta.x) as f64,
                dy: f32::from(delta.y) as f64,
            });
        }
    }

    fn handle_released(&mut self, handle: &Handle, hand: Hand, cx: &mut Context<Self>) {
        let grasp = self.drags.get(&handle.path);
        if grasp.is_none_or(|grasp| grasp.hand != hand) {
            return;
        }
        self.drags.remove(&handle.path);
        self.let_go(&handle.path, handle.on_drag, cx);
        if let Some(message) = handle.on_release {
            cx.emit(wire::Event::Message(message));
        }
    }

    pub(super) fn resize_handle(
        &mut self,
        node: &wire::Node,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let wire::Node::ResizeHandle {
            id,
            on_press,
            on_release,
            on_drag,
            content,
            cursor,
            style,
            interactivity,
            hold,
        } = node
        else {
            unreachable!()
        };
        let interactivity = interactivity
            .as_deref()
            .unwrap_or(wire::Interactivity::none());
        let handle = Handle {
            path: self.authored_path.clone(),
            on_mouse_down: interactivity.on_mouse_down,
            on_press: *on_press,
            on_drag: *on_drag,
            on_release: *on_release,
            holds: hold.is_some(),
        };
        let cursor = native_cursor(*cursor);
        let touch_first = crate::contract::os().facts().touch_first;
        let goes_sideways = touch_first && grip_reach(cursor).0 > 0.;
        let finger = finger(handle.clone(), goes_sideways, self.standing(), cx);
        let grasp = self.drags.get(&handle.path);
        let is_held = grasp.is_some_and(|grasp| grasp.hand == Hand::Pointer);
        let grip = grip(handle, is_held, cursor, cx);
        let element = div()
            .refine_style(&self.style(*style))
            .id(native_id(id))
            .relative()
            .cursor(cursor)
            .child(self.node(content, window, cx))
            .child(grip)
            .child(finger);
        self.composite(node, interactivity, cx);
        let mut element = self.view_aria(element, node, interactivity, window, cx);
        if let Some((_, handle)) = self.focus_targets.get(&self.authored_path) {
            let handle = self.tabbed(handle.clone(), interactivity);
            element = element.track_focus(&handle);
        }
        #[cfg(any(test, feature = "test-support"))]
        let element = {
            use gpui_kit::test::TestSupportExt as _;
            element.test_support()
        };
        element.into_any_element()
    }

    pub(super) fn sensor(
        &mut self,
        node: &wire::Node,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let wire::Node::Sensor {
            id,
            on_bounds,
            child,
            style,
        } = node
        else {
            unreachable!()
        };
        let path = self.authored_path.clone();
        let sensor = self.sensors.entry(path.clone()).or_insert(SensorState {
            told: None,
            on_bounds: None,
        });
        sensor.on_bounds = *on_bounds;
        let route = path;
        let weak = cx.entity().downgrade();
        let measure = canvas(
            move |bounds, window, cx| {
                let visible = window.content_mask().bounds.intersects(&bounds);
                let _ = weak.update(cx, |this, cx| {
                    let Some(sensor) = this.sensors.get_mut(&route) else {
                        return;
                    };
                    let Some(handler) = sensor.on_bounds.filter(|_| visible) else {
                        sensor.told = None;
                        return;
                    };
                    let told = sensor.told.replace(bounds);
                    if told.is_none() && !this.is_typed_in(window, cx) {
                        cx.emit(super::MeasuredFirst);
                    }
                    if told != Some(bounds) {
                        cx.emit(wire::Event::Bounds {
                            handler,
                            x: f32::from(bounds.origin.x),
                            y: f32::from(bounds.origin.y),
                            width: f32::from(bounds.size.width),
                            height: f32::from(bounds.size.height),
                        });
                    }
                });
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0();
        div()
            .id(native_id(id))
            .relative()
            .refine_style(&self.style(*style))
            .child(self.node(child, window, cx))
            .child(measure)
            .into_any_element()
    }
}

pub(super) struct Holding {
    path: AuthoredPath,
    moved: Point<Pixels>,
    released: bool,
}

impl Holding {
    fn at(path: AuthoredPath) -> Self {
        Self {
            path,
            moved: Point::default(),
            released: false,
        }
    }

    pub(super) fn lasts(&self, tree: &wire::Held) -> bool {
        let handle = tree.find(&self.path);
        !self.released && matches!(handle, Some(wire::Node::ResizeHandle { .. }))
    }

    pub(super) fn into_path(self) -> AuthoredPath {
        self.path
    }

    fn names(&self, handle: &wire::Node, scope: &AuthoredPath) -> bool {
        let mut path = scope.clone();
        enter_scope(handle, None, &mut path);
        path == self.path
    }
}

/// The size a node is drawn in, whatever its style asks for.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum SizedAs {
    /// As far along one side as a hand holds its edge.
    Held(wire::HoldAxis, f32),
    /// What holds it, which stands where the node was laid out and is as large.
    AsItWasLaid,
}

pub(super) fn sized(
    style: Arc<gpui_kit::StyleRefinement>,
    size: SizedAs,
) -> Arc<gpui_kit::StyleRefinement> {
    let mut sized = (*style).clone();
    match size {
        SizedAs::Held(axis, size) => {
            let length = Some(px(size).into());
            match axis {
                wire::HoldAxis::Width => sized.size.width = length,
                wire::HoldAxis::Height => sized.size.height = length,
            }
        }
        SizedAs::AsItWasLaid => {
            sized.position = None;
            sized.inset = Default::default();
            sized.margin = Default::default();
            sized.min_size = Default::default();
            sized.max_size = Default::default();
            sized.size.width = Some(gpui_kit::relative(1.).into());
            sized.size.height = Some(gpui_kit::relative(1.).into());
        }
    }
    Arc::new(sized)
}

impl ViewTree {
    fn held(&mut self, key: &AuthoredPath) -> Option<&mut Holding> {
        self.holding
            .as_mut()
            .filter(|holding| holding.path == *key && !holding.released)
    }

    fn let_go(&mut self, key: &AuthoredPath, drag: Option<u32>, cx: &mut Context<Self>) {
        let Some(holding) = self.held(key) else {
            return;
        };
        holding.released = true;
        let moved = holding.moved;
        if let Some(handler) = drag
            && moved != Point::default()
        {
            cx.emit(wire::Event::Drag {
                handler,
                dx: f32::from(moved.x) as f64,
                dy: f32::from(moved.y) as f64,
            });
        }
    }

    pub(super) fn held_beside(
        &self,
        children: &[wire::Node],
        index: usize,
    ) -> Option<(u64, SizedAs)> {
        let holding = self.holding.as_ref()?;
        let before = Some((index + 1, wire::HoldSide::Before));
        let after = index.checked_sub(1).map(|at| (at, wire::HoldSide::After));
        [before, after]
            .into_iter()
            .flatten()
            .find_map(|(at, side)| {
                let handle = children.get(at)?;
                let wire::Node::ResizeHandle {
                    hold: Some(hold), ..
                } = handle
                else {
                    return None;
                };
                if hold.side != side || !holding.names(handle, &self.authored_path) {
                    return None;
                }
                let along = match hold.axis {
                    wire::HoldAxis::Width => holding.moved.x,
                    wire::HoldAxis::Height => holding.moved.y,
                };
                let size = SizedAs::Held(hold.axis, hold.moved(f32::from(along)));
                Some((self.walked + 1, size))
            })
    }
}
