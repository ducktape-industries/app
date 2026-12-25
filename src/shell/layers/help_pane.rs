//! Help in a pane: the app's own page (`help::help_view`), a view of its
//! own so the pane's body is cached apart from the window around it.

use super::super::entities::{Derived, HelpDrawn, Observed};
use super::super::{WindowKey, help};
use gpui_kit::{Context, Entity, IntoElement, Render, Window};

pub(in crate::shell) struct HelpPane {
    key: WindowKey,
    drawn: Observed<Derived<HelpDrawn>>,
}

impl HelpPane {
    pub(in crate::shell) fn new(
        drawn: &Entity<Derived<HelpDrawn>>,
        key: WindowKey,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            key,
            drawn: Observed::new(drawn, cx),
        }
    }
}

impl Render for HelpPane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::perf::count(crate::perf::Key::Window(self.key), "renders.help", 1);
        let on_top = super::super::windows::can_keep_above(cx);
        help::help_view(
            self.drawn.read(cx).get().clone(),
            ducktape_host::theme::chosen(cx),
            on_top,
            super::super::layouts::least_page(window),
            ducktape_host::locale::Tongue::of(cx),
        )
    }
}
