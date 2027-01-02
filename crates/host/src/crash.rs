//! A crash report: where a screen or the app itself stopped, in numbers and words out of short lists, for whoever makes
//! them. It leaves the device by one road alone, a person's press on Send report over the very text that goes
//! ([`Asking`]), and nothing else here asks anything of that address. How a run ended is kept on the device until the
//! next one asks, and what was sent for as long as this build runs there ([`Sendings`]).

mod asking;
mod last_time;
mod sendings;
#[cfg(test)]
pub(crate) mod tests;

pub(crate) use asking::{Asking, WIDEST};
pub use last_time::{LastTime, at_the_foot};
use sendings::Sendings;

use crate::runtime::{DrawingReason, DrawingRefusal, ScreenStop};
use futures::future::LocalBoxFuture;
use gpui_kit::{App, AppContext as _, Entity};
use noded_client::Error;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::panic::PanicHookInfo;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use view_runner::trace::{self, MOST_STEPS, Step};

/// How the run before ended, as its panic wrote it.
const ENDED: &str = "crash.json";
/// The run itself, for finding what the system wrote of its end.
const OWN: &str = "run.json";
/// The last run that left no word, until what the system wrote of it is read: that may come after the next start.
const VANISHED: &str = "vanished.json";

/// The signals a report may name.
const SIGNALS: [&str; 7] = [
    "SIGABRT", "SIGBUS", "SIGFPE", "SIGILL", "SIGKILL", "SIGSEGV", "SIGTRAP",
];

/// What a shell says of its run as it starts.
#[derive(Default)]
pub struct Run {
    /// The full commit the app was built from; a build of anything else sends no report.
    pub commit: Option<&'static str>,
    pub keeps: Option<Box<dyn Keeps>>,
}

/// Where a run leaves word for the next one. A write is done once the call returns, since the app may be dying.
pub trait Keeps: Send + Sync {
    fn read(&self, name: &str) -> Option<String>;
    fn write(&self, name: &str, text: &str);
    fn remove(&self, name: &str);
}

/// Files in a folder of the device's own.
pub struct Folder(pub PathBuf);

impl Keeps for Folder {
    fn read(&self, name: &str) -> Option<String> {
        std::fs::read_to_string(self.0.join(name)).ok()
    }

    fn write(&self, name: &str, text: &str) {
        let _ = std::fs::write(self.0.join(name), text);
    }

    fn remove(&self, name: &str) {
        let _ = std::fs::remove_file(self.0.join(name));
    }
}

/// What came of a report that was sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Answer {
    Taken,
    /// This network runs a code of the program that the app's makers did not build.
    ChangedHere,
    Refused,
    /// It is certain that it did not arrive.
    NotTaken,
    /// Nobody answered, so it may have arrived.
    Unheard,
}

type Sends = Rc<dyn Fn(String) -> LocalBoxFuture<'static, Answer>>;

/// The road to whoever makes the app, there only for a build that can say what it was built from.
#[derive(Clone)]
pub(crate) struct Road {
    pub app: &'static str,
    pub sendings: Entity<Sendings>,
}

impl gpui_kit::Global for Road {}

async fn sent(address: &str, report: String) -> Answer {
    let answered = rt::task::entered(noded_client::post_elsewhere(address, report.into_bytes()));
    match answered.await {
        Ok(200) => Answer::Taken,
        Ok(403) => Answer::ChangedHere,
        Ok(400 | 413) => Answer::Refused,
        Ok(404) | Err(Error::Unreachable(_) | Error::Offline(_)) => Answer::NotTaken,
        Ok(_) | Err(_) => Answer::Unheard,
    }
}

/// The program whose screen stopped.
pub(crate) struct Ran<'a> {
    pub program: &'a str,
    /// The commit its code says it was built from.
    pub commit: &'a str,
    pub code: abi::BlobId,
}

fn drawing_reason(reason: DrawingReason) -> &'static str {
    match reason {
        DrawingReason::DuplicateId => "duplicate_id",
        DrawingReason::InvalidDrawing => "invalid_drawing",
        DrawingReason::UnreadableDrawing => "unreadable_drawing",
        DrawingReason::UndeclaredCapability => "undeclared_capability",
        DrawingReason::SpotlightRestriction => "spotlight_restriction",
    }
}

struct Stop<'a> {
    trap: &'a str,
    place: Option<&'a str>,
    stack: &'a [Step],
    /// The app's own build id, for reading the offsets of its stack.
    binary: Option<&'a str>,
    refusal: Option<&'a DrawingRefusal>,
}

/// Whether `said` is a commit in full: what a build of a tree that was changed since says is none.
pub(crate) fn is_commit(said: &str) -> bool {
    let is_digit = |digit: u8| matches!(digit, b'0'..=b'9' | b'a'..=b'f');
    said.len() == 40 && said.bytes().all(is_digit)
}

fn device() -> &'static str {
    match std::env::consts::OS {
        os @ ("macos" | "ios" | "linux" | "windows") => os,
        _ => "web",
    }
}

fn stack(steps: &[Step]) -> String {
    let step = |step: &Step| {
        let function = step.function.map(|at| format!("\"function\": {at}"));
        let offset = step.offset.map(|at| format!("\"offset\": {at}"));
        let numbers: Vec<String> = function.into_iter().chain(offset).collect();
        format!("{{{}}}", numbers.join(", "))
    };
    let steps: Vec<String> = steps.iter().map(step).collect();
    format!("[{}]", steps.join(", "))
}

/// The report's text as it is shown and sent: a field a line, and none that is not known.
fn report(app: &str, ran: Option<Ran>, stop: Stop) -> String {
    let code = ran.as_ref().map(|ran| abi::hex(ran.code.digest()));
    let words = [
        ("app", Some(app)),
        ("on", Some(device())),
        ("program", ran.as_ref().map(|ran| ran.program)),
        ("commit", ran.as_ref().map(|ran| ran.commit)),
        ("code", code.as_deref()),
        ("trap", Some(stop.trap)),
        ("place", stop.place),
        ("binary", stop.binary),
    ];
    let words = words.into_iter().filter_map(|(name, word)| {
        let word = serde_json::Value::from(word?);
        Some(format!("  \"{name}\": {word}"))
    });
    let steps = (!stop.stack.is_empty()).then(|| format!("  \"stack\": {}", stack(stop.stack)));
    let refusal = stop.refusal.map(|refusal| {
        let reason = serde_json::Value::from(drawing_reason(refusal.reason));
        let at = serde_json::json!(refusal.at);
        format!("  \"refusal\": {{\"reason\": {reason}, \"at\": {at}}}")
    });
    let fields: Vec<String> = words.chain(steps).chain(refusal).collect();
    format!("{{\n{}\n}}", fields.join(",\n"))
}

/// The same report for a second time, where nobody can say whether the first arrived.
fn again(report: &str) -> String {
    let fields = report.strip_suffix("\n}").unwrap_or(report);
    format!("{fields},\n  \"again\": true\n}}")
}

/// The report of a screen that stopped.
pub(crate) fn of_a_screen(app: &str, ran: Ran, stopped: &ScreenStop) -> String {
    let stop = match stopped {
        ScreenStop::Trace(trace) => Stop {
            trap: trace.as_ref().map_or("unknown", |trace| trace.trap),
            place: trace.as_ref().and_then(|trace| trace.place.as_deref()),
            stack: trace.as_ref().map_or(&[], |trace| trace.stack.as_slice()),
            binary: None,
            refusal: None,
        },
        ScreenStop::Refusal(refusal) => Stop {
            trap: "frame_refused",
            place: None,
            stack: &[],
            binary: None,
            refusal: Some(refusal),
        },
    };
    report(app, Some(ran), stop)
}

fn in_the_binary(offsets: Vec<u64>) -> Vec<Step> {
    let step = |offset| Step {
        function: None,
        offset: Some(offset),
    };
    offsets.into_iter().map(step).collect()
}

/// How a run ended: the report, and what a person copies, which has the panic's own words too.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Ended {
    report: String,
    copied: String,
}

/// A run, as the system knows it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Own {
    process: u32,
    app: String,
    binary: String,
}

impl Own {
    /// How this run ended where the system wrote it down: it took the app away with no word of the app's own.
    fn ended(&self) -> Option<Ended> {
        let end = own_trace::ended(self.process, &self.binary, MOST_STEPS)?;
        let known = SIGNALS.into_iter().find(|signal| **signal == end.signal);
        let stop = Stop {
            trap: known.unwrap_or("unknown"),
            place: None,
            stack: &in_the_binary(end.stack),
            binary: Some(&self.binary),
            refusal: None,
        };
        let report = report(&self.app, None, stop);
        Some(Ended {
            copied: report.clone(),
            report,
        })
    }
}

/// What the run before left of itself.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Left {
    Panicked(Ended),
    /// It ended with neither a panic nor a quit, as when the system stops it or the power goes.
    Vanished(Own),
}

fn read<T: DeserializeOwned>(keeps: &dyn Keeps, name: &str) -> Option<T> {
    serde_json::from_str(&keeps.read(name)?).ok()
}

fn write(keeps: &dyn Keeps, name: &str, kept: &impl Serialize) {
    if let Ok(text) = serde_json::to_string(kept) {
        keeps.write(name, &text);
    }
}

fn forgets(keeps: &dyn Keeps) {
    for name in [ENDED, OWN] {
        keeps.remove(name);
    }
}

/// What the run before left. Its panic is gone from the device as it is read; a run that vanished is asked after at
/// every start until its end is [`found`].
fn left(keeps: &dyn Keeps) -> Option<Left> {
    let (ended, own) = (read(keeps, ENDED), read::<Own>(keeps, OWN));
    forgets(keeps);
    if let Some(ended) = ended {
        return Some(Left::Panicked(ended));
    }
    if let Some(own) = own {
        write(keeps, VANISHED, &own);
    }
    read(keeps, VANISHED).map(Left::Vanished)
}

/// How the run that vanished ended was read, so no later start looks for it.
fn found() {
    if let Some(watched) = WATCHED.get() {
        watched.keeps.remove(VANISHED);
    }
}

/// This run, watched for a panic.
struct Watched {
    app: &'static str,
    binary: Option<String>,
    keeps: Arc<dyn Keeps>,
    has_panicked: AtomicBool,
}

static WATCHED: OnceLock<Watched> = OnceLock::new();

impl Watched {
    /// Keeps the first panic alone: one that ends the app brings others after it.
    fn panicked(&self, place: Option<&str>, stack: Vec<u64>, words: String) {
        if self.has_panicked.swap(true, Ordering::Relaxed) {
            return;
        }
        let stop = Stop {
            trap: "panic",
            place,
            stack: &in_the_binary(stack),
            binary: self.binary.as_deref(),
            refusal: None,
        };
        let ended = Ended {
            report: report(self.app, None, stop),
            copied: words,
        };
        write(&*self.keeps, ENDED, &ended);
    }
}

/// Opens the road for a build that has one, answers what the run before left and watches this one.
pub(crate) fn begins(run: Run, cx: &mut App) -> Option<Left> {
    let (app, address) = (run.commit?, publisher::REPORTS?);
    let keeps: Option<Arc<dyn Keeps>> = run.keeps.map(Arc::from);
    let sends: Sends = Rc::new(move |report| Box::pin(sent(address, report)));
    let sendings = cx.new(|_| Sendings::new(app, sends, keeps.clone()));
    cx.set_global(Road { app, sendings });
    let keeps = keeps?;
    let left = left(&*keeps);
    let binary = own_trace::binary();
    if let Some(binary) = &binary {
        let own = Own {
            process: rt::process::id(),
            app: app.to_owned(),
            binary: binary.clone(),
        };
        write(&*keeps, OWN, &own);
    }
    let _ = WATCHED.set(Watched {
        app,
        binary,
        keeps,
        has_panicked: AtomicBool::new(false),
    });
    left
}

/// A shell's panic hook tells of each panic here.
pub fn panicked(info: &PanicHookInfo<'_>, backtrace: &impl std::fmt::Display) {
    let Some(watched) = WATCHED.get() else {
        return;
    };
    let place = info.location();
    let place = place.and_then(|at| trace::place(&format!("{}:{}", at.file(), at.line())));
    let words = format!("App crash\nApp: {}\n{info}\n\n{backtrace}", app_named());
    let stack = own_trace::stack(MOST_STEPS);
    watched.panicked(place.as_deref(), stack, words);
}

/// The app was quit, so the next start has nothing to ask of this run.
pub fn quit() {
    if let Some(watched) = WATCHED.get() {
        forgets(&*watched.keeps);
    }
}

/// The app's build as nodes are told it.
pub(crate) fn app_named() -> String {
    noded_client::wire::client().unwrap_or_else(|| "unknown build".into())
}
