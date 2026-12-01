//! What a seat draws where its view is not: the load's stage over a
//! skeleton, or why there is none, with Retry where a retry helps.
use super::*;

/// What a pane draws where its view is not: the load's stage over a skeleton
/// of a view, or why there is none — named, with Retry where a retry helps.
/// Compared: the seat notifies only when the words move.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Standin {
    pub title: Option<&'static str>,
    pub words: String,
    pub loading: bool,
    pub retry: bool,
    pub report: Option<String>,
}

impl From<String> for Standin {
    fn from(words: String) -> Self {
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
            words: failure.to_string(),
            loading: false,
            retry: true,
            report: match failure {
                Failure::Trapped(stopped) | Failure::Wire(stopped) => Some(stopped.vm_dump.clone()),
                _ => None,
            },
        }
    }
}

pub(super) fn stage_words(slot: &Slot) -> String {
    let size = |bytes: u64| match bytes < 1_000_000 {
        true => format!("{} KB", bytes.div_ceil(1000)),
        false => format!("{:.1} MB", bytes as f64 / 1e6),
    };
    match slot {
        Slot::Fetching {
            received,
            total: Some(total),
        } => format!(
            "Fetching the view — {} of {}",
            size(*received),
            size(*total)
        ),
        Slot::Fetching { received, .. } => format!("Fetching the view — {}", size(*received)),
        Slot::Listed(_) => "Opening the view…".into(),
        Slot::Compiling(_) => "Compiling the view…".into(),
        _ => "Loading the view…".into(),
    }
}

impl Standin {
    /// THE ONE STAND-IN every pane draws where its view is not, native, so
    /// it draws before any wasm exists: a loading view says its stage over
    /// a skeleton laid out as a view lays itself out — a heading, then
    /// rows, from the top of the full pane the view will take, so nothing
    /// moves when it seats — and a failed one says what failed, why, and
    /// offers Retry, which asks the seat's view for again (`retry`) and so
    /// turns the seat.
    pub fn element(
        &self,
        entity: gpui_kit::Entity<Seat>,
        cx: &gpui_kit::App,
    ) -> gpui_kit::AnyElement {
        use gpui_kit::component::ActiveTheme as _;
        use gpui_kit::component::Disableable as _;
        use gpui_kit::component::button::Button;
        use gpui_kit::{
            FontWeight, InteractiveElement as _, IntoElement as _, ParentElement as _, Role,
            StatefulInteractiveElement as _, Styled as _, div, px, relative,
        };
        let Standin {
            title,
            words,
            loading,
            retry: offers_retry,
            report: _,
        } = self.clone();
        let seat = entity.read(cx);
        let network = seat.network();
        let program = seat.program();
        let instance = seat.instance();
        let mark = seat.ax_mark();
        let ticket = seat.ticket().map(|ticket| {
            (
                ticket.progress.clone(),
                ticket.header().to_owned(),
                ticket.diagnostics().to_owned(),
            )
        });
        let (id, words_id) = match loading {
            true => ("view-loading", "view-loading-stage"),
            false => ("view-unavailable", "view-unavailable-reason"),
        };
        let alert_label = match &title {
            Some(title) => format!("{title}: {words}"),
            None => words.clone(),
        };
        const RETRY: &str = "view-retry";
        let reason = div()
            .id(id)
            .max_w_full()
            .max_h_full()
            .flex()
            .flex_col()
            .gap_2();
        let reason = match loading {
            true => reason,
            false => crate::a11y::live(
                reason,
                Role::Alert,
                gpui_kit::accesskit::Live::Assertive,
                alert_label,
            )
            .accessibility_id(crate::render::in_view(program, id.to_owned())),
        };
        let reason = reason
            .children(title.map(|title| {
                div()
                    .font_weight(FontWeight::MEDIUM)
                    .child(crate::a11y::words("view-unavailable-title", title).in_view(program))
            }))
            .child(crate::a11y::words(words_id, words).in_view(program))
            .children(offers_retry.then(|| {
                let button = Button::new(RETRY)
                    .accessibility_id(crate::render::in_view(program, RETRY.to_owned()))
                    .label("Retry")
                    .outline()
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        retry(&network, program, instance);
                    });
                crate::a11y::inspected(div().id(RETRY).child(button), || pressed("Retry"))
            }))
            .children(ticket.map(|(progress, header, diagnostics)| {
                let error = match &progress {
                    super::report::Progress::Failed(error) => Some(error.clone()),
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
                        .child(crate::a11y::words("view-report-header", header).in_view(program))
                        .child(
                            div()
                                .id("view-report-diagnostics")
                                .min_h(px(0.))
                                .overflow_y_scroll()
                                .p_2()
                                .rounded(px(4.))
                                .bg(cx.theme().muted)
                                .font_family(crate::fonts::FAMILY_MONO)
                                .child(
                                    crate::a11y::words("view-report-diagnostics-text", diagnostics)
                                        .in_view(program),
                                ),
                        )
                });
                let cancel = confirming.then(|| {
                    let entity = entity.clone();
                    let button = Button::new("view-report-cancel")
                        .accessibility_id(crate::render::in_view(program, "view-report-cancel".into()))
                        .label("Cancel")
                        .outline()
                        .on_click(move |_, _, cx| {
                            cx.stop_propagation();
                            entity.update(cx, |seat, cx| seat.cancel_ticket(cx));
                        });
                    crate::a11y::inspected(div().id("view-report-cancel").child(button), || {
                        pressed("Cancel")
                    })
                });
                div()
                    .flex()
                    .flex_col()
                    .min_h(px(0.))
                    .gap_2()
                    .child(crate::a11y::words(
                        "view-report-disclosure",
                        "Sends the app version, view error and VM diagnostics to duckpond when this network links to it, or else to #qa on this network.",
                    ).in_view(program))
                    .children(preview)
                    .child({
                        let said = progress.label();
                        let button = Button::new("view-report")
                            .accessibility_id(crate::render::in_view(program, "view-report".into()))
                            .label(said)
                            .disabled(!progress.can_press())
                            .on_click(move |_, _, cx| {
                                cx.stop_propagation();
                                entity.update(cx, |seat, cx| seat.submit_ticket(cx));
                            });
                        let submit =
                            crate::a11y::inspected(div().id("view-report").child(button), move || {
                                pressed(said)
                            });
                        let copy = Button::new("view-report-copy")
                            .accessibility_id(crate::render::in_view(
                                program,
                                "view-report-copy".into(),
                            ))
                            .label("Copy diagnostics")
                            .outline()
                            .on_click(move |_, _, cx| {
                                cx.stop_propagation();
                                let item = gpui_kit::ClipboardItem::new_string(copied.clone());
                                cx.write_to_clipboard(item);
                            });
                        let copy =
                            crate::a11y::inspected(div().id("view-report-copy").child(copy), || {
                                pressed("Copy diagnostics")
                            });
                        div().flex().gap_2().child(submit).children(cancel).child(copy)
                    })
                    .children(error.map(|error| {
                        crate::a11y::words("view-report-error", error).in_view(program)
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
        let bar = |width: f32, height: f32| {
            div()
                .w(relative(width))
                .h(px(height))
                .rounded(px(4.))
                .bg(faint)
        };
        pane.gap_3()
            .child(bar(0.3, 22.))
            .child(div().text_size(px(12.)).opacity(0.7).child(reason))
            .children([0.9, 0.7, 0.8, 0.55, 0.85, 0.65].map(|width| bar(width, 14.)))
            .into_any_element()
    }
}

pub(super) fn pressed(label: impl Into<gpui_kit::SharedString>) -> crate::a11y::Native {
    crate::a11y::Native {
        role: Some(gpui_kit::Role::Button),
        label: Some(label.into()),
        ..Default::default()
    }
}
