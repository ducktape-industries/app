//! What the pointer does to the desk's places: a press in one gives it the
//! keys, the line between two follows the pointer that took hold of it, and
//! a double press on it makes its places even. Tab reaches a line too, and
//! the arrows move it. The pointer is followed
//! window-wide, so a fast hand cannot slip off what it holds (Settings'
//! title strip and the sidebar's edge are followed the same way,
//! `follow_pointer`). The hold is the `PaneLayer`'s, the shares the `Desk`'s.
use super::ink::Ink;
use super::layers::PaneLayer;
use super::*;
use crate::a11y::Control as _;
use gpui_kit::{Context, Window};
use layout::Axis;

/// A line of the desk's, where it stood and the pointer was as it was taken hold of.
#[derive(Clone, Copy, Debug)]
pub(super) struct HeldLine {
    line: usize,
    axis: Axis,
    stood: f32,
    from: f32,
}

const ARROW: f32 = 8.;
const ARROW_WITH_SHIFT: f32 = 32.;

/// How far an arrow takes a line that moves along `axis`.
fn arrow(axis: Axis, stroke: &gpui_kit::Keystroke) -> Option<f32> {
    let step = match stroke.modifiers.shift {
        true => ARROW_WITH_SHIFT,
        false => ARROW,
    };
    match (axis, stroke.key.as_str()) {
        (Axis::Across, "left") | (Axis::Down, "up") => Some(-step),
        (Axis::Across, "right") | (Axis::Down, "down") => Some(step),
        _ => None,
    }
}

fn along(axis: Axis, at: (f32, f32)) -> f32 {
    match axis {
        Axis::Across => at.0,
        Axis::Down => at.1,
    }
}

impl HeldLine {
    pub(super) fn of(line: usize, drawn: layout::Line, at: (f32, f32)) -> Self {
        let axis = drawn.axis;
        Self {
            line,
            axis,
            stood: along(axis, (drawn.at.x, drawn.at.y)),
            from: along(axis, at),
        }
    }

    pub(super) fn to(&self, at: (f32, f32)) -> f32 {
        self.stood + along(self.axis, at) - self.from
    }
}

impl PaneLayer {
    pub(super) fn holds(&self, line: usize) -> bool {
        self.line.is_some_and(|held| held.line == line)
    }

    pub(super) fn line(
        &self,
        nth: usize,
        line: layout::Line,
        ink: &Ink,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        use gpui_kit::*;
        let (at, grab) = (line.at, layout::GRAB);
        let name = ducktape_host::locale::Tongue::of(cx).says("Resize the split", "나눈 크기 조절");
        let hold = div().id(("line", nth)).absolute().occlude();
        let hold = crate::a11y::keyboard(hold.control(Role::Splitter, name), ink.ink)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    let pointer = (event.position.x.into(), event.position.y.into());
                    match event.click_count {
                        1 => {
                            this.line = Some(HeldLine::of(nth, line, pointer));
                            cx.notify();
                        }
                        _ => this.desk.update(cx, |desk, cx| desk.even_out(nth, cx)),
                    }
                }),
            )
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, _, cx| {
                if let Some(step) = arrow(line.axis, &event.keystroke) {
                    cx.stop_propagation();
                    let stands = along(line.axis, (line.at.x, line.at.y));
                    this.desk
                        .update(cx, |desk, cx| desk.move_line(nth, stands + step, cx));
                }
            }));
        let hold = match line.axis {
            layout::Axis::Across => (hold.aria_orientation(accesskit::Orientation::Vertical))
                .cursor(CursorStyle::ResizeLeftRight)
                .left(px(-grab))
                .top_0()
                .w(px(at.w + 2. * grab))
                .h(px(at.h)),
            layout::Axis::Down => (hold.aria_orientation(accesskit::Orientation::Horizontal))
                .cursor(CursorStyle::ResizeUpDown)
                .left_0()
                .top(px(-grab))
                .w(px(at.w))
                .h(px(at.h + 2. * grab)),
        };
        let (ink, thick) = match self.holds(nth) {
            true => (ink.ink, 2.),
            false => (ink.strong, 1.),
        };
        div()
            .absolute()
            .left(px(at.x))
            .top(px(at.y))
            .w(px(at.w.max(thick)))
            .h(px(at.h.max(thick)))
            .bg(ink)
            .child(hold)
            .into_any_element()
    }
}

/// A press in a place gives it the keys: `page` is what the places share, in the window.
pub(super) fn raise(
    this: gpui_kit::Entity<PaneLayer>,
    page: gpui_kit::Point<gpui_kit::Pixels>,
    window: &mut Window,
) {
    use gpui_kit::*;
    window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
        if phase != DispatchPhase::Capture {
            return;
        }
        let at = event.position - page;
        let at = (f32::from(at.x), f32::from(at.y));
        let (covered, layout, desk_window) = {
            let this = this.read(cx);
            let covered = this.overlays.read(cx).get().is_some();
            (covered, this.layout(cx), this.window.clone())
        };
        let mut frames = layout.frames().into_iter().filter(|_| !covered);
        let pressed = frames.find_map(|(index, frame)| frame.holds(at).then_some(index));
        if let Some(index) = pressed.filter(|&index| index != layout.focused()) {
            let _ = desk_window.update(cx, |desk, cx| {
                desk.pane_message(PaneMessage::Focus(index), window, cx)
            });
        }
    });
}

pub(super) fn follow(this: gpui_kit::Entity<PaneLayer>, window: &mut Window) {
    follow_pointer(this, window, |this, to, _, cx| {
        let Some(held) = this.line else {
            return;
        };
        match to {
            Some(to) => {
                (this.desk).update(cx, |desk, cx| desk.move_line(held.line, held.to(to), cx))
            }
            None => {
                this.line = None;
                cx.notify();
            }
        }
    });
}

pub(super) fn follow_pointer<T: 'static>(
    this: gpui_kit::Entity<T>,
    window: &mut Window,
    held: impl Fn(&mut T, Option<(f32, f32)>, &mut Window, &mut Context<T>) + 'static,
) {
    use gpui_kit::*;
    let held = std::rc::Rc::new(held);
    let (moving, moved) = (this.clone(), held.clone());
    window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
        if phase != DispatchPhase::Bubble {
            return;
        }
        let to = (event.pressed_button == Some(MouseButton::Left))
            .then(|| (event.position.x.into(), event.position.y.into()));
        moving.update(cx, |this, cx| moved(this, to, window, cx));
    });
    window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
        if phase == DispatchPhase::Bubble && event.button == MouseButton::Left {
            this.update(cx, |this, cx| held(this, None, window, cx));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::{HeldLine, layout::*};

    #[test]
    fn a_line_goes_as_far_as_the_pointer_that_took_hold_of_it_beside_it() {
        let line = |axis| Line {
            axis,
            at: Frame {
                x: 500.,
                y: 300.,
                w: 1.,
                h: 1.,
            },
        };
        let across = HeldLine::of(0, line(Axis::Across), (803., 640.));
        assert_eq!(across.to((803., 0.)), 500.);
        assert_eq!(across.to((843., 0.)), 540.);
        let down = HeldLine::of(0, line(Axis::Down), (803., 640.));
        assert_eq!(down.to((0., 600.)), 260.);
    }
}
