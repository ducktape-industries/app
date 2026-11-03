//! The guide's entity: its conversation (`ducktape_host::guide`), the conversation harness keeps
//! for it and the gateway its turns are sealed to, and the calls it performs on the app's
//! windows: a view's window opened, read, a thing of it ringed, waited on until it shows a name.
use super::entities::{Shared, Slice, Windows, spawn_on_runtime};
use super::layout;
use crate::runtime::WindowKey;
use ducktape_host::backend::guide::{self as sealed, Gateway};
use ducktape_host::guide::{Call, Done, Guide, Heard, Outcome, Then};
#[cfg(not(target_arch = "wasm32"))]
use gpui_kit::AnyWindowHandle;
use gpui_kit::{
    App, AppContext as _, Bounds, Context, Entity, Pixels, Task, WeakEntity, point, px, size,
};

const GATEWAY: &str = "guide";
const WINDOW_HEIGHT: f32 = 720.;
const INTERRUPTED: &str = "The person wrote to you before it showed.";
const UNSEEING: &str = "The person stopped letting you see their windows.";

/// A thing the guide rings: the window it is in, where, and its number.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Ring {
    pub(crate) window: WindowKey,
    pub(crate) bounds: Bounds<Pixels>,
    pub(crate) mark: u64,
}

#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
struct Seen {
    id: String,
    name: String,
    line: String,
    bounds: Option<[i32; 4]>,
}

/// Whose guide it is: the network and the account signed in on it.
#[derive(Clone, PartialEq)]
struct Whose {
    network: String,
    account: Option<u64>,
}

/// The conversation harness keeps for the guide, and the gateway its turns are sealed to.
#[derive(Clone)]
struct Thread {
    thread: u64,
    gateway: Gateway,
}

pub(crate) struct Guiding {
    windows: WeakEntity<Windows>,
    whose: Option<Whose>,
    guide: Option<Guide>,
    thread: Option<Thread>,
    ring: Entity<Slice<Option<Ring>>>,
    asking: Option<Task<()>>,
    waits: Vec<(String, Task<()>)>,
}

impl Guiding {
    pub(crate) fn new(windows: WeakEntity<Windows>, cx: &mut Context<Self>) -> Self {
        Self {
            windows,
            whose: None,
            guide: None,
            thread: None,
            ring: cx.new(|_| Slice::new(None)),
            asking: None,
            waits: Vec::new(),
        }
    }

    fn shared(&self, cx: &App) -> Option<Shared> {
        Some(self.windows.upgrade()?.read(cx).home_shared())
    }

    pub(crate) fn guide(&self) -> Option<&Guide> {
        self.guide.as_ref()
    }

    pub(crate) fn ring(&self) -> &Entity<Slice<Option<Ring>>> {
        &self.ring
    }

    fn current(&mut self, cx: &mut Context<Self>) -> Option<Shared> {
        let shared = self.shared(cx)?;
        let account = shared.account.read(cx);
        let signed_in = account.get().account.clone().flatten();
        let whose = Whose {
            network: account.network().to_owned(),
            account: signed_in.as_ref().map(|(number, _)| *number),
        };
        let same = self.whose.as_ref() == Some(&whose);
        if same {
            return Some(shared);
        }
        let person = signed_in.map_or_else(|| "there".to_owned(), |(_, name)| name);
        let rail = shared.rail.read(cx);
        let views = rail
            .rows()
            .iter()
            .map(|row| (row.program.to_owned(), row.label.clone()))
            .collect();
        self.guide = Some(Guide::new(&person, &whose.network, views));
        self.whose = Some(whose);
        self.thread = None;
        self.asking = None;
        self.waits.clear();
        self.ring.update(cx, |ring, cx| ring.set(None, cx));
        cx.notify();
        Some(shared)
    }

    pub(crate) fn open(&mut self, cx: &mut Context<Self>) {
        if self.current(cx).is_none() {
            return;
        }
        let extent = size(px(super::windows::POPOUT_MIN), px(WINDOW_HEIGHT));
        let at = Bounds::centered(None, extent, cx);
        let _ = self
            .windows
            .update(cx, |windows, cx| windows.open_own(layout::GUIDE, at, cx));
    }

    pub(crate) fn say(&mut self, words: &str, cx: &mut Context<Self>) {
        if self.current(cx).is_none() {
            return;
        }
        let Some(guide) = self.guide.as_mut() else {
            return;
        };
        if words.trim().is_empty() {
            return;
        }
        match guide.say(words) {
            Heard::Ask => self.ask(cx),
            Heard::Kept => {}
            Heard::Interrupt => self.end_waits(INTERRUPTED, cx),
        }
        cx.notify();
    }

    pub(crate) fn let_see(&mut self, seeing: bool, cx: &mut Context<Self>) {
        let Some(guide) = self.guide.as_mut() else {
            return;
        };
        guide.let_see(seeing);
        if !seeing {
            self.ring.update(cx, |ring, cx| ring.set(None, cx));
            self.end_waits(UNSEEING, cx);
        }
        cx.notify();
    }

    pub(crate) fn retry(&mut self, cx: &mut Context<Self>) {
        let retried = self.guide.as_mut().is_some_and(Guide::retry);
        if retried {
            self.ask(cx);
            cx.notify();
        }
    }

    fn ask(&mut self, cx: &mut Context<Self>) {
        let Some(guide) = self.guide.as_ref() else {
            return;
        };
        let mut turn = guide.turn("");
        let Some(shared) = self.shared(cx) else {
            return;
        };
        let Some(whose) = self.whose.clone() else {
            return;
        };
        let account = shared.account.read(cx);
        let client = account.client();
        let Whose { network, account } = whose;
        let kept = self.thread.clone();
        let work = async move {
            let opened = match kept {
                Some(kept) => Ok(kept),
                None => thread_of(&client, &network, account).await,
            };
            let kept = match opened {
                Ok(kept) => kept,
                Err(why) => return (None, Err(why)),
            };
            turn.model = kept.gateway.model().to_owned();
            let reply = sealed::ask(&client, &network, kept.thread, &kept.gateway, turn).await;
            (Some(kept), reply)
        };
        self.asking = Some(spawn_on_runtime(cx, work, |this, (kept, answered), cx| {
            this.asking = None;
            if kept.is_some() {
                this.thread = kept;
            }
            match answered {
                Ok(reply) => {
                    let then = this.guide.as_mut().map(|guide| guide.answered(reply));
                    match then {
                        Some(Then::Perform(calls)) => this.perform(calls, cx),
                        Some(Then::Ask) => this.ask(cx),
                        Some(Then::Listen) | None => {}
                    }
                }
                Err(why) => {
                    if let Some(guide) = this.guide.as_mut() {
                        guide.failed(why);
                    }
                }
            }
            cx.notify();
        }));
    }

    fn perform(&mut self, calls: Vec<(String, Call)>, cx: &mut Context<Self>) {
        for (call_id, call) in calls {
            let outcome = match call {
                Call::Open { link } => Some(self.opened(&link, cx)),
                Call::Look { view } => Some(self.looked(&view, cx)),
                Call::Point { view, id, mark } => Some(self.pointed(&view, &id, mark, cx)),
                Call::Wait { view, name } => self.waited(&call_id, &view, &name, cx),
            };
            if let Some(outcome) = outcome {
                self.done(&call_id, outcome, cx);
            }
        }
    }

    fn done(&mut self, call_id: &str, outcome: Outcome, cx: &mut Context<Self>) {
        self.waits.retain(|(waiting, _)| waiting != call_id);
        let ready = self
            .guide
            .as_mut()
            .is_some_and(|guide| guide.done(call_id, outcome));
        if ready {
            self.ask(cx);
        }
        cx.notify();
    }

    fn end_waits(&mut self, why: &str, cx: &mut Context<Self>) {
        let waits: Vec<String> = self.waits.drain(..).map(|(call_id, _)| call_id).collect();
        for call_id in waits {
            let ended = Outcome {
                line: None,
                told: Err(why.to_owned()),
            };
            self.done(&call_id, ended, cx);
        }
    }

    fn opened(&mut self, link: &str, cx: &mut Context<Self>) -> Outcome {
        let opened = self
            .windows
            .update(cx, |windows, cx| windows.open_link_window(link, None, cx));
        match opened {
            Ok(()) => Outcome {
                line: Some((Done::Opened, format!("Opened {link}"))),
                told: Ok(format!("{link} is opening in a window of its own")),
            },
            Err(_) => failed(format!("{link} did not open: the app is closing")),
        }
    }

    fn looked(&mut self, view: &str, cx: &mut Context<Self>) -> Outcome {
        match self.read(view, cx) {
            Ok((_, seen)) => Outcome {
                line: Some((Done::Looked, format!("Looked at {view}"))),
                told: Ok(listed(&seen)),
            },
            Err(why) => failed(why),
        }
    }

    fn pointed(&mut self, view: &str, id: &str, mark: u64, cx: &mut Context<Self>) -> Outcome {
        let (window, seen) = match self.read(view, cx) {
            Ok(read) => read,
            Err(why) => return failed(why),
        };
        let Some(thing) = seen.iter().find(|thing| thing.id == id) else {
            return failed(format!("{view} shows nothing with the id {id}: look again"));
        };
        let Some([left, top, right, bottom]) = thing.bounds else {
            return failed(format!("{id} has no place in {view}'s window"));
        };
        let bounds = Bounds {
            origin: point(px(left as f32), px(top as f32)),
            size: size(px((right - left) as f32), px((bottom - top) as f32)),
        };
        let ring = Some(Ring {
            window,
            bounds,
            mark,
        });
        self.ring.update(cx, |shown, cx| shown.set(ring, cx));
        Outcome {
            line: Some((Done::Pointed, format!("Pointed at {}", thing.name))),
            told: Ok(format!("{id} is ringed with {mark}")),
        }
    }

    fn waited(
        &mut self,
        call_id: &str,
        view: &str,
        name: &str,
        cx: &mut Context<Self>,
    ) -> Option<Outcome> {
        let seen = match self.read(view, cx) {
            Ok((_, seen)) => seen,
            Err(why) => return Some(failed(why)),
        };
        if let Some(thing) = seen.iter().find(|thing| thing.name.contains(name)) {
            return Some(saw(view, &thing.name, &seen));
        }
        let wait = match self.hear(call_id, view, cx) {
            Ok(wait) => wait,
            Err(why) => return Some(failed(why)),
        };
        self.waits.push((call_id.to_owned(), wait));
        if let Some(guide) = self.guide.as_mut() {
            guide.note(Done::Waiting, format!("Waiting for you in {view}"));
        }
        None
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Guiding {
    fn heard(&mut self, call_id: &str, cx: &mut Context<Self>) -> bool {
        let calls = self.guide.as_ref().map(Guide::calls).unwrap_or_default();
        let waited = calls.iter().find(|(called, _)| called == call_id);
        let Some((_, Call::Wait { view, name })) = waited.cloned() else {
            return true;
        };
        let seen = match self.read(&view, cx) {
            Ok((_, seen)) => seen,
            Err(why) => {
                self.done(call_id, failed(why), cx);
                return true;
            }
        };
        let Some(thing) = seen.iter().find(|thing| thing.name.contains(&name)) else {
            return false;
        };
        let outcome = saw(&view, &thing.name, &seen);
        self.done(call_id, outcome, cx);
        true
    }

    fn window(&self, view: &str, cx: &App) -> Result<(WindowKey, AnyWindowHandle), String> {
        let windows = self.windows.upgrade();
        let windows = windows.ok_or_else(|| "the app is closing".to_owned())?;
        let shown = windows.read(cx).shown(view, cx);
        shown.ok_or_else(|| format!("no window shows {view}: open it first"))
    }

    fn read(&self, view: &str, cx: &mut Context<Self>) -> Result<(WindowKey, Vec<Seen>), String> {
        let (key, handle) = self.window(view, cx)?;
        let a11y = crate::ax::reach(handle)
            .ok_or_else(|| format!("this platform shows the guide nothing of {view}"))?;
        let read = handle.update(cx, |_, window, cx| crate::ax::seen(view, &a11y, window, cx));
        let nodes = read.map_err(|_| format!("{view}'s window closed"))?;
        let seen = nodes.into_iter().map(|node| Seen {
            line: line_of(&node),
            bounds: node.bounds(),
            id: node.id,
            name: node.name,
        });
        Ok((key, seen.collect()))
    }

    fn hear(&self, call_id: &str, view: &str, cx: &mut Context<Self>) -> Result<Task<()>, String> {
        let (_, handle) = self.window(view, cx)?;
        let Some(a11y) = crate::ax::reach(handle) else {
            return Err(format!(
                "this platform tells the guide nothing of {view}'s changes: ask the person to \
                 say when they are done"
            ));
        };
        let call_id = call_id.to_owned();
        Ok(cx.spawn(async move |this, cx| {
            loop {
                if a11y.next_tree().await.is_err() {
                    return;
                }
                let heard = this.update(cx, |this, cx| this.heard(&call_id, cx));
                if heard.unwrap_or(true) {
                    return;
                }
            }
        }))
    }
}

#[cfg(target_arch = "wasm32")]
impl Guiding {
    fn read(&self, view: &str, _: &mut Context<Self>) -> Result<(WindowKey, Vec<Seen>), String> {
        Err(format!("the guide cannot see {view} in a browser"))
    }

    fn hear(&self, _: &str, view: &str, _: &mut Context<Self>) -> Result<Task<()>, String> {
        Err(format!("the guide cannot see {view} in a browser"))
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn line_of(node: &crate::ax::AxNode) -> String {
    let mut line = format!("{} {} \"{}\"", node.id, node.role, node.name);
    if let Some(value) = &node.value {
        line.push_str(&format!(" = \"{value}\""));
    }
    if !node.state.is_empty() {
        line.push_str(&format!(" ({})", node.state.join(", ")));
    }
    line
}

fn listed(seen: &[Seen]) -> String {
    let lines: Vec<&str> = seen.iter().map(|thing| thing.line.as_str()).collect();
    lines.join("\n")
}

fn saw(view: &str, name: &str, seen: &[Seen]) -> Outcome {
    Outcome {
        line: Some((Done::Saw, format!("Saw {name} in {view}"))),
        told: Ok(format!("{view} shows {name} now:\n{}", listed(seen))),
    }
}

async fn thread_of(
    client: &ducktape_host::backend::RpcClient,
    network: &str,
    account: Option<u64>,
) -> Result<Thread, String> {
    let agent = account.ok_or_else(|| "the guide needs an account".to_owned())?;
    let gateway = sealed::gateway(client, network, GATEWAY).await?;
    let thread = sealed::open(client, network, agent).await?;
    Ok(Thread { thread, gateway })
}

fn failed(why: String) -> Outcome {
    Outcome {
        line: Some((Done::Failed, why.clone())),
        told: Err(why),
    }
}
