//! Debug mode's Memory window: the app's memory by owner
//! (`ducktape_host::memory`), read on each frame the window draws, and the
//! app's windows and the OS's regions as it opens and on "Read regions again".

use super::super::WindowKey;
use super::super::entities::{Derived, Entities, Observed, Windows};
use super::super::ink::{Ink, Kind, button, h1, mono, sans, words};
use ducktape_host::locale::{Both, Tongue, Words};
use ducktape_host::memory::{self, Figure, Group, OsMemory, Owned, Region};
use gpui_kit::*;

const GROUPS: &[(Group, &str, Both<&str>)] = &[
    (
        Group::View,
        "views",
        Both::new("VIEWS · WASM MEMORY", "뷰 · WASM 메모리"),
    ),
    (
        Group::Notifier,
        "notifiers",
        Both::new("NOTIFIERS · WASM MEMORY", "알림기 · WASM 메모리"),
    ),
    (
        Group::Pictures,
        "pictures",
        Both::new("PICTURES THE VIEWS SENT", "뷰가 보낸 그림"),
    ),
    (
        Group::Rasters,
        "rasters",
        Both::new("DECODED PICTURES", "디코딩한 그림"),
    ),
    (
        Group::SvgRasters,
        "svg",
        Both::new("SVG RASTERS", "SVG 래스터"),
    ),
    (
        Group::Code,
        "code",
        Both::new(
            "COMPILED VIEW CODE · NOT IN THE FOOTPRINT",
            "컴파일한 뷰 코드 · 사용량에 들지 않음",
        ),
    ),
    (
        Group::PreparedCode,
        "prepared",
        Both::new("PREPARED WASM · NATIVE HEAP", "준비한 WASM · 네이티브 힙"),
    ),
    (
        Group::Fonts,
        "fonts",
        Both::new(
            "BUNDLED FONTS · NOT IN THE FOOTPRINT",
            "번들 글꼴 · 사용량에 들지 않음",
        ),
    ),
];

pub(in crate::shell) struct MemoryPane {
    key: WindowKey,
    windows: Entity<Windows>,
    dark: Observed<Derived<bool>>,
    handles: Vec<(u64, AnyWindowHandle)>,
    regions: Option<Vec<Region>>,
}

impl MemoryPane {
    pub(in crate::shell) fn new(
        app: &Entities,
        dark: &Entity<Derived<bool>>,
        key: WindowKey,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            key,
            windows: app.windows.clone(),
            dark: Observed::new(dark, cx),
            handles: handles(&app.windows, cx),
            regions: regions(),
        }
    }

    fn read_regions(&mut self, cx: &mut Context<Self>) {
        self.handles = handles(&self.windows, cx);
        self.regions = regions();
        cx.notify();
    }
}

fn handles(windows: &Entity<Windows>, cx: &App) -> Vec<(u64, AnyWindowHandle)> {
    (windows.read(cx).handles().iter())
        .map(|(key, handle)| (key.0, *handle))
        .collect()
}

fn regions() -> Option<Vec<Region>> {
    ducktape_host::contract::os()
        .memory(true)
        .and_then(|os| os.regions)
}

impl Render for MemoryPane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::perf::count(crate::perf::Key::Window(self.key), "renders.memory", 1);
        let ink = Ink::of(ducktape_host::theme::chosen(cx), *self.dark.read(cx).get());
        let mut reading = memory::read(false);
        let t = Tongue::of(cx);
        let handles: Vec<_> = (self.handles.iter())
            .map(|(key, handle)| {
                (
                    t.says(format!("window {key}"), format!("창 {key}")).into(),
                    *handle,
                )
            })
            .collect();
        memory::drawn(&mut reading, &handles, cx);
        let pane = cx.entity().downgrade();
        let again = move |cx: &mut App| {
            let _ = pane.update(cx, |pane, cx| pane.read_regions(cx));
        };
        page(
            reading.os.as_ref(),
            &reading.owners,
            self.regions.as_deref(),
            again,
            super::super::layouts::least_page(window),
            &ink,
            t,
        )
    }
}

fn mib(bytes: u64) -> Words {
    Words::as_is(format!("{:.1} MiB", bytes as f64 / (1024. * 1024.)))
}

fn page(
    os: Option<&OsMemory>,
    owners: &[Owned],
    regions: Option<&[Region]>,
    again: impl Fn(&mut App) + 'static,
    least: f32,
    ink: &Ink,
    t: Tongue,
) -> AnyElement {
    let section = |id: &str, title: Words| {
        mono(400, 12.)
            .text_color(ink.muted)
            .pt(px(24.))
            .pb(px(8.))
            .child(words(SharedString::from(id.to_owned()), title))
    };
    let said = |id: &str, text: Words| {
        sans(400, 13.)
            .text_color(ink.muted)
            .py(px(5.))
            .child(words(SharedString::from(id.to_owned()), text))
    };
    let row = |id: String, name: Words, value: Words| {
        div()
            .flex()
            .items_baseline()
            .gap(px(16.))
            .py(px(5.))
            .border_b_1()
            .border_color(ink.line)
            .child(
                sans(400, 13.)
                    .flex_1()
                    .min_w_0()
                    .text_color(ink.ink)
                    .child(words(SharedString::from(format!("{id}/name")), name)),
            )
            .child(
                mono(400, 12.)
                    .flex_shrink_0()
                    .text_color(ink.ink)
                    .child(words(SharedString::from(format!("{id}/value")), value)),
            )
    };
    let mut body = div()
        .flex()
        .flex_col()
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(16.))
                .child(h1("memory/heading", t.says("Memory", "메모리"), ink))
                .child(button(
                    "memory/regions",
                    t.says("Read regions again", "영역 다시 읽기"),
                    Kind::Small,
                    again,
                    false,
                    ink,
                )),
        )
        .child(said(
            "memory/lead",
            t.says(
                "Read on each frame this window draws, and the OS's regions when it opened and on Read regions again.",
                "이 창이 그릴 때마다 읽고, OS 영역은 창이 열릴 때와 영역 다시 읽기를 누를 때 읽습니다.",
            ),
        ))
        .child(section(
            "memory/os",
            t.says("AS THE OS COUNTS IT", "OS가 센 값"),
        ));
    match os {
        Some(os) => {
            let figure = match os.figure {
                Figure::Footprint => t.says(
                    "Footprint (Activity Monitor's figure)",
                    "사용량 (활동 모니터의 수치)",
                ),
                Figure::Resident => t.says("Resident pages", "상주 페이지"),
            };
            let figures = [
                ("total", figure, Some(os.bytes)),
                ("peak", t.says("Peak", "최대"), os.peak),
                (
                    "heap",
                    t.says(
                        "Heap in use (the allocator's figure)",
                        "쓰는 힙 (할당기의 수치)",
                    ),
                    os.heap,
                ),
                (
                    "graphics",
                    t.says("Graphics (the OS's ledger)", "그래픽 (OS의 장부)"),
                    os.graphics,
                ),
            ];
            for (id, name, bytes) in figures {
                if let Some(bytes) = bytes {
                    body = body.child(row(format!("memory/os/{id}"), name, mib(bytes)));
                }
            }
        }
        None => {
            body = body.child(said(
                "memory/os/none",
                t.says(
                    "This system reports no figure for the app.",
                    "이 시스템은 앱의 수치를 알려 주지 않습니다.",
                ),
            ))
        }
    }
    for &(group, id, title) in GROUPS {
        let title = title.said(t);
        let mut held: Vec<&Owned> = owners.iter().filter(|owned| owned.group == group).collect();
        if held.is_empty() {
            continue;
        }
        held.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.name.cmp(&b.name)));
        let total = held.iter().map(|owned| owned.bytes).sum();
        body = body.child(section(
            &format!("memory/{id}"),
            Words::as_is(format!("{title} · {}", mib(total))),
        ));
        for (n, owned) in held.into_iter().enumerate() {
            let value = match owned.resident {
                Some(resident) if resident != owned.bytes => t.says(
                    format!("{} · {} resident", mib(owned.bytes), mib(resident)),
                    format!("{} · 상주 {}", mib(owned.bytes), mib(resident)),
                ),
                _ => mib(owned.bytes),
            };
            body = body.child(row(
                format!("memory/{id}/{n}"),
                Words::as_is(owned.name.clone()),
                value,
            ));
        }
    }
    body = body.child(section(
        "memory/regions/title",
        t.says("OS REGIONS · DIRTY · RESIDENT", "OS 영역 · 더티 · 상주"),
    ));
    match regions {
        Some(regions) if !regions.is_empty() => {
            for (n, region) in regions.iter().enumerate() {
                body = body.child(row(
                    format!("memory/region/{n}"),
                    Words::as_is(region.kind.clone()),
                    Words::as_is(format!("{} · {}", mib(region.dirty), mib(region.resident))),
                ));
            }
        }
        _ => {
            body = body.child(said(
                "memory/region/none",
                t.says(
                    "This system reports no regions.",
                    "이 시스템은 영역을 알려 주지 않습니다.",
                ),
            ))
        }
    }
    let page = div().id("memory").size_full().overflow_scroll();
    crate::a11y::scrolls(page, Role::Document, t.says("Memory", "메모리"), ink.ink)
        .child(
            div()
                .mx_auto()
                .w_full()
                .min_w(px(least))
                .max_w(px(640.))
                .px(px(32.))
                .py(px(32.))
                .child(body),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests;
