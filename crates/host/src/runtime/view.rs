use super::*;

mod lifecycle;
mod requests;

// ---------- the view ----------

/// How long a press or key stays a view's activation: the web's transient
/// activation duration.
pub const ACTIVATION_EXPIRY: std::time::Duration = std::time::Duration::from_secs(5);

/// Where a redraw stands after its first half ([`View::begin_redraw`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Redraw {
    /// Nothing to deliver: no tick, nothing to answer.
    Quiet,
    /// No tick due, the requests still to route (a replacement's first
    /// tree): [`View::finish_redraw`] next.
    Ready,
    /// A tick begun: its frame lands, then [`View::finish_redraw`].
    Ticking,
}

/// What a fresh instance did with the state the drawn view left it. A trap
/// is not one of these — it takes the instance with it and is the load's
/// error. A refusal is the view's own word, reported before it builds
/// anything, so the instance is untouched and can start clean instead. A
/// death (`Fault::Runner`, its page gone) is no answer of the view's: the
/// state is still in hand, and the replacement waits for another try.
pub(super) enum Restored {
    Carried,
    Refused(String),
    Died(String),
}

/// What a death replay starts from (SPEC §6.5): the last accepted snapshot
/// (`None`: the view's `init`), when it was taken, and every tick's events
/// since, in order. An instance that dies is restored from it and replayed
/// to where it was (`revive`). `asked`: the view's tick count when a new
/// snapshot was last asked for, so one is asked at most once per tick,
/// whatever it answered (taken, refused, or the page died).
#[derive(Clone)]
pub(super) struct Kept {
    pub(super) snapshot: Option<Vec<u8>>,
    pub(super) at: Instant,
    pub(super) batches: Vec<Vec<u8>>,
    pub(super) asked: Option<u64>,
}

impl Kept {
    /// A fresh start's: replayed from `init`.
    fn new() -> Self {
        Self {
            snapshot: None,
            at: Instant::now(),
            batches: Vec::new(),
            asked: None,
        }
    }

    /// Whether the host keeps a replay for this view: a new instance's.
    pub(super) fn if_kept() -> Option<Self> {
        crate::contract::os()
            .limits()
            .snapshot_every
            .map(|_| Self::new())
    }
}

/// What a drawn view answered when asked for its state: the state, or the
/// view's own word that it cannot hand it over now. A trap is not one of
/// these: it ends the instance.
pub(super) enum Snapshot {
    Taken(Vec<u8>),
    Refused(String),
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Holding {
    pub secondary: bool,
    pub shift: bool,
    pub at: Option<(f32, f32)>,
}

/// One instantiated view: its wasm store and exports, the last frame it
/// sent, and everything the host keeps on its behalf between ticks — the
/// events owed to it, its pictures, and the
/// subscriptions it opened. Every subscription here (`props`,
/// `visibility`, `placement`, `offset`, `route`, `live`, `tasks`, `clocks`) has one
/// lifecycle: opened by a request, retired by its cancel in `redraw`, and
/// gone with the instance. A replacement prepared by `load` is a second
/// `View` seated over this one (`alive`, `staged`).
pub(super) struct View {
    /// The connection this instance started on, or was last reconnected
    /// to: its node requests and its `store` file go there, and only while
    /// it is still the app's (the same `rev`).
    pub connection: Connection,
    /// Transient user activation, as the web has it: when the host last
    /// received a real press or key aimed at this view's tree
    /// (`ViewTree::activate`, carried here by the seat's turn). Fresh for
    /// `ACTIVATION_EXPIRY`; a gated call (`link.open`, the clipboard) takes
    /// it, so one input admits one call (`take_activation`).
    pub activation: Option<rt::time::Instant>,
    pub held: Holding,
    pub program: &'static str,
    /// The seat entity showing this seat (`Seat.instance`;
    /// 0 for a preloaded seat no tab has claimed): with `program`, the key
    /// this instance's perf samples land under.
    pub instance: u64,
    /// The manifest's name: what a registered view's tab is called.
    pub name: String,
    /// The manifest's icon: what the view's tab draws on a folded menu bar;
    /// empty when the view declares none.
    pub icon: String,
    /// The manifest's tint: the colour of the program's tile where a phone
    /// lists it; `Tint::None` when the view declares none.
    pub tint: Tint,
    pub group: Option<String>,
    pub order: Option<u32>,
    /// The manifest's description: what Home's tile and product page say.
    pub description: String,
    /// The capabilities the manifest declares: a method whose capability is
    /// not among them is refused before it is routed.
    pub capabilities: Vec<Capability>,
    /// The manifest's `MIN_WINDOW_WIDTH`: the narrowest the view is laid
    /// out, and so the narrowest a window holding it is sized.
    pub min_width: u32,
    /// The manifest's `WINDOW_WIDTH`: the width a desk window holding the
    /// view opens at; none for the desk's own share.
    pub width: Option<u32>,
    pub height: Option<u32>,
    /// The manifest's `wire_id`: the wire the view was built against. A
    /// view built against another than this app's runs all the same, and
    /// whatever then fails says so ([`View::failure`]).
    pub wire: String,
    /// The code this instance was seated from (`seated_from`), kept so a
    /// seat its pane let go steps back to it (`seat::let_go`) rather than
    /// loading again; none for an instance seated another way.
    pub(super) code: Option<Box<ViewCode>>,
    /// The undeclared capabilities already logged, so each is logged once.
    pub undeclared_logged: Vec<Capability>,
    // What this view's frames carried that this app could not read
    // (`unknowns`), each logged once.
    pub unknown_logged: Vec<String>,
    /// The running instance (`contract::ViewInstance`), and the runner that
    /// seated it: a sibling (a fresh start after a failed restore) is
    /// seated by the same one.
    running: Box<dyn ViewInstance>,
    runner: Arc<dyn ViewRunner>,
    /// The instance's answers (`contract::Landing`), drained after each
    /// call begun.
    landing: async_channel::Receiver<Landed>,
    /// The tick in flight's `tick.call` timer: from its call to its landing.
    tick_call: Option<crate::perf::Timer>,
    /// A tick begun, its frame not landed: whichever seat turns next waits
    /// for it before it begins another.
    ticking: bool,
    /// What a death replay starts from, where the host keeps one
    /// (`Limits::snapshot_every`; none on the desktop).
    pub(super) kept: Option<Kept>,
    /// A page's death, taken off its landing where it could not be taken up
    /// again at once (`View::revive` begins calls). The tick in flight's,
    /// in the background or in `Seat::hide`'s last update: the tick stays
    /// in flight, and the turn that next takes the view up (in front again)
    /// starts its wait from this. One outside a tick, under a kept
    /// snapshot or a swap's handover: the seat's next turn in front takes
    /// it up before anything else begins a call (`seat::take_up`).
    pub(super) parked: Option<Landed>,
    /// The view's events for its next tick.
    pub pending: Vec<wire::Event>,
    /// The host's facts as the view last heard them: the theme, whether
    /// the device's pointer is a finger, the body it is laid out in, the
    /// reader's UTC offset. Each crosses once (`sync_theme`,
    /// `sync_pointer`, `sync_viewport`, `sync_offset`), and a replacement
    /// hears them before its first frame (`seed`).
    pub theme_sent: Option<(bool, design::Look)>,
    pub touch_sent: Option<bool>,
    pub viewport_sent: Option<(f32, f32)>,
    pub rem_sent: Option<f32>,
    pub offset_sent: Option<i32>,
    pub keys_sent: Option<bool>,
    /// The events every tick carried, in order, for tests of what a view
    /// knew when it drew.
    #[cfg(any(test, feature = "test-support"))]
    pub ticked_with: Vec<Vec<wire::Event>>,
    /// Requests wait for the native layout of a frame that still mounts
    /// their target, inside this instance only.
    pub widget_commands: Vec<(u64, wire::WidgetCommand)>,
    /// The last frame, its `root` kept across `unchanged` ticks and patched
    /// in place by a frame that carries patches instead of a tree.
    pub frame: wire::Frame,
    /// The style table of `frame.root`: a whole frame's entries, and each
    /// one a later frame brought.
    pub styles: wire::Styles,
    pub frame_reports: wire::SanitizeReport,
    pub display_diagnostics: display_diagnostics::DisplayDiagnostics,
    pub installed_generation: Option<u64>,
    /// Bumped when `frame.root` changes: the widget rebuilds when it sees a
    /// number it has not rendered.
    pub frame_rev: u64,
    pub touched: Touched,
    pub list_commands: ListCommands,
    /// What the view built for tooltip routes since the seat last took
    /// them, each with the table of the frame it came in: for the tree the
    /// seat draws, which keeps them by route.
    pub tooltip_responses: Vec<(wire::TooltipResponse, wire::Styles)>,
    pub ticks: u64,
    /// Every picture the view has sent, by hash: the bytes cross once.
    pub pictures: Pictures,
    /// The view's `<program>.props` subscription, once it asked, and the
    /// props it was last given on it.
    pub props_subscription: Option<u64>,
    pub props_sent: Option<Vec<u8>>,
    /// The props its `store.changes` last followed (`store::follow`),
    /// whether or not it subscribed to them.
    pub props_followed: Option<Vec<u8>>,
    pub visible: bool,
    pub visibility_change: Option<bool>,
    pub visibility_subscriptions: Vec<u64>,
    /// `visible`, for the kernel's tasks: on a phone a node subscription
    /// follows the node only while its view is on screen
    /// (`kernel::node::Wanted`).
    pub(crate) on_screen: tokio::sync::watch::Sender<bool>,
    pub(crate) presented: tokio::sync::watch::Sender<bool>,
    /// Whether the app is in front (`kernel::set_in_front`), as this
    /// view's tasks read it.
    pub(crate) in_front: tokio::sync::watch::Receiver<bool>,
    /// Where its pane is (`host.placement`), as the seat last placed it,
    /// the change not told yet, and the subscriptions that hear it.
    pub placement: wire::methods::Placement,
    pub placement_change: Option<wire::methods::Placement>,
    pub placement_subscriptions: Vec<u64>,
    pub debug_mode: tokio::sync::watch::Receiver<bool>,
    pub debug_subscriptions: Vec<u64>,
    /// The view's `perf.record` subscriptions, each holding the perf counters on.
    pub record_holds: Vec<(u64, crate::perf::Watching)>,
    /// Whether this platform keeps a window above others: what a
    /// `host.float` reply says it could do (the seat places it).
    pub keeps_above: bool,
    /// Whether this host floats a pane at all (`OsFacts::floats`).
    pub floats: bool,
    /// `host.route` subscriptions; the first is handed a pending link route.
    pub route_subscriptions: Vec<u64>,
    pub answer_subscriptions: Vec<u64>,
    /// What the view asked the app to do this redraw.
    pub intents: Vec<Intent>,
    /// The kernel's answers to this view's node calls, on their way in.
    pub replies: Arc<kernel::Replies>,
    /// The view's `program.changes` subscriptions and the program each one
    /// watches: told on every block that wrote to that program.
    pub live_subscriptions: Vec<(u64, String)>,
    pub(in crate::runtime) joints: kernel::Joints,
    pub(in crate::runtime) carried: kernel::Carried,
    /// The tracks this view publishes, where its `live.send`s go.
    pub tracks: kernel::live::Tracks,
    #[cfg(feature = "sockets")]
    pub sockets: kernel::socket::Sockets,
    #[cfg(feature = "call")]
    pub voice_calls: kernel::voice::Calls,
    pub allowed: super::consent::Allowed,
    pub hosts: Vec<String>,
    /// Pending host requests and subscriptions, each owned by this view
    /// the kernel opened for it: retired with the cancel, and with the view.
    pub tasks: Vec<(u64, kernel::NodeTask)>,
    pub clipboard: clipboard::Clipboard,
    /// The texts the view opened (`code.open`), whose rows its tree colours.
    pub code_texts: super::code::Sources,
    /// The `file.pick`s asked since the last turn, the picker opened for
    /// each after it; and the files of the latest pick, held open for the
    /// view's `op.put`.
    pub picker: picker::Picker,
    /// The view's `clock.ticks` subscriptions: the period it asked for and
    /// the instant its next item is due. A view has no clock of its own,
    /// so periodic view subscriptions use this list — driven from the window
    /// thread's own redraw, never from a thread that would have to wake it.
    pub clocks: Vec<kernel::Clock>,
    /// The trap that ended the view, if one did. A faulted view never ticks again.
    pub fault: Option<String>,
    pub(crate) past_memory: bool,
    /// sha256 of the view bytes this instance was built from; none for a
    /// file the developer's override supplies.
    pub hash: Option<[u8; 32]>,
    /// This instance's identity: a replacement prepared against it is
    /// installed only over it.
    pub alive: Arc<()>,
    /// A replacement's first tree is in `frame` with its requests still
    /// to dispatch — the first redraw does that, without another tick.
    pub staged: bool,
    /// A program's notifier, not a pane's view (`runtime::notifier`), and
    /// the entries it is seated by: no tree, ticked with borsh answers and
    /// answering a borsh turn (`wire::notifier`), never on the window thread.
    pub(crate) notifier: Option<crate::contract::Entries>,
    /// The route this view last named as the one it shows (`host.showing`),
    /// which `host.screen` lists while the view is on screen.
    pub(crate) showing: Option<String>,
    pub(crate) item_asks: Option<u64>,
    pub(crate) asked_items: std::collections::BTreeMap<u64, String>,
    pub(crate) framed: wire::methods::Framed,
    pub(crate) framed_follow: Option<u64>,
    pub(crate) frame_asks: std::collections::BTreeMap<u64, u64>,
    pub(crate) heard_asks: std::collections::BTreeSet<u64>,
    /// Whom a notifier runs for when not the person at this device
    /// (`notifier::Recipient`): its centre, store and banners are the
    /// recipient's. `None` for every pane's view.
    pub(crate) recipient: Option<Arc<notifier::Recipient>>,
    /// The accounts a notifier tells at once, in each one's name (`notifier::Fanout`). `None`
    /// for every pane's view and every notifier that runs for one account.
    pub(crate) fanout: Option<notifier::FanoutSeat>,
}

impl View {
    pub(super) fn debug_dump(&self) -> String {
        let hash = noded_client::hex::hex_encode(&self.running.code_hash());
        format!(
            "View SHA256: {hash}\nView wire: {}\nCompleted ticks: {}\n{}",
            self.wire,
            self.ticks,
            self.running.debug_dump(),
        )
    }

    pub fn perf_key(&self) -> crate::perf::Key {
        crate::perf::Key::View {
            program: self.program,
            instance: self.instance,
        }
    }

    /// How much of the budget the last call into the view took.
    pub fn fuel_used(&self) -> u64 {
        self.running.fuel_used()
    }

    /// The view's linear memory, in bytes, as its runner reports it
    /// (`ViewInstance::memory_bytes`).
    pub fn memory_bytes(&self) -> usize {
        self.running.memory_bytes()
    }

    pub fn memory_resident(&self) -> Option<u64> {
        self.running.memory_resident()
    }

    /// The answer to the call just begun, when it lands: before the call
    /// returned where the runner runs it in place, later where it runs on
    /// the view's own thread or across a process boundary.
    async fn landed(&mut self) -> Landed {
        let landed = next(&self.landing).await;
        self.past_memory |= matches!(landed, Landed::Fault(Fault::Memory));
        landed
    }

    /// The answer to the call just begun, taken at once, as a test takes it
    /// on the wasmtime runner, which lands it before the call returns.
    #[cfg(test)]
    fn at_once(&mut self) -> Landed {
        self.landing.try_recv().unwrap_or_else(|_| {
            Landed::Fault(Fault::Runner("the runner did not answer at once".into()))
        })
    }

    /// The wasmtime instance's linear memory, for the tests that read it.
    #[cfg(test)]
    pub fn memory_for_test(&self) -> &[u8] {
        self.running.memory_for_test()
    }

    /// [`Self::memory_for_test`], for the tests that script it.
    #[cfg(test)]
    pub fn memory_mut_for_test(&mut self) -> &mut [u8] {
        self.running.memory_mut_for_test()
    }

    /// What the seat hands its tree to draw: the held tree with its style
    /// table, pictures named by hash alone, and the bytes those hashes
    /// resolve to, shared.
    #[cfg(feature = "ui")]
    pub fn drawn(&self) -> (crate::render::Tree, Arc<crate::render::PictureBytes>) {
        let tree = crate::render::Tree {
            root: self.frame.root.clone().unwrap_or_else(wire::Node::empty),
            styles: self.styles.clone(),
        };
        (tree, self.pictures.held())
    }
}

/// The next answer on `landing`. An instance that stopped (its landing
/// closed) answers nothing more: the call it had out failed as the
/// runner's, as a page's death does.
pub(super) async fn next(landing: &async_channel::Receiver<Landed>) -> Landed {
    landing.recv().await.unwrap_or_else(|_| {
        Landed::Fault(Fault::Runner(
            "the instance stopped before it answered".into(),
        ))
    })
}

#[derive(Clone, Debug, PartialEq)]
pub enum Touched {
    Whole,
    At(Vec<Vec<u32>>),
}

impl Default for Touched {
    fn default() -> Self {
        Self::At(Vec::new())
    }
}

#[derive(Clone, Copy)]
enum Shift {
    Insert(u32),
    Remove(u32),
    Move(u32, u32),
}

impl Shift {
    fn of(self, index: u32) -> Option<u32> {
        match self {
            Self::Insert(at) => Some(if index >= at { index + 1 } else { index }),
            Self::Remove(at) => match index.cmp(&at) {
                std::cmp::Ordering::Less => Some(index),
                std::cmp::Ordering::Equal => None,
                std::cmp::Ordering::Greater => Some(index - 1),
            },
            Self::Move(from, to) => {
                if index == from {
                    return Some(to);
                }
                let out = if index > from { index - 1 } else { index };
                Some(if out >= to { out + 1 } else { out })
            }
        }
    }
}

impl Touched {
    pub(super) fn follow(&mut self, frame: &wire::Frame) {
        if frame.unchanged {
            return;
        }
        let Self::At(paths) = self else {
            return;
        };
        if frame.root.is_some() {
            *self = Self::Whole;
            return;
        }
        for patch in &frame.patches {
            let (at, shift) = match patch {
                wire::Patch::Replace { path, .. } => {
                    for held in paths.iter_mut() {
                        if held.len() > path.len() && held.starts_with(path) {
                            held.truncate(path.len());
                        }
                    }
                    (path, None)
                }
                wire::Patch::Props { path, .. } => (path, None),
                wire::Patch::Insert { path, index, .. } => (path, Some(Shift::Insert(*index))),
                wire::Patch::Remove { path, index } => (path, Some(Shift::Remove(*index))),
                wire::Patch::Move { path, from, to } => (path, Some(Shift::Move(*from, *to))),
            };
            if let Some(shift) = shift {
                let depth = at.len();
                for held in paths.iter_mut() {
                    if held.len() > depth && held.starts_with(at) {
                        match shift.of(held[depth]) {
                            Some(index) => held[depth] = index,
                            None => held.truncate(depth),
                        }
                    }
                }
            }
            paths.push(at.clone());
        }
        paths.sort();
        paths.dedup();
    }

    pub fn under(self, index: u32) -> Self {
        match self {
            Self::Whole => Self::Whole,
            Self::At(paths) => Self::At(
                paths
                    .into_iter()
                    .map(|path| std::iter::once(index).chain(path).collect())
                    .collect(),
            ),
        }
    }
}

type ListPath = Vec<wire::ElementIdWire>;
type ListArrival = (ListPath, u64, Vec<wire::ListCommand>);

#[derive(Default)]
pub struct ListCommands {
    seen: HashMap<ListPath, u64>,
    held: HashMap<ListPath, (u64, Vec<wire::ListCommand>)>,
}

impl ListCommands {
    pub(super) fn arrived(&mut self, arrivals: Vec<ListArrival>) {
        for (path, revision, commands) in arrivals {
            let already_seen = self.seen.insert(path.clone(), revision) == Some(revision);
            if already_seen {
                continue;
            }
            let held = self.held.entry(path).or_default();
            held.0 = revision;
            held.1.extend(commands);
        }
    }

    pub fn hand(&mut self, root: &mut wire::Node) {
        if self.held.is_empty() {
            return;
        }
        root.for_each_mut(&mut |node| {
            let wire::Node::List {
                path,
                revision,
                commands,
                ..
            } = node
            else {
                return;
            };
            let Some((held_revision, held)) = self.held.remove(path) else {
                return;
            };
            *revision = held_revision;
            *commands = held;
        });
        self.held.clear();
    }
}

pub(super) fn list_arrivals(frame: &wire::Frame) -> Vec<ListArrival> {
    fn walk(node: &wire::Node, out: &mut Vec<ListArrival>) {
        if let wire::Node::List {
            path,
            revision,
            commands,
            ..
        } = node
        {
            out.push((path.clone(), *revision, commands.clone()));
        }
        node.children().iter().for_each(|child| walk(child, out));
    }
    let mut out = Vec::new();
    let patched = frame.patches.iter().filter_map(|patch| match patch {
        wire::Patch::Replace { node, .. }
        | wire::Patch::Props { node, .. }
        | wire::Patch::Insert { node, .. } => Some(node),
        wire::Patch::Remove { .. } | wire::Patch::Move { .. } => None,
    });
    frame
        .root
        .iter()
        .chain(patched)
        .for_each(|node| walk(node, &mut out));
    out
}

impl View {
    pub fn take_touched(&mut self) -> Touched {
        std::mem::take(&mut self.touched)
    }
}

/// One `view_perf` line as an installed instance leaves: a swap drops the
/// old view, a retry and a roster removal empty its slot. What it showed
/// leaves the screen with it.
impl Drop for View {
    fn drop(&mut self) {
        if self.installed_generation.is_some() {
            crate::perf::retire(self.program, self.instance);
        }
        if self.showing.is_some() {
            kernel::screen::shown(&self.connection.chain, self.program, self.instance, None);
        }
    }
}

/// `code` (WAT or wasm) prepared on the installed runner, at the default
/// view memory: what a test instantiates.
#[cfg(any(test, feature = "test-support"))]
pub fn prepared_for_test(code: impl AsRef<[u8]>) -> [u8; 32] {
    prepared_on_for_test(crate::contract::runner(), code)
}

/// [`prepared_for_test`] on `runner`.
#[cfg(any(test, feature = "test-support"))]
pub fn prepared_on_for_test(
    runner: &Arc<dyn crate::contract::ViewRunner>,
    code: impl AsRef<[u8]>,
) -> [u8; 32] {
    use sha2::Digest as _;
    // a test seats its code by hash, later: held for the test process's life
    static HELD: Mutex<Vec<Arc<dyn std::any::Any + Send + Sync>>> = Mutex::new(Vec::new());
    let code = code.as_ref();
    let hash = sha2::Sha256::digest(code).into();
    // the tests write their views as text; a runner takes wasm
    let code = wat::parse_bytes(code).expect("the test's view parses");
    let view_bytes = usize::try_from(crate::backend::view_bytes()).unwrap_or(usize::MAX);
    let prepared = runner
        .prepare(hash, Code::of(&code), view_bytes)
        .expect("the test's code compiles");
    HELD.lock().unwrap().push(prepared.hold);
    hash
}

/// Brings the tree the host holds into `frame`: an `unchanged` frame takes
/// it as is, a frame without a tree patches it, a frame with one replaces
/// it. The flag is a tree the widget has to rebuild for; the report is what
/// sanitizing the result cut.
pub(super) fn merge(
    held: &mut Option<wire::Node>,
    frame: &mut wire::Frame,
    styles: &wire::Styles,
) -> Result<(bool, wire::SanitizeReport), wire::Refused> {
    if frame.unchanged {
        // the held tree passed when it arrived: taken as it is
        frame.root = held.take();
        return Ok((false, Default::default()));
    }
    if frame.root.is_some() {
        return Ok((true, Default::default()));
    }
    let patches = std::mem::take(&mut frame.patches);
    let mut root = held.as_ref().ok_or("no tree to patch")?.clone();
    let report = wire::apply(&mut root, patches, styles)?;
    frame.root = Some(root);
    Ok((true, report))
}

/// What the host is willing to take from one tick's bytes: nothing in here
/// is trusted — the counts, the tree.
/// The frame's style entries join `styles`, the table of the tree the host
/// holds (a whole tree's replace it); a refused frame leaves it as it was.
pub(super) fn shape(
    landed: crate::contract::FrameBytes,
    styles: &mut wire::Styles,
) -> Result<(wire::Frame, wire::SanitizeReport), String> {
    let mut frame = match landed.read {
        Some(read) => *read?,
        None => wire::decode::<wire::Frame>(&landed.bytes)?,
    };
    if frame.unchanged {
        frame.root = None;
    }
    if frame.unchanged || frame.root.is_some() {
        frame.patches = Vec::new();
    }
    let cuts = wire::sanitize(&mut frame, styles).map_err(|refused| refused.to_string())?;
    Ok((frame, cuts))
}

// The wire level a manifest's line 6 says (`view_wire::manifest::Manifest::level`):
// its level in canonical decimal, or 0 for a view built before J-085, which
// wrote its `WIRE_ID` there.
pub(super) fn level(wire: &str) -> u32 {
    wire.parse::<u32>()
        .ok()
        .filter(|level| level.to_string() == wire)
        .unwrap_or(0)
}

/// A view built at another wire level than this app's, as the words its
/// failures carry; `None` for one built at this app's.
pub(super) fn foreign_wire(id: &str) -> Option<String> {
    (level(id) != wire::WIRE_LEVEL).then(|| {
        format!(
            "this view was built at wire level {} ({id}); this app reads level {}",
            level(id),
            wire::WIRE_LEVEL
        )
    })
}

// What a frame carries that this app could not read (`wire::Node::Unknown`):
// each node a later build added, or that holds a value this build does not
// know, by what it was.
pub(super) fn unknowns(frame: &wire::Frame) -> Vec<&str> {
    fn walk<'a>(node: &'a wire::Node, out: &mut Vec<&'a str>) {
        if let wire::Node::Unknown { what } = node {
            out.push(what);
        }
        node.children().iter().for_each(|child| walk(child, out));
    }
    let mut out = Vec::new();
    let patched = frame.patches.iter().filter_map(|patch| match patch {
        wire::Patch::Replace { node, .. }
        | wire::Patch::Props { node, .. }
        | wire::Patch::Insert { node, .. } => Some(node),
        wire::Patch::Remove { .. } | wire::Patch::Move { .. } => None,
    });
    let tooltips = frame
        .tooltip_responses
        .iter()
        .filter_map(|response| response.content.as_deref());
    frame
        .root
        .iter()
        .chain(patched)
        .chain(tooltips)
        .for_each(|node| walk(node, &mut out));
    out
}

#[cfg(test)]
mod tests;
