//! The pointer-shaped nodes: ResizeHandle (a divider with a `grip` and a
//! drag) and Sensor (tells its child's bounds when it comes into view and
//! when they change).
use super::*;
use crate::render::native_id;

pub(super) struct SensorState {
    pub(super) told: Option<Bounds<Pixels>>,
    pub(super) on_bounds: Option<u32>,
}

pub(super) fn grip(cursor: CursorStyle) -> gpui_kit::Stateful<Div> {
    let (x, y) = grip_reach(cursor);
    div()
        .id(host_id("grip"))
        .absolute()
        .left(px(-x))
        .right(px(-x))
        .top(px(-y))
        .bottom(px(-y))
        .cursor(cursor)
        .block_mouse_except_scroll()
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

impl ViewTree {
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
        let held = hold.is_some();
        let path = self.authored_path.clone();
        let press_key = path.clone();
        let move_key = path.clone();
        let release_key = path;
        let press = *on_press;
        let release = *on_release;
        let drag = *on_drag;
        let view = cx.entity().downgrade();
        let capture = canvas(
            |_, _, _| (),
            move |_, _, window, _| {
                let moving = view.clone();
                let move_key = move_key.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                    if phase != gpui_kit::DispatchPhase::Capture {
                        return;
                    }
                    let _ = moving.update(cx, |this, cx| {
                        let Some(previous) = this.drags.get_mut(&move_key) else {
                            return;
                        };
                        if event.pressed_button != Some(MouseButton::Left) {
                            this.drags.remove(&move_key);
                            this.let_go(&move_key, drag, cx);
                            return;
                        }
                        let delta = event.position - *previous;
                        *previous = event.position;
                        if let Some(holding) = this.held(&move_key) {
                            holding.moved += delta;
                            this.touch(&move_key, cx);
                            return;
                        }
                        if let Some(handler) = drag {
                            cx.emit(wire::Event::Drag {
                                handler,
                                dx: f32::from(delta.x) as f64,
                                dy: f32::from(delta.y) as f64,
                            });
                        }
                    });
                });
                let releasing = view.clone();
                let release_key = release_key.clone();
                window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                    if phase != gpui_kit::DispatchPhase::Capture
                        || event.button != MouseButton::Left
                    {
                        return;
                    }
                    let _ = releasing.update(cx, |this, cx| {
                        let was_dragging = this.drags.remove(&release_key).is_some();
                        this.let_go(&release_key, drag, cx);
                        if was_dragging && let Some(message) = release {
                            cx.emit(wire::Event::Message(message));
                        }
                    });
                });
            },
        )
        .absolute()
        .inset_0();
        let cursor = native_cursor(*cursor);
        let grip = grip(cursor).capture_any_mouse_down(cx.listener(
            move |this, event: &MouseDownEvent, _, cx| {
                if event.button != MouseButton::Left {
                    return;
                }
                cx.stop_propagation();
                this.drags.insert(press_key.clone(), event.position);
                if held {
                    this.holding = Some(Holding::at(press_key.clone()));
                }
                if let Some(message) = press {
                    cx.emit(wire::Event::Message(message));
                }
            },
        ));
        let element = div()
            .refine_style(&self.style(*style))
            .id(native_id(id))
            .relative()
            .cursor(cursor)
            .child(self.node(content, window, cx))
            .child(capture)
            .child(grip);
        let interactivity = interactivity
            .as_deref()
            .unwrap_or(wire::Interactivity::none());
        self.composite(node, interactivity, cx);
        let mut element = self.view_aria(element, node, interactivity, window, cx);
        if let Some((_, handle)) = self.focus_targets.get(&self.authored_path) {
            let handle = super::accessibility::tabbed(handle.clone(), interactivity);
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
                    if sensor.told.replace(bounds) != Some(bounds) {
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

    pub(super) fn lasts(&self, drags: &std::collections::HashSet<AuthoredPath>) -> bool {
        !self.released && drags.contains(&self.path)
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

pub(super) fn sized(
    style: Arc<gpui_kit::StyleRefinement>,
    axis: wire::HoldAxis,
    size: f32,
) -> Arc<gpui_kit::StyleRefinement> {
    let mut sized = (*style).clone();
    let length = Some(px(size).into());
    match axis {
        wire::HoldAxis::Width => sized.size.width = length,
        wire::HoldAxis::Height => sized.size.height = length,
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
    ) -> Option<(u64, wire::HoldAxis, f32)> {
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
                Some((self.walked + 1, hold.axis, hold.moved(f32::from(along))))
            })
    }
}
