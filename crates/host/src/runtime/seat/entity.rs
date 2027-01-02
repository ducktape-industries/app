//! One pane's view, stepped off the draw path: every wake (a reply, a
//! clock item, a `ViewTree` event, moved props, the theme, the reader's
//! languages, the text size, a load landing, a busy frame) ends in one
//! `turn`, never in a draw. What the pane draws is read off the seat: its
//! `ViewTree`, or the `Standin` to show instead. A turn is all that tells
//! the view what the app holds, so whatever it tells wakes the seat as it
//! moves: a view at rest hears of it no other way.
//!
//! One tick per draw: a turn whose tick gave the tree something to draw (a
//! new tree, or a moved editor document) dirties the tree and holds the
//! seat until it has drawn (`render::Drawn`); a turn asked for meanwhile
//! runs right after the draw. So every frame the view makes is drawn
//! before it makes the next, as when it ticked on the draw path: the first
//! draw of a fresh view shows its first frame (the keys a pane hands its
//! first control go by it), and a reply's chain of ticks advances one
//! frame per draw. A tick that answered `unchanged` and moved no document
//! draws nothing and holds nothing: the tree the pane shows is the tree the
//! view would send.
//!
//! One tick in flight: a tick completes when its frame lands on the
//! instance's `Landing` (`contract::ViewInstance`), never by a timer. A
//! runner that runs the call in place (`WasmtimeRunner::new`) lands it
//! before `begin_tick` returns, and the turn takes it right there
//! (`View::landed_now`). A runner that answers later (each view's own
//! thread, JSC) leaves the tick in flight; the turn ends, a task of the
//! seat's waits for the landing and finishes the turn (`landed`), and a
//! turn asked for meanwhile runs after it, as one asked for during a hold
//! runs after the draw.
//!
//! One tick for what one touch of a keyboard writes, however many edits it
//! is (ARCHITECTURE, The wire): the turn waits for the work queued behind the
//! system's call that made them (`turn_once_written`).
use ducktape_locale::{Phrase, Tongue};
#[cfg(any(test, feature = "test-support"))]
mod test_support;

use super::super::faces::Face;
use super::super::left::Close;
use super::awaited::Awaited;
use super::notice::Notice;
use super::standin::{Standin, Stop};
use super::way::{Until, Way};
use super::*;
use crate::crash::{Asking, Ran, Road};
use crate::motion::Wait;
use crate::render::{KeysHome, OnNow};
use crate::shortcuts::Chosen;
use futures::FutureExt as _;
use futures::future::LocalBoxFuture;
use gpui_kit::{AnyWindowHandle, App, Context, Entity, EventEmitter, Subscription};
use std::collections::BTreeSet;

/// The app is in the background (SPEC §4.3): no seat turns until it is in front again, and no view is called but as `MayEnd` asked.
pub struct Backgrounded(pub bool);

impl gpui_kit::Global for Backgrounded {}

/// Whether the app is off a phone's front, which may end it there: `start`'s drain says so ahead of `Backgrounded`.
pub struct MayEnd(pub bool);

impl gpui_kit::Global for MayEnd {}

impl MayEnd {
    pub fn said(may_end: bool, cx: &mut App) {
        let before = cx.try_global::<Self>().is_some_and(|before| before.0);
        if may_end == before {
            return;
        }
        cx.set_global(Self(may_end));
    }
}

/// The state a pane has for the next one on its place.
enum Holds {
    /// Its drawn view's, which is asked for it.
    Drawn(PathBuf),
    /// The one its view starts from, no frame of it drawn yet.
    Undrawn {
        path: PathBuf,
        state: Vec<u8>,
        on_disk: bool,
    },
}

enum Going {
    Pane,
    App,
}

/// Whether the seat's pane is there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pane {
    Open,
    /// Gone from every desk (`hide`): the seat is drawn nowhere, and its view goes on, unseen, until what a person asked of
    /// it is done (`View::is_unfinished`). A frame `with_its_embedder` ends as the seat that embeds it does, which may
    /// hear it still.
    Closed {
        with_its_embedder: bool,
    },
    /// Done: no turn after.
    Over,
}

/// A seat whose pane closed has nothing under way, nor any frame of it: it is over ([`Seat::is_over`]), or ends with
/// its embedder.
pub struct Settled;

/// Whether the app is in the background (`Backgrounded`).
fn parked_where_it_revives(
    mounted: &Arc<Mutex<Mounted>>,
    alive: &Arc<()>,
    landed: Landed,
) -> Option<Landed> {
    if !matches!(landed, Landed::Fault(Fault::Runner(_))) {
        return Some(landed);
    }
    let mut locked = lock(mounted);
    let Slot::Ready(view) = &mut locked.slot else {
        return Some(landed);
    };
    let still_the_same_instance = Arc::ptr_eq(&view.alive, alive);
    let revives = still_the_same_instance && view.kept.is_some() && !view.ran_on;
    if !revives {
        return Some(landed);
    }
    view.died_in_its_tick(landed);
    None
}

fn backgrounded(cx: &App) -> bool {
    cx.try_global::<Backgrounded>().is_some_and(|phase| phase.0)
}

/// A seat a load parked a start on (`Mounted::to_start`), and its program.
type ToStart = (Arc<Mutex<Mounted>>, &'static str);

/// What a fresh tree takes from the view it draws.
struct Adopted {
    alive: Arc<()>,
    changes: tokio::sync::watch::Receiver<()>,
    owed: bool,
    code: crate::runtime::code::Sources,
    held: picker::Held,
    unsealing: crate::runtime::unseal::Unsealing,
    press: Option<view::Press>,
}

/// The window thread's end of the parked starts, installed by `start`
/// ([`serve_starts`]).
#[cfg(not(any(test, feature = "test-support")))]
static STARTS: OnceLock<async_channel::Sender<ToStart>> = OnceLock::new();

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    // Each test's host and scheduler belong to its thread. A load on
    // another thread must not wake it; tests start their seats by hand.
    static STARTS: OnceLock<async_channel::Sender<ToStart>> = const { OnceLock::new() };
}

fn start_channel<R>(read: impl FnOnce(&OnceLock<async_channel::Sender<ToStart>>) -> R) -> R {
    #[cfg(not(any(test, feature = "test-support")))]
    return read(&STARTS);
    #[cfg(any(test, feature = "test-support"))]
    STARTS.with(read)
}

/// Runs every start a load parks (`seat::start_in`) on this, the window
/// thread, whether or not a pane holds the seat: a seat `Preload::Seat`
/// preloads has no `Seat` to turn it. A pane's seat usually starts its own
/// first (`start_here`), and this finds nothing parked. Nothing starts in
/// the background; the pane's turn in front again does. Installed once per
/// process, by `start`.
pub fn serve_starts(cx: &mut App) {
    let (send, starts) = async_channel::unbounded();
    if start_channel(|starts| starts.set(send)).is_err() {
        return;
    }
    cx.spawn(async move |cx: &mut gpui_kit::AsyncApp| {
        while let Ok((mounted, program)) = starts.recv().await {
            if !cx.update(|cx| backgrounded(cx)) {
                cx.spawn(async move |_: &mut gpui_kit::AsyncApp| start_in(mounted, program).await)
                    .detach();
            }
        }
    })
    .detach();
}

/// Asks the window thread to start the view a load just parked on
/// `mounted` ([`serve_starts`]); a test with no host started has its
/// pane's turn start it, or starts it by hand.
pub(in crate::runtime) fn begin_start(mounted: Arc<Mutex<Mounted>>, program: &'static str) {
    start_channel(|starts| {
        if let Some(starts) = starts.get() {
            let _ = starts.try_send((mounted, program));
        }
    });
}

fn start_here(mounted: &Arc<Mutex<Mounted>>, program: &'static str, cx: &mut App) -> bool {
    if lock(mounted).to_start.is_none() {
        return false;
    }
    let mut started = Box::pin(start_in(mounted.clone(), program));
    if (&mut started).now_or_never().is_some() {
        return true;
    }
    cx.spawn(async move |_: &mut gpui_kit::AsyncApp| started.await)
        .detach();
    false
}

pub struct Seat {
    program: &'static str,
    instance: u64,
    mounted: Arc<Mutex<Mounted>>,
    /// The window the pane is placed in now; set by `Seats::reconcile`
    /// through `place`. Widget commands need it.
    window: Option<AnyWindowHandle>,
    /// The body the pane lays the view out in, as the layout has it before
    /// the draw (`place`): the view hears it ahead of every tick, so its
    /// first frame is laid out to its pane. None until the pane's desk is
    /// drawn, and the view is not ticked until then (`turn`).
    body: Option<(f32, f32)>,
    /// Whether the pane's window is the one in front and the pane is not
    /// wholly under others there (`place`): the view is on screen
    /// (`host.visible`) only then. A pane in a window behind another, or in
    /// an app the person left, is not being looked at.
    in_front: bool,
    /// Where the pane sits beyond its window (`set_placed`).
    placed: Placed,
    /// Something of the shell's is drawn over the pane (`set_web_covered`).
    web_covered: bool,
    tree: Option<Entity<crate::render::ViewTree>>,
    _tree_events: Option<Subscription>,
    _tree_input_taken: Option<Subscription>,
    _tree_measured: Option<Subscription>,
    _tree_drawn: Option<Subscription>,
    _tree_opened: Option<Subscription>,
    _tree_drops: Option<Subscription>,
    _tree_framed: Option<Subscription>,
    _tree_revealed: Option<Subscription>,
    _tree_devices: Option<Subscription>,
    goes_on: Option<OnNow>,
    /// A tick the tree has not drawn yet: turns wait for that draw.
    holding: bool,
    /// It was opened at a place, or whoever draws it sent it to another, and its view has not drawn that yet.
    on_its_way: Option<Way>,
    /// The title and the place its view said of itself on the way.
    said_on_its_way: Vec<Intent>,
    asked_before_it_was_sent: BTreeSet<u64>,
    has_come: bool,
    awaited: Option<Awaited>,
    has_marked_a_part_busy: bool,
    /// Its code was at hand as the pane claimed it: nothing is fetched or compiled before its first tick.
    starts_at_once: bool,
    keys_wait: super::keys_wait::KeysWait,
    /// A turn asked for while holding or while a tick is in flight; it runs
    /// once the tree has drawn, or the frame has landed.
    owed: bool,
    /// The first press in the tree since the turn is owed.
    unheard_since: Option<Instant>,
    /// The wait, while a press waits, for the call it waits on to run on (`ends_a_view_that_runs_on`).
    runs_on: Option<gpui_kit::Task<()>>,
    /// A tick begun whose frame has not landed: the view's tick count and
    /// the instant its turn began, which the turn's second half reads.
    in_flight: Option<(u64, Instant)>,
    being_written: Option<gpui_kit::Task<()>>,
    /// The wait on that landing.
    _landing: Option<gpui_kit::Task<()>>,
    landings: Vec<futures::channel::oneshot::Sender<()>>,
    pane: Pane,
    /// Its close at the path its view stood at, by which what the view leaves counts.
    closed_at: Option<Close>,
    generation: u64,
    alive: Option<Arc<()>>,
    pub(super) revision: u64,
    props: Option<Props>,
    key: Option<Vec<u8>>,
    /// Whether a view here may move the keys, as the layer that draws the seat says (`false` until
    /// it has): a pane's in front (`PaneLayer`), the sidebar's while they are in it (`Chrome`), both
    /// with nothing open over the desk. The web's rule: a background document takes no focus.
    /// Every focus-moving widget command is judged by it as it runs, and
    /// the tree mirrors it for a dialog's auto-focus (`keys_grant`).
    keys_free: bool,
    /// What the keys have to be in for a view here to move them, where that is what frees them (the
    /// sidebar's). Its layer hears that they came or went only as the window is drawn, so a command,
    /// which may run before that, asks this itself.
    keys_home: Option<KeysHome>,
    row_ends: Option<crate::render::RowEnds>,
    bar: Option<crate::render::Bar>,
    /// `MIN_WINDOW_WIDTH` of the seated view.
    listed_min: f32,
    fills: bool,
    standin: Option<Standin>,
    why_it_stopped: Option<Standin>,
    waits: Wait,
    notice: Notice,
    /// What the person may do about the stop: copy it, or send its report.
    asking: Option<Entity<Asking>>,
    _replies: Option<gpui_kit::Task<()>>,
    /// The seat's load wake (`Mounted.wake`): install, a stage shown, a retry.
    _wake: gpui_kit::Task<()>,
    clock: Option<(Instant, gpui_kit::Task<()>)>,
    turns_again: bool,
    animation_frame: super::animation_frame::AnimationFrameClock,
    /// Theme; Session and Account land as props through `Seats`.
    _observers: Vec<Subscription>,
    pub(super) frames: super::frames::Frames,
    visits: super::visits::Visits,
    opener: Option<super::frames::Opener>,
    nesting: super::frames::Nesting,
    pub(super) in_frame: Option<bool>,
    framed: wire::methods::Framing,
    spotlight: Option<crate::runtime::SpotlightFeed>,
    spotlight_rows: Option<crate::render::spotlight::SpotlightRows>,
    laid_out: Option<u64>,
    lays_ask_out: bool,
    stands_apart: bool,
    #[cfg(any(test, feature = "test-support"))]
    pub(super) turns: u64,
    /// Let go after `_wake`: a network that goes wakes the seats it held, from another thread.
    network: Arc<crate::runtime::Network>,
}

impl EventEmitter<crate::runtime::Turn> for Seat {}

impl EventEmitter<Settled> for Seat {}

/// Where a pane sits beyond its window, as the shell says (the desktop's
/// `DeskSeats` reads it off its windows): floated by its view
/// (`host.float`), laid out down to the float's minimum width; its window
/// kept above other windows; and whether this platform keeps any window
/// above (a `host.float` reply says so); its window's own text size; and whether its window holds a
/// visit before the one its view stands in (`host.before`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Placed {
    /// Floating, laid out down to this width (the float's minimum, which
    /// its OS window keeps to) rather than to the view's own
    /// `MIN_WINDOW_WIDTH`; `None` while not floating.
    pub float_min: Option<f32>,
    pub on_top: bool,
    pub keeps_above: bool,
    pub hidden: bool,
    pub text_size: Option<crate::session::TextSize>,
    /// Its view's layer draws over the whole window, as the chrome slot's does.
    pub over_window: bool,
    pub screen_past: gpui_kit::Edges<gpui_kit::Pixels>,
    /// How much of `screen_past`'s bottom the system's home bar alone stands in.
    pub home_bar: gpui_kit::Pixels,
    pub before: bool,
    /// The shell's list of what is held for the person (`notify.held`), its view laid out so.
    pub notices: Option<wire::methods::FrameLayout>,
    /// The shell opened this view in its own transient frame, not on the desk.
    pub card: bool,
    /// Whether this is the view that stays over every screen, or another of its program is
    /// (`host.over_all`).
    pub over_all: wire::methods::OverAll,
}

impl Placed {
    fn stays_over_all(&self) -> bool {
        matches!(self.over_all, wire::methods::OverAll::Here { .. })
    }
}

/// All that a shell draws of a seat, to compare by ([`Seat::shown`]).
#[derive(Clone, PartialEq)]
pub struct Shown {
    tree: Option<Entity<crate::render::ViewTree>>,
    standin: Option<Standin>,
    notice: Notice,
}

fn why_no_view(network: &crate::runtime::Network, program: &str) -> Phrase {
    let runs_without_one = network.faces.of(program) == Some(Face::NoView);
    let name = crate::runtime::name_as_read(program);
    match runs_without_one {
        true => phrase!(name_works_in_background_and, name),
        false => phrase!(this_network_no_longer_runs, name),
    }
}

fn why_nothing_is_drawn(name: &Phrase) -> Phrase {
    phrase!(name_has_no_page_of, name)
}

impl Seat {
    /// The seat on `network` of the pane with this layout `instance`, which
    /// is its key in the network's registry: a link's route waits for it by
    /// that key.
    pub fn on(
        network: Arc<crate::runtime::Network>,
        program: &'static str,
        instance: u64,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::at(network, program, instance, Placed::default(), cx)
    }

    pub(crate) fn at(
        network: Arc<crate::runtime::Network>,
        program: &'static str,
        instance: u64,
        placed: Placed,
        cx: &mut Context<Self>,
    ) -> Self {
        let theme = cx.observe_global::<gpui_kit::component::Theme>(|this, cx| this.turn(cx));
        let languages = cx.observe_global::<crate::locale::Languages>(|this, cx| this.turn(cx));
        let shortcuts = cx.observe_global::<Chosen>(|this, cx| this.turn(cx));
        let text_size = cx.observe_global::<crate::session::TextSize>(|this, cx| this.turn(cx));
        let phase = cx.observe_global::<Backgrounded>(|this, cx| {
            this.tell_the_view_whether_it_is_on_screen(cx);
            this.turn(cx);
        });
        let program = crate::runtime::current_id(&network, program);
        let mounted = mount(&network, program, instance, placed.card);
        // a seat claimed with its code compiled starts here and now
        let starts_at_once = {
            let locked = lock(&mounted);
            locked.to_start.is_some() || matches!(locked.slot, Slot::Ready(_))
        };
        start_here(&mounted, program, cx);
        let mut woken = lock(&mounted).wake.subscribe();
        let wake = cx.spawn(async move |this, cx| {
            while woken.changed().await.is_ok() {
                let heard = this.update(cx, |this, cx| {
                    this.hear_the_load(cx);
                    this.turn(cx)
                });
                if heard.is_err() {
                    break;
                }
            }
        });
        let notice = Notice::of(&lock(&mounted));
        let mut seat = Self {
            program,
            instance,
            mounted,
            network,
            window: None,
            body: None,
            in_front: false,
            placed: Placed::default(),
            web_covered: false,
            tree: None,
            _tree_events: None,
            _tree_input_taken: None,
            _tree_measured: None,
            _tree_drawn: None,
            _tree_opened: None,
            _tree_drops: None,
            _tree_framed: None,
            _tree_revealed: None,
            _tree_devices: None,
            goes_on: None,
            holding: false,
            on_its_way: None,
            said_on_its_way: Vec::new(),
            asked_before_it_was_sent: BTreeSet::new(),
            has_come: false,
            awaited: None,
            has_marked_a_part_busy: false,
            starts_at_once,
            keys_wait: Default::default(),
            owed: false,
            unheard_since: None,
            runs_on: None,
            in_flight: None,
            being_written: None,
            _landing: None,
            landings: Vec::new(),
            pane: Pane::Open,
            closed_at: None,
            generation: 0,
            alive: None,
            revision: 0,
            props: None,
            key: None,
            keys_free: false,
            keys_home: None,
            row_ends: None,
            bar: None,
            listed_min: 0.,
            fills: false,
            standin: None,
            why_it_stopped: None,
            waits: Default::default(),
            notice,
            asking: None,
            _replies: None,
            _wake: wake,
            clock: None,
            turns_again: false,
            animation_frame: Default::default(),
            _observers: vec![theme, languages, shortcuts, text_size, phase],
            frames: Default::default(),
            visits: Default::default(),
            opener: None,
            nesting: super::frames::Nesting::default(),
            in_frame: None,
            framed: Default::default(),
            spotlight: None,
            spotlight_rows: None,
            laid_out: None,
            lays_ask_out: false,
            stands_apart: false,
            #[cfg(any(test, feature = "test-support"))]
            turns: 0,
        };
        seat.set_placed(placed, cx);
        seat
    }

    /// A seat for `code`, which this device hands over itself, on a network of its own that reaches
    /// no node, chain or key: whatever its view asks of one is refused.
    pub fn apart(
        program: &'static str,
        code: crate::backend::blobs::Blob,
        cx: &mut Context<Self>,
    ) -> Self {
        let network = crate::runtime::Network::new();
        network.give(program, code);
        let mut seat = Self::on(network, program, super::frames::next_instance(), cx);
        seat.stands_apart = true;
        seat
    }

    /// Other `code` for a seat that stands [`apart`](Self::apart): it takes the place of what is
    /// drawn once its first tree is good, and [`Self::outdated`] says why where it does not.
    pub fn give(&self, code: crate::backend::blobs::Blob) {
        super::give(&self.network, self.program, self.instance, code);
    }

    /// Whether the view this seat draws is of `code`.
    pub fn draws(&self, code: &crate::backend::blobs::Blob) -> bool {
        match &lock(&self.mounted).slot {
            Slot::Ready(view) => view.runs(&code.sha256()),
            _ => false,
        }
    }

    /// Why a newer version than the one drawn is not drawn.
    pub fn outdated(&self) -> Option<&Failure> {
        self.notice.outdated.as_ref()
    }

    /// The root of this view, including its own keyboard context.
    pub fn viewed(&self) -> gpui_kit::Stateful<gpui_kit::Div> {
        use gpui_kit::{InteractiveElement as _, KeyContext, div};
        let mut context = KeyContext::default();
        context.set("ducktape_view", format!("view{}", self.instance()));
        div().id(self.ax_mark()).key_context(context)
    }

    /// A seat as tall as its contents in the shell’s own frame.
    pub fn fitted(entity: &Entity<Seat>, cx: &App) -> gpui_kit::AnyElement {
        use gpui_kit::*;
        use wire::methods::FrameLayout;
        let seat = entity.read(cx);
        match (seat.standin(), seat.tree()) {
            (Some(standin), _) if standin.loads() => {
                standin.in_its_frame(FrameLayout::Fit, seat, cx)
            }
            (Some(standin), _) => standin.element(entity.clone(), cx),
            (None, Some(tree)) => {
                let program = seat.program();
                let tree = seat
                    .viewed()
                    .debug_selector(move || format!("seat/{program}"))
                    .w_full()
                    .child(AnyView::from(tree).retained());
                div()
                    .w_full()
                    .children(seat.notice().element(entity.clone(), cx))
                    .child(tree)
                    .into_any_element()
            }
            (None, None) => div().into_any_element(),
        }
    }

    pub fn program(&self) -> &'static str {
        crate::runtime::current_id(&self.network, self.program)
    }

    pub fn network(&self) -> Arc<crate::runtime::Network> {
        self.network.clone()
    }

    /// Its pane's layout instance (its perf key).
    pub fn instance(&self) -> u64 {
        self.instance
    }

    /// Whether the view seated as `instance` is this seat's, or one framed in it.
    pub fn seats_the_view(&self, instance: u64, cx: &App) -> bool {
        self.instance == instance || self.frames.seat_the_view(instance, cx)
    }

    /// The id around the view's tree, `view/<program>`: the AX test door
    /// (`ax::tree`) reads the program off it. A host id, so no id a view
    /// sends is one.
    pub fn ax_mark(&self) -> gpui_kit::ElementId {
        crate::render::host_id(format!(
            "{}{}",
            crate::render::VIEW_MARK,
            super::super::slug(self.program())
        ))
    }

    pub fn tree(&self) -> Option<Entity<crate::render::ViewTree>> {
        self.tree.clone()
    }

    /// What a frame draws of this seat: nothing of the place it left, while it is on its way to another.
    pub(crate) fn tree_in_its_frame(&self) -> Option<Entity<crate::render::ViewTree>> {
        let is_there = self.on_its_way.is_none() & self.why_it_stopped.is_none();
        self.tree().filter(|_| is_there)
    }

    /// The load a frame of this seat says: none once there is a view to draw or a stop to say why. In
    /// content it says none either: a line there comes and goes over what the person is about to
    /// press, where a view that draws moves it once.
    pub(crate) fn loads_in_its_frame(&self) -> Option<&Standin> {
        let draws_its_view = self.tree.is_some() & self.on_its_way.is_none();
        let has_nothing_to_draw = !draws_its_view & self.why_it_stopped.is_none();
        let says_it = has_nothing_to_draw & self.nesting.is_part_of_screen();
        self.standin().filter(|standin| says_it & standin.loads())
    }

    pub(crate) fn stop_in_its_frame(&self) -> Option<Stop> {
        Some(Stop {
            why: self.why_it_stopped.clone()?,
            asks_again: self.asks_again(),
        })
    }

    pub(super) fn asks_again(&self) -> bool {
        let loads = self.standin().is_some_and(Standin::loads);
        loads & self.why_it_stopped.is_some()
    }

    /// Whoever draws this seat has just sent it to another place, away from the one it shows: nothing
    /// of that one is drawn from now on, and the new one is put in place once its view got there, as
    /// `until` says.
    pub fn goes_elsewhere(&mut self, until: Until, cx: &mut Context<Self>) {
        let goes_there_already = (self.on_its_way.as_ref()).is_some_and(|way| way.is_until(until));
        if !goes_there_already {
            let locked = lock(&self.mounted);
            let view = match &locked.slot {
                Slot::Ready(view) => Some(&**view),
                _ => None,
            };
            self.asked_before_it_was_sent = view.map(View::awaits).unwrap_or_default();
            self.on_its_way = Some(Way::to_go(until));
        }
        let waits = match self.standin {
            Some(_) => self.waits.clone(),
            None => Default::default(),
        };
        self.waits_anew(waits, cx);
        self.let_go_of_the_draw();
        if let Some(tree) = &self.tree {
            tree.update(cx, |tree, _| tree.goes_elsewhere());
        }
        self.standin
            .get_or_insert_with(|| Standin::from(&Slot::Loading));
        cx.notify();
    }

    pub fn full_bleed(&self, cx: &App) -> Option<wire::FullBleed> {
        self.tree.as_ref()?.read(cx).full_bleed()
    }

    /// The width the pane lays the view out from, where it sits now.
    pub fn min_width(&self, cx: &App) -> f32 {
        self.min_width_of(self.listed_min, cx)
    }

    fn min_width_of(&self, listed_min: f32, cx: &App) -> f32 {
        let sits_in_a_frame = self.in_frame.is_some() || self.placed.card;
        let on_screen = match (sits_in_a_frame, self.placed.float_min) {
            (true, _) => 0.,
            (false, Some(float_min)) => float_min,
            (false, None) => listed_min,
        };
        on_screen / crate::session::window_zoom(cx)
    }

    pub fn fills_its_body(&self) -> bool {
        self.fills
    }

    pub fn standin(&self) -> Option<&Standin> {
        self.standin.as_ref()
    }

    pub(super) fn waits(&self) -> &Wait {
        &self.waits
    }

    pub(super) fn waits_anew(&mut self, waits: Wait, cx: &mut Context<Self>) {
        self.has_come = false;
        self.has_marked_a_part_busy = false;
        self.goes_on_with(waits, cx);
    }

    pub fn goes_on_with(&mut self, wait: Wait, cx: &mut Context<Self>) {
        self.waits = wait;
        self.tell_the_tree_of_the_wait(cx);
    }

    pub(super) fn wait_until_it_has_come(&self) -> Option<Wait> {
        (!self.has_come).then(|| self.waits.clone())
    }

    fn tell_the_tree_of_the_wait(&self, cx: &mut Context<Self>) {
        if let Some(tree) = &self.tree {
            let wait = self.wait_until_it_has_come();
            tree.update(cx, |tree, _| tree.set_wait(wait));
        }
    }

    /// Whether its view is still to come: one that loads, or that runs and has drawn nothing yet.
    fn is_awaited(&self) -> bool {
        match &self.standin {
            Some(standin) => standin.loads(),
            None => self.tree.is_none(),
        }
    }

    /// Whether what it was opened for stands whole: its view drew it and marks no part busy, or, where it
    /// never marked one, read all it asked for; and so each view framed in it as a part of the screen.
    /// Or, where none comes, why. Until then whoever draws it may keep what stood in its place.
    pub fn has_come(&self) -> bool {
        match &self.standin {
            Some(standin) => !standin.loads(),
            None => self.has_come,
        }
    }

    /// Whoever looks at it waits for it alone, once its code is here ([`Awaited`]).
    fn goes_before_what_nobody_opened(&mut self, cx: &App) {
        let is_looked_for = self.is_shown(cx) && !self.has_come();
        let is_its_code_here = !lock(&self.mounted).waits_for_its_code();
        let goes_first = is_looked_for && is_its_code_here;
        if !goes_first {
            self.awaited = None;
        } else if self.awaited.is_none() {
            self.awaited = Some(Awaited::on(&self.network));
        }
    }

    pub(super) fn comes_once_it_is_whole(&mut self, cx: &mut Context<Self>) {
        let is_its_view_up = self.standin.is_none();
        let may_come_now = !self.has_come && is_its_view_up && !self.in_flight();
        let Some(tree) = self.tree.as_ref().filter(|_| may_come_now) else {
            return;
        };
        let has_a_busy_part = tree.read(cx).has_a_part_marked_busy();
        self.has_marked_a_part_busy |= has_a_busy_part;
        let stands = match &lock(&self.mounted).slot {
            Slot::Ready(view) => {
                let reads_unmarked = !self.has_marked_a_part_busy
                    && view.reads_what_it_shows(&self.asked_before_it_was_sent);
                view.drawn && !view.may_ask_on() && !reads_unmarked
            }
            _ => false,
        };
        let is_whole = stands && !has_a_busy_part && self.frames.have_come(cx);
        if is_whole {
            self.has_come = true;
            self.goes_before_what_nobody_opened(cx);
            self.tell_the_tree_of_the_wait(cx);
            cx.emit(crate::runtime::Turn(vec![Intent::Came]));
            cx.notify();
        }
    }

    /// `name`, the program's, as a title row over the view `(network, program, instance)` says it. While
    /// that view is still to come and on its way to a place, the place's own name belongs there: the
    /// program's comes only once that is a wait.
    pub fn names_while_it_loads(
        seat: Option<&Self>,
        (network, program, instance): (&crate::runtime::Network, &'static str, u64),
        name: gpui_kit::Div,
    ) -> gpui_kit::AnyElement {
        use gpui_kit::IntoElement as _;
        let is_awaited = seat.is_none_or(Self::is_awaited);
        let is_sent = crate::runtime::is_sent(network, program, instance)
            || seat.is_some_and(|seat| seat.on_its_way.is_some());
        match is_awaited && is_sent {
            true => crate::motion::once_it_is_a_wait(name, seat.map(Self::waits)),
            false => name.into_any_element(),
        }
    }

    pub fn notice(&self) -> &Notice {
        &self.notice
    }

    pub fn shown(&self) -> Shown {
        Shown {
            tree: self.tree(),
            standin: self.standin.clone(),
            notice: self.notice.clone(),
        }
    }

    fn hear_the_load(&mut self, cx: &mut Context<Self>) {
        let notice = Notice::of(&lock(&self.mounted));
        if self.notice != notice {
            self.notice = notice;
            cx.notify();
        }
    }

    pub(super) fn asking(&self) -> Option<&Entity<Asking>> {
        self.asking.as_ref()
    }

    pub fn window(&self) -> Option<AnyWindowHandle> {
        self.window
    }

    /// A turn from a window callback (`on_next_frame`, `observe_in`, a
    /// `window.update` closure): the window is borrowed there, so a nested
    /// `window.update` in `turn` would fail ("window not found").
    /// Deferred, the turn runs after that update returns, at app level.
    pub fn wake(&self, cx: &mut Context<Self>) {
        let this = cx.weak_entity();
        cx.defer(move |cx| {
            let _ = this.update(cx, |this, cx| this.turn(cx));
        });
    }

    /// `Seats::reconcile` places the pane: the window its commands run in,
    /// the body its view is laid out in (none until the desk is drawn), and
    /// whether that window is in front.
    pub fn place(
        &mut self,
        window: AnyWindowHandle,
        body: Option<(f32, f32)>,
        in_front: bool,
        cx: &mut Context<Self>,
    ) {
        if self.window != Some(window) || self.body != body || self.in_front != in_front {
            let leaves_the_front = self.in_front && !in_front;
            self.turns_again &= self.window == Some(window) && !leaves_the_front;
            self.window = Some(window);
            self.body = body;
            self.in_front = in_front;
            if let Some(tree) = &self.tree {
                tree.update(cx, |tree, cx| tree.set_web_window(window, cx));
            }
            self.frames.place_all(window, in_front, self.in_sight(), cx);
            self.wake(cx);
        }
    }

    pub fn is_open(&self) -> bool {
        self.pane == Pane::Open
    }

    pub fn is_hidden(&self) -> bool {
        self.placed.hidden
    }

    fn in_sight(&self) -> bool {
        let drawn = self.pane == Pane::Open && !self.placed.hidden;
        let shows_in_its_frame = self.in_frame != Some(false);
        drawn && shows_in_its_frame
    }

    fn is_to_be_current(&self, cx: &App) -> bool {
        let in_a_tab = || super::super::slot::stands_in_a_tab(self.program(), self.instance);
        let is_the_sidebar =
            || self.network.roster().slotted() == Some(self.program()) && !in_a_tab();
        let tells_of_others = || self.placed.stays_over_all() || is_the_sidebar();
        let reads_no_network = self.stands_apart;
        self.in_sight() || reads_no_network || self.goes_on_unseen(cx) || tells_of_others()
    }

    fn rests(&self, view: &View, cx: &App) -> bool {
        let comes_or_holds_one = view.placed_a_device || self.holds_a_device(cx);
        let plays_nothing = self.pane != Pane::Open || !comes_or_holds_one;
        self.tree.is_some() && !self.in_sight() && plays_nothing
    }

    /// Out of sight in its frame, or its pane closed, its news waits until it is seen again, so nothing it hears there has it
    /// ask on for ever. What a person did and what it asked for wait for nobody ([`View::has_work_unseen`]).
    fn hears_news(&self, cx: &App) -> bool {
        let is_open = self.pane == Pane::Open;
        is_open && (self.in_frame != Some(false) || self.goes_on_unseen(cx))
    }

    fn has_work_unseen(&self) -> bool {
        match &lock(&self.mounted).slot {
            Slot::Ready(view) => view.has_work_unseen(),
            _ => false,
        }
    }

    /// Whether the tree the pane draws is this view's.
    fn owns(&self, view: &View) -> bool {
        let is_the_one = |alive: &Arc<()>| Arc::ptr_eq(alive, &view.alive);
        self.generation == view.seated_generation() && self.alive.as_ref().is_some_and(is_the_one)
    }

    pub(super) fn holds_a_device(&self, cx: &App) -> bool {
        let in_its_tree = |tree: &Entity<crate::render::ViewTree>| tree.read(cx).holds_a_device();
        self.tree.as_ref().is_some_and(in_its_tree) || self.frames.hold_a_device(cx)
    }

    fn shows_a_call(&self, cx: &App) -> bool {
        let in_its_tree = |tree: &Entity<crate::render::ViewTree>| tree.read(cx).shows_a_call();
        self.tree.as_ref().is_some_and(in_its_tree) || self.frames.are_in_a_call(cx)
    }

    pub fn goes_on(&self) -> Option<OnNow> {
        self.goes_on
    }

    fn finds_what_goes_on(&self, cx: &App) -> Option<OnNow> {
        let has_stopped = (self.standin.as_ref()).is_some_and(|standin| !standin.loads());
        if has_stopped {
            return None;
        }
        let tree = self.tree.as_ref().map(|tree| tree.read(cx));
        let is_in_a_live_room = tree.is_some_and(crate::render::ViewTree::is_in_a_live_room);
        let mut on = tree.map(|tree| tree.on_now()).unwrap_or_default();
        let is_in_a_voice_call = match &mut lock(&self.mounted).slot {
            Slot::Ready(view) => {
                on.microphone |= view.hears_the_person();
                view.in_a_voice_call()
            }
            _ => false,
        };
        let goes_on = is_in_a_live_room || is_in_a_voice_call || on != OnNow::default();
        let in_itself = goes_on.then_some(on);
        let in_its_frames = self.frames.go_on(cx);
        in_itself
            .into_iter()
            .chain(in_its_frames)
            .reduce(OnNow::and)
    }

    fn tells_what_goes_on(&mut self, cx: &mut Context<Self>) {
        let goes_on = self.finds_what_goes_on(cx);
        if std::mem::replace(&mut self.goes_on, goes_on) != goes_on {
            cx.emit(crate::runtime::Turn(vec![Intent::GoesOn]));
        }
    }

    pub fn is_itself_in_a_live_room(&self, cx: &App) -> bool {
        let tree = self.tree.as_ref();
        tree.is_some_and(|tree| tree.read(cx).is_in_a_live_room())
    }

    pub(super) fn is_in_a_call(&self, cx: &App) -> bool {
        self.shows_a_call(cx)
            || match &mut lock(&self.mounted).slot {
                Slot::Ready(view) => view.in_a_voice_call(),
                _ => false,
            }
    }

    fn finishes_before(&self, swap: &Parked, view: &mut View, cx: &App) -> bool {
        view.goes_on_as(&swap.code.hash) && (self.shows_a_call(cx) || view.holds_a_persons_work())
    }

    fn on_screen(&self, cx: &App) -> bool {
        self.in_front && self.is_shown(cx)
    }

    /// Whether the shell shows the pane, were it behind another window or under the phone's own lock: what it reads comes
    /// meanwhile, and only what counts as seen waits until it is [`Self::on_screen`].
    fn is_shown(&self, cx: &App) -> bool {
        self.window.is_some() && self.in_sight() && !backgrounded(cx)
    }

    pub fn set_opener(&mut self, opener: super::frames::Opener) {
        self.opener = Some(opener);
    }

    pub(super) fn sit_in_a_frame(
        &mut self,
        opener: Option<super::frames::Opener>,
        nesting: super::frames::Nesting,
    ) {
        self.opener = opener;
        self.nesting = nesting;
        self.in_frame = Some(false);
    }

    pub(super) fn set_framed(&mut self, framed: wire::methods::Framing, cx: &mut Context<Self>) {
        if self.framed == framed {
            return;
        }
        self.framed = framed;
        if let Some(tree) = &self.tree {
            let flows = self.flows();
            tree.update(cx, |tree, _| tree.set_flows(flows));
        }
        self.wake(cx);
    }

    fn flows(&self) -> bool {
        self.framed.layout == wire::methods::FrameLayout::Flow
    }

    #[cfg(test)]
    pub(super) fn framed(&self) -> &wire::methods::Framing {
        &self.framed
    }

    pub(super) fn frame_answered(
        &mut self,
        ask: u64,
        answer: Option<Vec<u8>>,
        cx: &mut Context<Self>,
    ) {
        if let Slot::Ready(view) = &mut lock(&self.mounted).slot {
            view.frame_answered(ask, answer);
        }
        self.wake(cx);
    }

    /// What the view framed at `path` as `instance` asks of this one, and what of it goes on up, to the window.
    pub(super) fn a_frame_said(
        &mut self,
        (path, instance): (&crate::runtime::AuthoredPath, u64),
        intents: Vec<Intent>,
        cx: &mut Context<Self>,
    ) -> Vec<Intent> {
        let mut passed = Vec::new();
        for intent in intents {
            match intent {
                Intent::FrameAsk(child, kind, body) => {
                    self.frame_asked((path, instance), child, kind, body, cx);
                }
                Intent::Stopped(fault) => self.frame_stopped((path, instance), fault, cx),
                Intent::Reveal(reveal) => self.frame_reveal(path, reveal, cx),
                Intent::GoesOn => self.tells_what_goes_on(cx),
                other if super::frames::passes_up_from_a_frame(&other) => passed.push(other),
                _ => {}
            }
        }
        passed
    }

    pub(super) fn a_frame_settled(&mut self, cx: &mut Context<Self>) {
        self.frames.let_go_of_those_over(cx);
        self.ends_once_finished(cx);
    }

    fn frame_asked(
        &mut self,
        (path, instance): (&crate::runtime::AuthoredPath, u64),
        child: Option<u64>,
        kind: String,
        body: Vec<u8>,
        cx: &mut Context<Self>,
    ) {
        let Some((handler, ask)) = self.frames.asked(path, instance, child, cx) else {
            return;
        };
        let delivered = match &mut lock(&self.mounted).slot {
            Slot::Ready(view) => {
                view.frame_asked(handler, ask, kind, body);
                true
            }
            _ => false,
        };
        if !delivered {
            if let Some(ask) = ask {
                self.frames.answer(ask, None, cx);
            }
            return;
        }
        self.wake(cx);
    }

    fn frame_stopped(
        &mut self,
        (path, instance): (&crate::runtime::AuthoredPath, u64),
        fault: String,
        cx: &mut Context<Self>,
    ) {
        let Some(handler) = self.frames.stopped(path, instance) else {
            return;
        };
        if let Slot::Ready(view) = &mut lock(&self.mounted).slot {
            view.frame_stopped(handler, fault);
        }
        self.wake(cx);
    }

    fn frame_reveal(
        &mut self,
        path: &crate::runtime::AuthoredPath,
        reveal: crate::runtime::Reveal,
        cx: &mut Context<Self>,
    ) {
        if let Some(tree) = &self.tree {
            tree.update(cx, |tree, cx| tree.reveal_around(path, 0, reveal, cx));
        }
    }

    /// `intents` without the title and the place a view says of itself while it is on its way: those are of where it comes
    /// from. A view says each only as it changes, so what it has not said otherwise by then goes with the turn it arrives in.
    fn says_where_it_is(&mut self, intents: Vec<Intent>) -> Vec<Intent> {
        let kind = std::mem::discriminant::<Intent>;
        let mut said = std::mem::take(&mut self.said_on_its_way);
        said.retain(|held| !intents.iter().any(|now| kind(now) == kind(held)));
        if self.on_its_way.is_none() {
            said.extend(intents);
            return said;
        }
        let (of_a_place, others): (Vec<Intent>, Vec<Intent>) = (intents.into_iter())
            .partition(|intent| matches!(intent, Intent::Title(_) | Intent::Showing(_)));
        said.extend(of_a_place);
        self.said_on_its_way = said;
        others
    }

    fn hand_on(
        &mut self,
        intents: Vec<crate::runtime::Intent>,
        heard: &BTreeSet<u64>,
        cx: &mut Context<Self>,
    ) {
        let passed = self.answered_here(intents, heard, cx);
        if !passed.is_empty() {
            cx.emit(crate::runtime::Turn(passed));
        }
    }

    /// Answers what the seat itself answers of `intents`: the rest is for whoever holds it.
    fn answered_here(
        &mut self,
        intents: Vec<Intent>,
        heard: &BTreeSet<u64>,
        cx: &mut Context<Self>,
    ) -> Vec<Intent> {
        let mut passed = Vec::new();
        for intent in intents {
            match intent {
                Intent::MeasureText(id, runs) => self.answer_text_measure(id, &runs, cx),
                Intent::FrameAnswer(ask, body) => self.frames.answer(ask, Some(body), cx),
                other => passed.push(other),
            }
        }
        self.frames.forget_unheard(heard, cx);
        passed
    }

    fn answer_text_measure(
        &mut self,
        id: u64,
        runs: &[view_wire::methods::TextRun],
        cx: &mut Context<Self>,
    ) {
        let scale = crate::session::text_scale(self.placed.text_size, cx);
        let sizes = self.window.and_then(|window| {
            (window.update(cx, |_, window, cx| {
                crate::render::measure_text(runs, scale, window, cx)
            }))
            .ok()
        });
        if let Slot::Ready(view) = &mut lock(&self.mounted).slot {
            match sizes {
                Some(sizes) => view.text_measured(id, sizes),
                None => view.text_unmeasured(id),
            }
        }
        self.wake(cx);
    }

    #[cfg(test)]
    pub(super) fn seat_a_view_for_test(&mut self, view: crate::runtime::View) {
        lock(&self.mounted).slot = Slot::Ready(Box::new(view));
    }

    #[cfg(test)]
    pub(super) fn with_view_for_test<R>(
        &self,
        then: impl FnOnce(&mut crate::runtime::View) -> R,
    ) -> R {
        match &mut lock(&self.mounted).slot {
            Slot::Ready(view) => then(view),
            _ => panic!("no view is seated"),
        }
    }

    #[cfg(test)]
    pub(super) fn finish_intents_for_test(&mut self, cx: &mut Context<Self>) {
        let (intents, heard) = self.with_view_for_test(|view| {
            let intents = std::mem::take(&mut view.intents);
            (intents, view.heard_frame_asks().clone())
        });
        self.hand_on(intents, &heard, cx);
    }

    pub(super) fn show_in_its_frame(&mut self, shows: bool, cx: &mut Context<Self>) {
        if self.in_frame == Some(shows) {
            return;
        }
        self.in_frame = Some(shows);
        self.tell_the_view_whether_it_is_on_screen(cx);
        self.tell_the_web_whether_it_is_in_sight(cx);
        self.place_frames_again(cx);
        if !shows {
            self.goes_out_of_sight(cx);
        }
        self.wake(cx);
    }

    pub(super) fn goes_on_unseen(&self, cx: &App) -> bool {
        let plays_or_sends =
            (self.tree.as_ref()).is_some_and(|tree| tree.read(cx).plays_or_sends());
        plays_or_sends
            || match &mut lock(&self.mounted).slot {
                Slot::Ready(view) => view.in_a_voice_call(),
                _ => false,
            }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn frames_shown(
        &self,
    ) -> std::collections::HashMap<crate::runtime::AuthoredPath, super::frames::Framed> {
        self.frames.shown(&self.nesting)
    }

    pub(super) fn frame_parent(&self) -> super::frames::Parent {
        super::frames::Parent {
            network: self.network.clone(),
            opener: self.opener.clone(),
            program: self.program(),
            nesting: self.nesting.clone(),
            props: self.props.clone(),
            key: self.key.clone(),
            keys_free: self.keys_free,
            keys_home: self.keys_home.clone(),
            text_size: self.placed.text_size,
            web_covered: !self.web_in_sight(),
            wait: self.wait_until_it_has_come(),
        }
    }

    pub(super) fn reconcile_frames(
        &mut self,
        wanted: Vec<(crate::runtime::AuthoredPath, super::frames::Wanted)>,
        cx: &mut Context<Self>,
    ) {
        let parent = self.frame_parent();
        let Some(shown) = self.frames.reconcile(wanted, &parent, cx) else {
            return;
        };
        if let Some(tree) = &self.tree {
            tree.update(cx, |tree, cx| tree.set_frames(shown, cx));
        }
    }

    pub(super) fn frame_placed(
        &mut self,
        placed: &crate::render::FramePlaced,
        cx: &mut Context<Self>,
    ) {
        let Some(window) = self.window else {
            return;
        };
        let sight = (self.in_front, self.in_sight());
        let parent = self.frame_parent();
        let moved = (self.frames).place(placed, window, sight, &parent, cx);
        if moved {
            let shown = self.frames.shown(&self.nesting);
            if let Some(tree) = &self.tree {
                tree.update(cx, |tree, cx| tree.set_frames(shown, cx));
            }
        }
        self.comes_once_it_is_whole(cx);
    }

    fn web_in_sight(&self) -> bool {
        self.in_sight() && !self.web_covered
    }

    fn tell_the_web_whether_it_is_in_sight(&self, cx: &mut App) {
        let in_sight = self.web_in_sight();
        if let Some(tree) = &self.tree {
            tree.update(cx, |tree, cx| tree.set_web_in_sight(in_sight, cx));
        }
        self.frames.set_web_covered(!in_sight, cx);
    }

    fn place_frames_again(&self, cx: &mut App) {
        if let Some(window) = self.window {
            self.frames
                .place_all(window, self.in_front, self.in_sight(), cx);
        }
    }

    fn tell_the_view_whether_it_is_on_screen(&self, cx: &App) {
        if self.pane != Pane::Open {
            return;
        }
        let rests = !self.is_to_be_current(cx);
        let mut locked = lock(&self.mounted);
        let Slot::Ready(view) = &mut locked.slot else {
            return;
        };
        if rests {
            view.set_stays_current(false);
        }
        self.tell_its_sight(view, cx);
        view.sync_visibility();
    }

    fn tell_its_sight(&self, view: &mut View, cx: &App) {
        if self.is_shown(cx) {
            view.begins_to_follow();
        }
        view.set_visible(self.on_screen(cx));
    }

    /// The shell says where the pane sits beyond its window ([`Placed`]).
    pub fn set_placed(&mut self, placed: Placed, cx: &mut Context<Self>) {
        if self.placed != placed {
            let sight_moved = self.placed.hidden != placed.hidden;
            let min_width_moved = self.placed.float_min != placed.float_min;
            let framing_moved =
                self.placed.notices != placed.notices || self.placed.card != placed.card;
            self.placed = placed;
            if framing_moved {
                self.shell_frame(cx);
            }
            if min_width_moved {
                cx.notify();
            }
            if placed.hidden {
                self.goes_out_of_sight(cx);
            }
            if let Some(tree) = &self.tree {
                tree.update(cx, |tree, cx| {
                    tree.set_text_size(placed.text_size, cx);
                    tree.set_over_window(placed.over_window, cx);
                    tree.set_over_all(placed.stays_over_all(), cx);
                    tree.set_screen_past(placed.screen_past, cx);
                    tree.set_home_bar(placed.home_bar, cx);
                });
            }
            self.frames.set_text_size(placed.text_size, cx);
            self.tell_the_web_whether_it_is_in_sight(cx);
            if sight_moved {
                self.tell_the_view_whether_it_is_on_screen(cx);
                self.place_frames_again(cx);
            }
            self.wake(cx);
        }
    }

    fn shell_frame(&mut self, cx: &mut Context<Self>) {
        match self.placed.notices {
            Some(_) => notify::seat_list(self.program, self.instance),
            None => notify::unseat_list(self.program, self.instance),
        }
        let layout = match self.placed.card {
            true => wire::methods::FrameLayout::Fit,
            false => self.placed.notices.unwrap_or_default(),
        };
        let framed = wire::methods::Framing {
            layout,
            ..Default::default()
        };
        self.set_framed(framed, cx);
    }

    pub(super) fn set_text_size(
        &mut self,
        text_size: Option<crate::session::TextSize>,
        cx: &mut Context<Self>,
    ) {
        let placed = Placed {
            text_size,
            ..self.placed
        };
        self.set_placed(placed, cx);
    }

    pub fn set_web_covered(&mut self, covered: bool, cx: &mut Context<Self>) {
        if self.web_covered != covered {
            self.web_covered = covered;
            self.tell_the_web_whether_it_is_in_sight(cx);
        }
    }

    /// The layer that draws the seat says whether a view here may move the
    /// keys (see `keys_free`); the tree hears it too, and draws only where a
    /// dialog of it takes them.
    pub fn set_keys_free(&mut self, keys_free: bool, cx: &mut Context<Self>) {
        self.set_keys_free_in(None, keys_free, cx);
    }

    /// As `set_keys_free`, for a view that may move the keys while they are in `home`, which they
    /// were as the window was last drawn if `keys_free`.
    pub fn set_keys_free_in(
        &mut self,
        home: Option<KeysHome>,
        keys_free: bool,
        cx: &mut Context<Self>,
    ) {
        self.frames.set_keys_free_in(&home, keys_free, cx);
        self.keys_free = keys_free;
        self.keys_home = home;
        if let Some(tree) = &self.tree {
            tree.update(cx, |tree, cx| tree.set_keys_grant(keys_free, cx));
        }
    }

    pub fn set_row_ends(&mut self, ends: &crate::render::RowEnds, cx: &mut Context<Self>) {
        let held = self.row_ends.as_ref();
        if held.is_some_and(|held| std::rc::Rc::ptr_eq(held, ends)) {
            return;
        }
        self.row_ends = Some(ends.clone());
        if let Some(tree) = &self.tree {
            tree.update(cx, |tree, cx| tree.set_row_ends(Some(ends.clone()), cx));
        }
    }

    /// What Spotlight lists, for the view of this seat to lay out; [`Intent::LaidOut`] says when it has.
    pub fn set_spotlight(&mut self, feed: crate::runtime::SpotlightFeed, cx: &mut Context<Self>) {
        self.spotlight = Some(feed);
        self.wake(cx);
    }

    /// Whether the view this seat draws lays asking an agent out, beside what was found.
    pub fn lays_ask_out(&self) -> bool {
        self.lays_ask_out
    }

    /// How the shell draws the rows the view of this seat lays out.
    pub fn set_spotlight_rows(
        &mut self,
        rows: crate::render::spotlight::SpotlightRows,
        cx: &mut Context<Self>,
    ) {
        self.spotlight_rows = Some(rows.clone());
        if let Some(tree) = &self.tree {
            tree.update(cx, |tree, cx| tree.set_spotlight_rows(Some(rows), cx));
        }
    }

    /// The shell keeps `bar` over the top of this seat's view ([`crate::render::ViewTree::set_bar`]).
    pub fn set_bar(&mut self, bar: crate::render::Bar, cx: &mut Context<Self>) {
        self.bar = Some(bar);
        if let Some(tree) = &self.tree {
            tree.update(cx, |tree, cx| tree.set_bar(Some(bar), cx));
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn keys_free(&self) -> bool {
        self.keys_free
    }

    /// Whether it was placed in front (`place`).
    #[cfg(any(test, feature = "test-support"))]
    pub fn in_front(&self) -> bool {
        self.in_front
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn placed(&self) -> Placed {
        self.placed
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn web_covered(&self) -> bool {
        self.web_covered
    }

    /// The body its view is laid out in (`place`).
    #[cfg(any(test, feature = "test-support"))]
    pub fn body(&self) -> Option<(f32, f32)> {
        self.body
    }

    /// Whether its view hears the person call for it (`host.over_all`).
    pub fn hears_calls(&self) -> bool {
        match &lock(&self.mounted).slot {
            Slot::Ready(view) => (view.subscribers.first(crate::runtime::Topic::OverAll)).is_some(),
            _ => false,
        }
    }

    pub fn ask_item(&mut self, route: String, cx: &mut Context<Self>) -> crate::runtime::ItemAsked {
        let asked = match &mut lock(&self.mounted).slot {
            Slot::Ready(view) => view.ask_item(route),
            _ => crate::runtime::ItemAsked::NotReady,
        };
        if let crate::runtime::ItemAsked::Asked(_) = asked {
            self.wake(cx);
        }
        asked
    }

    pub fn set_key(&mut self, key: Vec<u8>, cx: &mut Context<Self>) {
        if self.key.as_ref() == Some(&key) {
            return;
        }
        self.frames.set_key(&key, cx);
        self.key = Some(key);
        self.wake(cx);
    }

    /// Session and Account land here as props: a turn only when they
    /// moved. Called from `Seats`' observers and `Seats::place`.
    pub fn set_props(&mut self, props: Props, cx: &mut Context<Self>) -> bool {
        if self.props.as_ref() == Some(&props) {
            return false;
        }
        let starts_again = {
            let mut mounted = lock(&self.mounted);
            let starts_again = mounted.rekey(&props);
            if starts_again && self.pane == Pane::Open {
                crate::runtime::reopen_place(
                    &self.network,
                    self.program(),
                    self.instance,
                    crate::runtime::Restart::Rekey,
                );
            }
            starts_again
        };
        if starts_again {
            self.in_flight = None;
            self._landing = None;
            self.keys_wait = Default::default();
            self.owed = true;
        }
        self.frames.set_props(&props, &self.frame_parent(), cx);
        self.props = Some(props);
        self.wake(cx);
        starts_again
    }

    /// The person asked to go back (the phone's gesture or its bar) while
    /// this seat's view is in front. The view hears it, as `Event::Back`,
    /// when the root of the last frame that landed has an `on_back` (a page
    /// under its root, an open sheet); otherwise it has nowhere to go back
    /// to, and the shell leaves the program. With a tick in flight that
    /// frame may be one tick old: a view that has just popped to its root
    /// hears a Back it has no use for and ignores it, and its next frame
    /// has no `on_back`. A page the edge swipe holds off holds there for the
    /// view's answer (`ViewTree::drag_page`).
    pub fn back(&mut self, cx: &mut Context<Self>) -> Back {
        let mounted = self.mounted.clone();
        let mut locked = lock(&mounted);
        let Slot::Ready(view) = &mut locked.slot else {
            return Back::Leave;
        };
        let Some(handler) = self.back_handler(view) else {
            return Back::Leave;
        };
        view.pending.push(wire::Event::Back { handler });
        locked.hears_an_act();
        drop(locked);
        if let Some(tree) = &self.tree {
            tree.update(cx, |tree, _| tree.back_heard());
        }
        self.wake(cx);
        Back::Heard
    }

    pub fn returned(&mut self, cx: &mut Context<Self>) {
        let answers = match &lock(&self.mounted).slot {
            Slot::Ready(view) => view.fault.is_none() && view.hears_returns(),
            _ => false,
        };
        if let Some(tree) = self.tree.as_ref().filter(|_| answers) {
            tree.update(cx, |tree, _| tree.back_returned());
        }
    }

    pub fn stepped_back_to(&mut self, stood: crate::history::Stood, cx: &mut Context<Self>) {
        if let Some(tree) = &self.tree {
            tree.update(cx, |tree, cx| tree.uncovers(stood, cx));
        }
    }

    /// The linear memory of the view running here, in bytes, as its runner
    /// reports it (wasmtime: now; JavaScriptCore: as of the view's last
    /// answer), not its compiled code; `None` while no view runs here (on
    /// its way, failed, none shipped).
    pub fn memory_bytes(&self) -> Option<usize> {
        match &lock(&self.mounted).slot {
            Slot::Ready(view) => Some(view.memory_bytes()),
            _ => None,
        }
    }

    pub fn back_goes_to(front: &Entity<Self>, cx: &App) -> Option<Entity<Self>> {
        let seat = front.read(cx);
        let tree = seat.tree.as_ref().map(|tree| tree.read(cx));
        let in_a_body = (seat.frames.bodies_in_sight())
            .filter(|(frame, _)| tree.is_none_or(|tree| !tree.covers_frame(frame)))
            .find_map(|(_, body)| Self::back_goes_to(body, cx));
        in_a_body.or_else(|| seat.hears_back().then(|| front.clone()))
    }

    fn hears_back(&self) -> bool {
        let locked = lock(&self.mounted);
        match &locked.slot {
            Slot::Ready(view) => self.back_handler(view).is_some(),
            _ => false,
        }
    }

    /// The handler a Back goes to: the `on_back` of the root of the last
    /// frame that landed, while this seat's view draws it unfaulted and is
    /// not on its way elsewhere.
    fn back_handler(&self, view: &View) -> Option<u32> {
        let is_drawn = view.fault.is_none() && self.generation == view.seated_generation();
        let heard = is_drawn && self.on_its_way.is_none();
        view.root()
            .and_then(wire::Node::interactivity)
            .and_then(|interactivity| interactivity.on_back)
            .filter(|_| heard)
    }

    /// The pane left every desk: one last update, drawn nowhere, and the
    /// intents it produced. With nothing under way the seat is over then;
    /// else it goes on until there is nothing ([`Settled`]), and whoever
    /// holds it holds it until then: dropped, it takes along what a person
    /// asked of its view. In the background there is no update: no call into
    /// a view is begun there (SPEC §4.3).
    #[must_use]
    pub fn hide(&mut self, cx: &mut Context<Self>) -> Vec<Intent> {
        let last = self.close(false, cx);
        if !self.is_unfinished(cx) {
            self.end(cx);
        }
        last
    }

    /// [`Self::hide`], but for its end: of a frame, whose embedder ends it.
    pub(super) fn close(&mut self, with_its_embedder: bool, cx: &mut Context<Self>) -> Vec<Intent> {
        let mut last = Vec::new();
        for (path, instance, said) in self.frames.close_all(cx) {
            last.extend(self.a_frame_said((&path, instance), said, cx));
        }
        self.pane = Pane::Closed { with_its_embedder };
        if self.placed.notices.is_some() {
            notify::unseat_list(self.program, self.instance);
        }
        last.extend(self.hide_view(cx));
        self.closes_at_its_path(cx);
        self.forget_its_pane();
        if let Some(tree) = &self.tree {
            tree.update(cx, |tree, cx| tree.release(cx));
        }
        self.wake(cx);
        last
    }

    /// What its view leaves goes by this close, however long the view goes on ([`Close`]). Whoever opens there meanwhile
    /// starts without it: it says that what the view is at is under way, which is so of this view alone. Only where it holds
    /// the one copy of what a person wrote is it left at once too.
    fn closes_at_its_path(&mut self, cx: &mut Context<Self>) {
        let mut locked = lock(&self.mounted);
        let Some(Holds::Drawn(path)) = self.holds(&locked) else {
            return;
        };
        let Slot::Ready(view) = &locked.slot else {
            return;
        };
        let close = Close::of_a_pane(path, &view.listing.wire);
        if close.leaves_the_only_words() && !backgrounded(cx) {
            locked.leaves_meanwhile = close.leaves();
        }
        drop(locked);
        self.closed_at = Some(close);
        self.leaves_its_words_meanwhile(cx);
    }

    fn leaves_its_words_meanwhile(&self, cx: &mut Context<Self>) {
        if lock(&self.mounted).leaves_meanwhile.is_some() {
            let mounted = self.mounted.clone();
            cx.spawn(async move |_, _| keep_in(mounted).await).detach();
        }
    }

    pub(super) fn goes_with_its_embedder(&mut self) {
        if let Pane::Closed { with_its_embedder } = &mut self.pane {
            *with_its_embedder = true;
        }
    }

    fn forget_its_pane(&self) {
        crate::runtime::seat_gone(&self.network, self.program(), self.instance);
        if let Some(chain) = self.network.chain() {
            crate::runtime::create::gone(chain, self.instance);
            crate::runtime::acts::gone(chain, self.instance);
        }
    }

    /// Whether anything asked of its view, or of a view framed in it, is under way. An ask that an embedder holds is its
    /// embedder's to finish, once both are closed.
    pub(super) fn is_unfinished(&self, cx: &App) -> bool {
        let embedder_stays =
            matches!(self.pane, Pane::Closed { with_its_embedder } if !with_its_embedder);
        let its_view_goes_on = match &lock(&self.mounted).slot {
            Slot::Ready(view) if self.owns(view) => {
                view.is_unfinished() || embedder_stays && view.waits_for_its_embedder()
            }
            _ => false,
        };
        its_view_goes_on || self.frames.are_unfinished(cx)
    }

    /// Ends a closed seat once nothing of it is under way. What a frame asked last is heard before this seat ends: its word
    /// was emitted ahead of the end deferred here.
    fn ends_once_finished(&mut self, cx: &mut Context<Self>) {
        let Pane::Closed { with_its_embedder } = self.pane else {
            return;
        };
        if self.is_unfinished(cx) {
            return;
        }
        if with_its_embedder {
            cx.emit(Settled);
            return;
        }
        let this = cx.weak_entity();
        cx.defer(move |cx| {
            let _ = this.update(cx, |this, cx| {
                if this.is_over() || this.is_unfinished(cx) {
                    return;
                }
                this.end(cx);
                cx.emit(Settled);
            });
        });
    }

    /// Closed, with nothing under way: whoever holds it lets it go.
    pub fn is_over(&self) -> bool {
        self.pane == Pane::Over
    }

    pub fn gives_its_view_back(&self) {
        let_go(&self.network, self.program(), self.instance);
    }

    pub(super) fn end(&mut self, cx: &mut App) {
        if self.is_over() {
            return;
        }
        self.pane = Pane::Over;
        self.awaited = None;
        self.frames.end_all(cx);
        self.forget_its_pane();
        self.leave(cx);
    }

    fn leave(&mut self, cx: &mut App) {
        self.forget_what_was_put_by();
        lock(&self.mounted).leaves_meanwhile = None;
        if backgrounded(cx) {
            return;
        }
        if let Some(left) = self.left(Going::Pane) {
            cx.spawn(async move |_: &mut gpui_kit::AsyncApp| left.await)
                .detach();
        }
        if let Slot::Ready(view) = &mut lock(&self.mounted).slot
            && let Some(from) = view.from.take()
        {
            from.ended();
        }
    }

    fn drew_in_front(&self, cx: &App) {
        let may_end = cx.try_global::<MayEnd>().is_some_and(|may_end| may_end.0);
        if may_end {
            return;
        }
        if let Slot::Ready(view) = &mut lock(&self.mounted).slot
            && view.ticks > 0
            && let Some(from) = view.from.take()
        {
            from.ended();
        }
    }

    fn left(&mut self, going: Going) -> Option<impl Future<Output = ()> + use<>> {
        let mut locked = lock(&self.mounted);
        let holds = self.holds(&locked)?;
        let view = match &mut locked.slot {
            Slot::Ready(view) => Some(view),
            _ => None,
        };
        let to = match (holds, going) {
            (Holds::Drawn(path), Going::App) => LeftFor::NextStart(path),
            (Holds::Drawn(_), Going::Pane) => self.closed_at.take()?.leaves()?,
            (Holds::Undrawn { .. }, Going::Pane) => {
                let view = view.filter(|view| view.fault.is_none())?;
                view.from.take()?.closed_undrawn();
                return None;
            }
            (Holds::Undrawn { on_disk: true, .. }, Going::App) => return None,
            (Holds::Undrawn { path, state, .. }, Going::App) => {
                LeftFor::NextStart(path).keep(state);
                return None;
            }
        };
        let leaving = locked.leave_state(to);
        drop(locked);
        self._landing = None;
        self.in_flight = None;
        self.keys_wait = Default::default();
        Some(leave_in(self.mounted.clone(), leaving?))
    }

    fn holds(&self, locked: &Mounted) -> Option<Holds> {
        if locked.card {
            return None;
        }
        let Slot::Ready(view) = &locked.slot else {
            let on = lock(&self.network.connection).clone();
            let (program, pane) = (self.program(), self.instance);
            let waits = crate::runtime::left::of_this_run(&on, program, pane, &locked.props);
            return waits.map(|(path, state)| Holds::Undrawn {
                path,
                state,
                on_disk: false,
            });
        };
        let drew = self.owns(view) && view.ticks > 0;
        if !drew {
            return view.from.as_ref().map(|from| Holds::Undrawn {
                path: from.path.clone(),
                state: from.state.clone(),
                on_disk: from.lies_on_disk(),
            });
        }
        if view.fault.is_some() {
            return None;
        }
        let route = view.showing.clone().unwrap_or_default();
        crate::runtime::left::located(&view.connection, view.program, &route, &locked.props)
            .map(Holds::Drawn)
    }

    pub(crate) fn quit(&mut self, cx: &mut App) -> Vec<LocalBoxFuture<'static, ()>> {
        let mut left = self.frames.quit(cx);
        let going = match self.pane {
            Pane::Open => Going::App,
            Pane::Closed { .. } | Pane::Over => Going::Pane,
        };
        left.extend((self.left(going)).map(|left| left.boxed_local()));
        left
    }

    pub(crate) fn put_by(&mut self, cx: &mut App) {
        self.frames.put_by(cx);
        let mut locked = lock(&self.mounted);
        let already = locked.put_by.is_some();
        let Some(holds) = self.holds(&locked).filter(|_| !already) else {
            return;
        };
        let (path, asked) = match holds {
            Holds::Drawn(path) => (path, false),
            Holds::Undrawn { on_disk: true, .. } => return,
            Holds::Undrawn { path, state, .. } => {
                LeftFor::NextStart(path.clone()).keep(state);
                (path, true)
            }
        };
        locked.put_by = Some(PutBy { path, asked });
        drop(locked);
        let mounted = self.mounted.clone();
        cx.spawn(async move |_: &mut gpui_kit::AsyncApp| keep_in(mounted).await)
            .detach();
    }

    pub(crate) fn in_front_again(&mut self, cx: &mut App) {
        self.frames.in_front_again(cx);
        self.forget_what_was_put_by();
        self.drew_in_front(cx);
    }

    fn forget_what_was_put_by(&self) {
        let put_by = lock(&self.mounted).put_by.take();
        if let Some(put_by) = put_by.filter(|put_by| put_by.asked) {
            crate::runtime::left::app_came_back(put_by.path);
        }
    }

    fn hide_view(&mut self, cx: &mut Context<Self>) -> Vec<Intent> {
        let released = self
            .tree
            .as_ref()
            .map(|tree| tree.update(cx, |tree, _| tree.release_held_keys()))
            .unwrap_or_default();
        let mounted = self.mounted.clone();
        let mut locked = lock(&mounted);
        let Mounted {
            slot, props, step, ..
        } = &mut *locked;
        let Slot::Ready(view) = slot else {
            return Vec::new();
        };
        let owns = self.owns(view);
        self.keys_wait = Default::default();
        self.holding = false;
        self.turns_again = false;
        self.animation_frame.forget_the_wait();
        if owns {
            view.pending.extend(released);
        }
        // a view never stepped here has nothing to hand over; one that was
        // gets its last update whether or not its window was in front
        if !owns || view.ticks == 0 {
            return Vec::new();
        }
        view.set_visible(false);
        view.drawn = false;
        view.pane_closed = true;
        // a tick in flight lands on the view as it is, kept, never drawn
        // (`landed`); this update's own waits behind it as any turn would,
        // nor runs while a step has the view (`Step`). A call that never
        // returns ends with its pane: from here on each has a slice to land
        // (`View::stop`)
        if view.ticking() {
            view.stop();
        } else if step.is_none() && !backgrounded(cx) {
            let (ticks, began) = (view.ticks, Instant::now());
            match view.begin_redraw(props) {
                Redraw::Quiet => {}
                Redraw::Ready => {
                    view.finish_redraw(props);
                }
                Redraw::Ticking => match view.landed_now() {
                    Some(landed @ Landed::Fault(Fault::Runner(_))) if view.kept.is_some() => {
                        view.parked = Some(landed);
                    }
                    Some(landed) => {
                        view.redraw_landed(landed);
                        view.finish_redraw(props);
                    }
                    None => {
                        view.stop();
                        self.wait(view, ticks, began, None, cx);
                    }
                },
            }
        }
        view.leaves_its_pane();
        let intents = std::mem::take(&mut view.intents);
        let heard = view.heard_frame_asks().clone();
        drop(locked);
        self.answered_here(intents, &heard, cx)
    }

    /// Whether a tick is in flight (begun, its frame not landed) or a step
    /// runs (`seat::Step`): the AX door parks a read until neither.
    pub fn in_flight(&self) -> bool {
        self.in_flight.is_some() || lock(&self.mounted).step.is_some()
    }

    /// The end of the wait for this seat: what it does has landed, or its call has used a whole slice of fuel; none
    /// when there is nothing to wait for.
    #[cfg(feature = "door")]
    pub fn landing(&mut self) -> Option<crate::ax::Landing> {
        if !self.in_flight() {
            return None;
        }
        let past_a_slice = super::past_a_slice::told(self.instance)?;
        let (tell, landed) = futures::channel::oneshot::channel();
        self.landings.push(tell);
        Some(Box::pin(async move {
            futures::future::select(landed, past_a_slice).await;
        }))
    }

    /// Whether this seat's call has used a whole slice of fuel and goes on.
    #[cfg(feature = "door")]
    pub fn still_working(&self) -> bool {
        self.in_flight() && super::past_a_slice::is_past(self.instance)
    }

    fn turn_once_written(&mut self, cx: &mut Context<Self>) {
        self.being_written.get_or_insert_with(|| {
            cx.spawn(async move |this, cx| {
                let _ = this.update(cx, |this, cx| {
                    this.being_written = None;
                    this.turn(cx);
                });
            })
        });
    }

    fn goes_out_of_sight(&mut self, cx: &mut Context<Self>) {
        self.let_go_of_the_draw();
        self.turns_again = false;
        if let Some(tree) = &self.tree {
            tree.update(cx, |tree, cx| {
                tree.lets_go_of_what_is_held(cx);
                tree.lets_go_of_its_pictures(cx);
            });
        }
    }

    fn tell_the_view_it_was_drawn(&self) {
        if let Slot::Ready(view) = &mut lock(&self.mounted).slot
            && self.owns(view)
        {
            view.was_drawn = true;
        }
    }

    fn let_go_of_the_draw(&mut self) {
        self.holding = false;
        self.keys_wait.end_undrawn();
    }

    /// The tree says that it draws before it says what the draw measures, all in one flush.
    fn was_drawn(&mut self, cx: &mut Context<Self>) {
        self.holding = false;
        if self.keys_wait.drawn() {
            let this = cx.weak_entity();
            cx.defer(move |cx| {
                let _ = this.update(cx, |this, _| this.keys_wait.told_of_the_draw());
            });
        }
    }

    fn keep_keys_waiting(&mut self, hold: gpui_kit::KeyboardHold, cx: &mut Context<Self>) {
        let is_seated = matches!(lock(&self.mounted).slot, Slot::Ready(_));
        let answers = is_seated && !super::past_a_slice::is_past(self.instance);
        if !answers {
            return;
        }
        self.keys_wait.ask(hold);
        self.watch_what_keys_wait_for(cx);
    }

    /// The pane comes to the front and the keys with it: what is typed from here on waits for the first
    /// this view draws, which says where in it they go. Only where its code is at hand, so that it starts
    /// at once: for what has to be fetched or compiled first nothing waits.
    pub fn keep_keys_for_its_start(
        &mut self,
        window: &mut gpui_kit::Window,
        cx: &mut Context<Self>,
    ) {
        let is_coming = self.starts_at_once && self.standin.as_ref().is_none_or(Standin::loads);
        let opens_soon = match &lock(&self.mounted).slot {
            Slot::Ready(view) => view.is_opening() && view.goes_on_soon(),
            _ => false,
        };
        let opens = self.revision == 0 || opens_soon;
        let comes_soon = is_coming && !super::past_a_slice::is_past(self.instance);
        if !comes_soon || !opens {
            return;
        }
        let hold = window.hold_keyboard(cx);
        self.keys_wait.starts(hold, self.in_flight());
        self.watch_what_keys_wait_for(cx);
    }

    fn watch_what_keys_wait_for(&mut self, cx: &mut Context<Self>) {
        let for_an_answer = self.keys_wait.is_for_an_answer() && self.in_flight();
        let waits = for_an_answer || self.keys_wait.is_for_a_start();
        let past = waits
            .then(|| super::past_a_slice::told(self.instance))
            .flatten();
        let watch = past.map(|past| {
            cx.spawn(async move |this, cx| {
                if past.await.is_ok() {
                    let _ = this.update(cx, |this, _| this.keys_wait = Default::default());
                }
            })
        });
        self.keys_wait.end_past_a_slice(watch);
    }

    fn tell_landed(&mut self) {
        if self.in_flight() {
            return;
        }
        for tell in self.landings.drain(..) {
            let _ = tell.send(());
        }
    }

    /// Every wake ends here: a reply, a clock item, a `ViewTree` event,
    /// moved props, the theme, the reader's languages, the text size, a
    /// load landing, a busy frame, the AX door before a read
    /// (`Seats::settle`). Never a draw, never a window callback (those go
    /// through `wake`). While a tick that changed what
    /// the tree draws waits for its draw, the turn waits too (`Drawn` runs
    /// it): one tick per draw, as when the view ticked on the draw path. A
    /// window nobody is at may not be drawn until someone is: what a person
    /// did there, and what the view asked for, waits for no draw of it.
    pub fn turn(&mut self, cx: &mut Context<Self>) {
        self.tell_landed();
        if self.is_over() {
            return;
        }
        if self.pane == Pane::Open || self.is_unfinished(cx) {
            self.take_a_turn(cx);
        }
        self.ends_its_turn(cx);
    }

    /// What follows from how the seat stands, at the end of a turn and of the landing of its tick, which is the turn's
    /// second half.
    fn ends_its_turn(&mut self, cx: &mut Context<Self>) {
        self.goes_before_what_nobody_opened(cx);
        self.tells_what_goes_on(cx);
        self.ends_once_finished(cx);
    }

    /// A press whose turn is owed and that finds an earlier one waiting for it still: to the person the app is stuck, and
    /// this is what its log keeps of why.
    fn says_a_press_is_unheard(&mut self, cx: &App) {
        if !self.owed {
            return;
        }
        let Some(since) = self.unheard_since else {
            self.unheard_since = Some(Instant::now());
            return;
        };
        tracing::warn!(
            target: "ducktape::app",
            reason = "press_unheard",
            program = self.program(),
            unheard_for = ?since.elapsed(),
            ticks_for = ?self.in_flight.map(|(_, begun)| begun.elapsed()),
            swaps = lock(&self.mounted).step.is_some(),
            is_written = self.being_written.is_some(),
            holds_for_its_draw = self.holding,
            is_behind = backgrounded(cx),
            "a view does not hear the person"
        );
    }

    /// What is drawn answers a press, or says that it stopped. One that waits on a call of the view's waits until that
    /// call runs on (`past_a_slice::RUNS_ON`), and then the view ends: its pane says so, and offers Try again. Nothing
    /// ends that nobody waits for.
    fn ends_a_view_that_runs_on(&mut self, cx: &mut Context<Self>) {
        let waits = self.owed && self.in_flight();
        if !waits || self.runs_on.is_some() {
            return;
        }
        let told = super::past_a_slice::told_as_it_runs_on(self.instance);
        self.runs_on = Some(cx.spawn(async move |this, cx| {
            if let Some(told) = told
                && told.await.is_err()
            {
                return;
            }
            let _ = this.update(cx, |this, _| {
                this.runs_on = None;
                this.end_the_view_that_runs_on();
            });
        }));
    }

    fn end_the_view_that_runs_on(&self) {
        let mut locked = lock(&self.mounted);
        let is_taken_up = locked.step == Some(Step::TakingUp);
        let Slot::Ready(view) = &mut locked.slot else {
            return;
        };
        // a replacement that runs on is let go by the press itself (`Mounted::is_acted_in`)
        let its_next_runs_on = is_taken_up && super::past_a_slice::runs_on(self.instance);
        if !view.runs_on() && !its_next_runs_on {
            return;
        }
        view.ends_as_it_runs_on();
        let hash = view.hash.as_ref();
        tracing::error!(
            target: "ducktape::app",
            reason = "view_ran_on",
            program = self.program(),
            hash = %hash.map_or_else(|| "-".to_owned(), |hash| noded_client::hex::hex_encode(hash)),
            ticks_for = ?self.in_flight.map(|(_, begun)| begun.elapsed()),
            "a view did not hear the person, and was ended"
        );
        locked.hears_an_act();
    }

    fn take_a_turn(&mut self, cx: &mut Context<Self>) {
        // a step that runs has the drawn view until it ends; it wakes the
        // seat then
        let hears_news = self.hears_news(cx);
        let turns_later = backgrounded(cx) || !hears_news && !self.has_work_unseen();
        if turns_later {
            self.keys_wait.wait_for_no_turn();
        }
        let waits_for_its_draw = self.holding && (self.on_screen(cx) || !self.has_work_unseen());
        let waits = waits_for_its_draw
            || self.in_flight.is_some()
            || self.being_written.is_some()
            || lock(&self.mounted).step.is_some()
            || turns_later;
        if waits {
            self.owed = true;
            self.watch_what_keys_wait_for(cx);
            return;
        }
        self.owed = false;
        self.unheard_since = None;
        self.runs_on = None;
        #[cfg(any(test, feature = "test-support"))]
        {
            self.turns += 1;
        }
        let is_to_be_current = self.is_to_be_current(cx);
        let mounted = self.mounted.clone();
        let mut locked = lock(&mounted);
        let shown = Instant::now();
        let program = self.program();
        let Mounted {
            slot,
            props,
            swap,
            to_start,
            ..
        } = &mut *locked;
        let view = match slot {
            Slot::Ready(view) => view,
            Slot::Empty => {
                drop(locked);
                let words = why_no_view(&self.network, program);
                return self.show_standin(words.into(), cx);
            }
            Slot::Failed(failure) => {
                let standin = Standin::from(&*failure);
                drop(locked);
                return self.show_standin(standin, cx);
            }
            // compiled, a load parked its start: seated and inited here,
            // then drawn
            Slot::Compiled(_) if to_start.is_some() => {
                drop(locked);
                if start_here(&mounted, program, cx) {
                    return self.take_a_turn(cx);
                }
                return self.show_standin(Standin::from(&Slot::Loading), cx);
            }
            // on its way, or compiled and being started for this pane
            loading => {
                let standin = Standin::from(&*loading);
                drop(locked);
                return self.show_standin(standin, cx);
            }
        };
        // The view lays itself out in its pane's body, and hears it ahead
        // of every tick. A pane with none yet (its desk is not drawn) does
        // not tick: `place` turns the seat when the body comes.
        // a tick another seat began (one let go of, a `hide`) lands here
        // first, as this seat's own would
        if view.ticking() {
            let ticks = view.ticks;
            let parked = view.parked.take();
            return self.wait(view, ticks, shown, parked, cx);
        }
        // a page that died outside a tick (a kept snapshot's, a swap's) is
        // taken up again before anything else begins a call: in a task the
        // seat does not own, which wakes the seat when done. A replacement
        // that waits goes first: it carries on from the same kept state
        if view.parked.is_some() && swap.is_none() {
            drop(locked);
            cx.spawn(async move |_, cx| {
                // backgrounded before the task ran: the turn in front again
                // spawns it again
                if !cx.update(|cx| backgrounded(cx)) {
                    take_up(mounted).await;
                }
            })
            .detach();
            return;
        }
        let is_open = self.pane == Pane::Open;
        let takes_a_swap = is_open && (is_to_be_current || view.parked.is_some());
        let swap_comes = takes_a_swap
            && (swap.as_ref()).is_some_and(|swap| !self.finishes_before(swap, view, cx));
        let swap_now = swap_comes && !view.has_input_to_answer();
        if swap_now {
            drop(locked);
            cx.spawn(async move |_, cx| {
                // backgrounded before the task ran: the turn in front again
                // spawns it again
                if !cx.update(|cx| backgrounded(cx)) {
                    swap_in(mounted, program).await;
                }
            })
            .detach();
            return;
        }
        let nothing_to_draw = !self.stands_apart && view.listing.only_lays_spotlight_out();
        if nothing_to_draw {
            let words = why_nothing_is_drawn(&view.listing.name);
            drop(locked);
            return self.show_standin(words.into(), cx);
        }
        let Some((width, height)) = self.body else {
            return;
        };
        view.placed_in(self.instance);
        // the press or key the host last received for this tree is the
        // view's activation for the requests this redraw answers
        let mut paste = None;
        if let Some(tree) = &self.tree
            && let Some(at) = tree.read(cx).take_activation()
        {
            let held = tree.read(cx).take_held();
            let gives = tree.read(cx).take_gives();
            if self.owns(view) {
                view.activation = Some(view::Press::at(at));
                view.held = held;
                if gives.fields {
                    view.by_hand
                        .given(tree.update(cx, |tree, _| tree.gives_addresses()));
                }
                paste = gives.paste;
            }
        }
        *props = self.props.clone();
        view.set_key(self.key.clone());
        let ticks = view.ticks;
        view.set_stays_current(is_to_be_current);
        self.tell_its_sight(view, cx);
        view.keeps_above = self.placed.keeps_above;
        view.sync_framed(&self.framed);
        view.sync_spotlight(self.spotlight.as_ref());
        view.set_placement(wire::methods::Placement {
            floating: self.placed.float_min.is_some(),
            on_top: self.placed.on_top,
        });
        view.set_over_all(self.placed.over_all);
        view.set_before(self.placed.before);
        view.sync_theme(
            gpui_kit::component::Theme::global(cx).is_dark(),
            crate::theme::chosen(cx),
        );
        let touch = crate::contract::os().facts().touch_first;
        if self.placed.card {
            view.in_card();
        }
        view.sync_pointer(touch);
        view.sync_locale(crate::locale::languages(cx));
        if let Some(chosen) = cx.try_global::<Chosen>() {
            view.sync_shortcuts(chosen);
        }
        let width = if touch {
            width
        } else {
            width.max(self.min_width_of(view.listing.min_width as f32, cx))
        };
        let (width, height) = crate::render::zoom::viewport_in_view_pixels(
            width,
            height,
            crate::session::text_scale(self.placed.text_size, cx),
        );
        let root = f32::from(gpui_kit::component::Theme::global(cx).font_size);
        view.sync_viewport(width, height, root);
        view.drawn = !self.rests(view, cx);
        view.hears_news = hears_news;
        self.keys_wait.answered_by_the_tick_that_begins();
        let redraw = view.begin_redraw(props);
        if matches!(redraw, Redraw::Ticking) {
            view.clipboard.paste = paste;
        }
        let again = match redraw {
            Redraw::Quiet => false,
            Redraw::Ready => view.finish_redraw(props),
            Redraw::Ticking => match view.landed_now() {
                // dead already: taken up again as a later death is
                Some(landed @ Landed::Fault(Fault::Runner(_))) if view.kept.is_some() => {
                    return self.wait(view, ticks, shown, Some(landed), cx);
                }
                Some(landed) => {
                    view.redraw_landed(landed);
                    view.finish_redraw(props)
                }
                // the frame lands later: the turn's second half waits for it
                None => {
                    let other_code_waits = takes_a_swap
                        && (swap.as_ref()).is_some_and(|swap| !view.runs(&swap.code.hash));
                    if other_code_waits || !is_open {
                        view.stop();
                    }
                    return self.wait(view, ticks, shown, None, cx);
                }
            },
        };
        self.finish(locked, ticks, shown, again, cx);
        self.after_turn(cx);
    }

    fn after_turn(&self, cx: &mut Context<Self>) {
        // a view whose pane closed ends as the code it runs, and leaves its
        // state as it ends
        if self.pane != Pane::Open {
            self.leaves_its_words_meanwhile(cx);
            return;
        }
        self.drew_in_front(cx);
        let is_to_be_current = self.is_to_be_current(cx);
        let (swap, keep, puts_by) = {
            let mut locked = lock(&self.mounted);
            let Mounted {
                slot,
                swap,
                step,
                put_by,
                ..
            } = &mut *locked;
            match slot {
                Slot::Ready(view) if step.is_none() => {
                    let takes_a_swap = is_to_be_current || view.parked.is_some();
                    let swap_comes = takes_a_swap
                        && (swap.as_ref())
                            .is_some_and(|swap| !self.finishes_before(swap, view, cx));
                    let swap_ready = swap_comes && !view.has_input_to_answer();
                    let wanted = (put_by.as_ref()).is_some_and(|put_by| !put_by.asked);
                    let puts_by = wanted && view.may_be_asked();
                    (
                        swap_ready && !view.ticking(),
                        !swap_comes && (view.keep_due() || puts_by),
                        puts_by,
                    )
                }
                _ => (false, false, false),
            }
        };
        if swap {
            self.wake(cx);
        } else if keep {
            let mounted = self.mounted.clone();
            cx.spawn(async move |_, cx| {
                if puts_by || !cx.update(|cx| backgrounded(cx)) {
                    keep_in(mounted).await;
                }
            })
            .detach();
        }
    }

    /// The turn's second half waits for `view`'s tick in flight: a task of
    /// the seat's takes the frame when it lands (`landed`).
    fn wait(
        &mut self,
        view: &View,
        ticks: u64,
        shown: Instant,
        first: Option<Landed>,
        cx: &mut Context<Self>,
    ) {
        let landing = view.landing();
        let alive = view.alive.clone();
        let mounted = self.mounted.clone();
        self.in_flight = Some((ticks, shown));
        self.watch_what_keys_wait_for(cx);
        self._landing = Some(cx.spawn(async move |this, cx| {
            let landed = match first {
                Some(landed) => landed,
                None => super::super::view::next(&landing).await,
            };
            let landed = parked_where_it_revives(&mounted, &alive, landed);
            let _ = this.update(cx, |this, cx| {
                this.landed(&alive, landed, cx);
                this.tell_landed();
                this.ends_its_turn(cx);
            });
        }));
    }

    /// A frame that landed after its turn returned: taken in by the view it
    /// was asked of, and the turn finished. After `hide` its requests are
    /// answered, and nothing is drawn. A turn owed
    /// meanwhile runs now, unless the tree holds for its draw. `None`: a
    /// death parked on the view, which the next turn in front takes up
    /// (`View::parked`).
    fn landed(&mut self, alive: &Arc<()>, landed: Option<Landed>, cx: &mut Context<Self>) {
        let Some((ticks, shown)) = self.in_flight.take() else {
            return;
        };
        self._landing = None;
        let Some(landed) = landed else {
            self.keys_wait.answers_landed().clear();
            self.owed = true;
            if !self.holding {
                self.turn(cx);
            }
            return;
        };
        let mounted = self.mounted.clone();
        let mut locked = lock(&mounted);
        let Mounted { slot, props, .. } = &mut *locked;
        match slot {
            // the instance it was asked of is still the seat's
            Slot::Ready(view) if Arc::ptr_eq(alive, &view.alive) => {
                view.redraw_landed(landed);
                let again = view.finish_redraw(props);
                if self.is_over() {
                    return;
                }
                self.finish(locked, ticks, shown, again, cx);
                self.after_turn(cx);
            }
            // replaced or stopped meanwhile: the answer went with it
            _ => {
                drop(locked);
                self.keys_wait.answers_landed().clear();
            }
        }
        if self.owed && !self.holding {
            self.turn(cx);
        }
    }

    /// A turn's second half, its tick (if any) landed: what the view asked
    /// for goes to the tree, the window and the app.
    fn finish(
        &mut self,
        mut locked: std::sync::MutexGuard<'_, Mounted>,
        ticks: u64,
        shown: Instant,
        again: bool,
        cx: &mut Context<Self>,
    ) {
        let answered = self.keys_wait.answers_landed();
        let Slot::Ready(view) = &mut locked.slot else {
            return;
        };
        if self.pane != Pane::Open {
            view.execute_widget_commands(|_| Err("its pane closed".to_owned()));
        }
        clipboard::mount(view, cx);
        picker::mount(view, cx);
        // a clipboard answer lands after `redraw` judged the frame: it is
        // still a reason to turn again
        let again = again || !view.pending.is_empty();
        let wants_animation_frame = view.frame.animation_frame;
        let next_tick = kernel::next_tick(&view.clocks);
        if let Some(fault) = &view.fault {
            let standin = Standin::from(&view.failure(noded_client::words::own(fault)));
            drop(locked);
            return self.show_standin(standin, cx);
        }
        let generation = view.seated_generation();
        let key = view.perf_key();
        let same = self.owns(view);
        let commanded = !view.widget_commands.is_empty();
        let takes_moves = commanded || !self.rests(view, cx);
        let moved = self.revision != view.frame_rev;
        let fresh = (!same || (moved && takes_moves)).then(|| {
            let (mut tree, pictures) = view.drawn();
            tree.is_boxed = true;
            view.placed_a_device = false;
            (tree, pictures, view.frame_rev, view.take_moved())
        });
        #[cfg(any(test, feature = "test-support"))]
        let list_requests = (cx.is_test() && same && fresh.is_some())
            .then(|| test_support::ListRequests::from_tick(view));
        let adopt = (!same).then(|| Adopted {
            alive: view.alive.clone(),
            changes: view.replies.changes(),
            owed: view.replies.answer_owed(),
            code: view.code_texts.clone(),
            held: view.picker.held(),
            unsealing: view.unsealing.clone(),
            press: view.activation.clone(),
        });
        let commands = view.widget_commands.len();
        let queued_edits: Vec<(wire::WidgetTarget, u64)> = view
            .widget_commands
            .iter()
            .filter_map(|(_, command)| {
                let (_, revision) = command.read_at()?;
                Some((View::command_target(command)?.to_vec(), revision))
            })
            .collect();
        let intents = std::mem::take(&mut view.intents);
        let (laid_out, lays_ask_out) = (view.laying.answered(), view.lays_ask_out());
        let handed = view.handed.take();
        let heard = view.heard_frame_asks().clone();
        let tooltips = std::mem::take(&mut view.tooltip_responses);
        // the frame came with the person's press or key: a sound it starts
        // (a microphone's monitor, a recording) may start
        let pressed = view.pressed();
        let press = view.activation.clone();
        let pressed_at = view.pressed_at().filter(|_| crate::perf::on());
        let listed_min = view.listing.min_width as f32;
        let zoom = crate::session::text_scale(self.placed.text_size, cx);
        let body = view
            .viewport_sent
            .map(|body| crate::render::zoom::body_in_window_pixels(body, zoom));
        let first_tree = ticks == 0 && view.ticks == 1;
        let (is_opening, goes_on_soon) = (view.is_opening(), view.goes_on_soon());
        let back_queued = view.back_queued();
        if !same {
            self.asked_before_it_was_sent.clear();
            self.has_marked_a_part_busy = false;
        }
        if let Some(way) = &mut self.on_its_way {
            if !same {
                way.starts_over();
            }
            if let Some(handed) = &handed {
                way.is_sent(handed);
            }
        }
        let is_on_its_way = view.route_queued()
            || back_queued
            || (self.on_its_way.as_mut())
                .is_some_and(|way| way.goes_on(view, &self.asked_before_it_was_sent, &intents));
        drop(locked);
        let opens = !same || super::visits::Visits::goes_elsewhere(handed.as_ref(), &intents);
        let _asking = gpui_kit::asking(match pressed {
            _ if opens => "open",
            true => "reply",
            false => "program",
        });
        let mut intents = (self.visits).follow(handed, intents, self.tree.as_ref(), cx);
        let lays_out_anew = fresh.is_some() | (self.laid_out != laid_out);
        if self.lays_ask_out != lays_ask_out {
            cx.notify();
        }
        (self.laid_out, self.lays_ask_out) = (laid_out, lays_ask_out);
        intents.extend(laid_out.filter(|_| lays_out_anew).map(Intent::LaidOut));

        if !same {
            self.said_on_its_way.clear();
        }
        // Where this view has shown nothing yet, its first page stays off the
        // screen while it has still to hear where it goes, also where the
        // tree of the view it replaces stands.
        let shows_nothing_yet = !same || self.tree.is_none() || self.standin.is_some();
        if is_on_its_way && shows_nothing_yet {
            self.on_its_way.get_or_insert_default();
            self.show_standin(Standin::from(&Slot::Loading), cx);
        } else if !is_on_its_way && self.on_its_way.take().is_some() {
            cx.notify();
        }
        // a pane draws a placed seat's tree; nothing draws an unplaced or
        // hidden one, and nothing redraws for a tick that gave the tree
        // nothing new
        let is_drawn = self.window.is_some() && self.in_sight() && self.on_its_way.is_none();
        self.holding = fresh.is_some() && is_drawn;
        if self.on_its_way.is_none() && self.standin.take().is_some() {
            self.why_it_stopped = None;
            self.asking = None;
            cx.notify();
        }
        if self.listed_min != listed_min {
            self.listed_min = listed_min;
            cx.notify();
        }
        if let Some((drawn, pictures, rev, moved)) = fresh {
            #[cfg(any(test, feature = "test-support"))]
            if let Some(requests) = list_requests {
                requests.check_redraw(self.program(), drawn.held.root());
            }
            let _replacing = crate::perf::time(key, "replace");
            self.revision = rev;
            let fills = drawn.fills_its_body();
            if self.fills != fills {
                self.fills = fills;
                cx.notify();
            }
            match (&self.tree, adopt) {
                // the tree's own notify dirties its window; nothing the
                // pane reads off the seat moved
                (Some(tree), None) => tree.update(cx, |tree, cx| {
                    tree.set_pictures(pictures);
                    tree.set_press(press);
                    tree.set_answers_press(pressed_at);
                    tree.set_trace_frame(rev);
                    tree.set_back_queued(back_queued);
                    tree.replace_moved(drawn, &queued_edits, &moved, cx)
                }),
                (_, adopt) => {
                    self.mount(drawn, pictures, generation, key, adopt, cx);
                    if let Some(tree) = &self.tree {
                        tree.update(cx, |tree, _| tree.set_trace_frame(rev));
                    }
                    cx.notify();
                }
            }
            let framed = self
                .tree
                .as_ref()
                .map(|tree| super::frames::wanted(tree.read(cx)));
            self.reconcile_frames(framed.unwrap_or_default(), cx);
            if first_tree && crate::perf::on() {
                // a fresh view's first tree: from this turn's start, the
                // first to find it seated, to its tree mounted
                crate::perf::record(key, "first_tree", shown.elapsed().as_micros() as u64);
            }
        }
        if let Some(tree) = &self.tree {
            // the body the view was told: a sheet docks by its class
            tree.update(cx, |tree, cx| {
                tree.set_body(body, cx);
                // the view answered a Back the edge swipe let go as: a page
                // it did not pop to slides back
                if !back_queued {
                    tree.back_answered(cx);
                }
            });
        }
        if !tooltips.is_empty()
            && let Some(tree) = &self.tree
        {
            tree.update(cx, |tree, cx| tree.tooltip_responses(tooltips, cx));
        }
        let done = match commands {
            0 => 0,
            _ => self.run_commands_before_the_draw(generation, cx),
        };
        if commands > done {
            self.run_widget_commands(generation, answered, cx);
        } else if self.holding {
            self.keys_wait.end_with_the_draw(answered);
        }
        let intents = self.says_where_it_is(intents);
        self.hand_on(intents, &heard, cx);
        self.comes_once_it_is_whole(cx);
        self.arm_clock(next_tick, cx);
        let has_more_to_hear = again || done > 0;
        self.keys_wait
            .tick_landed(is_opening && (has_more_to_hear || goes_on_soon));
        if has_more_to_hear {
            self.turn_after_the_frame(cx);
        }
        self.ask_animation_frame(wants_animation_frame, shown, generation, cx);
    }

    fn turn_after_the_frame(&mut self, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.turns_again, true) {
            return;
        }
        let is_drawn = self.on_screen(cx) && self.on_its_way.is_none();
        let drawn_in = self.window.filter(|_| is_drawn);
        cx.spawn(async move |this, cx| {
            let after_the_frame = this.clone();
            let asked = drawn_in.is_some_and(|window| {
                let asked = window.update(cx, |_, window, _| {
                    window.on_next_frame(move |_, cx| {
                        let _ = after_the_frame.update(cx, Self::turned_after_the_frame);
                    });
                });
                asked.is_ok()
            });
            if !asked {
                let _ = this.update(cx, Self::turned_after_the_frame);
            }
        })
        .detach();
    }

    fn turned_after_the_frame(&mut self, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.turns_again) {
            self.wake(cx);
        }
    }

    fn ask_animation_frame(
        &mut self,
        asked_through: Option<u64>,
        tick_began: Instant,
        generation: u64,
        cx: &mut Context<Self>,
    ) {
        if !self
            .animation_frame
            .landed(generation, asked_through, tick_began)
        {
            return;
        }
        let Some(window) = self.window else {
            return self.animation_frame.not_scheduled();
        };
        let this = cx.weak_entity();
        let asked = window.update(cx, |_, window, _| {
            window.on_next_frame(move |_, cx| {
                let _ = this.update(cx, |this, cx| this.animation_frame_drawn(cx));
            });
        });
        if asked.is_err() {
            self.animation_frame.not_scheduled();
        }
    }

    fn animation_frame_drawn(&mut self, cx: &mut Context<Self>) {
        let drawn_at = Instant::now();
        let Some(drawn) = self.animation_frame.drawn(drawn_at) else {
            return;
        };
        let mut locked = lock(&self.mounted);
        let Slot::Ready(view) = &mut locked.slot else {
            return;
        };
        if view.seated_generation() != drawn.generation {
            return;
        }
        view.pending.push(wire::Event::AnimationFrame {
            elapsed_micros: drawn.elapsed_micros,
            requests_through: drawn.requests_through,
            at_micros: crate::render::host_clock_micros(drawn_at),
        });
        drop(locked);
        self.wake(cx);
    }

    pub(super) fn show_standin(&mut self, standin: Standin, cx: &mut Context<Self>) {
        // the standin goes over the tree, whose draw would release the hold
        self.holding = false;
        self.keys_wait.stood_in_for(standin.loads());
        // a view that stopped (a fault, a failed load, none to show) keeps
        // no camera or microphone open under its standin, and no page held
        // for a Back it will not answer; a load's leaves the tree as it is
        if !standin.loads()
            && let Some(tree) = &self.tree
        {
            tree.update(cx, |tree, cx| {
                tree.release_media(cx);
                tree.back_answered(cx);
            });
        }
        if standin.loads() && !self.is_awaited() {
            self.waits_anew(Default::default(), cx);
        }
        if self.standin.as_ref() != Some(&standin) {
            let stop = (!standin.loads()).then(|| standin.clone());
            self.standin = Some(standin);
            cx.notify();
            if let Some(stop) = stop {
                self.view_stopped(stop, cx);
            }
        }
    }

    fn view_stopped(&mut self, why: Standin, cx: &mut Context<Self>) {
        let stopped = why.stopped.as_deref();
        self.asking = stopped.map(|stopped| self.asks_about(stopped, &why.words, cx));
        let words = why.words.said(Tongue::of(cx)).to_string();
        self.why_it_stopped = Some(why);
        cx.emit(crate::runtime::Turn(vec![Intent::Stopped(words)]));
    }

    /// The stop to copy, and to send where the code says a commit of whoever makes the app.
    fn asks_about(
        &self,
        stopped: &super::Stopped,
        said: &Phrase,
        cx: &mut Context<Self>,
    ) -> Entity<Asking> {
        let program = self.program();
        let connection = lock(&self.network.connection).clone();
        let copied = format!(
            "View crash: {program}\nApp: {}\nNetwork: {}\nError: {}\n\n{}",
            crate::crash::app_named(),
            connection.chain,
            said.english(),
            stopped.vm_dump,
        );
        let asking = cx.new(|_| Asking::of_a_screen(program, copied));
        let code = stopped.code.filter(|_| publisher::makes(program));
        let Some((code, road)) = code.zip(cx.try_global::<Road>().cloned()) else {
            return asking;
        };
        let (asked, stop) = (asking.downgrade(), stopped.stop.clone());
        cx.spawn(async move |_, cx| {
            let built_from = crate::runtime::kernel::built_from(&connection, &code);
            let commit = built_from.await;
            let Some(commit) = commit.filter(|commit| crate::crash::is_commit(commit)) else {
                return;
            };
            let ran = Ran {
                program,
                commit: &commit,
                code,
            };
            let report = crate::crash::of_a_screen(road.app, ran, &stop);
            let _ = asked.update(cx, |asked, cx| asked.may_send(report, road.sendings, cx));
        })
        .detach();
        asking
    }

    /// A first tree, or a new deployment's: a fresh `ViewTree` carrying the
    /// old presentation, its editor store, a wake on replies and the route
    /// of its events back into the view.
    fn mount(
        &mut self,
        root: crate::render::Tree,
        pictures: Arc<crate::render::PictureBytes>,
        generation: u64,
        key: crate::perf::Key,
        adopt: Option<Adopted>,
        cx: &mut Context<Self>,
    ) {
        let Some(adopted) = adopt else {
            return;
        };
        let Adopted {
            alive,
            mut changes,
            owed,
            code,
            held,
            unsealing,
            press,
        } = adopted;
        // a first view here, or a new deployment's: its minimum may be
        // new, so the desk fits its windows to it
        cx.emit(crate::runtime::Turn(vec![Intent::Seated]));
        if crate::perf::on() {
            crate::perf::mark(intern(&format!("first_seated.{}", self.program())));
        }
        self.generation = generation;
        self.alive = Some(alive.clone());
        self._replies = Some(cx.spawn(async move |this, cx| {
            while changes.changed().await.is_ok() {
                if this.update(cx, |this, cx| this.turn(cx)).is_err() {
                    break;
                }
            }
        }));
        let presentation = match &self.tree {
            Some(tree) => tree.update(cx, |tree, _| tree.take_presentation()),
            None => Default::default(),
        };
        let chain = lock(&self.network.connection).chain.clone();
        let tree = cx.new(|_| {
            let tree = crate::render::ViewTree::new(root)
                .with_presentation(presentation)
                .with_perf_key(key)
                .with_live(crate::runtime::HostLive::new(self.program(), &self.network))
                .with_devices(
                    crate::runtime::devices::Asker::new(&chain, self.program(), self.instance),
                    press,
                )
                .with_reader(crate::runtime::pictures::PictureReader::on(
                    &self.network,
                    self.program(),
                    unsealing,
                ))
                .with_code(crate::runtime::code::CodeReader::on(&self.network, code))
                .with_keys_grant(self.keys_free)
                .with_web_profile(&self.network, self.program());
            #[cfg(feature = "av")]
            let tree = tree.with_holder(held.holder());
            #[cfg(not(feature = "av"))]
            let _ = held;
            tree
        });
        let web_in_sight = self.web_in_sight();
        let text_size = self.placed.text_size;
        let placed = self.placed;
        let (row_ends, bar) = (self.row_ends.clone(), self.bar);
        let spotlight_rows = self.spotlight_rows.clone();
        let flows = self.flows();
        let wait = self.wait_until_it_has_come();
        tree.update(cx, |tree, cx| {
            tree.set_wait(wait);
            tree.set_pictures(pictures);
            tree.set_row_ends(row_ends, cx);
            tree.set_bar(bar, cx);
            tree.set_spotlight_rows(spotlight_rows, cx);
            tree.set_web_in_sight(web_in_sight, cx);
            tree.set_text_size(text_size, cx);
            tree.set_over_window(placed.over_window, cx);
            tree.set_over_all(placed.stays_over_all(), cx);
            tree.set_flows(flows);
            tree.set_screen_past(placed.screen_past, cx);
            tree.set_home_bar(placed.home_bar, cx);
        });
        let seat = self.mounted.clone();
        let (drops, alive_drops) = (seat.clone(), alive.clone());
        self._tree_drops = Some(cx.subscribe(
            &tree,
            move |_, _, dropped: &crate::render::Dropped, cx| {
                let mut locked = lock(&drops);
                let Slot::Ready(view) = &mut locked.slot else {
                    return;
                };
                if view.seated_generation() == generation && Arc::ptr_eq(&alive_drops, &view.alive)
                {
                    let unopened = picker::dropped(view, dropped.handler, dropped.paths.clone());
                    cx.spawn(async move |this, cx| {
                        let Ok(why) = unopened.await else {
                            return;
                        };
                        let said = crate::runtime::Turn(vec![Intent::Failed(why)]);
                        let _ = this.update(cx, |_, cx| cx.emit(said));
                    })
                    .detach();
                }
            },
        ));
        self._tree_events = Some(
            cx.subscribe(&tree, move |this, _, event: &wire::Event, cx| {
                let mut locked = lock(&seat);
                let Slot::Ready(view) = &mut locked.slot else {
                    return;
                };
                let current =
                    view.seated_generation() == generation && Arc::ptr_eq(&alive, &view.alive);
                if current {
                    crate::send_trace::input(view.perf_key(), this.revision, event);
                    let zoom = crate::session::text_scale(this.placed.text_size, cx);
                    view.pending
                        .push(crate::render::zoom::in_view_pixels(event.clone(), zoom));
                    locked.hears_an_act();
                }
                drop(locked);
                match event {
                    wire::Event::Text { .. } => this.turn_once_written(cx),
                    _ => this.turn(cx),
                }
                if matches!(event, wire::Event::Message(_) | wire::Event::Click { .. }) {
                    this.says_a_press_is_unheard(cx);
                    this.ends_a_view_that_runs_on(cx);
                }
            }),
        );
        self._tree_input_taken = Some(cx.subscribe(
            &tree,
            |this, _, crate::render::InputTaken(hold): &crate::render::InputTaken, cx| {
                this.keep_keys_waiting(hold.clone(), cx)
            },
        ));
        self._tree_measured = Some(
            cx.subscribe(&tree, |this, _, _: &crate::render::MeasuredFirst, _| {
                this.keys_wait.wait_for_the_measure()
            }),
        );
        self._tree_drawn = Some(
            cx.subscribe(&tree, |this, _, _: &crate::render::Drawn, cx| {
                this.tell_the_view_it_was_drawn();
                this.was_drawn(cx);
                if this.owed {
                    this.turn(cx);
                }
            }),
        );
        self._tree_opened = Some(cx.subscribe(
            &tree,
            |_, _, opened: &crate::render::web::Opened, cx| {
                let opens = opened.held.opens(opened.link.clone());
                cx.emit(crate::runtime::Turn(vec![opens]))
            },
        ));
        self._tree_framed = Some(
            cx.subscribe(&tree, |this, _, placed: &crate::render::FramePlaced, cx| {
                this.frame_placed(placed, cx)
            }),
        );
        self._tree_revealed = Some(cx.subscribe(
            &tree,
            |this, _, reveal: &crate::runtime::Reveal, cx| {
                if this.flows() {
                    cx.emit(crate::runtime::Turn(vec![Intent::Reveal(*reveal)]));
                }
            },
        ));
        self._tree_devices = Some(
            cx.subscribe(&tree, |this, _, _: &crate::render::av::DeviceMoved, cx| {
                this.tells_what_goes_on(cx)
            }),
        );
        let shown = self.frames.shown(&self.nesting);
        tree.update(cx, |tree, cx| tree.set_frames(shown, cx));
        // the tree replaced closes its devices before the new one's open
        if let Some(old) = &self.tree {
            old.update(cx, |old, cx| old.release_media(cx));
        }
        tree.update(cx, |tree, cx| tree.run_undrawn(cx));
        self.tree = Some(tree);
        if owed {
            // an answer that landed before the subscription still needs delivery
            self.wake(cx);
        }
    }

    /// A timer for the view's next `clock.ticks`, re-armed when it moves.
    fn arm_clock(&mut self, next: Option<Instant>, cx: &mut Context<Self>) {
        if self.clock.as_ref().map(|(due, _)| *due) == next {
            return;
        }
        self.clock = next.map(|due| {
            let timer = cx
                .background_executor()
                .timer(due.saturating_duration_since(Instant::now()));
            let task = cx.spawn(async move |this, cx| {
                timer.await;
                let _ = this.update(cx, |this, cx| {
                    this.clock = None;
                    this.turn(cx);
                });
            });
            (due, task)
        });
    }

    fn has_seated(&self, view: &View, generation: u64) -> bool {
        let is_the_one_mounted =
            (self.alive.as_ref()).is_some_and(|alive| Arc::ptr_eq(alive, &view.alive));
        is_the_one_mounted && view.seated_generation() == generation
    }

    /// Runs the commands that need nothing of the draw to come, up to the first that does. Answers how
    /// many they were.
    fn run_commands_before_the_draw(&self, generation: u64, cx: &mut Context<Self>) -> usize {
        let (Some(window), Some(tree)) = (self.window, &self.tree) else {
            return 0;
        };
        let mut locked = lock(&self.mounted);
        let Slot::Ready(view) = &mut locked.slot else {
            return 0;
        };
        if !self.has_seated(view, generation) {
            return 0;
        }
        let drawn = tree.read(cx);
        let ready = (view.widget_commands.iter())
            .take_while(|(_, command)| drawn.is_done_before_the_draw(command))
            .count();
        if ready == 0 {
            return 0;
        }
        let done = window.update(cx, |_, window, cx| {
            let may_move_the_keys = self.may_move_the_keys(window, cx);
            view.execute_first_widget_commands(ready, |command| {
                lets_move_the_keys(&command, may_move_the_keys)?;
                tree.update(cx, |tree, cx| {
                    if let Some(target) = View::command_target(&command) {
                        tree.mount_before_the_draw(target, window, cx);
                    }
                    tree.open_before_the_draw(&command, window, cx);
                    tree.execute_widget_command(command, window, cx)
                })
            });
        });
        done.map_or(0, |()| ready)
    }

    /// Asked as commands run, not as they were asked: those the view held back answer to the desk as
    /// it is now. Asked once for all that run together, since the first may give the keys to what is
    /// drawn only after them.
    fn may_move_the_keys(&self, window: &gpui_kit::Window, cx: &App) -> bool {
        match &self.keys_home {
            Some(home) => home.may_move_the_keys(window, cx),
            None => self.keys_free,
        }
    }

    fn run_widget_commands(
        &self,
        generation: u64,
        answered: Vec<gpui_kit::KeyboardHold>,
        cx: &mut Context<Self>,
    ) {
        let Some(window) = self.window else {
            return;
        };
        let this = cx.weak_entity();
        let seat = self.mounted.clone();
        let _ = window.update(cx, |_, window, _| {
            window.on_next_frame(move |window, _| {
                window.on_next_frame(move |window, cx| {
                    let _answered = answered;
                    let _ = this.update(cx, |this, cx| {
                        let mut locked = lock(&seat);
                        let Slot::Ready(view) = &mut locked.slot else {
                            return;
                        };
                        // the VIEW has to be the one that asked: a
                        // replacement or a reseat takes its queue with it.
                        // The FRAME does not: each command is judged
                        // against the tree standing now.
                        if !this.has_seated(view, generation) {
                            return;
                        }
                        let Some(tree) = &this.tree else {
                            return;
                        };
                        let may_move_the_keys = this.may_move_the_keys(window, cx);
                        view.execute_widget_commands(|command| {
                            lets_move_the_keys(&command, may_move_the_keys)?;
                            tree.update(cx, |tree, cx| {
                                tree.execute_widget_command(command, window, cx)
                            })
                        });
                        drop(locked);
                        // the window is borrowed here: the turn that carries
                        // the answers back is deferred, never nested
                        this.wake(cx);
                    });
                });
            });
        });
    }
}

fn lets_move_the_keys(command: &wire::WidgetCommand, may: bool) -> Result<(), String> {
    match View::moves_keys(command) && !may {
        true => Err("view is not focused".into()),
        false => Ok(()),
    }
}

impl Drop for Seat {
    fn drop(&mut self) {
        self.gives_its_view_back();
        // what its view never read goes with it: no seat takes its key again
        crate::runtime::seat_gone(&self.network, self.program(), self.instance);
        // the program's row is read off the seat put back, or another
        rail_moved();
    }
}
