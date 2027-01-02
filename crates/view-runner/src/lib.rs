//! The view runner's contract: what runs a view's code (wasmtime, JavaScriptCore, the page's own WebAssembly) and how its answers land.
//! It names no runtime and no window, so every runner builds on every target; the rules each runner keeps are in README.md.

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::Arc;

#[cfg(feature = "test-support")]
pub mod cases;
#[cfg(not(target_arch = "wasm32"))]
pub mod code_dir;
pub mod trace;

pub const SLICE: u64 = 250_000_000;

/// The caller's demand for code, independent of the runner's execution runtime.
pub enum Preparation {
    /// For work someone is waiting on now.
    Needed,
    /// For work that need not delay a needed preparation.
    Ahead,
    /// Emits the current demand first, then a new value as it changes. `true`
    /// means needed; `false`, a pending first value, or the stream ending means ahead.
    Following(rt::BoxStream<'static, bool>),
}

pub trait ViewRunner: Send + Sync + 'static {
    fn prepare<'a>(
        &'a self,
        hash: [u8; 32],
        code: Code<'a>,
        view_bytes: usize,
        preparation: Preparation,
    ) -> rt::Fut<'a, Result<Prepared, Failure>>;
    fn instantiate(&self, hash: [u8; 32], seat: SeatId, entries: Entries, land: Landing);
    fn describer(
        &self,
        hash: [u8; 32],
        module: Code<'_>,
    ) -> rt::Fut<'static, Result<Arc<dyn Describer>, Unanswered>>;
    fn module(
        &self,
        hash: [u8; 32],
        module: Code<'_>,
    ) -> rt::Fut<'static, Result<Arc<dyn KeptModule>, Unanswered>>;
    fn code_memory(&self) -> Vec<HeldCode> {
        Vec::new()
    }
    fn holds_again(&self) -> bool {
        false
    }
    fn held(
        &self,
        _hash: [u8; 32],
        _view_bytes: usize,
    ) -> Option<Arc<dyn std::any::Any + Send + Sync>> {
        None
    }
    fn kept(&self) -> BTreeSet<[u8; 32]> {
        BTreeSet::new()
    }
    fn forget(&self, _codes: &BTreeSet<[u8; 32]>) {}
    fn person_is_here(&self, _here: Here) {}
}

/// What showed that a person is at the app.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Here {
    /// It was behind another, or nowhere on the screen, and is in front again.
    Returned,
    Pressed,
}

#[derive(Clone, Copy, Debug)]
pub struct Code<'a> {
    pub bytes: &'a [u8],
    pub file: Option<(&'a Path, u64)>,
}

impl<'a> Code<'a> {
    pub fn of(bytes: &'a [u8]) -> Self {
        Self { bytes, file: None }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CodeSource {
    Memory,
    Disk,
    Cold,
}

impl CodeSource {
    pub fn name(self) -> &'static str {
        match self {
            Self::Memory => "memory",
            Self::Disk => "disk",
            Self::Cold => "cold",
        }
    }
}

#[derive(Clone)]
pub struct Prepared {
    pub source: CodeSource,
    pub hold: Arc<dyn std::any::Any + Send + Sync>,
}

pub trait ViewInstance: Send {
    fn code_hash(&self) -> [u8; 32];
    fn begin_init(&mut self);
    fn begin_tick(&mut self, events: Vec<u8>);
    fn begin_snapshot(&mut self);
    fn begin_restore(&mut self, snapshot: Vec<u8>);
    fn fuel_used(&self) -> u64;
    fn memory_bytes(&self) -> usize;
    fn debug_dump(&self) -> String;
    /// How the last call that failed did, for whoever makes the view.
    fn trace(&self) -> Option<trace::Trace>;
    fn memory_resident(&self) -> Option<u64> {
        None
    }
    fn stop(&mut self);
    #[cfg(feature = "test-support")]
    fn memory_for_test(&self) -> &[u8] {
        unimplemented!("only the wasmtime instance lends its memory to a test")
    }
    #[cfg(feature = "test-support")]
    fn memory_mut_for_test(&mut self) -> &mut [u8] {
        unimplemented!("only the wasmtime instance lends its memory to a test")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SeatId(pub &'static str, pub u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Entries {
    View,
    Notifier,
    Answers,
    Grammar,
}

pub mod testing {
    pub const VIEW_CARRYING_ITS_PARTS: &str = r#"(module
        (import "ducktape_view" "panicked" (func $panicked (param i32 i32)))
        (memory (export "memory") 1)
        (func (export "alloc") (param i32) (result i32) i32.const 64)
        (func (export "init") (i32.store8 (i32.const 0) (i32.const 118)))
        (func (export "tick") (param i32 i32) (result i64)
            (i32.store8 (i32.const 1) (i32.const 118)) (i64.const 2))
        (func (export "snapshot") (result i64) unreachable)
        (func (export "restore") (param i32 i32) (result i64) unreachable)
        (func (export "notify_init") (i32.store8 (i32.const 0) (i32.const 110)))
        (func (export "notify_tick") (param i32 i32) (result i64)
            (i32.store8 (i32.const 1) (i32.const 110)) (i64.const 2))
        (func (export "answers_init") (i32.store8 (i32.const 0) (i32.const 97)))
        (func (export "answers_tick") (param i32 i32) (result i64)
            (i32.store8 (i32.const 1) (i32.const 97)) (i64.const 2)))"#;
}

impl Entries {
    pub fn init(self) -> &'static str {
        match self {
            Self::View | Self::Grammar => "init",
            Self::Notifier => "notify_init",
            Self::Answers => "answers_init",
        }
    }

    pub fn tick(self) -> &'static str {
        match self {
            Self::View => "tick",
            Self::Notifier => "notify_tick",
            Self::Answers => "answers_tick",
            Self::Grammar => "highlight",
        }
    }
}

pub trait Watch: Send + Sync {
    fn past(&self, slices: u64);
    fn landed(&self);
}

#[derive(Clone)]
pub struct Landing {
    sender: async_channel::Sender<Landed>,
    reads_frames: bool,
    watch: Option<Arc<dyn Watch>>,
}

impl Landing {
    pub fn channel() -> (Self, async_channel::Receiver<Landed>) {
        Self::made(false)
    }

    pub fn reading_frames() -> (Self, async_channel::Receiver<Landed>) {
        Self::made(true)
    }

    fn made(reads_frames: bool) -> (Self, async_channel::Receiver<Landed>) {
        let (sender, receiver) = async_channel::unbounded();
        let landing = Self {
            sender,
            reads_frames,
            watch: None,
        };
        (landing, receiver)
    }

    pub fn watched(self, watch: Arc<dyn Watch>) -> Self {
        Self {
            watch: Some(watch),
            ..self
        }
    }

    /// The call in flight has used `slices` whole slices of fuel and goes on.
    pub fn past(&self, slices: u64) {
        if let Some(watch) = &self.watch {
            watch.past(slices);
        }
    }

    pub fn send(&self, landed: Landed) {
        if let Some(watch) = &self.watch {
            watch.landed();
        }
        let landed = match landed {
            Landed::Frame(frame) if self.reads_frames => Landed::Frame(frame.read()),
            landed => landed,
        };
        let _ = self.sender.try_send(landed);
    }
}

pub struct FrameBytes {
    pub bytes: Vec<u8>,
    pub read: Option<Result<Box<view_wire::Frame>, String>>,
}

impl FrameBytes {
    pub fn of(bytes: Vec<u8>) -> Self {
        Self { bytes, read: None }
    }

    fn read(self) -> Self {
        let read = match self.read {
            Some(read) => read,
            None => view_wire::decode::<view_wire::Frame>(&self.bytes).map(Box::new),
        };
        Self {
            bytes: self.bytes,
            read: Some(read),
        }
    }
}

pub enum Landed {
    Seated(Box<dyn ViewInstance>),
    Inited,
    Frame(FrameBytes),
    Snapshot(Vec<u8>),
    SnapshotRefused(String),
    Restored,
    RestoreRefused(String),
    Fault(Fault),
}

impl std::fmt::Debug for Landed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Seated(instance) => write!(f, "Seated({:02x?})", &instance.code_hash()[..4]),
            Self::Inited => f.write_str("Inited"),
            Self::Frame(frame) => write!(f, "Frame({} bytes)", frame.bytes.len()),
            Self::Snapshot(bytes) => write!(f, "Snapshot({} bytes)", bytes.len()),
            Self::SnapshotRefused(why) => write!(f, "SnapshotRefused({why})"),
            Self::Restored => f.write_str("Restored"),
            Self::RestoreRefused(why) => write!(f, "RestoreRefused({why})"),
            Self::Fault(fault) => write!(f, "Fault({fault})"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fault {
    Trap(String),
    Panicked(String),
    Memory,
    Runner(String),
}

impl std::fmt::Display for Fault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Trap(words) | Self::Panicked(words) | Self::Runner(words) => {
                f.write_str(words.lines().next().unwrap_or(words))
            }
            Self::Memory => f.write_str("this screen is past the device's program memory setting"),
        }
    }
}

pub trait Describer: Send + Sync {
    fn describe(&self, op: Vec<u8>) -> rt::Fut<'static, Result<describe::Said, Unanswered>>;
}

pub trait KeptModule: Send + Sync {
    fn call(
        &self,
        export: &'static str,
        input: Vec<u8>,
    ) -> rt::Fut<'static, Result<Vec<u8>, Unanswered>>;
}

/// Why an import-free module the host called answered nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unanswered {
    /// The module's own: the same module and input answer nothing every time.
    Module,
    /// The runner's, this once, in its words: asked again, it may answer.
    Runner(String),
}

impl From<rt::task::Lost> for Unanswered {
    fn from(lost: rt::task::Lost) -> Self {
        Self::Runner(lost.to_string())
    }
}

impl From<Failure> for Unanswered {
    fn from(failure: Failure) -> Self {
        match failure {
            Failure::Unsupported(_) => Self::Module,
            Failure::Runner(words) => Self::Runner(words),
        }
    }
}

impl From<Fault> for Unanswered {
    fn from(fault: Fault) -> Self {
        match fault {
            Fault::Trap(_) | Fault::Panicked(_) | Fault::Memory => Self::Module,
            Fault::Runner(words) => Self::Runner(words),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    Unsupported(String),
    Runner(String),
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unsupported(words) | Self::Runner(words) => f.write_str(words),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HeldCode {
    pub hash: [u8; 32],
    pub mapped: u64,
    pub resident: Option<u64>,
    pub describe: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_landing_reading_frames_lands_each_frame_read_and_a_plain_one_its_bytes() {
        let sent = view_wire::Frame {
            unchanged: true,
            ..Default::default()
        };
        let bytes = view_wire::encode(&sent);
        let (reading, read) = Landing::reading_frames();
        reading.send(Landed::Frame(FrameBytes::of(bytes.clone())));
        let Ok(Landed::Frame(landed)) = read.try_recv() else {
            panic!("no frame landed");
        };
        assert_eq!(landed.bytes, bytes);
        assert!(matches!(landed.read, Some(Ok(frame)) if frame.unchanged));
        let (reading, read) = Landing::reading_frames();
        reading.send(Landed::Frame(FrameBytes::of(b"not a frame".to_vec())));
        let Ok(Landed::Frame(landed)) = read.try_recv() else {
            panic!("no frame landed");
        };
        assert!(
            matches!(landed.read, Some(Err(_))),
            "a refused read lands as refused"
        );
        let (plain, unread) = Landing::channel();
        plain.send(Landed::Frame(FrameBytes::of(bytes.clone())));
        let Ok(Landed::Frame(landed)) = unread.try_recv() else {
            panic!("no frame landed");
        };
        assert_eq!(landed.bytes, bytes);
        assert!(landed.read.is_none());
    }
}
