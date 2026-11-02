//! The guide in a pane of its own window (the guide board, /shared/design/guide): whether it may
//! see Ducktape's windows, what it and the person said and did, its replies to pick, and the
//! field the person writes to it in.
use super::super::guide::Guiding;
use super::super::ink::{self, Ink, Kind, Press, sans};
use super::super::{WindowKey, entities::Prefs, entities::Slice};
use super::fields::{NativeInput, TextField};
use crate::a11y::Control as _;
use ducktape_host::guide::{Done, Line, Stage};
use gpui_kit::component::input::InputEvent;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

const SEE: &str = "Let Guide see Ducktape's windows";
const SEE_WHY: &str = "Only Ducktape's own windows, never other apps. Passwords and keys stay \
                       hidden. What it sees goes from this computer to the model and nowhere else.";

pub(in crate::shell) struct GuidePane {
    key: WindowKey,
    guiding: Entity<Guiding>,
    prefs: Entity<Slice<Prefs>>,
    ask: NativeInput,
    typed: String,
    lines: usize,
    scroll: ScrollHandle,
    _observing: [Subscription; 3],
}

impl GuidePane {
    pub(in crate::shell) fn new(
        guiding: &Entity<Guiding>,
        prefs: &Entity<Slice<Prefs>>,
        key: WindowKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let ask = NativeInput::new(
            "Ask Guide anything",
            false,
            |this: &mut Self, typed, _| this.typed = typed,
            |_, _| {},
            window,
            cx,
        );
        let entered = cx.subscribe_in(&ask.state, window, |this, _, event, window, cx| {
            if let InputEvent::PressEnter { .. } = event {
                this.send(window, cx);
            }
        });
        Self {
            key,
            guiding: guiding.clone(),
            prefs: prefs.clone(),
            ask,
            typed: String::new(),
            lines: 0,
            scroll: ScrollHandle::new(),
            _observing: [
                cx.observe(guiding, |this, _, cx| this.moved(cx)),
                cx.observe(prefs, |_, _, cx| cx.notify()),
                entered,
            ],
        }
    }

    fn moved(&mut self, cx: &mut Context<Self>) {
        let guiding = self.guiding.read(cx);
        let lines = guiding.guide().map_or(0, |guide| guide.lines().len());
        if lines != self.lines {
            self.lines = lines;
            self.scroll.scroll_to_bottom();
        }
        cx.notify();
    }

    fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let words = std::mem::take(&mut self.typed);
        if words.trim().is_empty() {
            return;
        }
        self.guiding
            .update(cx, |guiding, cx| guiding.say(&words, cx));
        self.ask.wipe(window, cx);
    }

    fn seeing(&self, seeing: bool, ink: &Ink) -> AnyElement {
        let guiding = self.guiding.clone();
        let flip =
            move |cx: &mut App| guiding.update(cx, |guiding, cx| guiding.let_see(!seeing, cx));
        let switch = ink::switch("guide/see", SEE, seeing, flip, ink);
        let words = match seeing {
            true => div().child(ink::note("guide/sees", "Sees Ducktape's windows", ink.ink)),
            false => div()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(ink::label("guide/see-title", SEE, ink))
                .child(ink::note("guide/see-why", SEE_WHY, ink.muted)),
        };
        div()
            .flex()
            .items_center()
            .gap(px(12.))
            .px(px(16.))
            .py(px(10.))
            .border_b_1()
            .border_color(ink.line)
            .when(seeing, |bar| bar.bg(ink.surface))
            .child(words.flex_1().min_w_0())
            .child(switch)
            .into_any_element()
    }

    fn line(&self, nth: usize, line: &Line, person: &str, ink: &Ink) -> AnyElement {
        let said = |who: &str, words: &str| {
            let initial: String = who.chars().take(1).collect();
            div()
                .flex()
                .gap(px(8.))
                .child(
                    sans(500, 12.)
                        .size(px(24.))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_full()
                        .bg(ink.ink)
                        .text_color(ink.bg)
                        .child(initial),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .min_w_0()
                        .child(ink::label(("guide/who", nth), who.to_owned(), ink))
                        .child(ink::lead(("guide/said", nth), words.to_owned(), ink)),
                )
                .into_any_element()
        };
        match line {
            Line::Said(words) => said("Guide", words),
            Line::You(words) => said(person, words),
            Line::Did(done, words) => div()
                .flex()
                .items_center()
                .gap(px(6.))
                .pl(px(32.))
                .text_color(ink.muted)
                .child(component::Icon::new(icon(*done)).size(px(14.)))
                .child(ink::note(("guide/did", nth), words.clone(), ink.muted))
                .into_any_element(),
        }
    }

    fn replies(&self, replies: &[String], ink: &Ink) -> AnyElement {
        let buttons = replies.iter().enumerate().map(|(nth, reply)| {
            let (guiding, reply) = (self.guiding.clone(), reply.clone());
            let kind = match nth {
                0 => Kind::Primary,
                _ => Kind::Small,
            };
            let said = reply.clone();
            let pick = move |cx: &mut App| guiding.update(cx, |guiding, cx| guiding.say(&said, cx));
            ink::button(("guide/reply", nth), reply, kind, pick, Press::Ready, ink)
        });
        div()
            .flex()
            .flex_wrap()
            .gap(px(8.))
            .pl(px(32.))
            .children(buttons)
            .into_any_element()
    }

    fn stage(&self, stage: &Stage, ink: &Ink) -> Option<AnyElement> {
        match stage {
            Stage::Asking => Some(
                ink::note("guide/thinking", "Thinking…", ink.muted)
                    .pl(px(32.))
                    .into_any_element(),
            ),
            Stage::Failed(why) => {
                let guiding = self.guiding.clone();
                let retry = move |cx: &mut App| guiding.update(cx, |guiding, cx| guiding.retry(cx));
                let again = ink::button(
                    "guide/retry",
                    "Try again",
                    Kind::Small,
                    retry,
                    Press::Ready,
                    ink,
                );
                Some(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .pl(px(32.))
                        .child(ink::alert("guide/failed", why.clone(), ink))
                        .child(div().flex().child(again))
                        .into_any_element(),
                )
            }
            Stage::Listening | Stage::Doing => None,
        }
    }

    fn field(&self, ink: &Ink, cx: &mut Context<Self>) -> AnyElement {
        let field = TextField {
            label: "Ask Guide anything".into(),
            private: false,
            error: None,
            size: 15.,
        };
        let send = sans(500, 14.)
            .id("guide/send")
            .control(Role::Button, "Send")
            .h(px(ink::tall(44.)))
            .px(px(12.))
            .flex()
            .items_center()
            .border(px(1.5))
            .border_color(ink.ink)
            .cursor_pointer()
            .on_click(cx.listener(|this, _, window, cx| this.send(window, cx)))
            .child(component::Icon::new(assets::IconName::ArrowUp).size(px(16.)));
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .p(px(12.))
            .border_t_1()
            .border_color(ink.line)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(self.ask.input("guide/ask", field, cx)),
            )
            .child(crate::a11y::keyboard(send, ink.ring(false)))
            .into_any_element()
    }
}

fn icon(done: Done) -> assets::IconName {
    match done {
        Done::Opened => assets::IconName::SquareArrowOutUpRight,
        Done::Looked | Done::Saw | Done::Seeing => assets::IconName::Eye,
        Done::Pointed => assets::IconName::Search,
        Done::Waiting => assets::IconName::Loader,
        Done::Unseeing => assets::IconName::EyeOff,
        Done::Failed => assets::IconName::TriangleAlert,
    }
}

impl Render for GuidePane {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::perf::count(crate::perf::Key::Window(self.key), "renders.guide", 1);
        let ink = Ink::of(
            ducktape_host::theme::chosen(cx),
            self.prefs.read(cx).get().dark(),
        );
        let guiding = self.guiding.read(cx);
        let Some(guide) = guiding.guide() else {
            return div().size_full().bg(ink.bg).into_any_element();
        };
        let person = guide.person();
        let lines: Vec<AnyElement> = guide
            .lines()
            .iter()
            .enumerate()
            .map(|(nth, line)| self.line(nth, line, person, &ink))
            .collect();
        let replies = (!guide.replies().is_empty()).then(|| self.replies(guide.replies(), &ink));
        let stage = self.stage(guide.stage(), &ink);
        let seeing = self.seeing(guide.seeing(), &ink);
        let log = div()
            .id("guide/log")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .flex()
            .flex_col()
            .gap(px(12.))
            .p(px(16.))
            .children(lines)
            .children(replies)
            .children(stage);
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(ink.bg)
            .text_color(ink.ink)
            .child(seeing)
            .child(log)
            .child(self.field(&ink, cx))
            .into_any_element()
    }
}
