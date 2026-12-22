//! The wasmtime [`ViewRunner`]: the desktop's and Android's. It compiles a
//! view's code with Cranelift on the loader thread (`prepare`), once
//! `view_meter::accepts` takes it (the rule the iOS runner applies too, so
//! a view runs on every platform or on none), finds the
//! compiled module by the code's sha256 while anything holds it, and runs
//! each instance's calls on the thread that begins them (`new`: each answer
//! lands on the seat's [`Landing`] before `begin_*` returns) or on a thread
//! of the instance's own (`with_view_threads`). A call runs until it returns or traps;
//! `ViewLimits` bounds memory and tables at the `memory.view_bytes`
//! setting `prepare` was given; a grow past it traps as [`Fault::Memory`].
//!
//! Compiled code is kept across launches as one file per code
//! ([`code_file`]), mapped as it is (`Module::deserialize_file`): clean
//! pages the OS shares and drops. Where the OS will not map a file as code
//! (a hardened runtime), the file is read into memory instead.
//!
//! The wasm side of a view is here and nowhere else in the host: its store,
//! the panic hook it imports (`ducktape_view.panicked`) and the exports
//! the bytes cross through (`wire::abi`), entered by the seat's [`Entries`].

use crate::contract::{
    Code, CodeSource, Entries, Failure, Fault, FrameBytes, Landed, Landing, Prepared, RunnerConfig,
    SeatId, ViewInstance, ViewRunner,
};
use std::collections::{BTreeMap, HashMap};
use std::ffi::OsString;
use std::io::{Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, Weak};
use std::time::SystemTime;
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
    /// Describe modules by the sha256 of their bytes; `None` for bytes that
    /// do not compile.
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

type Described = Mutex<HashMap<[u8; 32], Option<Arc<Module>>>>;

struct Compiler {
    engine: Engine,
    dir: Option<PathBuf>,
    settings: u64,
    apart: Option<(PathBuf, [OsString; 3])>,
    ledger: Mutex<Ledger>,
}

/// The argument that runs this binary as a compile child
/// ([`compile_child`]), followed by `<signal traps 0|1> <cache dir> <file>
/// <offset> <len> <sha256>`: the code is the file's `len` bytes from
/// `offset` on, as the parent checked them (their hex sha256).
pub const COMPILE_APART: &str = "--compile-view";

/// What the cache dir keeps ([`Ledger`]).
const CACHE_BYTES: u64 = 512 << 20;

/// Compiled code, as long as something holds it, and the `view_bytes` it
/// was last prepared for.
type Compiled = (Weak<Module>, usize);

/// The cache dir's code files in the order they were last used, each with its bytes.
struct Ledger {
    limit: u64,
    bytes: u64,
    turns: u64,
    by_use: BTreeMap<u64, (PathBuf, u64)>,
    turn_of: HashMap<PathBuf, u64>,
}

impl Ledger {
    fn new(limit: u64) -> Self {
        Self {
            limit,
            bytes: 0,
            turns: 0,
            by_use: BTreeMap::new(),
            turn_of: HashMap::new(),
        }
    }

    fn used(&mut self, file: &Path) {
        let Some(turn) = self.turn_of.get(file).copied() else {
            return;
        };
        if let Some(entry) = self.by_use.remove(&turn) {
            self.turns += 1;
            self.turn_of.insert(file.to_owned(), self.turns);
            self.by_use.insert(self.turns, entry);
        }
    }

    fn kept(&mut self, file: PathBuf, bytes: u64) -> Vec<PathBuf> {
        let before = self.turn_of.remove(&file);
        if let Some((_, was)) = before.and_then(|turn| self.by_use.remove(&turn)) {
            self.bytes -= was;
        }
        self.turns += 1;
        self.turn_of.insert(file.clone(), self.turns);
        self.by_use.insert(self.turns, (file, bytes));
        self.bytes += bytes;
        let mut gone = Vec::new();
        while self.bytes > self.limit {
            let newest_alone = self.by_use.len() <= 1;
            if newest_alone {
                break;
            }
            let Some((_, (file, bytes))) = self.by_use.pop_first() else {
                break;
            };
            self.turn_of.remove(&file);
            self.bytes -= bytes;
            gone.push(file);
        }
        gone
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The engine every compile and every load runs on: Cranelift at `Speed`,
/// fuel on, the shell's trap mode. A parent and its compile child build it
/// alike, so the file one writes is the file the other maps.
fn engine(signals_based_traps: bool) -> Engine {
    let mut wasm = Config::new();
    wasm.cranelift_opt_level(OptLevel::Speed);
    wasm.consume_fuel(true);
    wasm.signals_based_traps(signals_based_traps);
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
    dir.join(format!("{hash}-{settings:016x}.cwasm"))
}

fn mapped(engine: &Engine, file: &Path) -> Option<Module> {
    mapped_else_read(engine, file, |engine, file| {
        // SAFETY: wasmtime checks the file's header (its version, the target,
        // every compile setting) and refuses a mismatch, but trusts the code in
        // it: whoever writes the file runs code here. It is ours: only this
        // binary writes it ([`keep`]), under the cache dir this user's shell
        // gave, named by the code and the settings ([`code_file`]), whole and
        // renamed into place, never written in place again, so no mapping
        // changes under a module (a prune unlinks it, which leaves a mapping
        // whole).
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
    let _ = std::fs::File::options()
        .write(true)
        .open(file)
        .and_then(|file| file.set_modified(SystemTime::now()));
    Some(module)
}

fn read_into_memory(engine: &Engine, file: &Path) -> wasmtime::Result<Module> {
    let compiled = std::fs::read(file)?;
    // SAFETY: the same file `mapped` trusts, read where the OS will not map a file as code
    unsafe { Module::deserialize(engine, &compiled) }
}

/// `compiled` written to `file` whole or not at all: a sibling of its own,
/// locked while it is written, synced, renamed into place. A reader never maps
/// half a file, and a crash never leaves one for the next launch to run. A write that fails (no
/// room, a dir not writable) is logged: the code compiles again next time.
fn keep(file: &Path, compiled: &[u8]) {
    static WRITES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = WRITES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let partial = file.with_extension(format!("{}-{n}.partial", std::process::id()));
    let written = file
        .parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|()| std::fs::File::create(&partial))
        .and_then(|mut kept| {
            let _ = kept.lock();
            kept.write_all(compiled)?;
            kept.sync_all()
        })
        .and_then(|()| std::fs::rename(&partial, file));
    if let Err(error) = written {
        tracing::warn!(reason = "view_code_unkept", file = %file.display(), %error);
        let _ = std::fs::remove_file(&partial);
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

    /// The [`engine`] in the shell's trap mode, compiled code kept under
    /// `config.cache_dir` when there is one.
    fn running_calls(config: RunnerConfig, calls: Calls) -> Self {
        let engine = engine(config.signals_based_traps);
        let traps = OsString::from(match config.signals_based_traps {
            true => "1",
            false => "0",
        });
        let apart = match (&config.cache_dir, config.compile_apart) {
            (Some(dir), Some(exe)) => Some((exe, [COMPILE_APART.into(), traps, dir.into()])),
            _ => None,
        };
        let mut ledger = Ledger::new(CACHE_BYTES);
        if let Some(dir) = &config.cache_dir {
            let gone = scanned(dir, &mut ledger);
            let _ = std::thread::Builder::new()
                .name("view-cache-upkeep".into())
                .spawn(move || removed(gone));
        }
        Self {
            compiler: Arc::new(Compiler {
                settings: settings(&engine),
                engine,
                dir: config.cache_dir,
                apart,
                ledger: Mutex::new(ledger),
            }),
            code: Mutex::default(),
            described: Arc::default(),
            calls,
        }
    }
}

impl Compiler {
    fn used(&self, hash: &[u8; 32]) {
        if let Some(dir) = &self.dir {
            lock(&self.ledger).used(&code_file(dir, hash, self.settings));
        }
    }

    fn kept(&self, file: &Path) {
        let Ok(meta) = std::fs::metadata(file) else {
            return;
        };
        let gone = lock(&self.ledger).kept(file.to_owned(), meta.len());
        removed(gone);
    }

    /// Compiles `code` (`hash`) into its file in a child of this binary,
    /// which reads the code out of the file it lies in, and says whether it
    /// found the compile there (`Disk`) or compiled it (`Cold`). Code held
    /// in memory only has no file for a child to read: it is compiled here.
    /// The child is handed `hash` and compiles only bytes that match it, so
    /// its exit 1 is this code not compiling: not logged, the compile here
    /// fails with the reason. A child that fails otherwise (the file changed
    /// since it was read here, or is gone) is logged, and the compile
    /// happens here as it did before there was a child.
    fn compile_apart(&self, hash: [u8; 32], code: Code<'_>) -> Option<CodeSource> {
        let (exe, args) = self.apart.as_ref()?;
        let (file, offset) = code.file?;
        let hash = noded_client::hex::hex_encode(&hash);
        let ran = Command::new(exe)
            .args(args)
            .arg(file)
            .args([&offset.to_string(), &code.bytes.len().to_string(), &hash])
            .stdin(Stdio::null())
            .output();
        match ran {
            Ok(output) if output.status.success() => match &output.stdout[..] {
                b"disk" => Some(CodeSource::Disk),
                _ => Some(CodeSource::Cold),
            },
            Ok(output) if output.status.code() == Some(1) => None,
            Ok(output) => {
                tracing::warn!(
                    reason = "compile_apart_failed",
                    %hash,
                    status = %output.status,
                    error = %String::from_utf8_lossy(&output.stderr).trim(),
                );
                None
            }
            Err(error) => {
                tracing::warn!(reason = "compile_apart_unavailable", %hash, %error);
                None
            }
        }
    }

    /// `code` (sha256 `hash`) as a module, and where it came from: its file
    /// mapped (`Disk`), else compiled into its file, by a child where there
    /// is one, and mapped (`Cold`). With no cache dir, or no file written
    /// (no room), it is compiled here and held in memory.
    fn compiled(&self, hash: [u8; 32], code: Code<'_>) -> Result<(Module, CodeSource), Failure> {
        let failed = |error: wasmtime::Error| Failure::Runner(error.to_string());
        let Some(dir) = &self.dir else {
            return Ok((
                Module::new(&self.engine, code.bytes).map_err(failed)?,
                CodeSource::Cold,
            ));
        };
        let file = code_file(dir, &hash, self.settings);
        if let Some(module) = mapped(&self.engine, &file) {
            lock(&self.ledger).used(&file);
            return Ok((module, CodeSource::Disk));
        }
        if let Some(source) = self.compile_apart(hash, code) {
            if let Some(module) = mapped(&self.engine, &file) {
                self.kept(&file);
                return Ok((module, source));
            }
            // the child compiled it and it is still not there (no room, or
            // the dir not writable): compiled here too
            tracing::warn!(
                reason = "compile_apart_missed",
                hash = %noded_client::hex::hex_encode(&hash),
            );
        }
        let compiled = compile_to(&self.engine, code.bytes, &file).map_err(failed)?;
        self.kept(&file);
        let module = match mapped(&self.engine, &file) {
            Some(module) => module,
            // SAFETY: what this engine compiled just now
            None => unsafe { Module::deserialize(&self.engine, &compiled) }.map_err(failed)?,
        };
        Ok((module, CodeSource::Cold))
    }
}

impl WasmtimeRunner {
    /// The engine, for the tests that build a module by hand.
    #[cfg(any(test, feature = "test-support"))]
    pub fn engine(&self) -> &Engine {
        &self.compiler.engine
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
                    let line = message.lines().next().unwrap_or_default();
                    caller.data_mut().panic = Some(line.to_owned());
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
        Ok(Self {
            store,
            exports,
            land: land.clone(),
            _code_held_while_running: module,
        })
    }
}

impl WasmtimeRunner {
    fn prepare(
        &self,
        hash: [u8; 32],
        code: Code<'_>,
        view_bytes: usize,
    ) -> Result<Prepared, Failure> {
        if let Some((module, bytes)) = lock(&self.code).get_mut(&hash)
            && let Some(module) = module.upgrade()
        {
            *bytes = view_bytes;
            self.compiler.used(&hash);
            return Ok(Prepared {
                source: CodeSource::Memory,
                hold: module,
            });
        }
        // compiled outside the lock, so unrelated views prepare at once; a
        // competing compile of the same code adopts the one kept first
        view_meter::accepts(code.bytes)
            .map_err(|refusal| Failure::Unsupported(refusal.to_string()))?;
        let (module, source) = self.compiler.compiled(hash, code)?;
        let mut kept = lock(&self.code);
        kept.retain(|_, (module, _)| module.strong_count() > 0);
        let module = match kept.get(&hash).and_then(|(module, _)| module.upgrade()) {
            Some(first) => first,
            None => Arc::new(module),
        };
        kept.insert(hash, (Arc::downgrade(&module), view_bytes));
        Ok(Prepared {
            source,
            hold: module,
        })
    }
}

impl ViewRunner for WasmtimeRunner {
    fn prepare<'a>(
        &'a self,
        hash: [u8; 32],
        code: Code<'a>,
        view_bytes: usize,
    ) -> rt::Fut<'a, Result<Prepared, Failure>> {
        Box::pin(async move { WasmtimeRunner::prepare(self, hash, code, view_bytes) })
    }

    fn holds_again(&self) -> bool {
        self.compiler.dir.is_some()
    }

    fn held(
        &self,
        hash: [u8; 32],
        view_bytes: usize,
    ) -> Option<Arc<dyn std::any::Any + Send + Sync>> {
        let dir = self.compiler.dir.as_ref()?;
        let kept = lock(&self.code)
            .get(&hash)
            .and_then(|(module, _)| module.upgrade());
        if let Some(module) = kept {
            return Some(module);
        }
        let file = code_file(dir, &hash, self.compiler.settings);
        let module = mapped(&self.compiler.engine, &file)?;
        let mut kept = lock(&self.code);
        kept.retain(|_, (module, _)| module.strong_count() > 0);
        let module = match kept.get(&hash).and_then(|(module, _)| module.upgrade()) {
            Some(first) => first,
            None => Arc::new(module),
        };
        kept.insert(hash, (Arc::downgrade(&module), view_bytes));
        Some(module)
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

    fn describe(
        &self,
        hash: [u8; 32],
        module: Code<'_>,
        op: Vec<u8>,
    ) -> rt::Fut<'static, Option<view_wire::methods::Description>> {
        let kept = lock(&self.described).get(&hash).cloned();
        let module = kept.is_none().then(|| {
            let file = module.file.map(|(path, at)| (path.to_owned(), at));
            (Arc::<[u8]>::from(module.bytes), file)
        });
        let (compiler, described) = (self.compiler.clone(), self.described.clone());
        Box::pin(async move {
            rt::task::blocking(move || {
                let compiled = match kept {
                    Some(compiled) => compiled,
                    None => {
                        let compiled = module.and_then(|(bytes, file)| {
                            let code = Code {
                                bytes: &bytes,
                                file: file.as_ref().map(|(path, at)| (path.as_path(), *at)),
                            };
                            view_meter::accepts(code.bytes).ok()?;
                            let (compiled, _) = compiler.compiled(hash, code).ok()?;
                            let bare = compiled.imports().len() == 0;
                            bare.then(|| Arc::new(compiled))
                        });
                        lock(&described).entry(hash).or_insert(compiled).clone()
                    }
                };
                ::describe::host::run(&compiler.engine, &*compiled?, &op)
            })
            .await
            .ok()
            .flatten()
        })
    }

    fn module(
        &self,
        hash: [u8; 32],
        module: Code<'_>,
    ) -> rt::Fut<'static, Option<Arc<dyn crate::contract::KeptModule>>> {
        let bytes = Arc::<[u8]>::from(module.bytes);
        let file = module.file.map(|(path, at)| (path.to_owned(), at));
        let compiler = self.compiler.clone();
        Box::pin(async move {
            rt::task::blocking(move || {
                let code = Code {
                    bytes: &bytes,
                    file: file.as_ref().map(|(path, at)| (path.as_path(), *at)),
                };
                view_meter::accepts(code.bytes).ok()?;
                let (module, _) = compiler.compiled(hash, code).ok()?;
                let bare = module.imports().len() == 0;
                let kept = Kept {
                    engine: compiler.engine.clone(),
                    module,
                    instance: Mutex::default(),
                };
                bare.then(|| {
                    Arc::new(WasmtimeModule(Arc::new(kept))) as Arc<dyn crate::contract::KeptModule>
                })
            })
            .await
            .ok()
            .flatten()
        })
    }

    fn code_memory(&self) -> Vec<crate::memory::HeldCode> {
        let held: Vec<([u8; 32], Arc<Module>, bool)> = lock(&self.code)
            .iter()
            .filter_map(|(hash, (module, _))| Some((*hash, module.upgrade()?, false)))
            .chain(
                lock(&self.described)
                    .iter()
                    .filter_map(|(hash, module)| Some((*hash, module.clone()?, true))),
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

/// One view's instance: where its calls run, what the last one left, and
/// the landing its answers go to.
pub struct WasmtimeInstance {
    hash: [u8; 32],
    meter: Arc<Mutex<Meter>>,
    land: Landing,
    runs: Runs,
}

/// Where an instance's calls run.
enum Runs {
    /// On the thread that begins each call.
    Here(Box<Running>),
    /// On the instance's own thread, which takes each call off this channel.
    OnItsThread(std::sync::mpsc::Sender<Call>),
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
    _code_held_while_running: Arc<Module>,
}

impl WasmtimeInstance {
    fn begin(&mut self, call: Call) {
        match &mut self.runs {
            Runs::Here(running) => running.answer(call, &self.meter),
            Runs::OnItsThread(calls) => {
                if calls.send(call).is_err() {
                    let ended = Fault::Runner("the view's thread has ended".into());
                    self.land.send(Landed::Fault(ended));
                }
            }
        }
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
        let seated = move |land: &Landing, meter, runs| {
            land.send(Landed::Seated(Box::new(WasmtimeInstance {
                hash,
                meter,
                land: land.clone(),
                runs,
            })));
        };
        match self {
            Self::InPlace => {
                if let Some((running, meter)) = build(&land) {
                    seated(&land, meter, Runs::Here(Box::new(running)));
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
                        seated(&destination, meter.clone(), Runs::OnItsThread(calls));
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
        for call in called {
            let answer = std::panic::AssertUnwindSafe(|| self.answer(call, meter));
            if std::panic::catch_unwind(answer).is_err() {
                lock(meter).ended();
                let panicked = Fault::Runner("the view's thread panicked".into());
                self.land.send(Landed::Fault(panicked));
                return;
            }
        }
    }

    fn answer(&mut self, call: Call, meter: &Mutex<Meter>) {
        arm(&mut self.store);
        let store = &mut self.store;
        let answered = match call {
            Call::Init => self.exports.init(store).map(|()| Landed::Inited),
            Call::Tick(events) => self
                .exports
                .tick(store, &events)
                .map(|frame| Landed::Frame(FrameBytes::of(frame))),
            Call::Snapshot => self.exports.snapshot(store).map(|state| match state {
                Ok(state) => Landed::Snapshot(state),
                Err(refusal) => Landed::SnapshotRefused(refusal),
            }),
            Call::Restore(state) => {
                self.exports
                    .restore(store, &state)
                    .map(|restored| match restored {
                        Ok(()) => Landed::Restored,
                        Err(refusal) => Landed::RestoreRefused(refusal),
                    })
            }
        };
        let mut measured = lock(meter);
        let landed = match answered {
            Ok(landed) => landed,
            Err(error) => {
                measured.stack = stack(&error);
                Landed::Fault(self.fault(&error))
            }
        };
        measured.took(self);
        drop(measured);
        self.land.send(landed);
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

impl ViewInstance for WasmtimeInstance {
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

    fn stop(self: Box<Self>) {}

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
    module: Module,
    instance: Mutex<Option<(Store<()>, wasmtime::Instance)>>,
}

impl crate::contract::KeptModule for WasmtimeModule {
    fn call(&self, export: &'static str, input: Vec<u8>) -> rt::Fut<'static, Option<Vec<u8>>> {
        let kept = self.0.clone();
        Box::pin(async move {
            rt::task::blocking(move || kept.call(export, &input))
                .await
                .ok()
                .flatten()
        })
    }
}

impl Kept {
    fn call(&self, export: &str, input: &[u8]) -> Option<Vec<u8>> {
        let mut held = lock(&self.instance);
        let (mut store, instance) = match held.take() {
            Some(running) => running,
            None => self.instantiated()?,
        };
        let answer = kept_call(&mut store, &instance, export, input);
        if answer.is_some() {
            *held = Some((store, instance));
        }
        answer
    }

    fn instantiated(&self) -> Option<(Store<()>, wasmtime::Instance)> {
        let mut store = Store::new(&self.engine, ());
        store.set_fuel(u64::MAX).ok()?;
        let instance = wasmtime::Instance::new(&mut store, &self.module, &[]).ok()?;
        Some((store, instance))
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
/// notifier hands no state over, and one entered by `Entries::Notifier`
/// binds neither.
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

    /// `bytes` in a buffer the view allocated and owns from the next call on.
    fn give(&self, store: &mut Store<HostState>, bytes: &[u8]) -> wasmtime::Result<(u32, u32)> {
        let len = u32::try_from(bytes.len())?;
        let ptr = self.alloc.call(&mut *store, len)?;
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

    fn init(&self, store: &mut Store<HostState>) -> wasmtime::Result<()> {
        self.init.call(store, ())
    }

    fn tick(&self, store: &mut Store<HostState>, events: &[u8]) -> wasmtime::Result<Vec<u8>> {
        let (ptr, len) = self.give(store, events)?;
        let packed = self.tick.call(&mut *store, (ptr, len))?;
        self.answer(store, packed)
    }

    /// The view's state, or its own word that it cannot hand it over now.
    fn snapshot(&self, store: &mut Store<HostState>) -> wasmtime::Result<Result<Vec<u8>, String>> {
        let packed = exported(&self.snapshot, "snapshot")?.call(&mut *store, ())?;
        self.result(store, packed)
    }

    fn restore(
        &self,
        store: &mut Store<HostState>,
        state: &[u8],
    ) -> wasmtime::Result<Result<(), String>> {
        let restore = exported(&self.restore, "restore")?;
        let (ptr, len) = self.give(store, state)?;
        let packed = restore.call(&mut *store, (ptr, len))?;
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
    use sha2::Digest as _;
    let number = |arg: &OsString| -> Option<u64> { arg.to_str()?.parse().ok() };
    let sha256 = |arg: &OsString| -> Option<[u8; 32]> {
        noded_client::hex::hex_decode(arg.to_str()?)
            .ok()?
            .try_into()
            .ok()
    };
    let called = || match args {
        [traps, dir, file, offset, len, hash] if traps == "0" || traps == "1" => Some((
            traps == "1",
            dir,
            Path::new(file),
            number(offset)?,
            number(len)?,
            sha256(hash)?,
        )),
        _ => None,
    };
    let Some((traps, dir, file, offset, len, checked)) = called() else {
        eprintln!(
            "usage: {COMPILE_APART} <signal traps 0|1> <cache dir> <file> <offset> <len> <sha256>, the code the file's len bytes from offset on, as the parent checked them"
        );
        return 2;
    };
    let code = match read_at(file, offset, len) {
        Ok(code) => code,
        Err(error) => {
            eprintln!("{}: {error}", file.display());
            return 2;
        }
    };
    let hash: [u8; 32] = sha2::Sha256::digest(&code).into();
    if hash != checked {
        let hex = noded_client::hex::hex_encode;
        eprintln!(
            "{}: the {len} bytes from {offset} on have sha256 {}, not the {} the parent checked: the file changed after the parent read it",
            file.display(),
            hex(&hash),
            hex(&checked),
        );
        return 2;
    }
    match compile_into(traps, dir.into(), &hash, &code) {
        Ok(CodeSource::Disk) => print!("disk"),
        Ok(_) => print!("cold"),
        Err((exit, error)) => {
            eprintln!("{error}");
            return exit;
        }
    }
    0
}

/// The `len` bytes of `file` from `offset` on: the code a compile child
/// compiles, read where its parent found it (a section of a program's blob
/// in the cache), so the parent never copies it to the child.
fn read_at(file: &Path, offset: u64, len: u64) -> std::io::Result<Vec<u8>> {
    let mut file = std::fs::File::open(file)?;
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

/// Compiles `code` (sha256 `hash`) into the file in `dir` a parent with
/// these `signals_based_traps` maps ([`code_file`]); whether it was there
/// already.
fn compile_into(
    signals_based_traps: bool,
    dir: PathBuf,
    hash: &[u8; 32],
    code: &[u8],
) -> Result<CodeSource, (i32, String)> {
    let engine = engine(signals_based_traps);
    let file = code_file(&dir, hash, settings(&engine));
    if mapped(&engine, &file).is_some() {
        return Ok(CodeSource::Disk);
    }
    compile_to(&engine, code, &file).map_err(|error| (1, first_line(&error)))?;
    Ok(CodeSource::Cold)
}

/// Its writer holds it locked ([`keep`]), and a process's locks end with it.
fn being_written(path: &Path) -> bool {
    std::fs::File::open(path)
        .is_ok_and(|file| matches!(file.try_lock(), Err(std::fs::TryLockError::WouldBlock)))
}

fn scanned(dir: &Path, ledger: &mut Ledger) -> Vec<PathBuf> {
    let (mut code, mut gone) = (Vec::new(), Vec::new());
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let (path, Ok(meta)) = (entry.path(), entry.metadata()) else {
            continue;
        };
        if meta.is_file() && path.extension().is_some_and(|ext| ext == "cwasm") {
            code.push((meta.modified().ok(), meta.len(), path));
        } else if !being_written(&path) {
            gone.push(path);
        }
    }
    code.sort_by_key(|(used, ..)| *used);
    for (_, bytes, path) in code {
        gone.extend(ledger.kept(path, bytes));
    }
    gone
}

fn removed(paths: Vec<PathBuf>) {
    for path in paths {
        let _ = match path.is_dir() {
            true => std::fs::remove_dir_all(&path),
            false => std::fs::remove_file(&path),
        };
    }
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
    use std::time::Duration;

    mod seating;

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
            let code =
                read_at(&blob, 6, code.len() as u64).map_err(|error| (2, error.to_string()))?;
            compile_into(
                true,
                dir.path().into(),
                &sha2::Sha256::digest(&code).into(),
                &code,
            )
        };
        assert!(matches!(child(&code), Ok(CodeSource::Cold)));
        assert!(matches!(child(&code), Ok(CodeSource::Disk)));
        assert!(matches!(child(b"not wasm"), Err((1, _))));
        let short = read_at(&blob, 6, 1 << 20).expect_err("past the file's end");
        assert!(
            short.to_string().contains("1048576 bytes from 6 on"),
            "{short}"
        );
        let runner = WasmtimeRunner::new(RunnerConfig {
            signals_based_traps: true,
            cache_dir: Some(dir.path().into()),
            compile_apart: None,
        });
        let hash = sha2::Sha256::digest(&code).into();
        let prepared = runner
            .prepare(hash, Code::of(&code), PAGE)
            .expect("prepares");
        assert!(matches!(prepared.source, CodeSource::Disk));
    }

    #[test]
    fn code_kept_past_the_limit_drops_the_least_used_while_the_runner_runs() {
        use sha2::Digest as _;
        let dir = tempfile::tempdir().expect("tempdir");
        let runner = WasmtimeRunner::new(RunnerConfig {
            signals_based_traps: true,
            cache_dir: Some(dir.path().into()),
            compile_apart: None,
        });
        let module = |n: u32| {
            wat::parse_str(format!(
                r#"(module
                (memory (export "memory") 1)
                (func (export "alloc") (param i32) (result i32) i32.const {n}))"#
            ))
            .expect("parses")
        };
        let prepare = |code: &[u8]| {
            let hash: [u8; 32] = sha2::Sha256::digest(code).into();
            runner
                .prepare(hash, Code::of(code), PAGE)
                .expect("prepares");
            code_file(dir.path(), &hash, runner.compiler.settings)
        };
        let first = prepare(&module(1));
        let bytes = std::fs::metadata(&first).expect("kept").len();
        lock(&runner.compiler.ledger).limit = bytes * 5 / 2;
        let second = prepare(&module(2));
        prepare(&module(1));
        let third = prepare(&module(3));
        assert!(first.exists(), "used after the second");
        assert!(!second.exists(), "used least recently");
        assert!(third.exists(), "kept last");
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
        let runner = |traps| {
            WasmtimeRunner::new(RunnerConfig {
                signals_based_traps: traps,
                cache_dir: Some(dir.path().into()),
                compile_apart: None,
            })
        };
        let (here, other) = (runner(true), runner(false));
        let file = code_file(dir.path(), &hash, here.compiler.settings);
        assert_eq!(
            here.prepare(hash, Code::of(&code), PAGE)
                .expect("compiles")
                .source,
            CodeSource::Cold
        );
        assert!(file.exists(), "kept as its own file");
        // a later launch: nothing in memory, the file mapped
        assert_eq!(
            runner(true)
                .prepare(hash, Code::of(&code), PAGE)
                .expect("maps")
                .source,
            CodeSource::Disk
        );
        // another engine's code under this engine's name
        assert_ne!(here.compiler.settings, other.compiler.settings);
        let _ = other
            .prepare(hash, Code::of(&code), PAGE)
            .expect("compiles");
        std::fs::copy(code_file(dir.path(), &hash, other.compiler.settings), &file)
            .expect("copies");
        assert!(
            mapped(&here.compiler.engine, &file).is_none(),
            "refused, not run"
        );
        let again = runner(true)
            .prepare(hash, Code::of(&code), PAGE)
            .expect("compiles");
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
        impl Write for Lines {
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
        let engine = engine(true);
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
        let engine = engine(true);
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

    /// The upkeep: code mapped least recently goes first until the rest
    /// fits; a write nobody holds any more and what an older build kept go,
    /// a write in hand stays.
    #[test]
    fn upkeep_drops_the_least_used_code_and_stale_leftovers() {
        let dir = tempfile::tempdir().expect("tempdir");
        let hours_ago = |hours: u64| SystemTime::now() - Duration::from_secs(hours * 3600);
        let file = |path: &Path, bytes: usize, at: SystemTime| {
            std::fs::write(path, vec![0; bytes]).expect("write");
            std::fs::File::options()
                .write(true)
                .open(path)
                .and_then(|file| file.set_modified(at))
                .expect("touch");
        };
        let at = |name: &str| dir.path().join(name);
        file(&at("old.cwasm"), 10, hours_ago(9));
        file(&at("new.cwasm"), 10, hours_ago(1));
        let (left, live) = (at("new.1-0.partial"), at("now.1-0.partial"));
        file(&left, 1, SystemTime::now());
        file(&live, 1, hours_ago(9));
        let writer = std::fs::File::open(&live).expect("the write in hand");
        writer.lock().expect("held");
        // wasmtime's own cache, as an older build kept it
        let modules = at("modules").join("wasmtime-46.0.3");
        std::fs::create_dir_all(&modules).expect("dirs");
        file(&modules.join("code"), 1, hours_ago(9));
        std::fs::File::open(at("modules"))
            .and_then(|dir| dir.set_modified(hours_ago(9)))
            .expect("touch");
        removed(scanned(dir.path(), &mut Ledger::new(15)));
        assert!(!at("old.cwasm").exists());
        assert!(at("new.cwasm").exists());
        assert!(!left.exists());
        assert!(live.exists());
        assert!(!at("modules").exists());
    }

    /// A grow past the module's own maximum is refused and counts nothing:
    /// a table grow that fits beside the memory the view really has, then a
    /// memory grow within its maximum and the budget, both succeed after
    /// it. Before, the refused grow's size stayed counted, and the table
    /// grow trapped past the budget.
    #[test]
    fn a_grow_refused_at_the_modules_own_maximum_counts_nothing() {
        let runner = WasmtimeRunner::new(RunnerConfig {
            signals_based_traps: true,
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
        let _held = runner
            .prepare(
                hash,
                Code::of(&wat::parse_str(&code).expect("parses")),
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
            signals_based_traps: true,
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
                runner
                    .prepare([nth as u8; 32], Code::of(&code), 4 * PAGE)
                    .err(),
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
            signals_based_traps: true,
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
            // an empty answer decodes to no description either way
            assert!(
                futures::executor::block_on(runner.describe(
                    hash,
                    Code::of(&module(more)),
                    b"op".to_vec()
                ))
                .is_none()
            );
            assert_eq!(lock(&runner.described)[&hash].is_some(), compiled, "{more}");
        }
    }

    #[test]
    fn a_kept_module_answers_on_one_instance_and_a_fresh_one_after_a_failed_call() {
        let runner = WasmtimeRunner::new(RunnerConfig {
            signals_based_traps: true,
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
        assert_eq!(call("count"), Some(1u32.to_le_bytes().to_vec()));
        assert_eq!(call("count"), Some(2u32.to_le_bytes().to_vec()));
        assert_eq!(call("trap"), None);
        assert_eq!(
            call("count"),
            Some(1u32.to_le_bytes().to_vec()),
            "the failed call's instance was kept"
        );
        let importing =
            wat::parse_str(r#"(module (import "env" "f" (func)) (memory (export "memory") 1))"#)
                .expect("parses");
        assert!(
            futures::executor::block_on(runner.module([4; 32], Code::of(&importing))).is_none()
        );
    }

    #[test]
    fn code_nothing_holds_is_freed() {
        let runner = WasmtimeRunner::new(RunnerConfig {
            signals_based_traps: true,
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
        let prepare = || {
            runner
                .prepare(hash, Code::of(&code), 4 * PAGE)
                .expect("compiles")
        };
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
            signals_based_traps: true,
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
        let _held = runner
            .prepare(hash, Code::of(&code), 4 * PAGE)
            .expect("compiles");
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

    /// A view's module carrying its notifier, seated as either: each seat
    /// runs the entries it was seated by, and a notifier's never the view's
    /// `init` or `tick` (each entry marks what it ran into the frame).
    #[test]
    fn a_module_carrying_its_notifier_runs_the_entries_its_seat_names() {
        let runner = WasmtimeRunner::new(RunnerConfig {
            signals_based_traps: true,
            cache_dir: None,
            compile_apart: None,
        });
        let code =
            wat::parse_str(view_runner::testing::VIEW_CARRYING_ITS_NOTIFIER).expect("parses");
        let hash = [10; 32];
        let _held = runner
            .prepare(hash, Code::of(&code), 4 * PAGE)
            .expect("compiles");
        for (entries, ran) in [(Entries::View, b"vv"), (Entries::Notifier, b"nn")] {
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
