//! The Sheet node: a panel over a scrim, the view's one child inside it.
//! Under a body narrower than the view says (`docks_below`; a view built before
//! wire level 95 says none and means `design::width::COMPACT_BELOW`) it docks to the bottom edge at
//! its first detent, is dragged by its handle between its detents, and a
//! release nearer the bottom than the first detent dismisses it; with no
//! detents it is as tall as its child, at most the body, and its one rest
//! is there. At a wider body it is a centred modal. Either way it covers the view's whole body,
//! not the box it sits in: the walk builds it where the node is (its ids,
//! fields and focus keep their paths) and it is drawn over the root
//! (`deferred::over_tree`). The view owns whether it is open: a dismissal (the scrim, a
//! drag down, Escape) is the view's `on_dismiss`, and the panel stays at
//! its first detent until the view's next frame drops it, so a sheet the
//! view keeps (or opens again) is never left half-closed.
//!
//! Under touch a docked sheet moves as the Expo build's (gorhom's
//! `BottomSheetModal`, `motion::Idiom::sheet`): it slides up by its own height
//! as it first draws, a release settles at its detent, and one the view
//! drops goes down as it was last drawn ([`Leaving`]), the scrim fading
//! with it. A pointer window's sheet does not move.
use super::*;
use crate::motion::{self, Tween};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{TouchDragEvent, TouchPhase};

#[derive(Default)]
pub(super) struct SheetState {
    rest: usize,
    drag: Option<Drag>,
    fit: Option<Pixels>,
    came: Option<Tween>,
    settle: Option<(Pixels, Tween)>,
    drawn: Option<Pixels>,
}

pub(super) struct Leaving {
    node: wire::Node,
    styles: super::DrawnStyles,
    pub(super) path: AuthoredPath,
    height: Pixels,
    tween: Tween,
}

impl SheetState {
    pub(super) fn moves(&self) -> bool {
        self.drawn.is_some()
    }

    pub(super) fn leave(
        &self,
        node: &wire::Node,
        styles: &super::DrawnStyles,
        path: &AuthoredPath,
        cx: &App,
    ) -> Option<Leaving> {
        let height = self.drawn?;
        let now = motion::now(cx);
        let from = self.came.map_or(1., |came| came.at(now));
        Some(Leaving {
            node: node.clone(),
            styles: styles.clone(),
            path: path.clone(),
            height,
            tween: Tween::between(from, 0., motion::idiom().sheet, cx),
        })
    }
}

impl SheetState {
    #[cfg(test)]
    pub(super) fn rest(&self) -> usize {
        self.rest
    }
}

#[derive(Clone, Copy, PartialEq)]
enum DragInput {
    Mouse,
    Touch,
}

struct Drag {
    touch: DragInput,
    from: Pixels,
    start: Pixels,
    now: Pixels,
}

impl SheetState {
    fn begin_drag(&mut self, touch: DragInput, from: Pixels, start: Pixels) {
        self.settle = None;
        self.drag = Some(Drag {
            touch,
            from,
            start,
            now: start,
        });
    }

    fn drag_to(&mut self, touch: DragInput, y: Pixels, highest: Pixels, fitted: bool) -> bool {
        let highest = if fitted {
            self.fit.unwrap_or(highest)
        } else {
            highest
        };
        let Some(drag) = self.drag.as_mut().filter(|drag| drag.touch == touch) else {
            return false;
        };
        let now = (drag.start - (y - drag.from)).clamp(px(0.), highest);
        let moved = now != drag.now;
        drag.now = now;
        moved
    }

    fn finish_drag(
        &mut self,
        touch: DragInput,
        heights: &[Pixels],
        moves: bool,
        cancelled: bool,
        cx: &App,
    ) -> Option<bool> {
        self.drag.as_ref().filter(|drag| drag.touch == touch)?;
        let drag = self.drag.take()?;
        let fitted = [self.fit.unwrap_or(drag.start)];
        let heights = if heights.is_empty() { &fitted } else { heights };
        let rest = if cancelled {
            Some(self.rest)
        } else {
            snap(drag.now, heights)
        };
        match rest {
            Some(rest) => {
                self.rest = rest;
                let settles = moves && !motion::reduced(cx);
                if settles {
                    self.settle = Some((drag.now, Tween::start(motion::idiom().sheet, cx)));
                }
                Some(false)
            }
            None => {
                self.rest = 0;
                Some(true)
            }
        }
    }
}

const WIDEST: f32 = design::width::COMPACT_BELOW as f32;
pub(super) const HANDLE_BAND: f32 = 20.;
const HANDLE: (f32, f32) = (32., 4.);
const SCRIM: (f32, f32) = (0.4, 0.55);

impl ViewTree {
    pub(super) fn sheet(
        &mut self,
        node: &wire::Node,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let wire::Node::Sheet {
            id,
            label,
            style,
            detents,
            docks_below,
            on_dismiss,
            child,
        } = node
        else {
            unreachable!()
        };
        let style = self.style(*style);
        let path = self.authored_path.clone();
        let body = match &self.lent {
            Some(lent) => lent.body,
            None => self.body,
        };
        let body = body.unwrap_or_else(|| window.viewport_size());
        let (body_width_in_view_pixels, _) = super::zoom::viewport_in_view_pixels(
            f32::from(body.width),
            f32::from(body.height),
            self.text_scale,
        );
        let docks_below = docks_below.map_or(design::width::COMPACT_BELOW, f64::from);
        let compact = f64::from(body_width_in_view_pixels) < docks_below;
        let palette = crate::theme::palette(cx);
        let moves = compact && crate::contract::os().facts().touch_first;
        let now = motion::now(cx);
        let leaving = self.leaving_at;
        let left = self.leaving.take_if(|_| leaving.is_none());
        let from = (left.filter(|left| left.path == path)).map_or(0., |left| left.tween.at(now));
        let mut kept = SheetState::default();
        let state = match leaving {
            Some(_) => &mut kept,
            None => self.sheets.entry(path.clone()).or_default(),
        };
        if moves && leaving.is_none() && state.drawn.is_none() && state.came.is_none() {
            state.came = Some(Tween::between(from, 1., motion::idiom().sheet, cx));
        }
        let rest = match detents.len() {
            0 => None,
            len => Some(body.height * detents[state.rest.min(len - 1)]),
        };
        if state.settle.is_some_and(|(_, tween)| tween.done(now)) {
            state.settle = None;
        }
        let height = match (&state.drag, state.settle, leaving) {
            (_, _, Some((_, height, _))) => Some(height),
            (Some(drag), _, None) => Some(drag.now),
            (None, Some((from, tween)), None) => {
                let to = rest.or(state.fit).unwrap_or(from);
                Some(from + (to - from) * tween.frame(window, cx))
            }
            (None, None, None) => rest,
        };
        if state.came.is_some_and(|came| came.done(now)) {
            state.came = None;
        }
        let shown = match (leaving, state.came) {
            (Some((progress, _, slides)), _) => Some((progress, slides)),
            (None, Some(came)) => Some((came.frame(window, cx), came.motion.slides)),
            (None, None) => None,
        };
        let lifted = height.or(state.fit).unwrap_or(body.height);
        if moves && leaving.is_none() {
            state.drawn = Some(lifted);
        }
        let fitted = detents.is_empty();
        let named = label.as_deref().is_some_and(|label| !label.is_empty());
        let owns = named || self.lent.is_some();
        let (content, own) = self.in_own_portal(owns, |this| this.node(child, window, cx));
        let dismiss = leaving.is_none().then_some(*on_dismiss).flatten();
        let mut panel = div()
            .id(host_id("sheet-panel"))
            .relative()
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(crate::theme::hsla(palette.background))
            .text_color(crate::theme::hsla(palette.foreground))
            .refine_style(&style)
            .occlude();
        if compact {
            let view = cx.entity().downgrade();
            let (pressed, moved, released) = (path.clone(), path.clone(), path.clone());
            let heights: Vec<Pixels> = detents.iter().map(|d| body.height * *d).collect();
            let highest = heights.last().copied().unwrap_or(body.height);
            let finish =
                move |this: &mut ViewTree, touch, cancelled, cx: &mut Context<ViewTree>| {
                    let Some(state) = this.sheets.get_mut(&released) else {
                        return;
                    };
                    let Some(closed) = state.finish_drag(touch, &heights, moves, cancelled, cx)
                    else {
                        return;
                    };
                    if let (true, Some(message)) = (closed, dismiss) {
                        this.activate();
                        cx.emit(wire::Event::Message(message));
                    }
                    this.touch(&released, cx);
                };
            let (touched, dragging, ended) = (path.clone(), view.clone(), finish.clone());
            let touch_capture = canvas(
                |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
                move |_, hitbox, window, _| {
                    let (touched, dragging, ended) =
                        (touched.clone(), dragging.clone(), ended.clone());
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
                        let _ = dragging.update(cx, |this, cx| {
                            let Some(state) = this.sheets.get_mut(&touched) else {
                                return;
                            };
                            let touch = DragInput::Touch;
                            match event.phase {
                                TouchPhase::Started => {
                                    let start = height.or(state.fit).unwrap_or(highest);
                                    state.begin_drag(touch, event.position.y, start);
                                }
                                TouchPhase::Moved => {
                                    if state.drag_to(touch, event.position.y, highest, fitted) {
                                        this.touch(&touched, cx);
                                    }
                                }
                                TouchPhase::Ended => {
                                    state.drag_to(touch, event.position.y, highest, fitted);
                                    ended(this, touch, false, cx);
                                }
                                TouchPhase::Cancelled => ended(this, touch, true, cx),
                            }
                        });
                    });
                },
            )
            .absolute()
            .inset_0();
            let grab = div()
                .id(host_id("sheet-handle"))
                .relative()
                .child(touch_capture)
                .flex_none()
                .h(px(HANDLE_BAND))
                .w_full()
                .flex()
                .items_center()
                .justify_center()
                .cursor(CursorStyle::ResizeUpDown)
                .child(
                    div()
                        .w(px(HANDLE.0))
                        .h(px(HANDLE.1))
                        .rounded(px(HANDLE.1 / 2.))
                        .bg(crate::theme::hsla(palette.border_strong)),
                )
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        if let Some(state) = this.sheets.get_mut(&pressed) {
                            let start = height.or(state.fit).unwrap_or(highest);
                            state.begin_drag(DragInput::Mouse, event.position.y, start);
                        }
                    }),
                );
            let capture = canvas(
                |_, _, _| (),
                move |_, _, window, _| {
                    let moving = view.clone();
                    let moved = moved.clone();
                    window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                        if phase != gpui_kit::DispatchPhase::Capture {
                            return;
                        }
                        let _ = moving.update(cx, |this, cx| {
                            let Some(state) = this.sheets.get_mut(&moved) else {
                                return;
                            };
                            if state.drag_to(DragInput::Mouse, event.position.y, highest, fitted) {
                                this.touch(&moved, cx);
                            }
                        });
                    });
                    let releasing = view.clone();
                    let finish = finish.clone();
                    window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                        if phase != gpui_kit::DispatchPhase::Capture
                            || event.button != MouseButton::Left
                        {
                            return;
                        }
                        let _ = releasing.update(cx, |this, cx| {
                            finish(this, DragInput::Mouse, false, cx);
                        });
                    });
                },
            )
            .absolute()
            .size_0();
            let measure = fitted.then(|| {
                let view = cx.entity().downgrade();
                let measured = path.clone();
                canvas(
                    move |bounds, _, cx| {
                        let _ = view.update(cx, |this, _| {
                            if let Some(state) = this.sheets.get_mut(&measured)
                                && state.drag.is_none()
                            {
                                state.fit = Some(bounds.size.height);
                            }
                        });
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0()
            });
            panel = panel
                .w_full()
                .when_some(height, |panel, height| panel.h(height))
                .max_h(body.height)
                .flex_none()
                .border_t_1()
                .border_color(crate::theme::hsla(palette.border_strong))
                .child(grab)
                .child(capture)
                .children(measure)
                .when_some(shown, |panel, (progress, slides)| match slides {
                    true => panel.top(lifted * (1. - progress)),
                    false => panel.opacity(progress),
                });
        } else {
            panel = panel
                .w_full()
                .max_w(px(WIDEST))
                .max_h(body.height)
                .rounded(px(8.))
                .when(crate::contract::os().facts().touch_first, |panel| {
                    panel.child(div().flex_none().h(px(HANDLE_BAND)))
                });
        }
        let [on_it, off_it] = self.motions.ground_marks();
        let panel = panel
            .child(on_it)
            .child(div().flex_1().min_h_0().child(content))
            .child(off_it)
            .when(leaving.is_some(), |panel| {
                panel.child(div().absolute().inset_0().occlude())
            });
        let nested = has_named_overlay(child);
        let faded = shown.map_or(1., |(progress, _)| progress);
        let scrim = div()
            .id(host_id("sheet-scrim"))
            .absolute()
            .inset_0()
            .bg(rgb(0x000000))
            .opacity(match gpui_kit::component::Theme::global(cx).is_dark() {
                true => SCRIM.1 * faded,
                false => SCRIM.0 * faded,
            })
            .role(gpui_kit::Role::Button)
            .aria_label(crate::locale::says(cx, "Close", "닫기"))
            .when_some(dismiss, |scrim, message| {
                scrim.on_click(cx.listener(move |this, _, _, cx| {
                    this.activate();
                    cx.emit(wire::Event::Message(message))
                }))
            });
        let scrim = self.named(scrim);
        let mut layer = div()
            .id(native_id(id))
            .absolute()
            .inset_0()
            .flex()
            .flex_col()
            .child(scrim)
            .child(panel)
            .children(own);
        layer = match compact {
            true => layer.justify_end(),
            false => layer.justify_center().items_center().p(px(16.)),
        };
        let layer = match leaving {
            Some(_) => layer.into_any_element(),
            None => {
                let layer = layer.occlude();
                self.dialog(path, named, nested, layer, dismiss, node, window, cx)
            }
        };
        self.owned().placed_in_an_outer_layer = true;
        let tree = cx.entity_id();
        let portal = match &self.lent {
            Some(lent) => &lent.portal,
            None => &self.sheet_portal,
        };
        deferred::over_tree(super::pointer::lifted(tree, layer), tree, portal).into_any_element()
    }

    pub(super) fn sheet_leaves(&self, cx: &App) -> bool {
        let still_leaves = |leaving: &Leaving| !leaving.tween.done(motion::now(cx));
        !self.places.sheet && self.leaving.as_ref().is_some_and(still_leaves)
    }

    pub(super) fn leaving_sheet(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if self.places.sheet {
            return None;
        }
        let leaves = self.sheet_leaves(cx);
        let mut leaving = self.leaving.take().filter(|_| leaves)?;
        let progress = leaving.tween.frame(window, cx);
        let slides = leaving.tween.motion.slides;
        let mut path = leaving.path.clone();
        if wire::identity::segment(leaving.node.identity().cloned(), None).is_some() {
            path.pop();
        }
        let path = std::mem::replace(&mut self.authored_path, path);
        let index = std::mem::take(&mut self.render_index);
        std::mem::swap(&mut self.styles, &mut leaving.styles);
        self.leaving_at = Some((progress, leaving.height, slides));
        let drawn = self.lowering(super::boundary::Lowering::Whole, |this| {
            this.node(&leaving.node, window, cx)
        });
        self.leaving_at = None;
        std::mem::swap(&mut self.styles, &mut leaving.styles);
        self.render_index = index;
        self.authored_path = path;
        self.leaving = Some(leaving);
        Some(drawn)
    }
}

fn snap(height: Pixels, heights: &[Pixels]) -> Option<usize> {
    let distance = |to: Pixels| f32::from((height - to).abs());
    let (nearest, by) = heights
        .iter()
        .enumerate()
        .map(|(at, to)| (at, distance(*to)))
        .min_by(|a, b| a.1.total_cmp(&b.1))?;
    (by <= distance(px(0.))).then_some(nearest)
}

#[cfg(test)]
mod snap_tests {
    use super::*;

    #[test]
    fn a_release_rests_at_the_nearest_detent_or_dismisses() {
        let heights = [px(480.), px(800.)];
        assert_eq!(snap(px(470.), &heights), Some(0));
        assert_eq!(snap(px(700.), &heights), Some(1));
        assert_eq!(snap(px(250.), &heights), Some(0));
        assert_eq!(snap(px(230.), &heights), None);
        assert_eq!(snap(px(0.), &heights), None);
    }
}
