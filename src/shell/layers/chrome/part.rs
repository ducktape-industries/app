//! A part of the chrome that draws alone: a view over one slice, drawn by the `Chrome` it is a
//! part of, cached where the layout says how big it is.

use super::{Chrome, Derived, Observed, WindowKey};
use gpui_kit::*;

type Draw<T> = fn(&mut Chrome, T, &mut Window, &mut Context<Chrome>) -> AnyElement;

pub(super) struct Part<T: PartialEq + 'static> {
    chrome: WeakEntity<Chrome>,
    key: WindowKey,
    drawn: Observed<Derived<T>>,
    draw: Draw<T>,
    counted: &'static str,
}

impl<T: Clone + PartialEq + 'static> Part<T> {
    pub(super) fn new(
        key: WindowKey,
        drawn: &Entity<Derived<T>>,
        draw: Draw<T>,
        counted: &'static str,
        cx: &mut Context<Chrome>,
    ) -> Entity<Self> {
        let chrome = cx.weak_entity();
        cx.new(|cx| Self {
            chrome,
            key,
            drawn: Observed::new(drawn, cx),
            draw,
            counted,
        })
    }
}

impl<T: Clone + PartialEq + 'static> Render for Part<T> {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::perf::count(crate::perf::Key::Window(self.key), self.counted, 1);
        let (drawn, draw) = (self.drawn.read(cx).get().clone(), self.draw);
        self.chrome
            .update(cx, |chrome, cx| draw(chrome, drawn, window, cx))
            .unwrap_or_else(|_| div().into_any_element())
    }
}
