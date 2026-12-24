//! The runner and its instances (iOS). The page, and everything that
//! touches it, lives on the main thread ([`PAGE`]); what the loader thread
//! and the kernel's pool reach (the prepared code, the page's one fact) is
//! behind locks ([`SHARED`]). One runner per process: one page.
//!
//! Threads: `prepare` meters on the loader thread and never touches the
//! page; `instantiate` and every `begin_*` post to the main thread (the
//! seat's thread, where they already are: the post is then the call
//! itself); a describe posts too, and its future awaits the answer. Every
//! completion runs on the main thread and lands on the seat's `Landing`.
//! A drop posts the page's part of it and never waits (contract
//! `ViewInstance`: a drop may happen under a lock the main thread waits on).

use crate::answer::{self, Export};
use crate::calls::{Answered, Begun, Calls, DEAD, Seating};
use crate::code::{Code, Codes};
use crate::ffi::Web;
use crate::lock;
use base64::Engine as _;
use ducktape_host::contract::{
    CodeDir, Describer, Entries, Failure, Fault, KeptModule, Landed, Landing, Prepared,
    RunnerConfig, SLICE, SeatId, Unanswered, ViewInstance, ViewRunner,
};
use objc2::MainThreadMarker;
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock, Weak};

type Done = Box<dyn FnOnce(Answered)>;
type Work = Box<dyn FnOnce(Result<u64, String>)>;

struct Page {
    web: Web,
    calls: Calls<Done, Work>,
}

thread_local! {
    static PAGE: RefCell<Option<Page>> = const { RefCell::new(None) };
}

struct Shared {
    cache: Option<Arc<CodeDir>>,
    code: Codes,
    kept: Mutex<HashMap<String, Weak<Code>>>,
    wasm: Mutex<Option<Result<(), String>>>,
    probed: Condvar,
    deaths: Mutex<u64>,
    died: Condvar,
}

impl Shared {
    /// `code` served to the page by its name as long as it is held: the code already held by that name, if any.
    fn keep(&self, code: Arc<Code>) -> Arc<Code> {
        let mut kept = lock(&self.kept);
        kept.retain(|_, held| held.strong_count() > 0);
        if let Some(held) = kept.get(&code.name).and_then(Weak::upgrade) {
            return held;
        }
        kept.insert(code.name.clone(), Arc::downgrade(&code));
        code
    }
}

static SHARED: OnceLock<Shared> = OnceLock::new();

fn run_or_post_on_main_thread(work: impl FnOnce(MainThreadMarker) + Send + 'static) {
    match MainThreadMarker::new() {
        Some(mtm) => work(mtm),
        None => dispatch2::DispatchQueue::main().exec_async(move || {
            if let Some(mtm) = MainThreadMarker::new() {
                work(mtm);
            }
        }),
    }
}

fn with_page_then_release_borrow<T>(work: impl FnOnce(&mut Page) -> T) -> Option<T> {
    PAGE.with(|page| page.borrow_mut().as_mut().map(work))
}

fn load_page() {
    if let Some(web) = with_page_then_release_borrow(|page| page.web.clone()) {
        web.load();
    }
}

const NOT_LOADED: &str = "the view's code did not load";

impl Drop for Code {
    fn drop(&mut self) {
        let name = std::mem::take(&mut self.name);
        dispatch2::DispatchQueue::main().exec_async(move || {
            let life = with_page_then_release_borrow(|page| page.calls.life());
            if let Some(life) = life {
                call(life, "forget", 0, &name, "", Box::new(|_| {}));
            }
        });
    }
}

fn call(life: u64, op: &str, id: u64, name: &str, arg: &str, done: Done) {
    let text = format!("{op} {id} {name} {arg}");
    let sent = with_page_then_release_borrow(|page| match page.calls.begin(life, done) {
        Begun::Send(token) => {
            page.web
                .call(&text, move |answered| answer_call(token, answered));
            None
        }
        Begun::Dead(done) => Some(done),
    });
    if let Some(Some(done)) = sent {
        done(Err(DEAD.into()));
    }
}

fn call_view(life: u64, op: &str, id: u64, arg: &str, land: Landing, done: Done) {
    let answered = move |answered: Answered| {
        if answered.as_deref() == Ok(answer::WORKING) {
            land.past_a_slice();
            return call_view(life, "answer", id, "", land, done);
        }
        done(answered);
    };
    call(life, op, id, "-", arg, Box::new(answered));
}

fn answer_call(token: u64, answered: Answered) {
    if page_busy() {
        return dispatch2::DispatchQueue::main().exec_async(move || answer_call(token, answered));
    }
    if let Some(Some(done)) = with_page_then_release_borrow(|page| page.calls.answered(token)) {
        done(answered);
    }
}

fn page_busy() -> bool {
    PAGE.with(|page| page.try_borrow_mut().is_err())
}

fn seating(work: Work) {
    let decided = with_page_then_release_borrow(|page| page.calls.when_ready(work));
    match decided {
        Some(Seating::Run(work, life)) => work(Ok(life)),
        Some(Seating::Load) => load_page(),
        Some(Seating::Held) | None => {}
    }
}

fn load_if_failed() {
    if with_page_then_release_borrow(|page| page.calls.loads_again()) == Some(true) {
        load_page();
    }
}

pub(crate) fn page_loaded(_: MainThreadMarker) {
    let booted = with_page_then_release_borrow(|page| {
        let life = page.calls.life();
        page.web.call(
            &format!("boot 0 {SLICE} {}", crate::DESCRIBE_FUEL),
            move |answered| booted(life, answered),
        );
    });
    if booted.is_none() {
        tracing::warn!(target: "ducktape::jsc", "a page loaded with no runner");
    }
}

fn booted(life: u64, answered: Answered) {
    if page_busy() {
        return dispatch2::DispatchQueue::main().exec_async(move || booted(life, answered));
    }
    if with_page_then_release_borrow(|page| page.calls.life()) != Some(life) {
        return;
    }
    let fact = match answered.map(|text| answer::read(&text).outcome) {
        Ok(Ok(bytes)) if bytes == b"object" => Ok(()),
        Ok(Ok(_)) => Err("WebAssembly".to_owned()),
        Ok(Err(fault)) => Err(fault.to_string()),
        Err(why) => Err(why),
    };
    if let Some(shared) = SHARED.get() {
        let mut wasm = lock(&shared.wasm);
        if !matches!(&*wasm, Some(Ok(()))) {
            *wasm = Some(fact.clone());
            shared.probed.notify_all();
        }
    }
    match fact {
        Err(why) if why != "WebAssembly" => page_failed(why),
        _ => {
            if let Some((held, life)) = with_page_then_release_borrow(|page| page.calls.ready()) {
                for work in held {
                    work(Ok(life));
                }
            }
        }
    }
}

pub(crate) fn page_failed(why: String) {
    tracing::error!(target: "ducktape::jsc", %why, "the views' page did not load");
    if let Some(shared) = SHARED.get() {
        let mut wasm = lock(&shared.wasm);
        if !matches!(&*wasm, Some(Ok(()))) {
            *wasm = Some(Err(why.clone()));
            shared.probed.notify_all();
        }
    }
    if let Some((flying, held)) = with_page_then_release_borrow(|page| page.calls.failed()) {
        for done in flying {
            done(Err(DEAD.into()));
        }
        for work in held {
            work(Err(why.clone()));
        }
    }
}

pub(crate) fn page_died(_: MainThreadMarker) {
    tracing::warn!(target: "ducktape::jsc", reason = "page_died", "the views' content process died");
    let flying = with_page_then_release_borrow(|page| page.calls.died());
    if let Some(shared) = SHARED.get() {
        let mut wasm = lock(&shared.wasm);
        if matches!(&*wasm, Some(Err(why)) if why != "WebAssembly") {
            *wasm = None;
        }
        drop(wasm);
        *lock(&shared.deaths) += 1;
        shared.died.notify_all();
    }
    load_page();
    for done in flying.into_iter().flatten() {
        done(Err(DEAD.into()));
    }
}

pub(crate) fn served(name: &str) -> Option<(Arc<[u8]>, &'static str)> {
    match name {
        "index.html" => return Some((Arc::from(&include_bytes!("index.html")[..]), "text/html")),
        "glue.js" => return Some((Arc::from(&include_bytes!("glue.js")[..]), "text/javascript")),
        "seat.js" => {
            let seat = &include_bytes!("../../host-web/src/seat.js")[..];
            return Some((Arc::from(seat), "text/javascript"));
        }
        _ => {}
    }
    let shared = SHARED.get()?;
    let kept = || lock(&shared.kept).get(name).and_then(Weak::upgrade);
    let found = shared.code.named(name).or_else(kept)?;
    Some((found.bytes(), "application/wasm"))
}

/// The iOS view runner (crate doc). One per process.
pub struct JscRunner {
    shared: &'static Shared,
}

impl JscRunner {
    /// The runner and its page, made on the main thread, which is the only
    /// thread that may: off it, or a second time in a process, the runner's
    /// own failure. `config.cache_dir` keeps the metered code across
    /// launches.
    pub fn new(config: RunnerConfig) -> Result<Self, Failure> {
        let Some(mtm) = MainThreadMarker::new() else {
            return Err(Failure::Runner(
                "the view runner is made on the main thread".into(),
            ));
        };
        let fresh = Shared {
            cache: config
                .cache_dir
                .map(|dir| Arc::new(CodeDir::open(dir, crate::suffix()))),
            code: Codes::default(),
            kept: Mutex::default(),
            wasm: Mutex::new(None),
            probed: Condvar::new(),
            deaths: Mutex::new(0),
            died: Condvar::new(),
        };
        if SHARED.set(fresh).is_err() {
            return Err(Failure::Runner("one view runner per process".into()));
        }
        let shared = SHARED
            .get()
            .ok_or_else(|| Failure::Runner("no runner state".into()))?;
        PAGE.with(|page| {
            *page.borrow_mut() = Some(Page {
                web: Web::new(mtm),
                calls: Calls::new(),
            });
        });
        load_page();
        Ok(Self { shared })
    }

    fn wasm(&self) -> Result<(), Failure> {
        let mut wasm = lock(&self.shared.wasm);
        if matches!(&*wasm, Some(Err(why)) if why != "WebAssembly") {
            *wasm = None;
            drop(wasm);
            run_or_post_on_main_thread(|_| load_if_failed());
            wasm = lock(&self.shared.wasm);
        }
        while wasm.is_none() {
            if MainThreadMarker::new().is_some() {
                return Err(Failure::Runner(
                    "the page has not loaded yet, and the main thread loads it".into(),
                ));
            }
            wasm = self
                .shared
                .probed
                .wait(wasm)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
        }
        match wasm.clone().unwrap_or(Ok(())) {
            Ok(()) => Ok(()),
            Err(why) if why == "WebAssembly" => Err(Failure::Unsupported("WebAssembly".into())),
            Err(why) => Err(Failure::Runner(why)),
        }
    }

    /// The content process's pid, for the simulator gate's killer.
    #[cfg(feature = "gate")]
    pub fn content_process(&self) -> Option<i32> {
        dispatch2::run_on_main(|_| {
            with_page_then_release_borrow(|page| page.web.content_process()).flatten()
        })
    }

    /// Waits until the page has died more than `seen` times; the deaths so
    /// far. For the simulator gate, which kills the page from outside.
    #[cfg(feature = "gate")]
    pub fn wait_for_death(&self, seen: u64) -> u64 {
        let mut deaths = lock(&self.shared.deaths);
        while *deaths <= seen {
            deaths = self
                .shared
                .died
                .wait(deaths)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
        }
        *deaths
    }

    /// Page deaths so far.
    #[cfg(feature = "gate")]
    pub fn deaths(&self) -> u64 {
        *lock(&self.shared.deaths)
    }

    /// Keeps the page busy until its process is killed, for the simulator
    /// gate: a call begun after this is still in flight in the page when it
    /// dies (where one the page already answered would land as answered).
    /// On the main thread, as every call is begun.
    #[cfg(feature = "gate")]
    pub fn stall(&self) {
        run_or_post_on_main_thread(|_| {
            if let Some(life) = with_page_then_release_borrow(|page| page.calls.life()) {
                call(life, "stall", 0, "-", "", Box::new(|_| {}));
            }
        });
    }
}

impl ViewRunner for JscRunner {
    fn prepare<'a>(
        &'a self,
        hash: [u8; 32],
        code: ducktape_host::contract::Code<'a>,
        view_bytes: usize,
    ) -> rt::Fut<'a, Result<Prepared, Failure>> {
        Box::pin(async move {
            self.wasm()?;
            let view_bytes = u64::try_from(view_bytes).unwrap_or(u64::MAX);
            let (hold, source) = self.shared.code.prepare(
                self.shared.cache.as_deref(),
                &hash,
                code.bytes,
                view_bytes,
            )?;
            Ok(Prepared { source, hold })
        })
    }

    fn kept(&self) -> std::collections::BTreeSet<[u8; 32]> {
        let cache = self.shared.cache.as_deref();
        cache.map(CodeDir::kept).unwrap_or_default()
    }

    fn forget(&self, codes: &std::collections::BTreeSet<[u8; 32]>) {
        if let Some(cache) = &self.shared.cache {
            cache.forget(codes);
        }
    }

    fn instantiate(&self, hash: [u8; 32], seat: SeatId, entries: Entries, land: Landing) {
        let Some(code) = self.shared.code.held(&hash) else {
            land.send(Landed::Fault(Fault::Runner(
                "the view's code is not prepared, or nothing holds it any more".into(),
            )));
            return;
        };
        let cache = self.shared.cache.clone();
        let bound = format!("{},{}", entries.init(), entries.tick());
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        run_or_post_on_main_thread(move |mtm| {
            with_page_then_release_borrow(|page| page.web.attach(mtm));
            seating(Box::new(move |ready| {
                let life = match ready {
                    Ok(life) => life,
                    Err(why) => return land.send(Landed::Fault(Fault::Runner(why))),
                };
                let name = code.name.clone();
                call(
                    life,
                    "seat",
                    id,
                    &name,
                    &bound,
                    Box::new(move |answered| {
                        let answer = match answered {
                            Ok(text) => answer::read(&text),
                            Err(why) => return land.send(Landed::Fault(Fault::Runner(why))),
                        };
                        let landed = match answer.outcome {
                            Ok(_) => Landed::Seated(Box::new(JscInstance {
                                id,
                                life,
                                hash,
                                seat,
                                land: land.clone(),
                                stats: Arc::new(Stats {
                                    fuel: AtomicU64::new(0),
                                    memory: AtomicUsize::new(answer.memory.unwrap_or(0)),
                                    stack: Mutex::new(String::new()),
                                }),
                                _code: code,
                            })),
                            Err(fault) => {
                                if matches!(&fault, Fault::Runner(words) if words.starts_with(NOT_LOADED))
                                {
                                    code.not_loaded(cache.as_deref());
                                }
                                Landed::Fault(fault)
                            }
                        };
                        land.send(landed);
                    }),
                );
            }));
        });
    }

    fn describer(
        &self,
        hash: [u8; 32],
        module: ducktape_host::contract::Code<'_>,
    ) -> rt::Fut<'static, Result<Arc<dyn Describer>, Unanswered>> {
        let shared = self.shared;
        let module: Arc<[u8]> = Arc::from(module.bytes);
        Box::pin(async move {
            let code = rt::task::blocking(move || described(shared, hash, &module)).await??;
            Ok(Arc::new(JscDescriber { code }) as Arc<dyn Describer>)
        })
    }

    fn module(
        &self,
        hash: [u8; 32],
        module: ducktape_host::contract::Code<'_>,
    ) -> rt::Fut<'static, Result<Arc<dyn KeptModule>, Unanswered>> {
        let shared = self.shared;
        let bytes: Arc<[u8]> = Arc::from(module.bytes);
        Box::pin(async move {
            let code = rt::task::blocking(move || kept(shared, hash, &bytes)).await??;
            static NEXT: AtomicU64 = AtomicU64::new(1);
            let id = NEXT.fetch_add(1, Ordering::Relaxed);
            Ok(Arc::new(JscModule { id, code }) as Arc<dyn KeptModule>)
        })
    }
}

fn described(
    shared: &'static Shared,
    hash: [u8; 32],
    module: &[u8],
) -> Result<Arc<Code>, Unanswered> {
    JscRunner { shared }.wasm()?;
    let (bytes, _) = crate::metered(None, &hash, module, crate::DESCRIBE_MEMORY)?;
    let name = format!(
        "describe-{}",
        crate::file_name(&hash, crate::DESCRIBE_MEMORY)
    );
    Ok(shared.keep(Code::new(name, hash, crate::DESCRIBE_MEMORY, bytes)))
}

struct JscDescriber {
    code: Arc<Code>,
}

impl Describer for JscDescriber {
    fn describe(
        &self,
        op: Vec<u8>,
    ) -> rt::Fut<'static, Result<view_wire::methods::Description, Unanswered>> {
        let code = self.code.clone();
        Box::pin(async move {
            let answers = &describe::ANSWERS;
            let exports: Vec<&str> = answers.iter().map(|(name, _)| *name).collect();
            let op = base64::engine::general_purpose::STANDARD.encode(&op);
            let arg = format!("{}:{op}", exports.join(","));
            let mut answered = ask(&code, &arg).await;
            if matches!(&answered, Err(why) if why == DEAD) {
                answered = ask(&code, &arg).await;
            }
            let bytes = answer::read(&answered.map_err(Unanswered::Runner)?).outcome?;
            let read = bytes.split_first().and_then(|(told_by, description)| {
                let (_, read) = answers.get(usize::from(*told_by))?;
                read(description)
            });
            read.ok_or(Unanswered::Module)
        })
    }
}

async fn ask(code: &Arc<Code>, arg: &str) -> Answered {
    asked("describe", 0, code.name.clone(), arg.to_owned()).await
}

async fn asked(op: &'static str, id: u64, name: String, arg: String) -> Answered {
    let (send, answered) = futures::channel::oneshot::channel();
    run_or_post_on_main_thread(move |_| {
        seating(Box::new(move |ready| match ready {
            Ok(life) => call(
                life,
                op,
                id,
                &name,
                &arg,
                Box::new(move |answered| {
                    let _sent = send.send(answered);
                }),
            ),
            Err(why) => {
                let _sent = send.send(Err(why));
            }
        }));
    });
    answered
        .await
        .unwrap_or_else(|_| Err("the page did not answer".into()))
}

fn kept(shared: &'static Shared, hash: [u8; 32], module: &[u8]) -> Result<Arc<Code>, Unanswered> {
    JscRunner { shared }.wasm()?;
    view_meter::accepts(module).map_err(|_| Unanswered::Module)?;
    let hex: String = hash.iter().map(|byte| format!("{byte:02x}")).collect();
    Ok(shared.keep(Code::new(
        format!("kept-{hex}.wasm"),
        hash,
        0,
        module.to_vec(),
    )))
}

/// A module the page keeps one instance of by id (glue.js `run`), made at its first call and after one that failed.
struct JscModule {
    id: u64,
    code: Arc<Code>,
}

impl KeptModule for JscModule {
    fn call(
        &self,
        export: &'static str,
        input: Vec<u8>,
    ) -> rt::Fut<'static, Result<Vec<u8>, Unanswered>> {
        let (id, name) = (self.id, self.code.name.clone());
        Box::pin(async move {
            let input = base64::engine::general_purpose::STANDARD.encode(&input);
            let answered = asked("run", id, name, format!("{export}:{input}")).await;
            let answer = answer::read(&answered.map_err(Unanswered::Runner)?);
            Ok(answer.outcome?)
        })
    }
}

impl Drop for JscModule {
    fn drop(&mut self) {
        let id = self.id;
        dispatch2::DispatchQueue::main().exec_async(move || {
            let life = with_page_then_release_borrow(|page| page.calls.life());
            if let Some(life) = life {
                call(life, "unkeep", id, "", "", Box::new(|_| {}));
            }
        });
    }
}

struct Stats {
    fuel: AtomicU64,
    memory: AtomicUsize,
    stack: Mutex<String>,
}

struct JscInstance {
    id: u64,
    life: u64,
    hash: [u8; 32],
    seat: SeatId,
    land: Landing,
    stats: Arc<Stats>,
    _code: Arc<Code>,
}

impl JscInstance {
    fn begin(&self, export: Export, arg: Vec<u8>) {
        let (life, id, land, stats) = (self.life, self.id, self.land.clone(), self.stats.clone());
        let arg = base64::engine::general_purpose::STANDARD.encode(arg);
        run_or_post_on_main_thread(move |_| {
            call_view(
                life,
                export.op(),
                id,
                &arg,
                land.clone(),
                Box::new(move |answered| {
                    let landed = match answered {
                        Ok(text) => {
                            let answer = answer::read(&text);
                            stats.fuel.store(answer.fuel_used, Ordering::Relaxed);
                            if let Some(memory) = answer.memory {
                                stats.memory.store(memory, Ordering::Relaxed);
                            }
                            if let Err(Fault::Trap(words) | Fault::Panicked(words)) =
                                &answer.outcome
                            {
                                *lock(&stats.stack) = words.clone();
                            }
                            export.landed(answer.outcome)
                        }
                        Err(why) => {
                            stats.fuel.store(0, Ordering::Relaxed);
                            Landed::Fault(Fault::Runner(why))
                        }
                    };
                    land.send(landed);
                }),
            );
        });
    }
}

impl ViewInstance for JscInstance {
    fn debug_dump(&self) -> String {
        format!(
            "Runner: JavaScriptCore\nMemory bytes: {}\nFuel used: {}\nStack:\n{}",
            self.memory_bytes(),
            self.fuel_used(),
            lock(&self.stats.stack),
        )
    }

    fn code_hash(&self) -> [u8; 32] {
        self.hash
    }

    fn begin_init(&mut self) {
        self.begin(Export::Init, Vec::new());
    }

    fn begin_tick(&mut self, events: Vec<u8>) {
        self.begin(Export::Tick, events);
    }

    fn begin_snapshot(&mut self) {
        self.begin(Export::Snapshot, Vec::new());
    }

    fn begin_restore(&mut self, snapshot: Vec<u8>) {
        self.begin(Export::Restore, snapshot);
    }

    fn fuel_used(&self) -> u64 {
        self.stats.fuel.load(Ordering::Relaxed)
    }

    fn memory_bytes(&self) -> usize {
        self.stats.memory.load(Ordering::Relaxed)
    }

    fn stop(&mut self) {
        let (life, id) = (self.life, self.id);
        run_or_post_on_main_thread(move |_| call(life, "stop", id, "-", "", Box::new(|_| {})));
    }
}

impl Drop for JscInstance {
    fn drop(&mut self) {
        let (life, id) = (self.life, self.id);
        tracing::debug!(target: "ducktape::jsc", program = self.seat.0, instance = self.seat.1, id, "view_dropped");
        dispatch2::DispatchQueue::main().exec_async(move || {
            call(life, "drop", id, "-", "", Box::new(|_| {}));
        });
    }
}
