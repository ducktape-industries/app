//! `perf.views`: what the app's perf registry holds for each view open now, a page of views at a time.
use super::wire::methods::{HostCalls, PerfAsk, PerfPage, Samples, Seat, ViewCost};
use crate::perf::{self, Reading, SeatReadings};
use crate::runtime::Network;
use std::sync::Arc;

pub(super) fn page(ask: &PerfAsk) -> PerfPage {
    page_among(ask, &crate::runtime::networks())
}

pub(super) fn page_among(ask: &PerfAsk, networks: &[Arc<Network>]) -> PerfPage {
    let after = ask
        .after
        .as_ref()
        .map(|seat| (seat.program.as_str(), seat.instance));
    let open = crate::runtime::open_seats(networks);
    let (seats, more) = perf::seats(after, (ask.limit as usize).max(1), |program, instance| {
        open.contains(&(program, instance))
    });
    let views: Vec<ViewCost> = seats.iter().map(cost).collect();
    let next = views.last().filter(|_| more).map(|view| view.seat.clone());
    PerfPage {
        recording: perf::on(),
        app_memory: crate::contract::os()
            .memory(false)
            .map(|memory| memory.bytes),
        views,
        next,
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
