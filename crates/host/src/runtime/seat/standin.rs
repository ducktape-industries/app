//! What a seat draws where its view is not: the shapes of a view on its way once that is a wait, whose
//! stage is told and never drawn, or why there is none, with Try again where nothing else brings it. What
//! a view marks busy goes on with that `Wait`, so shapes stand from the press until what was asked for.
use super::*;
use crate::motion::Wait;
use ducktape_locale::{Phrase, Tongue, Words};
use gpui_kit::{AnyElement, App, Div, IntoElement as _, Styled as _, div, px};
use view_wire::methods::FrameLayout;

pub(super) const TRY_AGAIN: Phrase = crate::sentences::try_again;
const TRYING_AGAIN: Phrase = crate::sentences::trying_again;

const OPENING: Phrase = crate::sentences::opening_screen;

/// How many rows stand for a view on its way: more than a phone shows.
pub(super) const ROWS: usize = 14;
const TITLE: f32 = 192.;
const CAPTION: f32 = 256.;
/// How much of its width each row's words take, since no two are as long.
const SHARES: [f32; 5] = [0.9, 0.62, 0.78, 0.5, 0.7];

fn bar(width: f32, height: f32, cx: &App) -> Div {
    use gpui_kit::component::ActiveTheme as _;
    let bar = div().flex_none().max_w_full().bg(cx.theme().skeleton);
    bar.w(px(width)).h(px(height))
}

fn ruled(height: f32, cx: &App) -> Div {
    use gpui_kit::component::ActiveTheme as _;
    let row = div().h(px(height)).flex_none().px_4().flex().flex_col();
    let row = row.justify_center().gap(px(6.));
    row.border_b_1().border_color(cx.theme().border)
}

/// A list's rows, fainter towards the last, since nobody knows how many come.
fn rows_to_come(cx: &App) -> Vec<Div> {
    use gpui_kit::ParentElement as _;
    let is_touched = crate::contract::os().facts().touch_first;
    let (tall, title, caption) = match is_touched {
        true => (56., 15., 12.),
        false => (40., 13., 11.),
    };
    let row = |at: usize| {
        let share = |at: usize| SHARES[at % SHARES.len()];
        ruled(tall, cx)
            .opacity(1. - at as f32 / ROWS as f32)
            .child(bar(TITLE * share(at), title, cx))
            .child(bar(CAPTION * share(at + 2), caption, cx))
    };
    (0..ROWS).map(row).collect()
}

fn down_the_pane() -> Div {
    div().size_full().overflow_hidden().flex().flex_col()
}

/// A view on its way, whatever it is, laid out as the views lay themselves out: its title, where the
/// shell draws none over it, then a list's rows.
fn a_view_to_come(cx: &App) -> Div {
    use gpui_kit::ParentElement as _;
    let is_titled_here = !crate::contract::os().facts().touch_first;
    let heading = is_titled_here.then(|| ruled(48., cx).child(bar(TITLE, 16., cx)));
    let shapes = down_the_pane().children(heading);
    shapes.children(rows_to_come(cx))
}

fn a_frame_to_come(layout: FrameLayout) -> fn(&App) -> Div {
    use gpui_kit::ParentElement as _;
    match layout {
        FrameLayout::Fill => |cx| down_the_pane().children(rows_to_come(cx)),
        FrameLayout::Flow | FrameLayout::Fit => |cx| div().p_2().child(bar(TITLE, 12., cx)),
    }
}

/// What a pane draws where its view is not: the shapes of a view on its way, or why there is none —
/// named, with Try again where nothing else brings it.
/// Compared: the seat notifies only when the words move.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Standin {
    pub title: Option<Phrase>,
    /// Why there is no view; of a load its stage, which a screen reader is told and nobody sees.
    pub words: Phrase,
    pub loading: bool,
    pub retry: bool,
    pub report: Option<String>,
}

/// Why a view stopped, as its frame draws it until one is there again; drawn anew as any of it moves.
#[derive(Clone, PartialEq)]
pub(crate) struct Stop {
    pub(super) why: Standin,
    pub(super) asks_again: bool,
    pub(super) report: Option<super::report::Progress>,
    pub(super) offers_the_ticket: bool,
}

impl Stop {
    pub(crate) fn element(&self, seat: gpui_kit::Entity<Seat>, cx: &gpui_kit::App) -> AnyElement {
        self.why.element(seat, cx)
    }
}

impl From<Phrase> for Standin {
    fn from(words: Phrase) -> Self {
        Standin {
            title: None,
            words,
            loading: false,
            retry: false,
            report: None,
        }
    }
}

impl From<&Failure> for Standin {
    fn from(failure: &Failure) -> Self {
        Standin {
            title: Some(failure.title()),
            retry: !failure.asks_again_by_itself(),
            report: match failure {
                Failure::Trapped(stopped) | Failure::Wire(stopped) => Some(stopped.vm_dump.clone()),
                _ => None,
            },
            ..Standin::from(failure.said())
        }
    }
}

impl From<&Slot> for Standin {
    fn from(stage: &Slot) -> Self {
        Standin::on_its_way(match stage {
            Slot::Fetching { .. } => phrase!(fetching_screen),
            Slot::Compiling => phrase!(getting_screen_ready),
            Slot::Listed => OPENING,
            _ => phrase!(loading_screen),
        })
    }
}

impl Standin {
    fn on_its_way(stage: Phrase) -> Self {
        Standin {
            loading: true,
            ..Standin::from(stage)
        }
    }

    /// `shapes`, which stand for a view on its way: unseen until that is a wait, and the load's stage
    /// said in their place to a screen reader. No `seat` is there before the first draw of its page.
    fn told_by(
        &self,
        shapes: impl Fn(&App) -> Div + 'static,
        seat: Option<&Seat>,
        wait: Option<&Wait>,
        cx: &App,
    ) -> AnyElement {
        use gpui_kit::StatefulInteractiveElement as _;
        use gpui_kit::accesskit::Live;
        use gpui_kit::prelude::FluentBuilder as _;
        use gpui_kit::{InteractiveElement as _, ParentElement as _, Role};
        const STAGE: &str = "view-loading-stage";
        let said = self.words.said(Tongue::of(cx));
        let stage = crate::a11y::live(div().id(STAGE), Role::Status, Live::Polite, said)
            .when_some(seat, |stage, seat| {
                let program = seat.program();
                stage.accessibility_id(crate::render::in_view(program, STAGE.to_owned()))
            })
            .size_full()
            .child(crate::motion::pulses(shapes));
        #[cfg(test)]
        let stage = {
            use gpui_kit::test::TestSupportExt as _;
            stage.test_support()
        };
        crate::motion::once_it_is_a_wait(div().size_full().child(stage), wait)
    }

    fn in_its_pane(&self, seat: Option<&Seat>, cx: &App) -> AnyElement {
        use gpui_kit::{InteractiveElement as _, ParentElement as _};
        let pane = seat.map_or_else(|| "on-its-way".into(), Seat::ax_mark);
        let shapes = self.told_by(a_view_to_come, seat, seat.map(Seat::waits), cx);
        div().id(pane).size_full().child(shapes).into_any_element()
    }

    /// What a pane draws of a view that runs and has drawn nothing yet, or whose `seat` is to come.
    pub fn before_it_draws(seat: Option<&Seat>, cx: &App) -> AnyElement {
        Standin::on_its_way(OPENING).in_its_pane(seat, cx)
    }

    /// What a frame draws where `seat`'s view is on its way: a list's rows down the box it fills, under
    /// the title its embedder draws, or one line where it stands as tall as its view, which may be no
    /// taller.
    pub fn in_its_frame(&self, layout: FrameLayout, seat: &Seat, cx: &App) -> AnyElement {
        self.told_by(a_frame_to_come(layout), Some(seat), Some(seat.waits()), cx)
    }

    pub(crate) fn before_its_frame_wakes(layout: FrameLayout, wait: &Wait, cx: &App) -> AnyElement {
        Standin::on_its_way(OPENING).told_by(a_frame_to_come(layout), None, Some(wait), cx)
    }

    /// THE ONE STAND-IN every pane draws where its view is not, native, so
    /// it draws before any wasm exists: a view on its way stands as its
    /// shapes, from the top of the full pane it will take, so nothing
    /// moves when it seats, and a failed one
    /// says what failed and why in the pane's middle, as the design crate's
    /// empty state does. Try again asks
    /// the seat's view for again (`retry`) and so turns the seat; a failure
    /// that asks again by itself offers none.
    pub fn element(
        &self,
        entity: gpui_kit::Entity<Seat>,
        cx: &gpui_kit::App,
    ) -> gpui_kit::AnyElement {
        use crate::a11y::Patch;
        use gpui_kit::accesskit::Live;
        use gpui_kit::component::ActiveTheme as _;
        use gpui_kit::component::Disableable as _;
        use gpui_kit::component::button::Button;
        use gpui_kit::prelude::FluentBuilder as _;
        use gpui_kit::{
            FontWeight, InteractiveElement as _, ParentElement as _, Role,
            StatefulInteractiveElement as _,
        };
        let seat = entity.read(cx);
        if self.loading {
            return self.in_its_pane(Some(seat), cx);
        }
        let Standin {
            title,
            words,
            loading: _,
            retry: offers_retry,
            report: _,
        } = self.clone();
        let t = Tongue::of(cx);
        let title = title.map(|title| title.said(t));
        let words = words.said(t);
        let asks_again = seat.asks_again();
        let says_retry = match asks_again {
            true => TRYING_AGAIN.said(t),
            false => TRY_AGAIN.said(t),
        };
        let network = seat.network();
        let program = seat.program();
        let instance = seat.instance();
        let ticket = seat.ticket().map(|ticket| {
            (
                ticket.progress.clone(),
                ticket.header().to_owned(),
                ticket.diagnostics().to_owned(),
            )
        });
        let offers_the_ticket = seat.offers_the_ticket();
        let alert_label = match &title {
            Some(title) => Words::joined([title.clone(), words.clone()], ": "),
            None => words.clone(),
        };
        const RETRY: &str = "view-retry";
        const UNAVAILABLE: &str = "view-unavailable";
        let reason = div()
            .id("view-standin")
            .max_w_full()
            .max_h_full()
            .flex()
            .flex_col()
            .items_center()
            .gap_3();
        let why = crate::a11y::live(
            div().id(UNAVAILABLE),
            Role::Alert,
            Live::Assertive,
            alert_label,
        )
        .accessibility_id(crate::render::in_view(program, UNAVAILABLE.to_owned()))
        .max_w_full()
        .flex()
        .flex_col()
        .items_center()
        .gap(px(4.))
        .text_center()
        .children(title.map(|title| {
            div()
                .text_size(px(13.5))
                .font_weight(FontWeight::MEDIUM)
                .child(title)
        }))
        .child(
            div()
                .max_w(px(280.))
                .text_size(px(12.))
                .text_color(cx.theme().muted_foreground)
                .child(words),
        );
        #[cfg(test)]
        let why = {
            use gpui_kit::test::TestSupportExt as _;
            why.test_support()
        };
        let reason = reason
            .child(why)
            .children(offers_retry.then(|| {
                let button = Button::new(RETRY)
                    .accessibility_id(crate::render::in_view(program, RETRY.to_owned()))
                    .label(says_retry.clone())
                    .outline()
                    .disabled(asks_again)
                    .map(|button| Patch::default().live(Live::Polite).on(button))
                    .on_click(crate::haptics::answered(move |_, _, cx| {
                        cx.stop_propagation();
                        retry(&network, program, instance);
                    }));
                crate::a11y::inspected(div().id(RETRY).child(button), move || {
                    pressed(says_retry.clone())
                })
            }))
            .children(ticket.map(|(progress, header, diagnostics)| {
                let error = match &progress {
                    super::report::Progress::Failed(error) => Some(error.said(t)),
                    _ => None,
                };
                let confirming = progress == super::report::Progress::Confirming;
                let copied = format!("{header}\n\n{diagnostics}");
                let preview = confirming.then(|| {
                    div()
                        .flex()
                        .flex_col()
                        .min_h(px(0.))
                        .gap_2()
                        .child(
                            crate::a11y::words("view-report-header", Words::as_is(header))
                                .in_view(program),
                        )
                        .child(
                            div()
                                .id("view-report-diagnostics")
                                .min_h(px(0.))
                                .overflow_y_scroll()
                                .p_2()
                                .bg(cx.theme().muted)
                                .font_family(crate::fonts::FAMILY_MONO)
                                .child(
                                    crate::a11y::words(
                                        "view-report-diagnostics-text",
                                        Words::as_is(diagnostics),
                                    )
                                    .in_view(program),
                                ),
                        )
                });
                let cancel = confirming.then(|| {
                    let entity = entity.clone();
                    let says = say!(t, cancel);
                    let button = Button::new("view-report-cancel")
                        .accessibility_id(crate::render::in_view(
                            program,
                            "view-report-cancel".into(),
                        ))
                        .label(says.clone())
                        .outline()
                        .on_click(crate::haptics::answered(move |_, _, cx| {
                            cx.stop_propagation();
                            entity.update(cx, |seat, cx| seat.cancel_ticket(cx));
                        }));
                    crate::a11y::inspected(
                        div().id("view-report-cancel").child(button),
                        move || pressed(says.clone()),
                    )
                });
                div()
                    .flex()
                    .flex_col()
                    .min_h(px(0.))
                    .gap_2()
                    .children(offers_the_ticket.then(|| {
                        crate::a11y::words(
                            "view-report-disclosure",
                            say!(t, sends_app_version_view_error),
                        )
                        .in_view(program)
                    }))
                    .children(preview)
                    .child({
                        let said = progress.said(t);
                        let button = Button::new("view-report")
                            .accessibility_id(crate::render::in_view(program, "view-report".into()))
                            .label(said.clone())
                            .disabled(!progress.can_press())
                            .map(|button| Patch::default().live(Live::Polite).on(button))
                            .on_click(crate::haptics::answered(move |_, _, cx| {
                                cx.stop_propagation();
                                entity.update(cx, |seat, cx| seat.submit_ticket(cx));
                            }));
                        let submit = crate::a11y::inspected(
                            div().id("view-report").child(button),
                            move || pressed(said.clone()),
                        );
                        let copy = CopyDiagnostics {
                            program,
                            text: copied,
                        };
                        div()
                            .flex()
                            .gap_2()
                            .children(offers_the_ticket.then_some(submit))
                            .children(cancel)
                            .child(copy)
                    })
                    .children(error.map(|error| {
                        let id = "view-report-error";
                        crate::a11y::live(div().id(id), Role::Alert, Live::Assertive, error.clone())
                            .accessibility_id(crate::render::in_view(program, id.to_owned()))
                            .child(error)
                    }))
            }));
        #[cfg(test)]
        let reason = {
            use gpui_kit::test::TestSupportExt as _;
            reason.test_support()
        };
        div()
            .id(seat.ax_mark())
            .size_full()
            .flex()
            .flex_col()
            .p_4()
            .items_center()
            .justify_center()
            .child(reason)
            .into_any_element()
    }
}

#[derive(gpui_kit::IntoElement)]
struct CopyDiagnostics {
    program: &'static str,
    text: String,
}

impl gpui_kit::RenderOnce for CopyDiagnostics {
    fn render(
        self,
        window: &mut gpui_kit::Window,
        cx: &mut gpui_kit::App,
    ) -> impl gpui_kit::IntoElement {
        use gpui_kit::accesskit::Live;
        use gpui_kit::component::{ActiveTheme as _, button::Button};
        use gpui_kit::{
            InteractiveElement as _, ParentElement as _, Role, StatefulInteractiveElement as _,
            Styled as _, div, px,
        };
        const COPY: &str = "view-report-copy";
        const COPIED: &str = "view-report-copied";
        let Self { program, text } = self;
        let t = Tongue::of(cx);
        let says = say!(t, copy_diagnostics);
        let copies = crate::copies::Copies::of(&COPIED.into(), window, cx);
        let (times, said) = (copies.times(cx), copies.said(cx));
        let shown = copies.word_over(says.clone(), cx.theme().danger, cx);
        let button = Button::new(COPY)
            .accessibility_id(crate::render::in_view(program, COPY.into()))
            .accessibility_label(says.clone())
            .child(shown)
            .outline()
            .on_click(crate::haptics::answered(move |_, _, cx| {
                cx.stop_propagation();
                copies.copy(text.clone(), cx, |_, _| {});
            }));
        let told = (times > 0).then(|| {
            let told = div()
                .id((COPIED, times))
                .absolute()
                .size(px(1.))
                .overflow_hidden();
            crate::a11y::live(told, Role::Status, Live::Polite, said)
                .accessibility_id(crate::render::in_view(program, COPIED.into()))
        });
        crate::a11y::inspected(div().id(COPY).relative().child(button), move || {
            pressed(says.clone())
        })
        .children(told)
    }
}

pub(super) fn pressed(label: Words) -> crate::a11y::Native {
    crate::a11y::Native {
        role: Some(gpui_kit::Role::Button),
        label: Some(label.into()),
        ..Default::default()
    }
}
