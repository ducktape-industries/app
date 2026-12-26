//! Performance counters, on with `DUCKTAPE_PERF=1` (or the phone's debug
//! mode, [`switch`]), read at `GET /perf` (docs/perf/README.md). One registry for the shell, its windows and every view
//! instance, keyed by `(Key, stage)`. Off, every hook is one relaxed atomic
//! load: [`time`] returns `None` before it reads the clock and the writers
//! return before the lock. On, a sample costs a lock, a map lookup and one
//! write into a ring or a histogram. `ducktape::perf` is the one tracing target: the per-tick fuel
//! event and one debug event per sample, filtered at the callsite, plus
//! `perf_summary` and `view_perf` at info.

use hdrhistogram::Histogram;
use rt::time::Instant;
use std::collections::{BTreeMap, btree_map::Entry};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::Duration;

use crate::runtime::WindowKey;

#[cfg(feature = "ui")]
pub mod draws;

struct Switch {
    on: AtomicBool,
    switched: AtomicBool,
    watchers: Mutex<usize>,
}

impl Switch {
    const fn off() -> Self {
        Self {
            on: AtomicBool::new(false),
            switched: AtomicBool::new(false),
            watchers: Mutex::new(0),
        }
    }

    fn set(&self, change: impl FnOnce(&AtomicBool, &mut usize)) {
        let mut watchers = self
            .watchers
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        change(&self.switched, &mut watchers);
        let on = self.switched.load(Ordering::Relaxed) || *watchers > 0;
        self.on.store(on, Ordering::Relaxed);
    }
}

#[cfg(not(any(test, feature = "test-support")))]
fn with_switch<R>(read: impl FnOnce(&Switch) -> R) -> R {
    static SWITCH: Switch = Switch::off();
    read(&SWITCH)
}

#[cfg(any(test, feature = "test-support"))]
fn with_switch<R>(read: impl FnOnce(&Switch) -> R) -> R {
    thread_local!(static SWITCH: Switch = const { Switch::off() });
    SWITCH.with(read)
}

static T0: OnceLock<Instant> = OnceLock::new();

const PERCENTILE_SAMPLE_WINDOW: usize = 256;
const SUMMARY_EVERY: Duration = Duration::from_secs(600);
const RSS_EVERY: Duration = Duration::from_secs(1);

pub fn startup_elapsed() -> Option<Duration> {
    T0.get().map(Instant::elapsed)
}

pub fn on() -> bool {
    with_switch(|switch| switch.on.load(Ordering::Relaxed))
}

/// Called first thing in `main`: `t0` for the startup marks, and with
/// `DUCKTAPE_PERF=1` the switch and the sampler thread.
pub fn start() {
    T0.get_or_init(Instant::now);
    let asked = std::env::var("DUCKTAPE_PERF").ok();
    if asked.as_deref().map(str::trim) != Some("1") {
        return;
    }
    switch(true);
    let _ = std::thread::Builder::new().name("perf".into()).spawn(|| {
        let mut next_summary = Instant::now() + SUMMARY_EVERY;
        loop {
            std::thread::sleep(RSS_EVERY);
            sample_rss();
            if Instant::now() >= next_summary {
                next_summary += SUMMARY_EVERY;
                summary();
            }
        }
    });
}

/// Turns the counters on or off while the app runs (the phone's debug
/// mode, `Prefs::debug`). Off, every hook is the one relaxed load again;
/// what was counted stays for the next time on. The RSS sampler thread is
/// `DUCKTAPE_PERF=1`'s alone: a shell that switches the counters on reads
/// RSS itself, when it shows it ([`sample_rss`]).
pub fn switch(on: bool) {
    with_switch(|switch| switch.set(|switched, _| switched.store(on, Ordering::Relaxed)));
}

/// A view holding the counters on (`perf.record`): they count while any is held, and go back to
/// what [`switch`] last said when the last one drops.
pub struct Watching(());

pub fn watch() -> Watching {
    with_switch(|switch| switch.set(|_, watchers| *watchers += 1));
    Watching(())
}

impl Drop for Watching {
    fn drop(&mut self) {
        with_switch(|switch| switch.set(|_, watchers| *watchers = watchers.saturating_sub(1)));
    }
}

/// What the registry holds for one stage of a seat.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reading {
    /// A counter's total.
    Count(u64),
    /// A gauge's largest and latest value.
    Gauge { max: u64, last: u64 },
    /// A histogram's count, sum and largest sample since the last reset.
    Samples { n: u64, sum: u64, max: u64 },
}

/// One seat's stages, as [`seats`] reads them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SeatReadings {
    pub program: &'static str,
    pub instance: u64,
    pub stages: BTreeMap<&'static str, Reading>,
}

/// The seats `open` names, after `after` in (program, instance) order, at most `limit` of them,
/// and whether more follow. A closed seat's rows stay counted and go unlisted.
pub fn seats(
    after: Option<(&str, u64)>,
    limit: usize,
    open: &[(&'static str, u64)],
) -> (Vec<SeatReadings>, bool) {
    let registry = registry();
    let first_after = after.map_or(0, |after| open.partition_point(|&seat| seat <= after));
    let mut seats: Vec<SeatReadings> = Vec::new();
    for &(program, instance) in &open[first_after..] {
        let stages: BTreeMap<&'static str, Reading> =
            rows_of(&registry, Key::View { program, instance })
                .map(|(stage, metric)| (stage, reading(metric)))
                .collect();
        if stages.is_empty() {
            continue;
        }
        if seats.len() == limit {
            return (seats, true);
        }
        seats.push(SeatReadings {
            program,
            instance,
            stages,
        });
    }
    (seats, false)
}

fn rows_of(registry: &Registry, key: Key) -> impl Iterator<Item = (&'static str, &Metric)> + '_ {
    (registry.metrics.range((key, "")..))
        .take_while(move |((row, _), _)| *row == key)
        .map(|((_, stage), metric)| (*stage, metric))
}

fn reading(metric: &Metric) -> Reading {
    match metric {
        Metric::Count(total) => Reading::Count(*total),
        Metric::Gauge { max, last } => Reading::Gauge {
            max: *max,
            last: *last,
        },
        Metric::Hist(samples) => Reading::Samples {
            n: samples.n,
            sum: samples.sum,
            max: samples.max,
        },
        Metric::Spread(spread) => Reading::Samples {
            n: spread.values.len(),
            sum: spread.sum,
            max: spread.values.max(),
        },
    }
}

/// What a sample belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Key {
    /// One seat: the program and the widget instance showing it.
    View {
        program: &'static str,
        instance: u64,
    },
    /// Every seat of the program that is gone, in one.
    Closed {
        program: &'static str,
    },
    Window(WindowKey),
    /// Startup, the entities' methods, I/O, RSS.
    Shell,
}

enum Metric {
    Count(u64),
    Gauge { max: u64, last: u64 },
    Hist(Samples),
    Spread(Spread),
}

impl Metric {
    fn take_in(&mut self, other: Self) {
        match (self, other) {
            (Self::Count(n), Self::Count(more)) => *n += more,
            (Self::Gauge { max, .. }, Self::Gauge { max: other, .. }) => *max = (*max).max(other),
            (Self::Hist(samples), Self::Hist(other)) => samples.take_in(&other),
            (Self::Spread(spread), Self::Spread(other)) => {
                spread.values += &other.values;
                spread.sum += other.sum;
            }
            (kept, other) => *kept = other,
        }
    }

    /// What it leaves behind as its seat goes: nothing is held there any more.
    fn left(self) -> Self {
        match self {
            Self::Gauge { max, .. } => Self::Gauge { max, last: 0 },
            kept => kept,
        }
    }
}

struct Samples {
    n: u64,
    sum: u64,
    max: u64,
    last: u64,
    ring: Box<[u64; PERCENTILE_SAMPLE_WINDOW]>,
}

impl Samples {
    fn new() -> Self {
        Self {
            n: 0,
            sum: 0,
            max: 0,
            last: 0,
            ring: Box::new([0; PERCENTILE_SAMPLE_WINDOW]),
        }
    }

    fn push(&mut self, value: u64) {
        self.ring[(self.n as usize) % PERCENTILE_SAMPLE_WINDOW] = value;
        self.n += 1;
        self.sum += value;
        self.max = self.max.max(value);
        self.last = value;
    }

    fn recent(&self) -> &[u64] {
        &self.ring[..(self.n as usize).min(PERCENTILE_SAMPLE_WINDOW)]
    }

    fn take_in(&mut self, other: &Self) {
        let (n, sum) = (self.n + other.n, self.sum + other.sum);
        for value in other.recent() {
            self.push(*value);
        }
        (self.n, self.sum) = (n, sum);
        (self.max, self.last) = (self.max.max(other.max), other.last);
    }
}

/// Every value since the last reset, each to two digits.
struct Spread {
    values: Histogram<u32>,
    sum: u64,
}

impl Spread {
    fn of(value: u64) -> Self {
        let mut spread = Self {
            values: Histogram::new(2).expect("a histogram holds two digits"),
            sum: 0,
        };
        spread.push(value);
        spread
    }

    fn push(&mut self, value: u64) {
        self.values += value;
        self.sum += value;
    }
}

struct Registry {
    metrics: BTreeMap<(Key, &'static str), Metric>,
    marks: BTreeMap<&'static str, u64>,
    since: Instant,
    changed: bool,
}

fn registry() -> MutexGuard<'static, Registry> {
    static REGISTRY: OnceLock<Mutex<Registry>> = OnceLock::new();
    REGISTRY
        .get_or_init(|| {
            Mutex::new(Registry {
                metrics: BTreeMap::new(),
                marks: BTreeMap::new(),
                since: Instant::now(),
                changed: false,
            })
        })
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// A running measurement; its drop records the elapsed µs.
pub struct Timer {
    key: Key,
    stage: &'static str,
    started: Instant,
}

impl Timer {
    pub fn started(&self) -> Instant {
        self.started
    }
}

impl Drop for Timer {
    fn drop(&mut self) {
        let us = self.started.elapsed().as_micros() as u64;
        write(self.key, self.stage, us, true, |metric| match metric {
            Metric::Hist(samples) => samples.push(us),
            other => *other = fresh_hist(us),
        });
    }
}

fn fresh_hist(value: u64) -> Metric {
    let mut samples = Samples::new();
    samples.push(value);
    Metric::Hist(samples)
}

/// `None` when off: the caller never takes an `Instant`.
pub fn time(key: Key, stage: &'static str) -> Option<Timer> {
    on().then(|| Timer {
        key,
        stage,
        started: Instant::now(),
    })
}

pub fn count(key: Key, stage: &'static str, n: u64) {
    write(key, stage, n, true, |metric| match metric {
        Metric::Count(total) => *total += n,
        other => *other = Metric::Count(n),
    });
}

/// Keeps the largest and the latest value.
pub fn gauge(key: Key, stage: &'static str, value: u64) {
    gauge_flagging(key, stage, value, true);
}

fn gauge_flagging(key: Key, stage: &'static str, value: u64, flag: bool) {
    write(key, stage, value, flag, |metric| match metric {
        Metric::Gauge { max, last } => {
            *max = (*max).max(value);
            *last = value;
        }
        other => {
            *other = Metric::Gauge {
                max: value,
                last: value,
            }
        }
    });
}

/// A sample that is not a time: fuel, bytes, a count per tick.
pub fn record(key: Key, stage: &'static str, value: u64) {
    write(key, stage, value, true, |metric| match metric {
        Metric::Hist(samples) => samples.push(value),
        other => *other = fresh_hist(value),
    });
}

pub fn spread(key: Key, stage: &'static str, value: u64) {
    write(key, stage, value, true, |metric| match metric {
        Metric::Spread(spread) => spread.push(value),
        other => *other = Metric::Spread(Spread::of(value)),
    });
}

fn write(key: Key, stage: &'static str, value: u64, flag: bool, apply: impl FnOnce(&mut Metric)) {
    if !on() {
        return;
    }
    tracing::debug!(target: "ducktape::perf", ?key, stage, value);
    let mut registry = registry();
    let slot = registry
        .metrics
        .entry((key, stage))
        .or_insert(Metric::Count(0));
    apply(slot);
    registry.changed |= flag;
}

/// A startup milestone: ms since `t0`, kept the first time it is reached.
pub fn mark(stage: &'static str) {
    if !on() {
        return;
    }
    let ms = T0.get().map_or(0, |t0| t0.elapsed().as_millis() as u64);
    tracing::debug!(target: "ducktape::perf", stage, ms, "mark");
    let mut registry = registry();
    registry.marks.entry(stage).or_insert(ms);
    registry.changed = true;
}

/// A milestone reached at `at` rather than now: gpui's first present.
pub fn mark_at(stage: &'static str, at: Instant) {
    if !on() {
        return;
    }
    let ms = T0
        .get()
        .map_or(0, |t0| at.saturating_duration_since(*t0).as_millis() as u64);
    let mut registry = registry();
    registry.marks.entry(stage).or_insert(ms);
    registry.changed = true;
}

/// `stage` with `suffix` appended, interned; built only when on, so an
/// off run never allocates for it.
pub fn suffixed(stage: &str, suffix: &str) -> Option<&'static str> {
    on().then(|| crate::runtime::intern(&format!("{stage}{suffix}")))
}

/// The registry as JSON. Views aggregate by program unless `by_instance`;
/// windows are keyed by their `WindowKey` number (the door adds the name).
pub fn snapshot(by_instance: bool) -> serde_json::Value {
    use serde_json::{Map, Value, json};
    let registry = registry();
    let mut views: BTreeMap<String, Map<String, Value>> = BTreeMap::new();
    let mut windows: BTreeMap<String, Map<String, Value>> = BTreeMap::new();
    let mut shell = Map::new();
    let mut merged: BTreeMap<(String, &'static str), Vec<&Metric>> = BTreeMap::new();
    for ((key, stage), metric) in &registry.metrics {
        match key {
            Key::View { program, instance } => {
                let name = match by_instance {
                    true => format!("{program}/{instance}"),
                    false => program.to_string(),
                };
                merged.entry((name, stage)).or_default().push(metric);
            }
            Key::Closed { program } => {
                let name = match by_instance {
                    true => format!("{program}/closed"),
                    false => program.to_string(),
                };
                merged.entry((name, stage)).or_default().push(metric);
            }
            Key::Window(window) => {
                windows
                    .entry(window.0.to_string())
                    .or_default()
                    .insert(stage.to_string(), json_of(&[metric]));
            }
            Key::Shell => {
                shell.insert(stage.to_string(), json_of(&[metric]));
            }
        }
    }
    for ((name, stage), metrics) in merged {
        let entry = views.entry(name.clone()).or_default();
        if !by_instance {
            entry.insert("program".into(), json!(name));
        } else if let Some((program, instance)) = name.rsplit_once('/') {
            entry.insert("program".into(), json!(program));
            entry.insert("instance".into(), json!(instance.parse::<u64>().ok()));
        }
        entry.insert(stage.to_string(), json_of(&metrics));
    }
    json!({
        "on": on(),
        "since_ms": registry.since.elapsed().as_millis() as u64,
        "startup": registry.marks,
        "views": views,
        "windows": windows,
        "shell": shell,
    })
}

fn json_of(metrics: &[&Metric]) -> serde_json::Value {
    use serde_json::json;
    match metrics[0] {
        Metric::Count(_) => json!(
            metrics
                .iter()
                .map(|metric| match metric {
                    Metric::Count(n) => *n,
                    _ => 0,
                })
                .sum::<u64>()
        ),
        Metric::Gauge { .. } => {
            let (mut top, mut latest) = (0, 0);
            for metric in metrics {
                if let Metric::Gauge { max, last } = metric {
                    top = top.max(*max);
                    latest = latest.max(*last);
                }
            }
            json!({ "max": top, "last": latest })
        }
        Metric::Hist(_) => {
            let (mut n, mut sum, mut max, mut last) = (0u64, 0u64, 0u64, 0u64);
            let mut recent = Vec::new();
            for metric in metrics {
                if let Metric::Hist(samples) = metric {
                    n += samples.n;
                    sum += samples.sum;
                    max = max.max(samples.max);
                    last = samples.last;
                    recent.extend_from_slice(samples.recent());
                }
            }
            recent.sort_unstable();
            let at = |percent: usize| recent.get((recent.len().saturating_sub(1)) * percent / 100);
            json!({
                "n": n,
                "sum": sum,
                "mean": sum.checked_div(n).unwrap_or(0),
                "p50": at(50),
                "p95": at(95),
                "max": max,
                "last": last,
            })
        }
        Metric::Spread(first) => {
            let (mut values, mut sum) = (first.values.clone(), first.sum);
            for metric in &metrics[1..] {
                if let Metric::Spread(spread) = metric {
                    values += &spread.values;
                    sum += spread.sum;
                }
            }
            json!({
                "n": values.len(),
                "sum": sum,
                "mean": sum.checked_div(values.len()).unwrap_or(0),
                "p50": values.value_at_quantile(0.5),
                "p95": values.value_at_quantile(0.95),
                "max": values.max(),
            })
        }
    }
}

/// Clears every counter and sample; the startup marks stay.
pub fn reset() {
    let mut registry = registry();
    registry.metrics.clear();
    registry.since = Instant::now();
    registry.changed = false;
}

/// One `perf_summary` line, if anything changed since the last: on the
/// sampler's cadence, and once when the app quits.
pub fn summary() {
    if !on() || !registry().changed {
        return;
    }
    let snapshot = snapshot(false);
    registry().changed = false;
    tracing::info!(target: "ducktape::perf", snapshot = %snapshot, "perf_summary");
}

/// One `view_perf` line for an instance on its way out: its own numbers, under the same names as
/// `/perf` gives them. They are kept in its program's from then on, and in no row of its own.
pub fn retire(program: &'static str, instance: u64) {
    if !on() {
        return;
    }
    let Some(own) = own_row(program, instance) else {
        return;
    };
    tracing::info!(target: "ducktape::perf", program, instance, perf = %own, "view_perf");
    let mut registry = registry();
    let own = Key::View { program, instance };
    let stages: Vec<_> = rows_of(&registry, own).map(|(stage, _)| stage).collect();
    for stage in stages {
        let Some(left) = registry.metrics.remove(&(own, stage)).map(Metric::left) else {
            continue;
        };
        match registry.metrics.entry((Key::Closed { program }, stage)) {
            Entry::Occupied(mut kept) => kept.get_mut().take_in(left),
            Entry::Vacant(first) => _ = first.insert(left),
        }
    }
}

fn own_row(program: &'static str, instance: u64) -> Option<serde_json::Value> {
    let registry = registry();
    let mut stages = rows_of(&registry, Key::View { program, instance }).peekable();
    stages.peek()?;
    let mut own = serde_json::Map::new();
    own.insert("program".into(), serde_json::json!(program));
    own.insert("instance".into(), serde_json::json!(instance));
    for (stage, metric) in stages {
        own.insert(stage.to_string(), json_of(&[metric]));
    }
    Some(serde_json::Value::Object(own))
}

/// RSS peak and current, in bytes, as `rss.peak` and `rss.current`: the
/// current figure is where `/proc/self/statm` is (Linux), none
/// elsewhere. Nothing while off.
pub fn sample_rss() {
    if !on() {
        return;
    }
    let Some(peak) = rt::process::max_rss() else {
        return;
    };
    gauge_flagging(Key::Shell, "rss.peak", peak, false);
    if let Some(current) = rt::process::resident_pages() {
        let page = rt::process::page_size().unwrap_or(0) as u64;
        gauge_flagging(Key::Shell, "rss.current", current * page, false);
    }
}

#[cfg(any(test, feature = "test-support"))]
pub use test_support::{off_for_test, on_for_test};

#[cfg(test)]
mod tests {
    use super::test_support::*;
    use super::*;

    const VIEW: Key = Key::View {
        program: "perf-test",
        instance: 7,
    };

    #[test]
    fn off_records_nothing_and_reads_no_clock() {
        let _off = off_for_test();
        assert!(time(VIEW, "tick.call").is_none());
        count(VIEW, "renders", 1);
        gauge(VIEW, "nodes", 5);
        record(VIEW, "fuel.tick", 9);
        mark("desk");
        assert_eq!(suffixed("host_call", ".attempts"), None);
        let snapshot = snapshot(true);
        assert_eq!(snapshot["on"], false);
        assert!(snapshot["views"]["perf-test/7"].is_null());
        assert!(snapshot["startup"]["desk"].is_null());
    }

    #[test]
    fn the_ring_is_bounded_and_the_totals_are_not() {
        let _on = on_for_test();
        for value in 1..=300u64 {
            record(VIEW, "frame_bytes", value);
        }
        let stage = &snapshot(true)["views"]["perf-test/7"]["frame_bytes"];
        assert_eq!(stage["n"], 300);
        assert_eq!(stage["max"], 300);
        assert_eq!(stage["last"], 300);
        assert_eq!(stage["p50"], 45 + 255 / 2);
        assert_eq!(stage["p95"], 45 + 255 * 95 / 100);
    }

    #[test]
    fn what_a_test_beside_it_does_reaches_no_test_that_reads_the_counters() {
        let _on = on_for_test();
        let beside = std::thread::spawn(|| {
            count(Key::Shell, "perf-test.beside", 1);
            drop(watch());
            switch(false);
        });
        beside.join().unwrap();
        assert!(on(), "a switch beside it turned its counters off");
        count(Key::Shell, "perf-test.own", 1);
        let shell = snapshot(false)["shell"].take();
        assert_eq!(shell["perf-test.own"], 1);
        assert!(shell["perf-test.beside"].is_null(), "{shell}");
    }

    #[test]
    fn a_watch_holds_the_counters_on_until_the_last_one_drops() {
        let _off = off_for_test();
        let first = watch();
        let second = watch();
        assert!(on());
        drop(first);
        assert!(on());
        drop(second);
        assert!(!on());
        switch(true);
        drop(watch());
        assert!(on(), "the switch keeps them on");
        switch(false);
        assert!(!on());
    }

    #[test]
    fn seats_read_a_page_of_views_in_order_after_the_one_named() {
        let _on = on_for_test();
        let other = Key::View {
            program: "perf-test",
            instance: 8,
        };
        gauge(VIEW, "memory", 4096);
        record(VIEW, "fuel.tick", 10);
        record(VIEW, "fuel.tick", 30);
        count(other, "renders", 2);
        count(Key::Shell, "perf-test.calls", 1);
        for program in ["before", "unrelated"] {
            let key = Key::View {
                program,
                instance: 8,
            };
            count(key, "renders", 1);
        }
        let fixture = [("perf-test", 7), ("perf-test", 8)];
        let (first, more) = seats(None, 1, &fixture);
        assert!(more);
        assert_eq!((first[0].program, first[0].instance), ("perf-test", 7));
        assert_eq!(
            first[0].stages["memory"],
            Reading::Gauge {
                max: 4096,
                last: 4096
            }
        );
        assert_eq!(
            first[0].stages["fuel.tick"],
            Reading::Samples {
                n: 2,
                sum: 40,
                max: 30
            }
        );
        let (rest, more) = seats(Some(("perf-test", 7)), 1, &fixture);
        assert!(!more);
        assert_eq!(rest[0].instance, 8);
        assert_eq!(rest[0].stages["renders"], Reading::Count(2));
        let end = seats(Some(("perf-test", 8)), 1, &fixture);
        assert_eq!(end, (Vec::new(), false));
        let (open, more) = seats(None, 2, &[("perf-test", 8)]);
        assert!(!more);
        assert_eq!((open.len(), open[0].instance), (1, 8));
    }

    #[test]
    fn a_seats_own_row_is_its_keys_range_among_its_neighbours() {
        let _on = on_for_test();
        let seat = |instance| Key::View {
            program: "perf-own",
            instance,
        };
        let neighbours = [
            seat(6),
            seat(8),
            seat(70),
            Key::View {
                program: "perf-own-other",
                instance: 7,
            },
            Key::View {
                program: "perf-ow",
                instance: 7,
            },
            Key::Shell,
        ];
        for neighbour in neighbours {
            count(neighbour, "renders", 100);
            record(neighbour, "fuel.tick", 100);
        }
        count(seat(7), "renders", 3);
        record(seat(7), "fuel.tick", 9);
        gauge(seat(7), "memory", 4096);
        let own = own_row("perf-own", 7).expect("the seat's rows");
        assert_eq!(own, snapshot(true)["views"]["perf-own/7"]);
        assert_eq!(own["program"], "perf-own");
        assert_eq!(own["instance"], 7);
        assert_eq!(own["renders"], 3);
        assert_eq!(own["fuel.tick"]["n"], 1);
        assert_eq!(own["fuel.tick"]["sum"], 9);
        assert_eq!(own["memory"]["max"], 4096);
        assert_eq!(own_row("perf-own", 9), None);
    }

    #[test]
    fn a_view_on_its_way_out_leaves_its_numbers_to_its_program_and_no_row_of_its_own() {
        const LEFT: &str = "perf-tests/left";
        let _on = on_for_test();
        let view = |instance| Key::View {
            program: LEFT,
            instance,
        };
        for instance in 1..=3 {
            count(view(instance), "renders", instance);
            record(view(instance), "fuel.tick", 10 * instance);
            spread(view(instance), "frame.wait", instance);
            gauge(view(instance), "memory", 4096);
        }
        let whole = snapshot(false)["views"][LEFT].take();
        retire(LEFT, 1);
        retire(LEFT, 2);

        let rows = registry().metrics.len();
        for instance in 4..=40 {
            count(view(instance), "renders", 0);
            retire(LEFT, instance);
        }
        assert_eq!(registry().metrics.len(), rows, "each view gone kept a row");

        let by_instance = snapshot(true)["views"].take();
        assert!(by_instance[format!("{LEFT}/1")].is_null());
        let closed = &by_instance[format!("{LEFT}/closed")];
        assert_eq!(closed["program"], LEFT);
        assert!(closed["instance"].is_null());
        assert_eq!(closed["renders"], 3);
        assert_eq!(closed["fuel.tick"]["n"], 2);
        assert_eq!(closed["fuel.tick"]["sum"], 30);
        assert_eq!(closed["frame.wait"]["n"], 2);
        assert_eq!(
            closed["memory"],
            serde_json::json!({ "max": 4096, "last": 0 }),
            "a view that is gone holds nothing"
        );
        let open = &by_instance[format!("{LEFT}/3")];
        assert_eq!(open["program"], LEFT);
        assert_eq!(open["instance"], 3);

        let mut now = snapshot(false)["views"][LEFT].take();
        now["fuel.tick"]["last"] = whole["fuel.tick"]["last"].clone();
        assert_eq!(
            now, whole,
            "a program's row lost what its views gone had done"
        );
    }

    #[test]
    fn snapshot_aggregates_by_program_and_reset_clears() {
        let _on = on_for_test();
        let other = Key::View {
            program: "perf-test",
            instance: 8,
        };
        let window = WindowKey::unique();
        let name = window.0.to_string();
        count(VIEW, "renders", 2);
        count(other, "renders", 3);
        gauge(VIEW, "nodes", 10);
        gauge(other, "nodes", 4);
        drop(time(VIEW, "tick.call"));
        count(Key::Window(window), "renders", 1);
        count(Key::Shell, "perf-test.calls", 1);
        mark("desk");
        crate::runtime::Network::new().rail(&crate::runtime::Roster::default());

        let by_program = snapshot(false);
        let view = &by_program["views"]["perf-test"];
        assert_eq!(view["program"], "perf-test");
        assert_eq!(view["renders"], 5);
        assert_eq!(view["nodes"]["max"], 10);
        assert_eq!(view["tick.call"]["n"], 1);
        assert_eq!(by_program["windows"][&name]["renders"], 1);
        assert_eq!(by_program["shell"]["perf-test.calls"], 1);
        assert!(by_program["startup"]["desk"].is_number());

        let by_instance = snapshot(true);
        assert_eq!(by_instance["views"]["perf-test/7"]["renders"], 2);
        assert_eq!(by_instance["views"]["perf-test/8"]["instance"], 8);

        reset();
        let cleared = snapshot(true);
        assert!(cleared["views"]["perf-test/7"].is_null());
        assert!(cleared["windows"][&name].is_null());
        assert!(cleared["startup"]["desk"].is_number());
    }
}

#[cfg(any(test, feature = "test-support"))]
mod test_support {
    use super::*;

    fn serial() -> MutexGuard<'static, ()> {
        static SERIAL: Mutex<()> = Mutex::new(());
        SERIAL
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// The switch on and the registry empty for one test, off again after.
    pub struct Switched(#[allow(dead_code)] MutexGuard<'static, ()>);

    impl Drop for Switched {
        fn drop(&mut self) {
            switch(false);
            reset();
            registry().marks.clear();
        }
    }

    pub fn on_for_test() -> Switched {
        let guard = Switched(serial());
        reset();
        registry().marks.clear();
        switch(true);
        guard
    }

    pub fn off_for_test() -> Switched {
        let guard = Switched(serial());
        switch(false);
        reset();
        registry().marks.clear();
        guard
    }
}
