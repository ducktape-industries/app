use super::*;
use std::sync::mpsc;
use std::thread;

fn threaded() -> WasmtimeRunner {
    WasmtimeRunner::with_view_threads(RunnerConfig {
        cache_dir: None,
        compile_apart: None,
    })
}

#[test]
fn the_caller_can_keep_working_while_the_view_thread_instantiates() {
    let caller = thread::current().id();
    let (entered, building) = mpsc::channel();
    let (resume, released) = mpsc::channel();
    let (land, landing) = Landing::channel();
    let seat = SeatId("pending", 0);
    threaded().calls.seat([0; 32], seat, land, move |_| {
        let worker = thread::current().id();
        entered.send(worker).unwrap();
        if worker != caller {
            released.recv().unwrap();
        }
        Err(Fault::Memory)
    });
    assert_ne!(building.recv().unwrap(), caller);
    assert!(landing.is_empty());
    resume.send(()).unwrap();
    assert!(matches!(
        landing.recv_blocking(),
        Ok(Landed::Fault(Fault::Memory))
    ));
    assert!(landing.recv_blocking().is_err());
}

#[test]
fn the_thread_keeps_the_module_and_answers_on_the_same_landing() {
    let runner = threaded();
    let code = wat::parse_str(view_runner::testing::VIEW_CARRYING_ITS_PARTS).unwrap();
    let hash = [1; 32];
    for (entries, expected) in [
        (Entries::View, b"vv"),
        (Entries::Notifier, b"nn"),
        (Entries::Answers, b"aa"),
    ] {
        let hold = prepared(&runner, hash, &code, 4 * PAGE).unwrap();
        let (land, landing) = Landing::channel();
        runner.instantiate(hash, SeatId("threaded", 0), entries, land);
        drop(hold);
        let Landed::Seated(mut instance) = landing.recv_blocking().unwrap() else {
            panic!("not seated as {entries:?}");
        };
        assert_eq!(instance.code_hash(), hash);
        assert!(instance.memory_bytes() > 0);
        instance.begin_init();
        assert!(matches!(landing.recv_blocking(), Ok(Landed::Inited)));
        instance.begin_tick(Vec::new());
        let Landed::Frame(frame) = landing.recv_blocking().unwrap() else {
            panic!("no frame as {entries:?}");
        };
        assert_eq!(frame.bytes, expected);
        drop(instance);
        assert!(landing.recv_blocking().is_err());
    }
}

#[test]
fn a_call_that_never_returns_ends_with_its_view() {
    futures::executor::block_on(view_runner::cases::all(&threaded()));
}

#[test]
fn binding_failure_lands_instead_of_a_seat() {
    let runner = threaded();
    let code = wat::parse_str("(module (memory (export \"memory\") 1))").unwrap();
    let hash = [2; 32];
    let hold = prepared(&runner, hash, &code, PAGE).unwrap();
    let (land, landing) = Landing::channel();
    runner.instantiate(hash, SeatId("missing", 0), Entries::View, land);
    drop(hold);
    assert!(matches!(
        landing.recv_blocking(),
        Ok(Landed::Fault(Fault::Trap(_)))
    ));
    assert!(landing.recv_blocking().is_err());
}
