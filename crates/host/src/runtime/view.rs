use super::*;
use crate::contract::trace::Trace;
use crate::shortcuts::Chosen;
use ducktape_locale::Phrase;

mod kept;
mod lifecycle;
mod older;
mod requests;
pub(super) mod spotlight;
mod subscribers;

use kept::Kept;
pub use older::Older;
pub(crate) use subscribers::{Subscribers, Topic};

// ---------- the view ----------

/// Why the runtime stopped a screen, apart from the words shown on the device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ScreenStop {
    Trace(Option<Trace>),
    Refusal(DrawingRefusal),
}

/// A drawing refusal’s reason and child positions, without the drawing’s contents.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DrawingRefusal {
    pub reason: DrawingReason,
    pub at: Option<Vec<u32>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DrawingReason {
    DuplicateId,
    InvalidDrawing,
    UnreadableDrawing,
    UndeclaredCapability,
    SpotlightRestriction,
}

/// The local explanation of a stopped view, with reportable facts only for a refused drawing.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct ViewFault {
    words: String,
    refusal: Option<DrawingRefusal>,
}

impl From<String> for ViewFault {
    fn from(words: String) -> Self {
        Self {
            words,
            refusal: None,
        }
    }
}

impl From<wire::Refused> for ViewFault {
    fn from(refused: wire::Refused) -> Self {
        let reason = match refused.reason() {
            wire::Refused::Duplicate(_) => DrawingReason::DuplicateId,
            _ => DrawingReason::InvalidDrawing,
        };
        let words = refused.to_string();
        let at = match refused {
            wire::Refused::At { at, .. } => Some(at),
            _ => None,
        };
        Self {
            words,
            refusal: Some(DrawingRefusal { reason, at }),
        }
    }
}

impl ViewFault {
    fn drawing(reason: DrawingReason, words: String) -> Self {
        Self {
            words,
            refusal: Some(DrawingRefusal { reason, at: None }),
        }
    }

    fn words(&self) -> &str {
        &self.words
    }
}

impl std::fmt::Display for ViewFault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.words())
    }
}

/// How long a press or key stays a view's activation: the web's transient
/// activation duration.
pub const ACTIVATION_EXPIRY: std::time::Duration = std::time::Duration::from_secs(5);

/// One press or key: every request it admits holds it, and the first gated one spends it.
#[derive(Clone, Debug)]
pub struct Press(std::sync::Arc<std::sync::Mutex<Pressed>>);

#[derive(Debug)]
struct Pressed {
    at: rt::time::Instant,
    spent: bool,
    upload: std::sync::Arc<Upload>,
}

impl Pressed {
    fn at(at: rt::time::Instant) -> Self {
        Self {
            at,
            spent: false,
            upload: Default::default(),
        }
    }
}

/// The first upload (`op.put`) a press sent.
#[derive(Debug, Default)]
struct Upload {
    began: std::sync::OnceLock<rt::time::Instant>,
    ended: std::sync::OnceLock<rt::time::Instant>,
}

impl Upload {
    /// Nothing while it is on its way: one that never ends keeps no press.
    fn took(&self) -> std::time::Duration {
        let over = self.began.get().zip(self.ended.get());
        let took = over.map(|(began, ended)| ended.duration_since(*began));
        took.unwrap_or_default()
    }
}

/// A press's upload on its way; over as this is dropped.
pub struct Uploading(std::sync::Arc<Upload>);

impl Drop for Uploading {
    fn drop(&mut self) {
        _ = self.0.ended.set(rt::time::Instant::now());
    }
}

impl Press {
    pub fn at(at: rt::time::Instant) -> Self {
        Self(std::sync::Arc::new(std::sync::Mutex::new(Pressed::at(at))))
    }

    fn pressed(&self) -> std::sync::MutexGuard<'_, Pressed> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    #[cfg(test)]
    pub fn now() -> Self {
        Self::at(rt::time::Instant::now())
    }

    pub fn when(&self) -> rt::time::Instant {
        self.pressed().at
    }

    /// Within [`ACTIVATION_EXPIRY`] and not spent.
    pub fn fresh(&self) -> bool {
        let pressed = self.pressed();
        !pressed.spent && pressed.at.elapsed() <= ACTIVATION_EXPIRY
    }

    pub fn ran_out(&self) -> Option<std::time::Duration> {
        let pressed = self.pressed();
        let ago = pressed.at.elapsed();
        (!pressed.spent && ago > ACTIVATION_EXPIRY).then_some(ago)
    }

    /// Its upload, for as long as that is on its way: the first it sends alone, and none once it ran out.
    pub fn uploads(&self) -> Option<Uploading> {
        let is_fresh = self.fresh();
        let upload = self.pressed().upload.clone();
        let is_the_first = is_fresh && upload.began.set(rt::time::Instant::now()).is_ok();
        is_the_first.then(|| Uploading(upload))
    }

    /// As [`Press::fresh`], for the op that names what it uploaded: that took the app's time and none of the
    /// view's, so the op has what was left of the press as the upload began.
    pub fn fresh_for_an_op(&self) -> bool {
        let pressed = self.pressed();
        let of_the_view = pressed.at.elapsed().saturating_sub(pressed.upload.took());
        !pressed.spent && of_the_view <= ACTIVATION_EXPIRY
    }

    /// One `ago`, whose upload began at once and `took` so long, or is on its way still.
    #[cfg(test)]
    pub fn that_uploaded(ago: std::time::Duration, took: Option<std::time::Duration>) -> Self {
        let at = rt::time::Instant::now() - ago;
        let press = Self::at(at);
        let upload = press.pressed().upload.clone();
        _ = upload.began.set(at);
        if let Some(took) = took {
            _ = upload.ended.set(at + took);
        }
        press
    }

    #[cfg(test)]
    pub fn has_uploaded(&self) -> bool {
        self.pressed().upload.ended.get().is_some()
    }

    /// `true` for the one call this press admits.
    pub fn spend(&self) -> bool {
        !std::mem::replace(&mut self.pressed().spent, true)
    }

    /// Fresh once more, for the one call that follows on what it was spent on: the person was checked to be there
    /// since (`op.guard`), which is no less than a press.
    pub fn renew(&self) {
        *self.pressed() = Pressed::at(rt::time::Instant::now());
    }
}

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

impl Holding {
    /// Where a link opens that was pressed with these keys down: in place, with the secondary key beside
    /// what is read, and with Shift too in a pane in front of it.
    pub fn opens(self, link: String) -> Intent {
        match (self.secondary, self.shift) {
            (false, _) => Intent::OpenLink(link),
            (true, false) => Intent::OpenAside(link),
            (true, true) => Intent::OpenPane(link),
        }
    }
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
    /// `ACTIVATION_EXPIRY`; a gated call (`link.visit`, the clipboard) takes
    /// it, so one input admits one call (`take_activation`). An op whose program is asked first
    /// whether it takes something away holds the press meanwhile, and spends it with its card. The
    /// time of an upload the press sent (`op.put`) is not counted for the op after it.
    pub activation: Option<Press>,
    pub held: Holding,
    pub by_hand: super::by_hand::ByHand,
    pub program: &'static str,
    /// The seat entity showing this seat (`Seat.instance`;
    /// 0 for a preloaded seat no tab has claimed): with `program`, the key
    /// this instance's perf samples land under.
    pub instance: u64,
    #[cfg(feature = "ui")]
    call: std::sync::Arc<super::seat::past_a_slice::Call>,
    pub listing: Listing,
    pub older: Older,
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
    tick_began: Option<rt::time::Instant>,
    /// A tick begun, its frame not landed: whichever seat turns next waits
    /// for it before it begins another.
    ticking: bool,
    pub(super) kept: Option<Kept>,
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
    pub in_card: bool,
    pub viewport_sent: Option<(f32, f32)>,
    pub rem_sent: Option<f32>,
    pub offset_sent: Option<i32>,
    pub keys_sent: Option<bool>,
    pub chosen: Chosen,
    pub locale_sent: Option<Vec<String>>,
    pub drawn: bool,
    pub drawn_sent: bool,
    /// Someone sees it, so its next redraw takes its news with the answers it waits for.
    pub(in crate::runtime) hears_news: bool,
    /// The events every tick carried, in order, for tests of what a view
    /// knew when it drew.
    #[cfg(any(test, feature = "test-support"))]
    pub ticked_with: Vec<Vec<wire::Event>>,
    /// Requests wait for the native layout of a frame that still mounts
    /// their target, inside this instance only.
    pub widget_commands: Vec<(u64, wire::WidgetCommand)>,
    /// The last frame, but for the tree or the patches it brought, which are in `tree`.
    pub frame: wire::Frame,
    pub tree: super::held_twice::HeldTwice,
    /// The style table of `tree`: a whole frame's entries, and each one a
    /// later frame brought.
    pub styles: wire::Styles,
    pub frame_reports: wire::SanitizeReport,
    pub display_diagnostics: display_diagnostics::DisplayDiagnostics,
    pub installed_generation: Option<u64>,
    /// The left state it started from, until it drew with the app in front: before its first frame, this is the state
    /// its pane has.
    pub from: Option<super::left::Left>,
    /// Bumped when `tree` changes: the widget rebuilds when it sees a
    /// number it has not rendered.
    pub frame_rev: u64,
    /// What moved in `tree` since the seat last took it.
    pub moved: wire::Moved,
    pub placed_a_device: bool,
    pub node_commands: revised::NodeCommands,
    /// What the view built for tooltip routes since the seat last took
    /// them, each with the table of the frame it came in: for the tree the
    /// seat draws, which keeps them by route.
    pub tooltip_responses: Vec<(wire::TooltipResponse, wire::Styles)>,
    pub ticks: u64,
    /// Every picture the view has sent, by hash: the bytes cross once.
    pub pictures: Pictures,
    /// Who subscribed to each piece of the host's shared state.
    pub subscribers: Subscribers,
    /// The props the app last handed the view: its `store.changes` follow
    /// them (`store::follow`) and `host.session` publishes each move.
    pub props_followed: Option<Props>,
    pub(in crate::runtime) store_waiting: super::store::Waiting,
    pub key_current: Option<Vec<u8>>,
    pub key_followed: Option<Vec<u8>>,
    pub visible: bool,
    pub visibility_change: Option<bool>,
    /// Whether the shell has shown its pane, `visible` to its person or under the phone's own lock, for the kernel's tasks:
    /// on a phone a node subscription begins then (`kernel::node::Wanted`).
    pub(crate) was_shown: tokio::sync::watch::Sender<bool>,
    pub(crate) stays_current: tokio::sync::watch::Sender<bool>,
    /// Whether a frame of it was drawn (`render::Drawn`), in whichever window.
    pub(crate) was_drawn: bool,
    /// Whether the app is in front (`kernel::set_in_front`), as this
    /// view's tasks read it.
    pub(crate) in_front: tokio::sync::watch::Receiver<bool>,
    /// Where its pane is (`host.placement`), as the seat last placed it,
    /// and the change not told yet.
    pub placement: wire::methods::Placement,
    pub placement_change: Option<wire::methods::Placement>,
    /// Where the view of its program that stays over every screen is (`host.over_all`), and the change
    /// not told yet.
    pub over_all: wire::methods::OverAll,
    pub over_all_change: Option<wire::methods::OverAll>,
    pub before: bool,
    pub before_change: Option<bool>,
    pub handed: Option<crate::runtime::Destination>,
    /// Subscription response queued for the next tick, not the redraw's history notification.
    place_response: Option<u64>,
    hears_place: bool,
    pub debug_mode: tokio::sync::watch::Receiver<bool>,
    pub(crate) haptics: crate::haptics::Heard,
    /// The view's `perf.record` subscriptions, each holding the perf counters on.
    pub record_holds: Vec<(u64, crate::perf::Watching)>,
    /// Whether this platform keeps a window above others: what a
    /// `host.float` reply says it could do (the seat places it).
    pub keeps_above: bool,
    /// Whether this host floats a pane at all (`OsFacts::floats`).
    pub floats: bool,
    /// What the view asked the app to do this redraw.
    pub intents: Vec<Intent>,
    pub pane_closed: bool,
    pub(super) asked_for_its_pane: std::collections::BTreeSet<u64>,
    /// The loopback ports its `link.catch` calls hold, one catch each, ended with the view.
    #[cfg(feature = "catch")]
    pub catches: Vec<crate::browser::Catching>,
    /// The kernel's answers to this view's node calls, on their way in.
    pub replies: Arc<kernel::Replies>,
    pub(in crate::runtime) joints: kernel::Joints,
    pub(in crate::runtime) carried: kernel::Carried,
    /// The tracks this view publishes, where its `live.send`s go.
    pub tracks: kernel::live::Tracks,
    #[cfg(feature = "call")]
    pub voice_calls: kernel::voice::Calls,
    pub allowed: super::consent::Allowed,
    pub(in crate::runtime) farewell: Option<kernel::Farewell>,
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
    /// What opens the blobs its program's views named so (`blob.unseal`).
    pub unsealing: super::unseal::Unsealing,
    /// The view's `clock.ticks` subscriptions: the period it asked for and
    /// the instant its next item is due. A view has no clock of its own,
    /// so periodic view subscriptions use this list — driven from the window
    /// thread's own redraw, never from a thread that would have to wake it.
    pub clocks: Vec<kernel::Clock>,
    /// Why the view ended, if it did. A faulted view never ticks again.
    pub(super) fault: Option<ViewFault>,
    pub(crate) past_memory: bool,
    /// Its call in flight ran on past a press that waits for it, and was stopped for that (`ends_as_it_runs_on`).
    pub(in crate::runtime) ran_on: bool,
    /// sha256 of the view bytes this instance was built from; none for a
    /// file the developer's override supplies.
    pub hash: Option<[u8; 32]>,
    pub starts_over: bool,
    /// This instance's identity: a replacement prepared against it is
    /// installed only over it.
    pub alive: Arc<()>,
    /// A replacement's first tree is in `frame` with its requests still
    /// to dispatch — the first redraw does that, without another tick.
    pub staged: bool,
    pub(crate) entries: crate::contract::Entries,
    /// The route this view last named as the one it shows (`host.showing`).
    pub(crate) showing: Option<String>,
    pub(crate) asked_items: std::collections::BTreeMap<u64, String>,
    pub(crate) framed: wire::methods::Framing,
    pub(super) laying: spotlight::Laying,
    pub(crate) frame_asks: std::collections::BTreeMap<u64, u64>,
    pub(crate) heard_asks: std::collections::BTreeSet<u64>,
}

impl View {
    pub(super) fn runs_alone(&self) -> bool {
        self.entries != crate::contract::Entries::View
    }

    /// The program `id` names as this view asks for it: its own where that was written as `id`.
    pub(super) fn program_named(&self, id: &str) -> String {
        self.connection.on.roster().asked_by(self.program, id)
    }

    pub(super) fn debug_dump(&self) -> String {
        let hash = noded_client::hex::hex_encode(&self.running.code_hash());
        format!(
            "View SHA256: {hash}\nView wire: {}\nCompleted ticks: {}\n{}",
            self.listing.wire,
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
    pub fn drawn(&mut self) -> (crate::render::Tree, Arc<crate::render::PictureBytes>) {
        let held = self.tree.now().cloned();
        let tree = crate::render::Tree {
            held: held.unwrap_or_else(|| Arc::new(wire::Held::new(wire::Node::empty()))),
            styles: self.styles.clone(),
            given: self.node_commands.take(),
            is_boxed: false,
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

impl View {
    pub fn take_moved(&mut self) -> wire::Moved {
        std::mem::take(&mut self.moved)
    }

    /// The root of the tree the newest frame left.
    pub fn root(&self) -> Option<&wire::Node> {
        self.tree.now().map(|tree| tree.root())
    }

    /// Whether it has yet to draw what it opens with. Its first tick only asks where it was opened, and
    /// a tree with nothing in it waits for more: a view that lacks the reader's language draws nothing
    /// until it has read the words this device keeps for it.
    pub fn is_opening(&self) -> bool {
        self.ticks <= 1 || matches!(self.root(), None | Some(wire::Node::Space))
    }

    /// Brings the tree the host holds to `frame`, and says what sanitizing it cut; nothing for a
    /// frame that leaves the tree as it is.
    fn merge(
        &mut self,
        frame: &mut wire::Frame,
    ) -> Result<Option<wire::SanitizeReport>, wire::Refused> {
        if frame.unchanged {
            return Ok(None);
        }
        (frame.arriving_mut()).for_each(|node| self.pictures.take(node));
        let was = self.tree.now().cloned();
        let (moved, cuts) = match frame.root.take() {
            Some(root) => (self.tree.put(root), Default::default()),
            None => {
                let patches = std::mem::take(&mut frame.patches);
                self.tree.patch(patches, &self.styles)?
            }
        };
        if let Some(tree) = self.tree.now() {
            self.node_commands.arrived(was.as_deref(), tree, &moved);
        }
        self.moved.merge(moved);
        Ok(Some(cuts))
    }

    /// Ends the instance for `why`: it is never entered again.
    pub(in crate::runtime) fn end(&mut self, why: String) {
        self.finish(why.into());
    }

    fn finish(&mut self, fault: ViewFault) {
        self.fault = Some(fault);
        self.say_farewell();
    }

    pub(in crate::runtime) fn say_farewell(&mut self) {
        if let Some(farewell) = self.farewell.take() {
            farewell.send(&self.connection, self.program);
        }
    }
}

/// One `view_perf` line as an installed instance leaves: a swap drops the
/// old view, a retry and a roster removal empty its slot.
impl Drop for View {
    fn drop(&mut self) {
        self.say_farewell();
        if self.installed_generation.is_some() {
            crate::perf::retire(self.program, self.instance);
        }
    }
}

/// A manifest that says `lines` (a line of [`wire::manifest::LINES`] and its words) at this app's
/// wire level. One with no name is read as no manifest at all, so it has one where `lines` say none.
#[cfg(any(test, feature = "test-support"))]
pub fn manifest_for_test(lines: &[(&str, &str)]) -> String {
    let level = wire::WIRE_LEVEL.to_string();
    let header = wire::manifest::LINES[0];
    let known = [
        (header, header),
        ("name", "A view"),
        ("min_width", "480"),
        ("wire_id", level.as_str()),
    ];
    let said = |line: &str| {
        let mut named = lines.iter().chain(&known).filter(|(name, _)| *name == line);
        named.next().map_or("", |(_, words)| *words)
    };
    wire::manifest::LINES.map(said).join("\n")
}

/// [`manifest_for_test`] as the section of a view's text that holds it.
#[cfg(any(test, feature = "test-support"))]
pub fn manifest_section_for_test(lines: &[(&str, &str)]) -> String {
    let manifest: String = manifest_for_test(lines)
        .bytes()
        .map(|byte| format!("\\{byte:02x}"))
        .collect();
    let section = wire::manifest::MANIFEST_SECTION;
    format!(r#"(@custom "{section}" "{manifest}")"#)
}

/// A view whose manifest says `lines` ([`manifest_for_test`]), and whose exports do nothing.
#[cfg(any(test, feature = "test-support"))]
pub fn declaring_for_test(lines: &[(&str, &str)]) -> Vec<u8> {
    let manifest = manifest_section_for_test(lines);
    wat::parse_str(format!(
        r#"(module
            {manifest}
            (memory (export "memory") 1)
            (func (export "alloc") (param i32) (result i32) i32.const 64)
            (func (export "init"))
            (func (export "tick") (param i32 i32) (result i64) unreachable)
            (func (export "snapshot") (result i64) unreachable)
            (func (export "restore") (param i32 i32) (result i64) unreachable))"#
    ))
    .expect("the test's view parses")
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
    let prepared = runner.prepare(
        hash,
        Code::of(&code),
        view_bytes,
        crate::contract::Preparation::Needed,
    );
    let prepared = std::thread::scope(|scope| {
        let ran = scope.spawn(|| futures::executor::block_on(prepared));
        ran.join().expect("the test's runner prepares")
    })
    .expect("the test's code compiles");
    HELD.lock().unwrap().push(prepared.hold);
    hash
}

/// What the host is willing to take from one tick's bytes: nothing in here
/// is trusted — the counts, the tree.
/// The frame's style entries join `styles`, the table of the tree the host
/// holds (a whole tree's replace it); a refused frame leaves it as it was.
fn shape(
    landed: crate::contract::FrameBytes,
    styles: &mut wire::Styles,
) -> Result<(wire::Frame, wire::SanitizeReport), ViewFault> {
    let read = match landed.read {
        Some(read) => read.map(|frame| *frame),
        None => wire::decode::<wire::Frame>(&landed.bytes),
    };
    let mut frame =
        read.map_err(|words| ViewFault::drawing(DrawingReason::UnreadableDrawing, words))?;
    if frame.unchanged {
        frame.root = None;
    }
    if frame.unchanged || frame.root.is_some() {
        frame.patches = Vec::new();
    }
    let cuts = wire::sanitize(&mut frame, styles)?;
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
pub(super) fn foreign_wire(id: &str) -> Option<Phrase> {
    let (built, read) = (level(id), wire::WIRE_LEVEL);
    (built != read).then(|| phrase!(this_view_was_built_at, built, id, read))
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
    let tooltips = frame
        .tooltip_responses
        .iter()
        .filter_map(|response| response.content.as_deref());
    frame
        .arriving()
        .chain(tooltips)
        .for_each(|node| walk(node, &mut out));
    out
}

pub(super) fn places_a_device(frame: &wire::Frame) -> bool {
    fn gated(node: &wire::Node) -> bool {
        !node.capabilities().is_empty() || node.children().iter().any(gated)
    }
    frame.arriving().any(gated)
}

#[cfg(test)]
mod tests;
