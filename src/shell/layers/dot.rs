//! The node's status dot: a view of its own in the well of the node's button, wherever that is drawn,
//! so a change of link never draws the button for it. Its breath draws its mark alone
//! (`Window::moves`). `status_bar::pulse` says when it breathes.

use super::super::WindowKey;
use super::super::entities::{Derived, DotDrawn, Observed, WindowEntities};
use super::super::ink::Ink;
use super::super::status_bar::pulse;
use gpui_kit::{
    AnyView, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    StyleRefinement, Styled as _, Window, div, px,
};

const WELL: f32 = 12.;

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

    pub(in crate::shell) fn in_its_well(dot: &Entity<Self>) -> impl IntoElement + use<> {
        let well = StyleRefinement::default().size(px(WELL)).flex_shrink_0();
        AnyView::from(dot.clone()).cached(well)
    }
}

impl Render for StatusDot {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::perf::count(crate::perf::Key::Window(self.key), "renders.dot", 1);
        let drawn = self.drawn.read(cx).get().clone();
        let ink = Ink::of(ducktape_host::theme::chosen(cx), drawn.dark);
        div()
            .debug_selector(|| "status-dot".to_owned())
            .size_full()
            .child(pulse(&drawn.link, drawn.motion, &ink, window, cx))
    }
}
