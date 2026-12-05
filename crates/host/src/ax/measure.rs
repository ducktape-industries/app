//! The door's measurement window: `POST /perf/reset` opens it, `GET /perf/frames` answers the
//! frames drawn inside it, and `GET /perf` reads gpui's histograms less what they held at the reset.

use gpui_kit::WindowId;
use gpui_kit::profiler::{FrameEvent, FrameTimingCollector, set_trace_enabled};
use hdrhistogram::Histogram;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// What the door measures: nothing opened yet, or the window the last reset opened.
#[derive(Default)]
pub enum Measurement {
    /// No reset yet: no frame is recorded, and the histograms cover each window's life.
    #[default]
    Unopened,
    /// The window the last reset opened.
    Open(Opened),
}

/// A window a reset opened: when, its frame record, and each served window's histograms then.
pub struct Opened {
    at: Instant,
    frames: FrameTimingCollector,
    held_at_open: HashMap<WindowId, Histograms>,
}

/// One window's gpui histograms the door reports, in nanoseconds.
#[derive(Clone)]
pub struct Histograms {
    pub dirty_to_present: Histogram<u64>,
    pub draw: Histogram<u64>,
    pub present_interval: Histogram<u64>,
    pub input_latency: Histogram<u64>,
}

impl Histograms {
    pub fn of(window: &gpui_kit::Window) -> Self {
        let frames = window.frame_duration_snapshot();
        Self {
            dirty_to_present: frames.dirty_to_present_histogram,
            draw: frames.draw_duration_histogram,
            present_interval: frames.present_interval_histogram,
            input_latency: window.input_latency_snapshot().latency_histogram,
        }
    }

    fn less(mut self, held: &Self) -> Result<Self, String> {
        let subtracted = [
            self.dirty_to_present.subtract(&held.dirty_to_present),
            self.draw.subtract(&held.draw),
            self.present_interval.subtract(&held.present_interval),
            self.input_latency.subtract(&held.input_latency),
        ];
        match subtracted.into_iter().find_map(Result::err) {
            None => Ok(self),
            Some(error) => Err(format!("{error:?}")),
        }
    }

    fn json(&self) -> Value {
        let us = |histogram: &Histogram<u64>| {
            json!({
                "n": histogram.len(),
                "p50": histogram.value_at_quantile(0.5) / 1000,
                "p95": histogram.value_at_quantile(0.95) / 1000,
                "max": histogram.max() / 1000,
            })
        };
        json!({
            "us": {
                "dirty_to_present": us(&self.dirty_to_present),
                "draw": us(&self.draw),
                "present_interval": us(&self.present_interval),
                "input_latency": us(&self.input_latency),
            },
        })
    }
}

impl Measurement {
    pub fn open(&mut self, held_at_open: impl IntoIterator<Item = (WindowId, Histograms)>) {
        crate::perf::reset();
        set_trace_enabled(true);
        *self = Self::Open(Opened {
            at: Instant::now(),
            frames: FrameTimingCollector::new(),
            held_at_open: held_at_open.into_iter().collect(),
        });
    }

    pub fn histograms(&self, window: WindowId, now: Histograms) -> Value {
        let held = match self {
            Self::Unopened => None,
            Self::Open(opened) => opened.held_at_open.get(&window),
        };
        let since_open = match held {
            None => Ok(now),
            Some(held) => now.less(held),
        };
        match since_open {
            Ok(histograms) => histograms.json(),
            Err(error) => {
                json!({ "error": format!("gpui's histograms lost what the reset held: {error}") })
            }
        }
    }

    pub fn frames(&mut self, names: &[(WindowId, String)]) -> Option<Value> {
        let Self::Open(opened) = self else {
            return None;
        };
        let name = |id: WindowId| {
            names
                .iter()
                .find_map(|(window, name)| (*window == id).then_some(name.as_str()))
                .unwrap_or_default()
        };
        let opened_at = opened.at;
        let ms = |duration: Duration| duration.as_secs_f64() * 1000.0;
        let at = |instant: Instant| ms(instant.saturating_duration_since(opened_at));
        let (mut frames, mut presents) = (Vec::new(), Vec::new());
        for event in opened.frames.collect_unseen() {
            match event {
                FrameEvent::Draw(timing) => frames.push(json!({
                    "window": name(timing.window_id),
                    "at_ms": at(timing.draw_start),
                    "draw_ms": ms(timing.draw_end.saturating_duration_since(timing.draw_start)),
                    "layout_ms": ms(timing.phases.request_layout),
                    "prepaint_ms": ms(timing.phases.prepaint),
                    "paint_ms": ms(timing.phases.paint),
                    "dirty_ms": timing
                        .dirty_at
                        .map(|dirty| ms(timing.draw_start.saturating_duration_since(dirty))),
                    "invalidations": timing.invalidations,
                })),
                FrameEvent::Present(timing) => presents.push(json!({
                    "window": name(timing.window_id),
                    "at_ms": at(timing.present_end),
                    "present_ms": ms(timing.present_duration()),
                })),
            }
        }
        Some(json!({
            "now_ms": at(Instant::now()),
            "frames": frames,
            "presents": presents,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::perf::{Key, count, on_for_test, snapshot};
    use gpui_kit::profiler::{DrawPhases, FrameTiming, record_frame_event};

    fn draw(window: WindowId) {
        let now = Instant::now();
        record_frame_event(FrameEvent::Draw(FrameTiming {
            window_id: window,
            dirty_at: None,
            invalidations: 1,
            draw_start: now,
            draw_end: now,
            refresh_interval: None,
            signal_at: None,
            phases: DrawPhases::default(),
        }));
    }

    fn drawn_in(answer: &Value, name: &str) -> usize {
        answer["frames"]
            .as_array()
            .expect("frames is a list")
            .iter()
            .filter(|frame| frame["window"] == name)
            .count()
    }

    fn histograms(samples_us: &[u64]) -> Histograms {
        let mut histogram = Histogram::<u64>::new(3).expect("a histogram of 3 digits");
        for sample in samples_us {
            histogram.record(sample * 1000).expect("in range");
        }
        Histograms {
            dirty_to_present: histogram.clone(),
            draw: histogram.clone(),
            present_interval: histogram.clone(),
            input_latency: histogram,
        }
    }

    #[test]
    fn no_frame_is_answered_before_a_reset_opens_the_window() {
        assert_eq!(Measurement::default().frames(&[]), None);
    }

    #[test]
    fn the_first_read_after_a_reset_answers_every_frame_drawn_since() {
        let _on = on_for_test();
        let window = WindowId::from(1_228_001);
        let names = [(window, "measured-first-read".to_owned())];
        let mut measurement = Measurement::default();
        measurement.open(Vec::new());
        draw(window);
        draw(window);

        let first = measurement
            .frames(&names)
            .expect("the reset opened the window");
        assert_eq!(drawn_in(&first, "measured-first-read"), 2);
        let second = measurement.frames(&names).expect("the window stays open");
        assert_eq!(drawn_in(&second, "measured-first-read"), 0);
    }

    #[test]
    fn a_reset_drops_the_frames_recorded_before_it() {
        let _on = on_for_test();
        let window = WindowId::from(1_228_002);
        let names = [(window, "measured-twice".to_owned())];
        let mut measurement = Measurement::default();
        measurement.open(Vec::new());
        draw(window);
        measurement.open(Vec::new());
        draw(window);

        let read = measurement
            .frames(&names)
            .expect("the reset opened the window");
        assert_eq!(drawn_in(&read, "measured-twice"), 1);
    }

    #[test]
    fn a_reset_empties_the_counters() {
        let _on = on_for_test();
        count(Key::Shell, "measure-test.calls", 1);
        assert_eq!(snapshot(false)["shell"]["measure-test.calls"], 1);

        Measurement::default().open(Vec::new());
        assert!(snapshot(false)["shell"]["measure-test.calls"].is_null());
    }

    #[test]
    fn histograms_read_only_the_samples_since_the_reset() {
        let _on = on_for_test();
        let window = WindowId::from(1_228_003);
        let mut measurement = Measurement::default();
        measurement.open([(window, histograms(&[9_000, 1_000, 1_000]))]);

        let read = measurement.histograms(window, histograms(&[9_000, 1_000, 1_000, 2_000, 2_000]));
        for name in [
            "dirty_to_present",
            "draw",
            "present_interval",
            "input_latency",
        ] {
            assert_eq!(read["us"][name]["n"], 2, "{name}");
            assert_eq!(read["us"][name]["p50"], 2_000, "{name}");
            assert_eq!(read["us"][name]["max"], 2_000, "{name}");
        }
    }

    #[test]
    fn histograms_read_whole_before_any_reset_and_for_a_window_shown_since() {
        let _on = on_for_test();
        let before =
            Measurement::default().histograms(WindowId::from(1_228_004), histograms(&[1_500]));
        assert_eq!(before["us"]["draw"]["max"], 1_500);

        let mut measurement = Measurement::default();
        measurement.open(Vec::new());
        let shown_since = measurement.histograms(WindowId::from(1_228_005), histograms(&[1_000]));
        assert_eq!(shown_since["us"]["draw"]["n"], 1);
        assert_eq!(shown_since["us"]["draw"]["max"], 1_000);
    }
}
