//! The loopback HTTP accessibility door reads trees and queues actions through WindowA11y.
//! QA clients use it to inspect and drive the app.
use futures::StreamExt as _;
use futures::channel::oneshot;
use gpui_kit::accesskit::{
    Action, ActionData, ActionRequest, NodeId, Role, Toggled, TreeId, TreeUpdate,
};
use gpui_kit::{AnyWindowHandle, App, AsyncApp, Window, WindowId};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::cell::RefCell;
use std::collections::HashMap;
use std::io::{Read as _, Write as _};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use ducktape_a11y_platform::Reading;
pub use ducktape_a11y_platform::WindowA11y;

mod actions;
pub mod audit;
#[cfg(any(test, feature = "test-support"))]
pub mod held;
mod http;
pub mod inspect;
#[cfg(feature = "frame-timing")]
mod measure;
pub mod natives;
pub mod shown;
#[cfg(test)]
pub(crate) mod tests;
mod tree;
#[cfg(any(test, feature = "test-support"))]
mod words;

use actions::{current, drag_by_id, perform, press_keys, read, shortcuts, type_text};
pub use http::{Calls, Opened, cli, follow, open};
pub use tree::{AxNode, modal_active, screen_names, snapshot};
use tree::{compact, delta, nearest, offers};

#[cfg(feature = "frame-timing")]
use measure::{Histograms, Measurement};

/// What a shell that times no frames measures: the counters alone, which a reset clears.
#[cfg(not(feature = "frame-timing"))]
#[derive(Default)]
struct Measurement {}

#[derive(Debug, Default, PartialEq)]
pub struct Filter {
    window: Option<String>,
    view: Option<String>,
}

impl Filter {
    fn keeps(&self, scope: &str) -> bool {
        let (window, view) = match scope.split_once('/') {
            Some((window, view)) => (window, Some(view)),
            None => (scope, None),
        };
        self.window.as_deref().is_none_or(|want| want == window)
            && self.view.as_deref().is_none_or(|want| Some(want) == view)
    }
}

#[derive(Debug, Deserialize, PartialEq)]
pub struct Act {
    id: String,
    action: String,
    #[serde(default)]
    value: Option<String>,
    #[serde(default)]
    deadline_ms: Option<u64>,
}

#[derive(Debug, Deserialize, PartialEq)]
pub struct Wait {
    #[serde(default)]
    role: Option<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    state: Option<String>,
    #[serde(default, rename = "in")]
    scope: Option<String>,
    #[serde(default)]
    gone: bool,
    deadline_ms: u64,
}

impl Wait {
    fn matches(&self, node: &AxNode) -> bool {
        self.role
            .as_deref()
            .is_none_or(|role| role.eq_ignore_ascii_case(&node.role))
            && self
                .name
                .as_deref()
                .is_none_or(|name| node.name.to_lowercase().contains(&name.to_lowercase()))
            && self
                .state
                .as_deref()
                .is_none_or(|state| node.state.contains(&state))
            && self.scope.as_deref().is_none_or(|scope| {
                node.scope == scope || node.scope.starts_with(&format!("{scope}/"))
            })
    }

    fn step(&self, nodes: &[AxNode], expired: bool) -> Option<Reply> {
        let found = nodes.iter().find(|node| self.matches(node));
        match (found, self.gone) {
            (Some(node), false) => Some(Reply::ok(json!({ "node": node }))),
            (None, true) => Some(Reply::ok(json!({ "gone": true }))),
            _ if expired => Some(Reply::new(
                408,
                json!({ "error": "deadline passed", "tree": compact(nodes) }),
            )),
            _ => None,
        }
    }
}

/// `POST /key`: what a keyboard sends to one window — `keys`, keystrokes as
/// GPUI parses them (`tab`, `shift-tab`, `enter`, `ctrl-k`, space-separated),
/// then `text`, one key per character, to whatever holds focus.
///
/// With `"delta": false` the press reads nothing (docs/perf/README.md): no
/// window's tree before or after, so it neither switches a11y on nor draws,
/// and the answer is `{}` instead of the delta (`deadline_ms`, which bounds
/// the settle, goes unused). `window` then resolves from the door's window
/// list alone, without a tree to find the focused node in: the named
/// window, else the first one served.
#[derive(Debug, Deserialize, PartialEq)]
pub struct Key {
    #[serde(default)]
    keys: String,
    #[serde(default)]
    text: String,
    #[serde(default)]
    window: Option<String>,
    #[serde(default)]
    deadline_ms: Option<u64>,
    #[serde(default = "yes")]
    delta: bool,
}

fn yes() -> bool {
    true
}

/// `POST /drag`: what a mouse sends to one window — a left press at `from`,
/// `steps` moves with the button held, a release at `to`. Logical px; with
/// `id`, local to that node's painted bounds, else window coordinates.
#[derive(Debug, Deserialize, PartialEq)]
pub struct Drag {
    #[serde(default)]
    id: Option<String>,
    from: [f32; 2],
    to: [f32; 2],
    #[serde(default)]
    steps: Option<u32>,
    #[serde(default)]
    window: Option<String>,
    #[serde(default)]
    deadline_ms: Option<u64>,
}

impl Drag {
    fn checked(&self) -> Result<u32, Reply> {
        let refuse = |error: &str| Reply::new(400, json!({ "error": error }));
        if self
            .from
            .iter()
            .chain(&self.to)
            .any(|edge| !edge.is_finite() || *edge < 0.)
        {
            return Err(refuse("coordinates are finite logical px, 0 or more"));
        }
        match self.steps {
            Some(0) => Err(refuse("steps is 1 or more")),
            Some(steps) => Ok(steps),
            None => Ok(4),
        }
    }
}

#[derive(Debug, PartialEq)]
pub enum Request {
    Tree {
        filter: Filter,
        compact: bool,
        bounds: bool,
    },
    Actions(Filter),
    Act(Act),
    Wait(Wait),
    Key(Key),
    Keys(Filter),
    Drag(Drag),
    Audit {
        filter: Filter,
        walk: bool,
        launcher: bool,
    },
    /// `GET /perf[?by=instance]`: the perf registry (docs/perf/README.md), by
    /// program unless asked by instance. Answered without a window read.
    Perf {
        by_instance: bool,
    },
    /// `POST /perf/reset`: opens a new measurement window (`measure::Measurement`).
    PerfReset,
    /// `GET /perf/frames`: the open measurement window's frames since the read before.
    PerfFrames,
    /// `POST /motion {"reduce": bool}`: the system's ask for less motion,
    /// set as the OS sets it (`App::set_reduce_motion`), so a walk can hold
    /// the designed animations still and put them back. Once set, gpui no
    /// longer follows the OS's own ask.
    Motion(Motion),
    /// `/inspect/*`: the views' own trees, not the accessibility tree
    /// (`inspect`).
    Inspect(inspect::Ask),
}

impl Request {
    /// Whether it does something in the app: two that do never run at once.
    fn acts(&self) -> bool {
        match self {
            Self::Act(_) | Self::Key(_) | Self::Drag(_) | Self::Motion(_) => true,
            Self::Audit { walk, .. } => *walk,
            Self::Inspect(ask) => ask.acts(),
            Self::Tree { .. }
            | Self::Actions(_)
            | Self::Wait(_)
            | Self::Keys(_)
            | Self::Perf { .. }
            | Self::PerfReset
            | Self::PerfFrames => false,
        }
    }
}

#[derive(Debug, Deserialize, PartialEq)]
pub struct Motion {
    reduce: bool,
}

#[derive(Debug, PartialEq)]
pub struct Reply {
    status: u16,
    body: String,
    revision: Option<u64>,
    working: Vec<String>,
}

impl Reply {
    fn new(status: u16, body: serde_json::Value) -> Self {
        Self {
            status,
            body: body.to_string(),
            revision: None,
            working: Vec::new(),
        }
    }

    fn ok(body: serde_json::Value) -> Self {
        Self::new(200, body)
    }

    fn revised(self, revision: u64, working: Vec<String>) -> Self {
        Self {
            revision: Some(revision),
            working,
            ..self
        }
    }
}

/// The tree the door last read of each window, and the revision: how many
/// reads found a window's tree unlike the one before, so a caller sees
/// whether the tree advanced between two answers.
#[derive(Default)]
pub struct Seen {
    trees: HashMap<String, TreeUpdate>,
    revision: u64,
}

impl Seen {
    fn saw(&mut self, name: &str, tree: &TreeUpdate) {
        if self.trees.get(name) != Some(tree) {
            self.trees.insert(name.to_owned(), tree.clone());
            self.revision += 1;
        }
    }
}

/// What one call reads: each window it came to, whose tree is built from then until the call ends.
struct Reader<'a> {
    seen: &'a RefCell<Seen>,
    windows: RefCell<HashMap<WindowId, Reading>>,
}

impl Reader<'_> {
    fn comes_to(&self, window: AnyWindowHandle, a11y: &WindowA11y) {
        let mut windows = self.windows.borrow_mut();
        windows
            .entry(window.window_id())
            .or_insert_with(|| a11y.read());
    }
}

/// A request and where its answer goes.
pub type Call = (Request, oneshot::Sender<Reply>);

/// One window the door serves: its door name (`console`, `console2`, …,
/// kept for the window's life: `Windows::served`), the shell's key for it,
/// and its handle.
pub type Served = (String, crate::runtime::WindowKey, AnyWindowHandle);

/// What a walk puts back once it ends (`Door::keep`).
pub type Restore = Box<dyn FnOnce(&mut App)>;

/// What a call puts back once it ends, answered or not.
type Kept = std::cell::Cell<Option<Restore>>;

pub type Stopped = (AnyWindowHandle, &'static str, String);

/// The end of the wait for one seat: what it does has landed, or its call has used a whole slice of fuel.
pub type Landing = futures::future::LocalBoxFuture<'static, ()>;

/// A seat the door no longer waits for: its window and its program.
pub type Working = (AnyWindowHandle, &'static str);

type Reached = (String, AnyWindowHandle, Rc<WindowA11y>);

/// What the door serves: the windows, by name, and the seats behind them.
pub struct Door<'a> {
    /// The windows it serves, by name.
    pub windows: &'a dyn Fn(&App) -> Vec<Served>,
    pub settle: &'a dyn Fn(&mut App) -> Option<Landing>,
    /// What the walk keeps before its arrows pick a radio group's choices
    /// (a pick saves) and puts back after, however the walk ends: the
    /// shell's own (`Kept`); `None` for a window that is not the shell's.
    pub keep: &'a dyn Fn(&Window, &App) -> Option<Restore>,
    /// The shell's command chords, `(control name, chord)`, for the audit.
    pub chords: &'a dyn Fn(&App) -> Vec<(String, String)>,
    /// Every seated view the inspector reads: its window, program and
    /// tree (`Seats::seated`).
    pub views: &'a dyn Fn(&App) -> Vec<inspect::Seated>,
    pub reach: &'a dyn Fn(AnyWindowHandle) -> Option<Rc<WindowA11y>>,
    pub stopped: &'a dyn Fn(&App) -> Vec<Stopped>,
    pub working: &'a dyn Fn(&App) -> Vec<Working>,
}

impl Door<'_> {
    /// The seats still working, as the tree names their scope: `<window>/<program>`.
    fn still_working(&self, cx: &App) -> Vec<String> {
        let served = (self.windows)(cx);
        let name = |of: AnyWindowHandle| {
            let served = served.iter().find(|(_, _, handle)| *handle == of);
            served.map(|(name, _, _)| name)
        };
        let working = (self.working)(cx).into_iter();
        working
            .filter_map(|(window, program)| Some(format!("{}/{program}", name(window)?)))
            .collect()
    }
}

fn deadline(ms: u64) -> Option<Instant> {
    Instant::now().checked_add(Duration::from_millis(ms))
}

fn passed(deadline: Option<Instant>) -> bool {
    deadline.is_some_and(|deadline| Instant::now() >= deadline)
}

async fn within<T>(
    waited: impl std::future::Future<Output = T>,
    until: Option<Instant>,
    cx: &mut AsyncApp,
) -> Option<T> {
    let Some(until) = until else {
        return Some(waited.await);
    };
    let deadline = cx
        .background_executor()
        .timer(until.saturating_duration_since(Instant::now()));
    futures::pin_mut!(waited, deadline);
    match futures::future::select(waited, deadline).await {
        futures::future::Either::Left((done, _)) => Some(done),
        futures::future::Either::Right(_) => None,
    }
}

async fn queued_work_runs(cx: &mut AsyncApp) {
    cx.spawn(async |_: &mut AsyncApp| {}).await;
}

/// Answers the door's calls on the app's thread until the door closes;
/// `follow` starts and stops recording what is drawn. Each call is answered
/// on its own and ends when its caller leaves; one that acts waits for the
/// one acting before it.
pub async fn serve(
    calls: futures::channel::mpsc::UnboundedReceiver<Call>,
    door: Door<'_>,
    cx: &mut AsyncApp,
) {
    let door = &door;
    let seen = &RefCell::new(Seen::default());
    let measurement = &RefCell::new(Measurement::default());
    let acting = &futures::lock::Mutex::new(());
    let cx = &*cx;
    calls
        .for_each_concurrent(None, |(request, mut reply)| {
            let mut cx = cx.clone();
            let kept = Kept::default();
            let reader = Reader {
                seen,
                windows: RefCell::default(),
            };
            async move {
                let answered = async {
                    let _acting = match request.acts() {
                        true => Some(acting.lock().await),
                        false => None,
                    };
                    answer(request, door, &reader, measurement, &kept, &mut cx).await
                };
                let answered = {
                    futures::pin_mut!(answered);
                    match futures::future::select(answered, reply.cancellation()).await {
                        futures::future::Either::Left((answered, _)) => Some(answered),
                        futures::future::Either::Right(_) => None,
                    }
                };
                drop(reader);
                if let Some(kept) = kept.take() {
                    cx.update(|cx| kept(cx));
                }
                let Some(answered) = answered else {
                    return;
                };
                let working = cx.update(|cx| door.still_working(cx));
                let _ = reply.send(answered.revised(seen.borrow().revision, working));
            }
        })
        .await;
}

async fn answer(
    request: Request,
    door: &Door<'_>,
    reader: &Reader<'_>,
    measurement: &RefCell<Measurement>,
    kept: &Kept,
    cx: &mut AsyncApp,
) -> Reply {
    let all = Filter::default();
    match request {
        Request::Tree {
            filter,
            compact: small,
            bounds,
        } => {
            let nodes = read(door, &filter, bounds, None, reader, cx).await;
            match small {
                true => Reply::ok(json!(compact(&nodes))),
                false => Reply::ok(json!(nodes)),
            }
        }
        Request::Actions(filter) => Reply::ok(json!(offers(
            &read(door, &filter, false, None, reader, cx).await
        ))),
        Request::Act(act) => {
            let until = act.deadline_ms.and_then(deadline);
            let before = read(door, &all, false, until, reader, cx).await;
            let Some(target) = before.iter().find(|node| node.id == act.id) else {
                return Reply::new(
                    404,
                    json!({ "error": "no such node", "nearest": nearest(&act.id, &before) }),
                );
            };
            if !target.actions.contains(&act.action.as_str()) {
                return Reply::new(
                    400,
                    json!({ "error": "not an action of this node", "actions": target.actions }),
                );
            }
            let name = target
                .scope
                .split('/')
                .next()
                .unwrap_or_default()
                .to_owned();
            let handle = cx
                .update(|cx| (door.windows)(cx))
                .into_iter()
                .find_map(|(window, _, handle)| (window == name).then_some(handle));
            let node = target.node;
            let reached = handle.and_then(|handle| Some((handle, (door.reach)(handle)?)));
            let Some((handle, a11y)) = reached else {
                return Reply::new(404, json!({ "error": "no such window" }));
            };
            let value = act.value.unwrap_or_default();
            let queued = perform(&a11y, node, &act.action, &value);
            if !queued {
                return Reply::new(
                    409,
                    json!({ "error": "the accessibility action was not queued" }),
                );
            }
            if act.action == "type" {
                read(door, &all, false, until, reader, cx).await;
                let _ = handle.update(cx, |_, window, cx| type_text(window, cx, &value));
            }
            let after = read(door, &all, false, until, reader, cx).await;
            Reply::ok(json!(delta(&before, &after)))
        }
        Request::Key(key) => {
            let until = key.deadline_ms.and_then(deadline);
            let before = match key.delta {
                true => read(door, &all, false, until, reader, cx).await,
                false => Vec::new(),
            };
            let Some(handle) = keyboard_window(key.window.as_deref(), &before, door, cx) else {
                return Reply::new(404, json!({ "error": "no such window" }));
            };
            let pressed = handle
                .update(cx, |_, window, cx| {
                    press_keys(window, cx, &key.keys, &key.text)
                })
                .unwrap_or_else(|_| Err("the window is gone".into()));
            if let Err(error) = pressed {
                return Reply::new(400, json!({ "error": error }));
            }
            if !key.delta {
                return Reply::ok(json!({}));
            }
            let after = read(door, &all, false, until, reader, cx).await;
            Reply::ok(json!(delta(&before, &after)))
        }
        Request::Drag(drag) => {
            if let Err(reply) = drag.checked() {
                return reply;
            }
            let until = drag.deadline_ms.and_then(deadline);
            let before = read(door, &all, false, until, reader, cx).await;
            let handle = match &drag.id {
                Some(id) => {
                    if !before.iter().any(|node| node.id == *id) {
                        return Reply::new(
                            404,
                            json!({ "error": "no such node", "nearest": nearest(id, &before) }),
                        );
                    }
                    keyboard_window(id.split_once(':').map(|(name, _)| name), &before, door, cx)
                }
                None => keyboard_window(drag.window.as_deref(), &before, door, cx),
            };
            let Some(handle) = handle else {
                return Reply::new(404, json!({ "error": "no such window" }));
            };
            let name = cx
                .update(|cx| (door.windows)(cx))
                .into_iter()
                .find_map(|(name, _, other)| (other == handle).then_some(name))
                .unwrap_or_default();
            let a11y = (door.reach)(handle);
            let sent = handle
                .update(cx, |_, window, cx| {
                    drag_by_id(&name, window, cx, a11y.as_deref(), &drag)
                })
                .unwrap_or_else(|_| Reply::new(404, json!({ "error": "no such window" })));
            if sent.status != 200 {
                return sent;
            }
            read(door, &all, false, until, reader, cx).await;
            sent
        }
        Request::Keys(filter) => {
            let before = read(door, &all, false, None, reader, cx).await;
            let Some(handle) = keyboard_window(filter.window.as_deref(), &before, door, cx) else {
                return Reply::new(404, json!({ "error": "no such window" }));
            };
            handle
                .update(cx, |_, window, cx| Reply::ok(json!(shortcuts(window, cx))))
                .unwrap_or_else(|_| Reply::new(404, json!({ "error": "no such window" })))
        }
        Request::Audit {
            filter,
            walk,
            launcher,
        } => {
            let before = read(door, &all, false, None, reader, cx).await;
            let Some(handle) = keyboard_window(filter.window.as_deref(), &before, door, cx) else {
                return Reply::new(404, json!({ "error": "no such window" }));
            };
            let name = cx
                .update(|cx| (door.windows)(cx))
                .into_iter()
                .find_map(|(name, _, other)| (other == handle).then_some(name))
                .unwrap_or_default();
            let gone = || Reply::new(404, json!({ "error": "no such window" }));
            let Some(a11y) = (door.reach)(handle) else {
                return gone();
            };
            let modal = modal_active(a11y.tree().as_ref());
            let shown: [Reached; 1] = [(name.clone(), handle, a11y.clone())];
            let opened = handle.update(cx, |_, window, cx| {
                kept.set(walk.then(|| (door.keep)(window, cx)).flatten());
                audit::Observer::open(
                    window,
                    cx,
                    walk,
                    modal,
                    |scope| filter.keeps(scope),
                    |window, _| current(&name, window, &a11y, true, reader),
                )
            });
            let Ok(mut observer) = opened else {
                return gone();
            };
            loop {
                match handle.update(cx, |_, window, cx| observer.press(window, cx)) {
                    Ok(true) => {}
                    Ok(false) => break,
                    Err(_) => return gone(),
                }
                presented(&shown, door, None, cx).await;
                let _ = handle.update(cx, |_, window, cx| observer.read(window, cx));
            }
            settled(door, None, cx).await;
            handle
                .update(cx, |_, window, cx| {
                    let mut reading = observer.finish(window, cx);
                    reading.chords = (door.chords)(cx);
                    reading.names = screen_names(a11y.tree().as_ref());
                    reading.refused =
                        audit::refused_in(&name, handle, (door.stopped)(cx), |scope| {
                            filter.keeps(scope)
                        });
                    Reply::ok(json!(audit::audit(&reading, launcher)))
                })
                .unwrap_or_else(|_| gone())
        }
        Request::Wait(wait) => {
            let deadline = deadline(wait.deadline_ms);
            loop {
                let nodes = read(door, &all, false, deadline, reader, cx).await;
                if let Some(reply) = wait.step(&nodes, passed(deadline)) {
                    return reply;
                }
                any_frame(door, deadline, cx).await;
            }
        }
        Request::Perf { by_instance } => {
            let served = cx.update(|cx| (door.windows)(cx));
            let mut windows = Vec::with_capacity(served.len());
            for (name, key, handle) in served {
                let id = handle.window_id();
                let read = handle.update(cx, |_, window, _| {
                    gpui_perf(window, id, &measurement.borrow())
                });
                let Ok(gpui) = read else {
                    continue;
                };
                let a11y = (door.reach)(handle).is_some_and(|a11y| a11y.is_read());
                windows.push(ServedPerf {
                    name,
                    key,
                    a11y,
                    gpui,
                });
            }
            perf_reply(by_instance, &windows)
        }
        Request::PerfReset => perf_reset(door, &mut measurement.borrow_mut(), cx),
        Request::PerfFrames => {
            let names: Vec<(WindowId, String)> = cx
                .update(|cx| (door.windows)(cx))
                .into_iter()
                .map(|(name, _, handle)| (handle.window_id(), name))
                .collect();
            perf_frames(&names, &mut measurement.borrow_mut())
        }
        Request::Inspect(ask) => inspect::answer(ask, door, cx).await,
        Request::Motion(Motion { reduce }) => {
            cx.update(|cx| cx.set_reduce_motion(reduce));
            Reply::ok(json!({}))
        }
    }
}

struct ServedPerf {
    name: String,
    key: crate::runtime::WindowKey,
    a11y: bool,
    gpui: serde_json::Value,
}

fn perf_off() -> Reply {
    Reply::new(
        409,
        json!({ "error": "perf is off: turn on Debug mode (Settings › About)" }),
    )
}

#[cfg(feature = "frame-timing")]
fn perf_reset(door: &Door<'_>, measurement: &mut Measurement, cx: &mut AsyncApp) -> Reply {
    if !crate::perf::on() {
        return perf_off();
    }
    let served = cx.update(|cx| (door.windows)(cx));
    let mut held_at_open = Vec::with_capacity(served.len());
    for (_, _, handle) in served {
        let id = handle.window_id();
        if let Ok(histograms) = handle.update(cx, |_, window, _| Histograms::of(window)) {
            held_at_open.push((id, histograms));
        }
    }
    measurement.open(held_at_open);
    Reply::ok(json!({ "reset": true }))
}

#[cfg(not(feature = "frame-timing"))]
fn perf_reset(_: &Door<'_>, _: &mut Measurement, _: &mut AsyncApp) -> Reply {
    if !crate::perf::on() {
        return perf_off();
    }
    crate::perf::reset();
    Reply::ok(json!({ "reset": true }))
}

fn perf_reply(by_instance: bool, windows: &[ServedPerf]) -> Reply {
    if !crate::perf::on() {
        return perf_off();
    }
    let mut snapshot = crate::perf::snapshot(by_instance);
    snapshot["a11y_on"] = json!(windows.iter().any(|window| window.a11y));
    for window in windows {
        let entry = &mut snapshot["windows"][window.key.0.to_string()];
        if entry.is_null() {
            *entry = json!({});
        }
        entry["name"] = json!(window.name);
        if !window.gpui.is_null() {
            entry["gpui"] = window.gpui.clone();
        }
    }
    Reply::ok(snapshot)
}

#[cfg(feature = "frame-timing")]
fn gpui_perf(window: &Window, id: WindowId, measurement: &Measurement) -> serde_json::Value {
    measurement.histograms(id, Histograms::of(window))
}

#[cfg(not(feature = "frame-timing"))]
fn gpui_perf(_: &Window, _: WindowId, _: &Measurement) -> serde_json::Value {
    serde_json::Value::Null
}

#[cfg(feature = "frame-timing")]
fn perf_frames(names: &[(WindowId, String)], measurement: &mut Measurement) -> Reply {
    match measurement.frames(names) {
        Some(frames) => Reply::ok(frames),
        None => Reply::new(
            409,
            json!({ "error": "no measurement is open: `ax perf --reset` opens one" }),
        ),
    }
}

#[cfg(not(feature = "frame-timing"))]
fn perf_frames(_: &[(WindowId, String)], _: &mut Measurement) -> Reply {
    Reply::new(
        409,
        json!({ "error": "this shell times no frames (a phone)" }),
    )
}

pub(crate) async fn settled(door: &Door<'_>, until: Option<Instant>, cx: &mut AsyncApp) {
    while let Some(landing) = cx.update(|cx| (door.settle)(cx).or_else(|| next_key_given(door, cx)))
    {
        if within(landing, until, cx).await.is_none() {
            return;
        }
    }
}

fn next_key_given(door: &Door<'_>, cx: &mut App) -> Option<Landing> {
    let working = (door.working)(cx);
    (door.windows)(cx).into_iter().find_map(|(_, _, window)| {
        let runs_what_views_command = (door.reach)(window).is_some_and(|a11y| a11y.presents());
        let waits_for_a_call_already_left = working.iter().any(|(busy, _)| *busy == window);
        let is_answered = runs_what_views_command && !waits_for_a_call_already_left;
        if !is_answered {
            return None;
        }
        let given = window
            .update(cx, |_, window, _| window.keyboard_moves())
            .ok()
            .flatten()?;
        let landing: Landing = Box::pin(async move {
            given.await.ok();
        });
        Some(landing)
    })
}

async fn presented(
    windows: &[Reached],
    door: &Door<'_>,
    until: Option<Instant>,
    cx: &mut AsyncApp,
) {
    queued_work_runs(cx).await;
    settled(door, until, cx).await;
    frames_shown(windows, until, cx).await;
    let read: Vec<WindowId> = (windows.iter())
        .map(|(_, handle, _)| handle.window_id())
        .collect();
    while let Some(change) = cx.update(|_| crate::render::web::tree_owed(&read)) {
        if within(change, until, cx).await.is_none() {
            return;
        }
        frames_shown(windows, until, cx).await;
    }
}

async fn frames_shown(windows: &[Reached], until: Option<Instant>, cx: &mut AsyncApp) {
    let owed: Vec<oneshot::Receiver<()>> = windows
        .iter()
        .filter_map(|(_, handle, a11y)| {
            handle
                .update(cx, |_, window, cx| owed_frame(window, cx, a11y))
                .ok()
                .flatten()
        })
        .collect();
    within(futures::future::join_all(owed), until, cx).await;
    for (_, handle, a11y) in windows {
        let _ = handle.update(cx, |_, window, cx| draw_unpresented(window, cx, a11y));
    }
}

fn draw_unpresented(window: &mut Window, cx: &mut App, a11y: &WindowA11y) {
    let unpresented_frame_owed = a11y.wants_frame() && !a11y.presents();
    if unpresented_frame_owed {
        window.draw(cx).clear(cx);
    }
}

fn owed_frame(
    window: &mut Window,
    cx: &mut App,
    a11y: &WindowA11y,
) -> Option<oneshot::Receiver<()>> {
    if !a11y.has_tree() {
        window.refresh();
    }
    draw_unpresented(window, cx, a11y);
    a11y.wants_frame().then(|| a11y.next_frame())
}

pub(crate) async fn any_frame(door: &Door<'_>, until: Option<Instant>, cx: &mut AsyncApp) {
    let change = cx.update(|cx| {
        (door.windows)(cx)
            .into_iter()
            .find_map(|(_, _, handle)| (door.reach)(handle))
            .map(|a11y| a11y.next_change_anywhere())
    });
    let Some(change) = change else {
        within(futures::future::pending::<()>(), until, cx).await;
        return;
    };
    within(change, until, cx).await;
}

fn keyboard_window(
    named: Option<&str>,
    nodes: &[AxNode],
    door: &Door<'_>,
    cx: &mut AsyncApp,
) -> Option<AnyWindowHandle> {
    let list = cx.update(|cx| (door.windows)(cx));
    let find = |want: &str| {
        list.iter()
            .find_map(|(name, _, handle)| (name == want).then_some(*handle))
    };
    match named {
        Some(named) => find(named),
        None => nodes
            .iter()
            .find(|node| node.state.contains(&"focused"))
            .and_then(|node| find(node.scope.split('/').next().unwrap_or_default()))
            .or_else(|| list.first().map(|(_, _, handle)| *handle)),
    }
}
