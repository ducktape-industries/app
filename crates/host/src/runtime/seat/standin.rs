//! What a seat draws where its view is not: the load's stage over a
//! skeleton, once it takes long enough to be a wait (`LOADING_DELAY`), or why there
//! is none, with Try again where nothing else brings it.
use super::*;
use ducktape_locale::{Both, Phrase, Tongue, Words, phrase};
use gpui_kit::{
    Animation, AnimationClock, AnimationExt as _, AnyElement, Div, IntoElement as _, LOADING_DELAY,
    Styled as _, ease_in_out,
};

pub(super) const TRY_AGAIN: Both<&str> = Both::new("Try again", "다시 시도");
const TRYING_AGAIN: Both<&str> = Both::new("Trying again…", "다시 시도하는 중…");

/// `standin` unseen on `clock` for as long as gpui leaves any load unsaid, so a view that comes
/// sooner takes its empty pane and no skeleton flashes ahead of it; then faded in.
fn once_it_is_a_wait(standin: Div, clock: &AnimationClock) -> AnyElement {
    let unseen = Animation::new(LOADING_DELAY).with_steps(1).essential();
    let comes = Animation::new(crate::motion::FADE.duration).with_easing(ease_in_out);
    let shown = |leg: usize, at: f32| if leg == 0 { 0. } else { at };
    standin
        .with_animations("wait", vec![unseen, comes], move |standin, leg, at| {
            standin.opacity(shown(leg, at))
        })
        .on_clock(clock)
        .into_any_element()
}

/// What a pane draws where its view is not: the load's stage over a skeleton
/// of a view, or why there is none — named, with Try again where nothing else brings it.
/// Compared: the seat notifies only when the words move.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Standin {
    pub title: Option<Both<&'static str>>,
    pub words: Phrase,
    /// What a screen reader is told of it: a load's stage, which goes on, without how far it has come.
    pub told: Phrase,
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
            told: words.clone(),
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
        let words = stage_words(stage);
        let told = match stage {
            Slot::Fetching { .. } => phrase("Fetching the screen…", "화면을 받는 중…"),
            _ => words.clone(),
        };
        Standin {
            told,
            loading: true,
            ..Standin::from(words)
        }
    }
}

fn stage_words(slot: &Slot) -> Phrase {
    let size = |bytes: u64| match bytes < 1_000_000 {
        true => format!("{} KB", bytes.div_ceil(1000)),
        false => format!("{:.1} MB", bytes as f64 / 1e6),
    };
    match slot {
        Slot::Fetching {
            received,
            total: Some(total),
        } => {
            let (received, total) = (size(*received), size(*total));
            phrase(
                format!("Fetching the screen · {received} of {total}"),
                format!("화면을 받는 중 · {total} 중 {received}"),
            )
        }
        Slot::Fetching { received, .. } => phrase(
            format!("Fetching the screen · {}", size(*received)),
            format!("화면을 받는 중 · {}", size(*received)),
        ),
        Slot::Listed => phrase("Opening the screen…", "화면을 여는 중…"),
        Slot::Compiling => phrase("Getting the screen ready…", "화면을 준비하는 중…"),
        _ => phrase("Loading the screen…", "화면을 불러오는 중…"),
    }
}

impl Standin {
    /// How far the load has come, which a screen reader is told as it moves on.
    fn stage(&self, program: &str, t: Tongue) -> AnyElement {
        use gpui_kit::StatefulInteractiveElement as _;
        use gpui_kit::accesskit::Live;
        use gpui_kit::{InteractiveElement as _, ParentElement as _, Role, div};
        const STAGE: &str = "view-loading-stage";
        let is_said_as_drawn = self.words.of(t) == self.told.of(t);
        let drawn = match is_said_as_drawn {
            true => div(),
            false => crate::a11y::said_otherwise(div()),
        };
        let stage = crate::a11y::live(
            div().id(STAGE),
            Role::Status,
            Live::Polite,
            self.told.of(t).clone(),
        )
        .accessibility_id(crate::render::in_view(program, STAGE.to_owned()))
        .child(drawn.child(self.words.of(t).clone()));
        #[cfg(test)]
        let stage = {
            use gpui_kit::test::TestSupportExt as _;
            stage.test_support()
        };
        stage.into_any_element()
    }

    /// What a frame draws where `seat`'s view is on its way: the load's stage alone, for a frame
    /// may be no taller than a line, and unseen until it is a wait as a pane's is.
    pub(crate) fn in_its_frame(&self, seat: &Seat, cx: &gpui_kit::App) -> AnyElement {
        use gpui_kit::component::ActiveTheme as _;
        use gpui_kit::{ParentElement as _, div, px};
        let line = div()
            .p_2()
            .text_size(px(12.))
            .text_color(cx.theme().muted_foreground)
            .child(self.stage(seat.program(), Tongue::of(cx)));
        once_it_is_a_wait(line, seat.waits())
    }

    /// THE ONE STAND-IN every pane draws where its view is not, native, so
    /// it draws before any wasm exists: a loading view says its stage over
    /// a skeleton laid out as a view lays itself out — a heading, then
    /// rows, from the top of the full pane the view will take, so nothing
    /// moves when it seats, and unseen until it is a wait — and a failed one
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
            FontWeight, InteractiveElement as _, IntoElement as _, ParentElement as _, Role,
            StatefulInteractiveElement as _, Styled as _, div, px, relative,
        };
        let Standin {
            title,
            words,
            told: _,
            loading,
            retry: offers_retry,
            report: _,
        } = self.clone();
        let t = Tongue::of(cx);
        let title = title.map(|title| title.said(t));
        let words = words.of(t).clone();
        let seat = entity.read(cx);
        let asks_again = seat.asks_again();
        let says_retry = match asks_again {
            true => TRYING_AGAIN.said(t),
            false => TRY_AGAIN.said(t),
        };
        let network = seat.network();
        let program = seat.program();
        let instance = seat.instance();
        let mark = seat.ax_mark();
        let ticket = seat.ticket().filter(|_| !loading).map(|ticket| {
            (
                ticket.progress.clone(),
                ticket.header().to_owned(),
                ticket.diagnostics().to_owned(),
            )
        });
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
            .gap_2();
        let reason = match loading {
            true => reason,
            false => reason.items_center().gap_3(),
        };
        let said = match loading {
            true => self.stage(program, t),
            false => {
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
                why.into_any_element()
            }
        };
        let reason = reason
            .child(said)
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
                crate::a11y::inspected(div().id(RETRY).child(button), move || pressed(says_retry.clone()))
            }))
            .children(ticket.map(|(progress, header, diagnostics)| {
                let error = match &progress {
                    super::report::Progress::Failed(error) => Some(error.of(t).clone()),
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
                        .child(crate::a11y::words("view-report-header", Words::as_is(header)).in_view(program))
                        .child(
                            div()
                                .id("view-report-diagnostics")
                                .min_h(px(0.))
                                .overflow_y_scroll()
                                .p_2()
                                .bg(cx.theme().muted)
                                .font_family(crate::fonts::FAMILY_MONO)
                                .child(
                                    crate::a11y::words("view-report-diagnostics-text", Words::as_is(diagnostics))
                                        .in_view(program),
                                ),
                        )
                });
                let cancel = confirming.then(|| {
                    let entity = entity.clone();
                    let says = t.says("Cancel", "취소");
                    let button = Button::new("view-report-cancel")
                        .accessibility_id(crate::render::in_view(program, "view-report-cancel".into()))
                        .label(says.clone())
                        .outline()
                        .on_click(crate::haptics::answered(move |_, _, cx| {
                            cx.stop_propagation();
                            entity.update(cx, |seat, cx| seat.cancel_ticket(cx));
                        }));
                    crate::a11y::inspected(div().id("view-report-cancel").child(button), move || {
                        pressed(says.clone())
                    })
                });
                div()
                    .flex()
                    .flex_col()
                    .min_h(px(0.))
                    .gap_2()
                    .child(crate::a11y::words(
                        "view-report-disclosure",
                        t.says(
                            "Sends the app version, view error and VM diagnostics to duckpond when this network links to it, or else to #qa on this network.",
                            "앱 버전과 화면 오류, VM 진단 내용을 보냅니다. 이 네트워크가 duckpond와 이어져 있으면 duckpond로, 아니면 이 네트워크의 #qa로 갑니다.",
                        ),
                    ).in_view(program))
                    .children(preview)
                    .child({
                        let said = progress.label().said(t);
                        let button = Button::new("view-report")
                            .accessibility_id(crate::render::in_view(program, "view-report".into()))
                            .label(said.clone())
                            .disabled(!progress.can_press())
                            .map(|button| Patch::default().live(Live::Polite).on(button))
                            .on_click(crate::haptics::answered(move |_, _, cx| {
                                cx.stop_propagation();
                                entity.update(cx, |seat, cx| seat.submit_ticket(cx));
                            }));
                        let submit =
                            crate::a11y::inspected(div().id("view-report").child(button), move || {
                                pressed(said.clone())
                            });
                        let copy = CopyDiagnostics {
                            program,
                            text: copied,
                        };
                        div().flex().gap_2().child(submit).children(cancel).child(copy)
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
        let pane = div().id(mark).size_full().flex().flex_col().p_4();
        if !loading {
            return pane
                .items_center()
                .justify_center()
                .child(reason)
                .into_any_element();
        }
        let faint = gpui_kit::hsla(0., 0., 0.5, 0.14);
        let bar = |width: f32, height: f32| div().w(relative(width)).h(px(height)).bg(faint);
        let skeleton = div()
            .size_full()
            .flex()
            .flex_col()
            .gap_3()
            .child(bar(0.3, 22.))
            .child(div().text_size(px(12.)).opacity(0.7).child(reason))
            .children([0.9, 0.7, 0.8, 0.55, 0.85, 0.65].map(|width| bar(width, 14.)));
        pane.child(once_it_is_a_wait(skeleton, seat.waits()))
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
        use gpui_kit::component::button::Button;
        use gpui_kit::{
            InteractiveElement as _, ParentElement as _, Role, StatefulInteractiveElement as _,
            Styled as _, div, px,
        };
        const COPY: &str = "view-report-copy";
        const COPIED: &str = "view-report-copied";
        let Self { program, text } = self;
        let t = Tongue::of(cx);
        let (says, copied) = (
            t.says("Copy diagnostics", "진단 내용 복사"),
            t.says("Copied", "복사됨"),
        );
        let copies = window.use_keyed_state(COPIED, cx, |_, _| 0_u64);
        let times = *copies.read(cx);
        let done = crate::a11y::said_otherwise(div().child(copied.clone()));
        let shown =
            crate::motion::done_for_a_moment(times, div().child(done), div().child(says.clone()));
        let button = Button::new(COPY)
            .accessibility_id(crate::render::in_view(program, COPY.into()))
            .accessibility_label(says.clone())
            .child(shown)
            .outline()
            .on_click(crate::haptics::answered(move |_, _, cx| {
                cx.stop_propagation();
                cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(text.clone()));
                copies.update(cx, |times, cx| {
                    *times += 1;
                    cx.notify()
                });
            }));
        let told = (times > 0).then(|| {
            let told = div()
                .id((COPIED, times))
                .absolute()
                .size(px(1.))
                .overflow_hidden();
            crate::a11y::live(told, Role::Status, Live::Polite, copied)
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
