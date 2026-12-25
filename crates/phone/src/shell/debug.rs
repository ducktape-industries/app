//! Debug mode's readout under Settings' Memory: the app's memory, its native owners and what each
//! open program's seat costs, with its view's activity, read while Settings draws it.

use super::look::{self, Labelled as _, Palette};
use super::stack::Opened;
use super::{Root, home};
use ducktape_host::locale::{Tongue, Words};
use ducktape_host::runtime::RailRow;
use ducktape_host::session::Seats;
use gpui_kit::{
    Context, Div, Entity, FontWeight, InteractiveElement as _, ParentElement as _, SharedString,
    Styled as _, div, px,
};
use rt::time::Instant;
use serde_json::Value;
use std::collections::VecDeque;

const WINDOW: usize = 4;
const FOOTPRINT: &str = "footprint";
const FOOTPRINT_PEAK: &str = "footprint.peak";

#[derive(Default)]
pub struct Readout {
    readings: VecDeque<(Instant, Value)>,
}

impl Readout {
    pub fn refresh(&mut self, shown: bool, cx: &mut Context<Root>) {
        if !shown {
            *self = Self::default();
            return;
        }
        self.read(cx.background_executor().now());
    }

    pub fn activity(&self, program: &str, instance: u64, t: Tongue) -> [Words; 2] {
        let name = format!("{program}/{instance}");
        let view = self
            .readings
            .back()
            .and_then(|(_, last)| last["views"].get(&name));
        let count = |stage: &str| {
            view.map(|view| view[stage].as_u64().unwrap_or(0))
                .map_or_else(|| "n/a".to_owned(), |count| count.to_string())
        };
        let (changed, received) = (count("tree.changes"), count("tree.arrivals"));
        let (renders, inputs) = (count("renders"), count("activations"));
        [
            t.says(
                format!("Trees {changed} changed / {received} received"),
                format!("트리 {received}개 받음 / {changed}개 바뀜"),
            ),
            t.says(
                format!("Host {renders} renders · {inputs} inputs"),
                format!("호스트 그리기 {renders}번 · 입력 {inputs}번"),
            ),
        ]
    }

    fn read(&mut self, now: Instant) {
        use ducktape_host::perf;
        perf::sample_rss();
        let (footprint, peak) = crate::os::footprint_bytes();
        for (stage, bytes) in [(FOOTPRINT, footprint), (FOOTPRINT_PEAK, peak)] {
            if let Some(bytes) = bytes {
                perf::gauge(perf::Key::Shell, stage, bytes);
            }
        }
        self.readings
            .push_back((now, ducktape_host::perf::snapshot(true)));
        if self.readings.len() > WINDOW {
            self.readings.pop_front();
        }
    }

    /// The app's line: its memory now and at its peak, by the figure the
    /// system keeps (iOS: its footprint; Linux and Android: its resident
    /// pages), one figure for both.
    pub fn app(&self, t: Tongue) -> Words {
        let shell = |stage: &str| {
            let (_, last) = self.readings.back()?;
            last["shell"][stage]["last"].as_u64()
        };
        let (word, now, peak) = match shell(FOOTPRINT) {
            Some(_) => (t.says("footprint", "사용량"), FOOTPRINT, FOOTPRINT_PEAK),
            None => (t.says("resident", "상주"), "rss.current", "rss.peak"),
        };
        let (now, peak) = (mib(shell(now)), mib(shell(peak)));
        t.says(
            format!("app process {now} {word} · peak {peak}"),
            format!("앱 프로세스 {word} {now} · 최대 {peak}"),
        )
    }

    /// What `program`'s seat `instance` costs over the readings, its
    /// view's linear memory `memory` beside.
    pub fn cost(&self, program: &str, instance: u64, memory: Option<usize>) -> Cost {
        let name = format!("{program}/{instance}");
        let at = |reading: &Value, stage: &str, field: &str| {
            reading["views"][name.as_str()][stage][field].as_u64()
        };
        let rate = |stage: &str, field: &str| {
            let ((then, first), (now, last)) = (self.readings.front()?, self.readings.back()?);
            let seconds = now.saturating_duration_since(*then).as_secs_f64();
            let grew = at(last, stage, field)
                .unwrap_or(0)
                .saturating_sub(at(first, stage, field).unwrap_or(0));
            (seconds > 0.).then(|| grew as f64 / seconds)
        };
        Cost {
            memory,
            busy_us: rate("tick.call", "sum"),
            ticks: rate("tick.call", "n"),
            fuel: self
                .readings
                .back()
                .and_then(|(_, last)| at(last, "fuel.tick", "last")),
        }
    }
}

/// One program's cost, as its two lines say it; `None` is a number not to
/// be had (no view running, a rate before its second reading).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Cost {
    /// Its view's linear memory, bytes.
    pub memory: Option<usize>,
    /// The time its ticks took, µs per second.
    pub busy_us: Option<f64>,
    /// Its ticks (each one call into the view, one frame back), per second.
    pub ticks: Option<f64>,
    /// The fuel its last tick burned.
    pub fuel: Option<u64>,
}

impl Cost {
    /// Its lines: memory and time, then ticks and fuel, each with its unit.
    pub fn lines(&self, t: Tongue) -> [Words; 2] {
        let or = |shown: Option<String>| shown.unwrap_or_else(|| "n/a".to_owned());
        let memory = mib(self.memory.map(|bytes| bytes as u64));
        let busy = or(self.busy_us.map(|us| format!("{:.1}", us / 1000.)));
        let ticks = or(self.ticks.map(|ticks| format!("{ticks:.1}")));
        let fuel = or(self.fuel.map(|fuel| match fuel {
            0..1_000 => fuel.to_string(),
            1_000..1_000_000 => format!("{:.1}k", fuel as f64 / 1e3),
            _ => format!("{:.1}M", fuel as f64 / 1e6),
        }));
        [
            t.says(
                format!("WASM {memory} · cpu {busy} ms/s"),
                format!("WASM {memory} · CPU {busy} ms/초"),
            ),
            t.says(
                format!("{ticks} ticks/s · last tick {fuel} fuel"),
                format!("틱 {ticks}번/초 · 마지막 틱 연료 {fuel}"),
            ),
        ]
    }
}

pub(super) fn native(owners: &[ducktape_host::memory::Owned], t: Tongue) -> [Words; 3] {
    use ducktape_host::memory::Group;
    let bytes = |group| {
        owners
            .iter()
            .filter(|owner| owner.group == group)
            .map(|owner| owner.bytes)
            .sum()
    };
    let code = mib(Some(bytes(Group::PreparedCode)));
    let source = mib(Some(bytes(Group::Pictures)));
    let decoded = mib(Some(bytes(Group::Rasters)));
    [
        t.says(
            "Tracked native buffers (not total footprint)",
            "따로 세는 네이티브 버퍼 (전체 사용량 아님)",
        ),
        t.says(format!("WASM code {code}"), format!("WASM 코드 {code}")),
        t.says(
            format!("Images {source} source · {decoded} decoded"),
            format!("그림 원본 {source} · 디코딩 {decoded}"),
        ),
    ]
}

fn mib(bytes: Option<u64>) -> String {
    match bytes {
        Some(bytes) => format!("{:.1} MiB", bytes as f64 / (1024. * 1024.)),
        None => "n/a".to_owned(),
    }
}

pub fn costs(
    readout: &Readout,
    seats: &Entity<Seats>,
    opened: &[Opened],
    rows: &[RailRow],
    palette: Palette,
    cx: &mut Context<Root>,
) -> Div {
    let t = Tongue::of(cx);
    let mono = |text: Words| {
        palette
            .text(look::CAPTION, FontWeight::NORMAL, palette.muted())
            .font_family(ducktape_host::fonts::FAMILY_MONO)
            .child(text)
    };
    let mut reading = ducktape_host::memory::read(false);
    ducktape_host::memory::drawn(&mut reading, &[], cx);
    let elsewhere = cfg!(target_os = "ios").then(|| {
        t.says(
            "View WASM is in WebKit's separate process",
            "화면의 WASM은 WebKit의 별도 프로세스에 있습니다",
        )
    });
    let of_the_app: Vec<Words> = [readout.app(t)].into_iter().chain(elsewhere).collect();
    let native = native(&reading.owners, t);
    let read = Words::joined(of_the_app.iter().chain(&native).cloned(), ". ");
    let app = div()
        .id("debug/app")
        .label(read)
        .debug_selector(|| "debug/app".to_owned())
        .children(of_the_app.into_iter().map(mono))
        .child(
            div()
                .id("debug/native")
                .debug_selector(|| "debug/native".to_owned())
                .children(native.map(mono)),
        );
    let programs: Vec<_> = (opened.iter())
        .filter(|opened| opened.seated)
        .map(|opened| {
            let program = opened.program;
            let name = home::row_of(rows, program)
                .as_ref()
                .map_or_else(|| program.to_owned(), home::name_of);
            let seat = seats.read(cx).seat(opened.instance);
            let memory = seat.and_then(|seat| seat.read(cx).memory_bytes());
            let id = format!("debug/{}", ducktape_host::runtime::slug(program));
            let name = Words::as_is(name);
            let cost = readout.cost(program, opened.instance, memory).lines(t);
            let lines: Vec<Words> = cost
                .into_iter()
                .chain(readout.activity(program, opened.instance, t))
                .collect();
            let read = [name.clone()].into_iter().chain(lines.iter().cloned());
            div()
                .id(SharedString::from(id.clone()))
                .label(Words::joined(read, ". "))
                .debug_selector(move || id.clone())
                .pt(px(look::gap::SM))
                .child(
                    palette
                        .text(look::CAPTION, FontWeight::MEDIUM, palette.muted())
                        .child(name),
                )
                .children(lines.into_iter().map(mono))
        })
        .collect();
    div()
        .px(px(look::GUTTER))
        .py(px(look::gap::SM))
        .flex()
        .flex_col()
        .child(app)
        .children(programs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_subsets_do_not_count_view_memory_or_clean_code() {
        use ducktape_host::memory::{Group, Owned};
        let owners: Vec<_> = [
            (Group::PreparedCode, 2),
            (Group::PreparedCode, 3),
            (Group::Pictures, 4),
            (Group::Rasters, 6),
            (Group::View, 50),
            (Group::Code, 60),
        ]
        .into_iter()
        .map(|(group, mib)| Owned {
            group,
            name: "owner".to_owned(),
            bytes: mib << 20,
            resident: None,
            clean: group == Group::Code,
        })
        .collect();
        assert_eq!(
            native(&owners, Tongue::English),
            [
                "Tracked native buffers (not total footprint)",
                "WASM code 5.0 MiB",
                "Images 4.0 MiB source · 6.0 MiB decoded",
            ]
        );
    }

    #[test]
    fn activity_reads_only_the_requested_view_and_preserves_stage_meanings() {
        let readout = Readout {
            readings: [(
                Instant::now(),
                serde_json::json!({
                    "views": {
                        "chat/7": {
                            "tree.arrivals": 12,
                            "tree.changes": 3,
                            "renders": 17,
                            "activations": 2
                        },
                        "chat/8": { "renders": 99 }
                    }
                }),
            )]
            .into(),
        };
        assert_eq!(
            readout.activity("chat", 7, Tongue::English),
            [
                "Trees 3 changed / 12 received",
                "Host 17 renders · 2 inputs"
            ]
        );
        assert_eq!(
            readout.activity("chat", 8, Tongue::English),
            ["Trees 0 changed / 0 received", "Host 99 renders · 0 inputs"]
        );
        assert_eq!(
            Readout::default().activity("chat", 7, Tongue::English),
            [
                "Trees n/a changed / n/a received",
                "Host n/a renders · n/a inputs"
            ]
        );
    }

    #[test]
    fn a_number_not_had_reads_n_a_and_each_says_its_unit() {
        let none = Readout::default();
        assert_eq!(
            none.app(Tongue::English),
            "app process n/a resident · peak n/a"
        );
        let read = |shell: Value| Readout {
            readings: [(Instant::now(), serde_json::json!({ "shell": shell }))].into(),
        };
        let resident = serde_json::json!({
            "rss.current": { "last": 3 << 20 },
            "rss.peak": { "last": 8 << 20 },
        });
        assert_eq!(
            read(resident.clone()).app(Tongue::English),
            "app process 3.0 MiB resident · peak 8.0 MiB"
        );
        let mut footprint = resident;
        footprint["footprint"] = serde_json::json!({ "last": 2 << 20 });
        assert_eq!(
            read(footprint.clone()).app(Tongue::English),
            "app process 2.0 MiB footprint · peak n/a"
        );
        footprint["footprint.peak"] = serde_json::json!({ "last": 5 << 20 });
        assert_eq!(
            read(footprint).app(Tongue::English),
            "app process 2.0 MiB footprint · peak 5.0 MiB"
        );
        assert_eq!(
            none.cost("chat", 1, None).lines(Tongue::English),
            [
                "WASM n/a · cpu n/a ms/s",
                "n/a ticks/s · last tick n/a fuel"
            ]
        );
        assert_eq!(none.app(Tongue::Korean), "앱 프로세스 상주 n/a · 최대 n/a");
        let cost = Cost {
            memory: Some(3 << 20),
            busy_us: Some(1500.),
            ticks: Some(2.),
            fuel: Some(1_300_000),
        };
        assert_eq!(
            cost.lines(Tongue::English),
            [
                "WASM 3.0 MiB · cpu 1.5 ms/s",
                "2.0 ticks/s · last tick 1.3M fuel"
            ]
        );
    }
}
