//! The halo log's own window: every line one row, a search and a least level over them, and the one
//! opened with all it says. Settings › Networks opens it from the row that says how the halo stands.
use super::super::entities::{Derived, Entities, Observed};
use super::super::halo_log::drawn::{self, Tint, marked};
use super::super::halo_log::{Asked, Least, Reader, SearchLeft, fields, said, written};
use super::super::ink::{self, Ink, mono, sans, words};
use super::fields::{NativeInput, TextField};
use crate::a11y::Control as _;
use crate::clock::{day_and_second, local_day, second_of_day};
use ducktape_host::contract::{HaloLine, HaloLog, HaloLogLine};
use ducktape_host::locale::{Phrase, Tongue, Words, phrase};
use ducktape_host::session::Halo;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::sync::Arc;

const LINE: f32 = 26.;
const EDGE: f32 = 16.;

pub(in crate::shell) struct HaloLogPane {
    halo: Entity<Halo>,
    dark: Observed<Derived<bool>>,
    open: Result<Open, Phrase>,
    _halo: Subscription,
}

struct Open {
    log: Arc<dyn HaloLog>,
    reader: Entity<Reader>,
    search: NativeInput,
    _reader: Subscription,
    _search_left: Subscription,
}

impl HaloLogPane {
    pub(in crate::shell) fn new(
        app: &Entities,
        dark: &Entity<Derived<bool>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let log = match ducktape_host::contract::os().halos() {
            Some(halos) => halos.log(),
            None => Err(phrase(
                "No halo runs on this computer.",
                "이 컴퓨터에서는 halo가 돌지 않습니다.",
            )),
        };
        Self::of(app.net.halo.clone(), dark, log, window, cx)
    }

    fn of(
        halo: Entity<Halo>,
        dark: &Entity<Derived<bool>>,
        log: Result<Arc<dyn HaloLog>, Phrase>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            _halo: cx.observe(&halo, |_, _, cx| cx.notify()),
            halo,
            dark: Observed::new(dark, cx),
            open: log.map(|log| Open::of(log, window, cx)),
        }
    }

    fn ask(&mut self, typed: &str, least: Least, cx: &mut Context<Self>) {
        if let Ok(open) = &self.open {
            let asked = Asked::new(typed, least);
            open.reader.update(cx, |reader, cx| reader.ask(asked, cx));
        }
    }

    fn typed(&mut self, typed: String, cx: &mut Context<Self>) {
        if let Ok(open) = &self.open {
            let least = open.reader.read(cx).asked().least;
            self.ask(&typed, least, cx);
        }
    }
}

impl Open {
    fn of(log: Arc<dyn HaloLog>, window: &mut Window, cx: &mut Context<HaloLogPane>) -> Self {
        let t = Tongue::of(cx);
        let reader = cx.new(|cx| Reader::new(log.clone(), px(LINE), window, cx));
        let search = NativeInput::new(
            t.says(
                "Find in the lines: words, epoch=5167, halo::light",
                "줄에서 찾기: 말, epoch=5167, halo::light",
            ),
            false,
            HaloLogPane::typed,
            |_, _| {},
            window,
            cx,
        );
        let on_search_left =
            cx.subscribe_in(&reader, window, |pane, _, _: &SearchLeft, window, cx| {
                if let Ok(open) = &pane.open {
                    open.search.wipe(window, cx);
                }
            });
        Self {
            _reader: cx.observe(&reader, |_, _, cx| cx.notify()),
            _search_left: on_search_left,
            log,
            reader,
            search,
        }
    }
}

impl Render for HaloLogPane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = Ink::of(ducktape_host::theme::chosen(cx), *self.dark.read(cx).get());
        let t = Tongue::of(cx);
        let page = div()
            .size_full()
            .flex()
            .flex_col()
            .bg(ink.bg)
            .text_color(ink.ink);
        match &self.open {
            Ok(open) => page.child(self.bar(open, &ink, t, window, cx)).child(lines(
                &open.reader,
                &ink,
                t,
                cx,
            )),
            Err(why) => page.items_center().justify_center().child(
                ink::note(
                    "halo-log/unopened",
                    t.says(
                        format!("The log could not be opened: {}", why.of(t)),
                        format!("로그를 열지 못했습니다: {}", why.of(t)),
                    ),
                    ink.muted,
                )
                .max_w(px(480.))
                .px(px(EDGE)),
            ),
        }
    }
}

impl HaloLogPane {
    fn bar(
        &self,
        open: &Open,
        ink: &Ink,
        t: Tongue,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let find = t.says("Find in the log", "로그에서 찾기");
        let search = open.search.input(
            "halo-log/find",
            TextField {
                label: find,
                hint: None,
                private: false,
                error: None,
                size: 13.,
            },
            cx,
        );
        let focused = open.search.focused(window, cx);
        let least = open.reader.read(cx).asked().least;
        let levels = [
            (Least::Any, "halo-log/any", t.says("All", "전체")),
            (
                Least::Warnings,
                "halo-log/warnings",
                t.says("Warnings and errors", "경고 이상"),
            ),
            (Least::Errors, "halo-log/errors", t.says("Errors", "오류만")),
        ];
        let levels = levels.map(|(to, id, said)| {
            let on = to == least;
            let pick = cx.listener(move |pane: &mut Self, _: &ClickEvent, _, cx| {
                cx.stop_propagation();
                let typed = pane.typed_now(cx);
                pane.ask(&typed, to, cx);
            });
            let (ground, lit) = match on {
                true => (ink.ink, ink.bg),
                false => (ink.bg, ink.ink),
            };
            crate::a11y::keyboard(
                sans(500, 12.)
                    .id(id)
                    .control(Role::RadioButton, said.clone())
                    .aria_toggled(on.into()),
                ink.ring(on),
            )
            .flex()
            .items_center()
            .h(px(28.))
            .px(px(12.))
            .cursor_pointer()
            .bg(ground)
            .text_color(lit)
            .on_click(pick)
            .child(said)
        });
        let levels = div()
            .id("halo-log/levels")
            .control(Role::RadioGroup, t.says("Level", "수준"))
            .flex()
            .flex_none()
            .border_1()
            .border_color(ink.strong)
            .children(levels);
        let seen = open.reader.clone();
        let copy = ink::copy_button_of(
            "halo-log/copy-seen",
            t.says("Copy these lines", "보이는 줄 복사"),
            move |cx| {
                let lines = seen.read(cx).seen().map(written);
                lines.collect::<Vec<_>>().join("\n")
            },
            ink,
        );
        let run = &self.halo.read(cx).get().run;
        div()
            .flex()
            .flex_none()
            .flex_wrap()
            .items_center()
            .gap(px(12.))
            .px(px(EDGE))
            .py(px(10.))
            .border_b_1()
            .border_color(ink.line)
            .child(drawn::state(run, ink, t))
            .child(
                ink::field_box(search, focused, false, 34., ink)
                    .flex_1()
                    .min_w(px(200.)),
            )
            .child(levels)
            .child(copy)
            .child(drawn::show_file(&*open.log, ink, t))
    }

    fn typed_now(&self, cx: &App) -> String {
        match &self.open {
            Ok(open) => open.search.state.read(cx).value().to_string(),
            Err(_) => String::new(),
        }
    }
}

fn lines(reader: &Entity<Reader>, ink: &Ink, t: Tongue, cx: &App) -> impl IntoElement {
    let (measured, drawn_by, keyed) = (reader.clone(), reader.clone(), reader.clone());
    let shown = *ink;
    let rows = list(reader.read(cx).list().clone(), move |at, _, cx| {
        item(&drawn_by, at, &shown, t, cx)
    })
    .flex_1()
    .min_h_0();
    let measure = canvas(
        move |bounds, window, cx| {
            window.defer(cx, move |_, cx| {
                measured.update(cx, |reader, cx| reader.fits(bounds.size.height, cx))
            });
        },
        |_, _, _, _| {},
    )
    .absolute()
    .size_full();
    crate::a11y::keyboard(
        div()
            .id("halo-log/lines")
            .control(Role::Log, t.says("Halo log", "halo 로그")),
        ink.ink,
    )
    .on_key_down(move |event, _, cx| {
        let scrolls = |reader: &mut Reader, cx: &mut Context<Reader>| {
            reader.pressed(&event.keystroke.key, cx)
        };
        if keyed.update(cx, scrolls) {
            cx.stop_propagation();
        }
    })
    .relative()
    .flex_1()
    .min_h_0()
    .flex()
    .flex_col()
    .child(measure)
    .children(drawn::reading(reader.read(cx), ink, t))
    .child(rows)
    .children(drawn::over(reader, ink, t, cx))
}

fn item(drawn_by: &Entity<Reader>, at: usize, ink: &Ink, t: Tongue, cx: &App) -> AnyElement {
    let reader = drawn_by.read(cx);
    let Some(shown) = reader.row(at) else {
        return Empty.into_any_element();
    };
    let opened = reader.opened() == Some(shown.place);
    let line = row(shown, opened, reader.asked(), drawn_by, ink);
    let line = match reader.arrives(at) {
        Some(clock) => drawn::appearing(line, shown.place, clock),
        None => line.into_any_element(),
    };
    div()
        .children(reader.begins_with(at).then(|| drawn::beginning(ink, t)))
        .child(line)
        .children(opened.then(|| whole(shown, drawn_by, ink, t)))
        .into_any_element()
}

fn row(
    shown: &HaloLogLine,
    opened: bool,
    asked: &Asked,
    reader: &Entity<Reader>,
    ink: &Ink,
) -> Stateful<Div> {
    let HaloLogLine { place, line } = shown;
    let Tint {
        edge,
        ground,
        quiet,
    } = Tint::of(line.level, ink);
    let text = SharedString::from(said(line));
    let beside = HighlightStyle {
        color: Some(quiet),
        ..HighlightStyle::default()
    };
    let apart = [(text.len() - fields(line).len()..text.len(), beside)];
    let (at, level) = (day_and_second(line.at), line.level.to_string());
    let (reader, place) = (reader.clone(), *place);
    let named = format!("{at} {level} {text}");
    crate::a11y::keyboard(
        mono(400, 12.)
            .id(("halo-log/line", place))
            .control(Role::Button, Words::as_is(named))
            .aria_expanded(opened),
        ink.ink,
    )
    .flex()
    .items_center()
    .gap(px(12.))
    .h(px(LINE))
    .pl(px(EDGE - 2.))
    .pr(px(EDGE))
    .border_l_2()
    .border_color(edge)
    .bg(ground)
    .cursor_pointer()
    .hover(|row| row.bg(ink.surface))
    .on_click(move |_, _, cx| {
        cx.stop_propagation();
        reader.update(cx, |reader, cx| reader.open(place, cx))
    })
    .child(div().flex_none().w(px(104.)).text_color(quiet).child(at))
    .child(
        div()
            .flex_none()
            .w(px(40.))
            .text_color(quiet)
            .when(line.level <= tracing::Level::WARN, |level| {
                level.font_weight(FontWeight::SEMIBOLD)
            })
            .child(level),
    )
    .child(
        div()
            .flex_1()
            .min_w_0()
            .truncate()
            .child(marked(text, apart, asked, ink)),
    )
}

fn whole(shown: &HaloLogLine, reader: &Entity<Reader>, ink: &Ink, t: Tongue) -> Div {
    let HaloLogLine { place, line } = shown;
    let Tint { edge, ground, .. } = Tint::of(line.level, ink);
    let own = |name: Words, value: String| (name, value);
    let when = format!("{} {}", local_day(line.at), second_of_day(line.at));
    let told = [
        own(t.says("Said", "말"), line.message.clone()),
        own(t.says("Time", "시각"), when),
        own(t.says("Level", "수준"), line.level.to_string()),
        own(t.says("Module", "모듈"), line.target.clone()),
    ];
    let named =
        (line.fields.iter()).map(|(name, value)| own(Words::as_is(name.clone()), value.clone()));
    let rows = (told.into_iter().chain(named).enumerate()).map(|(n, (name, value))| {
        div()
            .flex()
            .gap(px(12.))
            .child(
                sans(600, 12.)
                    .flex_none()
                    .w(px(120.))
                    .truncate()
                    .child(words(("halo-log/name", n), name)),
            )
            .child(
                mono(400, 12.)
                    .flex_1()
                    .min_w_0()
                    .child(words(("halo-log/value", n), Words::as_is(value))),
            )
    });
    let (around, place) = (reader.clone(), *place);
    let around_said = t.says("Show the lines around it", "앞뒤 줄 보기");
    let copied: HaloLine = line.clone();
    let acts = div()
        .flex()
        .gap(px(8.))
        .pt(px(8.))
        .child(ink::button_named(
            "halo-log/around",
            around_said.clone(),
            around_said,
            ink::Kind::Small,
            move |cx| around.update(cx, |reader, cx| reader.around(place, cx)),
            ink,
        ))
        .child(ink::copy_button_of(
            "halo-log/copy-line",
            t.says("Copy line", "줄 복사"),
            move |_| written(&copied),
            ink,
        ));
    div()
        .flex()
        .flex_col()
        .gap(px(4.))
        .pl(px(EDGE + 166.))
        .border_l_2()
        .border_color(edge)
        .pr(px(EDGE))
        .pt(px(6.))
        .pb(px(12.))
        .bg(ground)
        .children(rows)
        .child(acts)
}

#[cfg(test)]
mod tests;
