//! The halo's log as a live feed in Settings: its lines as they are written, the newest followed until
//! the reader scrolls up, the earlier ones read on as they near the beginning.
use crate::a11y::Control as _;
use crate::clock::{local_day, second_of_day};
use crate::shell::halo_log::drawn::{self, Tint, marked};
use crate::shell::halo_log::{Asked, Reader, fields, said};
use crate::shell::ink::{Ink, mono, sans, words};
use ducktape_host::contract::{HaloLine, HaloLog, HaloLogLine};
use ducktape_host::locale::{Tongue, Words};
use ducktape_host::session::HaloRun;
use gpui_kit::*;
use std::sync::Arc;

const HIGH: f32 = 320.;
const LINE: f32 = 20.;
const PAD: f32 = 4.;
const EDGE: f32 = 12.;

#[derive(IntoElement)]
pub(super) struct Feed {
    pub(super) log: Arc<dyn HaloLog>,
    pub(super) run: HaloRun,
    pub(super) ink: Ink,
    pub(super) t: Tongue,
}

impl RenderOnce for Feed {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Self { log, run, ink, t } = self;
        let reader = window.use_keyed_state("settings/halo/feed-reader", cx, |window, cx| {
            let mut reader = Reader::new(log, px(LINE + 2. * PAD), window, cx);
            reader.fits(px(HIGH), cx);
            reader
        });
        let (drawn_by, keyed) = (reader.clone(), reader.clone());
        let rows = list(reader.read(cx).list().clone(), move |at, _, cx| {
            item(drawn_by.read(cx), at, &ink, t)
        })
        .flex_1()
        .min_h_0();
        let day = reader.read(cx).first_seen().map(|line| local_day(line.at));
        let head = div()
            .flex()
            .items_center()
            .justify_between()
            .h(px(34.))
            .px(px(EDGE))
            .border_b_1()
            .border_color(ink.line)
            .child(drawn::state(&run, &ink, t))
            .children(day.map(|day| {
                sans(400, 12.)
                    .text_color(ink.muted)
                    .child(words("settings/halo/day-seen", Words::as_is(day)))
            }));
        let lines = crate::a11y::keyboard(
            div()
                .id("settings/halo/feed")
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
        .h(px(HIGH))
        .flex()
        .flex_col()
        .children(drawn::reading(reader.read(cx), &ink, t))
        .child(rows)
        .children(drawn::over(&reader, &ink, t, cx));
        div()
            .flex()
            .flex_col()
            .rounded(px(6.))
            .border_1()
            .border_color(ink.line)
            .overflow_hidden()
            .child(head)
            .child(lines)
    }
}

fn item(reader: &Reader, at: usize, ink: &Ink, t: Tongue) -> AnyElement {
    let Some(shown) = reader.row(at) else {
        return Empty.into_any_element();
    };
    let before = at.checked_sub(1).and_then(|before| reader.row(before));
    let line = row(shown, ink);
    let line = match reader.arrives(at) {
        true => drawn::appearing(line, shown.place),
        false => line.into_any_element(),
    };
    div()
        .children(reader.begins_with(at).then(|| drawn::beginning(ink, t)))
        .children(before.and_then(|before| next_day(&before.line, shown, ink)))
        .child(line)
        .into_any_element()
}

fn next_day(before: &HaloLine, shown: &HaloLogLine, ink: &Ink) -> Option<Div> {
    let day = local_day(shown.line.at);
    (local_day(before.at) != day).then(|| {
        sans(500, 12.)
            .px(px(EDGE))
            .py(px(PAD))
            .text_color(ink.muted)
            .child(words(("settings/halo/day", shown.place), Words::as_is(day)))
    })
}

fn row(shown: &HaloLogLine, ink: &Ink) -> Stateful<Div> {
    let HaloLogLine { place, line } = shown;
    let Tint {
        edge,
        ground,
        quiet,
    } = Tint::of(line.level, ink);
    let level = match line.level {
        tracing::Level::INFO => String::new(),
        level => format!("{level}  "),
    };
    let text = SharedString::from(format!("{level}{}", said(line)));
    let strong = HighlightStyle {
        font_weight: Some(FontWeight::SEMIBOLD),
        ..HighlightStyle::default()
    };
    let beside = HighlightStyle {
        color: Some(quiet),
        ..HighlightStyle::default()
    };
    let apart = [
        (0..level.len(), strong),
        (text.len() - fields(line).len()..text.len(), beside),
    ];
    let at = second_of_day(line.at);
    div()
        .id(("settings/halo/line", *place))
        .control(Role::Label, Words::as_is(format!("{at} {text}")))
        .aria_value(format!("{at} {text}"))
        .flex()
        .gap(px(EDGE))
        .py(px(PAD))
        .pl(px(EDGE - 2.))
        .pr(px(EDGE))
        .border_l_2()
        .border_color(edge)
        .bg(ground)
        .line_height(px(LINE))
        .child(mono(400, 11.).flex_none().text_color(quiet).child(at))
        .child(
            sans(400, 13.)
                .flex_1()
                .min_w_0()
                .text_color(ink.ink)
                .child(marked(text, apart, &Asked::default(), ink)),
        )
}

#[cfg(test)]
mod tests;
