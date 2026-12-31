//! Debug mode's Memory window: the app's memory by owner
//! (`ducktape_host::memory`), read on each frame the window draws, and the
//! app's windows and the OS's regions as it opens and on "Read regions again".

use super::super::WindowKey;
use super::super::entities::{Derived, Entities, Observed, Windows};
use super::super::ink::{BODY, Ink, Kind, SECONDARY, button, h1, mono, sans, words};
use ducktape_host::locale::{Phrase, Tongue, Words};
use ducktape_host::memory::{self, Figure, Group, OsMemory, Owned, Region};
use gpui_kit::*;

const GROUPS: &[(Group, &str, Phrase)] = &[
    (Group::View, "views", crate::sentences::views_wasm_memory),
    (
        Group::Notifier,
        "notifiers",
        crate::sentences::notifiers_wasm_memory,
    ),
    (
        Group::Pictures,
        "pictures",
        crate::sentences::pictures_views_sent,
    ),
    (
        Group::Rasters,
        "rasters",
        crate::sentences::decoded_pictures,
    ),
    (Group::SvgRasters, "svg", crate::sentences::svg_rasters),
    (
        Group::Code,
        "code",
        crate::sentences::compiled_view_code_not_in,
    ),
    (
        Group::PreparedCode,
        "prepared",
        crate::sentences::prepared_wasm_native_heap,
    ),
    (
        Group::Fonts,
        "fonts",
        crate::sentences::bundled_fonts_not_in_footprint,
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
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::perf::count(crate::perf::Key::Window(self.key), "renders.memory", 1);
        let ink = Ink::of(ducktape_host::theme::chosen(cx), *self.dark.read(cx).get());
        let mut reading = memory::read(false);
        let t = Tongue::of(cx);
        let handles: Vec<_> = (self.handles.iter())
            .map(|(key, handle)| (say!(t, window_key, key).into(), *handle))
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
    ink: &Ink,
    t: Tongue,
) -> AnyElement {
    let section = |id: &str, title: Words| {
        mono(400, SECONDARY)
            .text_color(ink.muted)
            .pt(px(24.))
            .pb(px(8.))
            .child(words(SharedString::from(id.to_owned()), title))
    };
    let said = |id: &str, text: Words| {
        sans(400, SECONDARY)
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
                sans(400, BODY)
                    .flex_1()
                    .min_w_0()
                    .text_color(ink.ink)
                    .child(words(SharedString::from(format!("{id}/name")), name)),
            )
            .child(
                mono(400, SECONDARY)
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
                .child(h1("memory/heading", say!(t, memory), ink))
                .child(button(
                    "memory/regions",
                    say!(t, read_regions_again),
                    Kind::Small,
                    again,
                    false,
                    ink,
                )),
        )
        .child(said("memory/lead", say!(t, read_on_each_frame_this)))
        .child(section("memory/os", say!(t, as_os_counts_it)));
    match os {
        Some(os) => {
            let figure = match os.figure {
                Figure::Footprint => say!(t, footprint_activity_monitors_figure),
                Figure::Resident => say!(t, resident_pages),
            };
            let figures = [
                ("total", figure, Some(os.bytes)),
                ("peak", say!(t, peak), os.peak),
                ("heap", say!(t, heap_in_use_allocators_figure), os.heap),
                ("graphics", say!(t, graphics_oss_ledger), os.graphics),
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
                say!(t, this_system_reports_no_figure),
            ))
        }
    }
    for (group, id, title) in GROUPS {
        let title = title.said(t);
        let mut held: Vec<&Owned> = owners
            .iter()
            .filter(|owned| owned.group == *group)
            .collect();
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
                Some(resident) if resident != owned.bytes => say!(
                    t,
                    bytes_resident_resident,
                    bytes = mib(owned.bytes),
                    resident = mib(resident)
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
        say!(t, os_regions_dirty_resident),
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
                say!(t, this_system_reports_no_regions),
            ))
        }
    }
    let page = div().id("memory").size_full().overflow_scroll();
    crate::a11y::scrolls(page, Role::Document, say!(t, memory), ink.ink)
        .child(
            div()
                .mx_auto()
                .w_full()
                .max_w(px(640.))
                .px(px(32.))
                .py(px(32.))
                .child(body),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests;
