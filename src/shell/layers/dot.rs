//! The node's status dot over the bar: a view of its own, 12×12 absolute at `DotSlot` where the
//! bar's node button laid its empty well out, so a change of link never draws the bar. Its breath
//! draws its mark alone (`Window::moves`). `status_bar::pulse` says when it breathes.

use super::super::WindowKey;
use super::super::entities::{Derived, DotDrawn, Observed, WindowEntities};
use super::super::ink::Ink;
use super::super::status_bar::pulse;
use gpui_kit::{Context, IntoElement, ParentElement as _, Render, Styled as _, Window, div};

pub(in crate::shell) struct StatusDot {
    key: WindowKey,
    drawn: Observed<Derived<DotDrawn>>,
}

impl StatusDot {
    pub(in crate::shell) fn new(
        key: WindowKey,
        own: &WindowEntities,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            key,
            drawn: Observed::new(&own.dot_drawn, cx),
        }
    }
}

impl Render for StatusDot {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::perf::count(crate::perf::Key::Window(self.key), "renders.dot", 1);
        let drawn = self.drawn.read(cx).get().clone();
        let Some(slot) = drawn.slot else {
            return div();
        };
        div()
            .absolute()
            .left(slot.origin.x)
            .top(slot.origin.y)
            .size(slot.size.width)
            .child(pulse(
                &drawn.link,
                drawn.motion,
                &Ink::of(ducktape_host::theme::chosen(cx), drawn.dark),
                window,
                cx,
            ))
    }
}
