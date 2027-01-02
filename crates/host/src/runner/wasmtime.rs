//! The wasmtime [`ViewRunner`]: the desktop's. It compiles a
//! view's code with Cranelift (`prepare`), once `view_meter::accepts` takes it
//! (the rule the iOS runner applies too, so a view runs on every platform or on
//! none), finds the compiled module by the code's sha256 while anything holds it, and runs
//! each instance's calls on the thread that begins them (`new`: each answer
//! lands on the seat's [`Landing`] before `begin_*` returns) or on a thread
//! of the instance's own (`with_view_threads`). A call runs until it returns or traps,
//! or until it has gone on for a whole slice of fuel after a stop ([`until_stopped`]);
//! `ViewLimits` bounds memory and tables at the `memory.view_bytes`
//! setting `prepare` was given; a grow past it traps as [`Fault::Memory`].
//!
//! One code is compiled once however many ask for it at once: the first to ask
//! begins it ([`Compiler::made`]) and the rest wait for what it comes to. One code
//! is compiled at a time, since one compile already runs on every core and each one
//! beside it adds its whole peak, up to a gigabyte. Neither wait holds a thread.
//!
//! Compiled code is kept across launches as one file per code
//! ([`code_file`]), mapped as it is (`Module::deserialize_file`): clean
//! pages the OS shares and drops. Where the OS will not map a file as code
//! (a hardened runtime), the file is read into memory instead.
//!
//! No code carries native unwind info. A process keeps that of every loaded
//! function in one table under one lock, and letting a module go searches the
//! whole table once for each of its functions, which held a pane's lock for
//! 108 seconds. Traps and panics do not read it, and a native backtrace stops
//! at a view's frame. Core's engines do the same.
//!
//! The wasm side of a view is here and nowhere else in the host: its store,
//! the panic hook it imports (`ducktape_view.panicked`) and the exports
//! the bytes cross through (`wire::abi`), entered by the seat's [`Entries`].

use crate::contract::trace::{self, Step, Trace};
use crate::contract::{
    Code, CodeDir, CodeSource, Describer, Entries, Failure, Fault, FrameBytes, Landed, Landing,
    Preparation, Prepared, RunnerConfig, SeatId, Unanswered, ViewInstance, ViewRunner,
};
use futures::future::{Shared, WeakShared};
use futures::{FutureExt as _, StreamExt as _};
use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap};
use std::ffi::OsString;
use std::io::{Read, Seek};
use std::path::{Path, PathBuf};
use std::process::{Output, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::task::{Context, Poll, Waker};
use tokio::io::AsyncReadExt as _;
use tokio::process::{Child, Command};
use view_wire as wire;
use wasmtime::{Caller, Config, Engine, Linker, Memory, Module, OptLevel, Store, TypedFunc};

/// The one engine, the compiled code kept across launches, and the code it
/// compiled.
pub struct WasmtimeRunner {
    compiler: Arc<Compiler>,
    /// Compiled view code by the sha256 of its bytes, with the
    /// `view_bytes` it was last prepared for, while anything holds it
    /// (`Prepared::hold`, a running instance): code nothing holds is freed,
    /// and mapped again (from its file) when it is prepared again.
    code: Mutex<HashMap<[u8; 32], Compiled>>,
    /// Describe modules by the sha256 of their bytes, as long as their describers are held.
    described: Arc<Described>,
    calls: Calls,
}

/// Where an instance's calls run.
#[derive(Clone, Copy)]
enum Calls {
    /// On the thread that begins each call, which the answer lands on before `begin_*` returns.
    InPlace,
    /// On a thread of the instance's own, which lands each answer.
    OnViewThreads,
}

#[cfg(test)]
mod priority_tests;
mod schedule;
use schedule::{Claim, Job, Queue, Turn};

type Described = Mutex<HashMap<[u8; 32], Weak<Module>>>;

struct Compiler {
    engine: Engine,
    dir: Option<CodeDir>,
    settings: u64,
    apart: Option<(PathBuf, [OsString; 2])>,
    making: Mutex<HashMap<[u8; 32], Request>>,
    queue: Arc<Queue>,
}

type Made = Result<(Arc<Module>, CodeSource), Failure>;
type Making = rt::Fut<'static, Made>;

struct Request {
    made: WeakShared<Making>,
    job: Arc<Job>,
}

enum Attempt<T> {
    Yielded,
    Finished(T),
}

fn lost(lost: rt::task::Lost) -> Failure {
    Failure::Runner(lost.to_string())
}

/// The argument that runs this binary as a compile child
/// ([`compile_child`]), followed by `<cache dir> <file> <offset> <len>
/// <sha256>`: the code is the file's `len` bytes from `offset` on, as the
/// parent checked them (their hex sha256).
pub const COMPILE_APART: &str = "--compile-view";

const CODE_FILE: &str = ".cwasm";

/// Compiled code, as long as something holds it, and the `view_bytes` it
/// was last prepared for.
type Compiled = (Weak<Module>, usize);

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The engine every compile and every load runs on: Cranelift at `Speed`,
/// fuel on. A parent and its compile child build it alike, so the file one
/// writes is the file the other maps.
fn engine() -> Engine {
    let mut wasm = Config::new();
    wasm.cranelift_opt_level(OptLevel::Speed);
    wasm.consume_fuel(true);
    wasm.native_unwind_info(false);
    Engine::new(&wasm).expect("wasmtime engine")
}

/// `engine`'s settings as one number: wasmtime's own account of what a
/// compiled module must match (its version, the target, every compile
/// setting).
fn settings(engine: &Engine) -> u64 {
    use std::hash::{Hash as _, Hasher as _};
    // fixed keys: the same number in a parent and its child
    let mut hasher = std::hash::DefaultHasher::new();
    engine.precompile_compatibility_hash().hash(&mut hasher);
    hasher.finish()
}

/// Where `dir` keeps the code compiled out of the bytes hashed `hash` by an
/// engine with `settings`: named by both, so code another wasmtime or
/// other settings compiled is never looked for.
fn code_file(dir: &Path, hash: &[u8; 32], settings: u64) -> PathBuf {
    let hash = noded_client::hex::hex_encode(hash);
    dir.join(format!("{hash}{}", suffix(settings)))
}

fn suffix(settings: u64) -> String {
    format!("-{settings:016x}{CODE_FILE}")
}

fn mapped(engine: &Engine, file: &Path) -> Option<Module> {
    mapped_else_read(engine, file, |engine, file| {
        // SAFETY: wasmtime checks the file's header (its version, the target,
        // every compile setting) and refuses a mismatch, but trusts the code in
        // it: whoever writes the file runs code here. It is ours: only this
        // binary writes it ([`keep`]), under the cache dir this user's shell
        // gave, named by the code and the settings ([`code_file`]), whole and
        // renamed into place, never written in place again, so no mapping
        // changes under a module (code let go is unlinked, which leaves a
        // mapping whole).
        unsafe { Module::deserialize_file(engine, file) }
    })
}

fn mapped_else_read(
    engine: &Engine,
    file: &Path,
    map: impl FnOnce(&Engine, &Path) -> wasmtime::Result<Module>,
) -> Option<Module> {
    let module = match map(engine, file) {
        Ok(module) => module,
        Err(_) if !file.exists() => return None,
        Err(_) => match read_into_memory(engine, file) {
            Ok(module) => module,
            Err(error) => {
                tracing::warn!(
                    reason = "view_code_refused",
                    file = %file.display(),
                    error = %first_line(&error),
                );
                return None;
            }
        },
    };
    Some(module)
}

fn read_into_memory(engine: &Engine, file: &Path) -> wasmtime::Result<Module> {
    let compiled = std::fs::read(file)?;
    // SAFETY: the same file `mapped` trusts, read where the OS will not map a file as code
    unsafe { Module::deserialize(engine, &compiled) }
}

fn keep(file: &Path, compiled: &[u8]) {
    if let Err(error) = CodeDir::write(file, compiled) {
        tracing::warn!(reason = "view_code_unkept", file = %file.display(), %error);
    }
}

/// `code` compiled by `engine` and kept at `file` ([`keep`]).
fn compile_to(engine: &Engine, code: &[u8], file: &Path) -> wasmtime::Result<Vec<u8>> {
    let compiled = engine.precompile_module(code)?;
    keep(file, &compiled);
    Ok(compiled)
}

impl WasmtimeRunner {
    pub fn new(config: RunnerConfig) -> Self {
        Self::running_calls(config, Calls::InPlace)
    }

    pub fn with_view_threads(config: RunnerConfig) -> Self {
        Self::running_calls(config, Calls::OnViewThreads)
    }

    /// The [`engine`], compiled code kept under `config.cache_dir` when
    /// there is one.
    fn running_calls(config: RunnerConfig, calls: Calls) -> Self {
        let engine = engine();
        let apart = match (&config.cache_dir, config.compile_apart) {
            (Some(dir), Some(exe)) => Some((exe, [COMPILE_APART.into(), dir.into()])),
            _ => None,
        };
        let settings = settings(&engine);
        let dir = (config.cache_dir).map(|dir| CodeDir::open(dir, suffix(settings)));
        Self {
            compiler: Arc::new(Compiler {
                engine,
                dir,
                settings,
                apart,
                making: Mutex::default(),
                queue: Arc::default(),
            }),
            code: Mutex::default(),
            described: Arc::default(),
            calls,
        }
    }
}

impl Compiler {
    fn pending(&self, hash: &[u8; 32]) -> Option<Shared<Making>> {
        lock(&self.making).get(hash)?.made.upgrade()
    }

    fn made(
        self: &Arc<Self>,
        hash: [u8; 32],
        source: Source,
        preparation: Preparation,
    ) -> rt::Fut<'static, Made> {
        let (made, job, joined) = self.making(hash, source);
        let claim = Claim::new(
            self.queue.clone(),
            job,
            matches!(preparation, Preparation::Needed),
        );
        Box::pin(async move {
            let (module, source) = match preparation {
                Preparation::Following(mut needed) => {
                    let mut claim = claim;
                    let mut made = std::pin::pin!(made);
                    loop {
                        tokio::select! {
                            biased;
                            next = needed.next() => {
                                let Some(next) = next else {
                                    claim.set(false);
                                    break made.await;
                                };
                                claim.set(next);
                            }
                            done = &mut made => break done,
                        }
                    }
                }
                Preparation::Needed | Preparation::Ahead => {
                    let _claim = claim;
                    made.await
                }
            }?;
            match joined {
                true => Ok((module, CodeSource::Memory)),
                false => Ok((module, source)),
            }
        })
    }

    fn making(
        self: &Arc<Self>,
        hash: [u8; 32],
        source: Source,
    ) -> (Shared<Making>, Arc<Job>, bool) {
        let mut making = lock(&self.making);
        let existing = making.get(&hash).and_then(|request| {
            request
                .made
                .upgrade()
                .map(|made| (made, request.job.clone(), true))
        });
        if let Some(existing) = existing {
            return existing;
        }
        making.retain(|_, request| request.made.upgrade().is_some());
        let job = Arc::new(Job::default());
        let make = self.clone().make(hash, Arc::new(source), job.clone());
        let made = (Box::pin(make) as Making).shared();
        making.insert(
            hash,
            Request {
                made: made.downgrade().expect("an unpolled compile"),
                job: job.clone(),
            },
        );
        (made, job, false)
    }

    async fn make(self: Arc<Self>, hash: [u8; 32], source: Arc<Source>, job: Arc<Job>) -> Made {
        if let Some(module) = self.read_kept(hash).await? {
            return Ok((Arc::new(module), CodeSource::Disk));
        }
        loop {
            let turn = self.queue.turn(&job).await;
            let attempt = self.clone().attempt(hash, source.clone(), job.clone());
            match self
                .start_attempt(&hash, turn, attempt)
                .await
                .map_err(|_| lost(rt::task::Lost))??
            {
                Attempt::Yielded => continue,
                Attempt::Finished((module, from)) => return Ok((Arc::new(module), from)),
            }
        }
    }

    fn start_attempt<T: Send + 'static>(
        &self,
        hash: &[u8; 32],
        turn: Turn,
        attempt: impl std::future::Future<Output = T> + Send + 'static,
    ) -> tokio::sync::oneshot::Receiver<T> {
        // An attempt owns its place in the registry as well as the slot.
        // While it runs, a new asker for this hash joins its result even
        // if every previous asker left. It cannot restart its own compile.
        let pending = self
            .pending(hash)
            .expect("the preparation taking this turn");
        let (tell, told) = tokio::sync::oneshot::channel();
        rt::task::spawn(async move {
            let ready = attempt.await;
            drop((turn, pending));
            let _ = tell.send(ready);
        });
        told
    }

    async fn read_kept(self: &Arc<Self>, hash: [u8; 32]) -> Result<Option<Module>, Failure> {
        let compiler = self.clone();
        rt::task::blocking(move || compiler.kept(&hash))
            .await
            .map_err(lost)
    }

    fn kept(&self, hash: &[u8; 32]) -> Option<Module> {
        let dir = self.dir.as_ref()?;
        mapped(&self.engine, &code_file(dir.path(), hash, self.settings))
    }

    fn compile_command(&self, hash: &[u8; 32], source: &Source) -> Option<Command> {
        let (exe, args) = self.apart.as_ref()?;
        let Source::File {
            path, offset, len, ..
        } = source
        else {
            return None;
        };
        let mut command = Command::new(exe);
        command
            .args(args)
            .arg(path)
            .args([
                &offset.to_string(),
                &len.to_string(),
                &noded_client::hex::hex_encode(hash),
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        Some(command)
    }

    async fn compile_apart(
        &self,
        hash: [u8; 32],
        mut command: Command,
        job: &Job,
    ) -> Result<Attempt<Option<CodeSource>>, Failure> {
        let name = noded_client::hex::hex_encode(&hash);
        let mut child = match command.spawn() {
            Ok(child) => child,
            Err(error) => {
                tracing::warn!(reason = "compile_apart_unavailable", hash = %name, %error);
                return Ok(Attempt::Finished(None));
            }
        };
        self.child_result(hash, &mut child, job).await
    }

    async fn child_result(
        &self,
        hash: [u8; 32],
        child: &mut Child,
        job: &Job,
    ) -> Result<Attempt<Option<CodeSource>>, Failure> {
        let name = noded_client::hex::hex_encode(&hash);
        let pid = child.id();
        let ran = tokio::select! {
            biased;
            ran = output(child) => ran,
            () = self.queue.requested(job) => {
                if let Err(error) = child.start_kill() {
                    tracing::warn!(reason = "compile_apart_stop_failed", hash = %name, %error);
                }
                child.wait().await.map_err(|error| Failure::Runner(error.to_string()))?;
                if let (Some(dir), Some(pid)) = (&self.dir, pid) {
                    let file = code_file(dir.path(), &hash, self.settings);
                    rt::task::blocking(move || CodeDir::discard_first_write(&file, pid)).await.map_err(lost)?;
                }
                tracing::debug!(reason = "compile_apart_yielded", hash = %name);
                return Ok(Attempt::Yielded);
            }
        };
        let from = match ran {
            Ok(output) if output.status.success() => match &output.stdout[..] {
                b"disk" => Some(CodeSource::Disk),
                _ => Some(CodeSource::Cold),
            },
            Ok(output) if output.status.code() == Some(1) => None,
            Ok(output) => {
                tracing::warn!(
                    reason = "compile_apart_failed",
                    hash = %name,
                    status = %output.status,
                    error = %String::from_utf8_lossy(&output.stderr).trim(),
                );
                None
            }
            Err(error) => {
                child
                    .wait()
                    .await
                    .map_err(|error| Failure::Runner(error.to_string()))?;
                tracing::warn!(reason = "compile_apart_unavailable", hash = %name, %error);
                None
            }
        };
        Ok(Attempt::Finished(from))
    }

    async fn attempt(
        self: Arc<Self>,
        hash: [u8; 32],
        source: Arc<Source>,
        job: Arc<Job>,
    ) -> Result<Attempt<(Module, CodeSource)>, Failure> {
        if let Some(module) = self.read_kept(hash).await? {
            return Ok(Attempt::Finished((module, CodeSource::Disk)));
        }
        if self.queue.should_yield(&job) {
            return Ok(Attempt::Yielded);
        }
        if let Some(command) = self.compile_command(&hash, &source) {
            match self.compile_apart(hash, command, &job).await? {
                Attempt::Yielded => return Ok(Attempt::Yielded),
                Attempt::Finished(Some(from)) => {
                    if let Some(module) = self.read_kept(hash).await? {
                        return Ok(Attempt::Finished((module, from)));
                    }
                    tracing::warn!(
                        reason = "compile_apart_missed",
                        hash = %noded_client::hex::hex_encode(&hash),
                    );
                }
                Attempt::Finished(None) => {}
            }
        }
        if self.queue.should_yield(&job) {
            return Ok(Attempt::Yielded);
        }
        let built = rt::task::blocking(move || self.compile_here(hash, &source))
            .await
            .map_err(lost)??;
        Ok(Attempt::Finished(built))
    }

    fn compile_here(
        &self,
        hash: [u8; 32],
        source: &Source,
    ) -> Result<(Module, CodeSource), Failure> {
        let failed = |error: wasmtime::Error| Failure::Runner(error.to_string());
        let Some(dir) = &self.dir else {
            let module = Module::new(&self.engine, source.bytes(&hash)?).map_err(failed)?;
            return Ok((module, CodeSource::Cold));
        };
        let file = code_file(dir.path(), &hash, self.settings);
        let compiled = compile_to(&self.engine, &source.bytes(&hash)?, &file).map_err(failed)?;
        let module = match mapped(&self.engine, &file) {
            Some(module) => module,
            // SAFETY: what this engine compiled just now
            None => unsafe { Module::deserialize(&self.engine, &compiled) }.map_err(failed)?,
        };
        Ok((module, CodeSource::Cold))
    }
}

async fn output(child: &mut Child) -> std::io::Result<Output> {
    async fn read(pipe: Option<impl tokio::io::AsyncRead + Unpin>) -> std::io::Result<Vec<u8>> {
        let mut bytes = Vec::new();
        if let Some(mut pipe) = pipe {
            pipe.read_to_end(&mut bytes).await?;
        }
        Ok(bytes)
    }
    let (stdout, stderr) = (child.stdout.take(), child.stderr.take());
    let (status, stdout, stderr) = tokio::join!(child.wait(), read(stdout), read(stderr));
    Ok(Output {
        status: status?,
        stdout: stdout?,
        stderr: stderr?,
    })
}

impl WasmtimeRunner {
    /// The engine, for the tests that build a module by hand.
    #[cfg(any(test, feature = "test-support"))]
    pub fn engine(&self) -> &Engine {
        &self.compiler.engine
    }

    #[cfg(test)]
    pub(crate) async fn another_compiles(&self) -> Turn {
        self.compiler.queue.turn(&Arc::new(Job::default())).await
    }
}

impl Running {
    fn instantiate(
        module: Arc<Module>,
        view_bytes: usize,
        entries: Entries,
        land: &Landing,
    ) -> Result<Self, Fault> {
        let mut store = Store::new(
            module.engine(),
            HostState {
                limits: ViewLimits::new(view_bytes),
                panic: None,
            },
        );
        store.limiter(|state| &mut state.limits);
        // A view's one import is the panic hook's (`wire::abi`); anything
        // else the module asks for traps if it is ever called.
        let mut linker = Linker::<HostState>::new(module.engine());
        linker
            .func_wrap(
                wire::abi::IMPORT_MODULE,
                "panicked",
                |mut caller: Caller<'_, HostState>, ptr: u32, len: u32| {
                    let message = caller
                        .get_export("memory")
                        .and_then(|export| export.into_memory())
                        .and_then(|memory| {
                            let start = ptr as usize;
                            let bytes = memory
                                .data(&caller)
                                .get(start..start.saturating_add(len as usize))?;
                            Some(String::from_utf8_lossy(bytes).into_owned())
                        })
                        .unwrap_or_default();
                    caller.data_mut().panic = Some(trace::on_one_line(&message));
                },
            )
            .map_err(|error| Fault::Runner(error.to_string()))?;
        linker
            .define_unknown_imports_as_traps(&module)
            .map_err(|error| Fault::Runner(error.to_string()))?;
        arm(&mut store);
        let instance = linker
            .instantiate(&mut store, &module)
            .map_err(|error| Fault::Trap(first_line(&error)))?;
        let exports = Exports::bind(&mut store, &instance, entries)
            .map_err(|error| Fault::Trap(error.to_string()))?;
        store
            .fuel_async_yield_interval(Some(view_runner::SLICE))
            .map_err(|error| Fault::Runner(error.to_string()))?;
        Ok(Self {
            store,
            exports,
            land: land.clone(),
            stopping: Arc::default(),
            _code_held_while_running: module,
        })
    }
}

impl WasmtimeRunner {
    fn held_in_memory(&self, hash: &[u8; 32], view_bytes: usize) -> Option<Arc<Module>> {
        let mut code = lock(&self.code);
        let (module, bytes) = code.get_mut(hash)?;
        let module = module.upgrade()?;
        *bytes = view_bytes;
        Some(module)
    }

    fn hold(&self, hash: [u8; 32], module: Arc<Module>, view_bytes: usize) -> Arc<Module> {
        let mut code = lock(&self.code);
        code.retain(|_, (module, _)| module.strong_count() > 0);
        let first = code.get(&hash).and_then(|(module, _)| module.upgrade());
        let module = first.unwrap_or(module);
        code.insert(hash, (Arc::downgrade(&module), view_bytes));
        module
    }
}

impl ViewRunner for WasmtimeRunner {
    fn prepare<'a>(
        &'a self,
        hash: [u8; 32],
        code: Code<'a>,
        view_bytes: usize,
        preparation: Preparation,
    ) -> rt::Fut<'a, Result<Prepared, Failure>> {
        Box::pin(async move {
            if let Some(module) = self.held_in_memory(&hash, view_bytes) {
                return Ok(Prepared {
                    source: CodeSource::Memory,
                    hold: module,
                });
            }
            if self.compiler.pending(&hash).is_none() {
                view_meter::accepts(code.bytes)
                    .map_err(|refusal| Failure::Unsupported(refusal.to_string()))?;
            }
            let (module, source) = self
                .compiler
                .made(hash, Source::of(code), preparation)
                .await?;
            Ok(Prepared {
                source,
                hold: self.hold(hash, module, view_bytes),
            })
        })
    }

    fn kept(&self) -> BTreeSet<[u8; 32]> {
        (self.compiler.dir.as_ref()).map_or_else(BTreeSet::new, CodeDir::kept)
    }

    fn forget(&self, codes: &BTreeSet<[u8; 32]>) {
        if let Some(dir) = &self.compiler.dir {
            dir.forget(codes);
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    fn person_is_here(&self, here: crate::contract::Here) {
        crate::contract::testing::person_is_here(here);
    }

    fn holds_again(&self) -> bool {
        self.compiler.dir.is_some()
    }

    fn held(
        &self,
        hash: [u8; 32],
        view_bytes: usize,
    ) -> Option<Arc<dyn std::any::Any + Send + Sync>> {
        self.compiler.dir.as_ref()?;
        let held = lock(&self.code)
            .get(&hash)
            .and_then(|(module, _)| module.upgrade());
        if let Some(module) = held {
            return Some(module);
        }
        let module = Arc::new(self.compiler.kept(&hash)?);
        Some(self.hold(hash, module, view_bytes))
    }

    fn instantiate(&self, hash: [u8; 32], seat: SeatId, entries: Entries, land: Landing) {
        let held = lock(&self.code)
            .get(&hash)
            .and_then(|(module, view_bytes)| Some((module.upgrade()?, *view_bytes)));
        let Some((module, view_bytes)) = held else {
            return land.send(Landed::Fault(Fault::Runner(
                "the view's code is not prepared, or nothing holds it any more".into(),
            )));
        };
        self.calls.seat(hash, seat, land, move |land| {
            Running::instantiate(module, view_bytes, entries, land)
        });
    }

    fn describer(
        &self,
        hash: [u8; 32],
        module: Code<'_>,
    ) -> rt::Fut<'static, Result<Arc<dyn Describer>, Unanswered>> {
        // Somebody is waiting to read what an op does.
        let module = self.compiler.bare(hash, module, Preparation::Needed);
        let (compiler, described) = (self.compiler.clone(), self.described.clone());
        Box::pin(async move {
            let held = lock(&described).get(&hash).and_then(Weak::upgrade);
            let module = match held {
                Some(module) => module,
                None => {
                    let module = module.await?;
                    let mut described = lock(&described);
                    described.retain(|_, held| held.strong_count() > 0);
                    described.insert(hash, Arc::downgrade(&module));
                    module
                }
            };
            Ok(Arc::new(DescribeModule { compiler, module }) as Arc<dyn Describer>)
        })
    }

    fn module(
        &self,
        hash: [u8; 32],
        module: Code<'_>,
    ) -> rt::Fut<'static, Result<Arc<dyn crate::contract::KeptModule>, Unanswered>> {
        // These are the grammars, and a text draws before its colours.
        let module = self.compiler.bare(hash, module, Preparation::Ahead);
        let engine = self.compiler.engine.clone();
        Box::pin(async move {
            let kept = Kept {
                engine,
                module: module.await?,
                instance: Mutex::default(),
            };
            Ok(Arc::new(WasmtimeModule(Arc::new(kept))) as Arc<dyn crate::contract::KeptModule>)
        })
    }

    fn code_memory(&self) -> Vec<crate::memory::HeldCode> {
        let held: Vec<([u8; 32], Arc<Module>, bool)> = lock(&self.code)
            .iter()
            .filter_map(|(hash, (module, _))| Some((*hash, module.upgrade()?, false)))
            .chain(
                lock(&self.described)
                    .iter()
                    .filter_map(|(hash, module)| Some((*hash, module.upgrade()?, true))),
            )
            .collect();
        held.into_iter()
            .map(|(hash, module, describe)| {
                let image = module.image_range();
                let mapped = (image.end as usize).saturating_sub(image.start as usize);
                crate::memory::HeldCode {
                    hash,
                    mapped: mapped as u64,
                    resident: crate::memory::resident(image.start, mapped),
                    describe,
                }
            })
            .collect()
    }
}

struct DescribeModule {
    compiler: Arc<Compiler>,
    module: Arc<Module>,
}

impl Describer for DescribeModule {
    fn describe(&self, op: Vec<u8>) -> rt::Fut<'static, Result<::describe::Said, Unanswered>> {
        let (compiler, module) = (self.compiler.clone(), self.module.clone());
        Box::pin(async move {
            let run = move || ::describe::host::run(&compiler.engine, &module, &op);
            rt::task::blocking(run).await?.ok_or(Unanswered::Module)
        })
    }
}

/// One view's instance: where its calls run, what the last one left, and
/// the landing its answers go to.
pub struct WasmtimeInstance {
    hash: [u8; 32],
    meter: Arc<Mutex<Meter>>,
    land: Landing,
    stopping: Arc<AtomicBool>,
    runs: Runs,
}

/// Where an instance's calls run.
enum Runs {
    /// On the thread that begins each call.
    Here(Box<Running>),
    /// On the instance's own thread, which takes each call off this channel.
    OnItsThread(std::sync::mpsc::Sender<Call>),
    /// Nowhere: a call was ended, and the store went with it.
    Ended,
}

/// One call into a view.
enum Call {
    /// `init`.
    Init,
    /// `tick`, with the events.
    Tick(Vec<u8>),
    /// `snapshot`.
    Snapshot,
    /// `restore`, with the state.
    Restore(Vec<u8>),
}

/// What the last landed call left, read without entering the view.
#[derive(Default)]
struct Meter {
    fuel_used: u64,
    memory_bytes: usize,
    memory_at: usize,
    stack: String,
    trace: Option<Trace>,
}

impl Meter {
    fn took(&mut self, running: &Running) {
        let memory = &running.exports.memory;
        self.fuel_used = u64::MAX - running.store.get_fuel().unwrap_or(0);
        self.memory_bytes = memory.data_size(&running.store);
        self.memory_at = memory.data_ptr(&running.store) as usize;
    }

    fn ended(&mut self) {
        self.memory_bytes = 0;
        self.memory_at = 0;
    }
}

/// One view's store and exports, and the landing its answers go to.
struct Running {
    store: Store<HostState>,
    exports: Exports,
    land: Landing,
    stopping: Arc<AtomicBool>,
    _code_held_while_running: Arc<Module>,
}

/// Every call's answer once one was ended.
fn ended() -> Landed {
    Landed::Fault(Fault::Runner("the view was stopped".into()))
}

/// Runs `call`, which yields each time it has used [`view_runner::SLICE`] of fuel, until it answers; `None` at the second yield once `stopping`, and dropping it unwinds the view's stack.
fn until_stopped<T>(
    call: impl Future<Output = T>,
    stopping: &AtomicBool,
    land: &Landing,
) -> Option<T> {
    let mut call = std::pin::pin!(call);
    let mut context = Context::from_waker(Waker::noop());
    let mut a_slice_to_finish = false;
    for slices in 1.. {
        if let Poll::Ready(answered) = call.as_mut().poll(&mut context) {
            return Some(answered);
        }
        land.past(slices);
        if a_slice_to_finish {
            return None;
        }
        a_slice_to_finish = stopping.load(Ordering::Acquire);
    }
    None
}

impl WasmtimeInstance {
    fn begin(&mut self, call: Call) {
        self.stopping.store(false, Ordering::Release);
        let taken = match &mut self.runs {
            Runs::Here(running) => match running.answer(call, &self.meter) {
                Some(landed) => return self.land.send(landed),
                None => false,
            },
            Runs::OnItsThread(calls) => calls.send(call).is_ok(),
            Runs::Ended => false,
        };
        if !taken {
            self.runs = Runs::Ended;
            self.land.send(ended());
        }
    }
}

impl Drop for WasmtimeInstance {
    fn drop(&mut self) {
        self.stop();
    }
}

impl Calls {
    fn seat(
        self,
        hash: [u8; 32],
        seat: SeatId,
        land: Landing,
        instantiate: impl FnOnce(&Landing) -> Result<Running, Fault> + Send + 'static,
    ) {
        let build = move |land: &Landing| {
            let running = match instantiate(land) {
                Ok(running) => running,
                Err(fault) => {
                    land.send(Landed::Fault(fault));
                    return None;
                }
            };
            let mut meter = Meter::default();
            meter.took(&running);
            Some((running, Arc::new(Mutex::new(meter))))
        };
        let seated = move |land: &Landing, meter, stopping, runs| {
            land.send(Landed::Seated(Box::new(WasmtimeInstance {
                hash,
                meter,
                land: land.clone(),
                stopping,
                runs,
            })));
        };
        match self {
            Self::InPlace => {
                if let Some((running, meter)) = build(&land) {
                    let stopping = running.stopping.clone();
                    seated(&land, meter, stopping, Runs::Here(Box::new(running)));
                }
            }
            Self::OnViewThreads => {
                let destination = land.clone();
                let spawned = std::thread::Builder::new()
                    .name(format!("view {}", seat.0))
                    .spawn(move || {
                        let Some((running, meter)) = build(&destination) else {
                            return;
                        };
                        let (calls, called) = std::sync::mpsc::channel();
                        let stopping = running.stopping.clone();
                        let runs = Runs::OnItsThread(calls);
                        seated(&destination, meter.clone(), stopping, runs);
                        running.answer_each(called, &meter);
                    });
                if let Err(error) = spawned {
                    let fault = Fault::Runner(format!("no thread for the view: {error}"));
                    land.send(Landed::Fault(fault));
                }
            }
        }
    }
}

impl Running {
    fn answer_each(mut self, called: std::sync::mpsc::Receiver<Call>, meter: &Mutex<Meter>) {
        while let Ok(call) = called.recv() {
            let answer = std::panic::AssertUnwindSafe(|| self.answer(call, meter));
            let last = match std::panic::catch_unwind(answer) {
                Ok(Some(landed)) => {
                    self.land.send(landed);
                    continue;
                }
                Ok(None) => ended(),
                Err(_) => Landed::Fault(Fault::Runner("the view's thread panicked".into())),
            };
            lock(meter).ended();
            drop(called);
            return self.land.send(last);
        }
    }

    /// The call's answer; `None` when it was ended, and the view is not entered again.
    fn answer(&mut self, call: Call, meter: &Mutex<Meter>) -> Option<Landed> {
        arm(&mut self.store);
        let entered = self.exports.enter(&mut self.store, call);
        let answered = until_stopped(entered, &self.stopping, &self.land)?;
        let mut measured = lock(meter);
        let landed = match answered {
            Ok(landed) => landed,
            Err(error) => {
                let fault = self.fault(&error);
                measured.stack = stack(&error);
                measured.trace = Some(Trace::of(&fault, steps(&error)));
                Landed::Fault(fault)
            }
        };
        measured.took(self);
        Some(landed)
    }

    fn fault(&mut self, error: &wasmtime::Error) -> Fault {
        if let Some(words) = panic_message(&mut self.store) {
            return Fault::Panicked(words);
        }
        let root = error.root_cause();
        let past_view_memory = error.downcast_ref::<PastViewMemory>().is_some()
            || root.downcast_ref::<PastViewMemory>().is_some();
        if past_view_memory {
            return Fault::Memory;
        }
        Fault::Trap(first_line(error))
    }
}

fn stack(error: &wasmtime::Error) -> String {
    error
        .downcast_ref::<wasmtime::WasmBacktrace>()
        .map(|backtrace| {
            backtrace
                .frames()
                .iter()
                .map(|frame| {
                    format!(
                        "wasm function {} ({}) at module offset {:?}",
                        frame.func_index(),
                        frame.func_name().unwrap_or("unnamed"),
                        frame.module_offset(),
                    )
                })
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_default()
}

fn steps(error: &wasmtime::Error) -> Vec<Step> {
    let backtrace = error.downcast_ref::<wasmtime::WasmBacktrace>();
    let frames = backtrace.map_or(&[][..], |backtrace| backtrace.frames());
    let step = |frame: &wasmtime::FrameInfo| Step {
        function: Some(frame.func_index()),
        offset: frame.module_offset().map(|offset| offset as u64),
    };
    frames.iter().map(step).collect()
}

impl ViewInstance for WasmtimeInstance {
    fn trace(&self) -> Option<Trace> {
        lock(&self.meter).trace.clone()
    }

    fn debug_dump(&self) -> String {
        let meter = lock(&self.meter);
        format!(
            "Runner: Wasmtime\nMemory bytes: {}\nFuel used: {}\nStack:\n{}",
            meter.memory_bytes, meter.fuel_used, meter.stack,
        )
    }

    fn code_hash(&self) -> [u8; 32] {
        self.hash
    }

    fn begin_init(&mut self) {
        self.begin(Call::Init);
    }

    fn begin_tick(&mut self, events: Vec<u8>) {
        self.begin(Call::Tick(events));
    }

    fn begin_snapshot(&mut self) {
        self.begin(Call::Snapshot);
    }

    fn begin_restore(&mut self, snapshot: Vec<u8>) {
        self.begin(Call::Restore(snapshot));
    }

    fn fuel_used(&self) -> u64 {
        lock(&self.meter).fuel_used
    }

    fn memory_bytes(&self) -> usize {
        lock(&self.meter).memory_bytes
    }

    fn memory_resident(&self) -> Option<u64> {
        let meter = lock(&self.meter);
        crate::memory::resident(meter.memory_at as *const u8, meter.memory_bytes)
    }

    fn stop(&mut self) {
        self.stopping.store(true, Ordering::Release);
    }

    #[cfg(test)]
    fn memory_for_test(&self) -> &[u8] {
        let Runs::Here(running) = &self.runs else {
            panic!("a test reads the memory of an instance run in place");
        };
        running.exports.memory.data(&running.store)
    }

    #[cfg(test)]
    fn memory_mut_for_test(&mut self) -> &mut [u8] {
        let Runs::Here(running) = &mut self.runs else {
            panic!("a test writes the memory of an instance run in place");
        };
        running.exports.memory.data_mut(&mut running.store)
    }
}

/// An import-free module the host calls on and on (`ViewRunner::module`).
struct WasmtimeModule(Arc<Kept>);

/// Its compiled code, and the instance its calls run in, made at the first call and after one that failed.
struct Kept {
    engine: Engine,
    module: Arc<Module>,
    instance: Mutex<Option<(Store<()>, wasmtime::Instance)>>,
}

impl crate::contract::KeptModule for WasmtimeModule {
    fn call(
        &self,
        export: &'static str,
        input: Vec<u8>,
    ) -> rt::Fut<'static, Result<Vec<u8>, Unanswered>> {
        let kept = self.0.clone();
        Box::pin(async move { rt::task::blocking(move || kept.call(export, &input)).await? })
    }
}

enum Source {
    File {
        path: PathBuf,
        file: std::fs::File,
        offset: u64,
        len: u64,
    },
    Held(Arc<[u8]>),
}

impl Source {
    fn of(code: Code<'_>) -> Self {
        let opened = (code.file).and_then(|(path, offset)| {
            let file = std::fs::File::open(path).ok()?;
            Some((path.to_owned(), file, offset))
        });
        match opened {
            Some((path, file, offset)) => Self::File {
                path,
                file,
                offset,
                len: code.bytes.len() as u64,
            },
            None => Self::Held(Arc::from(code.bytes)),
        }
    }

    fn bytes(&self, hash: &[u8; 32]) -> Result<Cow<'_, [u8]>, Failure> {
        match self {
            Self::Held(bytes) => Ok(Cow::Borrowed(bytes)),
            Self::File {
                path,
                file,
                offset,
                len,
            } => {
                let read = read_checked(file, *offset, *len, hash);
                let said = |error| Failure::Runner(format!("{}: {error}", path.display()));
                read.map(Cow::Owned).map_err(said)
            }
        }
    }
}

impl Compiler {
    fn bare(
        self: &Arc<Self>,
        hash: [u8; 32],
        module: Code<'_>,
        preparation: Preparation,
    ) -> impl Future<Output = Result<Arc<Module>, Unanswered>> + Send + use<> {
        let (bytes, source) = (Arc::<[u8]>::from(module.bytes), Source::of(module));
        let compiler = self.clone();
        async move {
            let accepted = rt::task::blocking(move || view_meter::accepts(&bytes).is_ok());
            if !accepted.await? {
                return Err(Unanswered::Module);
            }
            let (module, _) = compiler.made(hash, source, preparation).await?;
            let import_free = module.imports().len() == 0;
            import_free.then_some(module).ok_or(Unanswered::Module)
        }
    }
}

impl Kept {
    fn call(&self, export: &str, input: &[u8]) -> Result<Vec<u8>, Unanswered> {
        let mut held = lock(&self.instance);
        let (mut store, instance) = match held.take() {
            Some(running) => running,
            None => self
                .instantiated()
                .map_err(|error| Unanswered::Runner(error.to_string()))?,
        };
        let answer = kept_call(&mut store, &instance, export, input).ok_or(Unanswered::Module)?;
        *held = Some((store, instance));
        Ok(answer)
    }

    fn instantiated(&self) -> wasmtime::Result<(Store<()>, wasmtime::Instance)> {
        let mut store = Store::new(&self.engine, ());
        store.set_fuel(u64::MAX)?;
        let instance = wasmtime::Instance::new(&mut store, &self.module, &[])?;
        Ok((store, instance))
    }
}

fn kept_call(
    store: &mut Store<()>,
    instance: &wasmtime::Instance,
    export: &str,
    input: &[u8],
) -> Option<Vec<u8>> {
    store.set_fuel(u64::MAX).ok()?;
    let memory = instance.get_memory(&mut *store, "memory")?;
    let alloc = (instance.get_typed_func::<u32, u32>(&mut *store, "alloc")).ok()?;
    let run = (instance.get_typed_func::<(u32, u32), u64>(&mut *store, export)).ok()?;
    let len = u32::try_from(input.len()).ok()?;
    let ptr = alloc.call(&mut *store, len).ok()?;
    memory.write(&mut *store, ptr as usize, input).ok()?;
    let (ptr, len) = wire::abi::unpack(run.call(&mut *store, (ptr, len)).ok()?);
    let (ptr, len) = (ptr as usize, len as usize);
    let answer = memory.data(&*store).get(ptr..ptr.checked_add(len)?)?;
    Some(answer.to_vec())
}

fn arm(store: &mut Store<HostState>) {
    let _ = store.set_fuel(u64::MAX);
}

/// What a view's store holds: its limits, and the message its panic hook
/// handed over before the trap that follows.
struct HostState {
    limits: ViewLimits,
    panic: Option<String>,
}

/// A grow past the `memory.view_bytes` setting, as the trap that ends the
/// call.
#[derive(Debug)]
struct PastViewMemory;

impl std::fmt::Display for PastViewMemory {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        Fault::Memory.fmt(f)
    }
}

impl std::error::Error for PastViewMemory {}

struct ViewLimits {
    budget: usize,
    memory: usize,
    tables: usize,
}

impl ViewLimits {
    fn new(budget: usize) -> Self {
        Self {
            budget,
            memory: 0,
            tables: 0,
        }
    }

    fn fits(&self, memory: usize, tables: usize) -> wasmtime::Result<()> {
        match memory.saturating_add(tables) <= self.budget {
            true => Ok(()),
            false => Err(wasmtime::Error::new(PastViewMemory)),
        }
    }
}

/// Counts only grows that succeed. wasmtime asks the limiter before it
/// checks the module's own maximum, so a grow past that maximum would fail
/// after it was counted, and every later grow would be judged against
/// memory or tables the view never had: such a grow is refused here (the
/// view's `grow` answers -1, as wasmtime's own refusal does) and counted
/// nowhere.
impl wasmtime::ResourceLimiter for ViewLimits {
    fn memory_growing(
        &mut self,
        _current: usize,
        desired: usize,
        maximum: Option<usize>,
    ) -> wasmtime::Result<bool> {
        if maximum.is_some_and(|maximum| desired > maximum) {
            return Ok(false);
        }
        self.fits(desired, self.tables)?;
        self.memory = desired;
        Ok(true)
    }

    fn table_growing(
        &mut self,
        current: usize,
        desired: usize,
        maximum: Option<usize>,
    ) -> wasmtime::Result<bool> {
        if maximum.is_some_and(|maximum| desired > maximum) {
            return Ok(false);
        }
        let added = desired.saturating_sub(current);
        let tables =
            (self.tables).saturating_add(added.saturating_mul(std::mem::size_of::<usize>()));
        self.fits(self.memory, tables)?;
        self.tables = tables;
        Ok(true)
    }

    fn instances(&self) -> usize {
        1
    }

    fn memories(&self) -> usize {
        1
    }
}

/// The view's exports and the memory their bytes cross in (`wire::abi`).
/// `snapshot` and `restore` are optional (`ViewInstance`): a program's
/// notifier hands no state over, nor what answers or a grammar, and one entered by
/// anything but `Entries::View` binds neither.
struct Exports {
    memory: Memory,
    alloc: TypedFunc<u32, u32>,
    init: TypedFunc<(), ()>,
    tick: TypedFunc<(u32, u32), u64>,
    snapshot: Option<TypedFunc<(), u64>>,
    restore: Option<TypedFunc<(u32, u32), u64>>,
}

impl Exports {
    fn bind(
        store: &mut Store<HostState>,
        instance: &wasmtime::Instance,
        entries: Entries,
    ) -> wasmtime::Result<Self> {
        let hands_state_over = entries == Entries::View;
        Ok(Self {
            memory: instance
                .get_memory(&mut *store, "memory")
                .ok_or_else(|| wasmtime::Error::msg("the view exports no memory"))?,
            alloc: instance.get_typed_func(&mut *store, "alloc")?,
            init: instance.get_typed_func(&mut *store, entries.init())?,
            tick: instance.get_typed_func(&mut *store, entries.tick())?,
            snapshot: match hands_state_over {
                true => optional(store, instance, "snapshot")?,
                false => None,
            },
            restore: match hands_state_over {
                true => optional(store, instance, "restore")?,
                false => None,
            },
        })
    }

    async fn enter(&self, store: &mut Store<HostState>, call: Call) -> wasmtime::Result<Landed> {
        Ok(match call {
            Call::Init => {
                self.init.call_async(store, ()).await?;
                Landed::Inited
            }
            Call::Tick(events) => Landed::Frame(FrameBytes::of(self.tick(store, &events).await?)),
            Call::Snapshot => match self.snapshot(store).await? {
                Ok(state) => Landed::Snapshot(state),
                Err(refusal) => Landed::SnapshotRefused(refusal),
            },
            Call::Restore(state) => match self.restore(store, &state).await? {
                Ok(()) => Landed::Restored,
                Err(refusal) => Landed::RestoreRefused(refusal),
            },
        })
    }

    /// `bytes` in a buffer the view allocated and owns from the next call on.
    async fn give(
        &self,
        store: &mut Store<HostState>,
        bytes: &[u8],
    ) -> wasmtime::Result<(u32, u32)> {
        let len = u32::try_from(bytes.len())?;
        let ptr = self.alloc.call_async(&mut *store, len).await?;
        self.memory.write(&mut *store, ptr as usize, bytes)?;
        Ok((ptr, len))
    }

    /// The bytes an answer names, copied out before the view is entered
    /// again; nothing about the pair is trusted.
    fn answer(&self, store: &Store<HostState>, packed: u64) -> wasmtime::Result<Vec<u8>> {
        let (ptr, len) = wire::abi::unpack(packed);
        let start = ptr as usize;
        self.memory
            .data(store)
            .get(start..start.saturating_add(len as usize))
            .map(<[u8]>::to_vec)
            .ok_or_else(|| wasmtime::Error::msg("the view answered outside its memory"))
    }

    fn result(
        &self,
        store: &Store<HostState>,
        packed: u64,
    ) -> wasmtime::Result<Result<Vec<u8>, String>> {
        wire::abi::decode_result(&self.answer(store, packed)?)
            .ok_or_else(|| wasmtime::Error::msg("the view's answer is not a result"))
    }

    async fn tick(&self, store: &mut Store<HostState>, events: &[u8]) -> wasmtime::Result<Vec<u8>> {
        let (ptr, len) = self.give(store, events).await?;
        let packed = self.tick.call_async(&mut *store, (ptr, len)).await?;
        self.answer(store, packed)
    }

    /// The view's state, or its own word that it cannot hand it over now.
    async fn snapshot(
        &self,
        store: &mut Store<HostState>,
    ) -> wasmtime::Result<Result<Vec<u8>, String>> {
        let snapshot = exported(&self.snapshot, "snapshot")?;
        let packed = snapshot.call_async(&mut *store, ()).await?;
        self.result(store, packed)
    }

    async fn restore(
        &self,
        store: &mut Store<HostState>,
        state: &[u8],
    ) -> wasmtime::Result<Result<(), String>> {
        let restore = exported(&self.restore, "restore")?;
        let (ptr, len) = self.give(store, state).await?;
        let packed = restore.call_async(&mut *store, (ptr, len)).await?;
        Ok(self.result(store, packed)?.map(|_| ()))
    }
}

/// The export `name` when the module has one, typed as `bind` reads it; a
/// module that has one of another type is refused as a missing required
/// one is.
fn optional<Params: wasmtime::WasmParams, Results: wasmtime::WasmResults>(
    store: &mut Store<HostState>,
    instance: &wasmtime::Instance,
    name: &str,
) -> wasmtime::Result<Option<TypedFunc<Params, Results>>> {
    match instance.get_func(&mut *store, name) {
        Some(func) => Ok(Some(func.typed(&*store)?)),
        None => Ok(None),
    }
}

/// An optional export, or the trap a call into one the module lacks is.
fn exported<'a, T>(export: &'a Option<T>, name: &str) -> wasmtime::Result<&'a T> {
    export
        .as_ref()
        .ok_or_else(|| wasmtime::Error::msg(format!("the view exports no {name}")))
}

fn panic_message(store: &mut Store<HostState>) -> Option<String> {
    let text = store.data_mut().panic.take()?;
    (!text.is_empty()).then_some(text)
}

/// The compile child's body ([`COMPILE_APART`]): the code, read out of
/// its file ([`read_at`]) and checked against the hash its parent checked
/// it by, into the cache dir, and `disk` or `cold` on stdout as
/// [`compile_into`] found it. Exit 1 with wasmtime's error when the code
/// does not compile; 2 on a bad call, a file it cannot read, or bytes that
/// are not the ones the parent checked (the file changed since): those are
/// never compiled.
pub fn compile_child(args: &[OsString]) -> i32 {
    let number = |arg: &OsString| -> Option<u64> { arg.to_str()?.parse().ok() };
    let sha256 = |arg: &OsString| -> Option<[u8; 32]> {
        noded_client::hex::hex_decode(arg.to_str()?)
            .ok()?
            .try_into()
            .ok()
    };
    let called = || match args {
        [dir, file, offset, len, hash] => Some((
            dir,
            Path::new(file),
            number(offset)?,
            number(len)?,
            sha256(hash)?,
        )),
        _ => None,
    };
    let Some((dir, file, offset, len, checked)) = called() else {
        eprintln!(
            "usage: {COMPILE_APART} <cache dir> <file> <offset> <len> <sha256>, the code the file's len bytes from offset on, as the parent checked them"
        );
        return 2;
    };
    let read = (std::fs::File::open(file).map_err(|error| error.to_string()))
        .and_then(|file| read_checked(&file, offset, len, &checked));
    let code = match read {
        Ok(code) => code,
        Err(error) => {
            eprintln!("{}: {error}", file.display());
            return 2;
        }
    };
    match compile_into(dir.into(), &checked, &code) {
        Ok(CodeSource::Disk) => print!("disk"),
        Ok(_) => print!("cold"),
        Err((exit, error)) => {
            eprintln!("{error}");
            return exit;
        }
    }
    0
}

fn read_checked(
    file: &std::fs::File,
    offset: u64,
    len: u64,
    hash: &[u8; 32],
) -> Result<Vec<u8>, String> {
    use sha2::Digest as _;
    let code = read_at(file, offset, len).map_err(|error| error.to_string())?;
    let read: [u8; 32] = sha2::Sha256::digest(&code).into();
    let hex = noded_client::hex::hex_encode;
    match read == *hash {
        true => Ok(code),
        false => Err(format!(
            "the {len} bytes from {offset} on have sha256 {}, not the {} the parent checked: the file changed after the parent read it",
            hex(&read),
            hex(hash),
        )),
    }
}

/// The `len` bytes of `file` from `offset` on: the code a compile child
/// compiles, read where its parent found it (a section of a program's blob
/// in the cache), so the parent never copies it to the child.
fn read_at(mut file: &std::fs::File, offset: u64, len: u64) -> std::io::Result<Vec<u8>> {
    file.seek(std::io::SeekFrom::Start(offset))?;
    let mut code = Vec::new();
    file.take(len).read_to_end(&mut code)?;
    match code.len() as u64 == len {
        true => Ok(code),
        false => Err(std::io::Error::new(
            std::io::ErrorKind::UnexpectedEof,
            format!("{len} bytes from {offset} on wanted, {} there", code.len()),
        )),
    }
}

/// Compiles `code` (sha256 `hash`) into the file in `dir` a parent maps
/// ([`code_file`]); whether it was there already.
fn compile_into(dir: PathBuf, hash: &[u8; 32], code: &[u8]) -> Result<CodeSource, (i32, String)> {
    let engine = engine();
    let file = code_file(&dir, hash, settings(&engine));
    if mapped(&engine, &file).is_some() {
        return Ok(CodeSource::Disk);
    }
    compile_to(&engine, code, &file).map_err(|error| (1, first_line(&error)))?;
    Ok(CodeSource::Cold)
}

/// Why a call failed: the trap itself, not the wrapper and backtrace
/// wasmtime prints around it.
fn first_line(error: &wasmtime::Error) -> String {
    error
        .root_cause()
        .to_string()
        .lines()
        .next()
        .unwrap_or("trap")
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    mod seating;

    fn prepared(
        runner: &WasmtimeRunner,
        hash: [u8; 32],
        code: &[u8],
        view_bytes: usize,
    ) -> Result<Prepared, Failure> {
        futures::executor::block_on(runner.prepare(
            hash,
            Code::of(code),
            view_bytes,
            Preparation::Needed,
        ))
    }

    const PAGE: usize = 65_536;

    /// The child's compile is the one this process maps: it builds its
    /// engine from the same settings, so the file it writes is the one
    /// looked for here. Settings drifting apart would compile every view
    /// twice, the second time here, and keep that compile's memory here.
    /// The child reads its code where it lies in a file, those bytes and
    /// none around them, as a view lies inside its program's blob.
    #[test]
    fn the_childs_compile_is_a_disk_hit_here() {
        use sha2::Digest as _;
        let dir = tempfile::tempdir().expect("tempdir");
        let code = wat::parse_str(
            r#"(module
            (memory (export "memory") 1)
            (func (export "alloc") (param i32) (result i32) i32.const 64))"#,
        )
        .expect("parses");
        let blob = dir.path().join("blob");
        let child = |code: &[u8]| {
            std::fs::write(&blob, [&b"before"[..], code, b"after"].concat()).unwrap();
            let file = std::fs::File::open(&blob).unwrap();
            let code =
                read_at(&file, 6, code.len() as u64).map_err(|error| (2, error.to_string()))?;
            compile_into(
                dir.path().into(),
                &sha2::Sha256::digest(&code).into(),
                &code,
            )
        };
        assert!(matches!(child(&code), Ok(CodeSource::Cold)));
        assert!(matches!(child(&code), Ok(CodeSource::Disk)));
        assert!(matches!(child(b"not wasm"), Err((1, _))));
        let short = read_at(&std::fs::File::open(&blob).unwrap(), 6, 1 << 20)
            .expect_err("past the file's end");
        assert!(
            short.to_string().contains("1048576 bytes from 6 on"),
            "{short}"
        );
        let runner = WasmtimeRunner::new(RunnerConfig {
            cache_dir: Some(dir.path().into()),
            compile_apart: None,
        });
        let hash = sha2::Sha256::digest(&code).into();
        let prepared = prepared(&runner, hash, &code, PAGE).expect("prepares");
        assert!(matches!(prepared.source, CodeSource::Disk));
    }

    #[test]
    fn letting_code_go_leaves_the_processs_unwind_table_alone() {
        let code = wat::parse_str(
            r#"(module
            (memory (export "memory") 1)
            (func (export "alloc") (param i32) (result i32) i32.const 64))"#,
        )
        .expect("parses");
        let table = b".eh_frame";
        let compiled = engine().precompile_module(&code).expect("compiles");
        assert!(
            !(compiled.windows(table.len())).any(|bytes| bytes == table),
            "compiled code brings a native unwind table, which every module let go searches whole"
        );
    }

    pub(super) fn a_view(answers: u32) -> Vec<u8> {
        wat::parse_str(format!(
            r#"(module
            (memory (export "memory") 1)
            (func (export "alloc") (param i32) (result i32) i32.const {answers}))"#
        ))
        .expect("parses")
    }

    #[test]
    fn one_code_asked_for_by_many_at_once_is_compiled_once() {
        let dir = tempfile::tempdir().expect("tempdir");
        let runner = WasmtimeRunner::new(RunnerConfig {
            cache_dir: Some(dir.path().join("view-code")),
            compile_apart: Some(dir.path().join("no-such-binary")),
        });
        let (hash, code) = ([21; 32], a_view(64));
        let another_compiles = futures::executor::block_on(runner.another_compiles());
        let mut asked: Vec<_> = (0..24)
            .map(|_| ViewRunner::prepare(&runner, hash, Code::of(&code), PAGE, Preparation::Needed))
            .collect();
        for prepared in &mut asked {
            assert!(prepared.as_mut().now_or_never().is_none());
        }
        assert_eq!(lock(&runner.compiler.making).len(), 1);
        drop(another_compiles);
        let prepared = futures::executor::block_on(futures::future::join_all(asked));
        let prepared: Vec<_> = (prepared.into_iter())
            .map(|prepared| prepared.expect("prepares"))
            .collect();
        let compiles = prepared
            .iter()
            .filter(|prepared| prepared.source == CodeSource::Cold);
        assert_eq!(compiles.count(), 1);
        let first = &prepared[0].hold;
        assert!((prepared.iter()).all(|prepared| Arc::ptr_eq(&prepared.hold, first)));
    }

    #[test]
    fn a_compile_that_fails_ends_everyone_who_waits_for_it_and_is_not_kept() {
        use sha2::Digest as _;
        let dir = tempfile::tempdir().expect("tempdir");
        let runner = WasmtimeRunner::new(RunnerConfig {
            cache_dir: None,
            compile_apart: None,
        });
        let code = a_view(64);
        let hash = sha2::Sha256::digest(&code).into();
        let file = dir.path().join("view.wasm");
        std::fs::write(&file, &code).expect("write");
        let in_the_file = Code {
            bytes: &code,
            file: Some((&file, 0)),
        };
        let another_compiles = futures::executor::block_on(runner.another_compiles());
        let mut asked: Vec<_> = (0..3)
            .map(|_| ViewRunner::prepare(&runner, hash, in_the_file, PAGE, Preparation::Needed))
            .collect();
        for prepared in &mut asked {
            assert!(prepared.as_mut().now_or_never().is_none());
        }
        std::fs::write(&file, a_view(128)).expect("write");
        drop(another_compiles);
        for ended in futures::executor::block_on(futures::future::join_all(asked)) {
            let Err(Failure::Runner(why)) = ended else {
                panic!("other bytes were prepared as this code");
            };
            assert!(why.contains("the file changed"), "{why}");
        }
        assert!(prepared(&runner, hash, &code, PAGE).is_ok());
    }

    #[test]
    fn code_already_compiled_is_prepared_while_other_code_compiles() {
        let dir = tempfile::tempdir().expect("tempdir");
        let runner = || {
            WasmtimeRunner::new(RunnerConfig {
                cache_dir: Some(dir.path().into()),
                compile_apart: None,
            })
        };
        let (kept, new) = (a_view(64), a_view(128));
        prepared(&runner(), [23; 32], &kept, PAGE).expect("compiles");
        let runner = runner();
        let _another_compiles = futures::executor::block_on(runner.another_compiles());
        let mut waiting =
            ViewRunner::prepare(&runner, [24; 32], Code::of(&new), PAGE, Preparation::Needed);
        assert!(waiting.as_mut().now_or_never().is_none());
        let ready = prepared(&runner, [23; 32], &kept, PAGE).expect("maps");
        assert_eq!(ready.source, CodeSource::Disk);
        assert!(waiting.as_mut().now_or_never().is_none());
    }

    /// Compiled code is kept as a file of its own, named by the code and
    /// the engine's settings, and mapped as it is: the next launch reads it
    /// off the disk. A file at that name another engine wrote (a stale
    /// build's, other settings) is refused, never run: the code compiles
    /// again over it.
    #[test]
    fn compiled_code_is_mapped_from_its_own_file_and_a_foreign_one_is_refused() {
        let dir = tempfile::tempdir().expect("tempdir");
        let code = wat::parse_str(
            r#"(module
            (memory (export "memory") 1)
            (func (export "alloc") (param i32) (result i32) i32.const 64)
            (func (export "init"))
            (func (export "tick") (param i32 i32) (result i64) i64.const 0))"#,
        )
        .expect("parses");
        let hash = [5; 32];
        let runner = || {
            WasmtimeRunner::new(RunnerConfig {
                cache_dir: Some(dir.path().into()),
                compile_apart: None,
            })
        };
        let here = runner();
        let file = code_file(dir.path(), &hash, here.compiler.settings);
        assert_eq!(
            prepared(&here, hash, &code, PAGE).expect("compiles").source,
            CodeSource::Cold
        );
        assert!(file.exists(), "kept as its own file");
        // a later launch: nothing in memory, the file mapped
        assert_eq!(
            prepared(&runner(), hash, &code, PAGE).expect("maps").source,
            CodeSource::Disk
        );
        // another engine's code under this engine's name
        let other = Engine::default();
        assert_ne!(here.compiler.settings, settings(&other));
        compile_to(&other, &code, &file).expect("compiles");
        assert!(
            mapped(&here.compiler.engine, &file).is_none(),
            "refused, not run"
        );
        let again = prepared(&runner(), hash, &code, PAGE).expect("compiles");
        assert_eq!(again.source, CodeSource::Cold);
        assert!(
            mapped(&here.compiler.engine, &file).is_some(),
            "compiled again over it"
        );
    }

    /// What `run` logged at `warn` and above on this thread, as `fmt`
    /// prints it.
    fn warned(run: impl FnOnce()) -> String {
        #[derive(Clone, Default)]
        struct Lines(Arc<Mutex<Vec<u8>>>);
        impl std::io::Write for Lines {
            fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
                lock(&self.0).extend_from_slice(bytes);
                Ok(bytes.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let lines = Lines::default();
        let writer = lines.clone();
        let logger = tracing_subscriber::fmt()
            .with_max_level(tracing::Level::WARN)
            .with_writer(move || writer.clone())
            .finish();
        tracing::subscriber::with_default(logger, run);
        String::from_utf8_lossy(&lock(&lines.0)).into_owned()
    }

    /// A file at code's name that is not mapped says why (a platform that
    /// refuses to map a file as code, or another engine's file): before,
    /// the reason was dropped, and only `compile_apart_missed` showed. No
    /// file at all is the first look before every compile, and says
    /// nothing.
    #[test]
    fn code_whose_file_is_refused_says_why() {
        let dir = tempfile::tempdir().expect("tempdir");
        let file = dir.path().join("refused.cwasm");
        let engine = engine();
        assert_eq!(warned(|| assert!(mapped(&engine, &file).is_none())), "");
        std::fs::write(&file, b"not compiled code").expect("write");
        let said = warned(|| assert!(mapped(&engine, &file).is_none()));
        assert!(said.contains("view_code_refused"), "{said}");
    }

    #[test]
    fn code_whose_map_the_os_refuses_is_read_from_its_file_and_not_compiled_again() {
        let dir = tempfile::tempdir().expect("tempdir");
        let code = wat::parse_str(
            r#"(module
            (memory (export "memory") 1)
            (func (export "alloc") (param i32) (result i32) i32.const 64)
            (func (export "init"))
            (func (export "tick") (param i32 i32) (result i64) i64.const 0))"#,
        )
        .expect("parses");
        let engine = engine();
        let file = code_file(dir.path(), &[6; 32], settings(&engine));
        compile_to(&engine, &code, &file).expect("compiles");
        let kept = std::fs::read(&file).expect("kept");
        let os_refuses_to_map = |_: &Engine, _: &Path| -> wasmtime::Result<Module> {
            Err(wasmtime::Error::msg("Permission denied (os error 13)"))
        };
        let said = warned(|| {
            assert!(mapped_else_read(&engine, &file, os_refuses_to_map).is_some());
        });
        assert_eq!(said, "");
        assert_eq!(std::fs::read(&file).expect("still kept"), kept);
        std::fs::write(&file, b"not compiled code").expect("write");
        let said = warned(|| {
            assert!(mapped_else_read(&engine, &file, os_refuses_to_map).is_none());
        });
        assert!(said.contains("view_code_refused"), "{said}");
    }

    /// Code that cannot be kept (no room, a dir not writable) says why:
    /// before, every launch compiled every view again without a word.
    #[test]
    fn code_that_cannot_be_kept_says_why() {
        let dir = tempfile::tempdir().expect("tempdir");
        let not_a_dir = dir.path().join("not-a-dir");
        std::fs::write(&not_a_dir, b"a file").expect("write");
        let said = warned(|| keep(&not_a_dir.join("code.cwasm"), b"compiled"));
        assert!(said.contains("view_code_unkept"), "{said}");
    }

    /// A grow past the module's own maximum is refused and counts nothing:
    /// a table grow that fits beside the memory the view really has, then a
    /// memory grow within its maximum and the budget, both succeed after
    /// it. Before, the refused grow's size stayed counted, and the table
    /// grow trapped past the budget.
    #[test]
    fn a_grow_refused_at_the_modules_own_maximum_counts_nothing() {
        let runner = WasmtimeRunner::new(RunnerConfig {
            cache_dir: None,
            compile_apart: None,
        });
        // budget 4 pages; memory 1 page, its maximum 2; two pages of table
        // elements at 8 bytes each
        let elements = 2 * PAGE / std::mem::size_of::<usize>();
        let code = format!(
            r#"(module
            (memory (export "memory") 1 2)
            (table 0 {elements} funcref)
            (func (export "alloc") (param i32) (result i32) i32.const 64)
            (func (export "init")
                ;; 3 pages: within the budget, past the module's maximum
                (if (i32.ne (memory.grow (i32.const 2)) (i32.const -1)) (then unreachable))
                ;; 1 page of memory + 2 of table: fits the budget
                (if (i32.eq (table.grow (ref.null func) (i32.const {elements})) (i32.const -1))
                    (then unreachable))
                ;; 2 pages of memory + 2 of table: fits, at the maximum
                (if (i32.ne (memory.grow (i32.const 1)) (i32.const 1)) (then unreachable)))
            (func (export "tick") (param i32 i32) (result i64) i64.const 0)
            (func (export "snapshot") (result i64) i64.const 0)
            (func (export "restore") (param i32 i32) (result i64) i64.const 0))"#
        );
        let hash = [7; 32];
        let _held = prepared(
            &runner,
            hash,
            &wat::parse_str(&code).expect("parses"),
            4 * PAGE,
        )
        .expect("compiles");
        let (land, landing) = Landing::channel();
        runner.instantiate(hash, SeatId("grow-past-maximum", 0), Entries::View, land);
        let Ok(Landed::Seated(mut instance)) = landing.try_recv() else {
            panic!("not seated");
        };
        instance.begin_init();
        let inited = landing.try_recv().expect("lands at once");
        assert!(
            matches!(inited, Landed::Inited),
            "a grow after a refused one: {inited:?}"
        );
    }

    /// Compiled code is found while anything holds it (the hold `prepare`
    /// answers, a running instance) and freed once nothing does: seating it
    /// then lands the runner's fault, and preparing it again compiles it.
    /// One rule on both sides (wasm-mobile SPEC §6.2): the runner prepares
    /// what `view_meter::accepts` takes, the rule the iOS runner applies,
    /// and refuses the rest as `Unsupported` in the meter's words. Each
    /// refused shape is one wasmtime alone would compile.
    #[test]
    fn the_runner_takes_what_the_meter_accepts_and_nothing_else() {
        let runner = WasmtimeRunner::new(RunnerConfig {
            cache_dir: None,
            compile_apart: None,
        });
        let view = |more: &str| {
            format!(
                r#"(module
                (memory (export "memory") 1)
                (func (export "alloc") (param i32) (result i32) i32.const 64)
                {more})"#
            )
        };
        let cases = [
            ("a view", view(""), true),
            ("a start function", view("(func $go) (start $go)"), false),
            (
                "an imported memory",
                r#"(module (import "host" "memory" (memory 1)))"#.to_owned(),
                false,
            ),
            (
                "an export named as the meter's fuel",
                view(r#"(global (export "gas_left") (mut i64) (i64.const 0))"#),
                false,
            ),
            (
                "SIMD",
                view("(func (result v128) v128.const i64x2 0 0)"),
                false,
            ),
            (
                "a tail call",
                view("(func $again return_call $again)"),
                false,
            ),
        ];
        for (nth, (what, text, takes)) in cases.into_iter().enumerate() {
            let code = wat::parse_str(&text).expect("parses");
            let meter = view_meter::accepts(&code);
            assert_eq!(meter.is_ok(), takes, "the meter on {what}: {meter:?}");
            assert_eq!(
                prepared(&runner, [nth as u8; 32], &code, 4 * PAGE).err(),
                meter
                    .err()
                    .map(|refusal| Failure::Unsupported(refusal.to_string())),
                "the runner on {what}"
            );
        }
    }

    /// A describe module is taken by the same rule (`view_meter::accepts`),
    /// so a program's ops read the same on every platform: the tail call is
    /// one wasmtime alone would compile.
    #[test]
    fn a_describe_module_is_taken_by_the_meters_rule() {
        let runner = WasmtimeRunner::new(RunnerConfig {
            cache_dir: None,
            compile_apart: None,
        });
        let module = |more: &str| {
            wat::parse_str(format!(
                r#"(module
                (memory (export "memory") 1)
                (func (export "alloc") (param i32) (result i32) i32.const 64)
                (func (export "describe") (param i32 i32) (result i64) i64.const 0)
                {more})"#
            ))
            .expect("parses")
        };
        for (hash, more, compiled) in [
            ([1; 32], "", true),
            ([2; 32], "(func $again return_call $again)", false),
        ] {
            let taken =
                futures::executor::block_on(runner.describer(hash, Code::of(&module(more))));
            assert_eq!(taken.is_ok(), compiled, "{more}");
            assert_eq!(runner.code_memory().len(), usize::from(compiled), "{more}");
            drop(taken);
            assert!(
                runner.code_memory().is_empty(),
                "{more}: kept though nothing holds it"
            );
        }
    }

    #[test]
    fn a_kept_module_answers_on_one_instance_and_a_fresh_one_after_a_failed_call() {
        let runner = WasmtimeRunner::new(RunnerConfig {
            cache_dir: None,
            compile_apart: None,
        });
        let counting = wat::parse_str(
            r#"(module
            (memory (export "memory") 1)
            (global $calls (mut i32) (i32.const 0))
            (func (export "alloc") (param i32) (result i32) i32.const 64)
            (func (export "count") (param i32 i32) (result i64)
                (global.set $calls (i32.add (global.get $calls) (i32.const 1)))
                (i32.store (i32.const 0) (global.get $calls))
                i64.const 4)
            (func (export "trap") (param i32 i32) (result i64) unreachable))"#,
        )
        .expect("parses");
        let kept = futures::executor::block_on(runner.module([3; 32], Code::of(&counting)))
            .expect("an import-free module is kept");
        let call = |export| futures::executor::block_on(kept.call(export, b"text".to_vec()));
        assert_eq!(call("count"), Ok(1u32.to_le_bytes().to_vec()));
        assert_eq!(call("count"), Ok(2u32.to_le_bytes().to_vec()));
        assert_eq!(call("trap"), Err(Unanswered::Module));
        assert_eq!(
            call("count"),
            Ok(1u32.to_le_bytes().to_vec()),
            "the failed call's instance was kept"
        );
        let importing =
            wat::parse_str(r#"(module (import "env" "f" (func)) (memory (export "memory") 1))"#)
                .expect("parses");
        assert!(futures::executor::block_on(runner.module([4; 32], Code::of(&importing))).is_err());
    }

    #[test]
    fn code_nothing_holds_is_freed() {
        let runner = WasmtimeRunner::new(RunnerConfig {
            cache_dir: None,
            compile_apart: None,
        });
        let code = r#"(module
            (memory (export "memory") 1)
            (func (export "alloc") (param i32) (result i32) i32.const 64)
            (func (export "init"))
            (func (export "tick") (param i32 i32) (result i64) i64.const 0)
            (func (export "snapshot") (result i64) i64.const 0)
            (func (export "restore") (param i32 i32) (result i64) i64.const 0))"#;
        let hash = [8; 32];
        let code = wat::parse_str(code).expect("parses");
        let prepare = || prepared(&runner, hash, &code, 4 * PAGE).expect("compiles");
        let seat = || {
            let (land, landing) = Landing::channel();
            runner.instantiate(hash, SeatId("code-freed", 0), Entries::View, land);
            landing.try_recv().expect("lands at once")
        };
        let held = prepare();
        assert_eq!(held.source, CodeSource::Cold);
        assert_eq!(
            prepare().source,
            CodeSource::Memory,
            "held: not compiled again"
        );
        let Landed::Seated(instance) = seat() else {
            panic!("not seated");
        };
        drop(held);
        assert!(
            matches!(seat(), Landed::Seated(_)),
            "a running instance holds its code"
        );
        drop(instance);
        assert!(
            matches!(seat(), Landed::Fault(Fault::Runner(_))),
            "nothing holds the code: it is freed"
        );
        assert_eq!(prepare().source, CodeSource::Cold, "compiled again");
    }

    /// A module with no state to hand over (a program's notifier) is
    /// seated and ticked; asked for its state, it traps.
    #[test]
    fn a_module_without_snapshot_and_restore_seats_and_traps_when_asked() {
        let runner = WasmtimeRunner::new(RunnerConfig {
            cache_dir: None,
            compile_apart: None,
        });
        let code = r#"(module
            (memory (export "memory") 1)
            (func (export "alloc") (param i32) (result i32) i32.const 64)
            (func (export "init"))
            (func (export "tick") (param i32 i32) (result i64) i64.const 0))"#;
        let hash = [9; 32];
        let code = wat::parse_str(code).expect("parses");
        let _held = prepared(&runner, hash, &code, 4 * PAGE).expect("compiles");
        let (land, landing) = Landing::channel();
        runner.instantiate(hash, SeatId("headless", 0), Entries::View, land);
        let Ok(Landed::Seated(mut instance)) = landing.try_recv() else {
            panic!("not seated");
        };
        instance.begin_tick(Vec::new());
        assert!(matches!(landing.try_recv(), Ok(Landed::Frame(_))));
        instance.begin_snapshot();
        assert!(
            matches!(landing.try_recv(), Ok(Landed::Fault(Fault::Trap(words))) if words == "the view exports no snapshot")
        );
    }

    #[test]
    fn a_module_carrying_its_parts_runs_the_entries_its_seat_names() {
        let runner = WasmtimeRunner::new(RunnerConfig {
            cache_dir: None,
            compile_apart: None,
        });
        let code = wat::parse_str(view_runner::testing::VIEW_CARRYING_ITS_PARTS).expect("parses");
        let hash = [10; 32];
        let _held = prepared(&runner, hash, &code, 4 * PAGE).expect("compiles");
        for (entries, ran) in [
            (Entries::View, b"vv"),
            (Entries::Notifier, b"nn"),
            (Entries::Answers, b"aa"),
        ] {
            let (land, landing) = Landing::channel();
            runner.instantiate(hash, SeatId("carrying", 0), entries, land);
            let Ok(Landed::Seated(mut instance)) = landing.try_recv() else {
                panic!("not seated as {entries:?}");
            };
            instance.begin_init();
            assert!(matches!(landing.try_recv(), Ok(Landed::Inited)));
            instance.begin_tick(Vec::new());
            let Ok(Landed::Frame(frame)) = landing.try_recv() else {
                panic!("no frame as {entries:?}");
            };
            assert_eq!(frame.bytes, ran, "{entries:?}");
        }
        let (land, landing) = Landing::channel();
        runner.instantiate(hash, SeatId("carrying", 1), Entries::Notifier, land);
        let Ok(Landed::Seated(mut notifier)) = landing.try_recv() else {
            panic!("not seated");
        };
        notifier.begin_snapshot();
        assert!(matches!(
            landing.try_recv(),
            Ok(Landed::Fault(Fault::Trap(_)))
        ));
    }
}
