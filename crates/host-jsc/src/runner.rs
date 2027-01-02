//! The runner and its instances (iOS). The pages, and everything that
//! touches them, live on the main thread ([`PAGES`]); what the loader thread
//! and the kernel's pool reach (the prepared code, the page's one fact) is
//! behind locks ([`SHARED`]). One runner per process, and one page the views
//! run in: another stands beside it only until one of the two says that it is
//! there (`calls.rs`).
//!
//! Threads: `prepare` meters on the loader thread and never touches the
//! page; `instantiate` and every `begin_*` post to the main thread (the
//! seat's thread, where they already are: the post is then the call
//! itself); a describe posts too, and its future awaits the answer. Every
//! completion runs on the main thread and lands on the seat's `Landing`.
//! A drop posts the page's part of it and never waits (contract
//! `ViewInstance`: a drop may happen under a lock the main thread waits on).

use crate::answer::{self, Export};
use crate::calls::{Answered, Begun, Calls, DEAD, Left, Look, Seating};
use crate::code::{Code, Codes};
use crate::ffi::Web;
use crate::lock;
use base64::Engine as _;
use ducktape_host::contract::trace::Trace;
use ducktape_host::contract::{
    CodeDir, Describer, Entries, Failure, Fault, Here, KeptModule, Landed, Landing, Preparation,
    Prepared, RunnerConfig, SLICE, SeatId, Unanswered, ViewInstance, ViewRunner,
};
use objc2::MainThreadMarker;
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock, Weak};

type Done = Box<dyn FnOnce(Answered)>;
type Work = Box<dyn FnOnce(Result<u64, String>)>;

struct Pages {
    calls: Calls<Done, Work>,
    /// The page of each life `calls` names.
    webs: HashMap<u64, Web>,
}

thread_local! {
    static PAGES: RefCell<Option<Pages>> = const { RefCell::new(None) };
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

fn with_pages_then_release_borrow<T>(work: impl FnOnce(&mut Pages) -> T) -> Option<T> {
    PAGES.with(|pages| pages.borrow_mut().as_mut().map(work))
}

/// A page for each life the book names and has none, and no other. One let go of goes on the main queue's next turn:
/// WebKit may be calling out of it now.
fn pages_follow_the_book(mtm: MainThreadMarker) {
    let Some((missing, gone)) = with_pages_then_release_borrow(|pages| {
        let lives: Vec<u64> = pages.calls.lives().collect();
        let had: Vec<u64> = pages.webs.keys().copied().collect();
        let let_go = had.iter().filter(|life| !lives.contains(life));
        let gone: Vec<Web> = let_go.filter_map(|life| pages.webs.remove(life)).collect();
        let missing: Vec<u64> = (lives.into_iter())
            .filter(|life| !had.contains(life))
            .collect();
        (missing, gone)
    }) else {
        return;
    };
    for life in missing {
        let web = Web::new(mtm, life);
        web.attach(mtm);
        with_pages_then_release_borrow(|pages| pages.webs.insert(life, web.clone()));
        web.load();
    }
    if !gone.is_empty() {
        let gone = dispatch2::MainThreadBound::new(gone, mtm);
        dispatch2::DispatchQueue::main().exec_async(move || {
            if let Some(mtm) = MainThreadMarker::new() {
                gone.into_inner(mtm).into_iter().for_each(Web::let_go);
            }
        });
    }
}

const NOT_LOADED: &str = "the view's code did not load";

impl Drop for Code {
    fn drop(&mut self) {
        let name = std::mem::take(&mut self.name);
        dispatch2::DispatchQueue::main().exec_async(move || {
            let life = with_pages_then_release_borrow(|pages| pages.calls.life());
            if let Some(life) = life {
                call(life, "forget", 0, &name, "", Box::new(|_| {}));
            }
        });
    }
}

fn call(life: u64, op: &str, id: u64, name: &str, arg: &str, done: Done) {
    let text = format!("{op} {id} {name} {arg}");
    let sent = with_pages_then_release_borrow(|pages| match pages.calls.begin(life, done) {
        Begun::Send(token) => {
            if let Some(web) = pages.webs.get(&life) {
                web.call(&text, move |answered| answer_call(token, answered));
            }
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
        if let Some(slices) = answered.as_deref().ok().and_then(answer::working) {
            land.past(slices);
            return call_view(life, "answer", id, "", land, done);
        }
        done(answered);
    };
    call(life, op, id, "-", arg, Box::new(answered));
}

fn answer_call(token: u64, answered: Answered) {
    once_pages_are_free(move |_| {
        if let Some(Some(done)) =
            with_pages_then_release_borrow(|pages| pages.calls.answered(token))
        {
            done(answered);
        }
    });
}

/// `work` now, or on the main queue's next turn when WebKit calls out of what this file asks of it.
fn once_pages_are_free(work: impl FnOnce(MainThreadMarker) + 'static) {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    if PAGES.with(|pages| pages.try_borrow_mut().is_ok()) {
        return work(mtm);
    }
    let work = dispatch2::MainThreadBound::new(work, mtm);
    dispatch2::DispatchQueue::main().exec_async(move || {
        if let Some(mtm) = MainThreadMarker::new() {
            once_pages_are_free(work.into_inner(mtm));
        }
    });
}

fn seating(work: Work) {
    let decided = with_pages_then_release_borrow(|pages| pages.calls.when_ready(work));
    match decided {
        Some(Seating::Run(work, life)) => work(Ok(life)),
        Some(Seating::Load) => run_or_post_on_main_thread(pages_follow_the_book),
        Some(Seating::Held) | None => {}
    }
}

fn load_if_failed(mtm: MainThreadMarker) {
    if with_pages_then_release_borrow(|pages| pages.calls.loads_again()) == Some(true) {
        pages_follow_the_book(mtm);
    }
}

fn look(mtm: MainThreadMarker, here: Here) {
    match with_pages_then_release_borrow(|pages| pages.calls.look(here)).flatten() {
        Some(Look::Ask(life)) => {
            with_pages_then_release_borrow(|pages| {
                if let Some(web) = pages.webs.get(&life) {
                    web.call("there 0 - -", move |_| is_there(life));
                }
            });
        }
        Some(Look::Beside) => {
            tracing::warn!(target: "ducktape::jsc", reason = "page_silent", "the views' page has not answered since the last look: a page is begun beside it");
            pages_follow_the_book(mtm);
        }
        Some(Look::Anew) => pages_follow_the_book(mtm),
        None => {}
    }
}

fn is_there(life: u64) {
    once_pages_are_free(move |mtm| {
        with_pages_then_release_borrow(|pages| pages.calls.is_there(life));
        pages_follow_the_book(mtm);
    });
}

pub(crate) fn page_loaded(life: u64) {
    once_pages_are_free(move |_| {
        with_pages_then_release_borrow(|pages| {
            if let Some(web) = pages.webs.get(&life) {
                web.call(
                    &format!("boot 0 {SLICE} {}", crate::DESCRIBE_FUEL),
                    move |answered| once_pages_are_free(move |mtm| booted(mtm, life, answered)),
                );
            }
        });
    });
}

fn booted(mtm: MainThreadMarker, life: u64, answered: Answered) {
    let is_known =
        with_pages_then_release_borrow(|pages| pages.calls.lives().any(|known| known == life));
    if is_known != Some(true) {
        return;
    }
    let fact = match answered.map(|text| answer::read(&text).outcome) {
        Ok(Ok(bytes)) if bytes == b"object" => Ok(()),
        Ok(Ok(_)) => Err("WebAssembly".to_owned()),
        Ok(Err(fault)) => Err(fault.to_string()),
        Err(why) => Err(why),
    };
    match &fact {
        Err(why) if why != "WebAssembly" => return page_failed(life, why.clone()),
        _ => found_wasm(fact),
    }
    let was = with_pages_then_release_borrow(|pages| pages.calls.life());
    let left = with_pages_then_release_borrow(|pages| pages.calls.ready(life)).flatten();
    if was != Some(life) {
        tracing::warn!(target: "ducktape::jsc", reason = "page_silent", "the page begun beside the views' answered first: the views go on in it");
        a_page_ended();
    }
    pages_follow_the_book(mtm);
    if let Some(Left { dead, held }) = left {
        for done in dead {
            done(Err(DEAD.into()));
        }
        for work in held {
            work(Ok(life));
        }
    }
}

fn found_wasm(fact: Result<(), String>) {
    if let Some(shared) = SHARED.get() {
        let mut wasm = lock(&shared.wasm);
        if !matches!(&*wasm, Some(Ok(()))) {
            *wasm = Some(fact);
            shared.probed.notify_all();
        }
    }
}

fn a_page_ended() {
    if let Some(shared) = SHARED.get() {
        *lock(&shared.deaths) += 1;
        shared.died.notify_all();
    }
}

pub(crate) fn page_failed(life: u64, why: String) {
    once_pages_are_free(move |mtm| {
        tracing::error!(target: "ducktape::jsc", %why, "a page for the views did not load");
        let left = with_pages_then_release_borrow(|pages| pages.calls.failed(life)).flatten();
        pages_follow_the_book(mtm);
        let Some(Left { dead, held }) = left else {
            return;
        };
        found_wasm(Err(why.clone()));
        for done in dead {
            done(Err(DEAD.into()));
        }
        for work in held {
            work(Err(why.clone()));
        }
    });
}

pub(crate) fn page_died(life: u64) {
    once_pages_are_free(move |mtm| {
        tracing::warn!(target: "ducktape::jsc", reason = "page_died", "the views' content process died");
        let dead = with_pages_then_release_borrow(|pages| pages.calls.died(life)).flatten();
        pages_follow_the_book(mtm);
        let Some(dead) = dead else {
            return;
        };
        if let Some(shared) = SHARED.get() {
            let mut wasm = lock(&shared.wasm);
            if matches!(&*wasm, Some(Err(why)) if why != "WebAssembly") {
                *wasm = None;
            }
        }
        a_page_ended();
        for done in dead {
            done(Err(DEAD.into()));
        }
    });
}

pub(crate) fn served(name: &str) -> Option<(Arc<[u8]>, &'static str)> {
    match name {
        "index.html" => return Some((Arc::from(&include_bytes!("index.html")[..]), "text/html")),
        "glue.js" => return Some((Arc::from(&include_bytes!("glue.js")[..]), "text/javascript")),
        "seat.js" => {
            let seat = &include_bytes!("../../host-web/src/seat.js")[..];
            return Some((Arc::from(seat), "text/javascript"));
        }
        "kept.js" => {
            let kept = &include_bytes!("../../host-web/src/kept.js")[..];
            return Some((Arc::from(kept), "text/javascript"));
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
        PAGES.with(|pages| {
            *pages.borrow_mut() = Some(Pages {
                calls: Calls::new(),
                webs: HashMap::new(),
            });
        });
        pages_follow_the_book(mtm);
        Ok(Self { shared })
    }

    fn wasm(&self) -> Result<(), Failure> {
        let mut wasm = lock(&self.shared.wasm);
        if matches!(&*wasm, Some(Err(why)) if why != "WebAssembly") {
            *wasm = None;
            drop(wasm);
            run_or_post_on_main_thread(load_if_failed);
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
            with_pages_then_release_borrow(|pages| {
                let web = pages.webs.get(&pages.calls.life())?;
                web.content_process()
            })
            .flatten()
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

    /// Keeps the page busy for good, for the simulator gate: it says nothing
    /// any more, and a call begun after this is still in flight in it when it
    /// is dead (where one the page already answered would land as answered).
    /// On the main thread, as every call is begun.
    #[cfg(feature = "gate")]
    pub fn stall(&self) {
        run_or_post_on_main_thread(|_| {
            if let Some(life) = with_pages_then_release_borrow(|pages| pages.calls.life()) {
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
        _preparation: Preparation,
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

    fn person_is_here(&self, here: Here) {
        run_or_post_on_main_thread(move |mtm| look(mtm, here));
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
            with_pages_then_release_borrow(|pages| {
                for web in pages.webs.values() {
                    web.attach(mtm);
                }
            });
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
                                    stack: Mutex::default(),
                                    trace: Mutex::default(),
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
    fn describe(&self, op: Vec<u8>) -> rt::Fut<'static, Result<describe::Said, Unanswered>> {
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
            let read = bytes.split_first().and_then(|(told_by, said)| {
                let (_, read) = answers.get(usize::from(*told_by))?;
                read(said)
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
            let life = with_pages_then_release_borrow(|pages| pages.calls.life());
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
    trace: Mutex<Option<Trace>>,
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
                            if let Err(fault) = &answer.outcome {
                                *lock(&stats.trace) = Some(Trace::of_metered(fault));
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
    fn trace(&self) -> Option<Trace> {
        lock(&self.stats.trace).clone()
    }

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
