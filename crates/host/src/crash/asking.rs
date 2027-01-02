//! One stop and what a person does about it: copy what is known of it, or read the report under Send report and send it.
//! Nothing goes before that press, and what goes is what was shown. What became of it is said where the button was.

use super::sendings::{Sendings, Stands, fault};
use super::{Answer, Road};
use crate::a11y::Patch;
use crate::copies::Copies;
use crate::letters::{Lettered as _, under_this_hand};
use crate::locale::{Tongue, Words};
use crate::render::Scrolls;
use design::type_scale::Step;
use gpui_kit::accesskit::Live;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Disableable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, ElementId, Entity, EventEmitter, FontWeight, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, Role, SharedString, Stateful,
    StatefulInteractiveElement as _, Styled as _, Window, div, px, svg,
};

pub(crate) const WIDEST: f32 = 440.;
const TALLEST_REPORT: f32 = 200.;

/// The person is done with it.
pub(super) struct Closed;

/// The report a press sends.
struct Report {
    text: String,
    fault: String,
    sendings: Entity<Sendings>,
    /// It had been taken before this stop, so nobody has just sent it.
    was_taken: bool,
}

pub struct Asking {
    /// The program whose screen stopped; none for the app itself, which asks at its next start.
    program: Option<&'static str>,
    copied: String,
    report: Option<Report>,
}

impl EventEmitter<Closed> for Asking {}

impl Asking {
    pub(crate) fn of_a_screen(program: &'static str, copied: String) -> Self {
        Self {
            program: Some(program),
            copied,
            report: None,
        }
    }

    pub(super) fn of_the_run_before(copied: String, text: String, cx: &mut Context<Self>) -> Self {
        let mut asking = Self {
            program: None,
            copied,
            report: None,
        };
        if let Some(road) = cx.try_global::<Road>().cloned() {
            asking.may_send(text, road.sendings, cx);
        }
        asking
    }

    /// The report is written, so it can be read and sent.
    pub(crate) fn may_send(
        &mut self,
        text: String,
        sendings: Entity<Sendings>,
        cx: &mut Context<Self>,
    ) {
        let fault = fault(&text);
        let was_taken = sendings.update(cx, |sendings, _| sendings.is_taken(&fault));
        cx.observe(&sendings, |_, _, cx| cx.notify()).detach();
        self.report = Some(Report {
            text,
            fault,
            sendings,
            was_taken,
        });
        cx.notify();
    }

    #[cfg(test)]
    pub(crate) fn copied(&self) -> &str {
        &self.copied
    }

    #[cfg(test)]
    pub(crate) fn has_a_report(&self) -> bool {
        self.report.is_some()
    }

    pub(super) fn close(&mut self, cx: &mut Context<Self>) {
        cx.emit(Closed);
    }

    pub(crate) fn stands(&self, cx: &App) -> Option<Stands> {
        let report = self.report.as_ref()?;
        Some(report.sendings.read(cx).stands(&report.fault))
    }

    /// The text that goes by a press, until it has gone or nobody takes it.
    pub(crate) fn shown(&self, cx: &App) -> Option<String> {
        let goes = match self.stands(cx)? {
            Stands::Unsent | Stands::Underway => true,
            Stands::Answered(answer) => matches!(answer, Answer::NotTaken | Answer::Unheard),
        };
        let report = self.report.as_ref().filter(|_| goes)?;
        let sendings = report.sendings.read(cx);
        Some(sendings.text(&report.fault, &report.text))
    }

    /// `shown`, as the person who pressed read it.
    pub(super) fn send(&mut self, shown: String, cx: &mut Context<Self>) {
        if let Some(report) = &self.report {
            let fault = report.fault.clone();
            (report.sendings).update(cx, |sendings, cx| {
                sendings.send(fault, &report.text, shown, cx)
            });
        }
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
        press: impl Fn(&mut Self, &mut Context<Self>) + 'static,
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

    /// What became of the report, in one line that is seen at a glance.
    fn outcome(&self, stands: Stands, cx: &App) -> Option<AnyElement> {
        let t = Tongue::of(cx);
        let Stands::Answered(answer) = stands else {
            return None;
        };
        let was_taken = self.report.as_ref().is_some_and(|report| report.was_taken);
        let says = match answer {
            Answer::Taken if was_taken => say!(t, you_already_sent_this_report),
            Answer::Taken => say!(t, report_sent_thank_you),
            Answer::ChangedHere if self.program.is_some() => {
                say!(t, this_network_changed_this_screen)
            }
            Answer::ChangedHere | Answer::Refused => say!(t, report_couldnt_be_taken),
            Answer::NotTaken | Answer::Unheard => say!(t, report_didnt_go),
        };
        let palette = crate::theme::palette(cx);
        let (part, role, live, sign, ink) = match answer {
            Answer::Taken => (
                "report-sent",
                Role::Status,
                Live::Polite,
                "icons/circle-check.svg",
                palette.success,
            ),
            _ => (
                "report-error",
                Role::Alert,
                Live::Assertive,
                "icons/circle-alert.svg",
                palette.danger,
            ),
        };
        let sign = svg()
            .path(sign)
            .flex_none()
            .size_4()
            .text_color(crate::theme::hsla(ink));
        let line = div()
            .id(self.element(part))
            .max_w_full()
            .flex()
            .items_center()
            .gap_2()
            .set_in(under_this_hand(Step::Body))
            .font_weight(FontWeight::MEDIUM);
        let line =
            crate::a11y::live(line, role, live, says.clone()).accessibility_id(self.known_as(part));
        #[cfg(test)]
        let line = {
            use gpui_kit::test::TestSupportExt as _;
            line.test_support()
        };
        let line = line.child(sign).child(div().min_w_0().child(says));
        Some(line.into_any_element())
    }

    fn buttons(
        &self,
        stands: Option<Stands>,
        shown: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let t = Tongue::of(cx);
        let is_underway = stands == Some(Stands::Underway);
        let send = shown.map(|shown| {
            let says = match stands {
                Some(Stands::Underway) => say!(t, sending),
                Some(Stands::Answered(_)) => say!(t, send_again),
                Some(Stands::Unsent) | None => say!(t, send_report),
            };
            let looks = |button: Button| {
                let button = button.primary().disabled(is_underway);
                Patch::default().live(Live::Polite).on(button)
            };
            let press = move |this: &mut Self, cx: &mut Context<Self>| this.send(shown.clone(), cx);
            self.button("report-send", says, looks, press, cx)
        });
        let close = self.program.is_none().then(|| {
            let says = match stands {
                Some(Stands::Unsent) => say!(t, dont_send),
                _ => say!(t, close),
            };
            self.button("report-close", says, Button::outline, Self::close, cx)
        });
        div()
            .flex()
            .flex_wrap()
            .gap_2()
            .children(send)
            .child(self.copy(window, cx))
            .children(close)
    }

    fn words(&self, part: &str, says: Words) -> crate::a11y::Words {
        let words = crate::a11y::words(self.element(part), says);
        match self.program {
            Some(program) => words.in_view(program),
            None => words,
        }
    }
}

fn named(button: Stateful<gpui_kit::Div>, says: Words) -> Stateful<gpui_kit::Div> {
    crate::a11y::inspected(button, move || crate::a11y::pressed(says))
}

impl Render for Asking {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (stands, shown) = (self.stands(cx), self.shown(cx));
        let outcome = stands.and_then(|stands| self.outcome(stands, cx));
        let buttons = self.buttons(stands, shown.clone(), window, cx);
        let all_of_it = shown.map(|shown| {
            let why = say!(Tongue::of(cx), this_is_all_that_is_sent);
            let text = div()
                .p_2()
                .font_family(crate::fonts::FAMILY_MONO)
                .text_left()
                .child(self.words("report-text", Words::as_is(shown)));
            let text = Scrolls::new(self.known_as("report-shown"), why.clone(), text);
            let why = div()
                .text_color(cx.theme().muted_foreground)
                .child(self.words("report-disclosure", why));
            let text = div()
                .w_full()
                .max_h(px(TALLEST_REPORT))
                .flex()
                .flex_col()
                .rounded(cx.theme().radius)
                .bg(cx.theme().muted)
                .child(text);
            [why, text]
        });
        div()
            .id(self.element("report-asked"))
            .w_full()
            .max_w(px(WIDEST))
            .flex_none()
            .flex()
            .flex_col()
            .gap_2()
            .when(self.program.is_some(), |asked| {
                asked.items_center().text_center()
            })
            .set_in(under_this_hand(Step::Secondary))
            .children(outcome)
            .child(buttons)
            .children(all_of_it.into_iter().flatten())
    }
}
