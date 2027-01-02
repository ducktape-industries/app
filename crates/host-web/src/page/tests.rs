use super::*;
use js_sys::Array;
use wasm_bindgen_test::*;

wasm_bindgen_test_configure!(run_in_browser);

const PAGE: usize = 65_536;

/// The runner under test, on the page's own `Worker`: wasm-bindgen's test page puts one of its own over it, whose
/// script hears nothing until it has loaded the worker's, so the first message to each worker is lost.
fn web_runner() -> WebRunner {
    let own = "globalThis.Worker = Worker.prototype.constructor";
    js_sys::Function::new_no_args(own)
        .call0(&JsValue::NULL)
        .expect("the page has workers");
    WebRunner::new()
}

fn view(more: &str) -> Vec<u8> {
    wat::parse_str(format!(
        r#"(module
        (import "ducktape_view" "panicked" (func $panicked (param i32 i32)))
        (memory (export "memory") 1)
        (data (i32.const 1024) "boom\0amore")
        (func (export "alloc") (param i32) (result i32) i32.const 64)
        {more})"#
    ))
    .expect("parses")
}

const TICKS: &str = r#"(func (export "init"))
    (func (export "tick") (param i32 i32) (result i64)
        (i64.or (i64.shl (i64.extend_i32_u (local.get 0)) (i64.const 32)) (i64.extend_i32_u (local.get 1))))"#;

async fn seat(runner: &WebRunner, hash: [u8; 32]) -> (Landed, async_channel::Receiver<Landed>) {
    seat_as(runner, hash, Entries::View).await
}

async fn seat_as(
    runner: &WebRunner,
    hash: [u8; 32],
    entries: Entries,
) -> (Landed, async_channel::Receiver<Landed>) {
    let (land, landing) = Landing::channel();
    runner.instantiate(hash, SeatId("web-test", 0), entries, land);
    let landed = landing.recv().await.expect("lands");
    (landed, landing)
}

async fn seated(
    runner: &WebRunner,
    hash: [u8; 32],
) -> (Box<dyn ViewInstance>, async_channel::Receiver<Landed>) {
    match seat(runner, hash).await {
        (Landed::Seated(instance), landing) => (instance, landing),
        (other, _) => panic!("not seated: {other:?}"),
    }
}

async fn next(landing: &async_channel::Receiver<Landed>) -> Landed {
    landing.recv().await.expect("lands")
}

#[wasm_bindgen_test]
async fn a_call_that_never_returns_ends_with_its_view() {
    view_runner::cases::all(&web_runner()).await;
}

#[wasm_bindgen_test]
async fn a_tick_hands_its_events_over_and_lands_the_frame() {
    let runner = web_runner();
    let hash = [1; 32];
    let held = runner
        .prepare(hash, Code::of(&view(TICKS)), 4 * PAGE, Preparation::Needed)
        .await
        .expect("prepares");
    assert_eq!(held.source, CodeSource::Cold);
    assert_eq!(
        runner
            .prepare(hash, Code::of(&view(TICKS)), 4 * PAGE, Preparation::Needed)
            .await
            .expect("prepares")
            .source,
        CodeSource::Memory
    );
    let (mut instance, landing) = seated(&runner, hash).await;
    instance.begin_init();
    assert!(matches!(next(&landing).await, Landed::Inited));
    instance.begin_tick(b"events".to_vec());
    let frame = next(&landing).await;
    assert!(
        matches!(&frame, Landed::Frame(landed) if landed.bytes == b"events"),
        "{frame:?}"
    );
    assert!(instance.fuel_used() > 0);
    assert_eq!(instance.memory_bytes(), PAGE);
}

/// The scripts the page starts workers on from here to the next [`web_runner`].
fn scripts_started() -> Array {
    let hears = "const scripts = [];
        const construct = (own, [script, as]) => (scripts.push(String(script)), new own(script, as));
        globalThis.Worker = new Proxy(Worker, { construct });
        return scripts;";
    let scripts = js_sys::Function::new_no_args(hears).call0(&JsValue::NULL);
    scripts.expect("the page has workers").unchecked_into()
}

#[wasm_bindgen_test]
async fn a_view_opens_and_a_kept_module_runs_with_no_file_asked_of_the_node() {
    let runner = web_runner();
    let scripts = scripts_started();
    let hash = [10; 32];
    let _held = runner
        .prepare(hash, Code::of(&view(TICKS)), 4 * PAGE, Preparation::Needed)
        .await
        .expect("prepares");
    let _one = seated(&runner, hash).await;
    let _another = seated(&runner, hash).await;
    let kept = kept(&runner).await;
    assert_eq!(kept.call("run", vec![7; 3]).await, Ok(vec![7; 3]));
    let scripts: Vec<String> = (scripts.iter())
        .filter_map(|script| script.as_string())
        .collect();
    let at_hand = scripts.iter().filter(|script| script.starts_with("blob:"));
    assert_eq!((at_hand.count(), scripts.len()), (4, 4), "{scripts:?}");
}

#[wasm_bindgen_test]
async fn a_module_carrying_its_parts_runs_the_entries_its_seat_names() {
    let runner = web_runner();
    let hash = [9; 32];
    let code = wat::parse_str(view_runner::testing::VIEW_CARRYING_ITS_PARTS).expect("parses");
    let _held = runner
        .prepare(hash, Code::of(&code), 4 * PAGE, Preparation::Needed)
        .await
        .expect("prepares");
    for (entries, ran) in [
        (Entries::View, b"vv"),
        (Entries::Notifier, b"nn"),
        (Entries::Answers, b"aa"),
    ] {
        let (Landed::Seated(mut instance), landing) = seat_as(&runner, hash, entries).await else {
            panic!("not seated as {entries:?}");
        };
        instance.begin_init();
        assert!(
            matches!(next(&landing).await, Landed::Inited),
            "{entries:?}"
        );
        instance.begin_tick(Vec::new());
        let frame = next(&landing).await;
        assert!(
            matches!(&frame, Landed::Frame(landed) if landed.bytes == ran),
            "{entries:?}: {frame:?}"
        );
    }
}

#[wasm_bindgen_test]
async fn a_grow_past_the_view_memory_setting_is_memory() {
    let runner = web_runner();
    let hash = [2; 32];
    let code = view(
        r#"(func (export "init") (drop (memory.grow (i32.const 8))))
        (func (export "tick") (param i32 i32) (result i64) i64.const 0)"#,
    );
    let _held = runner
        .prepare(hash, Code::of(&code), 4 * PAGE, Preparation::Needed)
        .await
        .expect("prepares");
    let (mut instance, landing) = seated(&runner, hash).await;
    instance.begin_init();
    let landed = next(&landing).await;
    assert!(matches!(landed, Landed::Fault(Fault::Memory)), "{landed:?}");
}

#[wasm_bindgen_test]
async fn a_panic_hook_hands_its_first_line_over() {
    let runner = web_runner();
    let hash = [3; 32];
    let code = view(
        r#"(func (export "init") (call $panicked (i32.const 1024) (i32.const 9)) unreachable)
        (func (export "tick") (param i32 i32) (result i64) unreachable)"#,
    );
    let _held = runner
        .prepare(hash, Code::of(&code), 4 * PAGE, Preparation::Needed)
        .await
        .expect("prepares");
    let (mut instance, landing) = seated(&runner, hash).await;
    instance.begin_init();
    let landed = next(&landing).await;
    assert!(
        matches!(&landed, Landed::Fault(fault @ Fault::Panicked(_)) if fault.to_string() == "boom"),
        "{landed:?}"
    );
    assert!(instance.debug_dump().contains("Stack:\nboom\n"));
    let trace = instance.trace().expect("it stopped");
    let init_after_the_import_and_alloc = Some(2);
    assert_eq!((trace.trap, trace.place), ("panic", None));
    assert_eq!(
        trace.stack[0].function, init_after_the_import_and_alloc,
        "{:?}",
        trace.stack
    );
    instance.begin_tick(Vec::new());
    let landed = next(&landing).await;
    assert!(
        matches!(&landed, Landed::Fault(Fault::Trap(_))),
        "a trap with no panic before it: {landed:?}"
    );
}

#[wasm_bindgen_test]
async fn a_view_missing_an_export_is_a_fault() {
    let runner = web_runner();
    let hash = [4; 32];
    let _held = runner
        .prepare(
            hash,
            Code::of(&view(r#"(func (export "init"))"#)),
            4 * PAGE,
            Preparation::Needed,
        )
        .await
        .expect("prepares");
    let (landed, _) = seat(&runner, hash).await;
    assert!(
        matches!(&landed, Landed::Fault(Fault::Trap(words)) if words == "the view exports no tick"),
        "{landed:?}"
    );
}

#[wasm_bindgen_test]
async fn a_module_without_snapshot_and_restore_seats_and_traps_when_asked() {
    let runner = web_runner();
    let hash = [5; 32];
    let _held = runner
        .prepare(hash, Code::of(&view(TICKS)), 4 * PAGE, Preparation::Needed)
        .await
        .expect("prepares");
    let (mut instance, landing) = seated(&runner, hash).await;
    instance.begin_snapshot();
    let landed = next(&landing).await;
    assert!(
        matches!(&landed, Landed::Fault(fault @ Fault::Trap(_)) if fault.to_string() == "the view exports no snapshot"),
        "{landed:?}"
    );
    instance.begin_restore(b"state".to_vec());
    let landed = next(&landing).await;
    assert!(
        matches!(&landed, Landed::Fault(fault @ Fault::Trap(_)) if fault.to_string() == "the view exports no restore"),
        "{landed:?}"
    );
}

#[wasm_bindgen_test]
async fn snapshot_and_restore_answer_a_result() {
    let runner = web_runner();
    let hash = [6; 32];
    let code = view(
        r#"(data (i32.const 2048) "\00state\01busy")
        (func (export "init"))
        (func (export "tick") (param i32 i32) (result i64) i64.const 0)
        (func (export "snapshot") (result i64) i64.const 0x80000000006)
        (func (export "restore") (param i32 i32) (result i64) i64.const 0x80600000005)"#,
    );
    let _held = runner
        .prepare(hash, Code::of(&code), 4 * PAGE, Preparation::Needed)
        .await
        .expect("prepares");
    let (mut instance, landing) = seated(&runner, hash).await;
    instance.begin_snapshot();
    let landed = next(&landing).await;
    assert!(
        matches!(&landed, Landed::Snapshot(state) if state == b"state"),
        "{landed:?}"
    );
    instance.begin_restore(b"state".to_vec());
    let landed = next(&landing).await;
    assert!(
        matches!(&landed, Landed::RestoreRefused(words) if words == "busy"),
        "{landed:?}"
    );
}

#[wasm_bindgen_test]
async fn an_unknown_import_traps_when_called() {
    let runner = web_runner();
    let hash = [7; 32];
    let code = wat::parse_str(
        r#"(module
        (import "env" "elsewhere" (func $elsewhere))
        (memory (export "memory") 1)
        (func (export "alloc") (param i32) (result i32) i32.const 64)
        (func (export "init") call $elsewhere)
        (func (export "tick") (param i32 i32) (result i64) i64.const 0))"#,
    )
    .expect("parses");
    let _held = runner
        .prepare(hash, Code::of(&code), 4 * PAGE, Preparation::Needed)
        .await
        .expect("prepares");
    let (mut instance, landing) = seated(&runner, hash).await;
    instance.begin_init();
    let landed = next(&landing).await;
    assert!(
        matches!(&landed, Landed::Fault(Fault::Trap(words)) if words.contains("env::elsewhere")),
        "{landed:?}"
    );
}

#[wasm_bindgen_test]
async fn code_nothing_holds_is_freed() {
    let runner = web_runner();
    let hash = [8; 32];
    let held = runner
        .prepare(hash, Code::of(&view(TICKS)), 4 * PAGE, Preparation::Needed)
        .await
        .expect("prepares");
    let (instance, _) = seated(&runner, hash).await;
    drop(held);
    assert!(
        matches!(seat(&runner, hash).await.0, Landed::Seated(_)),
        "a running instance holds its code"
    );
    drop(instance);
    let (landed, _) = seat(&runner, hash).await;
    assert!(
        matches!(landed, Landed::Fault(Fault::Runner(_))),
        "{landed:?}"
    );
    assert_eq!(
        runner
            .prepare(hash, Code::of(&view(TICKS)), 4 * PAGE, Preparation::Needed)
            .await
            .expect("prepares")
            .source,
        CodeSource::Cold
    );
}

#[wasm_bindgen_test]
async fn the_runner_refuses_what_the_meter_refuses() {
    let runner = web_runner();
    let started = wat::parse_str(r#"(module (memory (export "memory") 1) (func $go) (start $go))"#)
        .expect("parses");
    assert!(matches!(
        runner
            .prepare([9; 32], Code::of(&started), 4 * PAGE, Preparation::Needed)
            .await,
        Err(Failure::Unsupported(_))
    ));
    let big = wat::parse_str(r#"(module (memory (export "memory") 8))"#).expect("parses");
    assert!(matches!(
        runner
            .prepare([10; 32], Code::of(&big), 4 * PAGE, Preparation::Needed)
            .await,
        Err(Failure::Runner(_))
    ));
}

const HI: &str = r#"(module
    (memory (export "memory") 1)
    (data (i32.const 1024) "\02\00\00\00hi\00\00\00\00")
    (func (export "alloc") (param i32) (result i32) i32.const 0)
    (func (export "describe") (param i32 i32) (result i64) i64.const 0x4000000000a))"#;

const LOOPS: &str = r#"(module
    (memory (export "memory") 1)
    (func (export "alloc") (param i32) (result i32) i32.const 0)
    (func (export "describe") (param i32 i32) (result i64) (loop (br 0)) i64.const 0))"#;

const IMPORTS: &str = r#"(module
    (import "env" "f" (func))
    (memory (export "memory") 1)
    (data (i32.const 1024) "\02\00\00\00hi\00\00\00\00")
    (func (export "alloc") (param i32) (result i32) i32.const 0)
    (func (export "describe") (param i32 i32) (result i64) i64.const 0x4000000000a))"#;

#[wasm_bindgen_test]
async fn an_op_reads_as_its_describe_module_says_and_a_hostile_one_reads_as_nothing() {
    let runner = web_runner();
    let describer = |hash: [u8; 32], module: Vec<u8>| runner.describer(hash, Code::of(&module));
    let says_hi = describer([11; 32], wat::parse_str(HI).expect("parses")).await;
    let described = says_hi.expect("taken").describe(vec![1, 2]).await;
    assert_eq!(
        described.map(|said| said.description.title),
        Ok("hi".to_owned())
    );
    let loops = describer([12; 32], wat::parse_str(LOOPS).expect("parses")).await;
    let described = loops.expect("taken").describe(vec![1]).await;
    assert_eq!(described, Err(Unanswered::Module));
    let not_taken = |taken| matches!(taken, Err(Unanswered::Module));
    let imports = describer([13; 32], wat::parse_str(IMPORTS).expect("parses")).await;
    assert!(not_taken(imports), "it imports what no describe has");
    assert!(not_taken(describer([14; 32], b"not wasm".to_vec()).await));
}

const KEEPS: &str = r#"(module
    (memory (export "memory") 1)
    (func (export "alloc") (param i32) (result i32) i32.const 64)
    (func (export "run") (param $at i32) (param $len i32) (result i64)
        (if (i32.eq (local.get $len) (i32.const 1)) (then (loop $on (br $on))))
        (if (i32.eq (local.get $len) (i32.const 2)) (then unreachable))
        (i64.or (i64.shl (i64.extend_i32_u (local.get $at)) (i64.const 32)) (i64.extend_i32_u (local.get $len)))))"#;

const LOOPS_FOR_GOOD: usize = 1;
const TRAPS: usize = 2;

async fn kept(runner: &WebRunner) -> Arc<dyn KeptModule> {
    let module = wat::parse_str(KEEPS).expect("parses");
    let kept = runner.module([15; 32], Code::of(&module)).await;
    kept.expect("taken")
}

#[wasm_bindgen_test]
async fn a_kept_module_that_never_returns_holds_up_no_view_and_no_other_module() {
    let runner = web_runner();
    let _held = runner
        .prepare(
            [16; 32],
            Code::of(&view(TICKS)),
            4 * PAGE,
            Preparation::Needed,
        )
        .await
        .expect("prepares");
    let (looping, other) = (kept(&runner).await, kept(&runner).await);
    let for_good = looping.call("run", vec![7; LOOPS_FOR_GOOD]);
    wasm_bindgen_futures::spawn_local(async move {
        let _ended = for_good.await;
    });
    assert_eq!(other.call("run", vec![7; 3]).await, Ok(vec![7; 3]));
    let (_seated, _landing) = seated(&runner, [16; 32]).await;
}

#[wasm_bindgen_test]
async fn a_kept_module_answers_again_after_a_call_that_failed() {
    let runner = web_runner();
    let kept = kept(&runner).await;
    let trapped = kept.call("run", vec![7; TRAPS]).await;
    assert_eq!(trapped, Err(Unanswered::Module));
    let not_there = kept.call("paint", vec![7; 3]).await;
    assert_eq!(not_there, Err(Unanswered::Module));
    assert_eq!(kept.call("run", vec![7; 3]).await, Ok(vec![7; 3]));
}
