//! The cases every runner's tests run: a call that never returns is told of and ends once its instance is stopped or dropped, and nothing else does.
//! Each waits only on landings, so a runner that breaks one leaves its test waiting.

use crate::{
    Code, Entries, Fault, FrameBytes, Landed, Landing, Prepared, SLICE, SeatId, ViewInstance,
    ViewRunner, Watch,
};
use rt::time::Instant;
use std::sync::Arc;
use std::time::Duration;

const VIEW: &str = r#"(module
    (import "ducktape_view" "panicked" (func $panicked (param i32 i32)))
    (memory (export "memory") 1)
    (func $spin (loop $on (br $on)))
    (func $count (param $left i32)
        (loop $on
            (local.set $left (i32.sub (local.get $left) (i32.const 1)))
            (br_if $on (local.get $left))))
    (func (export "alloc") (param i32) (result i32) i32.const 64)
    (func (export "init") (if (i32.const INIT_LOOPS) (then (call $spin))))
    (func (export "tick") (param $at i32) (param $len i32) (result i64)
        (if (i32.eq (local.get $len) (i32.const 1)) (then (call $spin)))
        (if (i32.eq (local.get $len) (i32.const 2)) (then (call $count (i32.const LONG))))
        (if (i32.eq (local.get $len) (i32.const 4)) (then (call $count (i32.const FAR))))
        (i64.const 0x4000000003))
    (func (export "snapshot") (result i64)
        (i32.store8 (i32.const 128) (i32.const 0))
        (i64.const 0x8000000001))
    (func (export "restore") (param i32 i32) (result i64) i64.const 0))"#;

const FAST: &[u8] = &[7; 3];
const LOOPS: &[u8] = &[7];
const LONG: &[u8] = &[7; 2];
const FAR: &[u8] = &[7; 4];
/// How many slices a tick of [`FAR`] uses at the least: each turn of its loop is more than one unit of fuel.
const FAR_SLICES: u64 = 8;
const VIEW_BYTES: usize = 1 << 20;

/// Every case on `runner`, whose calls land without the caller's thread.
pub async fn all(runner: &dyn ViewRunner) {
    a_looping_tick_ends_once_when_its_view_is_stopped(runner).await;
    a_call_that_runs_on_goes_on_saying_how_far(runner).await;
    a_looping_tick_ends_when_its_view_is_dropped(runner).await;
    a_looping_init_ends_when_its_view_is_dropped(runner).await;
    other_views_go_on_while_one_loops(runner).await;
    a_tick_that_returns_lands_its_frame_though_its_view_is_stopped(runner).await;
    a_long_tick_of_a_view_nobody_stopped_is_never_ended(runner).await;
    a_stop_between_calls_ends_no_later_call(runner).await;
}

struct Seat {
    instance: Box<dyn ViewInstance>,
    landed: async_channel::Receiver<Landed>,
    past: async_channel::Receiver<u64>,
    _code: Prepared,
}

struct Past(async_channel::Sender<u64>);

impl Watch for Past {
    fn past(&self, slices: u64) {
        let _ = self.0.try_send(slices);
    }

    fn landed(&self) {}
}

impl Seat {
    async fn next(&self) -> Landed {
        self.landed.recv().await.expect("the seat's landing closed")
    }

    async fn frame(&self) -> FrameBytes {
        match self.next().await {
            Landed::Frame(frame) => frame,
            landed => panic!("not a frame: {landed:?}"),
        }
    }

    async fn ended(&self) {
        let landed = self.next().await;
        assert!(
            matches!(landed, Landed::Fault(Fault::Runner(_))),
            "not ended: {landed:?}"
        );
    }

    async fn dropped(self) {
        let Self {
            instance, landed, ..
        } = self;
        drop(instance);
        while landed.recv().await.is_ok() {}
    }
}

async fn seat(runner: &dyn ViewRunner, init_loops: bool) -> Seat {
    let long = SLICE.to_string();
    let far = (SLICE * FAR_SLICES).to_string();
    let text = VIEW
        .replace("INIT_LOOPS", if init_loops { "1" } else { "0" })
        .replace("LONG", &long)
        .replace("FAR", &far);
    let code = wat::parse_str(text).expect("the case's view");
    let hash = [0xc0 + u8::from(init_loops); 32];
    let prepared = runner
        .prepare(
            hash,
            Code::of(&code),
            VIEW_BYTES,
            crate::Preparation::Needed,
        )
        .await;
    let prepared = prepared.unwrap_or_else(|why| panic!("not prepared: {why}"));
    let (land, landed) = Landing::channel();
    let (tells, past) = async_channel::unbounded();
    let land = land.watched(Arc::new(Past(tells)));
    runner.instantiate(hash, SeatId("cases", 0), Entries::View, land);
    let instance = match landed.recv().await {
        Ok(Landed::Seated(instance)) => instance,
        landed => panic!("not seated: {landed:?}"),
    };
    Seat {
        instance,
        landed,
        past,
        _code: prepared,
    }
}

pub async fn a_looping_tick_ends_once_when_its_view_is_stopped(runner: &dyn ViewRunner) {
    let mut seat = seat(runner, false).await;
    seat.instance.begin_tick(LOOPS.to_vec());
    let told = seat.past.recv().await;
    assert_eq!(told, Ok(1), "nothing told of a call past a slice");
    seat.instance.stop();
    seat.ended().await;
    seat.instance.begin_snapshot();
    seat.ended().await;
    assert!(seat.landed.is_empty(), "a call landed twice");
}

pub async fn a_call_that_runs_on_goes_on_saying_how_far(runner: &dyn ViewRunner) {
    let mut seat = seat(runner, false).await;
    for _ in 0..2 {
        seat.instance.begin_tick(FAR.to_vec());
        seat.frame().await;
        let told: Vec<u64> = std::iter::from_fn(|| seat.past.try_recv().ok()).collect();
        assert_eq!(told.first(), Some(&1), "a call began elsewhere: {told:?}");
        assert!(told.is_sorted_by(|a, b| a < b), "told again: {told:?}");
        let last = told.last().copied();
        assert!(
            last > Some(FAR_SLICES / 2),
            "went on and said no more: {told:?}"
        );
    }
}

/// For a runner whose words pass through the app's main thread, which `busy` holds for as long as it is given: what a
/// call used meanwhile is said as soon as that thread is free, not at the doubling after it.
pub async fn a_call_is_told_of_as_soon_as_the_app_is_free(
    runner: &dyn ViewRunner,
    busy: &dyn Fn(Duration),
) {
    let mut seat = seat(runner, false).await;
    let begun = Instant::now();
    seat.instance.begin_tick(LOOPS.to_vec());
    let mut told = 0;
    while told < 16 {
        told = seat.past.recv().await.expect("the seat's watch closed");
    }
    // over the doublings at 32, which was asked for before, and at 64, and free again well before the one at 128
    busy(begun.elapsed() * 4);
    let asked_before = seat.past.recv().await;
    let free = seat.past.recv().await.expect("the seat's watch closed");
    assert!(
        free < 120,
        "the app was free at about slice 80 and heard of {asked_before:?}, then {free}"
    );
    seat.instance.stop();
    seat.ended().await;
}

pub async fn a_looping_tick_ends_when_its_view_is_dropped(runner: &dyn ViewRunner) {
    let mut seat = seat(runner, false).await;
    seat.instance.begin_tick(LOOPS.to_vec());
    seat.dropped().await;
}

pub async fn a_looping_init_ends_when_its_view_is_dropped(runner: &dyn ViewRunner) {
    let mut seat = seat(runner, true).await;
    seat.instance.begin_init();
    seat.dropped().await;
}

pub async fn other_views_go_on_while_one_loops(runner: &dyn ViewRunner) {
    let mut looping = seat(runner, false).await;
    let mut other = seat(runner, false).await;
    looping.instance.begin_tick(LOOPS.to_vec());
    for _ in 0..3 {
        other.instance.begin_tick(FAST.to_vec());
        other.frame().await;
    }
    let mut later = seat(runner, false).await;
    later.instance.begin_tick(FAST.to_vec());
    later.frame().await;
    looping.instance.stop();
    looping.ended().await;
    other.instance.begin_tick(FAST.to_vec());
    other.frame().await;
}

pub async fn a_tick_that_returns_lands_its_frame_though_its_view_is_stopped(
    runner: &dyn ViewRunner,
) {
    let mut seat = seat(runner, false).await;
    seat.instance.begin_tick(FAST.to_vec());
    seat.instance.stop();
    assert_eq!(seat.frame().await.bytes, FAST);
    assert!(seat.past.is_empty(), "a fast tick counted as past a slice");
    seat.instance.begin_snapshot();
    let landed = seat.next().await;
    assert!(
        matches!(&landed, Landed::Snapshot(state) if state.is_empty()),
        "a stopped view did not hand its state over: {landed:?}"
    );
}

pub async fn a_long_tick_of_a_view_nobody_stopped_is_never_ended(runner: &dyn ViewRunner) {
    let mut seat = seat(runner, false).await;
    seat.instance.begin_tick(LONG.to_vec());
    assert_eq!(seat.frame().await.bytes[..2], *LONG);
    assert!(
        seat.instance.fuel_used() > SLICE,
        "the tick was not longer than a slice"
    );
}

pub async fn a_stop_between_calls_ends_no_later_call(runner: &dyn ViewRunner) {
    let mut seat = seat(runner, false).await;
    seat.instance.begin_tick(FAST.to_vec());
    seat.frame().await;
    seat.instance.stop();
    seat.instance.begin_tick(LONG.to_vec());
    assert_eq!(seat.frame().await.bytes[..2], *LONG);
}
