//! Debug memory, cost and view activity read when the Open tab draws.

use super::Root;
use gpui_kit::Context;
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

    pub fn activity(&self, program: &str, instance: u64) -> [String; 2] {
        let name = format!("{program}/{instance}");
        let view = self
            .readings
            .back()
            .and_then(|(_, last)| last["views"].get(&name));
        let count = |stage: &str| {
            view.map(|view| view[stage].as_u64().unwrap_or(0))
                .map_or_else(|| "n/a".to_owned(), |count| count.to_string())
        };
        [
            format!(
                "Trees {} changed / {} received",
                count("tree.changes"),
                count("tree.arrivals")
            ),
            format!(
                "Host {} renders · {} inputs",
                count("renders"),
                count("activations")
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
    pub fn app(&self) -> String {
        let shell = |stage: &str| {
            let (_, last) = self.readings.back()?;
            last["shell"][stage]["last"].as_u64()
        };
        let (word, now, peak) = match shell(FOOTPRINT) {
            Some(_) => ("footprint", FOOTPRINT, FOOTPRINT_PEAK),
            None => ("resident", "rss.current", "rss.peak"),
        };
        format!(
            "app process {} {word} · peak {}",
            mib(shell(now)),
            mib(shell(peak))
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
    pub fn lines(&self) -> [String; 2] {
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
            format!("WASM {memory} · cpu {busy} ms/s"),
            format!("{ticks} ticks/s · last tick {fuel} fuel"),
        ]
    }
}

pub(super) fn native(owners: &[ducktape_host::memory::Owned]) -> [String; 3] {
    use ducktape_host::memory::Group;
    let bytes = |group| {
        owners
            .iter()
            .filter(|owner| owner.group == group)
            .map(|owner| owner.bytes)
            .sum()
    };
    [
        "Tracked native buffers (not total footprint)".to_owned(),
        format!("WASM code {}", mib(Some(bytes(Group::PreparedCode)))),
        format!(
            "Images {} source · {} decoded",
            mib(Some(bytes(Group::Pictures))),
            mib(Some(bytes(Group::Rasters)))
        ),
    ]
}

fn mib(bytes: Option<u64>) -> String {
    match bytes {
        Some(bytes) => format!("{:.1} MiB", bytes as f64 / (1024. * 1024.)),
        None => "n/a".to_owned(),
    }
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
            native(&owners),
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
            readout.activity("chat", 7),
            [
                "Trees 3 changed / 12 received",
                "Host 17 renders · 2 inputs"
            ]
        );
        assert_eq!(
            readout.activity("chat", 8),
            ["Trees 0 changed / 0 received", "Host 99 renders · 0 inputs"]
        );
        assert_eq!(
            Readout::default().activity("chat", 7),
            [
                "Trees n/a changed / n/a received",
                "Host n/a renders · n/a inputs"
            ]
        );
    }

    #[test]
    fn a_number_not_had_reads_n_a_and_each_says_its_unit() {
        let none = Readout::default();
        assert_eq!(none.app(), "app process n/a resident · peak n/a");
        let read = |shell: Value| Readout {
            readings: [(Instant::now(), serde_json::json!({ "shell": shell }))].into(),
        };
        let resident = serde_json::json!({
            "rss.current": { "last": 3 << 20 },
            "rss.peak": { "last": 8 << 20 },
        });
        assert_eq!(
            read(resident.clone()).app(),
            "app process 3.0 MiB resident · peak 8.0 MiB"
        );
        let mut footprint = resident;
        footprint["footprint"] = serde_json::json!({ "last": 2 << 20 });
        assert_eq!(
            read(footprint.clone()).app(),
            "app process 2.0 MiB footprint · peak n/a"
        );
        footprint["footprint.peak"] = serde_json::json!({ "last": 5 << 20 });
        assert_eq!(
            read(footprint).app(),
            "app process 2.0 MiB footprint · peak 5.0 MiB"
        );
        assert_eq!(
            none.cost("chat", 1, None).lines(),
            [
                "WASM n/a · cpu n/a ms/s".to_owned(),
                "n/a ticks/s · last tick n/a fuel".to_owned()
            ]
        );
        let cost = Cost {
            memory: Some(3 << 20),
            busy_us: Some(1500.),
            ticks: Some(2.),
            fuel: Some(1_300_000),
        };
        assert_eq!(
            cost.lines(),
            [
                "WASM 3.0 MiB · cpu 1.5 ms/s".to_owned(),
                "2.0 ticks/s · last tick 1.3M fuel".to_owned()
            ]
        );
    }
}
