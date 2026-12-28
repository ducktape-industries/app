//! What the halo log's window draws of its reader: a line's colours and its marks, whether the halo runs,
//! what stands where no line does, and the way back to the newest.
use super::{Asked, Least, Reader, Showing};
use crate::a11y::Control as _;
use crate::shell::ink::{self, Ink, Kind, sans, words};
use ducktape_host::contract::{HaloLog, HaloStop};
use ducktape_host::locale::{Both, Tongue, Words};
use ducktape_host::motion::FADE;
use ducktape_host::session::HaloRun;
use gpui_kit::*;
use std::ops::Range;
use tracing::Level;

pub(in crate::shell) struct Tint {
    pub(in crate::shell) edge: Hsla,
    pub(in crate::shell) ground: Hsla,
    pub(in crate::shell) quiet: Hsla,
}

impl Tint {
    pub(in crate::shell) fn of(level: Level, ink: &Ink) -> Self {
        let (edge, ground, quiet) = match level {
            Level::ERROR => (ink.danger, ink.danger_ground, ink.ink),
            Level::WARN => (ink.warning, ink.warning_ground, ink.ink),
            _ => (transparent_black(), transparent_black(), ink.muted),
        };
        Self {
            edge,
            ground,
            quiet,
        }
    }
}

/// `text` with the words asked for on a ground of their own, over what else is set apart in it.
pub(in crate::shell) fn marked(
    text: SharedString,
    apart: impl IntoIterator<Item = (Range<usize>, HighlightStyle)>,
    asked: &Asked,
    ink: &Ink,
) -> StyledText {
    let ground = HighlightStyle {
        background_color: Some(ink.strong),
        ..HighlightStyle::default()
    };
    let marks = asked.marks(&text).into_iter().map(|mark| (mark, ground));
    let apart = apart.into_iter().filter(|(range, _)| !range.is_empty());
    let highlights: Vec<_> = combine_highlights(apart, marks).collect();
    StyledText::new(text).with_highlights(highlights)
}

pub(in crate::shell) fn state(run: &HaloRun, ink: &Ink, t: Tongue) -> Div {
    let (dot, said) = match run {
        HaloRun::Off | HaloRun::Waits(_) => (ink.muted, t.says("Off", "꺼짐")),
        HaloRun::Starting => (ink.muted, t.says("Starting", "시작하는 중")),
        HaloRun::Listed => (ink.ok, t.says("Live", "실시간")),
        HaloRun::Stopped(HaloStop::TakenOut) => (ink.muted, t.says("Stopped", "멈춤")),
        HaloRun::Stopped(_) => (ink.danger, t.says("Stopped", "멈춤")),
    };
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(8.))
        .child(div().size(px(8.)).rounded_full().bg(dot))
        .child(sans(500, 12.).child(words("halo-log/state", said)))
}

pub(in crate::shell) fn appearing(
    row: impl IntoElement + Styled + 'static,
    place: u64,
    clock: &AnimationClock,
) -> AnyElement {
    let fade = Animation::new(FADE.duration).with_easing(ease_in_out);
    row.with_animation(("halo-log/arrives", place), fade, |row, now| {
        row.opacity(now)
    })
    .on_clock(clock)
    .into_any_element()
}

pub(in crate::shell) fn beginning(ink: &Ink, t: Tongue) -> Div {
    sans(400, 12.)
        .px(px(12.))
        .py(px(4.))
        .text_color(ink.muted)
        .child(words(
            "halo-log/beginning",
            t.says(
                "The log begins here. Nothing earlier is kept.",
                "로그의 처음입니다. 앞의 줄은 남아 있지 않습니다.",
            ),
        ))
}

fn reading_said(asked: &Asked, t: Tongue) -> Words {
    match *asked == Asked::default() {
        true => t.says("Reading earlier lines", "앞의 줄을 읽는 중"),
        false => t.says("Searching earlier lines", "앞쪽을 더 찾는 중"),
    }
}

/// Above the first line, while the ones before it are being read.
pub(in crate::shell) fn reading(read: &Reader, ink: &Ink, t: Tongue) -> Option<Div> {
    read.reads_above().then(|| {
        sans(500, 12.)
            .flex()
            .flex_none()
            .items_center()
            .gap(px(6.))
            .h(px(28.))
            .px(px(12.))
            .child(ink::spinner("halo-log/reading", ink.ink))
            .child(words(
                "halo-log/reading-said",
                reading_said(read.asked(), t),
            ))
    })
}

fn none_found(asked: &Asked, t: Tongue) -> Words {
    match (asked.has_words(), asked.least) {
        (true, _) | (_, Least::Any) => t.says(
            "No line kept holds that. The whole log was searched.",
            "찾는 줄이 없습니다. 로그의 처음까지 모두 찾았습니다.",
        ),
        (false, Least::Warnings) => t.says(
            "No warnings or errors. The whole log was searched.",
            "경고도 오류도 없습니다. 로그의 처음까지 모두 찾았습니다.",
        ),
        (false, Least::Errors) => t.says(
            "No errors. The whole log was searched.",
            "오류가 없습니다. 로그의 처음까지 모두 찾았습니다.",
        ),
    }
}

/// What stands in the lines' stead, that there are none or that they can't be read, and over them,
/// away from the newest, the way back to it.
pub(in crate::shell) fn over(
    reader: &Entity<Reader>,
    ink: &Ink,
    t: Tongue,
    cx: &App,
) -> Vec<AnyElement> {
    let read = reader.read(cx);
    let instead = match (read.unread(), read.showing()) {
        (Some(why), _) => Some(t.says(
            format!("The log could not be read: {why}"),
            format!("로그를 읽지 못했습니다: {why}"),
        )),
        (None, Showing::Lines) => None,
        (None, Showing::Reading) => Some(reading_said(read.asked(), t)),
        (None, Showing::Nothing) => Some(t.says("No lines yet", "아직 줄이 없습니다")),
        (None, Showing::NothingFound) => Some(none_found(read.asked(), t)),
    };
    let finds_nothing = read.unread().is_none() && read.showing() == Showing::NothingFound;
    let mut over = Vec::new();
    if let Some(said) = instead {
        let cleared = reader.clone();
        let clear = finds_nothing.then(|| {
            ink::button_named(
                "halo-log/clear",
                t.says("Show every line", "모든 줄 보기"),
                t.says("Show every line", "모든 줄 보기"),
                Kind::Small,
                move |cx| cleared.update(cx, |reader, cx| reader.every_line(cx)),
                ink,
            )
        });
        over.push(
            div()
                .absolute()
                .inset_0()
                .flex()
                .flex_col()
                .gap(px(12.))
                .items_center()
                .justify_center()
                .child(
                    sans(400, 13.)
                        .text_color(ink.muted)
                        .child(words("halo-log/instead", said)),
                )
                .children(clear)
                .into_any_element(),
        );
    }
    over.extend(
        read.newer()
            .map(|newer| back(newer, reader.clone(), ink, t).into_any_element()),
    );
    over
}

fn back(newer: usize, reader: Entity<Reader>, ink: &Ink, t: Tongue) -> Div {
    let label = match newer {
        0 => t.says("Newest", "맨 아래로"),
        1 => t.says("1 new line", "새 줄 1개"),
        newer => t.says(format!("{newer} new lines"), format!("새 줄 {newer}개")),
    };
    let button = crate::a11y::keyboard(
        sans(500, 12.)
            .id("halo-log/newest")
            .control(Role::Button, label.clone()),
        ink.ring(true),
    )
    .occlude()
    .flex()
    .items_center()
    .gap(px(6.))
    .h(px(28.))
    .px(px(12.))
    .rounded_full()
    .cursor_pointer()
    .bg(ink.ink)
    .text_color(ink.bg)
    .on_click(move |_, _, cx| {
        cx.stop_propagation();
        reader.update(cx, |reader, cx| reader.newest(cx))
    })
    .child(label)
    .child(component::Icon::new(assets::IconName::ArrowDown).size(px(12.)));
    div()
        .absolute()
        .bottom(px(12.))
        .left_0()
        .right_0()
        .flex()
        .justify_center()
        .child(button)
}

#[cfg(target_os = "macos")]
const SHOW: Both<&str> = Both::new("Show in Finder", "Finder에서 보기");
#[cfg(not(target_os = "macos"))]
const SHOW: Both<&str> = Both::new("Show in folder", "폴더에서 보기");

pub(in crate::shell) fn show_file(log: &dyn HaloLog, ink: &Ink, t: Tongue) -> AnyElement {
    let path = log.path().to_owned();
    let show = SHOW.said(t);
    ink::button_named(
        "halo-log/show-file",
        show.clone(),
        show,
        Kind::Small,
        move |cx| cx.reveal_path(&path),
        ink,
    )
}
