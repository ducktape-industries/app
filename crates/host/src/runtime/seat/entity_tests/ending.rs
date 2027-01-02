//! A call that never returns ends with its view: when the pane closes, when newer code comes for it, and when a person's
//! press waits for it.
//! The held answers stand for such calls (`Pump::looping`), so what the seat waits on is what ends it.
use super::super::first_frame_tests::frames_wat;
use super::super::past_a_slice::RUNS_ON;
use super::*;
use crate::runtime::ScreenStop;

fn press(mounted: &Arc<Mutex<Mounted>>) {
    match &mut lock(mounted).slot {
        Slot::Ready(view) => view.pending.push(wire::Event::Theme {
            dark: true,
            colours: Vec::new(),
            strong: None,
        }),
        _ => panic!("not seated"),
    }
}

fn turn(seat: &Entity<Seat>, native: &mut VisualTestContext) {
    native.update(|_, cx| seat.update(cx, |seat, cx| seat.turn(cx)));
    native.run_until_parked();
}

fn stuck_in(kind: &str, pump: &Pump, native: &VisualTestContext) {
    pump.looping(true);
    native.run_until_parked();
    assert_eq!(pump.held_kinds(), [kind]);
}

fn runs(mounted: &Arc<Mutex<Mounted>>, code: [u8; 32]) {
    let locked = lock(mounted);
    let Slot::Ready(view) = &locked.slot else {
        panic!("not seated");
    };
    assert_eq!(view.code_hash_for_test(), code);
    assert_eq!(view.fault, None);
    assert!(view.parked.is_none());
    assert!(locked.swap.is_none() && locked.step.is_none() && locked.retry.is_none());
}

fn close(seat: Entity<Seat>, native: &mut VisualTestContext) -> std::sync::Weak<Mutex<Mounted>> {
    let mounted = Arc::downgrade(&mounted_of(&seat, native));
    native.update(|window, cx| {
        let _ = seat.update(cx, |seat, cx| seat.hide(cx));
        window.remove_window();
        drop(seat);
    });
    native.run_until_parked();
    mounted
}

fn closed(seat: Entity<Seat>, pump: &Pump, native: &mut VisualTestContext) {
    let mounted = close(seat, native);
    assert_eq!(pump.held(), 0, "a call goes on after its pane closed");
    let still_running = mounted.upgrade().is_some_and(|mounted| {
        matches!(lock(&mounted).slot, Slot::Ready(_)) || lock(&mounted).step.is_some()
    });
    assert!(!still_running, "the closed pane's view is still seated");
}

fn started(
    network: &Arc<crate::runtime::Network>,
    mounted: &Arc<Mutex<Mounted>>,
    program: &'static str,
) -> Load {
    let generation = lock(mounted).start();
    let asked_of = lock(&network.connection).clone();
    Load {
        program,
        seat: mounted.clone(),
        generation,
        asked_of,
        code: Some((::abi::BlobId::Sha256([9; 32]), false)),
    }
}

fn land(load: Load, runner: &Arc<dyn ViewRunner>, hash: [u8; 32]) {
    load.land(|load, _| {
        let mut code = ViewCode::for_test("Start", "", 320);
        code.runner = runner.clone();
        code.hash = hash;
        Ok(Loaded::Seat {
            code,
            shown: load.program.into(),
        })
    });
}

#[gpui_kit::test]
fn a_tick_that_never_returns_gives_way_to_newer_code(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "ending-tick-swap";
    let (seat, mut native, mounted, pump, runner, _) = swappable(&network, cx, PROGRAM);
    let new = crate::runtime::view::prepared_on_for_test(&runner, frames_wat(&[keyed("new")]));
    pump.hold();
    press(&mounted);
    turn(&seat, &mut native);
    stuck_in("Frame", &pump, &native);
    press(&mounted);
    pump.at_once();
    park_swap(&network, &mounted, PROGRAM, &runner, new);
    native.run_until_parked();
    runs(&mounted, new);
}

#[gpui_kit::test]
fn a_tick_begun_while_newer_code_waits_gives_way_to_it(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "ending-tick-under-swap";
    let (seat, mut native, mounted, pump, runner, _) = swappable(&network, cx, PROGRAM);
    let new = crate::runtime::view::prepared_on_for_test(&runner, frames_wat(&[keyed("new")]));
    native.update(|_, cx| {
        pump.hold();
        pump.looping(true);
        press(&mounted);
        park_swap(&network, &mounted, PROGRAM, &runner, new);
        seat.update(cx, |seat, cx| seat.turn(cx));
        assert_eq!(pump.ticked().last().map(Vec::is_empty), Some(false));
        pump.at_once();
    });
    native.run_until_parked();
    runs(&mounted, new);
}

#[gpui_kit::test]
fn a_snapshot_that_never_returns_gives_way_to_newer_code(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "ending-snapshot-swap";
    let (_seat, native, mounted, pump, runner, _) = swappable(&network, cx, PROGRAM);
    let new = crate::runtime::view::prepared_on_for_test(&runner, frames_wat(&[keyed("new")]));
    pump.hold();
    pump.looping(true);
    park_swap(&network, &mounted, PROGRAM, &runner, new);
    native.run_until_parked();
    assert_eq!(
        pump.held_kinds(),
        ["Seated"],
        "the replacement waits on the old view's snapshot"
    );
    pump.at_once();
    pump.release_all();
    native.run_until_parked();
    runs(&mounted, new);
}

#[gpui_kit::test]
fn newer_code_that_never_returns_gives_way_to_code_newer_still(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "ending-start-swap";
    let (_seat, native, mounted, pump, runner, _) = swappable(&network, cx, PROGRAM);
    let bad = crate::runtime::view::prepared_on_for_test(&runner, frames_wat(&[keyed("bad")]));
    let good = crate::runtime::view::prepared_on_for_test(&runner, frames_wat(&[keyed("good")]));
    pump.hold();
    park_swap(&network, &mounted, PROGRAM, &runner, bad);
    native.run_until_parked();
    for step in ["Snapshot", "Seated"] {
        assert_eq!(pump.held_kinds(), [step]);
        assert!(pump.release_next());
        native.run_until_parked();
    }
    stuck_in("Restored", &pump, &native);
    pump.at_once();
    park_swap(&network, &mounted, PROGRAM, &runner, good);
    native.run_until_parked();
    assert_eq!(pump.held(), 0, "the code given up still runs");
    runs(&mounted, good);
}

#[gpui_kit::test]
fn a_first_start_that_never_returns_gives_way_to_newer_code(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "ending-first-start";
    let runner = DeferredRunner::default();
    let pump = runner.pump.clone();
    let runner: Arc<dyn ViewRunner> = Arc::new(runner);
    let bad = crate::runtime::view::prepared_on_for_test(&runner, frames_wat(&[keyed("bad")]));
    let good = crate::runtime::view::prepared_on_for_test(&runner, frames_wat(&[keyed("good")]));
    let (seat, _, mut native) = open(&network, cx, PROGRAM, false);
    let mounted = mounted_of(&seat, &native);
    let deployed = |hash| land(started(&network, &mounted, PROGRAM), &runner, hash);
    pump.hold();
    deployed(bad);
    turn(&seat, &mut native);
    assert_eq!(pump.held_kinds(), ["Seated"]);
    assert!(pump.release_next());
    stuck_in("Inited", &pump, &native);
    pump.at_once();
    deployed(good);
    turn(&seat, &mut native);
    assert_eq!(pump.held(), 0, "the code given up still runs");
    runs(&mounted, good);
}

#[gpui_kit::test]
fn a_pane_that_closes_ends_a_tick_that_never_returns(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "ending-tick-close";
    let (seat, mut native, mounted, pump, _, _) = swappable(&network, cx, PROGRAM);
    pump.hold();
    press(&mounted);
    drop(mounted);
    turn(&seat, &mut native);
    stuck_in("Frame", &pump, &native);
    closed(seat, &pump, &mut native);
}

#[gpui_kit::test]
fn a_pane_that_closes_keeping_its_state_ends_a_call_that_never_returns(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "ending-leave";
    lock(&network.connection).chain = "ending-leave-net".into();
    crate::contract::testing::snapshot_to_disk_for_test(true);
    let (seat, mut native, mounted, pump, _, _) = swappable(&network, cx, PROGRAM);
    pump.hold();
    press(&mounted);
    drop(mounted);
    turn(&seat, &mut native);
    stuck_in("Frame", &pump, &native);
    closed(seat, &pump, &mut native);
    crate::contract::testing::snapshot_to_disk_for_test(false);
}

#[gpui_kit::test]
fn a_pane_that_closes_ends_a_replacement_that_never_returns(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "ending-swap-close";
    let (seat, mut native, mounted, pump, runner, _) = swappable(&network, cx, PROGRAM);
    let new = crate::runtime::view::prepared_on_for_test(&runner, frames_wat(&[keyed("new")]));
    pump.hold();
    park_swap(&network, &mounted, PROGRAM, &runner, new);
    drop(mounted);
    native.run_until_parked();
    for step in ["Snapshot", "Seated"] {
        assert_eq!(pump.held_kinds(), [step]);
        assert!(pump.release_next());
        native.run_until_parked();
    }
    stuck_in("Restored", &pump, &native);
    closed(seat, &pump, &mut native);
}

#[gpui_kit::test]
fn a_replacement_ends_with_its_pane_when_another_pane_closed_first(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "ending-swap-close-second";
    let (seat, mut native, mounted, pump, runner, _) = swappable(&network, cx, PROGRAM);
    let new = crate::runtime::view::prepared_on_for_test(&runner, frames_wat(&[keyed("new")]));
    lock(&network.seats).insert((PROGRAM, 0), Mounted::seat());
    pump.hold();
    park_swap(&network, &mounted, PROGRAM, &runner, new);
    drop(mounted);
    native.run_until_parked();
    for step in ["Snapshot", "Seated"] {
        assert_eq!(pump.held_kinds(), [step]);
        assert!(pump.release_next());
        native.run_until_parked();
    }
    stuck_in("Restored", &pump, &native);
    closed(seat, &pump, &mut native);
}

#[gpui_kit::test]
fn every_pane_that_closes_ends_its_own_start_that_never_returns(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "ending-start-close";
    let runner = DeferredRunner::default();
    let pump = runner.pump.clone();
    let runner: Arc<dyn ViewRunner> = Arc::new(runner);
    let code = crate::runtime::view::prepared_on_for_test(&runner, frames_wat(&[keyed("bad")]));
    let (first, _, mut one) = open(&network, cx, PROGRAM, false);
    let (second, _, mut two) = another(&network, cx, PROGRAM, false);
    pump.hold();
    for (seat, native) in [(&first, &mut one), (&second, &mut two)] {
        let mounted = mounted_of(seat, native);
        land(started(&network, &mounted, PROGRAM), &runner, code);
        turn(seat, native);
    }
    assert_eq!(pump.held_kinds(), ["Seated", "Seated"]);
    pump.release_all();
    pump.looping(true);
    two.run_until_parked();
    assert_eq!(pump.held_kinds(), ["Inited", "Inited"]);
    close(first, &mut one);
    assert_eq!(pump.held(), 1, "the other pane's start ended with it");
    assert!(lock(&network.seats).contains_key(&(PROGRAM, 0)));
    closed(second, &pump, &mut two);
}

#[gpui_kit::test]
fn a_pane_that_closes_while_its_program_loads_starts_nothing(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "ending-load-close";
    let runner = DeferredRunner::default();
    let pump = runner.pump.clone();
    let runner: Arc<dyn ViewRunner> = Arc::new(runner);
    let code = crate::runtime::view::prepared_on_for_test(&runner, frames_wat(&[keyed("bad")]));
    let (seat, _, mut native) = open(&network, cx, PROGRAM, false);
    let mounted = mounted_of(&seat, &native);
    let load = started(&network, &mounted, PROGRAM);
    pump.hold();
    close(seat, &mut native);
    land(load, &runner, code);
    let parked = lock(&mounted).to_start.is_some();
    assert!(!parked, "a start waits for a pane that is gone");
    native
        .spawn(async move |_| start_in(mounted, PROGRAM).await)
        .detach();
    native.run_until_parked();
    assert_eq!(pump.held(), 0, "it runs for a pane that is gone");
}

#[test]
fn a_network_let_go_ends_a_start_that_never_returns() {
    use futures::FutureExt as _;
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "ending-network";
    let runner = DeferredRunner::default();
    let pump = runner.pump.clone();
    let runner: Arc<dyn ViewRunner> = Arc::new(runner);
    let code = crate::runtime::view::prepared_on_for_test(&runner, frames_wat(&[keyed("bad")]));
    let ahead = Mounted::seat();
    lock(&network.seats).insert((PROGRAM, 0), ahead.clone());
    pump.hold();
    land(started(&network, &ahead, PROGRAM), &runner, code);
    let mut start = Box::pin(start_in(ahead, PROGRAM));
    assert!((&mut start).now_or_never().is_none());
    assert!(pump.release_next(), "it is not being seated");
    assert!((&mut start).now_or_never().is_none());
    pump.looping(true);
    assert_eq!(pump.held_kinds(), ["Inited"]);
    drop(network);
    futures::executor::block_on(start);
    assert_eq!(
        pump.held(),
        0,
        "a view goes on after its network was let go"
    );
}

#[gpui_kit::test]
fn a_view_taken_up_again_that_never_returns_gives_way_to_newer_code(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "ending-take-up";
    crate::contract::testing::revives_for_test(true);
    let (seat, mut native, mounted, pump, runner, _) = swappable(&network, cx, PROGRAM);
    let new = crate::runtime::view::prepared_on_for_test(&runner, frames_wat(&[keyed("new")]));
    pump.hold();
    press(&mounted);
    turn(&seat, &mut native);
    assert_eq!(pump.die(), 1);
    pump.hold();
    native.run_until_parked();
    assert_eq!(pump.held_kinds(), ["Seated"], "the dead view is taken up");
    assert!(pump.release_next());
    stuck_in("Inited", &pump, &native);
    pump.at_once();
    park_swap(&network, &mounted, PROGRAM, &runner, new);
    native.run_until_parked();
    crate::contract::testing::revives_for_test(false);
    assert_eq!(pump.held(), 0, "the view given up still runs");
    runs(&mounted, new);
}

fn person_presses(seat: &Entity<Seat>, native: &mut VisualTestContext) {
    let tree = seat.read_with(native, |seat, _| seat.tree().expect("mounted"));
    tree.update(native, |_, cx| cx.emit(wire::Event::Message(1)));
    native.run_until_parked();
}

fn runs_to(slices: u64, pump: &Pump, native: &VisualTestContext) {
    pump.past(slices);
    native.run_until_parked();
}

fn says_it_ran_on(seat: &Entity<Seat>, native: &VisualTestContext) {
    let stop = seat.read_with(native, |seat, _| seat.stop_in_its_frame());
    let why = stop.expect("its pane says nothing of a stop").why;
    assert_eq!(why.words, phrase!(view_ran_on));
    assert!(why.retry, "nothing brings it back");
    let ScreenStop::Trace(Some(trace)) = why.stopped.expect("no stop to send").stop else {
        panic!("a report without a VM trace");
    };
    assert_eq!(trace.trap, "fuel");
}

/// A view in a tick that never returns, and a person's press that waits for it.
fn pressed_in_a_tick(
    network: &Arc<crate::runtime::Network>,
    cx: &mut TestAppContext,
    program: &'static str,
) -> (Entity<Seat>, VisualTestContext, Pump) {
    let (seat, mut native, mounted, pump, _, _) = swappable(network, cx, program);
    pump.hold();
    press(&mounted);
    turn(&seat, &mut native);
    stuck_in("Frame", &pump, &native);
    (seat, native, pump)
}

#[gpui_kit::test]
fn a_press_ends_the_tick_it_waits_for_once_that_runs_on(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    let (seat, mut native, pump) = pressed_in_a_tick(&network, cx, "ending-press");
    person_presses(&seat, &mut native);
    runs_to(RUNS_ON - 1, &pump, &native);
    assert_eq!(pump.held(), 1, "a view at work was ended");
    runs_to(RUNS_ON, &pump, &native);
    assert_eq!(pump.held(), 0, "it runs on, and the press waits for ever");
    says_it_ran_on(&seat, &native);
}

#[gpui_kit::test]
fn a_press_ends_a_tick_that_runs_on_already(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    let (seat, mut native, pump) = pressed_in_a_tick(&network, cx, "ending-late-press");
    runs_to(RUNS_ON, &pump, &native);
    assert_eq!(pump.held(), 1, "a view that nobody waits for was ended");
    person_presses(&seat, &mut native);
    assert_eq!(pump.held(), 0, "it runs on, and the press waits for ever");
    says_it_ran_on(&seat, &native);
}

#[gpui_kit::test]
fn a_press_heard_before_the_next_tick_ends_nothing(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    let (seat, mut native, pump) = pressed_in_a_tick(&network, cx, "ending-heard-press");
    person_presses(&seat, &mut native);
    assert!(pump.release_next());
    native.run_until_parked();
    draw_now(&mut native);
    assert_eq!(pump.held_kinds(), ["Frame"], "no tick has the press");
    runs_to(RUNS_ON, &pump, &native);
    assert_eq!(pump.held(), 1, "a view that nobody waits for was ended");
}

/// A phone begins a view anew whose page died. One that ran on would run on again, and nobody would hear of it.
#[gpui_kit::test]
fn a_phone_says_that_a_view_ran_on_and_does_not_begin_it_again(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    crate::contract::testing::revives_for_test(true);
    let (seat, mut native, pump) = pressed_in_a_tick(&network, cx, "ending-phone-press");
    person_presses(&seat, &mut native);
    runs_to(RUNS_ON, &pump, &native);
    crate::contract::testing::revives_for_test(false);
    assert_eq!(pump.held(), 0, "it was begun again");
    says_it_ran_on(&seat, &native);
}

#[gpui_kit::test]
fn a_press_ends_a_view_taken_up_again_that_runs_on(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    crate::contract::testing::revives_for_test(true);
    let (seat, mut native, pump) = pressed_in_a_tick(&network, cx, "ending-taken-up-press");
    assert_eq!(pump.die(), 1);
    pump.hold();
    native.run_until_parked();
    assert!(pump.release_next(), "the dead view is not taken up");
    stuck_in("Inited", &pump, &native);
    person_presses(&seat, &mut native);
    runs_to(RUNS_ON, &pump, &native);
    crate::contract::testing::revives_for_test(false);
    assert_eq!(pump.held(), 0, "it runs on, and the press waits for ever");
    says_it_ran_on(&seat, &native);
}

#[cfg(feature = "door")]
#[gpui_kit::test]
fn the_door_goes_on_without_a_call_past_a_slice(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "ending-door";
    let (seats, seat, mut native, pump) = placed_by_seats(&network, cx, PROGRAM, &five_trees());
    draw_now(&mut native);
    subscribe_props(&seat, &native);
    pump.hold();
    nudge(&seat, on_network("moved"), &mut native);
    let window = native.update(|window, _| window.window_handle());
    let reads = std::rc::Rc::new(std::cell::Cell::new(0));
    let read = |native: &VisualTestContext| {
        let (seats, done) = (seats.clone(), reads.clone());
        native
            .spawn(async move |mut cx| {
                door_settles(seats, window, None, &mut cx).await;
                done.set(done.get() + 1);
            })
            .detach();
        native.run_until_parked();
    };
    let working = |native: &VisualTestContext| -> Vec<&str> {
        let working = seats.read_with(native, |seats, cx| seats.working(cx));
        working.into_iter().map(|(_, program)| program).collect()
    };
    read(&native);
    assert_eq!(reads.get(), 0, "a read went on before the frame landed");
    assert!(working(&native).is_empty());
    pump.past(1);
    native.run_until_parked();
    assert_eq!(
        reads.get(),
        1,
        "a read waits for a call that may never land"
    );
    assert_eq!(working(&native), [PROGRAM]);
    read(&native);
    assert_eq!(reads.get(), 2, "a later read waits for it again");
    assert_eq!(pump.release_all(), 1);
    native.run_until_parked();
    assert!(working(&native).is_empty(), "a landed call still counts");
    nudge(&seat, on_network("again"), &mut native);
    read(&native);
    assert_eq!(reads.get(), 2, "the next call was not waited for");
    pump.release_all();
    native.run_until_parked();
    assert_eq!(reads.get(), 3);
}
