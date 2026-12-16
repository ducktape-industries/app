//! Each view's calls run on a thread of the view's own (`WasmtimeRunner::with_view_threads`):
//! a view stuck in its tick holds up no other view, and every call still lands once.

use ducktape_host::contract::{
    Code, Entries, Fault, Landed, Landing, Prepared, RunnerConfig, SeatId, ViewInstance, ViewRunner,
};
use ducktape_host::runner::WasmtimeRunner;

const PAGE: usize = 64 << 10;

const STUCK: &str = r#"(module
    (memory (export "memory") 1)
    (func (export "alloc") (param i32) (result i32) i32.const 64)
    (func (export "init"))
    (func (export "tick") (param i32 i32) (result i64) (loop br 0) i64.const 0))"#;

const ANSWERS: &str = r#"(module
    (memory (export "memory") 1)
    (func (export "alloc") (param i32) (result i32) i32.const 64)
    (func (export "init"))
    (func (export "tick") (param i32 i32) (result i64) i64.const 0))"#;

const TRAPS: &str = r#"(module
    (memory (export "memory") 1)
    (func (export "alloc") (param i32) (result i32) i32.const 64)
    (func (export "init"))
    (func (export "tick") (param i32 i32) (result i64) unreachable))"#;

fn runner() -> WasmtimeRunner {
    WasmtimeRunner::with_view_threads(RunnerConfig {
        signals_based_traps: true,
        cache_dir: None,
        compile_apart: None,
    })
}

fn seated(
    runner: &WasmtimeRunner,
    hash: [u8; 32],
    text: &str,
    (land, landing): (Landing, async_channel::Receiver<Landed>),
) -> (
    Box<dyn ViewInstance>,
    async_channel::Receiver<Landed>,
    Prepared,
) {
    let code = wat::parse_str(text).expect("parses");
    let prepared = runner.prepare(hash, Code::of(&code), 4 * PAGE);
    let held = futures::FutureExt::now_or_never(prepared)
        .expect("the wasmtime runner answers at once")
        .expect("compiles");
    runner.instantiate(hash, SeatId("view-threads", 0), Entries::View, land);
    let Ok(Landed::Seated(instance)) = landing.recv_blocking() else {
        panic!("not seated");
    };
    (instance, landing, held)
}

#[test]
fn a_view_stuck_in_its_tick_holds_up_no_other_view() {
    let runner = runner();
    let (mut stuck, stuck_landing, _stuck_code) =
        seated(&runner, [1; 32], STUCK, Landing::channel());
    let (mut answers, landing, _code) = seated(&runner, [2; 32], ANSWERS, Landing::channel());
    stuck.begin_tick(Vec::new());
    for _ in 0..2 {
        answers.begin_tick(Vec::new());
        assert!(
            matches!(landing.recv_blocking(), Ok(Landed::Frame(_))),
            "the other view's frame lands"
        );
    }
    assert!(
        stuck_landing.try_recv().is_err(),
        "the stuck view's tick is still running"
    );
    assert_eq!(
        stuck.memory_bytes(),
        PAGE,
        "its memory reads without entering it"
    );
}

#[test]
fn each_call_lands_once_from_the_views_thread() {
    let runner = runner();
    let (mut answers, landing, _code) =
        seated(&runner, [3; 32], ANSWERS, Landing::reading_frames());
    answers.begin_init();
    assert!(matches!(landing.recv_blocking(), Ok(Landed::Inited)));
    answers.begin_tick(Vec::new());
    let Ok(Landed::Frame(frame)) = landing.recv_blocking() else {
        panic!("no frame landed");
    };
    assert!(frame.read.is_some(), "the frame is read as it lands");
    assert!(landing.try_recv().is_err(), "one answer per call");
    let (mut traps, trapped, _trap_code) = seated(&runner, [4; 32], TRAPS, Landing::channel());
    traps.begin_tick(Vec::new());
    assert!(matches!(
        trapped.recv_blocking(),
        Ok(Landed::Fault(Fault::Trap(_)))
    ));
    let dump = traps.debug_dump();
    assert!(dump.contains("wasm function"), "{dump}");
}
