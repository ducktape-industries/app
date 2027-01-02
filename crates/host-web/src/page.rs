//! The runner on the page's one thread, its seats each in a worker: code metered in a worker (`meter.js`, `meter_view`) and kept by hash while it is held, its compile a promise of the page's, and each seat's worker (`seat.js`) and each kept module's (`kept.js`) in a map by id, so an instance stays `Send`.
//! A call is a message to that worker and lands when it answers, so a view that never returns holds up nothing here and can be ended.

use js_sys::{ArrayBuffer, BigInt, Function, Object, Promise, Reflect, Uint8Array, WebAssembly};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use view_runner::trace::Trace;
use view_runner::{
    Code, CodeSource, Describer, Entries, Failure, Fault, FrameBytes, KeptModule, Landed, Landing,
    Preparation, Prepared, SeatId, Unanswered, ViewInstance, ViewRunner,
};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::prelude::wasm_bindgen;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;

const NOT_HELD: &str = "the view's code is not prepared, or nothing holds it any more";

static NEXT: AtomicU64 = AtomicU64::new(1);

thread_local! {
    static METERING: RefCell<HashMap<([u8; 32], u64), Promise>> = RefCell::default();
    static COMPILES: RefCell<HashMap<u64, Promise>> = RefCell::default();
    static SEAT_SCRIPT: String = carried_script();
    static SEATS: RefCell<HashMap<u64, Seat>> = RefCell::default();
    static DESCRIBED: RefCell<HashMap<u64, WebAssembly::Module>> = RefCell::default();
    static KEPT_SCRIPT: String = carried_kept_script();
    static KEPT: RefCell<HashMap<u64, WebKept>> = RefCell::default();
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

struct Prepare {
    id: u64,
    view_bytes: u64,
}

impl Drop for Prepare {
    fn drop(&mut self) {
        COMPILES.with_borrow_mut(|compiles| compiles.remove(&self.id));
    }
}

#[derive(Default)]
pub struct WebRunner {
    codes: Mutex<HashMap<[u8; 32], Vec<Weak<Prepare>>>>,
}

impl WebRunner {
    pub fn new() -> Self {
        Self::default()
    }

    fn held(&self, hash: &[u8; 32], view_bytes: Option<u64>) -> Option<Arc<Prepare>> {
        lock(&self.codes)
            .get(hash)?
            .iter()
            .rev()
            .filter_map(Weak::upgrade)
            .find(|code| view_bytes.is_none_or(|bytes| code.view_bytes == bytes))
    }

    fn held_compiling(&self, hash: &[u8; 32], view_bytes: u64) -> Option<Arc<Prepare>> {
        self.held(hash, Some(view_bytes))
            .filter(|held| compiling(held.id).is_some())
    }

    async fn prepared(
        &self,
        hash: [u8; 32],
        code: Code<'_>,
        view_bytes: usize,
    ) -> Result<Prepared, Failure> {
        let view_bytes = u64::try_from(view_bytes).unwrap_or(u64::MAX);
        if let Some(held) = self.held_compiling(&hash, view_bytes) {
            return Ok(Prepared {
                source: CodeSource::Memory,
                hold: held,
            });
        }
        let asked = METERING.with_borrow_mut(|metering| {
            metering
                .entry((hash, view_bytes))
                .or_insert_with(|| meters(code.bytes, view_bytes))
                .clone()
        });
        let metered = metered(asked).await;
        METERING.with_borrow_mut(|metering| metering.remove(&(hash, view_bytes)));
        let metered = metered?;
        if let Some(held) = self.held_compiling(&hash, view_bytes) {
            return Ok(Prepared {
                source: CodeSource::Memory,
                hold: held,
            });
        }
        let prepared = match self.held(&hash, Some(view_bytes)) {
            Some(held) => held,
            None => {
                let fresh = Arc::new(Prepare {
                    id: NEXT.fetch_add(1, Ordering::Relaxed),
                    view_bytes,
                });
                let mut codes = lock(&self.codes);
                codes.retain(|_, codes| {
                    codes.retain(|code| code.strong_count() > 0);
                    !codes.is_empty()
                });
                codes.entry(hash).or_default().push(Arc::downgrade(&fresh));
                fresh
            }
        };
        let compile = WebAssembly::compile(&metered);
        COMPILES.with_borrow_mut(|compiles| compiles.insert(prepared.id, compile));
        Ok(Prepared {
            source: CodeSource::Cold,
            hold: prepared,
        })
    }
}

#[wasm_bindgen(module = "/src/meter.js")]
extern "C" {
    #[wasm_bindgen(js_name = meterApart)]
    fn meter_apart(page: &WebKept, input: Uint8Array) -> Promise;
}

#[wasm_bindgen(module = "/src/seat.js")]
extern "C" {
    type WebSeat;
    #[wasm_bindgen(js_name = openSeat)]
    fn open_seat(past: &Closure<dyn FnMut(u32)>, script: &str) -> WebSeat;
    #[wasm_bindgen(js_name = carriedScript)]
    fn carried_script() -> String;
    #[wasm_bindgen(method)]
    fn call(this: &WebSeat, message: &Object) -> Promise;
    #[wasm_bindgen(method)]
    fn stop(this: &WebSeat);
    #[wasm_bindgen(method, js_name = drop)]
    fn end(this: &WebSeat);
}

#[wasm_bindgen(module = "/src/kept.js")]
extern "C" {
    type WebKept;
    #[wasm_bindgen(js_name = openKept)]
    fn open_kept(module: &WebAssembly::Module, script: &str) -> WebKept;
    #[wasm_bindgen(js_name = carriedScript)]
    fn carried_kept_script() -> String;
    #[wasm_bindgen(method)]
    fn call(this: &WebKept, name: &str, input: Uint8Array) -> Promise;
    #[wasm_bindgen(method, js_name = drop)]
    fn end(this: &WebKept);
}

const METERED: u8 = 0;
const PAST_ITS_MEMORY: u8 = 1;
const UNSUPPORTED: u8 = 2;
const BOUND: usize = size_of::<u64>();

/// Takes a view's code with the bytes its memory may reach behind it, and answers the metered code, or the words that
/// refuse it, with which of these it is in one byte behind that.
#[unsafe(no_mangle)]
unsafe extern "C" fn meter_view(ptr: *mut u8, len: u32) -> u64 {
    let metered = |input: Vec<u8>| {
        let bound = input.split_last_chunk::<BOUND>();
        let (code, bound) = bound.expect("the page writes the bound");
        let metered = view_meter::meter(code, u64::from_le_bytes(*bound));
        let which = match &metered {
            Ok(_) => METERED,
            Err(view_meter::Refusal::Memory { .. }) => PAST_ITS_MEMORY,
            Err(view_meter::Refusal::Unsupported(_)) => UNSUPPORTED,
        };
        let mut said = metered.unwrap_or_else(|refusal| refusal.to_string().into_bytes());
        said.push(which);
        said
    };
    unsafe { crate::apart::answered(ptr, len, metered) }
}

fn meters(code: &[u8], view_bytes: u64) -> Promise {
    let input = Uint8Array::new_with_length((code.len() + BOUND) as u32);
    let bound_at = code.len() as u32;
    input.subarray(0, bound_at).copy_from(code);
    input
        .subarray(bound_at, input.length())
        .copy_from(&view_bytes.to_le_bytes());
    let page: WebAssembly::Module = wasm_bindgen::module().unchecked_into();
    KEPT_SCRIPT.with(|script| meter_apart(&open_kept(&page, script), input))
}

async fn metered(asked: Promise) -> Result<Uint8Array, Failure> {
    let said = returned(asked, &Mutex::default()).await;
    let said = said.map_err(|fault| Failure::Runner(fault.to_string()))?;
    let which_at = said.length().saturating_sub(1);
    let what = said.subarray(0, which_at);
    let words = || String::from_utf8_lossy(&what.to_vec()).into_owned();
    match said.get_index(which_at) {
        METERED => Ok(what),
        UNSUPPORTED => Err(Failure::Unsupported(words())),
        _ => Err(Failure::Runner(words())),
    }
}

fn refusal<R: From<Failure>>(refused: JsValue) -> R {
    R::from(Failure::Runner(said(&refused)))
}

fn compiling(id: u64) -> Option<Promise> {
    COMPILES.with_borrow(|compiles| compiles.get(&id).cloned())
}

fn compile(bytes: &[u8]) -> Promise {
    WebAssembly::compile(&Uint8Array::from(bytes))
}

impl ViewRunner for WebRunner {
    fn prepare<'a>(
        &'a self,
        hash: [u8; 32],
        code: Code<'a>,
        view_bytes: usize,
        _preparation: Preparation,
    ) -> rt::Fut<'a, Result<Prepared, Failure>> {
        Box::pin(self.prepared(hash, code, view_bytes))
    }

    fn instantiate(&self, hash: [u8; 32], _: SeatId, entries: Entries, land: Landing) {
        let Some(code) = self.held(&hash, None) else {
            return land.send(Landed::Fault(Fault::Runner(NOT_HELD.into())));
        };
        drop(rt::task::spawn(async move {
            let landed = match seated(&code, entries, land.clone()).await {
                Ok(seat) => {
                    let id = NEXT.fetch_add(1, Ordering::Relaxed);
                    let stats = seat.stats.clone();
                    SEATS.with_borrow_mut(|seats| seats.insert(id, seat));
                    Landed::Seated(Box::new(WebInstance {
                        id,
                        hash,
                        land: land.clone(),
                        stats,
                        _code: code,
                    }))
                }
                Err(fault) => Landed::Fault(fault),
            };
            land.send(landed);
        }));
    }

    fn describer(
        &self,
        _hash: [u8; 32],
        module: Code<'_>,
    ) -> rt::Fut<'static, Result<Arc<dyn Describer>, Unanswered>> {
        let asked = meters(module.bytes, crate::DESCRIBE_MEMORY);
        Box::pin(async move { describer(asked).await })
    }

    fn module(
        &self,
        _hash: [u8; 32],
        module: Code<'_>,
    ) -> rt::Fut<'static, Result<Arc<dyn KeptModule>, Unanswered>> {
        let promise = (view_meter::accepts(module.bytes).is_ok()).then(|| compile(module.bytes));
        Box::pin(async move {
            let module = import_free(promise.ok_or(Unanswered::Module)?).await?;
            let id = NEXT.fetch_add(1, Ordering::Relaxed);
            let opened = KEPT_SCRIPT.with(|script| open_kept(&module, script));
            KEPT.with_borrow_mut(|kept| kept.insert(id, opened));
            Ok(Arc::new(WebModule { id }) as Arc<dyn KeptModule>)
        })
    }
}

struct WebDescriber {
    id: u64,
}

impl Drop for WebDescriber {
    fn drop(&mut self) {
        DESCRIBED.with_borrow_mut(|described| described.remove(&self.id));
    }
}

impl Describer for WebDescriber {
    fn describe(&self, op: Vec<u8>) -> rt::Fut<'static, Result<describe::Said, Unanswered>> {
        let id = self.id;
        Box::pin(async move {
            let module = DESCRIBED
                .with_borrow(|described| described.get(&id).cloned())
                .ok_or_else(|| Unanswered::Runner("the module was let go".into()))?;
            described(&module, &op).await
        })
    }
}

async fn describer(asked: Promise) -> Result<Arc<dyn Describer>, Unanswered> {
    let code = metered(asked).await.map_err(Unanswered::from)?;
    let module = JsFuture::from(WebAssembly::compile(&code))
        .await
        .map_err(refusal::<Unanswered>)?;
    let module: WebAssembly::Module = module.unchecked_into();
    let bare_but_for_the_meters_import = WebAssembly::Module::imports(&module).length() == 1;
    if !bare_but_for_the_meters_import {
        return Err(Unanswered::Module);
    }
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    DESCRIBED.with_borrow_mut(|described| described.insert(id, module));
    Ok(Arc::new(WebDescriber { id }))
}

async fn import_free(promise: Promise) -> Result<WebAssembly::Module, Unanswered> {
    let module = JsFuture::from(promise)
        .await
        .map_err(refusal::<Unanswered>)?;
    let module: WebAssembly::Module = module.unchecked_into();
    match WebAssembly::Module::imports(&module).length() {
        0 => Ok(module),
        _ => Err(Unanswered::Module),
    }
}

async fn exports_of(module: &WebAssembly::Module, imports: &Object) -> Result<Object, Unanswered> {
    let made = WebAssembly::instantiate_module(module, imports);
    let instance = JsFuture::from(made).await.map_err(refusal::<Unanswered>)?;
    Ok(instance.unchecked_into::<WebAssembly::Instance>().exports())
}

async fn described(module: &WebAssembly::Module, op: &[u8]) -> Result<describe::Said, Unanswered> {
    let pause = Closure::<dyn Fn() -> Result<JsValue, JsValue>>::new(|| {
        Err(js_sys::Error::new("the module used all the fuel a describe has").into())
    });
    let (from, name) = view_meter::PAUSE;
    let imports = message([(from, message([(name, pause.as_ref().clone())]).into())]);
    let exports = exports_of(module, &imports).await?;
    told(&exports, op).ok_or(Unanswered::Module)
}

fn told(exports: &Object, op: &[u8]) -> Option<describe::Said> {
    let memory: WebAssembly::Memory = export(exports, "memory")?;
    let alloc: Function = export(exports, "alloc")?;
    let (tells, read) = describe::ANSWERS.iter().find_map(|(name, read)| {
        let tells: Function = export(exports, name)?;
        Some((tells, read))
    })?;
    let gas: WebAssembly::Global = export(exports, view_meter::GAS)?;
    gas.set_value(&BigInt::from(crate::DESCRIBE_FUEL).into());
    let (ptr, len) = give(&alloc, &memory, op).ok()?;
    let packed = tells.call2(&JsValue::NULL, &ptr.into(), &len.into()).ok()?;
    let bytes = answer(&memory, packed).ok()??;
    read(&bytes)
}

struct WebModule {
    id: u64,
}

impl Drop for WebModule {
    fn drop(&mut self) {
        if let Some(kept) = KEPT.with_borrow_mut(|kept| kept.remove(&self.id)) {
            kept.end();
        }
    }
}

impl KeptModule for WebModule {
    fn call(
        &self,
        name: &'static str,
        input: Vec<u8>,
    ) -> rt::Fut<'static, Result<Vec<u8>, Unanswered>> {
        let id = self.id;
        Box::pin(async move {
            let input = Uint8Array::from(&input[..]);
            let answered = KEPT.with_borrow(|kept| Some(kept.get(&id)?.call(name, input)));
            let answered =
                answered.ok_or_else(|| Unanswered::Runner("the module was let go".into()))?;
            match ran(answered, &Mutex::default()).await {
                Ok(bytes) => Ok(bytes),
                Err(Fault::Runner(words)) => Err(Unanswered::Runner(words)),
                Err(_) => Err(Unanswered::Module),
            }
        })
    }
}

fn export<T: JsCast>(exports: &Object, name: &str) -> Option<T> {
    Reflect::get(exports, &JsValue::from_str(name))
        .ok()?
        .dyn_into()
        .ok()
}

fn said(error: &JsValue) -> String {
    match error.dyn_ref::<js_sys::Error>() {
        Some(error) => String::from(error.message()),
        None => error.as_string().unwrap_or_else(|| format!("{error:?}")),
    }
}

fn buffer(memory: &WebAssembly::Memory) -> ArrayBuffer {
    memory.buffer().unchecked_into()
}

fn give(
    alloc: &Function,
    memory: &WebAssembly::Memory,
    bytes: &[u8],
) -> Result<(u32, u32), JsValue> {
    let len = u32::try_from(bytes.len())
        .map_err(|_| js_sys::Error::new("the argument is past wasm's 4 GiB"))?;
    let ptr = alloc.call1(&JsValue::NULL, &len.into())?;
    let ptr = ptr.as_f64().map_or(0, |ptr| ptr as i32 as u32);
    let room = buffer(memory);
    if u64::from(ptr) + u64::from(len) > u64::from(room.byte_length()) {
        return Err(js_sys::Error::new("the view's buffer is outside its memory").into());
    }
    Uint8Array::new_with_byte_offset_and_length(&room, ptr, len).copy_from(bytes);
    Ok((ptr, len))
}

fn answer(memory: &WebAssembly::Memory, packed: JsValue) -> Result<Option<Vec<u8>>, JsValue> {
    let packed = i64::try_from(packed)?.cast_unsigned();
    let (ptr, len) = view_wire::abi::unpack(packed);
    let room = buffer(memory);
    if u64::from(ptr) + u64::from(len) > u64::from(room.byte_length()) {
        return Ok(None);
    }
    Ok(Some(
        Uint8Array::new_with_byte_offset_and_length(&room, ptr, len).to_vec(),
    ))
}

#[derive(Default)]
struct Stats {
    fuel: u64,
    memory: usize,
    stack: String,
    trace: Option<Trace>,
}

struct Seat {
    page: WebSeat,
    _past: Closure<dyn FnMut(u32)>,
    stats: Arc<Mutex<Stats>>,
}

pub fn seated_memory_bytes() -> u64 {
    SEATS.with_borrow(|seats| {
        let bytes = seats.values().map(|seat| lock(&seat.stats).memory as u64);
        bytes.sum()
    })
}

async fn seated(code: &Prepare, entries: Entries, land: Landing) -> Result<Seat, Fault> {
    let Some(promise) = compiling(code.id) else {
        return Err(Fault::Runner(NOT_HELD.into()));
    };
    let module = match JsFuture::from(promise).await {
        Ok(module) => module,
        Err(error) => {
            COMPILES.with_borrow_mut(|compiles| compiles.remove(&code.id));
            return Err(Fault::Runner(format!(
                "the view's code did not load: {}",
                said(&error)
            )));
        }
    };
    let state = entries == Entries::View;
    let asked = [
        ("op", "seat".into()),
        ("module", module),
        ("init", entries.init().into()),
        ("tick", entries.tick().into()),
        ("state", state.into()),
        ("fuel", BigInt::from(view_runner::SLICE).into()),
    ];
    let past = Closure::new(move |slices: u32| land.past(slices.into()));
    let seat = Seat {
        page: SEAT_SCRIPT.with(|script| open_seat(&past, script)),
        _past: past,
        stats: Arc::default(),
    };
    let answered = seat.page.call(&message(asked));
    match ran(answered, &seat.stats).await {
        Ok(_) => Ok(seat),
        Err(fault) => {
            seat.page.end();
            Err(fault)
        }
    }
}

fn message<const N: usize>(fields: [(&str, JsValue); N]) -> Object {
    let message = Object::new();
    for (name, value) in fields {
        let _set = Reflect::set(&message, &name.into(), &value);
    }
    message
}

async fn ran(answered: Promise, stats: &Mutex<Stats>) -> Result<Vec<u8>, Fault> {
    Ok(returned(answered, stats).await?.to_vec())
}

async fn returned(answered: Promise, stats: &Mutex<Stats>) -> Result<Uint8Array, Fault> {
    let answered = JsFuture::from(answered).await;
    let answered = answered.map_err(|error| Fault::Runner(said(&error)))?;
    let field = |name: &str| Reflect::get(&answered, &name.into()).unwrap_or_default();
    let number = |name: &str| field(name).as_f64().unwrap_or_default();
    let words = field("words").as_string().unwrap_or_default();
    let mut stats = lock(stats);
    stats.fuel = number("fuel") as u64;
    stats.memory = number("memory") as usize;
    let fault = match field("kind").as_string().as_deref() {
        Some("returned") => {
            return Ok(field("bytes").unchecked_into());
        }
        Some("panicked") => Fault::Panicked(words),
        Some("trapped") => {
            let gas = i64::try_from(field("gas")).unwrap_or_default();
            match view_meter::stop(gas) {
                view_meter::Stop::Memory => Fault::Memory,
                view_meter::Stop::Trap => Fault::Trap(words),
            }
        }
        Some("refused") => Fault::Trap(words),
        _ => Fault::Runner(words),
    };
    if let Fault::Trap(words) | Fault::Panicked(words) = &fault {
        stats.stack = words.clone();
    }
    stats.trace = Some(Trace::of_metered(&fault));
    Err(fault)
}

fn result(outcome: Result<Vec<u8>, Fault>) -> Result<Result<Vec<u8>, String>, Fault> {
    let bytes = outcome?;
    view_wire::abi::decode_result(&bytes)
        .ok_or_else(|| Fault::Trap("the view's answer is not a result".into()))
}

struct WebInstance {
    id: u64,
    hash: [u8; 32],
    land: Landing,
    stats: Arc<Mutex<Stats>>,
    _code: Arc<Prepare>,
}

impl WebInstance {
    fn call(
        &self,
        op: &str,
        bytes: &[u8],
        landed: impl FnOnce(Result<Vec<u8>, Fault>) -> Landed + 'static,
    ) {
        let asked = message([("op", op.into()), ("bytes", Uint8Array::from(bytes).into())]);
        let answered = SEATS.with_borrow(|seats| Some(seats.get(&self.id)?.page.call(&asked)));
        let Some(answered) = answered else {
            let gone = Fault::Runner(format!("no view is seated as {}", self.id));
            return self.land.send(Landed::Fault(gone));
        };
        let (land, stats) = (self.land.clone(), self.stats.clone());
        drop(rt::task::spawn(async move {
            let outcome = ran(answered, &stats).await;
            land.send(landed(outcome));
        }));
    }
}

fn fault_or(outcome: Result<Vec<u8>, Fault>, landed: impl FnOnce(Vec<u8>) -> Landed) -> Landed {
    match outcome {
        Ok(bytes) => landed(bytes),
        Err(fault) => Landed::Fault(fault),
    }
}

impl ViewInstance for WebInstance {
    fn trace(&self) -> Option<Trace> {
        lock(&self.stats).trace.clone()
    }

    fn debug_dump(&self) -> String {
        let stats = lock(&self.stats);
        format!(
            "Runner: WebAssembly\nMemory bytes: {}\nFuel used: {}\nStack:\n{}",
            stats.memory, stats.fuel, stats.stack,
        )
    }

    fn code_hash(&self) -> [u8; 32] {
        self.hash
    }

    fn begin_init(&mut self) {
        self.call("init", &[], |outcome| fault_or(outcome, |_| Landed::Inited));
    }

    fn begin_tick(&mut self, events: Vec<u8>) {
        self.call("tick", &events, |outcome| {
            fault_or(outcome, |bytes| Landed::Frame(FrameBytes::of(bytes)))
        });
    }

    fn begin_snapshot(&mut self) {
        self.call("snapshot", &[], |outcome| match result(outcome) {
            Ok(Ok(state)) => Landed::Snapshot(state),
            Ok(Err(refusal)) => Landed::SnapshotRefused(refusal),
            Err(fault) => Landed::Fault(fault),
        });
    }

    fn begin_restore(&mut self, snapshot: Vec<u8>) {
        self.call("restore", &snapshot, |outcome| match result(outcome) {
            Ok(Ok(_)) => Landed::Restored,
            Ok(Err(refusal)) => Landed::RestoreRefused(refusal),
            Err(fault) => Landed::Fault(fault),
        });
    }

    fn fuel_used(&self) -> u64 {
        lock(&self.stats).fuel
    }

    fn memory_bytes(&self) -> usize {
        lock(&self.stats).memory
    }

    fn stop(&mut self) {
        SEATS.with_borrow(|seats| {
            if let Some(seat) = seats.get(&self.id) {
                seat.page.stop();
            }
        });
    }
}

impl Drop for WebInstance {
    fn drop(&mut self) {
        let seat = SEATS.with_borrow_mut(|seats| seats.remove(&self.id));
        if let Some(seat) = seat {
            seat.page.end();
        }
    }
}

#[cfg(test)]
mod tests;
