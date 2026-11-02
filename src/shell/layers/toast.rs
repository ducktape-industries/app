//! The bar at the window's foot, launcher and desk alike: the node
//! disconnected (until it answers) and a passing toast. A cached layer of its
//! own over `Toast`, `Session` and `Prefs`, laid over the whole window and
//! transparent to the pointer outside its boxes (no `occlude`, no listener
//! outside them); the root draws it deferred over an open menu, as it
//! painted before it was a layer.

use super::super::WindowKey;
use super::super::entities::{Entities, Observed, Prefs, Screen, Session, Slice, Toast};
use super::super::ink::{Ink, Kind, Press, button, sans, tall};
use super::super::status_bar::pulse;
use crate::a11y::Named as _;
use ducktape_host::session::Link;
use gpui_kit::*;

pub(in crate::shell) struct ToastView {
    key: WindowKey,
    toast: Observed<Toast>,
    session: Observed<Session>,
    screen: Observed<Slice<Screen>>,
    prefs: Observed<Slice<Prefs>>,
}

impl ToastView {
    pub(in crate::shell) fn new(app: &Entities, key: WindowKey, cx: &mut Context<Self>) -> Self {
        Self {
            toast: Observed::new(&app.toast, cx),
            session: Observed::new(&app.session, cx),
            screen: Observed::new(&app.screen, cx),
            prefs: Observed::new(&app.prefs, cx),
            key,
        }
    }
}

impl Render for ToastView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::perf::count(crate::perf::Key::Window(self.key), "renders.toast", 1);
        let (link, network) = {
            let session = self.session.read(cx).get();
            (session.link.clone(), session.network.clone())
        };
        let (dark, motion) = {
            let prefs = self.prefs.read(cx).get();
            (prefs.dark(), prefs.motion)
        };
        let shown = *self.screen.read(cx).get() != Screen::Connect;
        let why = match link {
            Link::Disconnected(why) if shown => Some(why),
            _ => None,
        };
        let toast = self.toast.read(cx).get().clone();
        let layer = div().absolute().inset_0().size_full();
        let quiet = why.is_none() && toast.is_empty();
        if quiet {
            return layer;
        }
        let ink = Ink::of(ducktape_host::theme::chosen(cx), dark);
        let bar = |id: &'static str| {
            div()
                .id(id)
                .w(px(560.))
                .max_w_full()
                .min_h(px(tall(56.)))
                .flex()
                .items_center()
                .gap(px(14.))
                .pl(px(18.))
                .pr(px(10.))
                .py(px(10.))
                .bg(ink.bg)
                .border(px(1.5))
                .border_color(ink.ink)
                .shadow_lg()
        };
        let text = |said: String| sans(400, 14.).flex_1().min_w_0().child(said);
        let lost = why.map(|why| {
            let said = format!("{network} is disconnected: {why}. What you write stays here.");
            crate::a11y::live(
                bar("disconnected").role_named_by_id(Role::Status),
                gpui_kit::accesskit::Live::Polite,
                said.clone(),
            )
            .child(pulse(&Link::Disconnected(why), motion, &ink, window, cx))
            .child(text(said))
            .child(button(
                "reconnect",
                "Retry now",
                Kind::Small,
                {
                    let session = self.session.entity().clone();
                    move |cx| session.update(cx, |session, cx| session.poll_now(cx))
                },
                Press::Ready,
                &ink,
            ))
        });
        let toast = (!toast.is_empty()).then(|| {
            crate::a11y::live(
                bar("toast").role_named_by_id(Role::Status),
                gpui_kit::accesskit::Live::Polite,
                toast.clone(),
            )
            .child(text(toast))
            .child(button(
                "toast-dismiss",
                "Dismiss",
                Kind::Small,
                {
                    let toast = self.toast.entity().clone();
                    move |cx| toast.update(cx, |toast, cx| toast.dismiss(cx))
                },
                Press::Ready,
                &ink,
            ))
        });
        layer.child(
            div()
                .absolute()
                .left_0()
                .right_0()
                .bottom(px(32.))
                .px_4()
                .flex()
                .flex_col()
                .items_center()
                .gap_2()
                .children(lost)
                .children(toast),
        )
    }
}
