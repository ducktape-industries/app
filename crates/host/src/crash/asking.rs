//! One stop and what a person does about it: copy what is known of it, or read the report that would go out and send it.
//! Nothing goes before that press, and what goes is what was shown.

use super::{Answer, Road};
use crate::a11y::Patch;
use crate::copies::Copies;
use crate::letters::{Lettered as _, under_this_hand};
use crate::locale::{Tongue, Words};
use design::type_scale::Step;
use gpui_kit::accesskit::Live;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Disableable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, ElementId, EventEmitter, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, Role, SharedString, Stateful, StatefulInteractiveElement as _, Styled as _, Window,
    div, px,
};

const WIDEST: f32 = 440.;
const TALLEST_REPORT: f32 = 260.;

/// The person is done with it.
pub(super) struct Closed;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Progress {
    Ready,
    Shown,
    Sending,
    Answered(Answer),
}

pub struct Asking {
    /// The program whose screen stopped; none for the app itself, which asks at its next start.
    program: Option<&'static str>,
    copied: String,
    report: Option<String>,
    progress: Progress,
}

impl EventEmitter<Closed> for Asking {}

impl Asking {
    pub(crate) fn of_a_screen(program: &'static str, copied: String) -> Self {
        Self {
            program: Some(program),
            copied,
            report: None,
            progress: Progress::Ready,
        }
    }

    pub(super) fn of_the_run_before(copied: String, report: String) -> Self {
        Self {
            program: None,
            copied,
            report: Some(report),
            progress: Progress::Ready,
        }
    }

    /// The report is written, so it can be read and sent.
    pub(crate) fn may_send(&mut self, report: String, cx: &mut Context<Self>) {
        self.report = Some(report);
        cx.notify();
    }

    #[cfg(test)]
    pub(crate) fn progress(&self) -> Progress {
        self.progress
    }

    #[cfg(test)]
    pub(crate) fn copied(&self) -> &str {
        &self.copied
    }

    #[cfg(test)]
    pub(crate) fn has_a_report(&self) -> bool {
        self.report.is_some()
    }

    fn goes_to(&mut self, progress: Progress, cx: &mut Context<Self>) {
        self.progress = progress;
        cx.notify();
    }

    pub(crate) fn show(&mut self, cx: &mut Context<Self>) {
        self.goes_to(Progress::Shown, cx);
    }

    pub(crate) fn cancel(&mut self, cx: &mut Context<Self>) {
        self.goes_to(Progress::Ready, cx);
    }

    pub(super) fn close(&mut self, cx: &mut Context<Self>) {
        cx.emit(Closed);
    }

    /// The report as it is read before it goes, while it has not gone.
    fn shown(&self) -> Option<&String> {
        let is_read = matches!(
            self.progress,
            Progress::Shown | Progress::Sending | Progress::Answered(Answer::NotThrough)
        );
        self.report.as_ref().filter(|_| is_read)
    }

    pub(crate) fn send(&mut self, cx: &mut Context<Self>) {
        let report = self.shown().filter(|_| self.progress != Progress::Sending);
        let (Some(report), Some(road)) = (report.cloned(), cx.try_global::<Road>()) else {
            return;
        };
        let answered = (road.sends)(report);
        self.goes_to(Progress::Sending, cx);
        cx.spawn(async move |this, cx| {
            let answer = answered.await;
            let _ = this.update(cx, |this, cx| this.goes_to(Progress::Answered(answer), cx));
        })
        .detach();
    }

    fn element(&self, part: &str) -> SharedString {
        let is_a_view = self.program.is_some();
        let whose = if is_a_view { "view" } else { "last-time" };
        format!("{whose}-{part}").into()
    }

    /// What assistive technology and a test know the part by.
    fn known_as(&self, part: &str) -> SharedString {
        let element = self.element(part);
        match self.program {
            Some(program) => crate::render::in_view(program, element.to_string()).into(),
            None => element,
        }
    }

    fn button(
        &self,
        part: &str,
        says: Words,
        looks: impl FnOnce(Button) -> Button,
        press: fn(&mut Self, &mut Context<Self>),
        cx: &mut Context<Self>,
    ) -> Stateful<gpui_kit::Div> {
        let pressed = cx.listener(move |this, _, _, cx| {
            cx.stop_propagation();
            press(this, cx);
        });
        let button = Button::new(self.element(part))
            .accessibility_id(self.known_as(part))
            .label(says.clone())
            .map(looks)
            .on_click(crate::haptics::answered(pressed));
        named(div().id(self.element(part)).child(button), says)
    }

    fn copy(&self, window: &mut Window, cx: &mut Context<Self>) -> Stateful<gpui_kit::Div> {
        let says = say!(Tongue::of(cx), copy);
        let copied = self.element("report-copied");
        let copies = Copies::of(&copied, window, cx);
        let (times, said) = (copies.times(cx), copies.said(cx));
        let drawn = copies.word_over(says.clone(), cx.theme().danger, cx);
        let text = self.copied.clone();
        let button = Button::new(self.element("report-copy"))
            .accessibility_id(self.known_as("report-copy"))
            .accessibility_label(says.clone())
            .child(drawn)
            .outline()
            .on_click(crate::haptics::answered(move |_, _, cx| {
                cx.stop_propagation();
                copies.copy(text.clone(), cx, |_, _| {});
            }));
        let told = (times > 0).then(|| {
            let told = div()
                .id((ElementId::from(copied), times.to_string()))
                .absolute()
                .size(px(1.))
                .overflow_hidden();
            crate::a11y::live(told, Role::Status, Live::Polite, said)
                .accessibility_id(self.known_as("report-copied"))
        });
        let button = div()
            .id(self.element("report-copy"))
            .relative()
            .child(button);
        named(button, says).children(told)
    }

    fn told(&self, part: &str, role: Role, live: Live, says: Words) -> Stateful<gpui_kit::Div> {
        crate::a11y::live(div().id(self.element(part)), role, live, says.clone())
            .accessibility_id(self.known_as(part))
            .child(says)
    }

    fn buttons(&self, window: &mut Window, cx: &mut Context<Self>) -> gpui_kit::Div {
        let t = Tongue::of(cx);
        let is_sending = self.progress == Progress::Sending;
        let send = match self.shown() {
            Some(_) => {
                let says = match is_sending {
                    true => say!(t, sending),
                    false => say!(t, send),
                };
                let looks = |button: Button| {
                    let button = button.primary().disabled(is_sending);
                    Patch::default().live(Live::Polite).on(button)
                };
                Some(self.button("report-send", says, looks, Self::send, cx))
            }
            None if self.progress == Progress::Ready && self.report.is_some() => {
                let says = say!(t, send_report);
                Some(self.button("report", says, Button::outline, Self::show, cx))
            }
            None => None,
        };
        let is_open = self.shown().is_some() && !is_sending;
        let cancel = is_open.then(|| {
            let says = say!(t, cancel);
            self.button("report-cancel", says, Button::outline, Self::cancel, cx)
        });
        let close = (self.program.is_none() && !is_open).then(|| {
            let says = match self.progress {
                Progress::Ready => say!(t, dont_send),
                _ => say!(t, close),
            };
            self.button("report-close", says, Button::outline, Self::close, cx)
        });
        div()
            .flex()
            .flex_wrap()
            .gap_2()
            .children(send)
            .children(cancel)
            .child(self.copy(window, cx))
            .children(close)
    }
}

fn named(button: Stateful<gpui_kit::Div>, says: Words) -> Stateful<gpui_kit::Div> {
    crate::a11y::inspected(button, move || crate::a11y::pressed(says))
}

impl Render for Asking {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = Tongue::of(cx);
        let why = match (self.progress, &self.report) {
            (Progress::Ready, Some(_)) => Some(say!(t, tells_people_who_make_ducktape)),
            _ if self.shown().is_some() => Some(say!(t, this_is_all_that_is)),
            _ => None,
        };
        let why = why.map(|why| {
            let id = "report-disclosure";
            let why = crate::a11y::words(self.element(id), why);
            match self.program {
                Some(program) => why.in_view(program),
                None => why,
            }
        });
        let answer = match self.progress {
            Progress::Answered(answer) => Some(answer),
            _ => None,
        };
        let failed = answer.and_then(|answer| match answer {
            Answer::Taken => None,
            Answer::ChangedHere if self.program.is_some() => {
                Some(say!(t, this_network_changed_this_screen))
            }
            Answer::ChangedHere | Answer::Refused => Some(say!(t, report_couldnt_be_taken)),
            Answer::NotThrough => Some(say!(t, report_didnt_get_through)),
        });
        let taken = answer.filter(|answer| *answer == Answer::Taken).map(|_| {
            let says = say!(t, sent_to_people_who_make);
            self.told("report-sent", Role::Status, Live::Polite, says)
        });
        let failed =
            failed.map(|says| self.told("report-error", Role::Alert, Live::Assertive, says));
        let muted = cx.theme().muted_foreground;
        let shown = self.shown().cloned().map(|report| {
            let id = "report-text";
            let report = crate::a11y::words(self.element(id), Words::as_is(report));
            let report = match self.program {
                Some(program) => report.in_view(program),
                None => report,
            };
            div()
                .id(self.element("report-shown"))
                .w_full()
                .min_h(px(0.))
                .max_h(px(TALLEST_REPORT))
                .overflow_y_scroll()
                .p_2()
                .rounded(cx.theme().radius)
                .bg(cx.theme().muted)
                .font_family(crate::fonts::FAMILY_MONO)
                .text_left()
                .child(report)
        });
        div()
            .id(self.element("report-asked"))
            .w_full()
            .max_w(px(WIDEST))
            .min_h(px(0.))
            .flex()
            .flex_col()
            .gap_2()
            .when(self.program.is_some(), |asked| {
                asked.items_center().text_center()
            })
            .set_in(under_this_hand(Step::Secondary))
            .children(why.map(|why| div().text_color(muted).child(why)))
            .children(shown)
            .children(failed)
            .children(taken.map(|taken| taken.text_color(muted)))
            .child(self.buttons(window, cx))
    }
}
