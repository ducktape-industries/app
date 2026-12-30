//! What a seat draws where its view is not: of a view on its way, once that is a wait, the step that brings
//! it in its first row, by name and with how much of it is here, over the shapes of what comes; or why there
//! is none, with Try again where nothing else brings it. What a view marks busy goes on with that `Wait`, so
//! shapes stand from the press until what was asked for.
use super::*;
use crate::motion::Wait;
use ducktape_locale::{Phrase, Tongue, Words};
use gpui_kit::{AnyElement, App, Div, IntoElement as _, Styled as _, div, px, relative};
use view_wire::methods::FrameLayout;

pub(super) const TRY_AGAIN: Phrase = crate::sentences::try_again;
const TRYING_AGAIN: Phrase = crate::sentences::trying_again;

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

fn a_list_to_come(cx: &App) -> Div {
    use gpui_kit::ParentElement as _;
    down_the_pane().children(rows_to_come(cx))
}

fn a_frame_to_come(layout: FrameLayout) -> Div {
    use gpui_kit::ParentElement as _;
    let shapes: fn(&App) -> Div = match layout {
        FrameLayout::Fill => a_list_to_come,
        FrameLayout::Flow | FrameLayout::Fit => |cx| div().p_2().child(bar(TITLE, 12., cx)),
    };
    div().size_full().child(crate::motion::pulses(shapes))
}

/// What brings a view on its way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// Its code comes from the network: how much of it is here, in percent, once the network said its size.
    Downloading(Option<u8>),
    /// Its code is on this device.
    Opening,
}

impl From<&Slot> for Step {
    fn from(stage: &Slot) -> Self {
        let &Slot::Fetching { received, total } = stage else {
            return Step::Opening;
        };
        match total {
            Some(total) if total <= received => Step::Opening,
            total => Step::Downloading(total.map(|total| (received * 100 / total) as u8)),
        }
    }
}

impl Step {
    fn of_a_screen(self) -> Phrase {
        match self {
            Step::Downloading(_) => phrase!(downloading_screen),
            Step::Opening => phrase!(opening_screen),
        }
    }

    fn of(self, view: Words, t: Tongue) -> Words {
        match self {
            Step::Downloading(_) => say!(t, downloading_view, view),
            Step::Opening => say!(t, opening_view, view),
        }
    }

    /// The first row of a view on its way: `said`, what of it is here, and the row's own rule filled as far.
    fn row(self, said: Words, cx: &App) -> Div {
        use gpui_kit::ParentElement as _;
        use gpui_kit::component::ActiveTheme as _;
        let theme = cx.theme();
        let (tall, size) = match crate::contract::os().facts().touch_first {
            true => (56., design::type_scale::touch::BODY),
            false => (48., design::type_scale::BODY),
        };
        let line = div().flex().items_baseline().gap(px(12.));
        let line = line.text_size(px(size as f32));
        let line = line.child(div().flex_1().min_w_0().truncate().child(said));
        let row = |line: Div| ruled(tall, cx).relative().child(line);
        let Step::Downloading(Some(percent)) = self else {
            return row(line);
        };
        let here = div().flex_none().text_color(theme.muted_foreground);
        let filled = div().absolute().left_0().bottom(px(-1.)).h(px(2.));
        let filled = filled.w(relative(f32::from(percent) / 100.));
        row(line.child(here.child(Words::as_is(format!("{percent}%")))))
            .child(filled.bg(theme.foreground))
    }
}

/// What a pane draws where its view is not: the shapes of a view on its way, or why there is none —
/// named, with Try again where nothing else brings it.
/// Compared: the seat notifies only when the words move.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Standin {
    pub title: Option<Phrase>,
    /// Why there is no view; of a load, the step that brings it.
    pub words: Phrase,
    pub loading: Option<Step>,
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
            loading: None,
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
        Standin::on_its_way(stage.into())
    }
}

impl Standin {
    fn on_its_way(step: Step) -> Self {
        Standin {
            loading: Some(step),
            ..Standin::from(step.of_a_screen())
        }
    }

    pub fn loads(&self) -> bool {
        self.loading.is_some()
    }

    /// `drawn`, which stands for a view on its way: unseen until that is a wait, and `said` in its place
    /// to a screen reader, under `program`'s name where whoever draws it knows one.
    fn told_by(said: Words, drawn: Div, program: Option<&str>, wait: Option<&Wait>) -> AnyElement {
        use gpui_kit::StatefulInteractiveElement as _;
        use gpui_kit::accesskit::Live;
        use gpui_kit::prelude::FluentBuilder as _;
        use gpui_kit::{InteractiveElement as _, ParentElement as _, Role};
        const STAGE: &str = "view-loading-stage";
        let stage = crate::a11y::live(div().id(STAGE), Role::Status, Live::Polite, said)
            .when_some(program, |stage, program| {
                stage.accessibility_id(crate::render::in_view(program, STAGE.to_owned()))
            })
            .size_full()
            .child(drawn);
        #[cfg(test)]
        let stage = {
            use gpui_kit::test::TestSupportExt as _;
            stage.test_support()
        };
        crate::motion::once_it_is_a_wait(div().size_full().child(stage), wait)
    }

    /// `step` in the first row, by the name of the program whose `view` it is, and under it the shapes of
    /// a list, which is what most views open on.
    fn down_from_the_step(
        step: Step,
        view: Option<(&crate::runtime::Network, &str)>,
        wait: Option<&Wait>,
        cx: &App,
    ) -> AnyElement {
        use gpui_kit::ParentElement as _;
        let t = Tongue::of(cx);
        let said = match view {
            Some((network, program)) => step.of(network.label(program).said(t), t),
            None => step.of_a_screen().said(t),
        };
        let shapes = div().flex_1().min_h(px(0.));
        let shapes = shapes.child(crate::motion::pulses(a_list_to_come));
        let drawn = down_the_pane().child(step.row(said.clone(), cx));
        Self::told_by(
            said,
            drawn.child(shapes),
            view.map(|(_, program)| program),
            wait,
        )
    }

    fn named(step: Step, seat: &Seat, cx: &App) -> AnyElement {
        let network = seat.network();
        let view = Some((&*network, seat.program()));
        Self::down_from_the_step(step, view, Some(seat.waits()), cx)
    }

    fn in_its_pane(step: Step, seat: &Seat, cx: &App) -> AnyElement {
        use gpui_kit::{InteractiveElement as _, ParentElement as _};
        let pane = div().id(seat.ax_mark()).size_full();
        pane.child(Self::named(step, seat, cx)).into_any_element()
    }

    /// What a pane draws of a view that runs and has drawn nothing yet.
    pub fn before_it_draws(seat: &Seat, cx: &App) -> AnyElement {
        Self::in_its_pane(Step::Opening, seat, cx)
    }

    /// What a page draws until its seat is there: the rows it draws of the seat's load, so nothing moves
    /// as that comes. No `view` is known while the network has yet to say which one the page shows.
    pub fn before_its_seat(view: Option<(&crate::runtime::Network, &str)>, cx: &App) -> AnyElement {
        use gpui_kit::{InteractiveElement as _, ParentElement as _};
        let rows = Self::down_from_the_step(Step::Opening, view, None, cx);
        div()
            .id("on-its-way")
            .size_full()
            .child(rows)
            .into_any_element()
    }

    /// What a frame draws where `seat`'s view is on its way: a list's rows down the box it fills, under
    /// the title its embedder draws, or one line where it stands as tall as its view, which may be no
    /// taller. A download is named where a row of words fits, since that wait is the long one.
    pub fn in_its_frame(&self, layout: FrameLayout, seat: &Seat, cx: &App) -> AnyElement {
        if let (Some(step @ Step::Downloading(_)), FrameLayout::Fill) = (self.loading, layout) {
            return Self::named(step, seat, cx);
        }
        let said = self.words.said(Tongue::of(cx));
        Self::told_by(
            said,
            a_frame_to_come(layout),
            Some(seat.program()),
            Some(seat.waits()),
        )
    }

    pub(crate) fn before_its_frame_wakes(layout: FrameLayout, wait: &Wait, cx: &App) -> AnyElement {
        let said = Step::Opening.of_a_screen().said(Tongue::of(cx));
        Self::told_by(said, a_frame_to_come(layout), None, Some(wait))
    }

    /// THE ONE STAND-IN every pane draws where its view is not, native, so
    /// it draws before any wasm exists: a view on its way says its step
    /// over its shapes, from the top of the full pane it will take, so
    /// nothing moves when it seats, and a failed one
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
        if let Some(step) = self.loading {
            return Self::in_its_pane(step, seat, cx);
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
