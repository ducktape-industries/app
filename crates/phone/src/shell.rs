//! The phone's one window: the host started once per process ([`launch`]),
//! the window opened over it ([`open_window`]), what the host hands on
//! acted on (Back, memory pressure, the consent queue, a link, a notice the
//! OS showed), and in the gate build the AX door.
//!
//! The window draws the join ([`join`]) until the phone is on a network
//! with an account, then the [`stack`]: a tab root (Home,
//! Notifications, Account) under the tab bar, or the program on top, its
//! view seated full screen with the shell's back and menu in its title row
//! ([`running`]); the shell's own pages over either (a program's page, its
//! capabilities, from the menu's About; a network's, from Settings); a sheet
//! over all (the program's menu, the Account tab's Add a device and Add a
//! network, the consent sheet). Each program
//! opened keeps one seat, placed with the safe body and in front only
//! while it is on top and the window is: a program left stays warm where
//! it was (wasm-mobile SPEC §7.1).
//!
//! It moves as the Expo build's moves (`ducktape_host::motion`): a program
//! (or its page) pushed slides in from the right over the screen it left,
//! which moves left under a dim, and a pop is the reverse; iOS's swipe back
//! (from the left edge, or from anywhere [`swipe`] lets it begin) drags the
//! screen on top off under the finger (where Back stays inside a program,
//! its page, by the view's own tree), and its release carries the
//! finger's speed into the rest of the move; a sheet slides up
//! over a fading scrim and down again, or down under a finger
//! ([`sheet`]), and so does what failed ([`notice`]); what was done and
//! the alert fade. A tab
//! picked in the bar does not move (Expo's tabs do not); a sideways swipe
//! at a tab root pages the tabs under the finger, the tab beside sliding
//! in with it, and its release goes on as a pop's does. Nothing moves
//! while nothing changes: a frame is asked for only while something is
//! under way.

mod about;
mod account;
pub(crate) mod app_icon;
mod approve;
mod covers;
mod debug;
mod direct;
mod drawn;
mod ended;
mod field;
mod foot;
mod going_on;
mod group;
mod home;
mod join;
mod leads_in;
mod lock;
mod look;
mod network;
mod networks;
mod notice;
mod notifications;
mod row;
mod running;
#[cfg_attr(target_arch = "wasm32", path = "shell/scan/web.rs")]
mod scan;
mod share_log;
mod sheet;
mod slot;
#[cfg(not(target_arch = "wasm32"))]
mod spent;
pub mod stack;
mod steady;
mod strip;
pub mod swipe;

use ducktape_host::a11y::{self, Control as _};
use ducktape_host::backend::Appearance;
use ducktape_host::backend::app_log::Launches;
use ducktape_host::contract::{Boot, Here, KeyStorage, OsServices, Signal};
use ducktape_host::haptics::{self, Pressed as _};
use ducktape_host::history::{Arrival, Steps};
use ducktape_host::intro::{Intro, Step};
use ducktape_host::kept::Keeper;
use ducktape_host::locale::{InEach, Languages, Phrase, Tongue, Words};
use ducktape_host::motion::{self, Shown, Slide, Tween};
use ducktape_host::render::{Landing, MarkStands, OpeningMark, RowEnds, Uncovers, ViewTree};
use ducktape_host::runtime::notify::{self, Entry, Opened as Banner, Permission};
use ducktape_host::runtime::{
    self, Back, ItemAsked, Placed, ProgramList, Ships, Until, consent, create,
};
use ducktape_host::session::{
    Adding, CardNames, Derived, Elsewhere, Known, KnownNetwork, Opening, Place, Seats, SeatsEvent,
    Session, SessionEvent, Shared, Standing, slot_feed,
};
use ducktape_host::soft_keyboard;
use ducktape_host::text_input::TextInput;
use futures::StreamExt as _;
use gpui_kit::BorrowAppContext as _;
use gpui_kit::base::input::InputMode;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AnyWindowHandle, App, AppContext as _, AsyncApp, Context, Entity, Focusable as _,
    FontWeight, Global, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, WeakEntity, Window,
    WindowOptions, div, px,
};
use look::Spoken as _;
use sheet::Sheet;
use stack::{Popped, Stack, Tab};
use std::cell::Cell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::Arc;
use view_wire::methods::{FrameLayout, Haptic, LinkPlace, Navigation, OverAll, SlotItem};

/// The door's name for the phone's one window: its ids read
/// `phone:home/<program>`.
pub const WINDOW: &str = "phone";

/// The port the door listens on while Debug mode is on: a phone launch
/// takes no environment, so it is compiled in (wasm-mobile SPEC §11.1).
/// 127.0.0.1 only; a walk reaches it through `adb forward` or the
/// simulator's shared loopback.
pub const DOOR_PORT: u16 = 7777;

/// What the shell keeps for the process: the host's entities, the stack,
/// the window on screen, and the links the OS handed over before there was
/// one.
struct Phone {
    shared: Shared,
    stack: Entity<Stack>,
    window: Option<(AnyWindowHandle, WeakEntity<Root>)>,
    waiting: Vec<String>,
    /// The OS's notices waiting for their chain's log ([`os_notice`]).
    notices: Vec<crate::os::OsNotice>,
    /// The device pushes come to, enrolled with each listed network for as
    /// long as the app runs.
    device: Arc<dyn push::Device>,
    registrar: Entity<push::Registrar>,
}

impl Global for Phone {}

/// Starts the host on `os`, once per process: the app's faces and theme,
/// the host's stores and entities over the wasmtime runner, a connect to
/// the node this phone used last, and the loops that hand the shell what
/// the host and the OS send.
#[cfg(not(target_arch = "wasm32"))]
pub fn launch(os: Arc<dyn OsServices>, cx: &mut App) {
    // first, as the desktop's `main` has it: `DUCKTAPE_PERF=1` in the
    // launch's environment turns the counters on (iOS:
    // `SIMCTL_CHILD_DUCKTAPE_PERF=1 xcrun simctl launch`), and
    // the sampler reads the OS facts, so they are installed first (the instance `start` installs again)
    ducktape_host::perf::start();
    gpui_kit::init(cx);
    let faces = ducktape_host::fonts::BUNDLED_FACES
        .iter()
        .copied()
        .map(std::borrow::Cow::Borrowed)
        .collect();
    if let Err(error) = cx.text_system().add_fonts(faces) {
        tracing::error!(target: "ducktape::phone", %error, "the bundled faces could not be registered");
    }
    ducktape_host::theme::configure_native_theme(cx);
    let runner = crate::os::runner(os.dirs());
    let device = Arc::new(crate::device::Handset);
    started(
        os,
        runner,
        device,
        Session::boot_target(),
        crate::os::this_run(),
        cx,
    );
    spent::keep(cx);
}

/// The host started on `os` and `runner`, the phone's stack over it, the
/// registrar of `device`, and the loops that hand the shell what the host
/// and the OS send; connected to `connect` when there is one. Answers the
/// host's entities and what feeds it.
pub fn started(
    os: Arc<dyn OsServices>,
    runner: Arc<dyn ducktape_host::contract::ViewRunner>,
    device: Arc<dyn push::Device>,
    connect: Option<String>,
    run: ducktape_host::crash::Run,
    cx: &mut App,
) -> (
    ducktape_host::session::Shared,
    ducktape_host::contract::Inbound,
) {
    covers::bind(cx);
    let boot = Boot {
        os,
        runner,
        open: banner_opened,
        run,
    };
    let (host, inbound) = ducktape_host::start::start(boot, cx);
    crate::os::install_inbound(inbound.clone());
    let shared = host.shared;
    let (signals, mut asks) = (host.signals, host.consent);
    begin(&shared, device, Keeper::load("phone.json"), connect, cx);
    cx.spawn(async move |cx: &mut AsyncApp| {
        while let Ok(signal) = signals.recv().await {
            cx.update(|cx| handed_on(signal, cx));
        }
    })
    .detach();
    cx.spawn(async move |cx: &mut AsyncApp| {
        while asks.next().await.is_some() {
            cx.update(|cx| match root(cx) {
                Some(root) => root.update(cx, |root, cx| root.consent_moved(cx)),
                // nowhere to ask: nothing is signed
                None => consent::let_go(),
            });
        }
    })
    .detach();
    let links = crate::os::links_to_open();
    cx.spawn(async move |cx: &mut AsyncApp| {
        while let Ok(link) = links.recv().await {
            cx.update(|cx| linked(link, cx));
        }
    })
    .detach();
    let sentences = crate::os::sentences();
    cx.spawn(async move |cx: &mut AsyncApp| {
        while let Ok(said) = sentences.recv().await {
            cx.update(|cx| {
                let toast = cx.global::<Phone>().shared.toast.clone();
                toast.update(cx, |toast, cx| toast.failed(said, cx));
            });
        }
    })
    .detach();
    let notices = crate::os::os_notices();
    cx.spawn(async move |cx: &mut AsyncApp| {
        while let Ok(notice) = notices.recv().await {
            cx.update(|cx| os_notice(notice, cx));
        }
    })
    .detach();
    (shared, inbound)
}

/// The phone over the host's entities. It connects once all that hears the session does: a network this device reached
/// before is connected, and told, as it is asked for.
fn begin(
    shared: &Shared,
    device: Arc<dyn push::Device>,
    keeper: Keeper<stack::Kept>,
    connect: Option<String>,
    cx: &mut App,
) {
    let stack = cx.new(|_| Stack::default());
    let registrar = push::Registrar::start(shared.clone(), device.clone(), cx);
    log_on_connect(shared, cx);
    seats_follow(shared, &stack, cx);
    keep_stack(shared, &stack, keeper, cx);
    hear_moves(shared, cx);
    cx.set_global(Phone {
        shared: shared.clone(),
        stack,
        window: None,
        waiting: Vec::new(),
        notices: Vec::new(),
        device,
        registrar,
    });
    if let Some(target) = connect {
        let session = &shared.session;
        session.update(cx, |session, cx| session.connect(target, cx));
    }
}

/// A program's notice the OS showed, as its network's push carried it: into
/// the Notifications tab once its chain is the one in hand (another
/// chain's log is not open, and taking a chain up opens its log over
/// whatever the centre held), waiting here until then. One that came while
/// the app was in front on its chain goes: this phone runs its program's
/// notifier then, and that run decides whether it is a notice here (it
/// says nothing of what is on screen, which a push cannot know).
/// The OS's list is handed over again at every return to the front: one
/// already waiting waits once.
fn os_notice(notice: crate::os::OsNotice, cx: &mut App) {
    let session = cx.global::<Phone>().shared.session.read(cx).get();
    if notice.front && session.connected && session.chain == notice.notice.chain {
        return;
    }
    let waiting = &mut cx.global_mut::<Phone>().notices;
    if !waiting.contains(&notice) {
        waiting.push(notice);
    }
    log_os_notices(cx);
}

/// A chain taken up opens its log: the OS's notices waiting for it go in.
/// The chain in hand is published for the OS's own threads
/// ([`crate::os::hold_chain`]) now and on each move of the session, while
/// `shared` is the network in hand.
fn log_on_connect(shared: &Shared, cx: &mut App) {
    hold_chain(&shared.session, cx);
    speak_as_worded_on(&shared.session, &shared.known, cx);
    let known = shared.known.clone();
    cx.observe(&shared.session, move |session, cx| {
        if cx.global::<Phone>().shared.session == session {
            hold_chain(&session, cx);
            speak_as_worded_on(&session, &known, cx);
            log_os_notices(cx);
        }
    })
    .detach();
}

/// The chain `session` is connected to, or none, published.
fn hold_chain(session: &Entity<Session>, cx: &App) {
    let session = session.read(cx).get();
    crate::os::hold_chain(match session.connected {
        true => &session.chain,
        false => "",
    });
}

fn speak_as_worded_on(session: &Entity<Session>, known: &Entity<Known>, cx: &mut App) {
    let network = known.read(cx).get().network_of(session.read(cx).get());
    known.update(cx, |known, cx| known.stands_in_front(network, cx));
}

/// The stack as `phone.json` keeps it for each network.
struct KeptStack {
    keeper: Keeper<stack::Kept>,
    keeping: Keeping,
}

/// Which network's stack is kept now.
enum Keeping {
    /// No network landed yet in this launch: the first brings its kept stack back.
    Launch,
    /// The stack is kept for this chain.
    Chain(String),
    /// The network was left: nothing is kept until another lands, on its home.
    Left,
}

impl Global for KeptStack {}

fn keep_stack(shared: &Shared, stack: &Entity<Stack>, keeper: Keeper<stack::Kept>, cx: &mut App) {
    cx.set_global(KeptStack {
        keeper,
        keeping: Keeping::Launch,
    });
    hear_stack(shared, stack, cx);
    cx.observe(stack, |stack, cx| keep(&stack, cx)).detach();
}

/// A network's seats go as the stack closes their programs, by whatever closed them.
fn seats_follow(shared: &Shared, stack: &Entity<Stack>, cx: &mut App) {
    let seats = shared.seats.downgrade();
    cx.observe(stack, move |stack, cx| {
        if let Some(seats) = seats.upgrade() {
            let_go_closed(&stack, &seats, cx);
        }
    })
    .detach();
}

fn hear_stack(shared: &Shared, stack: &Entity<Stack>, cx: &mut App) {
    let taking = stack.clone();
    cx.subscribe(
        &shared.session,
        move |session, event: &SessionEvent, cx| match event {
            SessionEvent::Connected { .. } => take_up(&session, &taking, cx),
            SessionEvent::LeftNetwork => leave(cx),
            SessionEvent::Reaching | SessionEvent::NotReached { .. } | SessionEvent::Failed(_) => {}
        },
    )
    .detach();
}

/// The phone holds one network: a node of another chain answering moves it
/// to a network of that chain, what held the one before takes it up, and
/// the one before is left ([`ducktape_host::session::Net::leave`]): its
/// programs post nothing here any more, and its pushes say what is new.
fn hear_moves(shared: &Shared, cx: &mut App) {
    cx.subscribe(&shared.session, |_, there: &Elsewhere, cx| {
        let there = there.clone();
        cx.defer(move |cx| move_to(there, cx));
    })
    .detach();
}

fn move_to(there: Elsewhere, cx: &mut App) {
    leave(cx);
    let phone = cx.global::<Phone>();
    let (common, device) = (phone.shared.common.clone(), phone.device.clone());
    let (stack, window) = (phone.stack.clone(), phone.window.clone());
    let net = ducktape_host::session::Net::new(&common, ducktape_host::runtime::Network::new(), cx);
    let shared = Shared::of(&common, &net);
    let registrar = push::Registrar::start(shared.clone(), device, cx);
    log_on_connect(&shared, cx);
    seats_follow(&shared, &stack, cx);
    hear_stack(&shared, &stack, cx);
    hear_moves(&shared, cx);
    let phone = cx.global_mut::<Phone>();
    let left = std::mem::replace(&mut phone.shared, shared.clone()).net;
    phone.registrar = registrar;
    if let Some((handle, root)) = window.and_then(|(handle, root)| Some((handle, root.upgrade()?)))
    {
        let moved = handle.update(cx, |_, window, cx| {
            root.update(cx, |root, cx| root.move_over(shared, window, cx));
        });
        if let Err(error) = moved {
            tracing::warn!(target: "ducktape::phone", %error, "the window did not take up the network it moved to");
        }
    }
    left.leave(cx);
    net.session.update(cx, |session, cx| match there.answered {
        Some((source, status)) => session.connect_answered_by(there.origin, source, status, cx),
        None => session.connect(there.origin, cx),
    });
}

fn leave(cx: &mut App) {
    cx.global_mut::<KeptStack>().keeping = Keeping::Left;
}

fn take_up(session: &Entity<Session>, stack: &Entity<Stack>, cx: &mut App) {
    let chain = session.read(cx).get().chain.clone();
    let kept = cx.global::<KeptStack>();
    let tab = ducktape_host::contract::os().tab_history();
    let is_loaded_again = tab.is_some_and(|tab| tab.is_loaded_again());
    let launching = match &kept.keeping {
        Keeping::Chain(kept_for) if *kept_for == chain => return,
        Keeping::Launch => true,
        Keeping::Chain(_) | Keeping::Left => false,
    };
    let record = (kept.keeper.of(&chain).cloned()).map(|record| stack::Kept {
        visits: record.visits.filter(|_| is_loaded_again),
        ..record
    });
    cx.global_mut::<KeptStack>().keeping = Keeping::Chain(chain);
    let nothing_open = stack.read(cx).open().is_empty();
    let brings_back_the_launch = launching && nothing_open;
    match record.filter(|_| brings_back_the_launch) {
        Some(record) => bring_back(stack, &record, cx),
        None => keep(stack, cx),
    }
}

fn bring_back(stack: &Entity<Stack>, record: &stack::Kept, cx: &mut App) {
    let routes = stack.update(cx, |stack, cx| {
        let routes = stack.take_up(record);
        cx.notify();
        routes
    });
    let network = cx.global::<Phone>().shared.net.network.clone();
    for (program, instance, route) in routes {
        ducktape_host::runtime::route_to(&network, program, instance, route);
    }
    wake_main(stack, &network, cx);
}

fn wake_main(stack: &Entity<Stack>, network: &runtime::Network, cx: &mut App) {
    if let Some((program, instance, place)) = stack.update(cx, |stack, _| stack.main_wakes()) {
        runtime::route_to(network, program, instance, place);
    }
}

fn keep(stack: &Entity<Stack>, cx: &mut App) {
    let Keeping::Chain(chain) = &cx.global::<KeptStack>().keeping else {
        return;
    };
    let chain = chain.clone();
    let in_a_tab = ducktape_host::contract::os().tab_history().is_some();
    let stack = stack.read(cx);
    let record = stack::Kept {
        visits: in_a_tab.then(|| stack.visits()),
        ..stack.kept()
    };
    cx.update_global::<KeptStack, _>(|kept, _| kept.keeper.keep(&chain, record));
}

/// The OS's notices waiting for the chain in hand, logged.
fn log_os_notices(cx: &mut App) {
    let phone = cx.global::<Phone>();
    let session = phone.shared.session.read(cx).get();
    if !session.connected || phone.notices.is_empty() {
        return;
    }
    let chain = session.chain.clone();
    let notifications = phone.shared.notifications.clone();
    let waiting = std::mem::take(&mut cx.global_mut::<Phone>().notices);
    let (here, elsewhere) = waiting
        .into_iter()
        .partition::<Vec<_>, _>(|notice| notice.notice.chain == chain);
    cx.global_mut::<Phone>().notices = elsewhere;
    notifications.update(cx, |notifications, cx| {
        for notice in here {
            notifications.carried(&notice.notice, notice.at, notice.opened, cx);
        }
    });
}

/// What a banner's click names, from the host's notification centre: a
/// link opens as any other; the phone's app store updates the app, so
/// there is no Updates page.
fn banner_opened(opened: Banner, _activation: Option<String>) {
    match opened {
        Banner::Link { link, .. } => crate::os::link(link),
        Banner::Updates
        | Banner::RecoveryKey { .. }
        | Banner::NodeKey { .. }
        | Banner::WhetherNoticesShow => {}
    }
}

/// The window's root, while the window is open.
fn root(cx: &App) -> Option<Entity<Root>> {
    cx.try_global::<Phone>()?.window.as_ref()?.1.upgrade()
}

/// A link the OS handed over: to the window, or kept for the one to come.
fn linked(link: String, cx: &mut App) {
    match root(cx) {
        Some(root) => root.update(cx, |root, cx| root.take_link(link, cx)),
        None => cx.global_mut::<Phone>().waiting.push(link),
    }
}

/// Opens the phone's window over the host [`launch`] started, on the
/// network it is on as the platform makes it.
pub fn open_window(cx: &mut App) {
    if cx.try_global::<Phone>().is_none() {
        tracing::error!(target: "ducktape::phone", "a window was asked for before the host started");
        return;
    }
    let opening = gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
        let phone = cx.global::<Phone>();
        let (shared, stack) = (phone.shared.clone(), phone.stack.clone());
        let root = cx.new(|cx| Root::new(shared, stack, window, cx).with_the_mark());
        let (handle, shown) = (window.window_handle(), root.clone());
        cx.defer(move |cx| opened(handle, &shown, cx));
        root
    });
    cx.spawn(async move |_| {
        if let Err(error) = opening.await {
            tracing::error!(target: "ducktape::phone", %error, "the phone's window did not open");
        }
    })
    .detach();
}

/// The window stands: it takes the links that waited for it.
fn opened(handle: AnyWindowHandle, root: &Entity<Root>, cx: &mut App) {
    let phone = cx.global_mut::<Phone>();
    phone.window = Some((handle, root.downgrade()));
    let waiting = std::mem::take(&mut phone.waiting);
    for link in waiting {
        root.update(cx, |root, cx| root.take_link(link, cx));
    }
    root.update(cx, |root, cx| root.consent_moved(cx));
    #[cfg(not(target_arch = "wasm32"))]
    follow_door(cx);
}

/// What the host hands on rather than consumes: Back walks the window, and
/// so does what the person did in the browser tab's own list;
/// memory pressure lets go of every program not on the stack (SPEC §7.5).
fn handed_on(signal: Signal, cx: &mut App) {
    match signal {
        Signal::MemoryWarning => {
            let phone = cx.global::<Phone>();
            let (stack, seats) = (phone.stack.clone(), phone.shared.seats.clone());
            moves_the_stack(&stack, &seats, cx, Stack::trim);
        }
        Signal::Back => {
            if let Some(root) = root(cx) {
                root.update(cx, |root, cx| root.back(cx));
            }
        }
        Signal::Walked { by, drawn } => {
            if let Some(root) = root(cx) {
                root.update(cx, |root, cx| root.walked(by, drawn, cx));
            }
        }
        Signal::Swipe { x, speed } => {
            if let Some(root) = root(cx) {
                root.update(cx, |root, cx| root.drag(x, speed, cx));
            }
        }
        // through the window: a swipe landing off Home blurs its filter
        Signal::SwipeLetGo => {
            let window = cx
                .try_global::<Phone>()
                .and_then(|phone| phone.window.clone());
            if let Some((handle, root)) = window
                && let Some(root) = root.upgrade()
            {
                // the window is gone only as the app quits: nothing to let go
                handle
                    .update(cx, |_, window, cx| {
                        root.update(cx, |root, cx| root.let_go(window, cx))
                    })
                    .ok();
            }
        }
        Signal::SwipeCancelled => {
            if let Some(root) = root(cx) {
                root.update(cx, |root, cx| root.drag_cancelled(cx));
            }
        }
        Signal::Pinch { x, y, delta, phase } => {
            let window = (cx.try_global::<Phone>())
                .and_then(|phone| phone.window.as_ref().map(|(handle, _)| *handle));
            if let Some(window) = window {
                let pinch = gpui_kit::PlatformInput::Pinch(gpui_kit::PinchEvent {
                    position: gpui_kit::point(px(x), px(y)),
                    delta,
                    phase,
                    ..Default::default()
                });
                window
                    .update(cx, |_, window, cx| window.dispatch_event(pinch, cx))
                    .ok();
            }
        }
        Signal::Lifecycle(phase) => {
            let session = cx.global::<Phone>().shared.session.clone();
            session.update(cx, |session, cx| session.lifecycle(phase, cx));
        }
        // the host consumes these
        Signal::BannerClick(..) | Signal::Edit(_) => {}
    }
}

fn moves_the_stack<R>(
    stack: &Entity<Stack>,
    seats: &Entity<Seats>,
    cx: &mut App,
    moves: impl FnOnce(&mut Stack) -> R,
) -> R {
    let (mut live, mut goes_on) = (Vec::new(), Vec::new());
    for instance in stack.read(cx).open().iter().map(|opened| opened.instance) {
        let Some(seat) = seats.read(cx).seat(instance) else {
            continue;
        };
        let seat = seat.read(cx);
        if seat.is_itself_in_a_live_room(cx) {
            live.push(instance);
        }
        if seat.goes_on().is_some() {
            goes_on.push(instance);
        }
    }
    stack.update(cx, |stack, cx| {
        stack.told_who_is_in_a_live_room(live);
        stack.told_what_goes_on(goes_on);
        cx.notify();
        moves(stack)
    })
}

/// Every seat of a program no longer open let go now, drawn or not: memory runs short in the
/// background too, where no draw comes.
fn let_go_closed(stack: &Entity<Stack>, seats: &Entity<Seats>, cx: &mut App) {
    let stack = stack.read(cx);
    let open = stack.open().iter().filter(|opened| opened.seated);
    let kept: Vec<u64> = (open.map(|opened| opened.instance))
        .chain(
            [
                stack.main(),
                stack.notices(),
                stack.over_all(),
                stack.card(),
            ]
            .into_iter()
            .flatten()
            .map(|(_, instance)| instance),
        )
        .collect();
    seats.update(cx, |seats, cx| {
        seats.keep(|instance| kept.contains(&instance), cx)
    });
}

/// `appearance` (the Account tab's Appearance) onto the app's iOS windows,
/// which UIKit's keyboard and alerts follow (`os::interface_style`), and
/// onto the kit theme, which the phone's palette (`look::palette`), every
/// view's theme and the host's own chrome read; under System, the window's
/// own. Called as the window opens, when the
/// choice moves and when the system's does.
fn sync_appearance(appearance: Appearance, window: &mut Window, cx: &mut App) {
    crate::os::interface_style(appearance);
    ducktape_host::theme::appear(appearance, Some(window), cx);
}

/// The AX door over the phone's window while Debug mode is on, on
/// [`DOOR_PORT`]; the door file in `Dirs::runtime` for a walk to read its
/// token from. Followed once, however often the window opens.
#[cfg(not(target_arch = "wasm32"))]
fn follow_door(cx: &mut App) {
    static FOLLOWED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if FOLLOWED.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return;
    }
    let prefs = cx.global::<Phone>().shared.prefs.clone();
    ducktape_host::ax::follow(DOOR_PORT, &prefs, serve_door, cx);
}

#[cfg(not(target_arch = "wasm32"))]
fn serve_door(calls: ducktape_host::ax::Calls, cx: &mut App) -> gpui_kit::Task<()> {
    use ducktape_host::ax;
    let seats = cx.global::<Phone>().shared.seats.clone();
    cx.spawn(async move |cx: &mut AsyncApp| {
        let windows = |cx: &App| {
            cx.try_global::<Phone>()
                .and_then(|phone| phone.window.as_ref())
                .map(|(handle, _)| {
                    vec![(
                        WINDOW.to_owned(),
                        ducktape_host::runtime::WindowKey(0),
                        *handle,
                    )]
                })
                .unwrap_or_default()
        };
        // whether every seat's tick has landed: a read parks until then
        let seated = seats.clone();
        let views = move |cx: &App| seated.read(cx).seated(cx);
        let stopped_seats = seats.clone();
        let stopped = move |cx: &App| stopped_seats.read(cx).stopped(cx);
        let working_seats = seats.clone();
        let working = move |cx: &App| working_seats.read(cx).working(cx);
        let settle = move |cx: &mut App| seats.update(cx, |seats, cx| seats.settle(cx));
        let keep = |_: &Window, _: &App| None;
        let chords = |_: &gpui_kit::App| Vec::new();
        let door = ax::Door {
            windows: &windows,
            settle: &settle,
            keep: &keep,
            chords: &chords,
            views: &views,
            reach: &ducktape_host::platform::reach,
            stopped: &stopped,
            working: &working,
        };
        ax::serve(calls, door, cx).await;
    })
}

/// What the stack shows full screen: a tab root, the program on top,
/// the shell's own page pushed over them (a program's, a group's, a
/// network's by its `network::key`), or how the network in use ended,
/// in place of what is its own (`ended.rs`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Page {
    Root(Tab),
    Program(&'static str, u64),
    About(&'static str),
    Group(&'static str),
    Network(&'static str),
    Ended,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Opens {
    /// A link from outside the app: no screen of it was before.
    FromOutside,
    /// The others were followed on the screen now, which Back returns to.
    InItsSeat(u64),
    InANewSeat(u64),
    Card(u64),
    ForALook(u64, u64),
}

impl Opens {
    fn source(self) -> Option<u64> {
        match self {
            Self::FromOutside => None,
            Self::InItsSeat(instance)
            | Self::InANewSeat(instance)
            | Self::Card(instance)
            | Self::ForALook(instance, _) => Some(instance),
        }
    }
}

impl Page {
    /// Its layer's element id: a `::` name, which the AX door's paths leave
    /// out (`ax::tree::element_path`), so the ids inside read as before.
    fn layer(self) -> SharedString {
        match self {
            Page::Root(Tab::Home) => "screen::home".into(),
            Page::Root(Tab::Notifications) => "screen::notifications".into(),
            Page::Root(Tab::Account) => "screen::account".into(),
            Page::Root(Tab::Main) => "screen::main".into(),
            Page::Program(program, instance) => format!(
                "screen::program/{}/{instance}",
                ducktape_host::runtime::slug(program)
            )
            .into(),
            Page::About(program) => {
                format!("screen::about/{}", ducktape_host::runtime::slug(program)).into()
            }
            Page::Group(group) => {
                format!("screen::group/{}", ducktape_host::runtime::slug(group)).into()
            }
            Page::Network(network) => {
                format!("screen::network/{}", ducktape_host::runtime::slug(network)).into()
            }
            Page::Ended => "screen::ended".into(),
        }
    }

    fn is_a_root(self) -> bool {
        matches!(self, Page::Root(_) | Page::Ended)
    }

    fn instance(self) -> Option<u64> {
        match self {
            Page::Program(_, instance) => Some(instance),
            Page::Root(_) | Page::About(_) | Page::Group(_) | Page::Network(_) | Page::Ended => {
                None
            }
        }
    }

    #[cfg(test)]
    fn unseated(self) -> Page {
        match self {
            Page::Program(program, _) => Page::Program(program, 0),
            page => page,
        }
    }
}

/// How a page is drawn while another slides over it or off it. A stop kept past its page (the bar's,
/// the network's name) is the one on screen's alone: two of it in a frame, and the keys are nowhere.
#[derive(Clone, Copy)]
enum Layer {
    OnScreen,
    Going,
}

impl Layer {
    fn stop(self, kept: &gpui_kit::FocusHandle, cx: &App) -> gpui_kit::FocusHandle {
        match self {
            Layer::OnScreen => kept.clone(),
            Layer::Going => cx.focus_handle(),
        }
    }
}

/// The stack moving from the screen it `left`: pushed over it, or popped
/// off it (`pop`), as `slide` moves the two.
#[derive(Clone, Copy, Debug)]
struct Move {
    left: Page,
    pop: bool,
    slide: Slide,
    tween: Tween,
}

/// What a Back from the screen on top moves.
enum BackMoves {
    /// The screen itself, off the one under it.
    Screen,
    /// The page of the view on top, inside it, off the one Back shows there.
    PageInView(Entity<ViewTree>, Uncovers),
}

/// How far a tab's swipe settles once let go: as UIKit's pop, so it keeps
/// the finger's speed (`Curve::thrown`).
const PAGER: motion::Motion = motion::IOS.push;

/// The tab roots moving sideways at a tab root ([`Root::drag`]).
#[derive(Clone, Copy, Debug)]
enum Paging {
    /// Under the finger, as [`Root::swipe`] says, counted from `from`: the
    /// finger's travel (a share of the width, to the right) that holds the
    /// tab on screen where the finger caught it, still settling; 0 from
    /// rest.
    Held { from: f32 },
    /// Let go: the tab on screen settling into place from where the finger
    /// left it (`tween`, its offset to the right as a share of the width,
    /// to 0), `beside` it the tab it came from, or would have gone to.
    Settling { beside: Option<Tab>, tween: Tween },
}

/// What one frame of the window measured and showed, taken in once it is drawn.
#[derive(Clone, Copy)]
struct Frame {
    handle: gpui_kit::AnyWindowHandle,
    active: bool,
    body: (f32, f32),
    past: gpui_kit::Edges<gpui_kit::Pixels>,
    home_bar: gpui_kit::Pixels,
    width: f32,
    page: Option<Page>,
    /// Whether the view that stays over every screen is drawn over this one.
    over_all: bool,
}

/// What opens once a switch to its network lands.
#[derive(Clone)]
enum Lands {
    Link(String),
    RecoveryKey,
}

/// The chain a switch goes to, what it lands on, and the node it reaches.
type Switching = (ducklink::ChainId, Lands, String);

/// What the join is given to open a network by, and what goes on once it is open.
#[derive(Clone)]
struct Brought {
    opens: String,
    then: Option<Switching>,
}

impl Brought {
    fn alone(opens: String) -> Self {
        Self { opens, then: None }
    }
}

/// The window's root: the join, or the stack over the host's entities, the
/// seats of the programs open, and the sheet over them.
pub struct Root {
    shared: Shared,
    window: gpui_kit::AnyWindowHandle,
    join: Entity<join::Join>,
    /// What the first opening shows over the join, with what is heard of it.
    intro: Option<(Entity<Intro>, Subscription)>,
    scan: Option<(gpui_kit::AnyView, Subscription)>,
    stack: Entity<Stack>,
    sheet: Option<Sheet>,
    /// The consent queue's front, shown over any sheet until it is
    /// answered.
    consent: Option<(u64, InEach<consent::Card>)>,
    /// The alert of another network's link over everything but the consent sheet (Expo `Alert`):
    /// its title and its sentence, dismissed by OK, Back or the way to add that network.
    alert: Option<(Phrase, Phrase)>,
    /// The shell's own pages, the top last.
    pages: Vec<Page>,
    /// How many of `pages`, from the first, the stack stands over while a program is on it: those its first link was
    /// followed on, which Back from it returns to. The others are over it, and at a tab's root all of them are.
    beneath: usize,
    /// Those Back popped, the next Forward shows again last.
    pages_ahead: Vec<Page>,
    /// What the browser's tab was last told of the screens each way.
    told: Option<Steps>,
    /// The node a network's page switched to that was not reached, and why.
    unreached: Option<(String, Phrase)>,
    past_the_end_of: Option<String>,
    /// The network last forgotten, for its page to draw as it slides off.
    network_left: Option<KnownNetwork>,
    /// Where this phone's key is kept, as the store said for the keyring
    /// named (Expo reads it once per keyring): its words, or why the store
    /// did not say.
    storage: Option<(String, Result<KeyStorage, Phrase>)>,
    /// The title each seat's view gave its window, by its instance.
    panes: slot::Panes,
    /// What `Seats` was last told: each open program's place, the seats
    /// whose view may move the keys, and the seats nothing covers.
    placed: (BTreeMap<u64, Place>, Vec<u64>, Vec<u64>),
    links_waiting_for_the_views: Vec<(String, Opens)>,
    /// What opens on another listed network, its chain and the node the
    /// switch reaches, until that switch lands or ends another way.
    switching: Option<Switching>,
    /// The appearance last put on the theme (`sync_appearance`).
    appearance: Appearance,
    dark_bars: Option<bool>,
    foot: foot::Foot,
    frame: Option<Frame>,
    /// Debug mode's numbers, read while Settings is on screen.
    readout: debug::Readout,
    home_drawn: home::Drawn,
    drawn: drawn::Drawn,
    _sidebar: Entity<Derived<(String, Option<&'static str>)>>,
    held: ducktape_host::a11y::HeldKeys,
    /// The programs Home's caption counts while they are being prepared.
    run: home::Run,
    /// Home's filter, and whether it is open (its magnifier pressed).
    search: Entity<InputState>,
    search_keys: Entity<TextInput<InputMode>>,
    filtering: bool,
    /// Add a device's code, as typed (`approve::field`), what its sheet shows
    /// while it is up, and what it showed as it went: drawn so while it
    /// slides off (what it found is forgotten at once, and the sheet going
    /// keeps only which it was).
    code: Entity<InputState>,
    code_keys: Entity<TextInput<InputMode>>,
    adding: Option<Entity<Derived<Adding>>>,
    adding_left: Option<Adding>,
    card_names: Option<Entity<Derived<CardNames>>>,
    card_left: Option<(CardNames, Option<Entity<runtime::Seat>>)>,
    view_memory: Entity<InputState>,
    view_memory_keys: Entity<TextInput<InputMode>>,
    view_memory_refused: Option<Phrase>,
    devices_shown: bool,
    app_log: Option<&'static Launches>,
    shares_log: bool,
    home_scroll: gpui_kit::ScrollHandle,
    settings_scroll: gpui_kit::ScrollHandle,
    sheet_scroll: gpui_kit::ScrollHandle,
    text_size_place: steady::Steady,
    /// The stack moving, until its motion ends.
    moving: Option<Move>,
    /// How far in (points) iOS's swipe back has come while it drags the
    /// screen on top off.
    dragged: Option<f32>,
    /// The swipe under way, whoever it drags: how far in its finger is
    /// (points, rightward) and how fast it moves (points per second,
    /// rightward), as last told.
    swipe: Option<(f32, f32)>,
    /// The tabs' swipe, under the finger or settling.
    paging: Option<Paging>,
    network_keys: networks::Keys,
    covers: covers::Covers,
    over_all: covers::OverAll,
    /// The one Tab stop of the tab bar, of a program's notices sheet and of each choice in Settings.
    dock_stop: gpui_kit::FocusHandle,
    notices_stop: gpui_kit::FocusHandle,
    settings_stops: account::Stops,
    drawer: Option<networks::Drawer>,
    /// The view's tree whose page the swipe drags instead, until let go.
    swiped: Option<WeakEntity<ViewTree>>,
    /// The window's width at the last draw: a drag's share of it.
    width: f32,
    /// The sheet, the consent sheet, the alert and the notices as drawn, each
    /// coming and going; and each sheet's panel height, as last laid out.
    drawn_sheet: Option<Shown<Sheet>>,
    drawn_consent: Option<Shown<(u64, InEach<consent::Card>)>>,
    drawn_alert: Option<Shown<(Phrase, Phrase)>>,
    drawn_notice: Option<Shown<Phrase>>,
    drawn_going_on: Option<Shown<Vec<going_on::GoingOn>>>,
    drawn_passing: Option<Shown<Phrase>>,
    sheet_height: Rc<Cell<Option<gpui_kit::Pixels>>>,
    /// A finger dragging the sheet down, until let go.
    sheet_drag: Option<sheet::Drag>,
    consent_height: Rc<Cell<Option<gpui_kit::Pixels>>>,
    controls: RowEnds,
    landing: Landing,
    opening: Option<OpeningMark>,
    /// Draws so far: a test tells a still window from one a timer redraws.
    #[cfg(test)]
    renders: usize,
    _subscriptions: Vec<Subscription>,
}

impl Root {
    fn new(
        shared: Shared,
        stack: Entity<Stack>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search = cx.new(|cx| {
            let named = home::FILTER.said(Tongue::of(cx));
            InputState::new(window, cx).placeholder(named)
        });
        let search_keys = TextInput::new(&search, Default::default(), cx);
        let focus = search.read(cx).focus_handle(cx);
        let sidebar = cx.new(|cx| {
            let (session, chain) = (shared.session.clone(), shared.chain.clone());
            let rail = shared.rail.clone();
            Derived::new(
                move |reads| {
                    let here = reads.read(&session).get().chain.clone();
                    let sidebar = slot_feed::sidebar_of(reads.read(&chain), reads.read(&rail));
                    (here, sidebar)
                },
                cx,
            )
        });
        let mut subscriptions = vec![
            cx.observe(&shared.rail, |root, _, cx| root.rail_moved(cx)),
            cx.observe_global::<Languages>(|root, cx| root.publish_rail(cx)),
            cx.observe(&sidebar, |root, _, cx| root.main_moved(cx)),
            cx.observe(&shared.notifications, |_, notifications, cx| {
                slot_feed::publish_unread(notifications.read(cx))
            }),
            cx.observe(&stack, |root, _, cx| {
                root.notices_moved(cx);
                root.publish_window(cx);
            }),
            cx.observe_window_draws(window, Self::drew),
            cx.observe(&shared.screen, |root, _, cx| root.screen_moved(cx)),
            cx.observe(&shared.account, |root, _, cx| root.read_storage(cx)),
            cx.observe_in(&shared.prefs, window, |root, prefs, window, cx| {
                let appearance = prefs.read(cx).get().appearance;
                if appearance != root.appearance {
                    root.appearance = appearance;
                    root.dark_bars = None;
                    sync_appearance(appearance, window, cx);
                }
            }),
            cx.subscribe_in(
                &shared.seats,
                window,
                |root, _, event: &SeatsEvent, window, cx| root.seats_said(event, window, cx),
            ),
            cx.subscribe(
                &shared.session,
                |root, _, event: &SessionEvent, cx| match event {
                    SessionEvent::LeftNetwork => root.left_network(cx),
                    SessionEvent::Connected { origin } => root.switched(origin, cx),
                    SessionEvent::Reaching => root.reached_anew(cx),
                    SessionEvent::NotReached { origin, said } => {
                        root.switch_failed(origin, said.clone(), cx)
                    }
                    SessionEvent::Failed(_) => {}
                },
            ),
            cx.subscribe_in(&search, window, |_, _, event: &InputEvent, _, cx| {
                if let InputEvent::Change = event {
                    cx.notify();
                }
            }),
            // the keyboard for the filter
            cx.on_focus(&focus, window, |_, window, cx| {
                soft_keyboard::raise(cx.entity_id(), Default::default(), window);
                cx.notify();
            }),
            cx.on_blur(&focus, window, |_, window, cx| {
                soft_keyboard::let_go(cx.entity_id(), window, cx);
                cx.notify();
            }),
            cx.on_focus_lost(window, Self::keys_lost),
            // in front only while the window is
            cx.observe_window_activation(window, |_, window, cx| {
                if window.is_window_active() {
                    ducktape_host::backend::guard::look_again();
                }
                cx.notify()
            }),
            cx.observe_window_appearance(window, |root, window, cx| {
                root.dark_bars = None;
                sync_appearance(root.appearance, window, cx);
                cx.notify();
            }),
        ];
        account::tell_own_pages(cx);
        subscriptions.push(
            cx.observe_global::<ducktape_host::locale::Languages>(|_, cx| {
                account::tell_own_pages(cx)
            }),
        );
        subscriptions.extend(crate::os::follow(window, cx));
        subscriptions.extend(notifications::follow(&stack, cx));
        lock::follow(cx);
        let (code, code_keys, typed) = approve::field(window, cx);
        subscriptions.push(typed);
        let (view_memory, view_memory_keys, typed_memory) =
            account::view_memory_field(&shared, window, cx);
        subscriptions.push(typed_memory);
        let appearance = shared.prefs.read(cx).get().appearance;
        sync_appearance(appearance, window, cx);
        let join = cx.new(|cx| join::Join::new(shared.clone(), window, cx));
        subscriptions
            .push(cx.subscribe(&join, |root, _, _: &join::Stayed, cx| root.close_switch(cx)));
        subscriptions.push(cx.subscribe_in(
            &join,
            window,
            |root, _, _: &join::Scans, window, cx| scan::open(root, window, cx),
        ));
        subscriptions.push(cx.subscribe(&join, |root, _, forgets: &join::Forgets, cx| {
            root.show(Sheet::ForgetNetwork(forgets.0), cx)
        }));
        let intro = Intro::waiting(&shared.prefs, &shared.screen, px(0.), window, cx);
        let intro = intro.map(|intro| {
            let heard = cx.subscribe_in(&intro, window, Self::intro_steps);
            (intro, heard)
        });
        let (over_all, keys_come_and_go) = covers::OverAll::new(window, cx);
        subscriptions.extend(keys_come_and_go);
        let drawn = drawn::Drawn::new(&shared, cx);
        subscriptions.push(drawn.as_networks_change(Self::keep_listed_pages, cx));
        let mut root = Self {
            shared,
            window: window.window_handle(),
            join,
            intro,
            scan: None,
            stack,
            sheet: None,
            consent: None,
            alert: None,
            pages: Vec::new(),
            beneath: 0,
            pages_ahead: Vec::new(),
            told: None,
            unreached: None,
            past_the_end_of: None,
            network_left: None,
            storage: None,
            panes: slot::Panes::default(),
            placed: Default::default(),
            links_waiting_for_the_views: Vec::new(),
            switching: None,
            appearance,
            dark_bars: None,
            foot: Default::default(),
            frame: None,
            readout: debug::Readout::default(),
            home_drawn: home::Drawn::default(),
            drawn,
            _sidebar: sidebar,
            held: Default::default(),
            run: home::Run::default(),
            search,
            search_keys,
            filtering: false,
            code,
            code_keys,
            adding: None,
            adding_left: None,
            card_names: None,
            card_left: None,
            view_memory,
            view_memory_keys,
            view_memory_refused: None,
            devices_shown: false,
            app_log: crate::os::app_log(),
            shares_log: false,
            home_scroll: Default::default(),
            settings_scroll: Default::default(),
            sheet_scroll: Default::default(),
            text_size_place: Default::default(),
            moving: None,
            dragged: None,
            swipe: None,
            paging: None,
            network_keys: networks::Keys::new(cx),
            covers: covers::Covers::new(cx),
            over_all,
            dock_stop: cx.focus_handle().tab_stop(true),
            notices_stop: cx.focus_handle().tab_stop(true),
            settings_stops: account::Stops::new(cx),
            drawer: None,
            swiped: None,
            width: 0.,
            drawn_sheet: None,
            drawn_consent: None,
            drawn_alert: None,
            drawn_notice: None,
            drawn_going_on: None,
            drawn_passing: None,
            sheet_height: Rc::default(),
            sheet_drag: None,
            consent_height: Rc::default(),
            controls: running::controls(cx.weak_entity()),
            landing: Landing::default(),
            opening: None,
            #[cfg(test)]
            renders: 0,
            _subscriptions: subscriptions,
        };
        root.read_storage(cx);
        root.main_moved(cx);
        root.notices_moved(cx);
        root.over_all_moved(cx);
        root
    }

    fn with_the_mark(mut self) -> Self {
        self.opening = Some(OpeningMark::new(self.landing.clone()));
        self
    }

    fn now(cx: &App) -> rt::time::Instant {
        cx.background_executor().now()
    }

    /// Home's filter opened, the keys in its field; or closed, its words
    /// gone and every program back.
    fn filter(&mut self, open: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.filtering = open;
        self.search.update(cx, |field, cx| match open {
            true => field.focus(window, cx),
            false => field.set_value("", window, cx),
        });
        if !open {
            window.blur(cx);
        }
        cx.notify();
    }

    fn moves_the_stack<R>(&self, cx: &mut Context<Self>, moves: impl FnOnce(&mut Stack) -> R) -> R {
        moves_the_stack(&self.stack, &self.shared.seats, cx, moves)
    }

    /// `tab`'s root, still: a tabs' swipe settling is over.
    fn pick(&mut self, tab: Tab, cx: &mut Context<Self>) {
        self.paging = None;
        self.pages_ahead.clear();
        let now = Self::now(cx);
        self.moves_the_stack(cx, |stack| stack.pick(tab, now));
    }

    /// The tab bar turned to `tab` from its top, on it already or not, or to the main view's place
    /// at `route`.
    fn turn(&mut self, tab: Tab, route: Option<&str>, cx: &mut Context<Self>) {
        match route {
            Some(route) => self.pick_place(route, cx),
            None => {
                self.pick(tab, cx);
                self.to_the_top(tab, cx);
            }
        }
    }

    fn to_the_top(&self, tab: Tab, cx: &mut Context<Self>) {
        match tab {
            Tab::Home => self.home_scroll.set_offset(Default::default()),
            Tab::Account => self.settings_scroll.set_offset(Default::default()),
            Tab::Notifications => {
                if let Some((program, instance)) = self.stack.read(cx).notices() {
                    let network = &self.shared.net.network;
                    runtime::route_to(network, program, instance, String::new());
                }
            }
            Tab::Main => {}
        }
        cx.notify();
    }

    fn pick_place(&mut self, route: &str, cx: &mut Context<Self>) {
        self.pick(Tab::Main, cx);
        if let Some((program, instance)) = self.stack.read(cx).main() {
            let network = &self.shared.net.network;
            ducktape_host::runtime::route_to(network, program, instance, route.to_owned());
        }
    }

    /// `program` on top, in its seat, pushed over the screen it was on; the
    /// seat's instance.
    fn open(&mut self, program: &'static str, cx: &mut Context<Self>) -> u64 {
        self.open_as(program, Arrival::Front, cx)
    }

    fn open_as(&mut self, program: &'static str, arrival: Arrival, cx: &mut Context<Self>) -> u64 {
        self.open_in_its_seat(program, None, arrival, cx)
    }

    fn open_at(&mut self, program: &'static str, route: &str, cx: &mut Context<Self>) {
        self.open_in_its_seat(program, Some(route.to_owned()), Arrival::Followed, cx);
    }

    fn open_card(&mut self, program: &'static str, route: Option<String>, cx: &mut Context<Self>) {
        if self.card_blocked() {
            return;
        }
        if self.sheet.is_some() {
            self.close_sheet(cx);
        }
        let instance = self.moves_the_stack(cx, |stack| stack.open_card(program));
        let Some(instance) = instance else {
            self.open_in_its_seat(program, route, Arrival::Followed, cx);
            return;
        };
        if let Some(route) = route {
            runtime::route_to(&self.shared.net.network, program, instance, route);
        }
        self.card_names = Some(drawn::card_names(&self.shared, program, cx));
        self.show(Sheet::Card, cx);
    }

    /// `program` in its one seat at `route`: with none at the place it is woken at, or as it stands.
    /// A program whose view stays over every screen shows a place of its there.
    fn open_in_its_seat(
        &mut self,
        program: &'static str,
        route: Option<String>,
        arrival: Arrival,
        cx: &mut Context<Self>,
    ) -> u64 {
        if let Some(instance) = self.opens_over_all(program, route.as_deref(), cx) {
            self.set_sheet(None, cx);
            return instance;
        }
        let route = route.or_else(|| self.stack.read(cx).waking(program));
        self.open_by(Stack::push_as, program, route, arrival, cx)
    }

    /// `program` pushed over the screen by `push`, and sent to `route`. The main view stands at its own
    /// tab already, the one seat that hears what a main view is told, so the person goes there.
    fn open_by(
        &mut self,
        push: fn(&mut Stack, &'static str, Arrival) -> u64,
        program: &'static str,
        route: Option<String>,
        arrival: Arrival,
        cx: &mut Context<Self>,
    ) -> u64 {
        let main = self.stack.read(cx).main();
        if let Some((_, instance)) = main.filter(|(main, _)| *main == program) {
            self.go_to(Tab::Main, cx);
            if let Some(route) = route {
                ducktape_host::runtime::route_to(
                    &self.shared.net.network,
                    program,
                    instance,
                    route,
                );
            }
            return instance;
        }
        self.set_sheet(None, cx);
        let from = self.page(cx);
        let beneath = match (self.stack.read(cx).top_instance(), arrival) {
            (Some(_), _) => self.beneath,
            (None, Arrival::Followed) => self.pages.len(),
            (None, Arrival::Front | Arrival::Link) => 0,
        };
        self.pages_went(&self.pages, cx);
        self.keep_pages(beneath, cx);
        self.beneath = beneath;
        let arrival = match (&route, arrival) {
            (Some(_), Arrival::Front) => Arrival::Link,
            (_, arrival) => arrival,
        };
        let instance = self.moves_the_stack(cx, |stack| push(stack, program, arrival));
        if let Some(route) = route {
            ducktape_host::runtime::route_to(&self.shared.net.network, program, instance, route);
            self.sent_elsewhere(from, cx);
        }
        self.moved(from, false, cx);
        instance
    }

    /// The seat on the screen now was sent to another place as the person came to it from `from`.
    /// Coming from another screen, that screen's slide is the one movement, and the seat shows
    /// nothing of the place it left until it stands at the other. On its own screen its view moves
    /// by itself.
    fn sent_elsewhere(&self, from: Page, cx: &mut Context<Self>) {
        let comes_from_another_screen = from != self.page(cx);
        if let Some(seat) = (self.seat_on_screen(cx)).filter(|_| comes_from_another_screen) {
            seat.update(cx, |seat, cx| seat.goes_elsewhere(Until::ItStandsThere, cx));
        }
    }

    /// One of the shell's own pages pushed over the screen, the sheet it
    /// came from closed.
    fn push_page(&mut self, page: Page, cx: &mut Context<Self>) {
        self.set_sheet(None, cx);
        let from = self.page(cx);
        self.pages.push(page);
        self.pages_ahead.clear();
        self.stack.update(cx, |stack, _| stack.forget_ahead());
        self.moved(from, false, cx);
        cx.notify();
    }

    /// Only the first `kept` of the shell's pages stay, and none is ahead.
    fn keep_pages(&mut self, kept: usize, cx: &mut Context<Self>) {
        self.pages_ahead.clear();
        let gone = self.pages.split_off(kept.min(self.pages.len()));
        self.beneath = self.beneath.min(kept);
        self.pages_went(&gone, cx);
    }

    /// The shell's pages over the program on top, or over the tab's root with none there.
    fn pages_over(&self, cx: &App) -> &[Page] {
        match self.stack.read(cx).top_instance() {
            Some(_) => &self.pages[self.beneath..],
            None => &self.pages,
        }
    }

    /// The page of what is listed no more leaves the stack, wherever in it it stands: a program's
    /// or a group's with the network's list, a network's with this phone's.
    fn keep_listed_pages(&mut self, cx: &mut Context<Self>) {
        let rows = self.shared.rail.read(cx).rows();
        let listed = |page: &Page| match page {
            Page::About(program) => home::row_of(rows, program).is_some(),
            Page::Group(group) => home::listed(rows)
                .iter()
                .any(|row| row.group_name().as_deref() == Some(*group)),
            Page::Network(network) => self.known_network(network, cx).is_some(),
            Page::Root(_) | Page::Program(..) | Page::Ended => true,
        };
        let ahead = self.pages_ahead.iter().copied().filter(listed).collect();
        let beneath = self.pages.iter().take(self.beneath);
        let beneath = beneath.filter(|page| listed(page)).count();
        let (pages, gone): (Vec<_>, Vec<_>) = self.pages.iter().copied().partition(listed);
        self.pages_ahead = ahead;
        if !gone.is_empty() {
            self.beneath = beneath;
            self.pages = pages;
            self.pages_went(&gone, cx);
            cx.notify();
        }
    }

    /// A network's page gone from the screen, a switch made on it waits no longer.
    fn pages_went(&self, gone: &[Page], cx: &mut Context<Self>) {
        let switches = gone.iter().any(|page| matches!(page, Page::Network(_)));
        if switches {
            (self.shared.session).update(cx, |session, cx| session.waits_for_its_way(false, cx));
        }
    }

    /// The shell's page on top popped.
    fn pop_page(&mut self, cx: &mut Context<Self>) {
        let from = self.page(cx);
        let mut ahead = std::mem::take(&mut self.pages_ahead);
        ahead.extend(self.pages.last());
        self.keep_pages(self.pages.len().saturating_sub(1), cx);
        self.pages_ahead = ahead;
        self.moved(from, true, cx);
        cx.notify();
    }

    /// `program`'s page pushed over the stack.
    fn show_about(&mut self, program: &'static str, cx: &mut Context<Self>) {
        self.push_page(Page::About(program), cx);
    }

    fn show_group(&mut self, group: &'static str, cx: &mut Context<Self>) {
        self.push_page(Page::Group(group), cx);
    }

    /// Where this phone's key is kept, read from the store for the keyring
    /// in hand when it is not the one last read (Expo reads it once per
    /// keyring); none with no keyring.
    fn read_storage(&mut self, cx: &mut Context<Self>) {
        let account = self.shared.account.read(cx);
        let (keyring, seated) = (account.keyring(), account.get().signer_key());
        if keyring.is_empty() {
            if self.storage.take().is_some() {
                cx.notify();
            }
        } else if self.storage.as_ref().is_none_or(|(read, _)| read != seated) {
            let kind = match account.seat().seated_scheme() {
                Ok(abi::Scheme::MlDsa65) => ducktape_host::contract::KeyKind::MlDsa65,
                _ => ducktape_host::contract::KeyKind::Ed25519,
            };
            let kept = ducktape_host::contract::os()
                .key_storage(keyring, kind)
                .map_err(|refused| refused.sentence());
            self.storage = Some((seated.to_owned(), kept));
            cx.notify();
        }
    }

    /// Add a network over the Settings tab, its field empty and the keys in it.
    fn show_switch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.join
            .update(cx, |join, cx| join.open_switch(window, cx));
        self.show(Sheet::Switch, cx);
    }

    fn bring(&mut self, brought: &Brought, window: &mut Window, cx: &mut Context<Self>) {
        self.scan = None;
        self.shared
            .prefs
            .update(cx, |prefs, cx| prefs.pass_intro(cx));
        if self.join_step(cx).is_none() {
            self.show(Sheet::Switch, cx);
        }
        self.join
            .update(cx, |join, cx| join.bring(&brought.opens, window, cx));
        let (root, then) = (cx.weak_entity(), brought.then.clone());
        cx.defer(move |cx| {
            root.update(cx, |root, _| root.switching = then).ok();
        });
    }

    fn intro_steps(
        &mut self,
        _: &Entity<Intro>,
        step: &Step,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match step {
            Step::Uncovered => (self.join).update(cx, |join, cx| join.takes_the_keys(window, cx)),
            Step::Gone => self.intro = None,
        }
        cx.notify();
    }

    fn shut_scan(&mut self, cx: &mut Context<Self>) {
        self.scan = None;
        cx.notify();
    }

    /// Add a device over the Account tab (the desktop's "Add a device…"
    /// opening): what the last one found and typed gone. The keys go to its
    /// field by themselves only where nothing else stands in the sheet,
    /// since the keyboard would cover the code the new device scans.
    fn show_approve(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.shared
            .account
            .update(cx, |account, cx| account.approve_open(cx));
        self.show(Sheet::AddDevice, cx);
        let shown = self.adding.as_ref().map(|adding| adding.read(cx).get());
        let has_a_code = shown.is_some_and(|adding| adding.brings.is_some());
        self.code.update(cx, |code, cx| {
            code.set_value("", window, cx);
            if !has_a_code {
                code.focus(window, cx);
            }
        });
    }

    /// A switch landed (another node of the chain in hand, the node in hand
    /// itself, or another chain, which left the network first): Add a
    /// network goes, before the screen goes where the host sends it (with
    /// no account there, the join, whole). A switch a link of another
    /// network's made: the link opens here, once the network lists its
    /// programs, whichever node of that network landed; a node that answered
    /// for another chain says whose link it is, as before. Another network
    /// landed (a switch of the reader's own took over): the link is let go,
    /// unsaid.
    fn switched(&mut self, origin: &str, cx: &mut Context<Self>) {
        self.close_switch(cx);
        let Some((chain, lands, node)) = self.switching.take() else {
            return;
        };
        let is_there = self.shared.session.read(cx).get().chain == chain.to_string();
        match (is_there, lands) {
            (true, Lands::Link(link)) => self.take_link(link, cx),
            (true, Lands::RecoveryKey) => self.want_a_recovery_key(cx),
            (false, _) if node == origin => self.said_elsewhere(&chain.label, cx),
            (false, _) => {}
        }
    }

    fn close_switch(&mut self, cx: &mut Context<Self>) {
        let switches = matches!(self.sheet, Some(Sheet::Switch | Sheet::Node(_)));
        if switches {
            self.close_sheet(cx);
        }
    }

    fn reached_anew(&mut self, cx: &mut Context<Self>) {
        self.unreached = None;
        cx.notify();
    }

    fn switch_failed(&mut self, origin: &str, said: Phrase, cx: &mut Context<Self>) {
        let is_at_the_address = self.join_step(cx).is_some();
        let is_tried_again_there = is_at_the_address | (self.sheet == Some(Sheet::Switch));
        if !is_tried_again_there {
            self.switching = None;
        }
        if self.sheet == Some(Sheet::Switch) {
            self.join
                .update(cx, |join, cx| join.switch_failed(said, cx));
            return;
        }
        if self.tells_of(origin, cx) {
            self.unreached = Some((origin.to_owned(), said));
            return cx.notify();
        }
        if self.shared.session.read(cx).get().connected {
            let toast = &self.shared.toast;
            toast.update(cx, |toast, cx| toast.unreached(said, cx));
        }
    }

    /// What the stack shows now: the shell's page on top, else the program on top, else the tab's
    /// root; the network's end in place of one of its own, once it is over.
    fn page(&self, cx: &App) -> Page {
        if let Some(&page) = self.pages_over(cx).last() {
            return self.or_the_end(page, cx);
        }
        let stack = self.stack.read(cx);
        let root = Page::Root(stack.tab());
        let page =
            (stack.top_seat()).map_or(root, |(program, instance)| Page::Program(program, instance));
        self.or_the_end(page, cx)
    }

    /// The screen a pop would show: the page under the shell's page on
    /// top, else the one under the program on top, a page of the shell's
    /// where its link was followed on one; `None` on a root.
    fn under(&self, cx: &App) -> Option<Page> {
        if self.page(cx) == Page::Ended {
            return None;
        }
        let stack = self.stack.read(cx);
        let root = Page::Root(stack.tab());
        let seat = |(program, instance)| Page::Program(program, instance);
        if let Some((_, below)) = self.pages_over(cx).split_last() {
            let below = below.last().copied();
            let top = stack.top_seat().map(seat);
            return Some(self.or_the_end(below.or(top).unwrap_or(root), cx));
        }
        stack.top()?;
        if stack.uncovers_within_its_seat().is_some() {
            return None;
        }
        let beneath = self.pages.last().copied().unwrap_or(root);
        Some(stack.under_seat().map_or(beneath, seat))
    }

    /// The stack went from `from` to the screen it shows now, by a push, or
    /// a pop when `pop`: the new screen slides in over the old, or the old
    /// one off the new. A move under way ends where it was going, unless
    /// this one undoes it (Back during a push): that turns back from where
    /// it is. A pop the finger let go of goes on from where it let go, at
    /// the finger's speed. Tab switches do not move, and neither does a
    /// screen the press on a sheet brings: it stands where the sheet goes
    /// down, and that is the one movement.
    fn moved(&mut self, from: Page, pop: bool, cx: &mut Context<Self>) {
        let dragged = self.dragged.take();
        let to = self.page(cx);
        let stays = from == to || (from.is_a_root() && to.is_a_root());
        if stays {
            return;
        }
        let shuts_a_sheet =
            self.sheet.is_none() && (self.drawn_sheet.as_ref()).is_some_and(|shown| !shown.leaving);
        if shuts_a_sheet {
            self.moving = None;
            return cx.notify();
        }
        let (motion, slide) = motion::stack(pop, cx);
        let speed = self.swipe.map_or(0., |(_, speed)| speed);
        let (start, velocity) = match (dragged, self.moving) {
            (Some(x), _) if pop && self.width > 0. => {
                ((x / self.width).clamp(0., 1.), speed / self.width)
            }
            (None, Some(m)) if m.left == to && m.pop != pop => {
                (1. - m.tween.at(motion::now(cx)), 0.)
            }
            _ => (0., 0.),
        };
        self.moving = Some(Move {
            left: from,
            pop,
            slide,
            tween: Tween::thrown(start, 1., velocity, motion, cx),
        });
        cx.notify();
    }

    fn drag(&mut self, x: f32, speed: f32, cx: &mut Context<Self>) {
        if self.drawer.is_some() {
            return self.drag_networks(x, speed, cx);
        }
        let paging = matches!(self.paging, Some(Paging::Held { .. }));
        if paging || (self.dragged.is_none() && self.swiped.is_none() && self.can_page(cx)) {
            if !paging {
                let from = self.caught(cx);
                self.paging = Some(Paging::Held { from });
            }
            self.swipe = Some((x, speed));
            if self.pulls_networks(cx) {
                self.hold_networks();
            }
            return cx.notify();
        }
        // a swipe back goes only to the right
        let x = x.max(0.);
        self.swipe = Some((x, speed));
        let progress = x / self.width.max(1.);
        let shares = speed / self.width.max(1.);
        // the view's page the finger holds stays its, while it follows
        if let Some(tree) = self.swiped.as_ref().and_then(WeakEntity::upgrade) {
            if tree.update(cx, |tree, cx| tree.drag_page(progress, shares, cx)) {
                return;
            }
            self.swiped = None;
        }
        if self.dragged.is_none() {
            let holds_still = self.covered(cx) || self.sliding(cx) || motion::reduced(cx);
            let follows = self.back_moves(cx).filter(|_| !holds_still);
            match follows {
                None => return,
                Some(BackMoves::PageInView(tree, uncovers)) => {
                    let held = tree.update(cx, |tree, cx| {
                        tree.hold_page(uncovers, cx) && tree.drag_page(progress, shares, cx)
                    });
                    self.swiped = held.then(|| tree.downgrade());
                    return;
                }
                Some(BackMoves::Screen) => {}
            }
        }
        // a move that has ended may not be cleared yet: it is over
        self.moving = None;
        self.dragged = Some(x);
        cx.notify();
    }

    /// The swipe let go: Back, or short of it ([`swipe::crosses`]) the
    /// screen on top springs back; paging the tabs, [`Root::paged_let_go`],
    /// and landed off Home, Home's filter lets the keys go, as a tab picked
    /// in the bar does.
    fn let_go(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.drawer.is_some() {
            return self.networks_let_go(true, cx);
        }
        if matches!(self.paging, Some(Paging::Held { .. })) {
            let was = self.stack.read(cx).tab();
            self.paged_let_go(true, cx);
            if was != self.stack.read(cx).tab() {
                window.blur(cx);
            }
            return;
        }
        let Some((x, speed)) = self.swipe else {
            return;
        };
        if !swipe::crosses(x, speed, self.width) {
            return self.drag_cancelled(cx);
        }
        if self.goes_back(cx) {
            haptics::play(Haptic::Touch);
        }
    }

    /// The tabs' swipe let go (`goes`; else ended short of its release):
    /// past the rule ([`swipe::crosses`]) toward a tab beside, that tab is
    /// chosen and slides the rest of the way in at the finger's speed;
    /// short of it, the tab on screen slides back into place, and at the
    /// bar's ends, back from the rubber band. Only a tab root still on
    /// screen goes on: a program pushed over it meanwhile stays.
    fn paged_let_go(&mut self, goes: bool, cx: &mut Context<Self>) {
        let along = self.along(self.width).unwrap_or_default();
        let speed = self.finger_lifts(cx);
        let tab = self.stack.read(cx).tab();
        let (at, beside) = self.held_at(along, self.width, cx);
        let width = self.width.max(1.);
        let goes = goes && matches!(self.page(cx), Page::Root(_));
        // the way the screens went
        let way = if along < 0. { -1. } else { 1. };
        let (beside, from, velocity) = match beside {
            Some(next) if goes && swipe::crosses(along * width * way, speed * way, width) => {
                self.pick(next, cx);
                haptics::play(Haptic::Touch);
                (Some(tab), at - way, speed / width)
            }
            Some(_) => (beside, at, speed / width),
            None => (None, at, 0.),
        };
        let tween = Tween::thrown(from, 0., velocity, PAGER, cx);
        self.paging = Some(Paging::Settling { beside, tween });
        cx.notify();
    }

    /// The finger's travel holding the tabs, a share of the width to the
    /// right, from where it caught them.
    fn along(&self, width: f32) -> Option<f32> {
        let Some(Paging::Held { from }) = self.paging else {
            return None;
        };
        Some(from + self.swipe?.0 / width.max(1.))
    }

    /// Where a finger's travel `along` (a share of the width, to the right)
    /// has the tab on screen, its share of the width to the right, and the
    /// tab beside it that comes in from the other side: past the bar's
    /// ends none, and the screen resists.
    fn held_at(&self, along: f32, width: f32, cx: &App) -> (f32, Option<Tab>) {
        let width = width.max(1.);
        let stack = self.stack.read(cx);
        let beside = stack.beside(stack.tab(), along < 0.);
        match beside.filter(|_| self.page(cx) != Page::Ended) {
            Some(beside) => (along.clamp(-1., 1.), Some(beside)),
            None => (swipe::resisted(along * width, width) / width, None),
        }
    }

    /// The finger's travel that holds the tabs where they are now: where
    /// a tab settling is (out of its rubber band, past the bar's end), else
    /// 0.
    fn caught(&self, cx: &App) -> f32 {
        let Some(Paging::Settling { beside, tween }) = self.paging else {
            return 0.;
        };
        let at = tween.at(motion::now(cx));
        let width = self.width.max(1.);
        match beside {
            Some(_) => at,
            None => swipe::unresisted(at * width, width) / width,
        }
    }

    /// Where the tabs' swipe has the tab on screen, and the tab beside it,
    /// this frame ([`Root::held_at`]); the next frame asked for while they
    /// settle.
    fn paged(&self, window: &Window, cx: &App) -> Option<(f32, Option<Tab>)> {
        let width = f32::from(window.viewport_size().width);
        match self.paging? {
            Paging::Held { .. } => Some(self.held_at(self.along(width)?, width, cx)),
            Paging::Settling { tween, .. } if tween.done(motion::now(cx)) => None,
            Paging::Settling { beside, tween } => Some((tween.frame(window, cx), beside)),
        }
    }

    /// The tab the tabs' swipe draws beside the one on screen.
    fn paged_in(&self, cx: &App) -> Option<Tab> {
        match self.paging? {
            Paging::Held { .. } => self.held_at(self.along(self.width)?, self.width, cx).1,
            Paging::Settling { beside, .. } => beside,
        }
    }

    /// Whether the stack still slides.
    fn sliding(&self, cx: &App) -> bool {
        let now = motion::now(cx);
        self.moving.is_some_and(|moving| !moving.tween.done(now))
    }

    /// Whether a swipe now pages the tabs: a tab root on screen, nothing
    /// over it, the stack still (tabs settling are caught). Under Reduce
    /// Motion nothing follows a finger, so none does. The end of a network
    /// has no tab beside it, only the drawer, and none is beside Settings
    /// then.
    fn can_page(&self, cx: &App) -> bool {
        let pages = match self.page(cx) {
            Page::Root(_) => self.the_end(cx).is_none(),
            page => page == Page::Ended,
        };
        pages
            && !self.covered(cx)
            && !self.view_hears_back(cx)
            && !motion::reduced(cx)
            && !self.sliding(cx)
    }

    fn back_moves(&self, cx: &App) -> Option<BackMoves> {
        match self.page(cx) {
            Page::Root(_) | Page::Ended => {
                let tree = self.back_goes_to(cx)?.read(cx).tree()?;
                return Some(BackMoves::PageInView(tree, Uncovers::Parent));
            }
            Page::About(_) | Page::Group(_) | Page::Network(_) => return Some(BackMoves::Screen),
            Page::Program(..) => {}
        }
        let Some(seat) = self.seat_on_screen(cx) else {
            return Some(BackMoves::Screen);
        };
        let (seat, uncovers) = match self.back_goes_to(cx) {
            Some(hears) => (hears, Some(Uncovers::Parent)),
            None => (seat, self.stack.read(cx).uncovers_within_its_seat()),
        };
        let in_view = seat.read(cx).tree().zip(uncovers);
        let in_view = in_view.map(|(tree, uncovers)| BackMoves::PageInView(tree, uncovers));
        Some(in_view.unwrap_or(BackMoves::Screen))
    }

    fn swipe_opens(&self, cx: &App) -> bool {
        let rests = !self.covered(cx) && !self.sliding(cx) && self.swipe.is_none();
        rests
            && match self.back_moves(cx) {
                None => false,
                Some(BackMoves::Screen) => true,
                Some(BackMoves::PageInView(tree, _)) => tree.read(cx).page_rests(cx),
            }
    }

    fn swipe_shown(&self, window: &Window, cx: &App) -> swipe::Shown {
        let is_covered = self.joins(cx) || self.scan.is_some();
        if is_covered {
            return swipe::Shown::default();
        }
        let tree = self.seat_in_sight(cx).and_then(|seat| seat.read(cx).tree());
        let over_all = self.seat_over_all(cx).and_then(|seat| seat.read(cx).tree());
        let lifted = self.swipe.is_none();
        swipe::Shown {
            open: self.swipe_opens(cx),
            tabs: lifted && self.can_page(cx),
            drawer: lifted && self.drawer.is_some(),
            claimed: (tree.iter().chain(&over_all))
                .flat_map(|tree| tree.read(cx).sideways(window, cx))
                .collect(),
            pinched: (tree.filter(|_| !self.covered(cx)))
                .map_or_else(Vec::new, |tree| tree.read(cx).pinched(window, cx)),
        }
    }

    /// Whether the join, or anything of the shell's, is over the stack.
    fn covered(&self, cx: &App) -> bool {
        self.stands_over() || self.join_step(cx).is_some()
    }

    fn stands_over(&self) -> bool {
        self.card_blocked() || self.sheet.is_some()
    }

    fn card_blocked(&self) -> bool {
        self.consent.is_some()
            || self.alert.is_some()
            || self.drawer.is_some()
            || self.scan.is_some()
    }

    /// The swipe let go short of Back: the screen on top slides back into
    /// place over the one under it, or the view's page inside it, at the
    /// finger's speed.
    fn drag_cancelled(&mut self, cx: &mut Context<Self>) {
        if self.drawer.is_some() {
            return self.networks_let_go(false, cx);
        }
        if matches!(self.paging, Some(Paging::Held { .. })) {
            return self.paged_let_go(false, cx);
        }
        let speed = self.finger_lifts(cx);
        if let Some(tree) = self.swiped.take().and_then(|tree| tree.upgrade()) {
            tree.update(cx, |tree, cx| tree.drag_page_cancelled(cx));
        }
        let Some(x) = self.dragged.take() else {
            return;
        };
        cx.notify();
        // no travel: already in place, nothing to spring back
        if x <= 0. {
            return;
        }
        let Some(under) = self.under(cx) else {
            return;
        };
        let (motion, slide) = motion::stack(false, cx);
        let start = match self.width > 0. {
            true => 1. - (x / self.width).clamp(0., 1.),
            false => 1.,
        };
        // back into place is the other way to the finger's
        let velocity = -speed / self.width.max(1.);
        self.moving = Some(Move {
            left: under,
            pop: false,
            slide,
            tween: Tween::thrown(start, 1., velocity, motion, cx),
        });
    }

    fn copy(&self, said: impl Into<String>, cx: &mut App) {
        notice::copy(said.into(), &self.shared.toast, cx);
    }

    /// The link to `program` on the clipboard: to what its view on top shows, as the desktop's does.
    fn copy_link(&mut self, program: &'static str, cx: &mut Context<Self>) {
        if let Some(link) = self.link_of(program, cx) {
            self.copy(link, cx);
        }
        self.set_sheet(None, cx);
    }

    fn link_of(&self, program: &str, cx: &App) -> Option<String> {
        let chain = &self.shared.session.read(cx).get().chain;
        let on_top = self.stack.read(cx).top_seat();
        let on_top = on_top.filter(|(top, _)| *top == program && !self.is_paged_over(cx));
        let showing = on_top.and_then(|(_, instance)| self.panes.route(instance));
        runtime::link_to(chain, program, showing)
    }

    fn go_to(&mut self, tab: Tab, cx: &mut Context<Self>) {
        self.go_to_as_it_was_left(tab, cx);
        self.to_the_top(tab, cx);
    }

    fn go_to_as_it_was_left(&mut self, tab: Tab, cx: &mut Context<Self>) {
        let now = Self::now(cx);
        let from = self.page(cx);
        self.paging = None;
        self.drawer = None;
        self.set_sheet(None, cx);
        self.keep_pages(0, cx);
        self.moves_the_stack(cx, |stack| stack.pick(tab, now));
        self.moved(from, true, cx);
    }

    fn close(&mut self, instance: u64, cx: &mut Context<Self>) {
        self.stack.update(cx, |stack, cx| {
            stack.close(instance);
            cx.notify();
        });
    }

    fn close_item(&mut self, item: &SlotItem, cx: &mut Context<Self>) {
        let showing = (self.panes).showing(&item.program, &item.item, self.stack.read(cx));
        for instance in showing {
            self.close(instance, cx);
        }
    }

    fn main_moved(&mut self, cx: &mut Context<Self>) {
        let (chain, rail) = (&self.shared.chain, &self.shared.rail);
        let sidebar = slot_feed::sidebar_of(chain.read(cx), rail.read(cx));
        let was = self.stack.read(cx).main();
        let now = self.stack.update(cx, |stack, cx| {
            let now = stack.seat_main(sidebar);
            if was != now {
                cx.notify();
            }
            now
        });
        if let Some((program, instance)) = was.filter(|was| Some(*was) != now) {
            runtime::slot::unseat(program, instance);
        }
        let chain = self.chain(cx);
        if let Some((program, instance)) = now {
            runtime::slot::seat(&chain, program, instance, slot::WINDOW);
        }
        wake_main(&self.stack, &self.shared.net.network, cx);
        self.places_moved(cx);
        self.publish_window(cx);
        self.publish_rail(cx);
        slot_feed::publish_unread(self.shared.notifications.read(cx));
    }

    /// Whether Home shows how the main view comes, as that view's own tab will, in place of the mark: that tab is there
    /// only once the view was read and named its places. Not where the programs could not be read, which the mark's
    /// place says, nor once Home has a tile.
    fn home_gives_way(&self, cx: &App) -> bool {
        let Some((main, _)) = self.stack.read(cx).main() else {
            return false;
        };
        let is_on_its_way = runtime::listing(&self.shared.net.network, main).is_none();
        let waits = home::waits_for_its_first_tile(self.drawn.rows(cx));
        is_on_its_way && waits && !self.drawn.list(cx).unread()
    }

    fn publish_rail(&self, cx: &App) {
        slot_feed::publish_rail(&self.chain(cx), self.shared.rail.read(cx), Tongue::of(cx));
    }

    /// The view of the Notifications tab is seated once the network's programs are listed, ahead of
    /// the person's first look at it, or as they look before that.
    fn notices_moved(&mut self, cx: &mut Context<Self>) {
        let (stack, rail) = (self.stack.read(cx), self.shared.rail.read(cx));
        let seated = stack.notices().map(|(program, _)| program);
        let is_looked_at = stack.tab() == Tab::Notifications;
        let is_wanted = is_looked_at | seated.is_some() | (rail.list() != ProgramList::Coming);
        let program = rail.notices(seated).filter(|_| is_wanted);
        self.stack.update(cx, |stack, cx| {
            if stack.seat_notices(program) {
                cx.notify();
            }
        });
    }

    /// The view the network keeps over every screen is seated for as long as it says so.
    fn over_all_moved(&mut self, cx: &mut Context<Self>) {
        let seated = self.stack.read(cx).over_all().map(|(program, _)| program);
        let program = self.shared.rail.read(cx).over_all(seated);
        self.stack.update(cx, |stack, cx| {
            if stack.seat_over_all(program) {
                cx.notify();
            }
        });
    }

    fn seat_over_all(&self, cx: &App) -> Option<Entity<runtime::Seat>> {
        let (_, instance) = self.stack.read(cx).over_all()?;
        self.shared.seats.read(cx).seat(instance)
    }

    /// The view that stays over every screen, drawn: not while the person types on the screen
    /// beneath, since the keyboard leaves room for one of the two, nor while a sheet or a dialog of
    /// that screen's view is up, which lies over all of it as the shell's own do.
    fn drawn_over_all(
        &self,
        keyboard_is_up: bool,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        if let Some(seat) = self.seat_in_sight(cx) {
            running::goes_by_the_cover(&seat, cx.entity_id(), cx);
        }
        let types_beneath = keyboard_is_up && self.types_on_the_page(window, cx);
        let makes_room = types_beneath || self.is_the_screen_covered(cx);
        let seat = self.seat_over_all(cx).filter(|_| !makes_room)?;
        running::over_all(&seat, self.over_all.home(), cx)
    }

    /// Whether a sheet or a dialog of the view on screen is up.
    fn is_the_screen_covered(&self, cx: &App) -> bool {
        let seat = self.seat_in_sight(cx);
        seat.is_some_and(|seat| running::is_covered(&seat, cx))
    }

    /// `route` shown in the view of `program` that stays over every screen, which is left as it is:
    /// the seat. None where that is another view, or none, or one that stopped or makes room for a
    /// sheet, and where a screen of `program` shows `route` already.
    fn opens_over_all(&self, program: &'static str, route: Option<&str>, cx: &App) -> Option<u64> {
        let route = route?;
        let stack = self.stack.read(cx);
        let (_, instance) = stack.over_all().filter(|(stays, _)| *stays == program)?;
        let has_a_screen = !self.panes.showing(program, route, stack).is_empty();
        let stopped = self.seat_over_all(cx).is_some_and(|seat| {
            let standin = seat.read(cx).standin();
            standin.is_some_and(|standin| !standin.loads())
        });
        if has_a_screen | stopped | self.is_the_screen_covered(cx) {
            return None;
        }
        runtime::route_to(
            &self.shared.net.network,
            program,
            instance,
            route.to_owned(),
        );
        Some(instance)
    }

    fn chain(&self, cx: &App) -> String {
        self.shared.session.read(cx).get().chain.clone()
    }

    fn places_moved(&mut self, cx: &mut Context<Self>) {
        let main = self.stack.read(cx).main();
        let listing =
            main.and_then(|(program, _)| runtime::listing(&self.shared.net.network, program));
        let places = listing.map(|listing| listing.places).unwrap_or_default();
        self.stack.update(cx, |stack, cx| {
            if stack.set_places(places) {
                cx.notify();
            }
        });
    }

    fn publish_window(&self, cx: &App) {
        let window = self.panes.window(self.stack.read(cx));
        runtime::slot::publish_windows(&self.chain(cx), Some(slot::WINDOW), vec![window]);
    }

    fn shows(&mut self, instance: u64, route: &str, cx: &mut Context<Self>) {
        self.stack.update(cx, |stack, cx| {
            if stack.set_showing(instance, route) {
                cx.notify();
            }
        });
        let seat = self.shared.seats.read(cx).seat(instance);
        let asked =
            seat.map(|seat| seat.update(cx, |seat, cx| seat.ask_item(route.to_owned(), cx)));
        let ask = match asked {
            Some(ItemAsked::Asked(ask)) => Some(ask),
            _ => None,
        };
        self.panes.shows(instance, route, ask);
        self.publish_window(cx);
    }

    fn turned(&mut self, instance: u64, cx: &App) {
        let stack = self.stack.read(cx);
        let opened = (stack.open().iter()).find(|opened| opened.instance == instance);
        let Some(program) = opened.map(|opened| opened.program) else {
            return;
        };
        if let Some((showing, origin)) = self.panes.turned(instance, program) {
            runtime::slot::opened(&self.chain(cx), showing, origin);
        }
    }

    /// `sheet` over the screen (under the consent sheet, when one is up).
    fn show(&mut self, sheet: Sheet, cx: &mut Context<Self>) {
        self.set_sheet(Some(sheet), cx);
    }

    fn more(&mut self, cx: &mut Context<Self>) {
        if let Page::Program(program, _) = self.page(cx) {
            self.show(Sheet::Program(program), cx);
        }
    }

    /// The sheet goes (the scrim, Back, a drag down, Cancel).
    fn close_sheet(&mut self, cx: &mut Context<Self>) {
        self.set_sheet(None, cx);
    }

    /// `sheet` over the screen now, or none: every change of the sheet
    /// comes through here. Add a device going, by any way (the scrim, Back,
    /// a drag down, Cancel, a program or a tab's root opened over it, its
    /// approval, the network left), forgets what it found and drops its
    /// call, as the desktop's dialog closing does; what it showed is kept
    /// to draw it going. Add a network going, an attempt made on it waits
    /// no longer. A finger on the sheet lets go of it.
    fn set_sheet(&mut self, sheet: Option<Sheet>, cx: &mut Context<Self>) {
        if self.sheet == sheet {
            return;
        }
        if self.sheet == Some(Sheet::Card) {
            let card = self.stack.read(cx).card();
            let seats = self.shared.seats.read(cx);
            self.card_left = card
                .zip(self.card_names.take())
                .map(|((_, instance), names)| (names.read(cx).get().clone(), seats.seat(instance)));
            self.stack.update(cx, |stack, cx| {
                stack.close_card();
                cx.notify();
            });
        }
        if self.sheet == Some(Sheet::AddDevice) {
            let shown = self.adding.take();
            self.adding_left = shown.map(|shown| shown.read(cx).get().clone());
            self.shared
                .account
                .update(cx, |account, cx| account.approve_closed(cx));
        }
        if self.sheet == Some(Sheet::Switch) {
            (self.shared.session).update(cx, |session, cx| session.waits_for_its_way(false, cx));
        }
        if sheet == Some(Sheet::AddDevice) {
            self.adding = Some(drawn::adding(&self.shared, cx));
        }
        self.sheet = sheet;
        self.sheet_drag = None;
        self.sheet_scroll.set_offset(Default::default());
        self.scan = None;
        cx.notify();
    }

    /// The consent sheet goes (its scrim, Back): its ask is refused, as
    /// Cancel refuses it, and the queue's next shows.
    fn refuse_consent(&mut self, cx: &mut Context<Self>) {
        if let Some((ask, _)) = self.consent.take() {
            consent::answer(ask, false);
            self.consent_moved(cx);
        }
    }

    /// The consent queue moved: its front shows in the consent sheet, over
    /// any other sheet; none, and the consent sheet goes.
    fn consent_moved(&mut self, cx: &mut Context<Self>) {
        self.consent = consent::front();
        cx.notify();
    }

    /// An alert up over the window (Expo `Alert.alert` with one OK).
    fn alert(&mut self, title: Phrase, said: Phrase, cx: &mut Context<Self>) {
        self.alert = Some((title, said));
        cx.notify();
    }

    /// Back (the edge swipe, VoiceOver's scrub, a title row's `←`): on the
    /// join, the account step walks back, the code to the name, the name to
    /// the address (iOS's swipe does nothing there), and the address leads
    /// nowhere; else the consent sheet's ask is refused, an alert dismissed, a sheet closed, the
    /// shell's page on top popped, each first; else the view on top, or the
    /// main view on its own root, goes back inside itself when its last frame's root asks to hear it; else the
    /// stack pops, a root for the first one; at the first nothing does (SPEC §7.6). A drag under way
    /// that this Back does not pop springs back; a view's page under the
    /// finger that the view does not hear it for slides back, and the
    /// tabs' swipe, held or settling, is over.
    fn back(&mut self, cx: &mut Context<Self>) {
        self.goes_back(cx);
    }

    fn goes_back(&mut self, cx: &mut Context<Self>) -> bool {
        self.paging = None;
        if matches!(self.drawer, Some(networks::Drawer::Held { .. })) {
            self.networks_let_go(false, cx);
        }
        let swiped = self.swiped.take().and_then(|tree| tree.upgrade());
        let went = self.walk_back(cx);
        if let Some(tree) = swiped {
            tree.update(cx, |tree, cx| tree.drag_page_cancelled(cx));
        }
        self.finger_lifts(cx);
        if self.dragged.take().is_some() {
            cx.notify();
        }
        went
    }

    fn finger_lifts(&mut self, cx: &mut Context<Self>) -> f32 {
        let Some((_, speed)) = self.swipe.take() else {
            return 0.;
        };
        cx.notify();
        speed
    }

    fn walk_back(&mut self, cx: &mut Context<Self>) -> bool {
        if self.scan.is_some() {
            self.shut_scan(cx);
            return true;
        }
        let step = self.join_step(cx);
        let sheet_over_the_join = step.is_some() & self.sheet.is_some();
        if sheet_over_the_join {
            self.close_sheet(cx);
            return true;
        }
        match step {
            Some(join::Step::Node) => return self.join.update(cx, |join, cx| join.first_back(cx)),
            // iOS's Back is only the swipe, which the account step refuses
            // as Expo's code does (`gestureEnabled: false`): its way out is
            // its own Back button
            Some(_) if cfg!(target_os = "ios") => return false,
            Some(_) => {
                self.join.update(cx, |join, cx| join.back(cx));
                return true;
            }
            None => {}
        }
        if self.consent.is_some() {
            self.refuse_consent(cx);
        } else if self.alert.take().is_some() {
            cx.notify();
        } else if self.sheet.is_some() {
            self.close_sheet(cx);
        } else if self.drawer.is_some() {
            self.shut_networks(cx);
        } else if self.page(cx) == Page::Ended {
            return false;
        } else if !self.pages_over(cx).is_empty() {
            self.pop_page(cx);
        } else {
            let heard = (self.back_goes_to(cx))
                .is_some_and(|seat| seat.update(cx, |seat, cx| seat.back(cx)) == Back::Heard);
            return heard || self.history_back(cx);
        }
        true
    }

    fn history_back(&mut self, cx: &mut Context<Self>) -> bool {
        let now = Self::now(cx);
        self.pages_ahead.clear();
        self.goes_along(|stack| stack.back(now), true, cx)
    }

    /// Forward, which only a browser's tab has: the shell's page Back popped last, else the visit it came from last,
    /// whose link was followed on that page where both are ahead. What stands over the screen leads nowhere on.
    fn goes_forward(&mut self, cx: &mut Context<Self>) {
        let leads_nowhere_on = self.covered(cx) || self.page(cx) == Page::Ended;
        if leads_nowhere_on {
            return;
        }
        self.paging = None;
        if let Some(page) = self.pages_ahead.pop() {
            let from = self.page(cx);
            self.pages.push(page);
            self.moved(from, false, cx);
            cx.notify();
        } else if self.stack.read(cx).steps().forward > 0 {
            self.goes_along(Stack::forward, false, cx);
        }
    }

    fn goes_along(
        &mut self,
        step: impl FnOnce(&mut Stack) -> Popped,
        pop: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        let from = self.page(cx);
        let was_at_a_root = self.stack.read(cx).top_instance().is_none();
        let popped = self.moves_the_stack(cx, step);
        if was_at_a_root {
            self.beneath = self.pages.len();
        }
        let went = !matches!(popped, Popped::Nothing);
        match popped {
            Popped::Nothing | Popped::Screen => {}
            Popped::Place(program, instance, place) => {
                let network = &self.shared.net.network;
                let stood = self.stack.read(cx).stood();
                ducktape_host::runtime::return_to(network, program, instance, place, stood);
                if let Some(seat) = self.seat_on_screen(cx).filter(|_| pop) {
                    seat.update(cx, |seat, cx| seat.returned(cx));
                }
                self.sent_elsewhere(from, cx);
            }
            Popped::MainPlace(program, instance, route) => {
                let network = &self.shared.net.network;
                ducktape_host::runtime::route_to(network, program, instance, route);
            }
        }
        self.moved(from, pop, cx);
        went
    }

    /// The person went `by` screens through the list their browser's tab keeps, which mirrors the screens here. A way
    /// the browser has `drawn` is over: Back is a swipe let go with the screen all the way off, and Forward stands.
    fn walked(&mut self, by: isize, drawn: bool, cx: &mut Context<Self>) {
        for _ in 0..by.unsigned_abs() {
            if by > 0 {
                self.goes_forward(cx);
                self.moving = self.moving.filter(|_| !drawn);
                continue;
            }
            if drawn && self.drawer.is_none() && !self.can_page(cx) {
                self.drag(self.width, 0., cx);
            }
            self.goes_back(cx);
        }
        let steps = self.steps(cx).unwrap_or_default();
        self.told = Some(steps);
        if let Some(tab) = ducktape_host::contract::os().tab_history() {
            tab.walked(steps);
        }
    }

    fn tell_the_tab(&mut self, cx: &App) {
        let Some(tab) = ducktape_host::contract::os().tab_history() else {
            return;
        };
        let moved = self.steps(cx).filter(|steps| self.told != Some(*steps));
        if let Some(steps) = moved {
            self.told = Some(steps);
            tab.stands(steps);
        }
    }

    /// How many screens [`Root::walk_back`] and [`Root::goes_forward`] have to go. A view that hears Back goes a visit
    /// back itself where its seat has one before, and else shuts something of its own, which is a screen more. `None`
    /// while the app finds out which it opens on, and while a finger holds the drawer, neither open nor shut.
    fn steps(&self, cx: &App) -> Option<Steps> {
        if let Some(step) = self.join_step(cx) {
            let screen = *self.shared.screen.read(cx).get();
            let connecting = self.shared.session.read(cx).get().connecting;
            let back = [
                self.scan.is_some(),
                self.sheet.is_some(),
                step != join::Step::Node || self.join.read(cx).inside_first(),
            ];
            let steps = Steps {
                back: back.into_iter().filter(|is_one| *is_one).count(),
                forward: 0,
            };
            return screen.stands(connecting).then_some(steps);
        }
        let is_launching = matches!(cx.global::<KeptStack>().keeping, Keeping::Launch);
        let is_drawer_open = match self.drawer {
            Some(networks::Drawer::Held { .. }) => return None,
            Some(networks::Drawer::Settling { open, .. }) => open,
            Some(networks::Drawer::Open) => true,
            None => false,
        };
        let over = [
            self.scan.is_some(),
            self.consent.is_some(),
            self.alert.is_some(),
            self.sheet.is_some(),
            is_drawer_open,
        ];
        let over = over.into_iter().filter(|is_up| *is_up).count();
        if self.page(cx) == Page::Ended {
            let steps = Steps {
                back: over,
                forward: 0,
            };
            return (!is_launching).then_some(steps);
        }
        let stack = self.stack.read(cx);
        let goes_a_visit_back = stack.uncovers_within_its_seat().is_some();
        let inside_the_view = usize::from(self.view_hears_back(cx) && !goes_a_visit_back);
        let Steps { back, forward } = stack.steps();
        let steps = Steps {
            back: over + self.pages.len() + inside_the_view + back,
            forward: match over {
                0 => forward + self.pages_ahead.len(),
                _ => 0,
            },
        };
        (!is_launching).then_some(steps)
    }

    fn navigated(&mut self, instance: u64, step: &Navigation, cx: &mut Context<Self>) {
        if self
            .stack
            .read(cx)
            .card()
            .is_some_and(|(_, id)| id == instance)
        {
            if matches!(step, Navigation::Back | Navigation::Done) {
                self.close_sheet(cx);
            }
            return;
        }
        match step {
            Navigation::Done => {
                if self.stack.read(cx).followed_to(instance) {
                    self.history_back(cx);
                }
            }
            Navigation::Back => {
                if self.stack.read(cx).top_instance() == Some(instance) {
                    self.history_back(cx);
                }
            }
            Navigation::Visit(place) => {
                let went = self.name(instance, cx, |stack| {
                    let steps = stack.steps();
                    stack.visit(instance, place.clone());
                    steps != stack.steps()
                });
                if went {
                    self.pages_ahead.clear();
                }
            }
            Navigation::Replace(place) => {
                let stood = self.name(instance, cx, |stack| stack.replace(instance, place.clone()));
                let seat = self.shared.seats.read(cx).seat(instance);
                if let (Some(stood), Some(seat)) = (stood, seat) {
                    seat.update(cx, |seat, cx| seat.stepped_back_to(stood, cx));
                }
            }
        }
    }

    fn name<T>(
        &self,
        instance: u64,
        cx: &mut Context<Self>,
        named: impl FnOnce(&mut Stack) -> T,
    ) -> T {
        self.stack.update(cx, |stack, cx| {
            let before = (stack.before(instance), stack.steps());
            let came = named(stack);
            if before != (stack.before(instance), stack.steps()) {
                cx.notify();
            }
            came
        })
    }

    /// The seat drawn on the stack: the program on top, or the view a tab's
    /// root shows; none where the network's end stands for them.
    fn seat_on_screen(&self, cx: &App) -> Option<Entity<ducktape_host::runtime::Seat>> {
        if self.page(cx) == Page::Ended {
            return None;
        }
        let stack = self.stack.read(cx);
        let of_the_tab = stack.at_the_root_of(stack.tab());
        let of_the_tab = of_the_tab.map(|(_, instance)| instance);
        let instance = stack.top_instance().or(of_the_tab)?;
        self.shared.seats.read(cx).seat(instance)
    }

    /// [`Self::seat_on_screen`], where no page of the shell's own is over it.
    fn seat_in_sight(&self, cx: &App) -> Option<Entity<runtime::Seat>> {
        (self.seat_on_screen(cx)).filter(|_| self.pages_over(cx).is_empty())
    }

    fn back_goes_to(&self, cx: &App) -> Option<Entity<ducktape_host::runtime::Seat>> {
        let front = self.seat_on_screen(cx)?;
        ducktape_host::runtime::Seat::back_goes_to(&front, cx)
    }

    fn view_hears_back(&self, cx: &App) -> bool {
        self.back_goes_to(cx).is_some()
    }

    fn at_first(&self, page: Page, cx: &App) -> bool {
        page == Page::Ended || page == Page::Root(self.stack.read(cx).first())
    }

    /// The network in hand was left: nothing stays open (each seat let go
    /// now, drawn or not), and the links kept for it are dropped.
    fn left_network(&mut self, cx: &mut Context<Self>) {
        if let Some((program, instance)) = self.stack.read(cx).main() {
            runtime::slot::unseat(program, instance);
        }
        self.stack.update(cx, |stack, cx| {
            stack.clear();
            cx.notify();
        });
        let_go_closed(&self.stack, &self.shared.seats, cx);
        self.moving = None;
        self.dragged = None;
        self.paging = None;
        self.set_sheet(None, cx);
        self.alert = None;
        self.panes = slot::Panes::default();
        self.keep_pages(0, cx);
        self.links_waiting_for_the_views.clear();
        self.switching = None;
        cx.notify();
    }

    fn move_over(&mut self, shared: Shared, window: &mut Window, cx: &mut Context<Self>) {
        let switching = self.switching.take();
        let one_is_in_hand = self.shared.session.read(cx).get().connected;
        let links_for_the_next_network = match one_is_in_hand {
            true => Vec::new(),
            false => std::mem::take(&mut self.links_waiting_for_the_views),
        };
        self.left_network(cx);
        *self = Root::new(shared, self.stack.clone(), window, cx);
        self.switching = switching;
        self.links_waiting_for_the_views = links_for_the_next_network;
    }

    /// The network listed its programs, or one's code moved on: Home's
    /// count follows and Home redraws, and the links kept until then open
    /// now, in the order they came.
    fn rail_moved(&mut self, cx: &mut Context<Self>) {
        self.main_moved(cx);
        self.notices_moved(cx);
        self.over_all_moved(cx);
        self.run.follow(self.shared.rail.read(cx).rows());
        let sheet_over_unlisted = match self.sheet {
            Some(Sheet::Card) => self.stack.read(cx).card().is_none_or(|(program, _)| {
                home::row_of(self.shared.rail.read(cx).rows(), program).is_none()
            }),
            Some(Sheet::Program(program)) => {
                home::row_of(self.shared.rail.read(cx).rows(), program).is_none()
            }
            _ => false,
        };
        if sheet_over_unlisted {
            self.drawn_sheet = None;
            self.set_sheet(None, cx);
        }
        self.keep_listed_pages(cx);
        for (link, opens) in std::mem::take(&mut self.links_waiting_for_the_views) {
            self.open_link_as(&link, opens, cx);
        }
    }

    fn take_link(&mut self, link: String, cx: &mut Context<Self>) {
        if ducktape_host::backend::opens_a_network(&link) {
            return self.take_brought(Brought::alone(link), cx);
        }
        let Some(link) = crate::links::incoming(link) else {
            self.refused(phrase!(invalid_link), cx);
            return;
        };
        self.open_link_as(&link, Opens::FromOutside, cx);
    }

    fn take_brought(&mut self, brought: Brought, cx: &mut Context<Self>) {
        let (root, window) = (cx.weak_entity(), self.window);
        cx.defer(move |cx| {
            let brings = |root: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                root.bring(&brought, window, cx)
            };
            window
                .update(cx, |_, window, cx| {
                    root.update(cx, |root, cx| brings(root, window, cx))
                        .unwrap_or_default()
                })
                .unwrap_or_default();
        });
    }

    /// A notice picked in the Notifications tab, read by now: what it is
    /// about opens as a tapped system notice opens it (its link; with none,
    /// its program, as `notify::clicked` has it), through the same routing,
    /// or in a new seat where the press asked for one beside.
    fn open_held(&mut self, origin: u64, notice: &Entry, place: LinkPlace, cx: &mut Context<Self>) {
        match place {
            LinkPlace::Card if !notice.link.is_empty() => {
                return self.open_link_as(&notice.link, Opens::Card(origin), cx);
            }
            LinkPlace::Beside if !notice.link.is_empty() => {
                return self.open_link_as(&notice.link, Opens::InANewSeat(origin), cx);
            }
            _ => {}
        }
        let chain = self.shared.session.read(cx).get().chain.clone();
        match notify::row_opens(chain, notice.clone(), None) {
            Some(Banner::Updates) => _ = ducktape_host::contract::os().starts_over(),
            Some(Banner::RecoveryKey { chain, .. }) => self.make_recovery_key(&chain, cx),
            Some(Banner::Link { link, .. }) => return self.open_link(origin, &link, cx),
            Some(Banner::WhetherNoticesShow) => {
                let registrar = cx.global::<Phone>().registrar.clone();
                registrar.update(cx, |registrar, cx| registrar.allow(cx));
            }
            Some(Banner::NodeKey { .. }) | None => return,
        }
        self.leave_card(Some(origin), cx);
    }

    /// The making of a recovery key for this device's account on `chain`,
    /// its network switched to first where another is in hand.
    fn make_recovery_key(&mut self, chain: &str, cx: &mut Context<Self>) {
        if self.shared.session.read(cx).get().chain == chain {
            return self.want_a_recovery_key(cx);
        }
        let there = chain.parse::<ducklink::ChainId>().ok();
        let switches = there.is_some_and(|it| self.switch_for(it, Lands::RecoveryKey, cx));
        if !switches {
            let unknown = phrase!(chain_is_not_network_this, chain);
            self.refused(unknown, cx);
        }
    }

    fn want_a_recovery_key(&mut self, cx: &mut Context<Self>) {
        let wanted = ducktape_host::session::Account::back_up_once_the_account_is_known;
        self.shared.account.update(cx, wanted);
    }

    /// A link, read as every shell reads it (`Rail::opening`): this chain's
    /// program comes on top and its view is handed the route. Another
    /// chain's switches to the listed node on that chain and opens there
    /// once the switch lands; with none listed its network is opened first,
    /// by that network's own link, or said and not opened where no link
    /// opens one.
    fn open_link(&mut self, from: u64, link: &str, cx: &mut Context<Self>) {
        self.open_link_as(link, Opens::InItsSeat(from), cx);
    }

    fn leave_card(&mut self, source: Option<u64>, cx: &mut Context<Self>) {
        if self
            .stack
            .read(cx)
            .card()
            .is_some_and(|(_, id)| Some(id) == source)
        {
            self.close_sheet(cx);
        }
    }

    fn open_link_as(&mut self, link: &str, opens: Opens, cx: &mut Context<Self>) {
        let chain = self.shared.session.read(cx).get().chain.clone();
        let onward = match opens {
            Opens::Card(origin) => self.shared.seats.read(cx).seat(origin).is_some(),
            _ => true,
        };
        if !onward {
            return;
        }
        let rail = self.shared.rail.read(cx);
        let nothing_listed = rail.rows().is_empty();
        let opening = rail.opening(link, &chain, cx);
        if let Some(first) = self.opens_first(&opening, link, cx) {
            self.leave_card(opens.source(), cx);
            return self.take_brought(first, cx);
        }
        let opening = match opening {
            Opening::Elsewhere { .. } if chain.is_empty() => Opening::Waiting,
            anywhere @ (Opening::Elsewhere { .. } | Opening::Invite) => anywhere,
            _ if nothing_listed => Opening::Waiting,
            here => here,
        };
        match opening {
            Opening::Seat {
                program,
                route,
                notice,
            } => {
                let arrival = match (&route, opens) {
                    (None, _) => Arrival::Front,
                    (Some(_), Opens::FromOutside) => Arrival::Link,
                    (Some(_), _) => Arrival::Followed,
                };
                let at = route.clone();
                let instance = match opens {
                    Opens::Card(_) => {
                        self.open_card(program, at, cx);
                        if let Some(said) = notice {
                            self.refused(said, cx);
                        }
                        return;
                    }
                    Opens::InANewSeat(_) => self.open_by(Stack::push_new, program, at, arrival, cx),
                    Opens::FromOutside | Opens::InItsSeat(_) | Opens::ForALook(..) => {
                        self.open_in_its_seat(program, at, arrival, cx)
                    }
                };
                let looks = match opens {
                    Opens::ForALook(_, origin) => Some(origin),
                    Opens::FromOutside
                    | Opens::InItsSeat(_)
                    | Opens::InANewSeat(_)
                    | Opens::Card(_) => None,
                };
                self.panes.opened_by(instance, route.as_deref(), looks);
                if let Some(said) = notice {
                    self.refused(said, cx);
                }
            }
            Opening::Elsewhere { chain, .. } => {
                let label = chain.label.clone();
                if !self.switch_for(chain, Lands::Link(link.to_owned()), cx) {
                    return self.said_elsewhere(&label, cx);
                }
            }
            Opening::Invite => self.take_brought(Brought::alone(link.to_owned()), cx),
            Opening::Browser(url) => ducktape_host::contract::open_web_page(&url, cx),
            Opening::Nothing(said) => return self.refused(said, cx),
            Opening::Waiting => {
                return self
                    .links_waiting_for_the_views
                    .push((link.to_owned(), opens));
            }
        }
        self.leave_card(opens.source(), cx);
    }

    /// What opens the network `link` is to, where this phone keeps none of its nodes.
    fn opens_first(&self, opening: &Opening, link: &str, cx: &App) -> Option<Brought> {
        let Opening::Elsewhere { chain, .. } = opening else {
            return None;
        };
        let first = self.shared.known.read(cx).get().opens_first(chain)?;
        Some(Brought {
            opens: first.link,
            then: Some((chain.clone(), Lands::Link(link.to_owned()), first.node)),
        })
    }

    /// Whether a switch to a listed node on `chain` is under way, `lands`
    /// opening once it lands.
    fn switch_for(
        &mut self,
        chain: ducklink::ChainId,
        lands: Lands,
        cx: &mut Context<Self>,
    ) -> bool {
        let there = chain.to_string();
        let kept = &self.shared.known.read(cx).get().networks;
        let nodes = ducktape_host::session::nodes_of_chain(kept, &there);
        let registrar = cx.global::<Phone>().registrar.read(cx);
        let Some(node) = registrar.likeliest_to_answer(&there, nodes) else {
            return false;
        };
        self.switch_network(node.clone(), cx);
        let switches = self.shared.session.read(cx).get().reaching == node;
        if switches {
            self.switching = Some((chain, lands, node));
        }
        switches
    }

    /// Another network's link, with no listed node on its chain: Expo's
    /// `Alert` (mobile `src/kit/navigate.ts`), its words.
    fn said_elsewhere(&mut self, chain: &str, cx: &mut Context<Self>) {
        let network = self.shared.session.read(cx).get().network.clone();
        let here = if network.is_empty() {
            phrase!(another_network_in_text)
        } else {
            Phrase::as_is(network)
        };
        let said = match ducktape_host::session::keeps_networks() {
            true => phrase!(this_link_is_for_chain, chain, here),
            false => phrase!(link_is_for_another_network, chain, here),
        };
        self.alert(phrase!(another_network), said, cx);
    }

    fn refused(&self, said: Phrase, cx: &mut App) {
        self.shared
            .toast
            .update(cx, |toast, cx| toast.failed(said, cx));
    }

    fn show_own_page(&mut self, key: &str, cx: &mut Context<Self>) {
        match account::Part::of_key(key) {
            Some(part) => self.show_settings(part, cx),
            None if key == ducktape_host::runtime::pages::RECOVERY_WORDS.key => {
                self.show_recovery_words(cx)
            }
            None if key == ducktape_host::runtime::pages::APPROVE_HERE => {
                let shows = ducktape_host::session::Account::approve_here_show;
                self.shared.account.update(cx, shows)
            }
            None => {}
        }
    }

    fn show_settings(&mut self, part: account::Part, cx: &mut Context<Self>) {
        self.go_to(Tab::Account, cx);
        self.devices_shown |= part == account::Part::Devices;
        self.settings_scroll.scroll_to_top_of_item(part as usize);
    }

    fn show_recovery_words(&mut self, cx: &mut Context<Self>) {
        let has_no_account = matches!(self.shared.account.read(cx).get().account, Some(None));
        match has_no_account {
            true => self.go_to(Tab::Account, cx),
            false => self.want_a_recovery_key(cx),
        }
    }

    fn show_account(&mut self, cx: &mut Context<Self>) {
        let standing = self.shared.account.read(cx).get().standing();
        match standing {
            Standing::NoAccount => (self.join).update(cx, |join, cx| join.open_from_the_app(cx)),
            Standing::Checking
            | Standing::SignedOut
            | Standing::Account(..)
            | Standing::ReadsOnly => self.go_to(Tab::Account, cx),
        }
    }

    /// What a seat asked of the window: its title, or a link to open.
    fn seats_said(&mut self, event: &SeatsEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            SeatsEvent::Title(instance, title) => {
                self.panes.titled(*instance, title);
                self.publish_window(cx);
                cx.notify();
            }
            SeatsEvent::OpenLink(_, from, link) | SeatsEvent::OpenWindow(_, from, link) => {
                self.open_link(*from, link, cx)
            }
            SeatsEvent::OpenLinkFrom(_, from, link, origin) => {
                self.open_link_as(link, Opens::ForALook(*from, *origin), cx)
            }
            SeatsEvent::OpenPane(_, from, link) | SeatsEvent::OpenAside(_, from, link) => {
                self.open_link_as(link, Opens::InANewSeat(*from), cx)
            }
            SeatsEvent::OpenCard(_, origin, link) => {
                self.open_link_as(link, Opens::Card(*origin), cx)
            }
            SeatsEvent::OpenHeld(origin, notice, place) => {
                self.open_held(*origin, notice, *place, cx)
            }
            SeatsEvent::Show(_, _, view_wire::methods::Place::Account) => self.show_account(cx),
            SeatsEvent::Show(_, _, view_wire::methods::Place::AddDevice) => {
                self.show_approve(window, cx)
            }
            SeatsEvent::Show(_, _, view_wire::methods::Place::Page(key)) => {
                self.show_own_page(key, cx)
            }
            // a refused camera's or microphone's system settings, where this
            // host has that page (`render/av.rs`: none without `av`); the
            // kernel shows no other
            SeatsEvent::Show(_, _, place) => {
                if let Some(page) = ducktape_host::render::av::settings_page(place) {
                    ducktape_host::contract::open_web_page(page, cx);
                }
            }
            SeatsEvent::Seated(program) => {
                let main = self.stack.read(cx).main();
                if main.is_some_and(|(main, _)| main == *program) {
                    self.places_moved(cx);
                }
            }
            // a phone floats no pane (`OsFacts::floats`): its views' kernel
            // knows no float method, so neither comes
            SeatsEvent::Float(..) | SeatsEvent::Unfloat(_) => {}
            SeatsEvent::CloseItem(_, item) => self.close_item(item, cx),
            SeatsEvent::Item(instance, ask, item) => {
                self.panes.names(*instance, *ask, item);
                self.publish_window(cx);
            }
            SeatsEvent::Create(_, ask, program) => {
                let instance = self.open_as(program, Arrival::Followed, cx);
                create::hand(&self.chain(cx), *ask, instance);
            }
            SeatsEvent::Turned(instance) => self.turned(*instance, cx),
            SeatsEvent::GoesOn(_) => cx.notify(),
            SeatsEvent::Came(_) | SeatsEvent::Stopped(_) => {}
            SeatsEvent::Navigate(instance, step) => self.navigated(*instance, step, cx),
            SeatsEvent::Left(instance, stood) => {
                (self.stack).update(cx, |stack, _| stack.left_at(*instance, stood.clone()));
            }
            SeatsEvent::Showing(instance, route) => self.shows(*instance, route, cx),
        }
    }

    fn place(&mut self, frame: Frame, cx: &mut Context<Self>) {
        let Frame {
            handle,
            active,
            body,
            past,
            home_bar,
            ..
        } = frame;
        // while the stack moves, the program it left (or the one under the
        // finger) is drawn too, so it stays in front until the move ends
        let left = match (self.moving, self.dragged) {
            (Some(moving), _) => Some(moving.left),
            (None, Some(_)) => self.under(cx),
            (None, None) => None,
        };
        let paged_in = self.paged_in(cx);
        let slides = |tab: Tab| left == Some(Page::Root(tab)) || paged_in == Some(tab);
        let (main_slides, notices_slide) = (slides(Tab::Main), slides(Tab::Notifications));
        let left = left.and_then(Page::instance);
        let stack = self.stack.read(cx);
        // the shell's pages cover the program on top
        let top = (stack.top_instance()).filter(|_| !self.is_paged_over(cx));
        let seats = self.shared.seats.read(cx);
        let stands = |instance: u64| {
            let seat = seats.seat(instance);
            let under_a_row = seat.is_some_and(|seat| {
                seat.read(cx).tree().is_some() && !running::holds_the_controls(&seat, cx)
            });
            match under_a_row {
                true => (
                    (body.0, body.1 - look::HEADER),
                    gpui_kit::Edges {
                        top: past.top + px(look::HEADER),
                        ..past
                    },
                ),
                false => (body, past),
            }
        };
        let over_all = stack.over_all();
        let mut wanted: BTreeMap<u64, Place> = stack
            .open()
            .iter()
            .filter(|opened| opened.seated)
            .map(|opened| {
                let shown = top == Some(opened.instance) || left == Some(opened.instance);
                let in_front = active && shown;
                let (body, screen_past) = stands(opened.instance);
                let place = (handle, Some(body), in_front);
                let told = self.placed.0.get(&opened.instance);
                let told_before = told.is_some_and(|(_, _, placed)| placed.before);
                let placed = Placed {
                    hidden: !shown,
                    screen_past,
                    home_bar,
                    before: stack.before(opened.instance).unwrap_or(told_before),
                    over_all: match over_all.is_some_and(|(it, _)| it == opened.program) {
                        true => OverAll::Elsewhere,
                        false => OverAll::Nowhere,
                    },
                    ..Placed::default()
                };
                // a phone floats no pane (`OsFacts::floats`)
                (opened.instance, (opened.program, Some(place), placed))
            })
            .collect();
        let on_a_root = top.is_none() && self.pages.is_empty() && !self.is_paged_over(cx);
        let on_tab = |tab: Tab, seat: Option<(&'static str, u64)>| {
            seat.filter(|_| on_a_root && stack.tab() == tab)
                .map(|(_, instance)| instance)
        };
        let main = on_tab(Tab::Main, stack.main());
        let notices = on_tab(Tab::Notifications, stack.notices());
        if let Some((program, instance)) = stack.main() {
            let shown = main.is_some() || main_slides;
            let under_the_header =
                (seats.seat(instance)).is_none_or(|seat| running::risen(&seat, cx).is_none());
            let header = match under_the_header {
                true => look::HEADER,
                false => 0.,
            };
            let between = (body.0, (body.1 - header - look::TAB_BAR).max(0.));
            let place = (stack.docks_main()).then_some((handle, Some(between), active && shown));
            let placed = Placed {
                hidden: !shown,
                ..Placed::default()
            };
            wanted.insert(instance, (program, place, placed));
        }
        if let Some((program, instance)) = stack.notices() {
            let shown = notices.is_some() || notices_slide;
            let over_the_bar = (body.0, (body.1 - look::TAB_BAR).max(0.));
            let place = Some((handle, Some(over_the_bar), active && shown));
            let placed = Placed {
                hidden: !shown,
                notices: Some(FrameLayout::Fill),
                ..Placed::default()
            };
            wanted.insert(instance, (program, place, placed));
        }
        if let Some((program, instance)) = over_all {
            let place = Some((handle, Some(body), active && frame.over_all));
            let placed = Placed {
                hidden: !frame.over_all,
                screen_past: past,
                home_bar,
                over_all: OverAll::Here { calls: 0 },
                ..Placed::default()
            };
            wanted.insert(instance, (program, place, placed));
        }
        let card = stack.card();
        let blocked = self.card_blocked();
        if let Some((program, instance)) = card {
            let between = (body.0, (body.1 - sheet::CARD_TOP).max(0.));
            let place = Some((handle, Some(between), active && !blocked));
            let placed = Placed {
                card: true,
                hidden: blocked,
                ..Placed::default()
            };
            wanted.insert(instance, (program, place, placed));
        }
        let card = card.map(|(_, id)| id);
        let covered = self.stands_over();
        let over_all = over_all.map(|(_, instance)| instance);
        let typed_over_all = over_all.filter(|_| self.over_all.has_the_keys());
        let keys: Vec<u64> = [top.or(main).or(notices), typed_over_all]
            .into_iter()
            .flatten()
            .filter(|_| !covered)
            .chain(card.filter(|_| !blocked))
            .collect();
        // a page is the phone's own view over the whole app: it shows only for a program drawn
        // with nothing of the shell's over it
        let sliding = [
            (stack.main(), main_slides),
            (stack.notices(), notices_slide),
        ]
        .map(|(seat, slides)| seat.filter(|_| slides).map(|(_, instance)| instance));
        let over_all_drawn = over_all.filter(|_| frame.over_all);
        let on_screen = [top, main.or(sliding[0]), notices.or(sliding[1]), left];
        let pages: Vec<u64> = (on_screen.into_iter())
            .chain([over_all_drawn])
            .flatten()
            .filter(|_| !covered)
            .collect();
        if (&wanted, &keys, &pages) == (&self.placed.0, &self.placed.1, &self.placed.2) {
            return;
        }
        let gone: Vec<u64> = self
            .placed
            .0
            .keys()
            .filter(|instance| !wanted.contains_key(instance))
            .copied()
            .collect();
        self.placed = (wanted.clone(), keys.clone(), pages.clone());
        self.panes.retain(|instance| wanted.contains_key(&instance));
        let seats = self.shared.seats.clone();
        let controls = self.controls.clone();
        let home_over_all = self.over_all.home().clone();
        let home_card = self.covers.sheet.home();
        let stack = self.stack.read(cx);
        let [main_seat, notices_seat] =
            [stack.main(), stack.notices()].map(|seat| seat.map(|(_, instance)| instance));
        cx.defer(move |cx| {
            seats.update(cx, |seats, cx| seats.place(wanted.clone(), cx));
            for instance in wanted.keys() {
                if let Some(seat) = seats.read(cx).seat(*instance) {
                    let free = keys.contains(instance);
                    let covered = !pages.contains(instance);
                    let home = match Some(*instance) {
                        it if it == card => Some(home_card.clone()),
                        it if it == over_all && !covered => Some(home_over_all.clone()),
                        _ => None,
                    };
                    seat.update(cx, |seat, cx| {
                        seat.set_keys_free_in(home, free, cx);
                        seat.set_web_covered(covered, cx);
                        match Some(*instance) {
                            it if it == main_seat => seat.set_bar(networks::bar(), cx),
                            it if it == notices_seat || it == card => {}
                            it if it == over_all => {}
                            _ => seat.set_row_ends(&controls, cx),
                        }
                    });
                }
            }
            for instance in &gone {
                if let Some(seat) = seats.read(cx).seat(*instance) {
                    seat.update(cx, |seat, cx| seat.set_web_covered(true, cx));
                }
            }
        });
    }

    fn framed(&mut self, frame: Frame, window: &mut Window, cx: &mut Context<Self>) {
        let now = motion::now(cx);
        if self.moving.is_some_and(|moving| moving.tween.done(now)) {
            self.moving = None;
        }
        let paging_settled = matches!(
            self.paging,
            Some(Paging::Settling { tween, .. }) if tween.done(now)
        );
        if paging_settled {
            self.paging = None;
        }
        self.networks_settled(cx);
        self.keys_follow(frame.page, window, cx);
        let on_first = (frame.page).is_some_and(|page| self.at_first(page, cx));
        if on_first {
            self.focus_networks(window, cx);
        } else {
            self.drawer = None;
        }
        self.width = frame.width;
        self.place(frame, cx);
        let on_settings = frame.page == Some(Page::Root(Tab::Account));
        let slides = self.moving.is_some() || self.paging.is_some();
        self.devices_shown &= on_settings || slides;
        let debug = self.shared.prefs.read(cx).get().debug;
        self.readout
            .refresh(on_settings && debug && frame.active, cx);
    }

    fn drew(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(frame) = self.frame.take() {
            self.framed(frame, window, cx);
        }
        self.keys_stand(window, cx);
        self.tell_the_bars(cx);
        self.tell_the_tab(cx);
        swipe::publish(self.swipe_shown(window, cx));
    }

    fn tell_the_bars(&mut self, cx: &App) {
        let top = self.stack.read(cx).top_instance();
        let bled = (top.filter(|_| !self.is_paged_over(cx)))
            .and_then(|top| self.shared.seats.read(cx).seat(top))
            .and_then(|seat| seat.read(cx).full_bleed(cx));
        let dark = match bled {
            _ if self.scan.is_some() => true,
            Some(bled) => bled.dark,
            None => gpui_kit::component::Theme::global(cx).is_dark(),
        };
        if self.dark_bars.replace(dark) != Some(dark) {
            crate::os::system_bars(dark);
        }
    }

    fn screen_moved(&mut self, cx: &mut Context<Self>) {
        self.scan = None;
        let joining = self.join_step(cx).is_some();
        if joining {
            self.drawn_sheet = None;
            self.set_sheet(None, cx);
            self.drawer = None;
        }
    }

    /// The sheet up, or one going, over the screen in `edges`.
    fn sheet_over(
        &mut self,
        edges: &gpui_kit::Edges<gpui_kit::Pixels>,
        window: &mut Window,
        palette: look::Palette,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if self.drawn_sheet.is_none() {
            self.sheet_height.set(None);
            self.card_left = None;
        }
        let sheet = motion::idiom().sheet;
        let comes_and_goes = (sheet, sheet);
        let shown = motion::follow(
            &mut self.drawn_sheet,
            self.sheet,
            comes_and_goes,
            window,
            cx,
        )?;
        let mut at = sheet_at(shown.at(), &self.sheet_height, true, edges, window);
        let under_the_finger = self.sheet_held(cx).filter(|_| !shown.leaving);
        if let Some(held) = under_the_finger {
            at.progress = held;
        }
        self.sheet(shown.what, at, window, palette, cx)
    }

    /// The sheet up, drawn where `at` says: the frame over the window with
    /// its content. Add a device going draws what it showed as it went.
    fn sheet(
        &mut self,
        sheet: Sheet,
        at: sheet::At,
        window: &Window,
        palette: look::Palette,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let t = Tongue::of(cx);
        let mut header = None;
        let (name, content): (Words, AnyElement) = match sheet {
            Sheet::Card => {
                let (names, seat) = match at.leaving {
                    true => self.card_left.clone()?,
                    false => {
                        let (_, instance) = self.stack.read(cx).card()?;
                        let names = self.card_names.as_ref()?.read(cx).get().clone();
                        (names, self.shared.seats.read(cx).seat(instance))
                    }
                };
                let name = names.title();
                let program_line = palette
                    .text(look::BODY, FontWeight::MEDIUM, palette.foreground())
                    .says("sheet/card/owner", names.program)
                    .truncate();
                let network_line = palette
                    .text(look::SECONDARY, FontWeight::NORMAL, palette.muted())
                    .says("sheet/card/network", names.network)
                    .truncate();
                let owner = div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(program_line)
                    .child(network_line);
                let close = look::hit(
                    "sheet/card/close",
                    say!(t, close),
                    "icons/x.svg",
                    cx.listener(|this, _, _, cx| this.close_sheet(cx)),
                    palette,
                );
                header = Some(look::bar(palette).child(owner).child(close));
                let body = seat.map(|seat| runtime::Seat::fitted(&seat, cx));
                (name, div().w_full().children(body).into_any_element())
            }
            Sheet::Program(program) => (say!(t, more), self.program_sheet(program, palette, cx)),
            Sheet::Notifications(program) => (
                say!(t, notifications),
                self.notifications_sheet(program, palette, cx),
            ),
            Sheet::AddDevice => {
                let shown = match at.leaving {
                    true => self.adding_left.clone(),
                    false => self.adding.as_ref().map(|it| it.read(cx).get().clone()),
                }?;
                let focused = self.code.read(cx).focus_handle(cx).is_focused(window);
                let code = &self.code;
                let content = approve::content(&self.shared, &shown, code, focused, palette, cx)
                    .child(TextInput::element(&self.code_keys));
                (say!(t, add_device), content.into_any_element())
            }
            // the address screen's own scroller shrinks under the room
            Sheet::Switch => {
                let name = say!(t, add_network);
                let content = div()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .child(sheet::title(name.clone(), palette))
                    .child(self.join.clone());
                (name, content.into_any_element())
            }
            Sheet::Node(url) => {
                network::node_sheet(url, &self.drawn.account(cx).known, palette, cx)
            }
            Sheet::ForgetNetwork(network) => self.forget_sheet(network, palette, cx)?,
        };
        let close = Self::close_sheet;
        let hold = self.covers.sheet.clone();
        let content = look::scrolls("sheet/content", name.clone(), palette)
            .track_scroll(&self.sheet_scroll)
            .child(content);
        let content = div()
            .flex()
            .flex_col()
            .min_h_0()
            .children(header)
            .child(content)
            .child(look::brings_the_typed_field_into_sight(&self.sheet_scroll));
        let told = ("sheet", name);
        Some(sheet::frame(told, content, at, (&hold, close), palette, cx))
    }

    /// The consent sheet for `ask`, its `words`: the
    /// host's confirm sheet content in the phone's sheet, where `at` says.
    fn consent_sheet(
        &mut self,
        (ask, words): (u64, InEach<consent::Card>),
        at: sheet::At,
        palette: look::Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = Tongue::of(cx);
        let title = words.said(t).head.clone();
        let this = cx.weak_entity();
        let answer = move |yes: bool, cx: &mut App| {
            consent::answer(ask, yes);
            // the window may have closed: the next one shows the queue's
            // front
            this.update(cx, |root, cx| root.consent_moved(cx))
                .unwrap_or_default();
        };
        let approve = answer.clone();
        let approved = move |cx: &mut App| approve(true, cx);
        let colors = ducktape_host::theme::palette(cx);
        let letters = palette.letters().by();
        let hand = consent::Hand::Finger { letters };
        let question = consent::Question {
            known_as: ("consent-card", ask).into(),
            is_in_sight: true,
        };
        let body = consent::card(question, &words, hand, colors, t, approved, answer);
        let refuse = Self::refuse_consent;
        let hold = self.covers.consent.clone();
        let told = ("consent", title);
        sheet::frame(told, body, at, (&hold, refuse), palette, cx)
    }

    /// The alert up (the shell boards' dialog, Expo `Alert`): a centred card over the scrim, its
    /// title, its sentence, OK and Add a network… at the right, `shown` as far as it has faded in.
    /// Going, it takes no press.
    fn alert_card(
        &self,
        (title, said): (Phrase, Phrase),
        (shown, leaving): (f32, bool),
        edges: gpui_kit::Edges<gpui_kit::Pixels>,
        palette: look::Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = Tongue::of(cx);
        let (title, said) = (title.said(t), said.said(t));
        let button = |id: &'static str, says: Words| {
            let button = div()
                .id(id)
                .debug_selector(move || id.to_owned())
                .control(gpui_kit::Role::Button, says.clone())
                .min_h(px(look::HIT))
                .min_w(px(look::HIT))
                .px(px(look::gap::LG))
                .flex()
                .justify_end()
                .items_center()
                .active(|style| style.opacity(look::PRESSED))
                .child(
                    palette
                        .text(look::BODY, FontWeight::MEDIUM, palette.foreground())
                        .child(says),
                );
            a11y::keyboard(button, palette.foreground())
        };
        let ok = button("alert/ok", say!(t, ok));
        let ok = ok.on_press(cx.listener(|root, _, _, cx| {
            root.alert = None;
            cx.notify();
        }));
        let add = button("alert/add", say!(t, add_network_dots));
        let add = add.on_press(cx.listener(|root, _, window, cx| {
            root.alert = None;
            root.show_switch(window, cx);
        }));
        let card = div()
            .id("alert")
            .control(gpui_kit::Role::AlertDialog, title.clone())
            .aria_description(SharedString::from(said.clone()))
            .occlude()
            .mx(px(24.))
            .min_h_0()
            .flex()
            .flex_col()
            .pt(px(20.))
            .px(px(20.))
            .pb(px(look::gap::LG))
            .bg(palette.background())
            .border_1()
            .border_color(palette.border_strong())
            .child(
                look::scrolls("alert/words", title.clone(), palette)
                    .child(
                        palette
                            .text(look::TITLE, FontWeight::MEDIUM, palette.foreground())
                            .mb(px(look::gap::SM))
                            .heads("alert/title", 1, title),
                    )
                    .child(
                        palette
                            .text(look::BODY, FontWeight::NORMAL, palette.muted())
                            .says("alert/said", said),
                    ),
            )
            .child(
                div()
                    .flex_none()
                    .mt(px(look::gap::BLOCK))
                    .flex()
                    .flex_wrap()
                    .justify_end()
                    .gap(px(look::gap::XXS))
                    .child(ok)
                    .children(ducktape_host::session::keeps_networks().then_some(add)),
            );
        let scrim = div()
            .id("alert/scrim")
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .bottom_0()
            .pt(edges.top)
            .pb(edges.bottom)
            .opacity(shown)
            .bg(palette.scrim())
            .flex()
            .flex_col()
            .justify_center();
        if leaving {
            return scrim.child(going(card)).into_any_element();
        }
        let hold = &self.covers.alert;
        hold.over("alert/scrim".into(), scrim.occlude(), card)
    }

    /// The menu of `program`, by its own name where the network lists it no longer: its page may
    /// still be up, and its `···` opens this as ever.
    fn program_sheet(
        &mut self,
        program: &'static str,
        palette: look::Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = Tongue::of(cx);
        let row = home::row_of(self.drawn.rows(cx), program);
        let name = home::name_in(row.as_ref(), program).said(t);
        let has_a_view = row.as_ref().is_some_and(|row| row.ships == Ships::View);
        let glyph = row.map(|row| home::glyph(&row, 40., look::ICON_SHEET, palette, t));
        let heading = self.drawn.heading(cx);
        let network = heading.network.clone();
        let head = sheet::head(palette).child(
            div()
                .flex()
                .items_center()
                .gap(px(look::gap::LG))
                .children(glyph)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(
                            palette
                                .line(look::BODY, FontWeight::MEDIUM, palette.foreground())
                                .heads("sheet/title", 1, name),
                        )
                        .child(
                            palette
                                .line(look::SECONDARY, FontWeight::NORMAL, palette.muted())
                                .says("sheet/network", say!(t, program_network, network)),
                        ),
                ),
        );
        let word = self
            .shared
            .prefs
            .read(cx)
            .get()
            .notify
            .views
            .get(&self.shared.session.read(cx).get().chain)
            .and_then(|words| words.get(program))
            .map(|permission| permission.said(t));
        let about = sheet::row(
            "sheet/about",
            Some("icons/info.svg"),
            say!(t, about),
            has_a_view.then(|| say!(t, capabilities_in_text)),
            palette,
        )
        .on_press(cx.listener(move |root, _, _, cx| root.show_about(program, cx)));
        let mut menu = div().flex().flex_col().child(head).child(about).child(
            sheet::row(
                "sheet/notifications",
                Some("icons/bell.svg"),
                say!(t, notifications),
                word,
                palette,
            )
            .on_press(
                cx.listener(move |root, _, _, cx| root.show(Sheet::Notifications(program), cx)),
            ),
        );
        if self.link_of(program, cx).is_some() {
            menu = menu.child(
                sheet::row(
                    "sheet/copy-link",
                    Some("icons/link.svg"),
                    say!(t, copy_link),
                    None,
                    palette,
                )
                .on_press(cx.listener(move |root, _, _, cx| root.copy_link(program, cx))),
            );
        }
        let home = sheet::row(
            "sheet/main-screen",
            Some("icons/house.svg"),
            say!(t, go_to_main_screen),
            None,
            palette,
        )
        .on_press(cx.listener(|root, _, _, cx| root.go_to(Tab::Home, cx)));
        menu.child(home).into_any_element()
    }

    /// The three words for a program's notices, the one in force checked
    /// (the desktop's Allow, Silent, Block): with none said, the phone's
    /// (`Settings::unasked`).
    fn notifications_sheet(
        &mut self,
        program: &'static str,
        palette: look::Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = Tongue::of(cx);
        let row = home::row_of(self.drawn.rows(cx), program);
        let name = home::name_in(row.as_ref(), program);
        let notify = &self.shared.prefs.read(cx).get().notify;
        let now = notify.word(self.shared.notifications.read(cx).chain(), program);
        let from = say!(t, notifications_from_name, name);
        let head = sheet::head(palette).child(
            palette
                .text(look::BODY, FontWeight::MEDIUM, palette.foreground())
                .heads("sheet/title", 1, from.clone()),
        );
        let picked = Permission::ALL.iter().position(|it| now == Some(*it));
        let at = picked.unwrap_or_default();
        let stop = self.notices_stop.clone();
        let choices = Permission::ALL
            .into_iter()
            .enumerate()
            .map(|(nth, permission)| {
                let is_picked = picked == Some(nth);
                let icon = is_picked.then_some("icons/check.svg");
                let id = format!("sheet/notifications/{}", permission.word().to_lowercase());
                let pick = cx.listener(move |root, _, _, cx| {
                    root.permit(program, permission, cx);
                    root.close_sheet(cx);
                });
                let choice =
                    sheet::choice(id, icon, permission.said(t), is_picked, palette).on_press(pick);
                a11y::roving_item(choice, (nth == at).then_some(&stop), palette.foreground())
            });
        let choices = div()
            .id("sheet/notifications")
            .control(gpui_kit::Role::RadioGroup, from)
            .flex()
            .flex_col()
            .children(choices);
        let this = cx.weak_entity();
        let turn = move |to: usize, _: &mut Window, cx: &mut App| {
            this.update(cx, |root, cx| root.permit(program, Permission::ALL[to], cx))
                .unwrap_or_default();
        };
        let count = Permission::ALL.len();
        let along = gpui_kit::accesskit::Orientation::Vertical;
        let choices = a11y::roving(choices, &stop, along, [at, count], turn);
        div()
            .flex()
            .flex_col()
            .child(head)
            .child(choices)
            .into_any_element()
    }

    fn permit(&mut self, program: &'static str, permission: Permission, cx: &mut Context<Self>) {
        let shared = &self.shared;
        ducktape_host::session::permission(
            &shared.notifications,
            &shared.prefs,
            program,
            permission,
            cx,
        );
        cx.notify();
    }

    fn layer(
        &mut self,
        (page, drawn): (Page, Layer),
        edges: gpui_kit::Edges<gpui_kit::Pixels>,
        window: &Window,
        palette: look::Palette,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Stateful<gpui_kit::Div> {
        let layer = div()
            .id(page.layer())
            .absolute()
            .inset_0()
            .flex()
            .flex_col()
            .bg(palette.background());
        let safe = || {
            div()
                .flex_1()
                .min_h_0()
                .pt(edges.top)
                .pl(edges.left)
                .pr(edges.right)
        };
        match page {
            Page::About(program) => {
                let row = home::row_of(self.drawn.rows(cx), program);
                let listing = ducktape_host::runtime::listing(&self.shared.net.network, program);
                let page = about::page((program, row), listing, edges.bottom, palette, cx);
                let body = safe().flex().flex_col().child(page);
                layer.child(body)
            }
            Page::Group(group) => {
                let listed = home::listed(self.drawn.rows(cx));
                let members: Vec<_> = (listed.iter())
                    .filter(|row| row.group_name().as_deref() == Some(group))
                    .collect();
                let badges = self.drawn.badges(cx).clone();
                let page = group::page(&members, &badges, palette, cx);
                let body = safe().flex().flex_col().pb(edges.bottom).child(page);
                layer.child(body)
            }
            Page::Network(network) => {
                let page = self.network_page(network, edges.bottom, palette, cx);
                let body = safe().flex().flex_col().children(page);
                layer.child(body)
            }
            Page::Program(program, instance) => {
                let seat = self.shared.seats.read(cx).seat(instance);
                running::goes_by(seat.as_ref(), cx.entity_id(), cx);
                let row = home::row_of(self.drawn.rows(cx), program);
                let network = &*self.shared.net.network;
                let body = running::body(seat.as_ref(), Some((network, program)), cx);
                let drawn = (seat.as_ref()).filter(|seat| seat.read(cx).standin().is_none());
                let held = drawn.is_some_and(|seat| running::holds_the_controls(seat, cx));
                let title = (!held).then(|| {
                    let title = runtime::RailRow::screen_name(row.as_ref(), program);
                    let name = title.said(Tongue::of(cx));
                    let view = (network, program, instance);
                    running::title_row(name, seat.as_ref(), view, &self.controls, palette, cx)
                });
                let body = safe()
                    .flex()
                    .flex_col()
                    .pb(edges.bottom)
                    .children(title)
                    .child(div().flex_1().min_h_0().child(body));
                layer.child(body)
            }
            Page::Ended => {
                let screen = self.end_screen(drawn, window, palette, cx);
                let body = safe().flex().flex_col().pb(edges.bottom).children(screen);
                layer.child(body)
            }
            Page::Root(tab) => {
                let mut screen = self.tab_screen((tab, drawn), window, palette, cx);
                // the tabs' swipe: the tab on screen `at` its share of the
                // width to the right, the tab beside it next to it, the bar
                // still under both
                if let Some((at, beside)) = self.paged(window, cx) {
                    let slot = |screen: gpui_kit::Div, at: f32| {
                        div()
                            .absolute()
                            .top_0()
                            .bottom_0()
                            .left(gpui_kit::relative(at))
                            .w_full()
                            .flex()
                            .flex_col()
                            .child(screen)
                    };
                    let beside = beside.map(|beside| {
                        let other = self.tab_screen((beside, Layer::Going), window, palette, cx);
                        going(slot(other, at - at.signum()).id(Page::Root(beside).layer()))
                    });
                    screen = div()
                        .flex_1()
                        .min_h_0()
                        .relative()
                        .overflow_hidden()
                        .child(slot(screen, at))
                        .children(beside);
                }
                let unread = self.drawn.unread(cx);
                let stack = self.stack.read(cx);
                let dock = home::Dock {
                    bar: stack.bar(),
                    places: stack.places().to_vec(),
                    showing: stack.place().map(str::to_owned),
                };
                let stop = drawn.stop(&self.dock_stop, cx);
                let bar = home::tab_bar(tab, dock, unread, (edges.bottom, &stop), palette, cx);
                let body = safe().flex().flex_col().child(screen).child(bar);
                layer.child(body)
            }
        }
    }

    fn root_shown(&self, drawn: Layer, cx: &App) -> home::Shown {
        home::Shown {
            network_title: drawn.stop(&self.network_keys.title, cx),
            landing: self.landing.clone(),
            heading: self.drawn.heading(cx).clone(),
            rows: self.drawn.rows(cx).to_vec(),
            badges: self.drawn.badges(cx).clone(),
            list: self.drawn.list(cx),
            scroll: self.home_scroll.clone(),
        }
    }

    /// `tab`'s root screen, over the tab bar.
    fn tab_screen(
        &mut self,
        (tab, drawn): (Tab, Layer),
        window: &Window,
        palette: look::Palette,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let shown = self.root_shown(drawn, cx);
        let painted = (tab == Tab::Home).then(|| home::painted(&shown, cx));
        let gives_way = tab == Tab::Home && self.home_gives_way(cx);
        let screen = match if gives_way { Tab::Main } else { tab } {
            Tab::Main => {
                let main = self.stack.read(cx).main();
                let seat = main.and_then(|(_, instance)| self.shared.seats.read(cx).seat(instance));
                let under = networks::under_the_name(&shown.heading, Tongue::of(cx));
                let risen = seat.as_ref().and_then(|seat| running::risen(seat, cx));
                running::goes_by(seat.as_ref(), cx.entity_id(), cx);
                let header = networks::header(&shown, under, false, risen, palette, window, cx);
                let view = main.map(|(program, _)| (&*self.shared.net.network, program));
                let body = running::body(seat.as_ref(), view, cx);
                let body = div().flex_1().min_h_0().child(body);
                let tab = div().flex_1().min_h_0().flex().flex_col();
                let refusal = (shown.heading.refused())
                    .then(|| home::refusal(&shown.heading.link, palette, cx).border_t_1());
                match risen {
                    Some(_) => tab
                        .relative()
                        .child(body)
                        .children(refusal)
                        .child(header.absolute().top_0().left_0().right_0()),
                    None => tab.child(header.border_b_0()).child(body).children(refusal),
                }
            }
            Tab::Home => home::home(
                shown,
                &self.run,
                &self.search,
                self.filtering,
                palette,
                window,
                cx,
            )
            .when(self.filtering, |home| {
                home.child(TextInput::element(&self.search_keys))
            }),
            Tab::Notifications => {
                let notices = self.stack.read(cx).notices();
                let seat =
                    notices.and_then(|(_, instance)| self.shared.seats.read(cx).seat(instance));
                let is_drawn = seat
                    .as_ref()
                    .is_some_and(|seat| running::is_drawn(seat, cx));
                let header =
                    (!is_drawn).then(|| home::notices_on_their_way(&shown.heading, palette, cx));
                let view = notices.map(|(program, _)| (&*self.shared.net.network, program));
                let body = running::body(seat.as_ref(), view, cx);
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .children(header)
                    .child(div().flex_1().min_h_0().child(body))
            }
            Tab::Account => {
                let storage = self.storage.as_ref().map(|(_, kept)| kept);
                let costs = self.drawn.debug(cx).then(|| {
                    let opened = self.stack.read(cx).open().to_vec();
                    let seats = &self.shared.seats;
                    debug::costs(&self.readout, seats, &opened, &shown.rows, palette, cx)
                });
                let memory = account::ViewMemory {
                    input: &self.view_memory,
                    focused: self
                        .view_memory
                        .read(cx)
                        .focus_handle(cx)
                        .is_focused(window),
                    refused: self.view_memory_refused.clone(),
                    costs,
                };
                let shown = account::Shown {
                    heading: shown.heading,
                    drawn: self.drawn.account(cx).clone(),
                    devices_shown: self.devices_shown,
                    app_log: self.app_log,
                    shares_log: self.shares_log,
                    scroll: self.settings_scroll.clone(),
                    text_size_place: self.text_size_place.clone(),
                    stops: self.settings_stops.clone(),
                };
                account::tab(&self.shared, shown, storage, memory, palette, cx)
                    .child(TextInput::element(&self.view_memory_keys))
            }
        };
        screen.children(painted)
    }
}

fn sheet_at(
    (progress, slides, leaving): (f32, bool, bool),
    height: &Rc<Cell<Option<gpui_kit::Pixels>>>,
    drags: bool,
    edges: &gpui_kit::Edges<gpui_kit::Pixels>,
    window: &Window,
) -> sheet::At {
    sheet::At {
        bottom: edges.bottom,
        room: window.viewport_size().height - edges.top,
        progress,
        slides,
        leaving,
        height: height.clone(),
        drags,
    }
}

impl Render for Root {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(test)]
        {
            self.renders += 1;
        }
        let insets = ducktape_host::contract::os().insets(window);
        let safe = insets.effective();
        let keyboard_is_up = insets.ime.bottom > insets.safe_area.bottom;
        let home_bar = match keyboard_is_up {
            true => px(0.),
            false => safe.bottom,
        };
        let palette = look::palette(cx);
        let viewport = window.viewport_size();
        let joining = self.joins(cx);
        let page = self.page(cx);
        let over_all = self.drawn_over_all(keyboard_is_up, window, cx);
        let over_all = over_all.filter(|_| page != Page::Ended);
        let in_sight = going_on::InSight {
            page: (!joining).then_some(page),
            over_all: over_all.is_some() && !joining,
        };
        let going_on = self.going_on_strip(in_sight, &safe, palette, window, cx);
        let under_what_goes_on = gpui_kit::Edges {
            top: safe.top + going_on.as_ref().map_or(px(0.), |strip| strip.height),
            ..safe
        };
        let notice = self.notice_strip(&under_what_goes_on, palette, window, cx);
        let (mut strips, mut strips_settled) = (Vec::new(), px(0.));
        let mut edges = gpui_kit::Edges {
            bottom: self.foot.at(safe.bottom, window, cx),
            ..safe
        };
        for strip in going_on.into_iter().chain(notice) {
            edges.top += strip.height;
            strips_settled += strip.settled;
            strips.push(strip.drawn);
        }
        let passing = self.passing_notice(&edges, palette, window, cx);
        let body = (
            f32::from(viewport.width - safe.left - safe.right).max(0.),
            f32::from(viewport.height - safe.top - strips_settled - safe.bottom).max(0.),
        );
        let now = motion::now(cx);
        let width = f32::from(viewport.width);
        self.frame = Some(Frame {
            handle: window.window_handle(),
            active: window.is_window_active() && !lock::is_closed(),
            body,
            past: gpui_kit::Edges {
                top: safe.top + strips_settled,
                ..safe
            },
            home_bar,
            width,
            page: in_sight.page,
            over_all: in_sight.over_all,
        });
        let root = div()
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .bg(palette.background())
            .text_color(palette.foreground());
        let root = root.child(hears_every_press());
        let mut root = self.held.on(self.hears_escape(root, cx));
        let last_time = self.shared.common.last_time.clone();
        let last_time = ducktape_host::crash::at_the_foot(last_time, edges);
        self.opening.take_if(|_| joining);
        if let Some((scan, _)) = &self.scan {
            let over = div().id("scan/over").size_full();
            let card = div()
                .id("scan/card")
                .control(gpui_kit::Role::Dialog, join::SCAN.said(Tongue::of(cx)))
                .size_full()
                .child(scan.clone());
            let over = self.covers.scan.over("scan/over".into(), over, card);
            return root.child(over).children(passing);
        }
        if joining {
            let intro = self.intro.as_ref().map(|(intro, _)| intro.clone());
            if let Some(intro) = (intro.as_ref()).filter(|intro| intro.read(cx).covers()) {
                return root.child(intro.clone());
            }
            let join = div()
                .id("joining")
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .pt(edges.top)
                .pl(edges.left)
                .pr(edges.right)
                .pb(edges.bottom)
                .child(self.join.clone());
            let join = self.covers.ground(join);
            let sheet = self.sheet_over(&edges, window, palette, cx);
            return root
                .child(join)
                .children(intro)
                .child(last_time)
                .children(sheet)
                .children(strips)
                .children(passing);
        }
        let layer = self.layer((page, Layer::OnScreen), edges, window, palette, cx);
        let layer = self.covers.ground(layer);
        let networks_open = self.networks_drawn(page, width, window, cx);
        let layer = self.networks_shifted(layer, networks_open, width);
        // the stack moving: the page it left drawn too, and taking no press;
        // `left_over` when that page is the one on top (a pop sliding it
        // off), not under a push or under the finger
        let under_finger = self.dragged.zip(self.under(cx));
        let moving_now = self.moving.filter(|moving| !moving.tween.done(now));
        let moving = match (under_finger, moving_now) {
            (Some((x, under)), _) => {
                let progress = (x / width.max(1.)).clamp(0., 1.);
                let (_, slide) = motion::stack(true, cx);
                Some((under, false, slide.at(progress, progress, true)))
            }
            (None, Some(moving)) => {
                let progress = moving.tween.frame(window, cx);
                let time = moving.tween.time(now);
                let placed = moving.slide.at(progress, time, moving.pop);
                Some((moving.left, moving.pop, placed))
            }
            (None, None) => None,
        };
        root = root.child(ducktape_host::render::pointer::TipLayer);
        root = match moving {
            None => root.child(layer),
            Some((left, left_over, placed)) => {
                let other = going(self.layer((left, Layer::Going), edges, window, palette, cx));
                let (over, under) = match left_over {
                    true => (other, layer),
                    false => (layer, other),
                };
                let shift = |layer: gpui_kit::Stateful<gpui_kit::Div>, by: f32| {
                    layer.left(px(by * width)).right(px(-by * width))
                };
                let dim = div()
                    .absolute()
                    .inset_0()
                    .bg(gpui_kit::hsla(0., 0., 0., placed.dim));
                root.child(shift(under, placed.under))
                    .child(dim)
                    .child(shift(over, placed.top).opacity(placed.opacity))
            }
        };
        root = root.children(over_all.map(|over_all| {
            div()
                .absolute()
                .top(edges.top)
                .left(edges.left)
                .right(edges.right)
                .bottom(edges.bottom)
                .child(over_all)
        }));
        if let Some(open) = networks_open {
            root = root.child(self.networks(open, width, edges, palette, window, cx));
        }
        let rail = self.shared.rail.read(cx);
        let mark = match page {
            Page::Ended => MarkStands::InItsPlace,
            _ if rail.recalls() => MarkStands::OverTheWindow,
            Page::Root(Tab::Home)
                if home::waits_for_its_first_tile(rail.rows()) && !self.home_gives_way(cx) =>
            {
                MarkStands::InTheMiddle
            }
            Page::Root(Tab::Home | Tab::Main) => MarkStands::InItsPlace,
            _ => MarkStands::Nowhere,
        };
        let worn = &self.drawn.heading(cx).mark;
        root = root.children(OpeningMark::over(
            &mut self.opening,
            mark,
            worn,
            palette.background(),
            true,
            window,
            cx,
        ));
        root = root.child(last_time);
        root = root.children(self.sheet_over(&edges, window, palette, cx));
        let alerts = (motion::ALERT_IN, motion::ALERT_OUT);
        let alert = self.alert.clone();
        if let Some(shown) = motion::follow(&mut self.drawn_alert, alert, alerts, window, cx) {
            let faded = (shown.progress, shown.leaving);
            root = root.child(self.alert_card(shown.what, faded, edges, palette, cx));
        }
        let asked = self.consent.clone();
        if self.drawn_consent.is_none() {
            self.consent_height.set(None);
        }
        let sheet = motion::idiom().sheet;
        if let Some(shown) =
            motion::follow(&mut self.drawn_consent, asked, (sheet, sheet), window, cx)
        {
            let at = sheet_at(shown.at(), &self.consent_height, false, &edges, window);
            root = root.child(self.consent_sheet(shown.what, at, palette, cx));
        }
        root.children(strips).children(passing)
    }
}

/// Tells what runs the views of every press in the window, whatever lies over what.
fn hears_every_press() -> impl IntoElement {
    let hears = gpui_kit::canvas(
        |_, _, _| {},
        |_, _, window, _| {
            window.on_mouse_event(|_: &gpui_kit::MouseDownEvent, phase, _, _| {
                if phase == gpui_kit::DispatchPhase::Capture {
                    ducktape_host::contract::runner().person_is_here(Here::Pressed);
                }
            });
        },
    );
    hears.absolute().size_0()
}

fn going(layer: gpui_kit::Stateful<gpui_kit::Div>) -> gpui_kit::Stateful<gpui_kit::Div> {
    ducktape_host::a11y::leaving(layer).child(div().absolute().inset_0().occlude())
}

#[cfg(test)]
mod tests {
    mod account_rows;
    mod app_icon;
    mod back_swipe;
    mod ended;
    mod face;
    mod first_visit;
    mod followed;
    mod going_on;
    #[path = "https.rs"]
    mod https;
    mod intro;
    mod invites;
    mod korean;
    mod leads_in;
    mod leaving;
    mod letters;
    mod links_across_networks;
    mod lock;
    mod moved;
    mod names;
    mod network_drawer;
    mod network_page;
    mod notice;
    mod notices_tab;
    mod notifications;
    mod one_move;
    mod over_all;
    mod own_pages;
    mod pages;
    mod person_back;
    mod pressed;
    #[expect(
        clippy::disallowed_methods,
        reason = "what a view sends has whatever size it was given"
    )]
    mod rising_title;
    mod screens;
    mod tab_history;
    mod text_size;
    mod told;
    mod typing;
    mod whole_screen;
    use super::*;
    use ducktape_host::ax::held;
    use ducktape_host::runtime::Roster;
    use ducktape_host::session::{AccountState, Approving, Screen};
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{TestAppContext, VisualTestContext, WindowAppearance, point};
    use noded_client::join::Unjoined;

    const PROGRAM: &str = "phone-root-test";

    #[gpui_kit::test]
    fn first_network_home_is_measured_by_paint_not_offline_render(cx: &mut TestAppContext) {
        let (root, _, cx) = phone(cx);
        assert!(root.read_with(cx, |root, _| matches!(root.home_drawn, home::Drawn::Unseen)));
        let shared = root.read_with(cx, |root, _| root.shared.clone());
        shared.session.update(cx, |session, cx| {
            session.seed(
                ducktape_host::session::SessionState {
                    connected: true,
                    ..Default::default()
                },
                cx,
            );
        });
        root.update(cx, |_, cx| cx.notify());
        frames(cx);
        assert!(root.read_with(cx, |root, _| matches!(
            root.home_drawn,
            home::Drawn::Loading
        )));
    }

    fn english(said: Phrase) -> String {
        said.english().to_string()
    }

    /// The program on top of the stack.
    fn top(stack: &Entity<Stack>, cx: &mut VisualTestContext) -> Option<&'static str> {
        stack.read_with(cx, |stack, _| stack.top())
    }

    /// The frames the last draw asked for, delivered (and drawn): how many
    /// were asked for.
    fn frames(cx: &mut VisualTestContext) -> usize {
        let asked = cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
        asked
    }

    /// The clock past every motion under way, and the frame each asked for.
    fn run_out(cx: &mut VisualTestContext) {
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(1));
        frames(cx);
        held::passing(cx);
    }

    /// Holds the phone's windows to `docs/ax.md` when `cx`'s test ends, save one whose page a finger
    /// holds halfway, which is read where it lands.
    fn hold(cx: &mut TestAppContext) {
        held::at_the_end(cx, |window, cx| {
            let base = window.downcast::<gpui_kit::base::Root>();
            let base = base.and_then(|window| window.read(cx).ok());
            let root = base.and_then(|base| base.view().clone().downcast::<Root>().ok());
            let root = root.map(|root| root.read(cx));
            let halfway = root.is_some_and(|root| root.swipe.is_some());
            (!halfway).then(|| held::Told {
                name: "phone".into(),
                launcher: !root.is_some_and(|root| titled_by_its_view(root, cx)),
                fingers: true,
                chords: Vec::new(),
            })
        });
    }

    /// Whether what `root` shows has its heading in the program's own title row.
    fn titled_by_its_view(root: &Root, cx: &App) -> bool {
        let page = root.page(cx);
        let instance = match page {
            Page::Root(Tab::Main) => root.stack.read(cx).main().map(|(_, instance)| instance),
            Page::Root(Tab::Notifications) => {
                root.stack.read(cx).notices().map(|(_, instance)| instance)
            }
            page => page.instance(),
        };
        let seat = instance.and_then(|instance| root.shared.seats.read(cx).seat(instance));
        seat.is_some_and(|seat| match page {
            Page::Root(Tab::Notifications) => running::is_drawn(&seat, cx),
            Page::Root(_) => running::risen(&seat, cx).is_some(),
            _ => {
                let drawn = seat.read(cx).standin().is_none();
                drawn && running::holds_the_controls(&seat, cx)
            }
        })
    }

    /// `view` in a window opened as the app opens its own, with a screen reader there. What each
    /// step comes to ([`run_out`]) and what the test ends on is held to `docs/ax.md`.
    pub(in crate::shell) fn phone_window<V: Render>(
        cx: &mut TestAppContext,
        view: impl FnOnce(&mut Window, &mut Context<V>) -> V,
    ) -> (Entity<V>, &mut VisualTestContext) {
        window_of(true, cx, view)
    }

    /// A phone's window, `heard` by a screen reader from its first frame or not.
    fn window_of<V: Render>(
        heard: bool,
        cx: &mut TestAppContext,
        view: impl FnOnce(&mut Window, &mut Context<V>) -> V,
    ) -> (Entity<V>, &mut VisualTestContext) {
        hold(cx);
        cx.update(covers::bind);
        let mut shown = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            if heard {
                window.simulate_a11y();
            }
            let view = cx.new(|cx| view(window, cx));
            shown = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
                .flex()
                .flex_col()
        });
        (shown.expect("the window was built"), cx)
    }

    /// A phone's window on a network (the stack, not the join): its root,
    /// its stack, the host's entities.
    fn phone(cx: &mut TestAppContext) -> (Entity<Root>, Entity<Stack>, &mut VisualTestContext) {
        phone_of(true, cx)
    }

    /// [`phone`], `heard` by a screen reader or not.
    fn phone_of(
        heard: bool,
        cx: &mut TestAppContext,
    ) -> (Entity<Root>, Entity<Stack>, &mut VisualTestContext) {
        cx.executor().allow_parking();
        cx.update(gpui_kit::init);
        let (shared, stack) = cx.update(seated);
        shown(heard, shared, stack, cx)
    }

    fn shown(
        heard: bool,
        shared: Shared,
        stack: Entity<Stack>,
        cx: &mut TestAppContext,
    ) -> (Entity<Root>, Entity<Stack>, &mut VisualTestContext) {
        let (root, cx) = window_of(heard, cx, |window, cx| {
            Root::new(shared.clone(), stack.clone(), window, cx)
        });
        cx.update(|window, _| window.activate_window());
        shared.screen.update(cx, |screen, cx| {
            screen.set(Screen::Desk, cx);
        });
        cx.run_until_parked();
        (root, stack, cx)
    }

    fn seated(cx: &mut gpui_kit::App) -> (Shared, Entity<Stack>) {
        let shared = Shared::for_test(Default::default(), Default::default(), cx);
        let stack = cx.new(|_| Stack::default());
        let (device, registrar) = registrar(&shared, cx);
        log_on_connect(&shared, cx);
        seats_follow(&shared, &stack, cx);
        cx.set_global(Phone {
            shared: shared.clone(),
            stack: stack.clone(),
            window: None,
            waiting: Vec::new(),
            notices: Vec::new(),
            device,
            registrar,
        });
        (shared, stack)
    }

    #[gpui_kit::test]
    fn the_window_opens_on_the_network_in_hand_and_takes_what_came_while_it_opened(
        cx: &mut TestAppContext,
    ) {
        cx.executor().allow_parking();
        cx.update(gpui_kit::init);
        hold(cx);
        let there = cx.update(|cx| {
            let (shared, _) = seated(cx);
            open_window(cx);
            linked(publisher::LINKS.into(), cx);
            let net = ducktape_host::session::Net::new(
                &shared.common,
                ducktape_host::runtime::Network::new(),
                cx,
            );
            let there = Shared::of(&shared.common, &net);
            cx.global_mut::<Phone>().shared = there.clone();
            assert_eq!(cx.global::<Phone>().waiting, [publisher::LINKS]);
            there
        });
        cx.run_until_parked();
        cx.update(|cx| {
            let root = root(cx).expect("the window opened").read(cx);
            assert_eq!(root.shared.session, there.session, "the network left");
            let said = english(root.shared.toast.read(cx).standing().clone());
            assert_eq!(said, "Invalid link", "the link was lost");
            assert!(cx.global::<Phone>().waiting.is_empty());
        });
    }

    fn registrar(
        shared: &Shared,
        cx: &mut gpui_kit::App,
    ) -> (Arc<dyn push::Device>, Entity<push::Registrar>) {
        let device: Arc<dyn push::Device> = Arc::new(Unasking);
        let registrar = push::Registrar::start(shared.clone(), device.clone(), cx);
        (device, registrar)
    }

    /// This phone with a store that never answers. Its registrar asks a node nothing before that read, so what a
    /// node said of notices is what the test said, and never how fast a real connection was refused.
    struct Unasking;

    impl wake::Items for Unasking {
        fn get<'a>(&'a self, _: &'a str) -> rt::Fut<'a, Result<Option<Vec<u8>>, Phrase>> {
            Box::pin(std::future::pending())
        }

        fn change<'a>(
            &'a self,
            _: &'a str,
            _: wake::Change<'a>,
        ) -> rt::Fut<'a, Result<(), Phrase>> {
            Box::pin(std::future::pending())
        }
    }

    impl push::Device for Unasking {
        fn kind(&self) -> push::Kind {
            crate::device::Handset.kind()
        }

        fn address(&self, relay: push::RelayAt) -> rt::Fut<'static, Option<push::Address>> {
            crate::device::Handset.address(relay)
        }

        fn allowed(&self) -> push::Allowed {
            crate::device::Handset.allowed()
        }

        fn moved(&self) -> async_channel::Receiver<()> {
            crate::device::Handset.moved()
        }

        fn items(&self) -> Option<push::Kept> {
            Some(Arc::new(Unasking))
        }

        fn reads_unwoken(&self) -> bool {
            crate::device::Handset.reads_unwoken()
        }

        fn show(&self, woken: push::Woken) {
            crate::device::Handset.show(woken);
        }

        fn allow(&self) -> Option<Box<dyn Fn()>> {
            crate::device::Handset.allow()
        }
    }

    /// A swipe let go, through the window as the OS's is.
    fn let_go(root: &Entity<Root>, cx: &mut VisualTestContext) {
        cx.update(|window, cx| root.update(cx, |root, cx| root.let_go(window, cx)));
    }

    /// The stack's move under way: the page it left, whether it pops.
    fn moving(root: &Entity<Root>, cx: &mut VisualTestContext) -> Option<(Page, bool)> {
        root.read_with(cx, |root, _| {
            root.moving.map(|it| (it.left.unseated(), it.pop))
        })
    }

    /// A program opened from Home slides in over it, asking for frames only
    /// while it moves, and is gone to the still layout at its end, with no
    /// frame asked for after; a second push during a push ends the first
    /// where it was going; Back slides the program off; under Reduce Motion
    /// nothing slides (a cross-fade); the edge swipe drags the program off
    /// under the finger, springs back when let go short, and goes on from
    /// where the finger was when it is Back.
    #[gpui_kit::test]
    fn the_stack_moves_while_it_changes_and_never_after(cx: &mut TestAppContext) {
        let (root, stack, cx) = phone(cx);
        let for_the_joins_caret = frames(cx);
        assert!(for_the_joins_caret <= 1, "{for_the_joins_caret} frames");
        assert_eq!(frames(cx), 0, "a still window asked for a frame");

        // where Home is drawn, if it is: its filter field (opened here), the
        // one element the kit's test support observes there
        root.update(cx, |root, _| root.filtering = true);
        let search = root.read_with(cx, |root, _| root.search.entity_id().as_u64());
        let home = |cx: &mut VisualTestContext| {
            cx.update(|window, cx| {
                ducktape_host::render::draw_frame(window, cx);
                let field = gpui_kit::ElementId::NamedInteger("input".into(), search);
                window.try_find(field).map(|it| it.bounds())
            })
        };
        let still = home(cx).expect("Home drawn");
        root.update(cx, |root, cx| root.open(PROGRAM, cx));
        cx.run_until_parked();
        assert_eq!(moving(&root, cx), Some((Page::Root(Tab::Home), false)));
        assert!(frames(cx) > 0, "a push asked for no frame");
        cx.executor()
            .advance_clock(motion::idiom().push.duration / 4);
        assert!(frames(cx) > 0, "a push under way asked for no frame");
        assert!(moving(&root, cx).is_some(), "the push ended early");
        let under = home(cx).expect("Home drawn under the push");
        assert!(
            under.left() < still.left(),
            "Home is not moving left under it"
        );
        cx.executor().advance_clock(motion::idiom().push.duration);
        frames(cx);
        assert_eq!(moving(&root, cx), None, "the push outlived its motion");
        assert_eq!(frames(cx), 0, "a frame asked for after the push ended");
        assert_eq!(home(cx), None, "Home still drawn under the program");

        // Back: the program slides off and Home lands exactly where it was
        root.update(cx, |root, cx| root.back(cx));
        cx.run_until_parked();
        assert_eq!(moving(&root, cx), Some((Page::Program(PROGRAM, 0), true)));
        cx.executor()
            .advance_clock(motion::idiom().push.duration / 4);
        frames(cx);
        let coming = home(cx).expect("Home drawn under the pop");
        assert!(
            coming.left() < still.left(),
            "Home is not coming from the left"
        );
        run_out(cx);
        assert_eq!(home(cx), Some(still), "the pop ended off the still layout");
        assert_eq!(frames(cx), 0, "a frame asked for after the pop ended");

        // a second push during the first: from the page the first was going to
        root.update(cx, |root, cx| root.open("phone-root-second", cx));
        root.update(cx, |root, cx| root.open("phone-root-third", cx));
        cx.run_until_parked();
        assert_eq!(
            moving(&root, cx),
            Some((Page::Program("phone-root-second", 0), false))
        );
        run_out(cx);

        root.update(cx, |root, cx| root.back(cx));
        cx.run_until_parked();
        assert_eq!(top(&stack, cx), Some("phone-root-second"));
        assert_eq!(
            moving(&root, cx),
            Some((Page::Program("phone-root-third", 0), true)),
            "Back did not slide the program off"
        );
        run_out(cx);
        assert_eq!(frames(cx), 0, "a frame asked for after the pop ended");

        root.update(cx, |root, cx| root.go_to(Tab::Home, cx));
        cx.run_until_parked();
        assert_eq!(
            moving(&root, cx),
            Some((Page::Program("phone-root-second", 0), true))
        );
        run_out(cx);

        cx.update(|_, cx| cx.set_reduce_motion(true));
        root.update(cx, |root, cx| root.open(PROGRAM, cx));
        let (fade, slide) = root.read_with(cx, |root, _| {
            let moving = root.moving.expect("no move under Reduce Motion");
            (moving.tween.motion, moving.slide)
        });
        assert_eq!(fade, motion::FADE, "Reduce Motion kept the slide's motion");
        assert_eq!((slide.over, slide.under, slide.dim), (0., 0., 0.));
        root.update(cx, |root, cx| root.drag(40., 0., cx));
        assert!(
            root.read_with(cx, |root, _| root.dragged.is_none()),
            "a drag followed under Reduce Motion"
        );
        run_out(cx);
        cx.update(|_, cx| cx.set_reduce_motion(false));
        cx.run_until_parked();

        let width = root.read_with(cx, |root, _| root.width);
        assert!(width > 0.);
        root.update(cx, |root, cx| root.drag(width / 4., 0., cx));
        cx.run_until_parked();
        assert_eq!(
            frames(cx),
            0,
            "a drag asks for no frame: the finger moves it"
        );
        assert!(
            home(cx).expect("Home under the finger").left() < still.left(),
            "Home is not under the program, to the left"
        );
        root.update(cx, |root, cx| root.drag_cancelled(cx));
        cx.run_until_parked();
        let back = root.read_with(cx, |root, _| {
            root.moving.map(|it| (it.left, it.pop, it.tween.from))
        });
        assert_eq!(
            back,
            Some((Page::Root(Tab::Home), false, 0.75)),
            "let go short"
        );
        assert_eq!(top(&stack, cx), Some(PROGRAM), "a drag let go short popped");
        run_out(cx);

        root.update(cx, |root, cx| root.drag(width / 2., 0., cx));
        root.update(cx, |root, cx| root.back(cx));
        cx.run_until_parked();
        let off = root.read_with(cx, |root, _| {
            root.moving
                .map(|it| (it.left.unseated(), it.pop, it.tween.from))
        });
        assert_eq!(
            off,
            Some((Page::Program(PROGRAM, 0), true, 0.5)),
            "Back from a drag"
        );
        assert_eq!(top(&stack, cx), None);
        run_out(cx);
        assert_eq!(frames(cx), 0);

        // a swipe begun during a push leaves it be; Back during it turns it
        // back from where it is
        root.update(cx, |root, cx| root.open(PROGRAM, cx));
        cx.run_until_parked();
        cx.executor()
            .advance_clock(motion::idiom().push.duration / 8);
        frames(cx);
        root.update(cx, |root, cx| root.drag(10., 0., cx));
        assert_eq!(
            root.read_with(cx, |root, _| (root.dragged, root.moving.is_some())),
            (None, true),
            "a swipe took over a push"
        );
        let pushed = root.read_with(cx, |root, cx| {
            root.moving.map(|it| it.tween.at(motion::now(cx)))
        });
        let pushed = pushed.expect("a push under way");
        assert!(0. < pushed && pushed < 1., "{pushed}");
        root.update(cx, |root, cx| root.back(cx));
        cx.run_until_parked();
        let back = root.read_with(cx, |root, _| {
            root.moving
                .map(|it| (it.left.unseated(), it.pop, it.tween.from))
        });
        assert_eq!(
            back,
            Some((Page::Program(PROGRAM, 0), true, 1. - pushed)),
            "Back during a push jumped"
        );
        run_out(cx);
        assert_eq!(frames(cx), 0);
    }

    /// A sheet slides up and stays up asking for no frame; closed, it goes
    /// down as it was drawn and is dropped at the end, with no frame asked
    /// for after; the alert, a failure and what was done come and go the same way.
    #[gpui_kit::test]
    fn the_overlays_come_and_go_and_then_stay_still(cx: &mut TestAppContext) {
        let (root, _, cx) = phone(cx);
        let sheet = |cx: &mut VisualTestContext| {
            root.read_with(cx, |root, _| {
                root.drawn_sheet.as_ref().map(|it| (it.what, it.leaving))
            })
        };
        root.update(cx, |root, cx| root.show(Sheet::Notifications(PROGRAM), cx));
        cx.run_until_parked();
        let up = Sheet::Notifications(PROGRAM);
        assert_eq!(sheet(cx), Some((up, false)));
        assert!(frames(cx) > 0, "a sheet coming asked for no frame");
        run_out(cx);
        assert_eq!(sheet(cx), Some((up, false)));
        assert_eq!(frames(cx), 0, "a sheet up asked for a frame");

        root.update(cx, |root, cx| root.close_sheet(cx));
        cx.run_until_parked();
        assert_eq!(sheet(cx), Some((up, true)), "a sheet went at once");
        assert!(frames(cx) > 0);
        run_out(cx);
        assert_eq!(sheet(cx), None, "a sheet gone is still drawn");
        assert_eq!(frames(cx), 0, "a frame asked for after the sheet went");

        // Back while a sheet still comes up turns it back from where it is
        root.update(cx, |root, cx| root.show(Sheet::Notifications(PROGRAM), cx));
        cx.run_until_parked();
        cx.executor()
            .advance_clock(motion::idiom().sheet.duration / 8);
        frames(cx);
        let coming = root.read_with(cx, |root, cx| {
            root.drawn_sheet
                .as_ref()
                .map(|it| it.tween.at(motion::now(cx)))
        });
        let coming = coming.expect("a sheet coming");
        assert!(0. < coming && coming < 1., "{coming}");
        root.update(cx, |root, cx| root.back(cx));
        cx.run_until_parked();
        let going = root.read_with(cx, |root, _| {
            root.drawn_sheet
                .as_ref()
                .map(|it| (it.leaving, it.tween.from))
        });
        assert_eq!(going, Some((true, coming)), "Back made the sheet jump");
        run_out(cx);
        assert_eq!(sheet(cx), None);

        root.update(cx, |root, cx| {
            root.alert(Phrase::as_is("Another network"), Phrase::as_is("x"), cx)
        });
        cx.run_until_parked();
        assert!(frames(cx) > 0, "an alert coming asked for no frame");
        root.update(cx, |root, cx| root.back(cx));
        cx.run_until_parked();
        let leaving = root.read_with(cx, |root, _| root.drawn_alert.as_ref().map(|it| it.leaving));
        assert_eq!(leaving, Some(true), "the alert went at once");
        run_out(cx);
        assert!(root.read_with(cx, |root, _| root.drawn_alert.is_none()));
        assert_eq!(frames(cx), 0);

        let shared = root.read_with(cx, |root, _| root.shared.clone());
        shared
            .toast
            .update(cx, |toast, cx| toast.failed(Phrase::as_is("No"), cx));
        cx.run_until_parked();
        assert!(frames(cx) > 0, "a notice coming asked for no frame");
        run_out(cx);
        assert_eq!(frames(cx), 0, "a notice up asked for a frame");
        shared.toast.update(cx, |toast, cx| toast.dismiss(cx));
        cx.run_until_parked();
        assert!(
            cx.debug_bounds("notice").is_some(),
            "the notice went at once"
        );
        run_out(cx);
        assert!(cx.debug_bounds("notice").is_none());
        assert_eq!(frames(cx), 0, "a frame asked for after the notice went");
    }

    /// The account this phone holds, seeded, with what Add a device found:
    /// the joining key's fingerprint (`approve`), and the request itself
    /// when `found`.
    fn seed_found(shared: &Shared, approve: Option<&str>, found: bool, cx: &mut VisualTestContext) {
        let key = vec![7; 32];
        let state = ducktape_host::session::AccountState {
            account: Some(Some((9, "ada".into()))),
            approve: approve.map_or_else(Approving::default, |print| {
                Approving::Found(print.into(), Some(Unjoined::Unread))
            }),
            ..Default::default()
        };
        let request = found.then(|| ducktape_host::session::tests::join_request(key));
        shared
            .account
            .update(cx, |account, cx| account.seed(state, None, request, cx));
    }

    fn approve_state(
        shared: &Shared,
        cx: &mut VisualTestContext,
    ) -> ducktape_host::session::AccountState {
        shared
            .account
            .read_with(cx, |account, _| account.get().clone())
    }

    /// Add a device over the Account tab, as its row opens it.
    fn show_approve(root: &Entity<Root>, cx: &mut VisualTestContext) {
        cx.update(|window, cx| root.update(cx, |root, cx| root.show_approve(window, cx)));
        run_out(cx);
    }

    /// Add a network over the Settings tab, as its row opens it.
    fn show_switch(root: &Entity<Root>, cx: &mut VisualTestContext) {
        cx.update(|window, cx| root.update(cx, |root, cx| root.show_switch(window, cx)));
        run_out(cx);
    }

    /// A press in the middle of what `id` names, and its motion run out.
    fn click(id: &'static str, cx: &mut VisualTestContext) {
        let at = cx.debug_bounds(id).expect(id);
        cx.simulate_click(at.center(), gpui_kit::Modifiers::none());
        run_out(cx);
    }

    /// The sheet up, and whether it is going.
    fn sheet_up(root: &Entity<Root>, cx: &mut VisualTestContext) -> (Option<Sheet>, bool) {
        root.read_with(cx, |root, _| {
            let going = root.drawn_sheet.as_ref().is_some_and(|shown| shown.leaving);
            (root.sheet, going)
        })
    }

    /// A finger on the sheet, 10 under the panel's top edge, that moves by
    /// each of `steps` and lets go: `gap` before each, and each drawn.
    fn pan(steps: &[f32], gap: std::time::Duration, cx: &mut VisualTestContext) {
        use gpui_kit::{TouchEvent, TouchId, TouchPhase};
        let panel = cx.debug_bounds("sheet").expect("a sheet up");
        let finger = |phase, position, cx: &mut VisualTestContext| {
            cx.simulate_event(TouchEvent {
                id: TouchId(1),
                phase,
                position,
                predicted_position: None,
                force: None,
                ..Default::default()
            });
        };
        let mut at = point(panel.center().x, panel.top() + px(10.));
        finger(TouchPhase::Started, at, cx);
        for &step in steps {
            cx.executor().advance_clock(gap);
            at.y += px(step);
            finger(TouchPhase::Moved, at, cx);
            frames(cx);
        }
        cx.executor().advance_clock(gap);
        finger(TouchPhase::Ended, at, cx);
        cx.run_until_parked();
    }

    #[gpui_kit::test]
    fn what_a_finger_turns_or_picks_in_settings_is_felt_until_haptics_are_off(
        cx: &mut TestAppContext,
    ) {
        use ducktape_host::contract::testing::haptics_played_for_test;
        use view_wire::methods::Haptic::{Failed, Touch};
        let _perf = ducktape_host::perf::off_for_test();
        let (root, _stack, cx) = phone(cx);
        let prefs = root.read_with(cx, |root, _| root.shared.prefs.clone());
        let first = ducktape_host::haptics::Haptics::default();
        prefs.update(cx, |prefs, cx| prefs.set_haptics(first, cx));
        cx.simulate_resize(gpui_kit::size(px(390.), px(3000.)));
        click("tab/account", cx);
        haptics_played_for_test();
        click("account/debug", cx);
        click("account/debug", cx);
        assert_eq!(haptics_played_for_test(), [Touch; 2]);
        click("appearance/dark", cx);
        click("appearance/dark", cx);
        assert_eq!(haptics_played_for_test(), [Touch; 2]);
        for _ in ["picked", "pressed again"] {
            root.update(cx, |root, cx| root.show(Sheet::Notifications(PROGRAM), cx));
            run_out(cx);
            click("sheet/notifications/block", cx);
            assert_eq!(haptics_played_for_test(), [Touch], "it closes either way");
            run_out(cx);
        }
        root.read_with(cx, |root, _| root.shared.toast.clone())
            .update(cx, |toast, cx| toast.failed(Phrase::as_is("No"), cx));
        run_out(cx);
        assert_eq!(haptics_played_for_test(), [Failed]);
        assert!(cx.debug_bounds("account/haptics/murmur").is_some());
        click("account/haptics", cx);
        assert!(haptics_played_for_test().is_empty(), "off as it turned");
        assert!(cx.debug_bounds("account/haptics").is_some());
        assert!(cx.debug_bounds("account/haptics/murmur").is_none());
        click("account/haptics", cx);
        assert_eq!(haptics_played_for_test(), [Touch]);
    }

    #[gpui_kit::test]
    fn a_press_and_a_swipe_that_goes_are_felt_once_and_one_that_springs_back_is_not(
        cx: &mut TestAppContext,
    ) {
        use ducktape_host::contract::testing::haptics_played_for_test as felt;
        let (root, stack, cx) = phone(cx);
        let prefs = root.read_with(cx, |root, _| root.shared.prefs.clone());
        let first = ducktape_host::haptics::Haptics::default();
        prefs.update(cx, |prefs, cx| prefs.set_haptics(first, cx));
        run_out(cx);
        felt();
        click("tab/account", cx);
        assert_eq!(felt(), [Haptic::Touch]);
        click("tab/account", cx);
        assert_eq!(felt(), [Haptic::Touch], "shown already, and pressed");
        root.update(cx, |root, cx| _ = root.open(PROGRAM, cx));
        run_out(cx);
        assert!(felt().is_empty(), "nobody pressed");
        let swiped = |share: f32, cx: &mut VisualTestContext| {
            let width = root.read_with(cx, |root, _| root.width);
            root.update(cx, |root, cx| root.drag(width * share, 0., cx));
            cx.run_until_parked();
            let_go(&root, cx);
            run_out(cx);
        };
        swiped(0.25, cx);
        assert_eq!(top(&stack, cx), Some(PROGRAM));
        assert!(felt().is_empty(), "it sprang back");
        swiped(0.75, cx);
        assert_eq!(top(&stack, cx), None);
        assert_eq!(felt(), [Haptic::Touch]);
        let up = Sheet::Notifications(PROGRAM);
        root.update(cx, |root, cx| root.show(up, cx));
        run_out(cx);
        let slow = std::time::Duration::from_millis(200);
        pan(&[20.], slow, cx);
        assert!(felt().is_empty(), "the sheet sprang back");
        let height = root.read_with(cx, |root, _| root.sheet_height.get());
        let height = f32::from(height.expect("the sheet laid out"));
        pan(&[height * 0.75], slow, cx);
        run_out(cx);
        assert_eq!(sheet_up(&root, cx).0, None);
        assert_eq!(felt(), [Haptic::Touch]);
    }

    #[gpui_kit::test]
    fn a_view_allowed_the_camera_is_on_the_account_tab_until_it_is_removed(
        cx: &mut TestAppContext,
    ) {
        use ducktape_host::runtime::devices::{Device, Grantee, grants};
        let (root, _, cx) = phone(cx);
        let shared = root.read_with(cx, |root, _| root.shared.clone());
        let chain = shared
            .session
            .read_with(cx, |session, _| session.get().chain.clone());
        let huddle = Grantee {
            chain,
            program: "huddle".into(),
        };
        let elsewhere = Grantee {
            chain: "elsewhere#1".into(),
            program: "speech".into(),
        };
        let camera = std::collections::BTreeSet::from([Device::Camera]);
        grants().allow(&elsewhere, &camera);
        run_out(cx);
        cx.simulate_resize(gpui_kit::size(px(390.), px(4000.)));
        click("tab/account", cx);
        assert!(
            cx.debug_bounds("account/devices").is_none(),
            "a section with nothing of this network's in it"
        );
        grants().allow(&huddle, &camera);
        run_out(cx);
        assert!(cx.debug_bounds("account/devices").is_some());
        assert!(cx.debug_bounds("account/devices/speech").is_none());
        click("account/devices/huddle", cx);
        assert_eq!(grants().listed(), vec![(elsewhere, camera)]);
        assert!(cx.debug_bounds("account/devices/huddle").is_none());
        assert!(
            cx.debug_bounds("account/devices").is_some(),
            "the section went from under the finger"
        );
        click("tab/home", cx);
        click("tab/account", cx);
        assert!(cx.debug_bounds("account/devices").is_none());
        assert!(cx.debug_bounds("account/version").is_some());
    }

    /// The Account tab is one page: picked, it is the root on screen with
    /// nothing pushed over it, its sections drawn under the big title down
    /// to the version at the foot; Add a device only while this phone holds
    /// an account. Add a device opens its sheet over the tab with nothing
    /// the last one found, Add a network its own; Back closes each, back
    /// to the tab. A view asking for the reader's account (a header's
    /// avatar) picks the tab too, the program left open where it was.
    #[gpui_kit::test]
    fn the_account_tab_is_one_page_and_its_two_typing_rows_open_sheets(cx: &mut TestAppContext) {
        let (root, stack, cx) = phone(cx);
        let shared = root.read_with(cx, |root, _| root.shared.clone());
        let shown = |cx: &mut VisualTestContext| {
            root.read_with(cx, |root, cx| (root.sheet, root.page(cx), root.pages.len()))
        };
        let account = (None, Page::Root(Tab::Account), 0);
        click("tab/account", cx);
        assert_eq!(shown(cx), account, "the Account tab");
        for id in [
            "account/phone",
            "account/key-storage",
            "account/add-network",
            "appearance/system",
            "appearance/light",
            "appearance/dark",
            "account/haptics",
            "account/debug",
            "account/privacy",
            "account/version",
        ] {
            assert!(cx.debug_bounds(id).is_some(), "{id} not on the tab");
        }
        assert!(
            cx.debug_bounds("account/add-device").is_none(),
            "Add a device with no account to approve for"
        );
        assert!(
            cx.debug_bounds("account/face").is_none(),
            "a face with no account to wear it"
        );
        let title = cx.debug_bounds("account/title").expect("the title");
        assert_eq!(
            title.left(),
            px(look::GUTTER),
            "something stands where the face of an account would"
        );
        assert!(
            cx.debug_bounds("account/share-log").is_none(),
            "a build that keeps no log offers to share it"
        );
        seed_found(&shared, Some("A1F3 09C2"), false, cx);
        run_out(cx);
        assert!(
            cx.debug_bounds("account/face").is_some(),
            "the account wears no face made from its name"
        );
        for (row, sheet) in [
            ("account/add-device", Sheet::AddDevice),
            ("account/add-network", Sheet::Switch),
        ] {
            click(row, cx);
            assert_eq!(
                shown(cx),
                (Some(sheet), Page::Root(Tab::Account), 0),
                "{row}"
            );
            if sheet == Sheet::AddDevice {
                let state = approve_state(&shared, cx);
                assert_eq!(
                    state.approve,
                    Approving::default(),
                    "Add a device opened on the last one's find"
                );
            }
            root.update(cx, |root, cx| root.back(cx));
            run_out(cx);
            assert_eq!(shown(cx), account, "Back from {row}");
        }

        click("tab/home", cx);
        root.update(cx, |root, cx| _ = root.open(PROGRAM, cx));
        run_out(cx);
        let asked = SeatsEvent::Show(PROGRAM, 0, view_wire::methods::Place::Account);
        cx.update(|window, cx| root.update(cx, |root, cx| root.seats_said(&asked, window, cx)));
        run_out(cx);
        assert_eq!(shown(cx), account, "a view's avatar");
        let open = stack.read_with(cx, |stack, _| {
            (stack.top(), stack.instance(PROGRAM).is_some())
        });
        assert_eq!(open, (None, true), "the program was not left open");
    }

    #[gpui_kit::test]
    fn a_views_add_a_device_opens_the_add_a_device_sheet(cx: &mut TestAppContext) {
        let (root, _, cx) = phone(cx);
        let asked = SeatsEvent::Show(PROGRAM, 0, view_wire::methods::Place::AddDevice);
        cx.update(|window, cx| root.update(cx, |root, cx| root.seats_said(&asked, window, cx)));
        run_out(cx);
        assert_eq!(sheet_up(&root, cx), (Some(Sheet::AddDevice), false));
    }

    /// Add a device asks for the code, Next and Cancel under it, until the
    /// host found the joining key; then it shows that key's fingerprint
    /// and Approve.
    #[gpui_kit::test]
    fn add_a_device_shows_the_fingerprint_once_the_host_found_the_key(cx: &mut TestAppContext) {
        let (root, _, cx) = phone(cx);
        let shared = root.read_with(cx, |root, _| root.shared.clone());
        let drawn = |id: &'static str, cx: &mut VisualTestContext| cx.debug_bounds(id).is_some();
        show_approve(&root, cx);
        assert!(drawn("approve/next", cx) && drawn("approve/cancel", cx));
        assert!(
            !drawn("approve/fingerprint", cx),
            "a fingerprint before a find"
        );
        seed_found(&shared, Some("A1F3 09C2"), true, cx);
        run_out(cx);
        assert!(drawn("approve/fingerprint", cx) && drawn("approve/confirm", cx));
        assert!(
            !drawn("approve/next", cx),
            "the code step under the fingerprint"
        );
        assert_eq!(sheet_up(&root, cx), (Some(Sheet::AddDevice), false));
    }

    /// Add a device closed by a press on the scrim, Back, a drag down,
    /// Cancel or a program opened over it forgets what it found: Approve
    /// after it asks nothing of the host.
    #[gpui_kit::test]
    fn add_a_device_closed_any_way_forgets_what_it_found(cx: &mut TestAppContext) {
        let (root, _, cx) = phone(cx);
        let shared = root.read_with(cx, |root, _| root.shared.clone());
        type Leave = fn(&Entity<Root>, &mut VisualTestContext);
        let ways: [(&str, Leave); 5] = [
            ("the scrim", |_, cx| {
                let panel = cx.debug_bounds("sheet").expect("the sheet");
                let over = point(panel.center().x, panel.top() - px(40.));
                cx.simulate_click(over, gpui_kit::Modifiers::none());
            }),
            ("Back", |root, cx| root.update(cx, |root, cx| root.back(cx))),
            ("a drag down", |_, cx| {
                pan(&[40., 300.], std::time::Duration::from_millis(16), cx)
            }),
            ("Cancel", |_, cx| click("approve/cancel", cx)),
            ("a program opened", |root, cx| {
                root.update(cx, |root, cx| _ = root.open(PROGRAM, cx))
            }),
        ];
        for (way, leave) in ways {
            show_approve(&root, cx);
            seed_found(&shared, Some("A1F3 09C2"), true, cx);
            run_out(cx);
            leave(&root, cx);
            run_out(cx);
            assert_eq!(
                sheet_up(&root, cx),
                (None, false),
                "{way} left the sheet up"
            );
            shared
                .account
                .update(cx, |account, cx| account.approve_confirm(cx));
            let state = approve_state(&shared, cx);
            assert_eq!(
                state.approve,
                Approving::default(),
                "{way} kept the fingerprint"
            );
            assert!(!state.busy, "{way} kept the request: Approve signed it");
        }
    }

    #[gpui_kit::test]
    fn the_new_device_joining_is_said_in_the_sheet_until_it_is_closed(cx: &mut TestAppContext) {
        let (root, _, cx) = phone(cx);
        let shared = root.read_with(cx, |root, _| root.shared.clone());
        show_approve(&root, cx);
        seed_found(&shared, Some("A1F3 09C2"), true, cx);
        run_out(cx);
        let mut sent = approve_state(&shared, cx);
        sent.approve = Approving::Sent("A1F3 09C2".into());
        shared
            .account
            .update(cx, |account, cx| account.seed(sent, None, None, cx));
        run_out(cx);
        assert_eq!(
            sheet_up(&root, cx),
            (Some(Sheet::AddDevice), false),
            "it closed with the new device still outside"
        );
        for id in ["approve/fingerprint", "approve/waiting", "approve/again"] {
            assert!(cx.debug_bounds(id).is_some(), "{id} not drawn");
        }
        shared
            .account
            .update(cx, |account, cx| account.approve_done(Ok(()), cx));
        run_out(cx);
        assert_eq!(sheet_up(&root, cx), (Some(Sheet::AddDevice), false));
        assert!(
            cx.debug_bounds("approve/added").is_some(),
            "nothing says that the new device is in"
        );
        assert!(cx.debug_bounds("approve/fingerprint").is_none());
        click("approve/cancel", cx);
        run_out(cx);
        assert_eq!(sheet_up(&root, cx), (None, false));
        assert_eq!(approve_state(&shared, cx).approve, Approving::default());
    }

    /// What the person does: Account tab, Add a device, a code typed into
    /// its field (the keys in it as the sheet opens) and Next; the host is
    /// asked, and its refusal shows under the field in the sheet until the
    /// next keystroke; return asks again.
    #[gpui_kit::test]
    fn a_code_typed_and_next_asks_the_host_and_its_refusal_shows_under_the_field(
        cx: &mut TestAppContext,
    ) {
        use join::tests::until;
        const REFUSED: &str = "A code is 8 letters and digits, like KQ4M-9XPT.";
        let (root, _, cx) = phone(cx);
        let shared = root.read_with(cx, |root, _| root.shared.clone());
        let error = |cx: &mut VisualTestContext| {
            let approve = approve_state(&shared, cx).approve;
            approve
                .why()
                .map_or_else(String::new, |why| english(noded_client::join::said(why)))
        };
        seed_found(&shared, None, false, cx);
        click("tab/account", cx);
        click("account/add-device", cx);
        cx.simulate_input("KQ4M");
        let typed = root.read_with(cx, |root, cx| root.code.read(cx).value().to_string());
        assert_eq!(typed, "KQ4M", "the keys were not in the field");
        click("approve/next", cx);
        until(cx, |cx| !error(cx).is_empty());
        assert_eq!(error(cx), REFUSED);
        run_out(cx);
        assert!(
            cx.debug_bounds("approve/code/problem").is_some(),
            "the refusal was not under the field"
        );
        assert_eq!(sheet_up(&root, cx), (Some(Sheet::AddDevice), false));
        cx.simulate_input("9");
        assert_eq!(error(cx), "", "a keystroke left the refusal up");
        cx.simulate_keystrokes("enter");
        until(cx, |cx| !error(cx).is_empty());
        assert_eq!(error(cx), REFUSED, "return asked nothing");
    }

    /// A finger drags a sheet: held, it is drawn where the finger has it;
    /// let go short and slowly it springs back up from there; let go past
    /// half its height it goes on down from there and closes, and so does
    /// a short quick flick. A pan begun upward leaves it be; under Reduce
    /// Motion nothing follows the finger, and a release that goes closes
    /// it all the same.
    #[gpui_kit::test]
    fn a_sheet_dragged_down_past_half_closes_and_a_short_drag_springs_back(
        cx: &mut TestAppContext,
    ) {
        use std::time::Duration;
        let (root, _, cx) = phone(cx);
        let up = Sheet::Notifications(PROGRAM);
        let show = |cx: &mut VisualTestContext| {
            root.update(cx, |root, cx| root.show(up, cx));
            run_out(cx);
        };
        let tween = |cx: &mut VisualTestContext| {
            root.read_with(cx, |root, _| {
                root.drawn_sheet
                    .as_ref()
                    .map(|it| (it.tween.from, it.tween.to))
            })
        };
        let slow = Duration::from_millis(200);
        show(cx);
        let height = root.read_with(cx, |root, _| root.sheet_height.get());
        let height = f32::from(height.expect("the sheet laid out"));
        let top = cx.debug_bounds("sheet").expect("the sheet").top();
        // a short slow drag: under the finger while held, then back up
        pan(&[20.], slow, cx);
        assert_eq!(
            sheet_up(&root, cx),
            (Some(up), false),
            "a short drag closed it"
        );
        let (from, to) = tween(cx).expect("the sheet");
        assert_eq!(to, 1., "it did not spring back");
        assert!(
            (from - (1. - 20. / height)).abs() < 1e-3,
            "{from}: not from the finger"
        );
        run_out(cx);
        assert_eq!(cx.debug_bounds("sheet").map(|it| it.top()), Some(top));

        let held = |cx: &mut VisualTestContext| root.read_with(cx, |root, cx| root.sheet_held(cx));
        let at = cx.debug_bounds("sheet").expect("the sheet");
        let start = point(at.center().x, at.top() + px(10.));
        let step = |step: f32, touch_phase, cx: &mut VisualTestContext| {
            cx.simulate_event(gpui_kit::ScrollEvent {
                position: start,
                delta: gpui_kit::ScrollDelta::Pixels(point(px(0.), px(step))),
                modifiers: gpui_kit::Modifiers::none(),
                touch_phase,
                source: gpui_kit::ScrollSource::Touch,
            });
            frames(cx);
        };
        step(30., gpui_kit::TouchPhase::Started, cx);
        step(30., gpui_kit::TouchPhase::Moved, cx);
        let moved = cx.debug_bounds("sheet").expect("the sheet").top();
        assert_eq!(moved, top + px(60.), "the sheet is not under the finger");
        assert!(held(cx).is_some());
        step(0., gpui_kit::TouchPhase::Cancelled, cx);
        assert_eq!(held(cx), None);
        assert_eq!(
            sheet_up(&root, cx),
            (Some(up), false),
            "a cancelled drag closed it"
        );
        run_out(cx);

        // past half: closed, going on down from where it was left
        pan(&[height * 0.3, height * 0.3], slow, cx);
        assert_eq!(sheet_up(&root, cx), (None, true), "past half kept it");
        let (from, to) = tween(cx).expect("the sheet going");
        assert_eq!(to, 0.);
        assert!((from - 0.4).abs() < 1e-3, "{from}: not from the finger");
        run_out(cx);
        assert_eq!(sheet_up(&root, cx), (None, false));

        // a short quick flick closes it too
        show(cx);
        pan(&[10., 10.], Duration::from_millis(16), cx);
        assert_eq!(sheet_up(&root, cx), (None, true), "a flick kept it");
        run_out(cx);

        // a pan begun upward is not a drag, even come back down past half
        show(cx);
        pan(&[-40., height * 0.9], slow, cx);
        assert_eq!(
            sheet_up(&root, cx),
            (Some(up), false),
            "an upward pan closed it"
        );

        cx.update(|_, cx| cx.set_reduce_motion(true));
        step(20., gpui_kit::TouchPhase::Started, cx);
        assert_eq!(held(cx), None, "the sheet followed under Reduce Motion");
        assert_eq!(cx.debug_bounds("sheet").map(|it| it.top()), Some(top));
        step(0., gpui_kit::TouchPhase::Cancelled, cx);
        pan(&[height * 0.6], slow, cx);
        frames(cx);
        let fade = root.read_with(cx, |root, _| {
            root.drawn_sheet.as_ref().map(|it| it.tween.motion)
        });
        assert_eq!(sheet_up(&root, cx).0, None, "a release past half kept it");
        assert_eq!(
            fade,
            Some(motion::FADE),
            "it did not fade under Reduce Motion"
        );
    }

    /// The join takes the sheet with it: a switch landing on a network
    /// with no account for this phone shows the join whole, and back on a
    /// network no sheet comes sliding off the stack.
    #[gpui_kit::test]
    fn the_join_takes_the_sheet_with_it(cx: &mut TestAppContext) {
        let (root, _, cx) = phone(cx);
        let shared = root.read_with(cx, |root, _| root.shared.clone());
        show_switch(&root, cx);
        let step = ducktape_host::session::AccountStep::Name;
        shared.screen.update(cx, |screen, cx| {
            screen.set(Screen::Account { step }, cx);
        });
        run_out(cx);
        assert_eq!(
            sheet_up(&root, cx),
            (None, false),
            "the sheet stayed over the join"
        );
        shared.screen.update(cx, |screen, cx| {
            screen.set(Screen::Desk, cx);
        });
        frames(cx);
        assert!(cx.debug_bounds("sheet").is_none(), "a sheet came back");
    }

    #[gpui_kit::test]
    fn a_pushed_notice_is_one_row_in_the_notifications_tab(cx: &mut TestAppContext) {
        use ducktape_host::session::SessionState;
        let (root, _, cx) = phone(cx);
        let shared = root.read_with(cx, |root, _| root.shared.clone());
        ducktape_host::runtime::seat_for_test(&shared.net.network, PROGRAM, 320);
        shared.rail.update(cx, |rail, cx| {
            rail.read_off(Roster::listing(&[PROGRAM]), cx)
        });
        let shown = |chain: &str, title: &str, at: i64, front: bool, cx: &mut VisualTestContext| {
            // a pushed notice as the Wake extension left it in the OS's list
            let payload = serde_json::json!({
                "aps": { "alert": { "loc-key": "NOTIFICATION" } }, "wake": "",
                "kind": "notice", "chain": chain, "program": PROGRAM, "id": format!("{chain}/7"),
                "tag": format!("{PROGRAM}/room"), "title": title, "body": "said", "link": "",
            });
            // opened from the OS: the one at 101
            let opened = at == 101;
            let notice = crate::os::OsNotice::of(&payload.to_string(), at, front, opened);
            cx.update(|_, cx| os_notice(notice.expect("a notice"), cx));
            run_out(cx);
        };
        let rows = |cx: &mut VisualTestContext| {
            let entries = shared
                .notifications
                .read_with(cx, |it, _| it.rows_where(|_| true));
            let rows = entries
                .iter()
                .map(|entry| (entry.title.clone(), entry.tag.clone(), entry.at, entry.read));
            rows.collect::<Vec<_>>()
        };
        shown("garage#1", "Hello", 100, false, cx);
        assert_eq!(rows(cx), [], "logged before its chain's log was open");

        shared.session.update(cx, |session, cx| {
            let state = SessionState {
                connected: true,
                chain: "garage#1".into(),
                ..Default::default()
            };
            session.seed(state, cx);
        });
        shared.net.network.bind_for_test("garage#1");
        run_out(cx);
        let hello = ("Hello".to_owned(), "room".to_owned(), 100, false);
        assert_eq!(rows(cx), std::slice::from_ref(&hello));
        shown("garage#1", "Hello", 100, false, cx);
        assert_eq!(
            rows(cx),
            [hello],
            "the OS's list read again logged it again"
        );
        assert!(cx.update(|window, _| window.try_find("tab/notifications/dot").is_some()));

        shown("garage#1", "Hello", 101, false, cx);
        assert!(rows(cx)[0].3, "opened from the OS, and still unread");
        assert!(
            cx.update(|window, _| window.try_find("tab/notifications/dot").is_none()),
            "the dot went with the row read"
        );

        shown("garage#1", "In front", 200, true, cx);
        shown("other#2", "Elsewhere", 200, false, cx);
        // the OS's list handed over again while it waits
        shown("other#2", "Elsewhere", 200, false, cx);
        let read = ("Hello".to_owned(), "room".to_owned(), 100, true);
        assert_eq!(rows(cx), [read], "logged one this phone's run decides");
        let waiting = cx.update(|_, cx| cx.global::<Phone>().notices.clone());
        assert_eq!(
            waiting.len(),
            1,
            "the other chain's did not wait, or waited twice"
        );
    }

    fn sidebar_role(shared: &Shared, program: &'static str, cx: &mut VisualTestContext) {
        fills(shared, ducktape_host::runtime::slot::ROLE, program, cx);
    }

    /// The node answers that `program` fills `role`, and nothing fills another.
    fn fills(
        shared: &Shared,
        role: &'static str,
        program: &'static str,
        cx: &mut VisualTestContext,
    ) {
        shared.chain.update(cx, |chain, cx| {
            let mut node = ducktape_host::session::tests::status(1);
            node.roles = abi::Roles::from_iter([(role, program)]);
            let next = ducktape_host::session::Chain {
                height: 1,
                node: Some(node),
                ..chain.clone()
            };
            chain.set(next, cx)
        });
        run_out(cx);
    }

    fn sidebar_with_places(shared: &Shared, program: &'static str, cx: &mut VisualTestContext) {
        let places = "desk icons/house.svg Desk,workspace icons/folder.svg Workspace,";
        ducktape_host::runtime::seat_started_for_test(
            &shared.net.network,
            program,
            &[("name", "Sidebar"), ("places", places)],
        );
        sidebar_role(shared, program, cx);
    }

    fn main_of(stack: &Entity<Stack>, cx: &mut VisualTestContext) -> (&'static str, u64) {
        stack
            .read_with(cx, |stack, _| stack.main())
            .expect("the sidebar view seated")
    }

    #[gpui_kit::test]
    fn with_no_node_yet_the_phone_opens_on_the_kept_main_view_at_the_place_it_was_left(
        cx: &mut TestAppContext,
    ) {
        const SIDEBAR: &str = "phone-main-kept";
        let (root, stack, cx) = phone(cx);
        let shared = root.read_with(cx, |root, _| root.shared.clone());
        let network = &shared.net.network;
        let places = "desk icons/house.svg Desk,workspace icons/folder.svg Workspace,";
        let lines = [("name", "Sidebar"), ("places", places)];
        ducktape_host::runtime::seat_started_for_test(network, SIDEBAR, &lines);
        let kept = stack::Kept {
            tab: Tab::Main,
            main: Some(stack::KeptOpen {
                program: SIDEBAR.into(),
                showing: Some("workspace".into()),
            }),
            ..stack::Kept::default()
        };
        cx.update(|_, cx| bring_back(&stack, &kept, cx));
        let slotted = abi::Roles::from_iter([(ducktape_host::runtime::slot::ROLE, SIDEBAR)]);
        network.roster().bind(Some(slotted));
        let lists = |roster: Roster, cx: &mut VisualTestContext| {
            (shared.rail).update(cx, |rail, cx| rail.read_off(roster, cx));
            run_out(cx);
        };
        lists(Roster::listing(&[SIDEBAR, PROGRAM]), cx);
        assert!(shared.chain.read_with(cx, |chain, _| chain.node.is_none()));
        let (program, main) = main_of(&stack, cx);
        assert_eq!(program, SIDEBAR);
        let at = stack.read_with(cx, |stack, _| {
            (stack.tab(), stack.place().map(str::to_owned))
        });
        assert_eq!(at, (Tab::Main, Some("workspace".to_owned())));
        assert_eq!(
            ducktape_host::runtime::take_route(network, SIDEBAR, main).as_deref(),
            Some("workspace"),
            "the view was not told where it was left"
        );
        lists(Roster::default(), cx);
        let main = stack.read_with(cx, |stack, _| stack.main());
        assert_eq!(main, None, "nothing is listed, and a main view stands");
    }

    #[gpui_kit::test]
    fn a_block_draws_nothing_over_the_main_view(cx: &mut TestAppContext) {
        let (root, stack, cx) = phone(cx);
        let shared = root.read_with(cx, |root, _| root.shared.clone());
        sidebar_with_places(&shared, "phone-main-still", cx);
        assert_eq!(stack.read_with(cx, |stack, _| stack.tab()), Tab::Main);
        run_out(cx);
        let renders = root.read_with(cx, |root, _| root.renders);
        for height in 2..5 {
            shared.chain.update(cx, |chain, cx| {
                let next = ducktape_host::session::Chain {
                    height,
                    ..chain.clone()
                };
                chain.set(next, cx)
            });
            run_out(cx);
        }
        let redrawn = root.read_with(cx, |root, _| root.renders) - renders;
        assert_eq!(redrawn, 0, "the main screen redrew for a block");
    }

    #[gpui_kit::test]
    fn the_main_view_is_shown_while_any_slide_draws_it(cx: &mut TestAppContext) {
        let (root, stack, cx) = phone(cx);
        let shared = root.read_with(cx, |root, _| root.shared.clone());
        sidebar_with_places(&shared, "phone-main-slides", cx);
        let (_, main) = main_of(&stack, cx);
        let shown = |cx: &mut VisualTestContext| {
            let seat = shared.seats.read_with(cx, |seats, _| seats.seat(main));
            let seat = seat.expect("the main view's seat");
            seat.read_with(cx, |seat, _| (!seat.placed().hidden, !seat.web_covered()))
        };
        let drag = |share: f32, cx: &mut VisualTestContext| {
            let width = root.read_with(cx, |root, _| root.width);
            root.update(cx, |root, cx| root.drag(width * share, 0., cx));
            cx.run_until_parked();
        };
        run_out(cx);
        assert_eq!(shown(cx), (true, true), "at rest");

        root.update(cx, |root, cx| _ = root.open(PROGRAM, cx));
        cx.run_until_parked();
        assert_eq!(shown(cx), (true, true), "a program slides over it");
        run_out(cx);
        assert_eq!(shown(cx), (false, false), "a program covers it");
        drag(0.75, cx);
        assert_eq!(shown(cx), (true, true), "a swipe back uncovers it");
        let_go(&root, cx);
        run_out(cx);
        assert_eq!(top(&stack, cx), None, "the swipe did not go back");
        assert_eq!(shown(cx), (true, true), "uncovered");

        drag(-0.75, cx);
        assert_eq!(shown(cx), (true, true), "it follows the finger off");
        let_go(&root, cx);
        cx.run_until_parked();
        assert_eq!(shown(cx), (true, true), "it slides the rest of the way");
        run_out(cx);
        assert_eq!(
            stack.read_with(cx, |stack, _| stack.tab()),
            Tab::Notifications
        );
        assert_eq!(shown(cx), (false, false), "another tab shows");
        drag(0.25, cx);
        assert_eq!(shown(cx), (true, true), "it comes in beside that tab");
        let_go(&root, cx);
        run_out(cx);
        assert_eq!(shown(cx), (false, false), "it went back out");
    }

    #[gpui_kit::test]
    fn back_goes_inside_the_main_view_first(cx: &mut TestAppContext) {
        const MAIN: &str = "phone-main-back";
        let (root, stack, cx) = phone(cx);
        let shared = root.read_with(cx, |root, _| root.shared.clone());
        let listing = view_wire::Frame {
            root: Some(view_page("list", 1, true)),
            ..Default::default()
        };
        let network = &shared.net.network;
        ducktape_host::runtime::seat_ticking_for_test(network, MAIN, 320, &[listing]);
        let desk = ducktape_host::runtime::Place {
            route: "desk".into(),
            icon: "icons/house.svg".into(),
            name: Phrase::as_is("Desk"),
        };
        ducktape_host::runtime::name_places_for_test(network, MAIN, &[desk]);
        sidebar_role(&shared, MAIN, cx);
        run_out(cx);
        assert_eq!(stack.read_with(cx, |stack, _| stack.tab()), Tab::Main);
        assert!(!root.read_with(cx, |root, cx| root.can_page(cx)));
        root.update(cx, |root, cx| root.back(cx));
        run_out(cx);
        let backs = (ducktape_host::runtime::ticks_for_test(network, MAIN).iter())
            .flatten()
            .filter(|event| matches!(event, view_wire::Event::Back { .. }))
            .count();
        assert_eq!(backs, 1, "Back did not reach the main view");
    }

    #[gpui_kit::test]
    fn a_dock_cell_turns_the_sidebar_view_which_lights_the_place_it_shows_and_closes_an_item(
        cx: &mut TestAppContext,
    ) {
        use ducktape_host::runtime::take_route;
        const SIDEBAR: &str = "phone-sidebar-test";
        const CHAT: &str = "phone-sidebar-chat";
        let (root, stack, cx) = phone(cx);
        let shared = root.read_with(cx, |root, _| root.shared.clone());
        assert!(
            cx.debug_bounds("tab/home").is_some(),
            "no program's own Home"
        );
        let network = &shared.net.network;
        sidebar_with_places(&shared, SIDEBAR, cx);
        let (program, main) = main_of(&stack, cx);
        assert_eq!(program, SIDEBAR);
        assert!(cx.debug_bounds("tab/home").is_none(), "Home beside places");

        click("tab/place/workspace", cx);
        assert_eq!(stack.read_with(cx, |stack, _| stack.tab()), Tab::Main);
        assert_eq!(
            take_route(network, SIDEBAR, main).as_deref(),
            Some("workspace"),
            "the press handed the view no route"
        );

        let said = |event: SeatsEvent, cx: &mut VisualTestContext| {
            cx.update(|window, cx| root.update(cx, |root, cx| root.seats_said(&event, window, cx)));
            run_out(cx);
        };
        let showing = |cx: &mut VisualTestContext| {
            stack.read_with(cx, |stack, _| stack.place().map(str::to_owned))
        };
        said(SeatsEvent::Showing(main, "workspace".into()), cx);
        assert_eq!(showing(cx).as_deref(), Some("workspace"));
        stack.update(cx, |stack, _| stack.trim());
        assert_eq!(
            showing(cx).as_deref(),
            Some("workspace"),
            "a memory warning put the lit cell out"
        );

        let chat = root.update(cx, |root, cx| root.open(CHAT, cx));
        said(SeatsEvent::Showing(chat, "general".into()), cx);
        let item = SlotItem {
            program: CHAT.into(),
            item: "general".into(),
        };
        said(SeatsEvent::CloseItem(main, item), cx);
        assert_eq!(top(&stack, cx), None, "the item's seat stayed");
        assert_eq!(
            stack.read_with(cx, |stack, _| stack.main()),
            Some((SIDEBAR, main)),
            "closing an item closed the sidebar"
        );
    }

    #[gpui_kit::test]
    fn a_cancelled_touch_on_a_tile_opens_nothing_and_a_tap_opens_it(cx: &mut TestAppContext) {
        const TAPPED: &str = "phone-tile-test";
        let (root, stack, cx) = phone(cx);
        let shared = root.read_with(cx, |root, _| root.shared.clone());
        ducktape_host::runtime::seat_for_test(&shared.net.network, TAPPED, 320);
        shared
            .rail
            .update(cx, |rail, cx| rail.read_off(Roster::listing(&[TAPPED]), cx));
        run_out(cx);

        const TILE: &str = "home/phone-tile-test";
        let at = cx.debug_bounds(TILE).expect("the tile drawn").center();
        let touch = |id: u64, phase: gpui_kit::TouchPhase, cx: &mut VisualTestContext| {
            cx.simulate_event(gpui_kit::TouchEvent {
                id: gpui_kit::TouchId(id),
                phase,
                position: at,
                predicted_position: None,
                force: None,
                ..Default::default()
            });
        };

        touch(1, gpui_kit::TouchPhase::Started, cx);
        assert_eq!(top(&stack, cx), None, "opened at touch-down");
        touch(1, gpui_kit::TouchPhase::Cancelled, cx);
        assert_eq!(
            top(&stack, cx),
            None,
            "a cancelled touch opened the program"
        );

        touch(2, gpui_kit::TouchPhase::Started, cx);
        touch(2, gpui_kit::TouchPhase::Ended, cx);
        cx.run_until_parked();
        assert_eq!(
            top(&stack, cx),
            Some(TAPPED),
            "the tap did not open the program at lift"
        );
    }

    /// A view group is one tile on Home, in its first view's place; it opens
    /// a page of the group's views, each opening its view, and Back leaves
    /// the page for Home.
    #[gpui_kit::test]
    fn a_group_is_one_tile_on_home_that_opens_a_page_of_its_views(cx: &mut TestAppContext) {
        use ducktape_host::runtime::{seat_grouped_for_test, seat_listed_for_test};
        let (root, stack, cx) = phone(cx);
        let shared = root.read_with(cx, |root, _| root.shared.clone());
        let (nodes, chat, compute) = (
            "phone-group-nodes",
            "phone-group-chat",
            "phone-group-compute",
        );
        seat_grouped_for_test(&shared.net.network, nodes, "Nodes", "Monitor");
        seat_listed_for_test(&shared.net.network, chat, "Chat", false);
        seat_grouped_for_test(&shared.net.network, compute, "Compute", "Monitor");
        shared.rail.update(cx, |rail, cx| {
            rail.read_off(Roster::listing(&[nodes, chat, compute]), cx)
        });
        run_out(cx);
        let group: &'static str =
            format!("home/group/{}", ducktape_host::runtime::slug("Monitor")).leak();
        assert!(cx.debug_bounds("home/phone-group-chat").is_some());
        assert!(
            cx.debug_bounds("home/phone-group-nodes").is_none(),
            "a grouped view's own tile on Home"
        );
        click(group, cx);
        assert!(cx.debug_bounds("group/phone-group-nodes").is_some());
        assert!(cx.debug_bounds("group/phone-group-compute").is_some());
        assert!(cx.debug_bounds("group/phone-group-chat").is_none());
        root.update(cx, |root, cx| root.back(cx));
        run_out(cx);
        assert!(
            cx.debug_bounds(group).is_some(),
            "Back left the group for Home"
        );
        click(group, cx);
        click("group/phone-group-compute", cx);
        assert_eq!(top(&stack, cx), Some(compute));
    }

    /// Home over a roster read: while the programs' bytes are read the
    /// caption counts them read and no tile stands; once every one is read
    /// (the host shows them all at once) every tile with a view comes in the
    /// same frame, dimmed and with no word, only the one a loader compiles
    /// ringed, the ring running as the clock does (held still under Reduce
    /// Motion); the caption counts the views as they are prepared and is the
    /// normal one once all are settled, and nothing redraws Home after.
    #[gpui_kit::test]
    fn home_shows_every_tile_at_once_once_read_and_counts_them_prepared(cx: &mut TestAppContext) {
        use ducktape_host::runtime::{
            seat_compiled_for_test, seat_empty_for_test, seat_listed_for_test,
            seat_reading_for_test,
        };
        let (root, _, cx) = phone(cx);
        let shared = root.read_with(cx, |root, _| root.shared.clone());
        let (alpha, beta, none) = ("phone-prep-alpha", "phone-prep-beta", "phone-prep-none");
        seat_reading_for_test(&shared.net.network, alpha, false);
        seat_reading_for_test(&shared.net.network, beta, false);
        seat_reading_for_test(&shared.net.network, none, true);
        shared.rail.update(cx, |rail, cx| {
            rail.read_off(Roster::listing(&[alpha, beta, none]), cx)
        });
        run_out(cx);
        let refresh = |cx: &mut VisualTestContext| {
            shared.rail.update(cx, |rail, cx| _ = rail.refresh(cx));
            run_out(cx);
        };
        let caption = |cx: &mut VisualTestContext| {
            root.read_with(cx, |root, cx| {
                root.run
                    .caption(root.shared.rail.read(cx).rows(), Tongue::ENGLISH)
            })
        };
        let shown = |what: &str, cx: &mut VisualTestContext| {
            [alpha, beta].map(|program| {
                let id = format!("home/{program}{what}").leak();
                cx.debug_bounds(id).is_some()
            })
        };
        assert_eq!(caption(cx).as_deref(), Some("Loading 2/3"));
        assert_eq!(shown("", cx), [false; 2], "a tile before all are read");
        seat_reading_for_test(&shared.net.network, alpha, true);
        refresh(cx);
        assert_eq!(caption(cx).as_deref(), Some("Loading 3/3"));
        assert_eq!(shown("", cx), [false; 2], "a tile before all are read");

        seat_listed_for_test(&shared.net.network, alpha, "Alpha", false);
        seat_listed_for_test(&shared.net.network, beta, "Beta", false);
        seat_empty_for_test(&shared.net.network, none);
        refresh(cx);
        assert_eq!(shown("", cx), [true; 2], "the tiles came apart");
        assert_eq!(caption(cx).as_deref(), Some("Preparing 1/2"));
        assert_eq!(shown("/ring", cx), [false; 2], "a waiting tile ringed");
        assert_eq!(
            shown("/note", cx),
            [false; 2],
            "a word under a tile on its way"
        );

        seat_listed_for_test(&shared.net.network, alpha, "Alpha", true);
        refresh(cx);
        assert_eq!(caption(cx).as_deref(), Some("Preparing 1/2 · Alpha"));
        assert_eq!(
            shown("/ring", cx),
            [true, false],
            "not the one compiling ringed"
        );
        const RING: &str = "home/phone-prep-alpha/ring";
        let tile = cx.debug_bounds("home/phone-prep-alpha").expect("the tile");
        let ring = cx.debug_bounds(RING).expect("the ring");
        assert_eq!(
            ring.size.width,
            gpui_kit::px(64.),
            "not just outside the glyph"
        );
        assert!(tile.contains(&ring.center()));
        // the clock on: the ring's part has moved round, and moves again
        let step = |cx: &mut VisualTestContext| {
            cx.executor()
                .advance_clock(std::time::Duration::from_millis(200));
            cx.update(|window, cx| window.simulate_motion(cx))
        };
        let renders = root.read_with(cx, |root, _| root.renders);
        assert!(step(cx) && step(cx), "the ring stood still");
        assert_eq!(frames(cx), 0, "the ring asked for a frame");
        let redrawn = root.read_with(cx, |root, _| root.renders) - renders;
        assert_eq!(redrawn, 0, "Home redrew for the ring");
        cx.update(|_, cx| cx.set_reduce_motion(true));
        cx.update(|window, _| window.refresh());
        run_out(cx);
        assert!(cx.debug_bounds(RING).is_some(), "no still ring");
        assert!(!step(cx), "the ring ran under Reduce Motion");
        cx.update(|_, cx| cx.set_reduce_motion(false));

        seat_compiled_for_test(&shared.net.network, alpha, "Alpha", "");
        seat_listed_for_test(&shared.net.network, beta, "Beta", true);
        refresh(cx);
        assert_eq!(caption(cx).as_deref(), Some("Preparing 2/2 · Beta"));
        assert_eq!(shown("/ring", cx), [false, true]);

        seat_compiled_for_test(&shared.net.network, beta, "Beta", "");
        refresh(cx);
        assert_eq!(caption(cx), None, "the count stayed once all settled");
        let renders = root.read_with(cx, |root, _| root.renders);
        run_out(cx);
        assert_eq!(frames(cx), 0, "a frame asked for with nothing preparing");
        let redrawn = root.read_with(cx, |root, _| root.renders) - renders;
        assert_eq!(redrawn, 0, "Home redrew with nothing preparing");
    }

    /// A block moves the chain's height, which no screen draws: the window draws nothing for it,
    /// on Home as on the Account tab (which draws the chain's founding time and roles).
    #[gpui_kit::test]
    fn a_block_that_moves_nothing_drawn_draws_nothing(cx: &mut TestAppContext) {
        let (root, _, cx) = phone(cx);
        let chain = root.read_with(cx, |root, _| root.shared.chain.clone());
        let mut height = 0;
        for tab in ["tab/home", "tab/account"] {
            click(tab, cx);
            run_out(cx);
            let renders = root.read_with(cx, |root, _| root.renders);
            for _ in 0..3 {
                height += 1;
                let moved = chain.update(cx, |chain, cx| {
                    let next = ducktape_host::session::Chain {
                        height,
                        ..chain.clone()
                    };
                    chain.set(next, cx)
                });
                assert!(moved, "the chain did not move");
                run_out(cx);
            }
            let redrawn = root.read_with(cx, |root, _| root.renders) - renders;
            assert_eq!(redrawn, 0, "{tab} redrew for a block");
        }
    }

    /// The Account tab's System / Light / Dark sets the appearance at a
    /// press; the palette (and the kit theme every view reads) follows the
    /// choice, not the system's, and System hands it back to the window's
    /// own.
    #[gpui_kit::test]
    fn the_palette_follows_the_appearance_chosen_not_the_system(cx: &mut TestAppContext) {
        let (root, _, cx) = phone(cx);
        let prefs = root.read_with(cx, |root, _| root.shared.prefs.clone());
        click("tab/account", cx);
        let system = cx.update(|window, _| {
            gpui_kit::component::ThemeMode::from(window.appearance()).is_dark()
        });
        let dark = |cx: &mut VisualTestContext| {
            cx.update(|_, cx| {
                let theme = gpui_kit::component::Theme::global(cx).is_dark();
                (look::palette(cx).dark(), theme)
            })
        };
        for (choice, mode, chosen) in [
            ("appearance/dark", Appearance::Dark, true),
            ("appearance/light", Appearance::Light, false),
            ("appearance/system", Appearance::System, system),
        ] {
            click(choice, cx);
            let saved = prefs.read_with(cx, |prefs, _| prefs.get().appearance);
            assert_eq!(saved, mode, "{choice} did not set the pref");
            assert_eq!(dark(cx), (chosen, chosen), "{choice}");
        }
    }

    /// As iOS has it for the pictures it takes of the app: turned, and turned back.
    #[gpui_kit::test]
    fn an_appearance_turned_and_turned_back_draws_nothing(cx: &mut TestAppContext) {
        let (root, _, cx) = phone(cx);
        run_out(cx);
        let turned = |to: &[WindowAppearance], cx: &mut VisualTestContext| {
            let renders = root.read_with(cx, |root, _| root.renders);
            for appearance in to {
                cx.simulate_appearance_change(*appearance);
            }
            run_out(cx);
            let drawn = root.read_with(cx, |root, _| root.renders) - renders;
            let is_dark = cx.update(|_, cx| gpui_kit::component::Theme::global(cx).is_dark());
            (drawn > 0, is_dark)
        };
        let (light, dark) = (WindowAppearance::Light, WindowAppearance::Dark);
        assert_eq!(turned(&[dark, light], cx), (false, false));
        assert_eq!(turned(&[dark], cx), (true, true));
        assert_eq!(turned(&[light, dark], cx), (false, true));
    }

    /// Debug mode off: no cost under Settings' Memory and the perf counters off; on, each
    /// open program's cost under its name and the app's line over the
    /// list, the counters on; off again, both gone.
    #[gpui_kit::test]
    fn debug_mode_draws_costs_and_counts_only_while_on(cx: &mut TestAppContext) {
        let _perf = ducktape_host::perf::off_for_test();
        let (root, _, cx) = phone(cx);
        root.update(cx, |root, cx| _ = root.open(PROGRAM, cx));
        run_out(cx);
        root.update(cx, |root, cx| root.go_to(Tab::Home, cx));
        run_out(cx);
        root.update(cx, |root, cx| root.pick(Tab::Account, cx));
        run_out(cx);
        let prefs = root.read_with(cx, |root, _| root.shared.prefs.clone());
        let shown = |cx: &mut VisualTestContext| {
            (
                cx.debug_bounds("debug/phone-root-test").is_some(),
                cx.debug_bounds("debug/app").is_some(),
                cx.debug_bounds("debug/native").is_some(),
                ducktape_host::perf::on(),
            )
        };
        assert_eq!(shown(cx), (false, false, false, false), "off");
        prefs.update(cx, |prefs, cx| prefs.set_debug(true, cx));
        run_out(cx);
        assert_eq!(shown(cx), (true, true, true, true), "on");
        prefs.update(cx, |prefs, cx| prefs.set_debug(false, cx));
        run_out(cx);
        assert_eq!(shown(cx), (false, false, false, false), "off again");
    }

    /// Back on Add a network closes an alert over it first, then the
    /// sheet, back to the screen under it: never the address screen's own
    /// Back, which puts the app behind the others.
    #[gpui_kit::test]
    fn back_on_add_a_network_closes_an_alert_first_then_the_sheet_and_never_leaves_the_app(
        cx: &mut TestAppContext,
    ) {
        let (root, _, cx) = phone(cx);
        show_switch(&root, cx);
        let sheet = |cx: &mut VisualTestContext| root.read_with(cx, |root, _| root.sheet);
        assert_eq!(sheet(cx), Some(Sheet::Switch));
        root.update(cx, |root, cx| {
            root.alert(Phrase::as_is("Another network"), Phrase::as_is("x"), cx)
        });
        root.update(cx, |root, cx| root.back(cx));
        let alert = root.read_with(cx, |root, _| root.alert.is_some());
        assert_eq!(
            (alert, sheet(cx)),
            (false, Some(Sheet::Switch)),
            "Back did not close the alert alone"
        );
        run_out(cx);
        root.update(cx, |root, cx| root.back(cx));
        assert_eq!(sheet(cx), None, "Back did not close Add a network");
        let page = root.read_with(cx, |root, cx| root.page(cx));
        assert_eq!(page, Page::Root(Tab::Home));
    }

    /// On a network, Add a network opens at its top, its field empty and the
    /// keys in it; Continue on the node in hand, typed, closes it at once; a
    /// switch whose node does not answer says why under the field, not in a
    /// notice over it, and the sheet stays; one that lands closes it.
    #[gpui_kit::test]
    fn a_switch_that_stays_or_lands_closes_the_sheet_and_a_failed_one_says_why_under_the_field(
        cx: &mut TestAppContext,
    ) {
        use ducktape_host::backend::RecentEndpoint;
        use ducktape_host::session::SessionState;
        use ducktape_host::session::tests::{source, status};
        use join::tests::until;
        const ORIGIN: &str = "http://127.0.0.1:1";
        let (root, _, cx) = phone(cx);
        let shared = root.read_with(cx, |root, _| root.shared.clone());
        shared.account.update(cx, |account, _| {
            account.seed_network(ORIGIN, "testkit", "testkit")
        });
        let connected = SessionState {
            connected: true,
            connected_rpc: ORIGIN.into(),
            network: "testkit".into(),
            ..SessionState::default()
        };
        let known = ducktape_host::session::KnownState::reached(vec![RecentEndpoint {
            url: ORIGIN.into(),
            network: "testkit".into(),
            ..RecentEndpoint::default()
        }]);
        shared.known.update(cx, |it, cx| it.seed(known, cx));
        shared
            .session
            .update(cx, |session, cx| session.seed(connected, cx));
        let sheet = |cx: &mut VisualTestContext| root.read_with(cx, |root, _| root.sheet);
        let join = root.read_with(cx, |root, _| root.join.clone());
        // left scrolled down (the last time, or the join's own screen)
        let scrolled = point(px(0.), px(-50.));
        join.read_with(cx, |join, _| join.scroll.set_offset(scrolled));
        // read before a draw, which would clamp it to this short list
        let top = cx.update(|window, cx| {
            root.update(cx, |root, cx| root.show_switch(window, cx));
            join.read(cx).scroll.offset().y
        });
        assert_eq!(top, px(0.), "Add a network opened scrolled down");
        run_out(cx);
        let focused = cx.update(|window, cx| {
            join.read(cx)
                .node
                .read(cx)
                .focus_handle(cx)
                .is_focused(window)
        });
        assert!(focused, "the keys were not in the field");
        cx.update(|window, cx| {
            let field = join.read(cx).node.clone();
            assert_eq!(field.read(cx).value(), "", "an address nobody typed");
            field.update(cx, |field, cx| field.set_value(ORIGIN, window, cx));
        });
        run_out(cx);
        let at = cx.debug_bounds("join/connect").expect("Continue drawn");
        cx.simulate_click(at.center(), gpui_kit::Modifiers::none());
        cx.run_until_parked();
        assert_eq!(
            sheet(cx),
            None,
            "Continue on the node in hand kept the sheet"
        );
        show_switch(&root, cx);

        let (silent, _) = source(|_| {
            Err(noded_client::Error::Unreachable(noded_client::words::own(
                "error sending request for url (http://127.0.0.1:9/v1/status)",
            )))
        });
        shared.session.update(cx, |session, cx| {
            session.connect_through("http://127.0.0.1:9".into(), silent, cx)
        });
        until(cx, |cx| {
            join.read_with(cx, |join, _| join.refused.is_some())
        });
        let said = english(join.read_with(cx, |join, _| join.refused.clone().unwrap_or_default()));
        assert!(
            said.starts_with("Nothing answered at 127.0.0.1:9."),
            "{said}"
        );
        let notice = english(
            shared
                .toast
                .read_with(cx, |toast, _| toast.standing().clone()),
        );
        assert_eq!(notice, "", "the failure was also said over the sheet");
        run_out(cx);
        assert_eq!(sheet(cx), Some(Sheet::Switch));
        assert!(
            cx.debug_bounds("join/connect").is_some(),
            "the failure took the field away"
        );

        let (answers, _) = source(|_| Ok(status(1)));
        shared.session.update(cx, |session, cx| {
            session.connect_through("http://127.0.0.1:2".into(), answers, cx)
        });
        until(cx, |cx| sheet(cx).is_none());
        let page = root.read_with(cx, |root, cx| root.page(cx));
        assert_eq!(page, Page::Root(Tab::Home), "the switch did not land here");
    }

    #[gpui_kit::test]
    fn the_oss_paste_lands_in_every_field_the_phone_draws_over_a_network(cx: &mut TestAppContext) {
        use ducktape_host::contract::testing::{
            os_edits_touched_text_for_test, touch_first_for_test,
        };
        use join::tests::paste_over;
        touch_first_for_test(true);
        os_edits_touched_text_for_test(true);
        let (root, _, cx) = phone(cx);
        run_out(cx);
        let (search, node, code) = root.read_with(cx, |root, cx| {
            let node = root.join.read(cx).node.clone();
            (root.search.clone(), node, root.code.clone())
        });
        cx.update(|window, cx| root.update(cx, |root, cx| root.filter(true, window, cx)));
        run_out(cx);
        assert_eq!(paste_over(&search, "pages", cx), "pages", "Home's filter");
        show_switch(&root, cx);
        let access = "🦆abc";
        assert_eq!(paste_over(&node, access, cx), access, "Add a network");
        root.update(cx, |root, cx| root.back(cx));
        run_out(cx);
        show_approve(&root, cx);
        cx.update(|window, cx| code.update(cx, |code, cx| code.focus(window, cx)));
        run_out(cx);
        assert_eq!(paste_over(&code, "ABCD", cx), "ABCD", "Add a device");
        os_edits_touched_text_for_test(false);
        touch_first_for_test(false);
    }

    #[gpui_kit::test]
    fn a_way_that_opens_late_is_taken_up_only_while_add_a_network_is_up(cx: &mut TestAppContext) {
        use ducktape_host::backend::reach::Reaching;
        use ducktape_host::session::SessionState;
        use ducktape_host::session::tests::source;
        use join::tests::until;
        let (root, _, cx) = phone(cx);
        let shared = root.read_with(cx, |root, _| root.shared.clone());
        let connected = SessionState {
            connected: true,
            connected_rpc: "http://127.0.0.1:1".into(),
            network: "testkit".into(),
            ..SessionState::default()
        };
        (shared.session).update(cx, |session, cx| session.seed(connected, cx));
        let silent = || {
            source(|_| {
                Err(noded_client::Error::Unreachable(noded_client::words::own(
                    "no way opened",
                )))
            })
        };
        let opened = |cx: &mut VisualTestContext| {
            (shared.session).update(cx, |session, cx| session.reach_moves(&Reaching::Linked, cx));
            run_out(cx);
        };
        let tried = |waits: bool, cx: &mut VisualTestContext| {
            let (from, asked) = silent();
            shared.session.update(cx, |session, cx| {
                session.connect_through("http://127.0.0.1:9".into(), from, cx);
                session.reach_moves(&Reaching::Seeking, cx);
                if waits {
                    session.waits_for_its_way(true, cx);
                }
            });
            until(cx, |_| asked.get() == 1);
            run_out(cx);
            asked
        };
        let picked = tried(false, cx);
        opened(cx);
        assert_eq!(
            picked.get(),
            1,
            "a pick no screen waits on moved the reader"
        );
        show_switch(&root, cx);
        let asked = tried(true, cx);
        opened(cx);
        until(cx, |_| asked.get() == 2);
        let asked = tried(true, cx);
        root.update(cx, |root, cx| root.back(cx));
        run_out(cx);
        show_switch(&root, cx);
        opened(cx);
        assert_eq!(asked.get(), 1, "closing the sheet kept its attempt");
    }

    #[gpui_kit::test]
    fn what_add_a_network_is_given_is_read_by_the_session_as_the_first_join_is(
        cx: &mut TestAppContext,
    ) {
        let (root, _, cx) = phone(cx);
        show_switch(&root, cx);
        let (shared, join) = root.read_with(cx, |root, _| (root.shared.clone(), root.join.clone()));
        cx.update(|window, cx| {
            join.read(cx)
                .node
                .clone()
                .update(cx, |node, cx| node.set_value("🦆abc", window, cx))
        });
        click("join/connect", cx);
        let read = shared
            .session
            .read_with(cx, |session, _| session.get().endpoint_error.clone());
        assert!(!read.is_empty(), "the session was never asked");
        let refused = join.read_with(cx, |join, _| join.refused.clone());
        assert_eq!(refused, Some(read));
    }

    #[gpui_kit::test]
    fn a_views_link_window_opens_as_its_link_open_does(cx: &mut TestAppContext) {
        const LINKED: &str = "phone-link-window-target";
        let (root, stack, cx) = phone(cx);
        let shared = root.read_with(cx, |root, _| root.shared.clone());
        shared
            .rail
            .update(cx, |rail, cx| rail.read_off(Roster::listing(&[LINKED]), cx));
        run_out(cx);
        let link = format!("duck://{LINKED}/room/7");
        let asked = SeatsEvent::OpenWindow("phone-link-window-view", 0, link);
        cx.update(|window, cx| root.update(cx, |root, cx| root.seats_said(&asked, window, cx)));
        run_out(cx);
        assert_eq!(top(&stack, cx), Some(LINKED));
        let instance = stack.read_with(cx, |stack, _| stack.instance(LINKED));
        let Some(instance) = instance else {
            panic!("the link opened nothing");
        };
        assert_eq!(
            ducktape_host::runtime::take_route(&shared.net.network, LINKED, instance).as_deref(),
            Some("room/7")
        );
        let landed = Navigation::Visit(b"room/7".to_vec());
        root.update(cx, |root, cx| root.navigated(instance, &landed, cx));
        run_out(cx);
        root.update(cx, |root, cx| {
            root.navigated(instance, &Navigation::Done, cx)
        });
        run_out(cx);
        assert_eq!(top(&stack, cx), None);
    }

    #[gpui_kit::test]
    fn done_returns_from_a_followed_link_but_not_an_icon(cx: &mut TestAppContext) {
        const SOURCE: &str = "phone-done-source";
        const TARGET: &str = "phone-done-target";
        let (root, stack, cx) = phone(cx);
        let shared = root.read_with(cx, |root, _| root.shared.clone());
        shared.rail.update(cx, |rail, cx| {
            rail.read_off(Roster::listing(&[SOURCE, TARGET]), cx)
        });
        run_out(cx);
        let first = root.update(cx, |root, cx| root.open(SOURCE, cx));
        run_out(cx);
        let asked = SeatsEvent::OpenWindow(SOURCE, first, format!("duck://{TARGET}/room/7"));
        cx.update(|window, cx| root.update(cx, |root, cx| root.seats_said(&asked, window, cx)));
        run_out(cx);
        let Some((TARGET, second)) = stack.read_with(cx, |stack, _| stack.top_seat()) else {
            panic!("the link did not open its target");
        };
        root.update(cx, |root, cx| root.navigated(first, &Navigation::Done, cx));
        run_out(cx);
        assert_eq!(top(&stack, cx), Some(TARGET));
        root.update(cx, |root, cx| root.navigated(second, &Navigation::Done, cx));
        run_out(cx);
        assert_eq!(
            stack.read_with(cx, |stack, _| stack.top_seat()),
            Some((SOURCE, first))
        );
        let direct = root.update(cx, |root, cx| root.open(TARGET, cx));
        run_out(cx);
        root.update(cx, |root, cx| root.navigated(direct, &Navigation::Done, cx));
        run_out(cx);
        assert_eq!(top(&stack, cx), Some(TARGET));
    }

    #[gpui_kit::test]
    fn a_views_link_pane_goes_over_it_in_a_seat_of_its_own(cx: &mut TestAppContext) {
        const LINKED: &str = "phone-link-pane-target";
        let (root, stack, cx) = phone(cx);
        let shared = root.read_with(cx, |root, _| root.shared.clone());
        shared
            .rail
            .update(cx, |rail, cx| rail.read_off(Roster::listing(&[LINKED]), cx));
        run_out(cx);
        let first = root.update(cx, |root, cx| root.open(LINKED, cx));
        run_out(cx);
        let link = format!("duck://{LINKED}/room/7");
        let asked = SeatsEvent::OpenAside(LINKED, first, link);
        cx.update(|window, cx| root.update(cx, |root, cx| root.seats_said(&asked, window, cx)));
        run_out(cx);
        let (top, under) = stack.read_with(cx, |stack, _| (stack.top_seat(), stack.under_seat()));
        let Some((LINKED, second)) = top else {
            panic!("no seat of its own on top: {top:?}");
        };
        assert_ne!(second, first);
        assert_eq!(under, Some((LINKED, first)));
        assert_eq!(
            ducktape_host::runtime::take_route(&shared.net.network, LINKED, second).as_deref(),
            Some("room/7")
        );
        let landed = Navigation::Visit(b"room/7".to_vec());
        root.update(cx, |root, cx| root.navigated(second, &landed, cx));
        run_out(cx);
        assert!(told_a_visit_is_before(&root, second, cx));
        assert!(!told_a_visit_is_before(&root, first, cx));
        root.update(cx, |root, cx| root.back(cx));
        run_out(cx);
        assert_eq!(
            stack.read_with(cx, |stack, _| stack.top_seat()),
            Some((LINKED, first)),
            "one press, one Back"
        );
    }

    #[gpui_kit::test]
    fn a_card_is_not_a_page_and_returns_to_the_seat_that_opened_it(cx: &mut TestAppContext) {
        const LINKED: &str = "phone-link-card-target";
        let (root, stack, cx) = phone(cx);
        let shared = root.read_with(cx, |root, _| root.shared.clone());
        runtime::seat_compiled_for_test(&shared.net.network, LINKED, "Draft", "");
        shared
            .rail
            .update(cx, |rail, cx| rail.read_off(Roster::listing(&[LINKED]), cx));
        run_out(cx);
        let first = root.update(cx, |root, cx| root.open(LINKED, cx));
        run_out(cx);
        let asked = SeatsEvent::OpenCard(LINKED, first, format!("duck://{LINKED}/draft"));
        let mut previous = first;
        for closes in [None, Some(Navigation::Back), Some(Navigation::Done)] {
            runtime::seat_compiled_for_test(&shared.net.network, LINKED, "Draft", "");
            cx.update(|window, cx| root.update(cx, |root, cx| root.seats_said(&asked, window, cx)));
            run_out(cx);
            assert_eq!(sheet_up(&root, cx).0, Some(Sheet::Card));
            let (program, card) = stack
                .read_with(cx, |stack, _| stack.card())
                .expect("a card");
            assert_eq!(program, LINKED);
            assert_ne!(card, previous);
            previous = card;
            assert_eq!(
                runtime::take_route(&shared.net.network, LINKED, card).as_deref(),
                Some("draft")
            );
            assert_eq!(
                stack.read_with(cx, |stack, _| stack.top_seat()),
                Some((LINKED, first))
            );
            root.update(cx, |root, cx| {
                root.navigated(card, &Navigation::Visit(b"draft/next".to_vec()), cx);
                match &closes {
                    None => {
                        root.back(cx);
                    }
                    Some(step) => root.navigated(card, step, cx),
                }
            });
            run_out(cx);
            assert_eq!(sheet_up(&root, cx).0, None);
            assert_eq!(stack.read_with(cx, |stack, _| stack.card()), None);
            assert_eq!(
                stack.read_with(cx, |stack, _| stack.top_seat()),
                Some((LINKED, first))
            );
            assert!(
                shared
                    .seats
                    .read_with(cx, |seats, _| seats.seat(card).is_none())
            );
        }
        runtime::seat_compiled_for_test(&shared.net.network, LINKED, "Draft", "");
        cx.update(|window, cx| root.update(cx, |root, cx| root.seats_said(&asked, window, cx)));
        run_out(cx);
        let (_, card) = stack.read_with(cx, |stack, _| stack.card().unwrap());
        let follow = |link: &str, cx: &mut VisualTestContext| {
            let event = SeatsEvent::OpenCard(LINKED, card, link.to_owned());
            cx.update(|window, cx| root.update(cx, |root, cx| root.seats_said(&event, window, cx)));
            run_out(cx);
        };
        follow("not a link", cx);
        assert_eq!(sheet_up(&root, cx).0, Some(Sheet::Card));
        assert_eq!(
            stack.read_with(cx, |stack, _| stack.card()),
            Some((LINKED, card))
        );
        let page = "https://example.org/visit";
        follow(page, cx);
        assert_eq!(cx.opened_url().as_deref(), Some(page));
        assert_eq!(stack.read_with(cx, |stack, _| stack.card()), None);
        assert_eq!(sheet_up(&root, cx).0, None);
        assert_eq!(
            stack.read_with(cx, |stack, _| stack.top_seat()),
            Some((LINKED, first))
        );
    }

    #[gpui_kit::test]
    fn a_calls_link_goes_to_the_call_it_is_in_not_to_a_second_seat(cx: &mut TestAppContext) {
        const HUDDLE: &str = "phone-link-live-target";
        const ASKER: &str = "phone-link-live-asker";
        cx.executor().allow_parking();
        let (root, stack, cx) = phone(cx);
        let shared = root.read_with(cx, |root, _| root.shared.clone());
        let network = &shared.net.network;
        let live = ducktape_host::render::in_a_live_room();
        ducktape_host::runtime::seat_drawing_for_test(network, HUDDLE, 320, live);
        let declares = [view_wire::methods::Capability::Live];
        ducktape_host::runtime::declare_for_test(network, HUDDLE, &declares);
        let call = root.update(cx, |root, cx| root.open(HUDDLE, cx));
        run_out(cx);
        shared.rail.update(cx, |rail, cx| {
            rail.read_off(Roster::listing(&[HUDDLE, ASKER]), cx)
        });
        run_out(cx);
        let is_in_the_call = shared.seats.read_with(cx, |seats, cx| {
            let seat = seats.seat(call).expect("its seat");
            seat.read(cx).is_itself_in_a_live_room(cx)
        });
        assert!(is_in_the_call, "its view is not in the call to begin with");
        let asker = root.update(cx, |root, cx| root.open(ASKER, cx));
        run_out(cx);
        let link = format!("duck://{HUDDLE}/call/7");
        for asked in [
            SeatsEvent::OpenCard(ASKER, asker, link.clone()),
            SeatsEvent::OpenPane(ASKER, asker, link.clone()),
            SeatsEvent::OpenAside(ASKER, asker, link.clone()),
            SeatsEvent::OpenWindow(ASKER, asker, link.clone()),
            SeatsEvent::OpenLink(ASKER, asker, link),
        ] {
            cx.update(|window, cx| root.update(cx, |root, cx| root.seats_said(&asked, window, cx)));
            run_out(cx);
            assert_eq!(
                stack.read_with(cx, |stack, _| stack.top_seat()),
                Some((HUDDLE, call)),
                "{asked:?}"
            );
            assert_eq!(
                ducktape_host::runtime::take_route(network, HUDDLE, call).as_deref(),
                Some("call/7")
            );
            root.update(cx, |root, cx| root.back(cx));
            run_out(cx);
        }
    }

    fn told_a_visit_is_before(
        root: &Entity<Root>,
        instance: u64,
        cx: &mut VisualTestContext,
    ) -> bool {
        root.read_with(cx, |root, cx| {
            let seat = root.shared.seats.read(cx).seat(instance).expect("seated");
            seat.read(cx).placed().before
        })
    }

    #[gpui_kit::test]
    fn a_view_hears_whether_a_visit_is_before_it_as_it_moves_and_until_it_has_slid_away(
        cx: &mut TestAppContext,
    ) {
        const LINKED: &str = "phone-before-test";
        let (root, _, cx) = phone(cx);
        let instance = root.update(cx, |root, cx| root.open_as(LINKED, Arrival::Link, cx));
        let names = |step: Navigation, cx: &mut VisualTestContext| {
            root.update(cx, |root, cx| root.navigated(instance, &step, cx));
            run_out(cx);
            told_a_visit_is_before(&root, instance, cx)
        };
        let [room, thread] = [b"room".to_vec(), b"room/9".to_vec()];
        assert!(!names(Navigation::Visit(room.clone()), cx));
        assert!(names(Navigation::Visit(thread), cx));
        assert!(!names(Navigation::Replace(room), cx));
        assert!(names(Navigation::Visit(b"other".to_vec()), cx));
        root.update(cx, |root, cx| root.pick(Tab::Home, cx));
        run_out(cx);
        assert!(
            told_a_visit_is_before(&root, instance, cx),
            "a page going draws the Back it had"
        );
    }

    #[gpui_kit::test]
    fn a_tap_that_moves_to_another_chain_opens_its_link_there_over_none_of_the_old_screens(
        cx: &mut TestAppContext,
    ) {
        use ducktape_host::backend::RecentEndpoint;
        use ducktape_host::session::SessionState;
        const THERE: &str = "http://127.0.0.1:2";
        const FAR: &str = "http://127.0.0.1:4";
        const THERES: &str = "phone-move-there-chat";
        let kept = tempfile::tempdir().expect("a folder");
        cx.executor().allow_parking();
        cx.update(gpui_kit::init);
        let shared = cx.update(|cx| Shared::for_test(Default::default(), Default::default(), cx));
        let stack = cx.new(|_| Stack::default());
        cx.update(|cx| {
            let (device, registrar) = registrar(&shared, cx);
            keep_stack(
                &shared,
                &stack,
                Keeper::at(kept.path().join("phone.json")),
                cx,
            );
            hear_moves(&shared, cx);
            cx.set_global(Phone {
                shared: shared.clone(),
                stack: stack.clone(),
                window: None,
                waiting: Vec::new(),
                notices: Vec::new(),
                device,
                registrar,
            })
        });
        let (root, cx) = phone_window(cx, |window, cx| {
            Root::new(shared.clone(), stack.clone(), window, cx)
        });
        cx.update(|window, cx| {
            window.activate_window();
            cx.global_mut::<Phone>().window = Some((window.window_handle(), root.downgrade()));
        });
        shared.screen.update(cx, |screen, cx| {
            screen.set(Screen::Desk, cx);
        });
        cx.run_until_parked();
        let (there, far) = (chain_of("testkit"), chain_of("far"));
        let before = SessionState {
            connected: true,
            connected_rpc: THERE.into(),
            network: "testkit".into(),
            chain: there,
            ..SessionState::default()
        };
        shared.session.update(cx, |session, cx| {
            session.seed(before, cx);
            cx.emit(SessionEvent::Connected {
                origin: THERE.into(),
            });
        });
        cx.run_until_parked();
        shared.rail.update(cx, |rail, cx| {
            rail.read_off(Roster::listing(&[THERES, PROGRAM]), cx)
        });
        cx.run_until_parked();
        root.update(cx, |root, cx| root.open(THERES, cx));
        cx.run_until_parked();
        assert_eq!(top(&stack, cx), Some(THERES));

        let far_node = RecentEndpoint {
            url: FAR.into(),
            network: "far".into(),
            genesis: Some([0; 32]),
            ..RecentEndpoint::default()
        };
        (shared.known).update(cx, |known, cx| known.note(far_node, None, cx));
        let to_far = ducklink::mint(&far, PROGRAM, &["room"]).unwrap();
        root.update(cx, |root, cx| root.take_link(to_far, cx));
        assert!(
            root.read_with(cx, |root, _| root.switching.is_some()),
            "the tap did not switch"
        );

        let held = shared
            .session
            .read_with(cx, |session, _| session.network().clone());
        shared.session.update(cx, |_, cx| {
            cx.emit(Elsewhere {
                origin: FAR.into(),
                chain: far.clone(),
                answered: None,
            })
        });
        cx.run_until_parked();
        let moved = cx.update(|_, cx| cx.global::<Phone>().shared.clone());
        let moved_network = moved
            .session
            .read_with(cx, |session, _| session.network().clone());
        assert!(
            !std::sync::Arc::ptr_eq(&moved_network, &held),
            "the phone did not move to far's network"
        );
        assert_eq!(top(&stack, cx), None, "testkit's screen came over to far");
        assert_eq!(
            stack.read_with(cx, |stack, _| stack.instance(THERES)),
            None,
            "testkit's program stayed open on far"
        );

        let landed = SessionState {
            connected: true,
            connected_rpc: FAR.into(),
            network: "far".into(),
            chain: far,
            ..SessionState::default()
        };
        moved.session.update(cx, |session, cx| {
            session.seed(landed, cx);
            cx.emit(SessionEvent::Connected { origin: FAR.into() });
        });
        cx.run_until_parked();
        assert_eq!(top(&stack, cx), None, "the link opened before far listed");
        ducktape_host::runtime::seat_for_test(&moved.net.network, PROGRAM, 320);
        moved.rail.update(cx, |rail, cx| {
            rail.read_off(Roster::listing(&[PROGRAM]), cx)
        });
        cx.run_until_parked();
        assert_eq!(
            top(&stack, cx),
            Some(PROGRAM),
            "the tapped link did not open on far"
        );
    }

    #[gpui_kit::test]
    fn a_link_to_a_network_whose_last_node_was_missed_tries_its_other_node(
        cx: &mut TestAppContext,
    ) {
        use ducktape_host::backend::RecentEndpoint;
        use ducktape_host::session::KnownState;
        const DOWN: &str = "http://127.0.0.1:4";
        const OTHER: &str = "http://127.0.0.1:5";
        let kept = tempfile::tempdir().expect("a folder");
        let (root, shared, _) = on_testkit(kept.path(), "http://127.0.0.1:2", DOWN, cx);
        let far = |url: &str| RecentEndpoint {
            url: url.into(),
            network: "far".into(),
            genesis: Some([0; 32]),
            ..RecentEndpoint::default()
        };
        let known = KnownState::reached(vec![far(DOWN), far(OTHER)]);
        shared.known.update(cx, |it, cx| it.seed(known, cx));
        let registrar = cx.update(|cx| cx.global::<Phone>().registrar.clone());
        registrar.update(cx, |registrar, _| registrar.missed_for_test(DOWN));
        let link = ducklink::mint(&chain_of("far"), PROGRAM, &["room"]).unwrap();
        root.update(cx, |root, cx| root.take_link(link, cx));
        let reaching = (shared.session).read_with(cx, |session, _| session.get().reaching.clone());
        assert_eq!(reaching, OTHER);
    }

    fn on_no_network(
        kept: &std::path::Path,
        cx: &mut TestAppContext,
    ) -> (Entity<Root>, Shared, gpui_kit::AnyWindowHandle) {
        cx.executor().allow_parking();
        cx.update(gpui_kit::init);
        let shared = cx.update(|cx| Shared::for_test(Default::default(), Default::default(), cx));
        let stack = cx.new(|_| Stack::default());
        cx.update(|cx| {
            let (device, registrar) = registrar(&shared, cx);
            keep_stack(&shared, &stack, Keeper::at(kept.join("phone.json")), cx);
            hear_moves(&shared, cx);
            cx.set_global(Phone {
                shared: shared.clone(),
                stack: stack.clone(),
                window: None,
                waiting: Vec::new(),
                notices: Vec::new(),
                device,
                registrar,
            })
        });
        let (root, window) = {
            let (root, cx) = phone_window(cx, |window, cx| {
                Root::new(shared.clone(), stack.clone(), window, cx)
            });
            let window = cx.update(|window, cx| {
                window.activate_window();
                cx.global_mut::<Phone>().window = Some((window.window_handle(), root.downgrade()));
                window.window_handle()
            });
            (root, window)
        };
        (root, shared, window)
    }

    fn on_testkit(
        kept: &std::path::Path,
        here: &str,
        far: &str,
        cx: &mut TestAppContext,
    ) -> (Entity<Root>, Shared, gpui_kit::AnyWindowHandle) {
        use ducktape_host::backend::RecentEndpoint;
        use ducktape_host::session::{KnownState, SessionState};
        let (root, shared, window) = on_no_network(kept, cx);
        let testkit = chain_of("testkit");
        shared.net.network.bind_for_test(&testkit);
        let known = KnownState::reached(vec![RecentEndpoint {
            url: far.into(),
            network: "far".into(),
            genesis: Some([0; 32]),
            ..RecentEndpoint::default()
        }]);
        shared.known.update(cx, |it, cx| it.seed(known, cx));
        let state = SessionState {
            connected: true,
            connected_rpc: here.into(),
            network: "testkit".into(),
            chain: testkit,
            ..SessionState::default()
        };
        (shared.session).update(cx, |session, cx| session.seed(state, cx));
        shared.screen.update(cx, |screen, cx| {
            screen.set(Screen::Desk, cx);
        });
        shared.rail.update(cx, |rail, cx| {
            rail.read_off(Roster::listing(&[PROGRAM]), cx)
        });
        cx.run_until_parked();
        (root, shared, window)
    }

    fn chain_of(network: &str) -> String {
        let chain = ducklink::ChainId::of(network, &[0; 32]);
        chain.expect("a chain id").to_string()
    }

    #[gpui_kit::test]
    fn a_link_to_a_kept_network_switches_there_whatever_programs_this_one_lists(
        cx: &mut TestAppContext,
    ) {
        const FAR: &str = "http://127.0.0.1:4";
        let kept = tempfile::tempdir().expect("a folder");
        let (root, _, _) = on_testkit(kept.path(), "http://127.0.0.1:2", FAR, cx);
        let link = ducklink::mint(&chain_of("far"), "phone-only-on-far", &["room"]).unwrap();
        root.update(cx, |root, cx| root.take_link(link, cx));
        cx.run_until_parked();
        let (alert, switching) =
            root.read_with(cx, |root, _| (root.alert.clone(), root.switching.is_some()));
        assert_eq!(alert, None, "far's link was read by testkit's program list");
        assert!(switching, "the link to far did not switch");
    }

    #[gpui_kit::test]
    fn words_of_something_else_leave_a_link_waiting_for_its_switch(cx: &mut TestAppContext) {
        const FAR: &str = "http://127.0.0.1:4";
        let kept = tempfile::tempdir().expect("a folder");
        let (root, shared, _) = on_testkit(kept.path(), "http://127.0.0.1:2", FAR, cx);
        let link = ducklink::mint(&chain_of("far"), PROGRAM, &["room"]).unwrap();
        root.update(cx, |root, cx| root.take_link(link, cx));
        cx.run_until_parked();
        assert!(root.read_with(cx, |root, _| root.switching.is_some()));
        shared.session.update(cx, |_, cx| {
            cx.emit(SessionEvent::Failed(ducktape_host::locale::Phrase::as_is(
                "Could not save verification setting: disk full",
            )))
        });
        cx.run_until_parked();
        assert!(
            root.read_with(cx, |root, _| root.switching.is_some()),
            "a setting that did not save dropped the tapped link"
        );
    }

    #[gpui_kit::test]
    fn a_switch_to_another_chain_asks_its_node_once_and_moves_with_the_answer(
        cx: &mut TestAppContext,
    ) {
        use ducktape_host::backend::NodeStatus;
        use ducktape_host::session::tests::{source, status};
        const TYPED: &str = "http://127.0.0.1:5";
        let kept = tempfile::tempdir().expect("a folder");
        let (_, shared, _) =
            on_testkit(kept.path(), "http://127.0.0.1:2", "http://127.0.0.1:4", cx);
        let (answers, asked) = source(|_| {
            Ok(NodeStatus {
                network: "far".into(),
                ..status(1)
            })
        });
        shared.session.update(cx, |session, cx| {
            session.connect_through(TYPED.into(), answers, cx)
        });
        cx.run_until_parked();
        let moved = cx.update(|cx| cx.global::<Phone>().shared.clone());
        let (chain, connected) =
            (moved.session).read_with(cx, |it, _| (it.get().chain.clone(), it.get().connected));
        assert_eq!(chain, chain_of("far"), "the phone moved without the answer");
        assert!(connected, "the phone asks far's node again");
        assert_eq!(asked.get(), 1);
    }

    #[gpui_kit::test]
    fn the_root_holds_links_places_seats_and_walks_back(cx: &mut TestAppContext) {
        // leaving the network locks the key: the seat is one for the process
        cx.executor().allow_parking();
        cx.update(gpui_kit::init);
        let shared = cx.update(|cx| Shared::for_test(Default::default(), Default::default(), cx));
        let stack = cx.new(|_| Stack::default());
        cx.update(|cx| {
            let (device, registrar) = registrar(&shared, cx);
            cx.set_global(Phone {
                shared: shared.clone(),
                stack: stack.clone(),
                window: None,
                waiting: Vec::new(),
                notices: Vec::new(),
                device,
                registrar,
            })
        });
        let (root, cx) = phone_window(cx, |window, cx| {
            Root::new(shared.clone(), stack.clone(), window, cx)
        });
        cx.update(|window, _| window.activate_window());
        shared.screen.update(cx, |screen, cx| {
            screen.set(Screen::Desk, cx);
        });
        cx.run_until_parked();

        root.update(cx, |root, cx| {
            root.take_link(format!("duck://{PROGRAM}"), cx)
        });
        cx.run_until_parked();
        assert_eq!(
            top(&stack, cx),
            None,
            "a link opened before the program list"
        );
        ducktape_host::runtime::seat_for_test(&shared.net.network, PROGRAM, 320);
        shared.rail.update(cx, |rail, cx| {
            rail.read_off(Roster::listing(&[PROGRAM]), cx)
        });
        cx.run_until_parked();
        assert_eq!(top(&stack, cx), Some(PROGRAM), "the held link did not open");

        let instance = stack
            .read_with(cx, |stack, _| stack.instance(PROGRAM))
            .expect("opened");
        let seat = |cx: &mut VisualTestContext| {
            shared.seats.read_with(cx, |seats, _| seats.seat(instance))
        };
        let placed = |cx: &mut VisualTestContext| {
            seat(cx).expect("a seat").read_with(cx, |seat, _| {
                let covered = seat.placed().hidden;
                (
                    seat.in_front(),
                    seat.keys_free(),
                    seat.web_covered(),
                    covered,
                )
            })
        };
        assert_eq!(
            placed(cx),
            (true, true, false, false),
            "on top: in front, the keys its, its pages shown"
        );

        root.update(cx, |root, cx| root.more(cx));
        cx.run_until_parked();
        assert_eq!(
            placed(cx),
            (true, false, true, false),
            "the keys and the pages under the program's menu"
        );

        root.update(cx, |root, cx| root.back(cx));
        cx.run_until_parked();
        assert!(
            root.read_with(cx, |root, _| root.sheet.is_none()),
            "Back kept the sheet"
        );
        assert_eq!(
            placed(cx),
            (true, true, false, false),
            "the keys and the pages back with the sheet gone"
        );

        let lock = |is_closed| crate::os::Lock {
            stands: crate::os::LockStands::On,
            asks_for: crate::os::LockAsksFor::Face,
            is_closed,
        };
        crate::os::lock_stands(lock(true));
        cx.run_until_parked();
        assert_eq!(
            placed(cx),
            (false, true, false, false),
            "nobody sees it under the closed lock, so it is not in front"
        );
        crate::os::lock_stands(lock(false));
        cx.run_until_parked();
        assert_eq!(
            placed(cx),
            (true, true, false, false),
            "in front again as the lock opens"
        );
        root.update(cx, |root, cx| root.back(cx));
        cx.run_until_parked();
        assert_eq!(top(&stack, cx), None, "Back did not pop");
        assert_eq!(
            placed(cx),
            (true, false, false, false),
            "a program sliding off is drawn, in front, without the keys, its pages with it"
        );
        run_out(cx);
        assert_eq!(
            placed(cx),
            (false, false, true, true),
            "a program left stays seated, out of front, its pages hidden, and waits for no draw"
        );

        let mut told = consent::queue(PROGRAM, 0, Default::default()).expect("queued");
        root.update(cx, |root, cx| root.consent_moved(cx));
        cx.run_until_parked();
        assert!(
            root.read_with(cx, |root, _| root.consent.is_some()),
            "the ask did not show"
        );
        root.update(cx, |root, cx| root.back(cx));
        assert_eq!(
            futures::FutureExt::now_or_never(told.answer()),
            Some(Some(false)),
            "Back did not refuse the ask"
        );

        cx.update(|_, cx| handed_on(Signal::MemoryWarning, cx));
        assert!(
            seat(cx).is_none(),
            "the seat of a program left outlived the warning"
        );

        let connected = ducktape_host::session::SessionState {
            connected: true,
            ..Default::default()
        };
        shared.session.update(cx, |session, cx| {
            session.seed(connected, cx);
            session.disconnect(cx)
        });
        cx.run_until_parked();
        assert!(
            shared.rail.read_with(cx, |rail, _| rail.rows().is_empty()),
            "the left network's programs are still listed"
        );
        root.update(cx, |root, cx| {
            root.take_link(format!("duck://{PROGRAM}"), cx)
        });
        cx.run_until_parked();
        assert_eq!(
            top(&stack, cx),
            None,
            "a link opened against the left network's list"
        );
        shared.rail.update(cx, |rail, cx| {
            rail.read_off(Roster::listing(&[PROGRAM]), cx)
        });
        cx.run_until_parked();
        assert_eq!(
            top(&stack, cx),
            Some(PROGRAM),
            "the link held over the leave did not open on the next list"
        );
    }

    fn one_page(
        root: &Entity<Root>,
        program: &'static str,
        children: Vec<view_wire::Node>,
        cx: &mut VisualTestContext,
    ) {
        let shared = root.read_with(cx, |root, _| root.shared.clone());
        let shown = view_wire::Frame {
            root: Some(view_page_of("page", 0, false, children)),
            ..Default::default()
        };
        let still = view_wire::Frame {
            unchanged: true,
            ..Default::default()
        };
        let network = &shared.net.network;
        ducktape_host::runtime::seat_ticking_for_test(network, program, 320, &[shown, still]);
        root.update(cx, |root, cx| root.open(program, cx));
        run_out(cx);
        run_out(cx);
    }

    fn marked_row(back: bool) -> view_wire::Node {
        let style = div()
            .h(px(look::HEADER))
            .flex()
            .items_center()
            .pl(px(8.))
            .pr(px(96.))
            .style()
            .clone();
        let words = div().flex_1().min_w_0().h(px(20.)).style().clone();
        view_wire::Node::Container(view_wire::ContainerNode {
            id: Some(view_wire::ElementIdWire::Name("row".into())),
            style: ducktape_host::render::test_style(style),
            interactivity: Some(Box::new(view_wire::Interactivity {
                title_row: Some(view_wire::TitleRow { back, rises: false }),
                ..Default::default()
            })),
            children: vec![view_wire::Node::Container(view_wire::ContainerNode {
                id: None,
                style: ducktape_host::render::test_style(words),
                interactivity: None,
                children: Vec::new(),
            })],
        })
    }

    fn told_height(root: &Entity<Root>, cx: &mut VisualTestContext) -> f32 {
        let body = root.read_with(cx, |root, cx| root.seat_on_screen(cx)?.read(cx).body());
        body.expect("the program on top is placed").1
    }

    #[gpui_kit::test]
    fn the_controls_stand_in_the_title_row_a_view_marks(cx: &mut TestAppContext) {
        const LEADS: &str = "phone-row-test";
        const RETURNS: &str = "phone-row-with-back-test";
        let (root, _, cx) = phone(cx);
        one_page(&root, LEADS, vec![marked_row(false)], cx);
        let back = cx.debug_bounds("title-row/back").expect("the way back");
        let more = cx.debug_bounds("title-row/more").expect("the menu");
        let width = root.read_with(cx, |root, _| root.width);
        assert_eq!(back.left(), px(8.), "first in the row");
        assert_eq!(more.right(), px(width - 8.), "last, in the room once kept");
        assert_eq!(back.top(), more.top());
        let whole = told_height(&root, cx);

        cx.simulate_click(more.center(), gpui_kit::Modifiers::none());
        run_out(cx);
        assert_eq!(
            root.read_with(cx, |root, _| root.sheet),
            Some(Sheet::Program(LEADS))
        );
        let menu = cx.debug_bounds("sheet/about");
        assert!(menu.is_some(), "a menu the keys go to and nobody sees");
        root.update(cx, |root, cx| root.close_sheet(cx));
        run_out(cx);
        cx.simulate_click(back.center(), gpui_kit::Modifiers::none());
        run_out(cx);
        let home = |root: &Root, cx: &App| root.page(cx) == Page::Root(Tab::Home);
        assert!(root.read_with(cx, home), "the way back leads to Home");

        one_page(&root, RETURNS, vec![marked_row(true)], cx);
        assert!(cx.debug_bounds("title-row/back").is_none(), "two ways back");
        assert!(cx.debug_bounds("title-row/more").is_some());
        assert_eq!(told_height(&root, cx), whole);
    }

    #[gpui_kit::test]
    fn a_view_with_no_title_row_is_drawn_under_the_shells(cx: &mut TestAppContext) {
        const BARE: &str = "phone-no-row-test";
        const MARKED: &str = "phone-one-row-test";
        ducktape_host::contract::testing::touch_first_for_test(true);
        let (root, _, cx) = phone(cx);
        one_page(&root, MARKED, vec![marked_row(false)], cx);
        let whole = told_height(&root, cx);
        one_page(&root, BARE, vec![strip(Some("top"), 100., Some(2000.))], cx);
        let [top] = swipe::published().claimed[..] else {
            panic!("the view's first line is not drawn");
        };
        let row = cx.debug_bounds("title-row/back").expect("the way back");
        assert!(row.bottom() <= top.bounds.top(), "the row covers the view");
        assert_eq!(told_height(&root, cx), whole - look::HEADER);

        cx.simulate_click(row.center(), gpui_kit::Modifiers::none());
        run_out(cx);
        assert_eq!(
            root.read_with(cx, |root, cx| root.page(cx).unseated()),
            Page::Program(MARKED, 0),
            "back to the program under it"
        );
        ducktape_host::contract::testing::touch_first_for_test(false);
    }

    /// A view's frame root showing the page `key`, a title row at its top,
    /// `depth` over its root, hearing Back when `back`.
    fn view_page(key: &str, depth: u32, back: bool) -> view_wire::Node {
        view_page_of(key, depth, back, vec![marked_row(back)])
    }

    /// [`view_page`] holding `children`, top to bottom.
    fn view_page_of(
        key: &str,
        depth: u32,
        back: bool,
        children: Vec<view_wire::Node>,
    ) -> view_wire::Node {
        let style = ducktape_host::render::test_style(div().size_full().style().clone());
        let column =
            ducktape_host::render::test_style(div().size_full().flex().flex_col().style().clone());
        let page = view_wire::Node::Container(view_wire::ContainerNode {
            id: Some(view_wire::ElementIdWire::Name(key.into())),
            style: column,
            interactivity: Some(Box::new(view_wire::Interactivity {
                page: Some(depth),
                ..Default::default()
            })),
            children,
        });
        view_wire::Node::Container(view_wire::ContainerNode {
            id: Some(view_wire::ElementIdWire::Name("view".into())),
            style,
            interactivity: Some(Box::new(view_wire::Interactivity {
                on_back: back.then_some(5),
                ..Default::default()
            })),
            children: vec![page],
        })
    }

    /// The tree of the view on top.
    fn view_tree(root: &Entity<Root>, cx: &mut VisualTestContext) -> Entity<ViewTree> {
        root.read_with(cx, |root, cx| root.seat_on_screen(cx)?.read(cx).tree())
            .expect("the view's tree")
    }

    /// Inside a program above its root page, iOS's edge swipe drags the
    /// view's own page, not the program: the shell moves nothing of its
    /// own and no frame is asked for; let go short, the page slides back
    /// and the view hears nothing; let go past the rule, the view hears
    /// Back, and a page it did not pop to (it answered nothing new) slides
    /// back. Under an alert of the shell's, nothing of the view's follows.
    #[gpui_kit::test]
    fn the_edge_swipe_drags_a_views_page_inside_it(cx: &mut TestAppContext) {
        const SWIPED: &str = "phone-swipe-test";
        ducktape_host::contract::testing::touch_first_for_test(true);
        // the view's root page, a page pushed over it on the next tick,
        // then nothing new on every tick after, a Back's included
        let frame = |root, busy| view_wire::Frame {
            root: Some(root),
            busy,
            ..Default::default()
        };
        let (root, stack, cx) = phone(cx);
        let shared = root.read_with(cx, |root, _| root.shared.clone());
        ducktape_host::runtime::seat_ticking_for_test(
            &shared.net.network,
            SWIPED,
            320,
            &[
                frame(view_page("rooms", 0, false), true),
                frame(view_page("room", 1, true), false),
                view_wire::Frame {
                    unchanged: true,
                    ..Default::default()
                },
            ],
        );
        root.update(cx, |root, cx| root.open(SWIPED, cx));
        run_out(cx);
        run_out(cx);
        let tree = view_tree(&root, cx);
        let finger = |cx: &mut VisualTestContext| tree.read_with(cx, |tree, _| tree.page_finger());
        let sliding = |cx: &mut VisualTestContext| tree.read_with(cx, |tree, _| tree.page_moving());
        let backs = || {
            ducktape_host::runtime::ticks_for_test(&shared.net.network, SWIPED)
                .iter()
                .flatten()
                .filter(|event| matches!(event, view_wire::Event::Back { .. }))
                .count()
        };
        let shell_moves = |cx: &mut VisualTestContext| {
            root.read_with(cx, |root, _| (root.dragged, root.moving.is_some()))
        };

        let width = root.read_with(cx, |root, _| root.width);
        root.update(cx, |root, cx| root.drag(width / 4., 0., cx));
        cx.run_until_parked();
        assert_eq!(
            finger(cx),
            Some((0.25, false)),
            "the view's page did not follow"
        );
        assert_eq!(
            shell_moves(cx),
            (None, false),
            "the shell moved the program"
        );
        assert_eq!(
            frames(cx),
            0,
            "a drag asks for no frame: the finger moves it"
        );

        root.update(cx, |root, cx| root.drag_cancelled(cx));
        cx.run_until_parked();
        assert_eq!(finger(cx), None);
        assert!(sliding(cx), "let go short, the page did not slide back");
        run_out(cx);
        assert_eq!(backs(), 0, "a swipe let go short sent the view Back");
        assert_eq!(frames(cx), 0, "a frame asked for once still");

        root.update(cx, |root, cx| root.drag(width / 2., 0., cx));
        root.update(cx, |root, cx| root.back(cx));
        cx.run_until_parked();
        assert_eq!(backs(), 1, "Back did not reach the view");
        assert_eq!(top(&stack, cx), Some(SWIPED), "the shell left the program");
        assert_eq!(
            shell_moves(cx),
            (None, false),
            "the shell moved the program"
        );
        assert_eq!(finger(cx), None, "the page held on past the view's answer");
        assert!(sliding(cx), "a page the view did not pop to stayed off");
        run_out(cx);
        assert_eq!(frames(cx), 0, "a frame asked for once still");

        root.update(cx, |root, _| {
            root.alert = Some((Phrase::as_is("Alert"), Phrase::as_is("Over the program")))
        });
        root.update(cx, |root, cx| root.drag(width / 4., 0., cx));
        assert_eq!(finger(cx), None, "the view's page followed under an alert");
        ducktape_host::contract::testing::touch_first_for_test(false);
    }

    /// A box `height` points tall across the page, its id `id` when it has
    /// one, scrolling sideways over `content` points of width when that is
    /// given.
    fn strip(id: Option<&str>, height: f32, content: Option<f32>) -> view_wire::Node {
        let mut style = div().w_full().h(px(height)).flex_none().style().clone();
        let mut children = Vec::new();
        if let Some(width) = content {
            style.overflow.x = Some(gpui_kit::Overflow::Scroll);
            let inner = div().w(px(width)).h(px(height)).flex_none().style().clone();
            children.push(view_wire::Node::Container(view_wire::ContainerNode {
                id: None,
                style: ducktape_host::render::test_style(inner),
                interactivity: None,
                children: Vec::new(),
            }));
        }
        let named_by_its_width = content.map(|width| {
            let mut scrolls = view_wire::Interactivity::default();
            scrolls.aria.label = Some(width.to_string().into());
            Box::new(scrolls)
        });
        view_wire::Node::Container(view_wire::ContainerNode {
            id: id.map(|id| view_wire::ElementIdWire::Name(id.into())),
            style: ducktape_host::render::test_style(style),
            interactivity: named_by_its_width,
            children,
        })
    }

    #[gpui_kit::test]
    fn a_swipe_from_anywhere_begins_unless_a_scroller_under_it_scrolls_back(
        cx: &mut TestAppContext,
    ) {
        const SWIPED: &str = "phone-anywhere-test";
        ducktape_host::contract::testing::touch_first_for_test(true);
        let frame = |root, busy| view_wire::Frame {
            root: Some(root),
            busy,
            ..Default::default()
        };
        let room = vec![
            strip(None, 200., None),
            strip(Some("wide"), 100., Some(2000.)),
            strip(Some("fits"), 100., Some(10.)),
        ];
        let (root, _, cx) = phone(cx);
        let shared = root.read_with(cx, |root, _| root.shared.clone());
        ducktape_host::runtime::seat_ticking_for_test(
            &shared.net.network,
            SWIPED,
            320,
            &[
                frame(view_page("rooms", 0, false), true),
                frame(view_page_of("room", 1, true, room), false),
                view_wire::Frame {
                    unchanged: true,
                    ..Default::default()
                },
            ],
        );
        run_out(cx);
        assert!(!swipe::published().open, "a swipe began at Home");
        root.update(cx, |root, cx| root.open(SWIPED, cx));
        run_out(cx);
        run_out(cx);

        let shown = swipe::published();
        assert!(shown.open, "no swipe begins over a page pushed in a view");
        let [wide] = shown.claimed[..] else {
            panic!("not one box takes a sideways drag: {:?}", shown.claimed);
        };
        let wide = wide.bounds;
        assert_eq!(wide.size.height, px(100.));
        let rightward = point(px(300.), px(40.));
        assert!(
            swipe::begins_here(wide.center(), rightward),
            "no swipe began over a scroller at its start"
        );
        scroll_sideways(wide.center(), -300., cx);
        assert!(
            !swipe::begins_here(wide.center(), rightward),
            "a swipe began over a scroller that scrolls back"
        );
        let above = point(wide.center().x, wide.top() - px(50.));
        assert!(swipe::begins_here(above, rightward), "over plain content");
        let fits = point(wide.center().x, wide.bottom() + px(50.));
        assert!(
            swipe::begins_here(fits, rightward),
            "over a scroller that fits"
        );

        // the left edge's swipe, begun over the scroller, drags the page
        let tree = view_tree(&root, cx);
        let finger = |cx: &mut VisualTestContext| tree.read_with(cx, |tree, _| tree.page_finger());
        root.update(cx, |root, cx| root.drag(40., 0., cx));
        frames(cx);
        assert!(
            finger(cx).is_some(),
            "the edge's swipe did not drag the page"
        );
        assert!(!swipe::published().open, "a swipe began under a finger");
        root.update(cx, |root, cx| root.drag_cancelled(cx));
        frames(cx);
        assert!(!swipe::published().open, "a swipe began as the page slid");
        run_out(cx);
        assert!(swipe::published().open);

        root.update(cx, |root, cx| {
            root.alert(Phrase::as_is("Alert"), Phrase::as_is("Over the view"), cx)
        });
        run_out(cx);
        assert!(!swipe::published().open, "a swipe began under an alert");
        ducktape_host::contract::testing::touch_first_for_test(false);
    }

    fn scroll_sideways(at: gpui_kit::Point<gpui_kit::Pixels>, by: f32, cx: &mut VisualTestContext) {
        use gpui_kit::{ScrollDelta, ScrollEvent, ScrollSource, TouchPhase};
        let step = |by: f32, touch_phase| ScrollEvent {
            position: at,
            delta: ScrollDelta::Pixels(point(px(by), px(0.))),
            touch_phase,
            source: ScrollSource::Touch,
            ..Default::default()
        };
        cx.simulate_event(step(0., TouchPhase::Started));
        cx.simulate_event(step(by, TouchPhase::Moved));
        cx.simulate_event(step(0., TouchPhase::Ended));
        run_out(cx);
    }

    fn page_frame(key: &str, depth: u32, back: bool, busy: bool) -> view_wire::Frame {
        view_wire::Frame {
            root: Some(view_page(key, depth, back)),
            busy,
            ..Default::default()
        }
    }

    fn open_ticking(
        root: &Entity<Root>,
        program: &'static str,
        frames: &[view_wire::Frame],
        cx: &mut VisualTestContext,
    ) -> u64 {
        let network = root.read_with(cx, |root, _| root.shared.net.network.clone());
        ducktape_host::runtime::seat_ticking_for_test(&network, program, 320, frames);
        let instance = root.update(cx, |root, cx| root.open_as(program, Arrival::Link, cx));
        run_out(cx);
        run_out(cx);
        instance
    }

    fn swipe_back_from_the_middle(root: &Entity<Root>, cx: &mut VisualTestContext) -> bool {
        let width = root.read_with(cx, |root, _| root.width);
        let start = point(px(width / 2.), px(400.));
        if !swipe::begins_here(start, point(px(300.), px(20.))) {
            return false;
        }
        root.update(cx, |root, cx| root.drag(width * 0.75, 0., cx));
        frames(cx);
        true
    }

    fn page_left(key: &str, cx: &mut VisualTestContext) -> Option<f32> {
        cx.update(|window, cx| {
            ducktape_host::render::draw_frame(window, cx);
            let page = view_wire::ElementIdWire::Name(key.into());
            let page = window.try_find(ducktape_host::render::native_id(&page));
            page.map(|page| f32::from(page.bounds().left()))
        })
    }

    #[gpui_kit::test]
    fn a_swipe_from_anywhere_leaves_the_page_a_link_landed_on(cx: &mut TestAppContext) {
        const LINKED: &str = "phone-swipe-linked-test";
        ducktape_host::contract::testing::touch_first_for_test(true);
        let (root, stack, cx) = phone(cx);
        let network = root.read_with(cx, |root, _| root.shared.net.network.clone());
        let rooms = || page_frame("rooms", 0, false, true);
        let landed = page_frame("room", 1, false, false);
        let ticks = [rooms(), landed, page_frame("rooms", 0, false, false)];
        let instance = open_ticking(&root, LINKED, &ticks, cx);
        ducktape_host::runtime::listen_for_returns_for_test(&network, LINKED, instance);
        let visit = Navigation::Visit(b"room/9".to_vec());
        root.update(cx, |root, cx| root.navigated(instance, &visit, cx));
        run_out(cx);

        assert!(
            swipe_back_from_the_middle(&root, cx),
            "Back leads to the view's root, and no swipe began"
        );
        let width = root.read_with(cx, |root, _| root.width);
        let room = page_left("room", cx).expect("the page under the finger");
        assert!(
            (room - width * 0.75).abs() < 1.,
            "it did not follow: {room}"
        );
        assert!(page_left("rooms", cx).is_some(), "the root is not under it");
        let_go(&root, cx);
        cx.run_until_parked();
        let room = page_left("room", cx).expect("the page going");
        assert!((room - width * 0.75).abs() < 1., "it jumped to {room}");
        run_out(cx);
        assert_eq!(page_left("room", cx), None, "the page left stayed");
        assert_eq!(page_left("rooms", cx), Some(0.));
        assert_eq!(top(&stack, cx), Some(LINKED), "Back left the program");
        assert!(
            swipe_back_from_the_middle(&root, cx),
            "none begins to leave it"
        );
        let_go(&root, cx);
        run_out(cx);
        assert_eq!(top(&stack, cx), None);
        ducktape_host::contract::testing::touch_first_for_test(false);
    }

    #[gpui_kit::test]
    fn a_swipe_from_anywhere_returns_to_the_place_a_link_was_followed_from(
        cx: &mut TestAppContext,
    ) {
        const LINKED: &str = "phone-swipe-place-test";
        ducktape_host::contract::testing::touch_first_for_test(true);
        let (root, stack, cx) = phone(cx);
        let network = root.read_with(cx, |root, _| root.shared.net.network.clone());
        let ticks = [
            page_frame("first", 1, false, true),
            page_frame("second", 1, false, false),
            page_frame("first", 1, false, false),
        ];
        let instance = open_ticking(&root, LINKED, &ticks, cx);
        ducktape_host::runtime::listen_for_returns_for_test(&network, LINKED, instance);
        for place in [b"first", b"other"] {
            let visit = Navigation::Visit(place.to_vec());
            root.update(cx, |root, cx| root.navigated(instance, &visit, cx));
        }
        run_out(cx);

        assert!(
            swipe_back_from_the_middle(&root, cx),
            "Back leads to another place of the view, and no swipe began"
        );
        let width = root.read_with(cx, |root, _| root.width);
        let second = page_left("second", cx).expect("the page under the finger");
        assert!((second - width * 0.75).abs() < 1., "it did not follow");
        let_go(&root, cx);
        cx.run_until_parked();
        let second = page_left("second", cx).expect("the page going");
        assert!((second - width * 0.75).abs() < 1., "it jumped to {second}");
        run_out(cx);
        assert_eq!(page_left("second", cx), None, "the page left stayed");
        assert_eq!(page_left("first", cx), Some(0.));
        assert_eq!(top(&stack, cx), Some(LINKED), "Back left the program");
        ducktape_host::contract::testing::touch_first_for_test(false);
    }

    #[gpui_kit::test]
    fn a_swipe_from_anywhere_pops_a_page_whose_parent_was_never_drawn(cx: &mut TestAppContext) {
        const DEEP: &str = "phone-swipe-deep-test";
        ducktape_host::contract::testing::touch_first_for_test(true);
        let (root, stack, cx) = phone(cx);
        let ticks = [
            page_frame("room", 1, true, false),
            page_frame("rooms", 0, false, false),
        ];
        open_ticking(&root, DEEP, &ticks, cx);

        assert!(
            swipe_back_from_the_middle(&root, cx),
            "the view hears Back, and no swipe began"
        );
        let width = root.read_with(cx, |root, _| root.width);
        let room = page_left("room", cx).expect("the page under the finger");
        assert!(
            (room - width * 0.75).abs() < 1.,
            "it did not follow: {room}"
        );
        let_go(&root, cx);
        cx.run_until_parked();
        let room = page_left("room", cx).expect("the page going");
        assert!((room - width * 0.75).abs() < 1., "it jumped to {room}");
        run_out(cx);
        assert_eq!(page_left("room", cx), None, "the page popped stayed");
        assert_eq!(page_left("rooms", cx), Some(0.));
        assert_eq!(top(&stack, cx), Some(DEEP), "Back left the program");
        ducktape_host::contract::testing::touch_first_for_test(false);
    }

    #[gpui_kit::test]
    fn a_swipe_from_anywhere_goes_back_under_reduce_motion(cx: &mut TestAppContext) {
        let (root, stack, cx) = phone(cx);
        cx.update(|_, cx| cx.set_reduce_motion(true));
        root.update(cx, |root, cx| root.open(PROGRAM, cx));
        run_out(cx);
        assert!(
            swipe_back_from_the_middle(&root, cx),
            "no swipe begins under Reduce Motion"
        );
        assert_eq!(root.read_with(cx, |root, _| root.dragged), None);
        let_go(&root, cx);
        run_out(cx);
        assert_eq!(top(&stack, cx), None);
    }

    /// The tabs' swipe under way: the tab it settles beside, its offset at
    /// the start and its speed there.
    fn settling(
        root: &Entity<Root>,
        cx: &mut VisualTestContext,
    ) -> Option<(Option<Tab>, f32, f32)> {
        root.read_with(cx, |root, _| match root.paging {
            Some(Paging::Settling { beside, tween }) => Some((beside, tween.from, tween.velocity)),
            _ => None,
        })
    }

    /// At Home's root a sideways swipe let go past the rule lands on Notifications,
    /// which slides the rest of the way in and then asks for no frame; the
    /// same swipe on a program pushed over Notifications goes back to Notifications, not to a
    /// tab, and one the other way there does nothing.
    #[gpui_kit::test]
    fn a_sideways_swipe_at_a_tab_root_lands_beside_and_on_a_pushed_page_goes_back(
        cx: &mut TestAppContext,
    ) {
        let (root, stack, cx) = phone(cx);
        run_out(cx);
        let shown = swipe::published();
        assert!(shown.tabs && !shown.open, "no tabs' swipe begins at Home");
        let width = root.read_with(cx, |root, _| root.width);
        let tab = |cx: &mut VisualTestContext| stack.read_with(cx, |stack, _| stack.tab());
        let swipe = |x: f32, cx: &mut VisualTestContext| {
            root.update(cx, |root, cx| root.drag(x, 0., cx));
            let_go(&root, cx);
            cx.run_until_parked();
        };

        swipe(-width * 0.75, cx);
        assert_eq!(
            tab(cx),
            Tab::Notifications,
            "the swipe did not land on Notifications"
        );
        assert_eq!(settling(&root, cx), Some((Some(Tab::Home), 0.25, 0.)));
        assert!(frames(cx) > 0, "Notifications settling asked for no frame");
        run_out(cx);
        assert_eq!(settling(&root, cx), None, "Notifications settled for ever");
        assert_eq!(
            frames(cx),
            0,
            "a frame asked for once Notifications was still"
        );

        root.update(cx, |root, cx| _ = root.open(PROGRAM, cx));
        run_out(cx);
        assert!(
            !swipe::published().tabs,
            "the tabs' swipe began over a program"
        );
        root.update(cx, |root, cx| root.drag(-width * 0.75, 0., cx));
        assert_eq!(
            root.read_with(cx, |root, _| root.dragged),
            Some(0.),
            "dragged leftward"
        );
        let_go(&root, cx);
        run_out(cx);
        assert_eq!(
            (tab(cx), top(&stack, cx)),
            (Tab::Notifications, Some(PROGRAM))
        );
        swipe(width * 0.75, cx);
        assert_eq!(
            (tab(cx), top(&stack, cx)),
            (Tab::Notifications, None),
            "the swipe on the program did not go back to Notifications"
        );
        run_out(cx);

        // a program pushed while the finger pages the tabs stays, let go
        // past the rule, and so does the tab under it
        root.update(cx, |root, cx| root.drag(-width * 0.75, 0., cx));
        root.update(cx, |root, cx| _ = root.open(PROGRAM, cx));
        let_go(&root, cx);
        run_out(cx);
        assert_eq!(
            (tab(cx), top(&stack, cx)),
            (Tab::Notifications, Some(PROGRAM)),
            "the let go picked a tab over the program"
        );
    }

    #[gpui_kit::test]
    fn homes_swipe_to_the_right_pulls_the_network_drawer_in_and_out(cx: &mut TestAppContext) {
        let (root, stack, cx) = phone(cx);
        run_out(cx);
        let width = root.read_with(cx, |root, _| root.width);
        let drawer = |cx: &mut VisualTestContext| {
            root.read_with(cx, |root, _| match root.drawer {
                None => "shut",
                Some(networks::Drawer::Held { .. }) => "held",
                Some(networks::Drawer::Settling { open: true, .. }) => "opening",
                Some(networks::Drawer::Settling { open: false, .. }) => "shutting",
                Some(networks::Drawer::Open) => "open",
            })
        };
        let drawn = |cx: &mut VisualTestContext| {
            cx.update(ducktape_host::render::draw_frame);
            cx.debug_bounds("networks")
        };
        let tab = |cx: &mut VisualTestContext| stack.read_with(cx, |stack, _| stack.tab());
        let open_it = |cx: &mut VisualTestContext| {
            root.update(cx, |root, cx| root.drag(width * 0.75, 0., cx));
            let_go(&root, cx);
            run_out(cx);
        };

        root.update(cx, |root, cx| root.drag(width / 4., 0., cx));
        assert_eq!(
            drawer(cx),
            "held",
            "Home's swipe to the right held no drawer"
        );
        assert!(
            root.read_with(cx, |root, _| root.paging.is_none()),
            "the tabs paged too"
        );
        let held = drawn(cx).expect("the drawer not drawn under the finger");
        let_go(&root, cx);
        assert_eq!(drawer(cx), "shutting", "let go short, it stayed");
        run_out(cx);
        assert_eq!((drawer(cx), drawn(cx)), ("shut", None));

        root.update(cx, |root, cx| root.drag(width * 0.75, 0., cx));
        let_go(&root, cx);
        assert_eq!(drawer(cx), "opening", "let go past the rule, it went back");
        run_out(cx);
        assert_eq!(drawer(cx), "open");
        let open = drawn(cx).expect("the open drawer not drawn");
        assert!(
            open.left() > held.left(),
            "the drawer did not come in further"
        );
        assert_eq!(frames(cx), 0, "a frame asked for once the drawer was still");
        let shown = swipe::published();
        assert!(shown.drawer, "no swipe begins on the open drawer");
        assert!(!shown.tabs, "the tabs' swipe begins under the drawer");

        root.update(cx, |root, cx| root.drag(-width / 2., 0., cx));
        let_go(&root, cx);
        run_out(cx);
        assert_eq!(
            (drawer(cx), tab(cx)),
            ("shut", Tab::Home),
            "a swipe left kept it"
        );

        open_it(cx);
        root.update(cx, |root, cx| root.drag(-width / 2., 0., cx));
        root.update(cx, |root, cx| root.drag_cancelled(cx));
        assert_eq!(drawer(cx), "opening", "a cancelled swipe shut it");
        run_out(cx);

        root.update(cx, |root, cx| root.back(cx));
        assert_eq!(drawer(cx), "shutting", "Back did not shut it");
        run_out(cx);

        open_it(cx);
        cx.update(|window, cx| {
            root.update(cx, |root, cx| {
                root.pick_from_drawer(ducktape_host::session::NetworkAction::Add, window, cx)
            })
        });
        let sheet = root.read_with(cx, |root, _| root.sheet);
        assert_eq!((drawer(cx), sheet), ("shutting", Some(Sheet::Switch)));
        run_out(cx);
        root.update(cx, |root, cx| root.close_sheet(cx));
        run_out(cx);

        root.update(cx, |root, cx| root.drag(-width * 0.75, 0., cx));
        let_go(&root, cx);
        run_out(cx);
        assert_eq!(
            (drawer(cx), tab(cx)),
            ("shut", Tab::Notifications),
            "Home's swipe left"
        );
    }

    #[gpui_kit::test]
    fn the_drawers_add_row_lines_up_with_the_network_rows(cx: &mut TestAppContext) {
        use ducktape_host::backend::RecentEndpoint;
        let (root, _, cx) = phone(cx);
        let shared = root.read_with(cx, |root, _| root.shared.clone());
        let known = ducktape_host::session::KnownState::reached(vec![RecentEndpoint {
            url: "http://127.0.0.1:1".into(),
            network: "testkit".into(),
            ..RecentEndpoint::default()
        }]);
        shared.known.update(cx, |it, cx| it.seed(known, cx));
        run_out(cx);
        let width = root.read_with(cx, |root, _| root.width);
        root.update(cx, |root, cx| root.drag(width * 0.75, 0., cx));
        let_go(&root, cx);
        run_out(cx);
        cx.update(ducktape_host::render::draw_frame);
        let bounds = |id: &'static str, cx: &mut VisualTestContext| {
            cx.debug_bounds(id)
                .unwrap_or_else(|| panic!("{id} not drawn"))
        };
        let (add, tile) = (bounds("networks/add", cx), bounds("networks/add/mark", cx));
        let label = bounds("networks/add/label", cx);
        let (initial, name) = (
            bounds("networks/http://127.0.0.1:1/mark", cx),
            bounds("networks/http://127.0.0.1:1/label", cx),
        );
        assert_eq!(add.size.height, px(look::SHEET_ROW), "the add row's height");
        assert_eq!(
            tile.origin.x - add.origin.x,
            px(look::gap::SM),
            "the + tile's inset"
        );
        assert_eq!(
            (tile.origin.x, tile.size),
            (initial.origin.x, initial.size),
            "the + tile beside a network's initial"
        );
        assert_eq!(
            label.origin.x, name.origin.x,
            "the label off the names' column"
        );
    }

    /// The tab beside slides in next to the one on screen under the finger,
    /// the bar staying still under both; let go short (or ended by the OS),
    /// the tab on screen slides back from the finger at its speed; a short
    /// fast flick goes
    /// on; past the bar's end the screen resists and settles back from
    /// rest; a Back under the finger, a tab picked in the bar or a view's
    /// way to a tab ends the tabs' swipe at once. Nothing pages under an
    /// alert or Reduce Motion.
    #[gpui_kit::test]
    fn the_tabs_follow_the_finger_and_settle_as_a_pop_does(cx: &mut TestAppContext) {
        let (root, stack, cx) = phone(cx);
        let width = root.read_with(cx, |root, _| root.width);
        let tab = |cx: &mut VisualTestContext| stack.read_with(cx, |stack, _| stack.tab());
        let drawn = |id: &'static str, cx: &mut VisualTestContext| {
            cx.update(ducktape_host::render::draw_frame);
            cx.debug_bounds(id)
        };
        let pick = |tab: Tab, cx: &mut VisualTestContext| {
            root.update(cx, |root, cx| root.pick(tab, cx));
            run_out(cx);
        };
        pick(Tab::Account, cx);
        let (row, bar) = (drawn("account/add-network", cx), drawn("tab/account", cx));
        let (row, bar) = (row.expect("Account drawn"), bar.expect("the bar drawn"));
        pick(Tab::Notifications, cx);
        assert_eq!(
            drawn("account/add-network", cx),
            None,
            "Account drawn under Notifications"
        );

        root.update(cx, |root, cx| root.drag(-width / 4., 0., cx));
        let beside = drawn("account/add-network", cx).expect("Account not drawn beside");
        let shift = f32::from(beside.left() - row.left());
        assert!(
            (shift - width * 0.75).abs() < 1.,
            "Account {shift} in, not {}",
            width * 0.75
        );
        assert_eq!(
            drawn("tab/account", cx),
            Some(bar),
            "the bar moved with the tabs"
        );
        root.update(cx, |root, cx| root.drag(-width / 4., width / 2., cx));
        let_go(&root, cx);
        assert_eq!(
            tab(cx),
            Tab::Notifications,
            "let go short and moving back, it went on"
        );
        assert_eq!(settling(&root, cx), Some((Some(Tab::Account), -0.25, 0.5)));
        run_out(cx);

        // ended by UIKit past the rule: back into place all the same
        root.update(cx, |root, cx| root.drag(-width * 0.75, 0., cx));
        root.update(cx, |root, cx| root.drag_cancelled(cx));
        assert_eq!(tab(cx), Tab::Notifications, "a cancelled swipe went on");
        run_out(cx);

        // a width and a half a second, let go an eighth in
        root.update(cx, |root, cx| root.drag(-width / 8., -width * 1.5, cx));
        let_go(&root, cx);
        assert_eq!(tab(cx), Tab::Account, "a fast short flick did not go on");
        assert_eq!(
            settling(&root, cx),
            Some((Some(Tab::Notifications), 0.875, -1.5))
        );
        run_out(cx);

        // past Account, the bar's end: Account resists, and nothing comes in
        root.update(cx, |root, cx| root.drag(-width / 2., -width, cx));
        let resisted = swipe::resisted(-width / 2., width);
        let drawn_at = drawn("account/add-network", cx)
            .expect("Account drawn")
            .left();
        let moved = f32::from(drawn_at - row.left());
        assert!(
            (moved - resisted).abs() < 1.,
            "Account {moved} in, not {resisted}"
        );
        assert!(
            resisted > -width / 2.,
            "Account did not resist past the end"
        );
        let_go(&root, cx);
        let back = Some((None, resisted / width, 0.));
        assert_eq!((tab(cx), settling(&root, cx)), (Tab::Account, back));
        run_out(cx);

        pick(Tab::Notifications, cx);
        root.update(cx, |root, cx| root.drag(width * 0.75, 0., cx));
        root.update(cx, |root, cx| root.back(cx));
        assert_eq!(settling(&root, cx), None, "a Back under the finger");
        assert_eq!(tab(cx), Tab::Home);
        run_out(cx);

        root.update(cx, |root, cx| root.drag(-width * 0.75, 0., cx));
        let_go(&root, cx);
        assert!(
            settling(&root, cx).is_some(),
            "Notifications is not settling"
        );
        root.update(cx, |root, cx| root.pick(Tab::Account, cx));
        assert_eq!(
            settling(&root, cx),
            None,
            "a tab picked as the tabs settled"
        );
        root.update(cx, |root, cx| root.drag(width * 0.75, 0., cx));
        let_go(&root, cx);
        assert!(
            settling(&root, cx).is_some(),
            "Notifications is not settling"
        );
        root.update(cx, |root, cx| root.go_to(Tab::Home, cx));
        assert_eq!(
            settling(&root, cx),
            None,
            "a way to Home as the tabs settled"
        );
        run_out(cx);

        root.update(cx, |root, cx| {
            root.alert(Phrase::as_is("Alert"), Phrase::as_is("Over the tab"), cx)
        });
        run_out(cx);
        assert!(!swipe::published().tabs, "a swipe began under an alert");
        root.update(cx, |root, cx| root.drag(-width / 4., 0., cx));
        assert!(
            root.read_with(cx, |root, _| root.paging.is_none()),
            "paged under an alert"
        );
        root.update(cx, |root, cx| root.back(cx));
        run_out(cx);
        cx.update(|_, cx| cx.set_reduce_motion(true));
        run_out(cx);
        assert!(
            !swipe::published().tabs,
            "a swipe began under Reduce Motion"
        );
        root.update(cx, |root, cx| root.drag(-width / 4., 0., cx));
        assert!(
            root.read_with(cx, |root, _| root.paging.is_none()),
            "paged under Reduce Motion"
        );
        cx.update(|_, cx| cx.set_reduce_motion(false));
    }

    /// Flicks in a row, each let go before the last one's tab has settled,
    /// each catch that tab where it is and go on: Home to Account. A tab
    /// settling back from the bar's end is caught where it is drawn.
    #[gpui_kit::test]
    fn quick_flicks_catch_the_settling_tab_and_each_lands(cx: &mut TestAppContext) {
        let (root, stack, cx) = phone(cx);
        run_out(cx);
        let width = root.read_with(cx, |root, _| root.width);
        let tab = |cx: &mut VisualTestContext| stack.read_with(cx, |stack, _| stack.tab());
        let settled_at = |cx: &mut VisualTestContext| {
            root.read_with(cx, |root, cx| match root.paging {
                Some(Paging::Settling { tween, .. }) if !tween.done(motion::now(cx)) => {
                    tween.at(motion::now(cx))
                }
                _ => panic!("no tab settling"),
            })
        };
        let flick = |cx: &mut VisualTestContext| {
            root.update(cx, |root, cx| root.drag(-width / 8., -width * 1.5, cx));
            let_go(&root, cx);
        };
        flick(cx);
        assert_eq!(tab(cx), Tab::Notifications);
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(250));
        frames(cx);
        let at = settled_at(cx);
        assert!(at > 0., "the tab is not on its way in: {at}");
        assert!(
            swipe::published().tabs,
            "no swipe begins as the tab settles"
        );
        root.update(cx, |root, cx| root.drag(0., 0., cx));
        let caught = root.read_with(cx, |root, _| root.along(root.width));
        assert_eq!(caught, Some(at), "not caught where the tab was");
        flick(cx);
        assert_eq!(tab(cx), Tab::Account, "the flick did not land");
        run_out(cx);

        // past Account's end, caught on its way back
        root.update(cx, |root, cx| root.drag(-width / 2., 0., cx));
        let_go(&root, cx);
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(100));
        frames(cx);
        let at = settled_at(cx);
        root.update(cx, |root, cx| root.drag(0., 0., cx));
        let held = root.read_with(cx, |root, cx| {
            let along = root.along(root.width).unwrap();
            root.held_at(along, root.width, cx).0
        });
        assert!((held - at).abs() < 1e-4, "caught at {held}, drawn at {at}");
        run_out(cx);
    }

    /// A swipe from Home landing on Open lets the keys go from Home's
    /// filter, as a tab picked in the bar does.
    #[gpui_kit::test]
    fn a_swipe_landing_off_home_lets_its_filter_go(cx: &mut TestAppContext) {
        let (root, _, cx) = phone(cx);
        run_out(cx);
        cx.update(|window, cx| root.update(cx, |root, cx| root.filter(true, window, cx)));
        run_out(cx);
        let focused = |cx: &mut VisualTestContext| {
            cx.update(|window, cx| {
                let root = root.read(cx);
                root.search.read(cx).focus_handle(cx).is_focused(window)
            })
        };
        assert!(focused(cx), "the filter did not take the keys");
        let width = root.read_with(cx, |root, _| root.width);
        root.update(cx, |root, cx| root.drag(-width * 0.75, 0., cx));
        let_go(&root, cx);
        run_out(cx);
        assert!(!focused(cx), "Home's filter kept the keys on Open");
    }

    /// No swipe from anywhere begins while a program slides in; once it is
    /// still over Home, one does. Let go, a swipe is judged where and how
    /// fast it went, and the rest of the move starts at the finger's speed:
    /// short and moving back, the program slides back the other way; short
    /// and fast, it pops.
    #[gpui_kit::test]
    fn a_release_keeps_the_fingers_speed(cx: &mut TestAppContext) {
        let (root, stack, cx) = phone(cx);
        root.update(cx, |root, cx| root.open(PROGRAM, cx));
        frames(cx);
        assert!(
            !swipe::published().open,
            "a swipe began as the program slid in"
        );
        run_out(cx);
        assert!(swipe::published().open, "no swipe begins over a program");
        let width = root.read_with(cx, |root, _| root.width);
        let moving = |cx: &mut VisualTestContext| {
            root.read_with(cx, |root, _| {
                root.moving
                    .map(|it| (it.pop, it.tween.from, it.tween.velocity))
            })
        };

        root.update(cx, |root, cx| root.drag(width / 4., -width, cx));
        let_go(&root, cx);
        cx.run_until_parked();
        assert_eq!(moving(cx), Some((false, 0.75, 1.)));
        assert_eq!(
            top(&stack, cx),
            Some(PROGRAM),
            "let go moving back, it popped"
        );
        run_out(cx);

        // a width and a half a second, let go an eighth in
        root.update(cx, |root, cx| root.drag(width / 8., width * 1.5, cx));
        let_go(&root, cx);
        cx.run_until_parked();
        assert_eq!(top(&stack, cx), None, "a fast short flick did not pop");
        assert_eq!(moving(cx), Some((true, 0.125, 1.5)));
        run_out(cx);
    }

    /// Let go past the rule halfway in, the view answers its Back with the
    /// page under: on the first frame after, the page going is still where
    /// the finger left it, halfway across, and it slides off from there.
    #[gpui_kit::test]
    fn a_views_page_let_go_as_back_pops_from_the_finger(cx: &mut TestAppContext) {
        const SWIPED: &str = "phone-swipe-pop-test";
        ducktape_host::contract::testing::touch_first_for_test(true);
        // the root page, the page pushed over it on the next tick, and the
        // root page again on every tick after: the Back's answer
        let frame = |root, busy| view_wire::Frame {
            root: Some(root),
            busy,
            ..Default::default()
        };
        let (root, _stack, cx) = phone(cx);
        let shared = root.read_with(cx, |root, _| root.shared.clone());
        ducktape_host::runtime::seat_ticking_for_test(
            &shared.net.network,
            SWIPED,
            320,
            &[
                frame(view_page("rooms", 0, false), true),
                frame(view_page("room", 1, true), false),
                frame(view_page("rooms", 0, false), false),
            ],
        );
        root.update(cx, |root, cx| root.open(SWIPED, cx));
        run_out(cx);
        run_out(cx);
        assert_eq!(
            ducktape_host::runtime::ticks_for_test(&shared.net.network, SWIPED).len(),
            2,
            "the view ticked past its page before the swipe"
        );
        let tree = view_tree(&root, cx);
        let left = |cx: &mut VisualTestContext| {
            cx.update(|window, cx| {
                ducktape_host::render::draw_frame(window, cx);
                let page = ducktape_host::render::native_id(&view_wire::ElementIdWire::Name(
                    "room".into(),
                ));
                window
                    .try_find(page)
                    .map(|it| f32::from(it.bounds().left()))
            })
        };
        let width = root.read_with(cx, |root, _| root.width);
        root.update(cx, |root, cx| root.drag(width / 2., 0., cx));
        root.update(cx, |root, cx| root.back(cx));
        cx.run_until_parked();
        assert_eq!(tree.read_with(cx, |tree, _| tree.page_finger()), None);
        assert!(tree.read_with(cx, |tree, _| tree.page_moving()));
        let going = left(cx).expect("the page going drawn");
        assert!(
            (going - width / 2.).abs() < 1.,
            "the pop did not start at the finger: {going}, not {}",
            width / 2.
        );
        run_out(cx);
        assert_eq!(left(cx), None, "the page popped is still drawn");
        assert_eq!(frames(cx), 0, "a frame asked for once still");
        ducktape_host::contract::testing::touch_first_for_test(false);
    }

    fn kept_phone<'a>(
        path: &std::path::Path,
        chain: &str,
        cx: &'a mut TestAppContext,
    ) -> (
        Entity<Root>,
        Entity<Stack>,
        Shared,
        &'a mut VisualTestContext,
    ) {
        cx.executor().allow_parking();
        cx.update(gpui_kit::init);
        let shared = cx.update(|cx| Shared::for_test(Default::default(), Default::default(), cx));
        let stack = cx.new(|_| Stack::default());
        cx.update(|cx| {
            let (device, registrar) = registrar(&shared, cx);
            keep_stack(&shared, &stack, Keeper::at(path.to_owned()), cx);
            cx.set_global(Phone {
                shared: shared.clone(),
                stack: stack.clone(),
                window: None,
                waiting: Vec::new(),
                notices: Vec::new(),
                device,
                registrar,
            })
        });
        let (root, cx) = phone_window(cx, |window, cx| {
            Root::new(shared.clone(), stack.clone(), window, cx)
        });
        cx.update(|window, _| window.activate_window());
        shared.screen.update(cx, |screen, cx| {
            screen.set(Screen::Desk, cx);
        });
        let state = ducktape_host::session::SessionState {
            connected: true,
            chain: chain.into(),
            ..Default::default()
        };
        shared.session.update(cx, |session, cx| {
            session.seed(state, cx);
            cx.emit(SessionEvent::Connected {
                origin: String::new(),
            });
        });
        cx.run_until_parked();
        (root, stack, shared, cx)
    }

    #[gpui_kit::test]
    fn a_launch_on_a_network_reached_before_brings_back_its_stack(cx: &mut TestAppContext) {
        use ducktape_host::backend::RecentEndpoint;
        use ducktape_host::session::KnownState;
        const HERE: &str = "http://127.0.0.1:2";
        const ROOM: &str = "phone-launch-room";
        let kept = tempfile::tempdir().expect("a folder");
        cx.executor().allow_parking();
        cx.update(gpui_kit::init);
        let shared = cx.update(|cx| Shared::for_test(Default::default(), Default::default(), cx));
        let known = KnownState::reached(vec![RecentEndpoint {
            url: HERE.into(),
            network: "testkit".into(),
            genesis: Some([0; 32]),
            ..RecentEndpoint::default()
        }]);
        shared.known.update(cx, |it, cx| it.seed(known, cx));
        let mut keeper = Keeper::at(kept.path().join("phone.json"));
        let left = stack::Kept {
            pushed: vec![ROOM.into()],
            open: vec![stack::KeptOpen {
                program: ROOM.into(),
                showing: None,
            }],
            ..stack::Kept::default()
        };
        keeper.keep(&chain_of("testkit"), left);

        let mut app = cx.app.borrow_mut();
        super::begin(
            &shared,
            Arc::new(Unasking),
            keeper,
            Some(HERE.into()),
            &mut app,
        );

        let stack = app.global::<Phone>().stack.clone();
        let open = stack.read(&app).open().iter();
        let open: Vec<_> = open.map(|opened| opened.program).collect();
        assert_eq!(open, [ROOM]);
    }

    #[gpui_kit::test]
    fn a_launch_brings_back_the_stack_and_seats_only_what_was_on_screen(
        cx_a: &mut TestAppContext,
        cx_b: &mut TestAppContext,
    ) {
        const CHAIN: &str = "kept#0d0d0d0d";
        const CHAT: &str = "phone-kept-chat";
        const FILES: &str = "phone-kept-files";
        let dir = tempfile::tempdir().expect("a folder");
        let path = dir.path().join("phone.json");
        let read = |path: &std::path::Path| -> serde_json::Value {
            noded_client::fs::settled();
            let bytes = std::fs::read(path).expect("phone.json written");
            serde_json::from_slice(&bytes).expect("phone.json reads")
        };

        let (root, _, _, cx) = kept_phone(&path, CHAIN, cx_a);
        let files = root.update(cx, |root, cx| root.open(FILES, cx));
        cx.run_until_parked();
        root.update(cx, |root, cx| root.back(cx));
        run_out(cx);
        let chat = root.update(cx, |root, cx| root.open(CHAT, cx));
        run_out(cx);
        cx.update(|window, cx| {
            root.update(cx, |root, cx| {
                root.seats_said(&SeatsEvent::Showing(chat, "general".into()), window, cx);
                root.seats_said(&SeatsEvent::Showing(files, "home/tech".into()), window, cx);
            })
        });
        cx.run_until_parked();
        assert_eq!(
            read(&path),
            serde_json::json!({ "kept#0d0d0d0d": {
                "tab": "home",
                "pushed": [CHAT],
                "open": [
                    { "program": CHAT, "showing": "general" },
                    { "program": FILES, "showing": "home/tech" },
                ],
            }}),
            "the stack is kept as it moves"
        );

        let (root, stack, shared, cx) = kept_phone(&path, CHAIN, cx_b);
        let opened = stack.read_with(cx, |stack, _| {
            let open = stack.open().iter();
            open.map(|opened| (opened.program, opened.seated))
                .collect::<Vec<_>>()
        });
        assert_eq!(
            opened,
            [(CHAT, true), (FILES, false)],
            "every program open came back, only the one on screen seated"
        );
        assert_eq!(top(&stack, cx), Some(CHAT));
        let instance = |program: &str, cx: &mut VisualTestContext| {
            stack
                .read_with(cx, |stack, _| stack.instance(program))
                .expect("listed")
        };
        let placed = |program: &str, cx: &mut VisualTestContext| {
            let at = instance(program, cx);
            root.read_with(cx, |root, _| root.placed.0.contains_key(&at))
        };
        let routed = |program: &'static str, cx: &mut VisualTestContext| {
            let at = instance(program, cx);
            ducktape_host::runtime::take_route(&shared.net.network, program, at)
        };
        assert!(placed(CHAT, cx), "the program on screen was not seated");
        assert!(
            !placed(FILES, cx),
            "a program off screen was seated at launch"
        );
        assert_eq!(
            routed(CHAT, cx),
            Some("general".to_owned()),
            "the view on screen is handed the room it showed"
        );
        assert_eq!(
            routed(FILES, cx),
            None,
            "a program not seated was handed a route"
        );

        let seated = |program: &str, cx: &mut VisualTestContext| {
            let at = instance(program, cx);
            shared
                .seats
                .read_with(cx, |seats, _| seats.seat(at).is_some())
        };
        let chat = instance(CHAT, cx);
        root.update(cx, |root, cx| root.close(chat, cx));
        run_out(cx);
        cx.update(|_, cx| handed_on(Signal::MemoryWarning, cx));
        run_out(cx);
        assert!(
            !seated(FILES, cx),
            "a close and a trim seated a program listed from the last launch"
        );
        assert!(!placed(FILES, cx));

        root.update(cx, |root, cx| root.open(FILES, cx));
        run_out(cx);
        assert!(placed(FILES, cx), "a tap did not seat it");
        assert_eq!(
            routed(FILES, cx),
            Some("home/tech".to_owned()),
            "its first seat is handed the place it showed"
        );

        shared
            .session
            .update(cx, |_, cx| cx.emit(SessionEvent::LeftNetwork));
        cx.run_until_parked();
        assert!(stack.read_with(cx, |stack, _| stack.open().is_empty()));
        assert_eq!(
            read(&path)["kept#0d0d0d0d"]["pushed"],
            serde_json::json!([FILES]),
            "leaving the network wrote over what it had open"
        );
    }

    fn land_on(shared: &Shared, chain: &str, cx: &mut VisualTestContext) {
        shared.session.update(cx, |session, cx| {
            cx.emit(SessionEvent::LeftNetwork);
            let state = ducktape_host::session::SessionState {
                connected: true,
                chain: chain.into(),
                ..Default::default()
            };
            session.seed(state, cx);
            cx.emit(SessionEvent::Connected {
                origin: String::new(),
            });
        });
        cx.run_until_parked();
    }

    #[gpui_kit::test]
    fn a_switch_lands_on_home_and_never_brings_back_what_the_network_had_open(
        cx_a: &mut TestAppContext,
        cx_b: &mut TestAppContext,
    ) {
        const KEPT: &str = "kept#0d0d0d0d";
        const OTHER: &str = "other#0e0e0e0e";
        const FILES: &str = "phone-switch-files";
        let dir = tempfile::tempdir().expect("a folder");
        let path = dir.path().join("phone.json");
        let read = |path: &std::path::Path| -> serde_json::Value {
            noded_client::fs::settled();
            let bytes = std::fs::read(path).expect("phone.json written");
            serde_json::from_slice(&bytes).expect("phone.json reads")
        };
        let nothing_open = |stack: &Entity<Stack>, cx: &mut VisualTestContext| {
            stack.read_with(cx, |stack, _| stack.open().is_empty())
        };

        let (root, stack, shared, cx) = kept_phone(&path, KEPT, cx_a);
        root.update(cx, |root, cx| root.open(FILES, cx));
        run_out(cx);
        assert_eq!(read(&path)[KEPT]["pushed"], serde_json::json!([FILES]));

        land_on(&shared, OTHER, cx);
        assert!(nothing_open(&stack, cx), "a switch landed on a stack");
        assert_eq!(
            read(&path)[OTHER]["open"],
            serde_json::json!([]),
            "the network landed on did not keep its home"
        );

        land_on(&shared, KEPT, cx);
        assert!(
            nothing_open(&stack, cx),
            "switching back reopened what the network had open"
        );
        assert_eq!(read(&path)[KEPT]["pushed"], serde_json::json!([]));
        assert_eq!(
            read(&path)[KEPT]["open"],
            serde_json::json!([]),
            "the network switched back to kept what it had open before"
        );

        let (_, stack, _, cx) = kept_phone(&path, KEPT, cx_b);
        assert!(
            nothing_open(&stack, cx),
            "the launch after a switch brought back a stack from before it"
        );
    }
}
