//! The bar at the window's foot, launcher and desk alike: the node
//! disconnected (until it answers) and a passing toast. A cached layer of its
//! own over its slice (`ToastDrawn`), laid over the whole window and
//! transparent to the pointer outside its boxes (no `occlude`, no listener
//! outside them); the root draws it deferred over an open menu, as it
//! painted before it was a layer.

use super::super::WindowKey;
use super::super::entities::{
    Derived, Entities, Observed, Session, Toast, ToastDrawn, WindowEntities,
};
use super::super::ink::{Ink, Kind, Press, button, sans, tall};
use super::super::status_bar::pulse;
use ducktape_host::session::Link;
use gpui_kit::*;

pub(in crate::shell) struct ToastView {
    key: WindowKey,
    drawn: Observed<Derived<ToastDrawn>>,
    toast: Entity<Toast>,
    session: Entity<Session>,
}

impl ToastView {
    pub(in crate::shell) fn new(
        app: &Entities,
        key: WindowKey,
        own: &WindowEntities,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            drawn: Observed::new(&own.toast, cx),
            toast: app.toast.clone(),
            session: app.session.clone(),
            key,
        }
    }
}

impl Render for ToastView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = ducktape_host::locale::Tongue::of(cx);
        crate::perf::count(crate::perf::Key::Window(self.key), "renders.toast", 1);
        let ToastDrawn {
            lost,
            toast,
            dark,
            motion,
        } = self.drawn.read(cx).get().clone();
        let layer = div().absolute().inset_0().size_full();
        let quiet = lost.is_none() && toast.is_empty();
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
        let lost = lost.map(|(network, why)| {
            let said = t.says(
                format!("{network} is disconnected: {why}. What you write stays here."),
                format!("{network} 연결이 끊겼습니다: {why}. 쓴 내용은 여기 남아 있습니다."),
            );
            crate::a11y::live(
                bar("disconnected"),
                Role::Status,
                gpui_kit::accesskit::Live::Polite,
                said.clone(),
            )
            .child(pulse(&Link::Disconnected(why), motion, &ink, window, cx))
            .child(text(said))
            .child(button(
                "reconnect",
                t.says("Retry now", "지금 다시 시도"),
                Kind::Small,
                {
                    let session = self.session.clone();
                    move |cx| session.update(cx, |session, cx| session.poll_now(cx))
                },
                Press::Ready,
                &ink,
            ))
        });
        let toast = (!toast.is_empty()).then(|| {
            crate::a11y::live(
                bar("toast"),
                Role::Status,
                gpui_kit::accesskit::Live::Polite,
                toast.clone(),
            )
            .child(text(toast))
            .child(button(
                "toast-dismiss",
                t.says("Dismiss", "닫기"),
                Kind::Small,
                {
                    let toast = self.toast.clone();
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
