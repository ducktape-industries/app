//! The node's breath, over the bar: a view of its own so its pulse draws
//! itself and the window's root, never the bar. Uncached (a frame per
//! pulse is its whole job), 12×12 absolute at `DotSlot`, where the bar's
//! node button laid its empty well out (`Chrome` commits it after each
//! frame). Green while the node answers, grey while it reconnects, red
//! while disconnected; an 8px still disc with motion off.

use super::super::WindowKey;
use super::super::entities::{DotSlot, Entities, Observed, Prefs, Session, Slice, WindowEntities};
use super::super::ink::Ink;
use super::super::status_bar::pulse;
use ducktape_host::session::Link;
use gpui_kit::{Context, IntoElement, ParentElement as _, Render, Styled as _, Window, div};

pub(in crate::shell) struct StatusDot {
    key: WindowKey,
    slot: Observed<DotSlot>,
    session: Observed<Session>,
    prefs: Observed<Slice<Prefs>>,
}

impl StatusDot {
    pub(in crate::shell) fn new(
        app: &Entities,
        key: WindowKey,
        own: &WindowEntities,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            key,
            slot: Observed::new(&own.dot, cx),
            session: Observed::new(&app.session, cx),
            prefs: Observed::new(&app.prefs, cx),
        }
    }
}

impl Render for StatusDot {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::perf::count(crate::perf::Key::Window(self.key), "renders.dot", 1);
        let Some(slot) = *self.slot.read(cx).get() else {
            return div();
        };
        let session = self.session.read(cx).get();
        let prefs = self.prefs.read(cx).get();
        let link = match session.connecting {
            true => Link::Connected,
            false => session.link.clone(),
        };
        div()
            .absolute()
            .left(slot.origin.x)
            .top(slot.origin.y)
            .size(slot.size.width)
            .child(pulse(
                &link,
                prefs.motion,
                &Ink::of(ducktape_host::theme::chosen(cx), prefs.dark()),
                window,
                cx,
            ))
    }
}
