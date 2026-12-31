//! `perf.views`: a cursor may skip the asking pane, never select another.
use super::wire::methods::{HostCalls, PerfAsk, PerfPage, Samples, Seat, ViewCost};
use crate::perf::{self, Reading, SeatReadings};
use crate::runtime::{View, notifier};

pub(super) fn page(view: &View, ask: &PerfAsk) -> PerfPage {
    let after = ask
        .after
        .as_ref()
        .map(|seat| (seat.program.as_str(), seat.instance));
    let (program, instance) = (view.program, view.instance);
    let own = instance != 0 && notifier::is_a_panes(instance);
    let follows = after.is_none_or(|cursor| (program, instance) > cursor);
    let views = match own && follows {
        true => perf::readings(program, instance)
            .as_ref()
            .map(cost)
            .into_iter()
            .collect(),
        false => Vec::new(),
    };
    PerfPage {
        recording: perf::on(),
        app_memory: None,
        views,
        next: None,
    }
}

fn samples(reading: Option<&Reading>) -> Samples {
    match reading {
        Some(Reading::Samples { n, sum, max }) => Samples {
            n: *n,
            sum: *sum,
            max: *max,
        },
        _ => Samples::default(),
    }
}

fn cost(seat: &SeatReadings) -> ViewCost {
    let stage = |name: &str| samples(seat.stages.get(name));
    let memory = match seat.stages.get("memory") {
        Some(Reading::Gauge { last, .. }) => Some(*last),
        _ => None,
    };
    let host_calls = seat
        .stages
        .iter()
        .filter_map(|(name, reading)| {
            let kind = name.strip_prefix("host_call.")?;
            let timed = matches!(reading, Reading::Samples { .. });
            timed.then(|| HostCalls {
                kind: kind.to_owned(),
                micros: samples(Some(reading)),
            })
        })
        .collect();
    ViewCost {
        seat: Seat {
            program: seat.program.to_owned(),
            instance: seat.instance,
        },
        memory,
        fuel: stage("fuel.tick"),
        tick_micros: stage("tick.call"),
        frame_bytes: stage("frame_bytes"),
        events_bytes: stage("events_bytes"),
        render_micros: stage("render"),
        host_calls,
    }
}
