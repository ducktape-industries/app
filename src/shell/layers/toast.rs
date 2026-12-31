//! What a window says of the node and of what a person pressed. A node only a press brings back, where the chrome
//! doesn't say it, and what failed (until read or dismissed) stand under the title bar, the page beginning under them;
//! what was done passes over the page and takes no press. Beside a question the first is cut short, the last not shown.

use super::super::WindowKey;
use super::super::entities::{
    Derived, Entities, Observed, Session, Toast, ToastDrawn, WindowEntities,
};
use super::super::ink::{BODY, Ink, Kind, Press, button, copy_button, sans, tall};
use super::super::status_bar::pulse;
use super::{TITLE, WindowRoot};
use ducktape_host::locale::{Tongue, Words};
use ducktape_host::session::Link;
use gpui_kit::*;

const GUTTER: f32 = 18.;
const EDGE: f32 = 1.5;
const LINES_BESIDE_A_QUESTION: usize = 6;

/// Where in its window the notices' column lies: its width, and how far in from its left the
/// window's own buttons reach.
#[derive(Clone, Copy, PartialEq)]
pub(in crate::shell) struct Column {
    pub(in crate::shell) wide: Pixels,
    pub(in crate::shell) lights: Option<f32>,
}

pub(in crate::shell) struct Notices {
    drawn: Observed<Derived<ToastDrawn>>,
    standing: Entity<Standing>,
}

impl Notices {
    pub(in crate::shell) fn new(
        app: &Entities,
        key: WindowKey,
        own: &WindowEntities,
        cx: &mut Context<WindowRoot>,
    ) -> Self {
        Self {
            drawn: Observed::new(&own.toast, cx),
            standing: cx.new(|cx| Standing {
                key,
                drawn: Observed::new(&own.toast, cx),
                toast: app.toast.clone(),
                session: app.session.clone(),
                laid: None,
            }),
        }
    }

    /// What stands in `column`, and how tall it is; none with nothing to say.
    pub(in crate::shell) fn standing(
        &self,
        column: Column,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<(AnyElement, f32)> {
        let drawn = self.drawn.read(cx).get();
        if drawn.lost.is_none() && drawn.standing.is_empty() {
            return None;
        }
        let tall = (self.standing).update(cx, |standing, cx| standing.tall_in(column, window, cx));
        let room = StyleRefinement::default().w_full().h(px(tall));
        let view = AnyView::from(self.standing.clone()).cached(room);
        Some((view.into_any_element(), tall))
    }

    /// What was done, over the page and under its title.
    pub(in crate::shell) fn passing(&self, cx: &App) -> Option<Div> {
        let drawn = self.drawn.read(cx).get();
        let ink = Ink::of(ducktape_host::theme::chosen(cx), drawn.dark);
        let is_said = !drawn.passing.is_empty() & !drawn.waits_on_a_yes;
        is_said.then(|| passing(drawn.passing.said(Tongue::of(cx)), &ink))
    }
}

/// All that how tall the rows are hangs on.
#[derive(PartialEq)]
struct Asked {
    column: Column,
    drawn: ToastDrawn,
    tongue: Tongue,
}

/// The rows that stand: a cached view, measured by the root before the layers under it are drawn.
struct Standing {
    key: WindowKey,
    drawn: Observed<Derived<ToastDrawn>>,
    toast: Entity<Toast>,
    session: Entity<Session>,
    laid: Option<(Asked, f32)>,
}

impl Standing {
    fn tall_in(&mut self, column: Column, window: &mut Window, cx: &mut Context<Self>) -> f32 {
        let asked = Asked {
            column,
            drawn: self.drawn.read(cx).get().clone(),
            tongue: Tongue::of(cx),
        };
        if let Some((laid, tall)) = &self.laid
            && *laid == asked
        {
            return *tall;
        }
        crate::perf::count(crate::perf::Key::Window(self.key), "toast.measured", 1);
        let room = size(
            AvailableSpace::Definite(column.wide),
            AvailableSpace::MinContent,
        );
        let rows = self.rows(&asked, window, cx);
        let tall: f32 = (div().w(column.wide).child(rows))
            .into_any_element()
            .layout_as_root(room, window, cx)
            .height
            .into();
        self.laid = Some((asked, tall));
        tall
    }

    fn rows(&self, asked: &Asked, window: &mut Window, cx: &mut App) -> Div {
        let (t, column) = (asked.tongue, asked.column);
        let ink = Ink::of(ducktape_host::theme::chosen(cx), asked.drawn.dark);
        let ToastDrawn {
            lost,
            standing,
            motion,
            waits_on_a_yes,
            ..
        } = asked.drawn.clone();
        let row = |id: &'static str| {
            div()
                .id(id)
                .w_full()
                .min_h(px(tall(56.)))
                .flex()
                .items_center()
                .gap(px(14.))
                .pl(px(column.lights.unwrap_or(GUTTER)))
                .pr(px(10.))
                .py(px(8.))
                .bg(ink.bg)
                .border_b(px(EDGE))
                .border_color(ink.ink)
        };
        let text = |said: Words| {
            let line = sans(400, BODY).flex_1().min_w_0().child(said);
            match waits_on_a_yes {
                true => line.line_clamp(LINES_BESIDE_A_QUESTION).text_ellipsis(),
                false => line,
            }
        };
        let lost = lost.map(|(network, link)| {
            let (why, next) = link.away(&network, t);
            let kept = Link::stays_here(t);
            let said = Words::joined([why, Words::joined([next, kept], " ")], ". ");
            crate::a11y::live(
                row("disconnected"),
                Role::Status,
                gpui_kit::accesskit::Live::Polite,
                said.clone(),
            )
            .child(pulse(&link, motion, &ink, window, cx))
            .child(text(said))
            .children(link.press(t).map(|label| {
                let session = self.session.clone();
                let press =
                    move |cx: &mut App| session.update(cx, |session, cx| session.poll_now(cx));
                button("reconnect", label, Kind::Small, press, Press::Ready, &ink)
            }))
        });
        let failed = (!standing.is_empty()).then(|| {
            let standing = standing.said(t);
            let copy = copy_button("toast-copy", say!(t, copy), standing.to_string(), &ink)
                .named(say!(t, copy_this_notice));
            let of_this_notice = SharedString::from(standing.to_string());
            crate::a11y::live(
                row("toast"),
                Role::Status,
                gpui_kit::accesskit::Live::Polite,
                standing.clone(),
            )
            .child(text(standing))
            .child(div().id(of_this_notice).flex_none().child(copy))
            .child(button(
                "toast-dismiss",
                say!(t, dismiss),
                Kind::Small,
                {
                    let toast = self.toast.clone();
                    move |cx| toast.update(cx, |toast, cx| toast.dismiss(cx))
                },
                Press::Ready,
                &ink,
            ))
        });
        div()
            .w_full()
            .flex()
            .flex_col()
            .flex_none()
            .children(lost)
            .children(failed)
    }
}

impl Render for Standing {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::perf::count(crate::perf::Key::Window(self.key), "renders.toast", 1);
        let asked = self.laid.as_ref().map(|(asked, _)| asked);
        div()
            .size_full()
            .children(asked.map(|asked| self.rows(asked, window, cx)))
    }
}

pub(super) fn passing(said: Words, ink: &Ink) -> Div {
    let card = crate::a11y::live(
        div().id("toast-passing"),
        Role::Status,
        gpui_kit::accesskit::Live::Polite,
        said.clone(),
    )
    .debug_selector(|| "toast-passing".to_owned())
    .max_w(px(560.))
    .min_w_0()
    .px(px(GUTTER))
    .py(px(8.))
    .bg(ink.bg)
    .text_color(ink.ink)
    .border(px(EDGE))
    .border_color(ink.ink)
    .shadow_lg()
    .child(sans(400, BODY).child(said));
    div()
        .absolute()
        .left_0()
        .right_0()
        .top(px(TITLE + 8.))
        .px_4()
        .flex()
        .justify_center()
        .child(card)
}
