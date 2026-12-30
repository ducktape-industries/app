//! The arrangement kept across launches: the windows an app had as it quit, or restarted to update,
//! are the ones the next launch on that network opens, each at its bounds with its panes and routes.
//! Which networks open is `OpenNetworks`': a network stays open across a quit, closes once no window
//! shows it, and a network reached in the background never opens; an old copy keeps its own.
use super::arrangement::{Arrangement, Open, Seen};
use super::open_networks::Opened;
use super::tests::{desk_of, entities, the_platform_reports_the_size_it_gave};
use super::{Entities, Screen, SessionEvent, SessionState, Windows};
use crate::runtime::WindowKey;
use crate::ui::layout::{Frame, Layout, Side, Split};
use gpui_kit::{Bounds, Pixels, TestAppContext, WindowBounds, point, px, size};

const HOME: &str = "home#0a0a0a0a";
const DESK: (f32, f32) = (1180., 744.);

pub(super) fn launched(chain: &str, cx: &mut TestAppContext) -> (Entities, WindowKey) {
    let app = cx.update(|cx| {
        gpui_kit::init(cx);
        let app = entities(cx);
        Windows::forget_closed(&app.windows, cx);
        app
    });
    app.screen.update(cx, |screen, cx| {
        screen.set(Screen::Connect, cx);
    });
    cx.run_until_parked();
    let console = app
        .windows
        .read_with(cx, |windows, _| windows.console())
        .expect("the launcher came up in a console");
    let state = SessionState {
        connected: true,
        chain: chain.into(),
        ..SessionState::default()
    };
    app.session
        .update(cx, |session, cx| session.seed(state, cx));
    app.screen.update(cx, |screen, cx| {
        screen.set(Screen::Desk, cx);
    });
    cx.run_until_parked();
    (app, console)
}

fn at(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
    Bounds::new(point(px(x), px(y)), size(px(w), px(h)))
}

fn handle(app: &Entities, key: WindowKey, cx: &TestAppContext) -> gpui_kit::AnyWindowHandle {
    app.windows
        .read_with(cx, |windows, _| windows.handles()[&key])
}

fn bounds_of(app: &Entities, key: WindowKey, cx: &mut TestAppContext) -> Bounds<Pixels> {
    let handle = handle(app, key, cx);
    cx.update(|cx| handle.update(cx, |_, window, _| window.bounds()))
        .unwrap()
}

fn place(
    app: &Entities,
    key: WindowKey,
    to: gpui_kit::Size<Pixels>,
    cx: &mut TestAppContext,
) -> Bounds<Pixels> {
    let handle = handle(app, key, cx);
    cx.update(|cx| handle.update(cx, |_, window, _| window.resize(to)))
        .unwrap();
    the_platform_reports_the_size_it_gave(app, key, cx);
    bounds_of(app, key, cx)
}

pub(super) fn close(app: &Entities, key: WindowKey, cx: &mut TestAppContext) {
    let handle = handle(app, key, cx);
    cx.update(|cx| handle.update(cx, |_, window, _| window.remove_window()))
        .unwrap();
    cx.run_until_parked();
}

type Shape = (
    Vec<(&'static str, Option<Frame>, Option<String>)>,
    Split,
    usize,
    bool,
);

fn shape(app: &Entities, key: WindowKey, cx: &TestAppContext) -> Shape {
    desk_of(app, key, cx).read_with(cx, |desk, _| {
        let layout = desk.get();
        let panes = layout.panes.iter().map(|pane| {
            let showing = pane.showing.clone();
            let at = layout
                .panes
                .iter()
                .position(|it| it.instance == pane.instance);
            let frame = at.and_then(|at| layout.frame(at));
            (pane.content.word(), frame, showing)
        });
        let nth = |instance| {
            let at = layout
                .panes
                .iter()
                .position(|pane| pane.instance == instance);
            at.map(|at| at as u64)
        };
        let split = layout.split().map(&nth);
        (panes.collect(), split, layout.focused(), layout.alone())
    })
}

fn routed(app: &Entities, key: WindowKey, cx: &TestAppContext) -> Vec<Option<String>> {
    desk_of(app, key, cx).read_with(cx, |desk, _| {
        let panes = desk.get().panes.iter();
        panes
            .map(|pane| {
                let program = pane.program()?;
                crate::runtime::take_route(&app.net.network, program, pane.instance)
            })
            .collect()
    })
}

fn keys(app: &Entities, cx: &TestAppContext) -> Vec<WindowKey> {
    app.windows
        .read_with(cx, |windows, _| windows.handles().keys().copied().collect())
}

#[gpui_kit::test]
fn a_restart_opens_the_windows_it_quit_with(cx_a: &mut TestAppContext, cx_b: &mut TestAppContext) {
    let (before, console) = launched(HOME, cx_a);
    let desk = desk_of(&before, console, cx_a);
    desk.update(cx_a, |desk, cx| {
        desk.resize(DESK, cx);
        desk.seed("chat", cx);
        desk.another("calendar", cx);
        desk.carry(Side::Right, cx);
        desk.move_line(0, 700., cx);
        desk.another("files", cx);
    });
    let instances = desk.read_with(cx_a, |desk, _| {
        let panes = desk.get().panes.iter();
        panes.map(|pane| pane.instance).collect::<Vec<_>>()
    });
    desk.update(cx_a, |desk, cx| {
        for (instance, route) in instances.iter().zip(["general", "2026-10", "home/tech"]) {
            desk.set_showing(*instance, route.into(), cx);
        }
    });
    let popped = before
        .windows
        .update(cx_a, |windows, cx| {
            windows.pop_out(console, 2, Some(at(900., 120., 640., 520.)), None, cx)
        })
        .expect("a window of its own");
    cx_a.run_until_parked();
    desk.update(cx_a, |desk, cx| desk.focus(0, cx));
    let console_at = place(&before, console, at(0., 0., 1200., 780.).size, cx_a);
    let popped_at = place(&before, popped, at(0., 0., 600., 500.).size, cx_a);
    before
        .windows
        .update(cx_a, |windows, cx| windows.set_on_top(popped, true, cx));
    cx_a.run_until_parked();
    let on_top = |app: &Entities, key, cx: &TestAppContext| {
        app.windows.read_with(cx, |windows, _| windows.on_top(key))
    };
    assert!(
        on_top(&before, popped, cx_a),
        "the platform took Keep on Top"
    );
    let kept = (shape(&before, console, cx_a), shape(&before, popped, cx_a));
    assert_eq!(kept.0.0.len(), 2, "two panes on the desk");
    assert!(kept.0.1.is_shared(), "beside each other");
    before.windows.update(cx_a, |windows, cx| windows.quit(cx));
    close(&before, popped, cx_a);
    close(&before, console, cx_a);

    let (after, console) = launched(HOME, cx_b);
    let opened = keys(&after, cx_b);
    assert_eq!(opened.len(), 2, "the pop-out came back: {opened:?}");
    let popped = *opened.iter().find(|key| **key != console).unwrap();
    assert_eq!(bounds_of(&after, console, cx_b), console_at);
    assert_eq!(bounds_of(&after, popped, cx_b), popped_at);
    the_platform_reports_the_size_it_gave(&after, console, cx_b);
    assert_eq!(
        (shape(&after, console, cx_b), shape(&after, popped, cx_b)),
        kept
    );
    assert_eq!(
        routed(&after, console, cx_b),
        [Some("general".to_owned()), Some("2026-10".to_owned())],
        "each pane's view is handed the room it showed"
    );
    assert_eq!(routed(&after, popped, cx_b), [Some("home/tech".to_owned())]);
    assert!(
        on_top(&after, popped, cx_b),
        "the pop-out is kept on top again"
    );
    assert!(!on_top(&after, console, cx_b), "the console was not");
}

#[gpui_kit::test]
fn a_window_kept_under_its_minimum_reopens_at_it(
    cx_a: &mut TestAppContext,
    cx_b: &mut TestAppContext,
) {
    const SHORT: &str = "short#0c0c0c0c";
    let (before, console) = launched(SHORT, cx_a);
    desk_of(&before, console, cx_a).update(cx_a, |desk, cx| {
        desk.resize(DESK, cx);
        desk.seed("chat", cx);
    });
    let placed = place(&before, console, at(0., 0., 1280., 230.).size, cx_a);
    before.windows.update(cx_a, |windows, cx| windows.quit(cx));
    close(&before, console, cx_a);

    let (after, console) = launched(SHORT, cx_b);
    assert_eq!(
        bounds_of(&after, console, cx_b),
        Bounds::new(placed.origin, at(0., 0., 1280., 480.).size)
    );
}

#[gpui_kit::test]
fn each_network_keeps_its_own_windows(cx_a: &mut TestAppContext, cx_b: &mut TestAppContext) {
    let (before, console) = launched(HOME, cx_a);
    let desk = desk_of(&before, console, cx_a);
    desk.update(cx_a, |desk, cx| {
        desk.resize(DESK, cx);
        desk.seed("chat", cx);
        desk.another("files", cx);
    });
    before.windows.update(cx_a, |windows, cx| {
        windows.pop_out(console, 1, None, None, cx)
    });
    cx_a.run_until_parked();
    assert_eq!(keys(&before, cx_a).len(), 2);
    before.windows.update(cx_a, |windows, cx| windows.quit(cx));

    let (after, console) = launched("there#0b0b0b0b", cx_b);
    assert_eq!(keys(&after, cx_b), [console], "another network's windows");
    assert!(shape(&after, console, cx_b).0.is_empty());
}

#[test]
fn full_size_and_a_float_read_back_as_they_were_kept() {
    let frame = at(10., 20., 800., 600.);
    let mut console = Layout::default();
    console.another("chat");
    let mut call = Layout::default();
    call.another("call");
    let mut files = Layout::default();
    files.another("files");
    let empty = Layout::default();
    let seen = |bounds| Seen {
        display: Some("primary".into()),
        bounds,
    };
    let seen = [
        seen(WindowBounds::Fullscreen(frame)),
        seen(WindowBounds::Windowed(frame)),
        seen(WindowBounds::Maximized(frame)),
    ];
    let open = |console, floated, seen, layout| Open {
        console,
        control_center: false,
        floated,
        on_top: console,
        seen,
        layout,
        visits: None,
    };
    let arrangement = Arrangement::of([
        open(true, false, &seen[0], &console),
        open(false, true, &seen[1], &call),
        open(false, false, &seen[2], &files),
        open(false, false, &seen[1], &empty),
    ]);
    let bytes = serde_json::to_vec(&arrangement).unwrap();
    let read: Arrangement = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(read, arrangement);
    let bounds: Vec<_> = read.windows.iter().map(|window| window.bounds()).collect();
    assert_eq!(
        bounds,
        [
            WindowBounds::Fullscreen(frame),
            WindowBounds::Maximized(frame)
        ],
        "an empty window is not kept"
    );
    let programs = |index: usize| -> Vec<&'static str> {
        let layout = read.windows[index].desk.layout("testkit#0a1b2c3d");
        (layout.panes.iter())
            .map(|pane| pane.content.word())
            .collect()
    };
    assert_eq!(programs(0), ["chat", "call"], "a float lands on the desk");
    assert_eq!(programs(1), ["files"]);
    let on_top: Vec<bool> = read.windows.iter().map(|window| window.on_top).collect();
    assert_eq!(on_top, [true, false], "Keep on Top reads back as kept");
    let mut older = serde_json::to_value(&read.windows[0]).unwrap();
    older.as_object_mut().unwrap().remove("on_top");
    let older: super::arrangement::KeptWindow = serde_json::from_value(older).unwrap();
    assert!(!older.on_top, "a record kept before it is among the others");
    let displays: Vec<_> = read.windows.iter().map(|window| &window.display).collect();
    assert!(
        displays
            .iter()
            .all(|display| display.as_deref() == Some("primary")),
        "each window's display is kept: {displays:?}"
    );
}

const OPEN: &str = "open-flag#0c0c0c0c";
const OPEN_NODE: &str = "http://127.0.0.1:11";

fn open_now(app: &Entities, cx: &TestAppContext) -> Vec<String> {
    app.nets.read_with(cx, |nets, _| nets.open_in_front_order())
}

pub(super) fn seeded(app: &Entities, key: WindowKey, cx: &mut TestAppContext) {
    desk_of(app, key, cx).update(cx, |desk, cx| {
        desk.resize(DESK, cx);
        desk.seed("chat", cx);
    });
    place(app, key, at(0., 0., 1200., 780.).size, cx);
}

fn on_node(app: &Entities, chain: &str, node: &str, cx: &mut TestAppContext) {
    let state = SessionState {
        connected: true,
        chain: chain.into(),
        connected_rpc: node.into(),
        ..SessionState::default()
    };
    app.session
        .update(cx, |session, cx| session.seed(state, cx));
    cx.run_until_parked();
}

#[gpui_kit::test]
fn a_quit_keeps_the_network_open_and_its_last_window_closing_keeps_the_one_left(
    cx_a: &mut TestAppContext,
    cx_b: &mut TestAppContext,
) {
    let (before, console) = launched(OPEN, cx_a);
    on_node(&before, OPEN, OPEN_NODE, cx_a);
    seeded(&before, console, cx_a);
    before.windows.update(cx_a, |windows, cx| windows.quit(cx));
    close(&before, console, cx_a);
    assert_eq!(open_now(&before, cx_a), [OPEN], "a quit closed the network");

    let (after, console) = launched(OPEN, cx_b);
    on_node(&after, OPEN, OPEN_NODE, cx_b);
    close(&after, console, cx_b);
    assert_eq!(
        open_now(&after, cx_b),
        [OPEN],
        "the only network open closed with its last window, so the next launch opens none"
    );
}

fn launched_again(app: &Entities, cx: &mut TestAppContext) -> WindowKey {
    app.windows.update(cx, |windows, cx| {
        windows.launched(crate::shell::Launch::default(), cx)
    });
    cx.run_until_parked();
    app.windows
        .read_with(cx, |windows, _| windows.console())
        .expect("a later launch opened the console")
}

#[gpui_kit::test]
fn a_later_launch_opens_the_console_as_it_closed(cx: &mut TestAppContext) {
    let (app, console) = launched("reopened#2d2d2d2d", cx);
    seeded(&app, console, cx);
    let desk = desk_of(&app, console, cx);
    desk.update(cx, |desk, cx| {
        desk.another("files", cx);
        let instance = desk.get().panes[1].instance;
        desk.set_showing(instance, "home/tech".into(), cx);
        desk.focus(0, cx);
    });
    let kept_at = place(&app, console, size(px(1040.), px(700.)), cx);
    let kept = shape(&app, console, cx);
    assert_eq!(kept.0.len(), 2, "two panes on the desk");
    let mut console = console;
    for time in ["first", "second"] {
        close(&app, console, cx);
        assert!(keys(&app, cx).is_empty(), "every window closed");
        console = launched_again(&app, cx);
        assert_eq!(keys(&app, cx), [console], "the {time} time");
        assert_eq!(bounds_of(&app, console, cx), kept_at, "the {time} time");
        assert_eq!(shape(&app, console, cx), kept, "the {time} time");
        assert_eq!(
            routed(&app, console, cx),
            [None, Some("home/tech".to_owned())],
            "the {time} time"
        );
    }
}

#[gpui_kit::test]
fn a_console_opened_again_leaves_its_open_pop_out_alone(cx: &mut TestAppContext) {
    let (app, console) = launched("popped-stays#2e2e2e2e", cx);
    seeded(&app, console, cx);
    desk_of(&app, console, cx).update(cx, |desk, cx| desk.another("files", cx));
    let popped = app
        .windows
        .update(cx, |windows, cx| {
            windows.pop_out(console, 1, None, None, cx)
        })
        .expect("a window of its own");
    cx.run_until_parked();
    let kept = (shape(&app, console, cx), shape(&app, popped, cx));
    close(&app, console, cx);
    assert_eq!(keys(&app, cx), [popped]);
    let console = launched_again(&app, cx);
    assert_eq!(keys(&app, cx).len(), 2, "the pop-out opened twice");
    assert_eq!((shape(&app, console, cx), shape(&app, popped, cx)), kept);
}

pub(super) fn show(app: &Entities, screen: Screen, cx: &mut TestAppContext) {
    app.screen.update(cx, |shown, cx| {
        shown.set(screen, cx);
    });
    cx.run_until_parked();
}

fn closed_and_locked_then_unlocked(
    chain: &str,
    close_and_lock: impl FnOnce(&Entities, WindowKey, &mut TestAppContext),
    cx: &mut TestAppContext,
) {
    let (app, console) = launched(chain, cx);
    seeded(&app, console, cx);
    desk_of(&app, console, cx).update(cx, |desk, cx| desk.another("files", cx));
    let kept_at = place(&app, console, size(px(1040.), px(700.)), cx);
    let kept = shape(&app, console, cx);
    assert_eq!(kept.0.len(), 2, "two panes on the desk");
    close_and_lock(&app, console, cx);
    let console = launched_again(&app, cx);
    let locked = shape(&app, console, cx).0;
    assert!(locked.is_empty(), "a locked console shows {locked:?}");
    show(&app, Screen::Desk, cx);
    assert_eq!(keys(&app, cx), [console]);
    assert_eq!(bounds_of(&app, console, cx).size, kept_at.size);
    the_platform_reports_the_size_it_gave(&app, console, cx);
    assert_eq!(shape(&app, console, cx), kept);
}

#[gpui_kit::test]
fn a_console_closed_and_then_locked_comes_back_whole_once_unlocked(cx: &mut TestAppContext) {
    closed_and_locked_then_unlocked(
        "closed-then-locked#2f2f2f2f",
        |app, console, cx| {
            close(app, console, cx);
            show(app, Screen::Unlock { awaiting: false }, cx);
        },
        cx,
    );
}

#[gpui_kit::test]
fn a_console_locked_and_then_closed_comes_back_whole_once_unlocked(cx: &mut TestAppContext) {
    closed_and_locked_then_unlocked(
        "locked-then-closed#32323232",
        |app, console, cx| {
            show(app, Screen::Unlock { awaiting: false }, cx);
            close(app, console, cx);
        },
        cx,
    );
}

#[gpui_kit::test]
fn a_pop_out_closed_after_its_console_comes_back_with_it(cx: &mut TestAppContext) {
    let (app, console) = launched("popped-last#30303030", cx);
    seeded(&app, console, cx);
    desk_of(&app, console, cx).update(cx, |desk, cx| desk.another("files", cx));
    let popped = app
        .windows
        .update(cx, |windows, cx| {
            windows.pop_out(console, 1, None, None, cx)
        })
        .expect("a window of its own");
    cx.run_until_parked();
    let kept_at = place(&app, popped, size(px(700.), px(560.)), cx);
    let kept = (shape(&app, console, cx), shape(&app, popped, cx));
    close(&app, console, cx);
    close(&app, popped, cx);
    assert!(keys(&app, cx).is_empty(), "every window closed");
    let console = launched_again(&app, cx);
    let opened = keys(&app, cx);
    assert_eq!(opened.len(), 2, "the pop-out came back: {opened:?}");
    let popped = *opened.iter().find(|key| **key != console).unwrap();
    assert_eq!((shape(&app, console, cx), shape(&app, popped, cx)), kept);
    assert_eq!(bounds_of(&app, popped, cx).size, kept_at.size);
}

#[gpui_kit::test]
fn a_console_opened_again_opens_no_second_window_or_float(cx: &mut TestAppContext) {
    let (app, console) = launched("apart-stays#31313131", cx);
    seeded(&app, console, cx);
    let desk = desk_of(&app, console, cx);
    let floats = desk.update(cx, |desk, cx| {
        desk.another("task", cx);
        desk.another("files", cx);
        desk.get().panes[2].instance
    });
    app.windows.update(cx, |windows, cx| {
        let body = size(px(320.), px(200.));
        windows.float(floats, body, body, false, cx);
    });
    cx.run_until_parked();
    app.windows
        .update(cx, |windows, cx| {
            windows.pop_out(console, 1, None, None, cx)
        })
        .expect("the tasks in a window of its own");
    cx.run_until_parked();
    let kept = shape(&app, console, cx);
    assert_eq!(kept.0.len(), 1, "chat alone is left on the desk");
    close(&app, console, cx);
    let apart = keys(&app, cx);
    assert_eq!(apart.len(), 2, "the tasks and the float stay open");
    let console = launched_again(&app, cx);
    let opened = keys(&app, cx);
    assert_eq!(opened.len(), 3, "one opened twice: {opened:?}");
    assert!(apart.iter().all(|key| opened.contains(key)));
    assert_eq!(shape(&app, console, cx), kept);
}

#[gpui_kit::test]
fn a_network_left_by_disconnecting_is_open_no_more(cx: &mut TestAppContext) {
    const LEFT: &str = "left#1e1e1e1e";
    let (app, console) = launched(LEFT, cx);
    on_node(&app, LEFT, OPEN_NODE, cx);
    seeded(&app, console, cx);
    assert_eq!(open_now(&app, cx), [LEFT]);
    app.windows.update(cx, |windows, cx| windows.leave(cx));
    cx.run_until_parked();
    assert!(
        open_now(&app, cx).is_empty(),
        "a network left by disconnecting opens again"
    );
}

const NODE: &str = "http://127.0.0.1:9";

fn unconnected(cx: &mut TestAppContext) -> Entities {
    cx.executor().allow_parking();
    cx.update(|cx| {
        gpui_kit::init(cx);
        let app = entities(cx);
        Windows::forget_closed(&app.windows, cx);
        app
    })
}

fn recent_held(app: &Entities, cx: &TestAppContext) -> usize {
    app.nets.read_with(cx, |nets, cx| nets.recent_held(cx))
}

#[gpui_kit::test]
fn a_launch_connects_home_before_any_recent_network(cx: &mut TestAppContext) {
    kept_open(&[(HOME, NODE, 0)]);
    let app = unconnected(cx);
    assert_eq!(recent_held(&app, cx), 0, "connected before the launch");
    app.windows.update(cx, |windows, cx| {
        windows.started(Some(NODE.into()), crate::profile::Launch::default(), cx);
    });
    assert_eq!(
        recent_held(&app, cx),
        0,
        "the network home connects got a second Net"
    );
    let reaching = app
        .session
        .read_with(cx, |session, _| session.get().reaching.clone());
    assert_eq!(reaching, NODE);
}

fn started(
    chain: &str,
    layout: crate::backend::Layout,
    node_first: bool,
    cx: &mut TestAppContext,
) -> Entities {
    let app = cx.update(|cx| {
        gpui_kit::init(cx);
        let app = Entities::for_test(Default::default(), Default::default(), cx);
        Windows::forget_closed(&app.windows, cx);
        app
    });
    app.prefs
        .update(cx, |prefs, cx| prefs.set_layout(layout, cx));
    cx.run_until_parked();
    if node_first {
        reached(&app, chain, cx);
    }
    app.screen.update(cx, |screen, cx| {
        screen.set(Screen::Desk, cx);
    });
    cx.run_until_parked();
    if !node_first {
        reached(&app, chain, cx);
    }
    app
}

fn reached(app: &Entities, chain: &str, cx: &mut TestAppContext) {
    let state = SessionState {
        connected: true,
        chain: chain.into(),
        ..SessionState::default()
    };
    app.session.update(cx, |session, cx| {
        session.seed(state, cx);
        cx.emit(SessionEvent::Connected {
            origin: String::new(),
        });
    });
    cx.run_until_parked();
}

fn pick(app: &Entities, program: &'static str, cx: &mut TestAppContext) {
    app.windows.update(cx, |windows, cx| {
        windows.select_view(program, &windows.home().clone(), cx)
    });
    cx.run_until_parked();
}

fn window_of(app: &Entities, program: &str, cx: &TestAppContext) -> WindowKey {
    let holds = |key: &WindowKey| {
        desk_of(app, *key, cx).read_with(cx, |desk, _| {
            desk.get()
                .panes
                .iter()
                .any(|pane| pane.program() == Some(program))
        })
    };
    keys(app, cx)
        .into_iter()
        .find(holds)
        .unwrap_or_else(|| panic!("no window shows {program}"))
}

const WINDOW_MODE: &str = "window-mode#0d0d0d0d";

fn came_back(node_first: bool, kept: [(&str, Bounds<Pixels>); 2], cx: &mut TestAppContext) {
    let after = started(
        WINDOW_MODE,
        crate::backend::Layout::Headless,
        node_first,
        cx,
    );
    assert_eq!(
        keys(&after, cx).len(),
        3,
        "node first: {node_first}: each kept window came back beside the control center"
    );
    for (program, kept) in kept {
        let window = window_of(&after, program, cx);
        assert_eq!(
            bounds_of(&after, window, cx).size,
            kept.size,
            "node first: {node_first}: {program}"
        );
    }
}

#[gpui_kit::test]
fn window_mode_windows_come_back_at_their_sizes_whichever_of_desk_and_node_comes_first(
    cx_a: &mut TestAppContext,
    cx_b: &mut TestAppContext,
    cx_c: &mut TestAppContext,
) {
    let before = started(WINDOW_MODE, crate::backend::Layout::Headless, true, cx_a);
    pick(&before, "files", cx_a);
    pick(&before, "calendar", cx_a);
    let files = window_of(&before, "files", cx_a);
    let files = place(&before, files, size(px(700.), px(560.)), cx_a);
    let calendar = window_of(&before, "calendar", cx_a);
    let calendar = place(&before, calendar, size(px(1100.), px(640.)), cx_a);
    before.windows.update(cx_a, |windows, cx| windows.quit(cx));
    for key in keys(&before, cx_a) {
        close(&before, key, cx_a);
    }
    let kept = [("files", files), ("calendar", calendar)];
    came_back(true, kept, cx_b);
    came_back(false, kept, cx_c);
}

const CONTROL_CENTER: &str = "control-center#1c1c1c1c";

#[gpui_kit::test]
fn the_control_center_and_the_desk_each_come_back_where_they_were(
    cx_a: &mut TestAppContext,
    cx_b: &mut TestAppContext,
) {
    use crate::backend::Layout::{Headless, Sidebar};
    let console = |app: &Entities, cx: &TestAppContext| {
        (app.windows)
            .read_with(cx, |windows, _| windows.console())
            .expect("a console")
    };
    let lay = |app: &Entities, layout, cx: &mut TestAppContext| {
        (app.prefs).update(cx, |prefs, cx| prefs.set_layout(layout, cx));
        cx.run_until_parked();
    };
    let before = started(CONTROL_CENTER, Sidebar, true, cx_a);
    pick(&before, "files", cx_a);
    let at = console(&before, cx_a);
    let desk = place(&before, at, size(px(1100.), px(700.)), cx_a);
    lay(&before, Headless, cx_a);
    let control_center = place(&before, at, size(px(300.), px(620.)), cx_a);
    before.windows.update(cx_a, |windows, cx| windows.quit(cx));
    for key in keys(&before, cx_a) {
        close(&before, key, cx_a);
    }

    let after = started(CONTROL_CENTER, Headless, true, cx_b);
    let at = console(&after, cx_b);
    assert_eq!(bounds_of(&after, at, cx_b).size, control_center.size);
    let files = window_of(&after, "files", cx_b);
    assert_ne!(files, at, "it opened on the control center's desk");
    assert_eq!(keys(&after, cx_b).len(), 2, "files opened twice");
    lay(&after, Sidebar, cx_b);
    assert_eq!(console(&after, cx_b), at, "its desk is another window");
    assert_eq!(bounds_of(&after, at, cx_b).size, desk.size);
}

const LAST_SIZE: &str = "last-size#0e0e0e0e";

#[gpui_kit::test]
fn a_programs_window_opens_at_the_size_it_last_had(
    cx_a: &mut TestAppContext,
    cx_b: &mut TestAppContext,
) {
    let before = started(LAST_SIZE, crate::backend::Layout::Headless, true, cx_a);
    pick(&before, "files", cx_a);
    let files = window_of(&before, "files", cx_a);
    let left = place(&before, files, size(px(760.), px(590.)), cx_a);
    close(&before, files, cx_a);
    pick(&before, "files", cx_a);
    let again = window_of(&before, "files", cx_a);
    assert_eq!(
        bounds_of(&before, again, cx_a).size,
        left.size,
        "opened again in the same run"
    );
    close(&before, again, cx_a);
    before.windows.update(cx_a, |windows, cx| windows.quit(cx));

    let after = started(LAST_SIZE, crate::backend::Layout::Headless, true, cx_b);
    pick(&after, "files", cx_b);
    let files = window_of(&after, "files", cx_b);
    assert_eq!(
        bounds_of(&after, files, cx_b).size,
        left.size,
        "opened after a restart"
    );
}

const LATE: &str = "late-node#0f0f0f0f";

#[gpui_kit::test]
fn the_desk_takes_its_kept_place_when_the_node_answers_after_it_shows(
    cx_a: &mut TestAppContext,
    cx_b: &mut TestAppContext,
) {
    let (before, console) = launched(LATE, cx_a);
    seeded(&before, console, cx_a);
    let kept = bounds_of(&before, console, cx_a);
    before.windows.update(cx_a, |windows, cx| windows.quit(cx));
    close(&before, console, cx_a);

    let after = started(LATE, crate::backend::Layout::Sidebar, false, cx_b);
    let console = after
        .windows
        .read_with(cx_b, |windows, _| windows.console())
        .expect("the desk's console");
    assert_eq!(bounds_of(&after, console, cx_b).size, kept.size);
}

const SHOWN: &str = "shown-at-quit#2a2a2a2a";
const NOT_SHOWN: &str = "not-shown-at-quit#2b2b2b2b";
const NEVER_BACK: &str = "never-back#2c2c2c2c";
const SHOWN_NODE: &str = "http://127.0.0.1:21";
const NOT_SHOWN_NODE: &str = "http://127.0.0.1:22";
const NEVER_BACK_NODE: &str = "http://127.0.0.1:23";

#[gpui_kit::test]
fn a_relaunch_opens_the_networks_open_at_quit_never_one_reached_in_the_background(
    cx_a: &mut TestAppContext,
    cx_b: &mut TestAppContext,
) {
    kept_open(&[(NEVER_BACK, NEVER_BACK_NODE, 0)]);
    let (before, console) = launched(SHOWN, cx_a);
    on_node(&before, SHOWN, SHOWN_NODE, cx_a);
    seeded(&before, console, cx_a);
    let background = before.nets.update(cx_a, |nets, cx| {
        nets.kept(NOT_SHOWN.into(), NOT_SHOWN_NODE.into(), cx)
    });
    let answered = SessionState {
        connected: true,
        chain: NOT_SHOWN.into(),
        connected_rpc: NOT_SHOWN_NODE.into(),
        ..SessionState::default()
    };
    background
        .session
        .update(cx_a, |session, cx| session.seed(answered, cx));
    cx_a.run_until_parked();
    assert_eq!(
        open_now(&before, cx_a),
        [SHOWN, NEVER_BACK],
        "a network that answered in the background opened"
    );
    before.windows.update(cx_a, |windows, cx| windows.quit(cx));
    close(&before, console, cx_a);

    let after = unconnected(cx_b);
    assert_eq!(
        open_now(&after, cx_b),
        [SHOWN, NEVER_BACK],
        "an open network that never connected closed across the restart"
    );
    after.windows.update(cx_b, |windows, cx| {
        windows.started(None, crate::profile::Launch::default(), cx);
    });
    let reaching = after
        .session
        .read_with(cx_b, |session, _| session.get().reaching.clone());
    assert_eq!(
        reaching, SHOWN_NODE,
        "the launch reached a network that was not in front at quit"
    );
}

const STAMPED: &str = "stamped-front#2d2d2d2d";
const ANSWERS_SECOND: &str = "answers-second#2e2e2e2e";
const STAMPED_NODE: &str = "http://127.0.0.1:24";
const SECOND_NODE: &str = "http://127.0.0.1:25";

fn kept_open(networks: &[(&str, &str, u64)]) {
    let mut kept = ducktape_host::kept::Keeper::<Opened>::load("open.json");
    for (chain, node, fronted) in networks {
        let node = (*node).to_owned();
        let fronted = *fronted;
        kept.keep(chain, Opened { node, fronted });
    }
}

#[gpui_kit::test]
fn a_network_kept_open_behind_comes_back_behind_the_one_in_front(cx: &mut TestAppContext) {
    kept_open(&[(STAMPED, STAMPED_NODE, 4), (ANSWERS_SECOND, SECOND_NODE, 2)]);
    let app = unconnected(cx);
    app.windows.update(cx, |windows, cx| {
        windows.open(crate::shell::WindowKind::Console, None, None, cx);
        windows.started(None, crate::profile::Launch::default(), cx);
    });
    cx.run_until_parked();
    reached(&app, STAMPED, cx);
    let second = app.nets.update(cx, |nets, cx| {
        nets.kept(ANSWERS_SECOND.into(), SECOND_NODE.into(), cx)
    });
    let state = SessionState {
        connected: true,
        chain: ANSWERS_SECOND.into(),
        ..SessionState::default()
    };
    second
        .session
        .update(cx, |session, cx| session.seed(state, cx));
    cx.run_until_parked();
    let home = app
        .windows
        .read_with(cx, |windows, _| windows.home().clone());
    assert!(
        home == app.net,
        "the network that answered second took the front from the one kept in front"
    );
}

const PASSED_BY: &str = "passed-by#2f2f2f2f";
const PASSED_BY_NODE: &str = "http://127.0.0.1:28";

#[gpui_kit::test]
fn a_launch_that_asks_for_a_network_goes_to_none_kept_open(cx: &mut TestAppContext) {
    kept_open(&[(PASSED_BY, PASSED_BY_NODE, 4)]);
    let app = unconnected(cx);
    (app.screen).update(cx, |screen, cx| _ = screen.set(Screen::Connect, cx));
    app.windows.update(cx, |windows, cx| {
        assert!(windows.console().is_some(), "no console asks yet");
        let launch = crate::profile::Launch {
            args: vec!["ducktape:connect".to_owned()],
            ..crate::profile::Launch::default()
        };
        windows.started(None, launch, cx);
    });
    cx.run_until_parked();
    let reaching = app
        .session
        .read_with(cx, |session, _| session.get().reaching.clone());
    assert_eq!(reaching, "");
    let (home, windows) = app.windows.read_with(cx, |windows, _| {
        (windows.home().clone(), windows.by_window().len())
    });
    assert!(
        home == app.net,
        "the network it was not asked for took the front"
    );
    assert_eq!(windows, 1, "it asks in the window it opened");
}

const LOGIN: &str = "at-login#33333333";
const LOGIN_BEHIND: &str = "at-login-behind#34343434";
const LOGIN_NODE: &str = "http://127.0.0.1:26";
const LOGIN_BEHIND_NODE: &str = "http://127.0.0.1:27";

fn connects(net: &super::Net, chain: &str, node: &str, cx: &mut TestAppContext) {
    let state = SessionState {
        connected: true,
        link: ducktape_host::session::Link::Connected,
        chain: chain.into(),
        connected_rpc: node.into(),
        ..SessionState::default()
    };
    net.session.update(cx, |session, cx| {
        session.seed(state, cx);
        cx.emit(SessionEvent::Connected {
            origin: node.into(),
        });
    });
    (net.screen).update(cx, |screen, cx| _ = screen.set(Screen::Desk, cx));
    cx.run_until_parked();
}

/// The OS starts the app at login with `LOGIN` open in front and `LOGIN_BEHIND` behind it, and both
/// nodes answer. The network behind is handed back.
fn started_at_login(
    layout: crate::backend::Layout,
    cx: &mut TestAppContext,
) -> (Entities, super::Net) {
    kept_open(&[(LOGIN, LOGIN_NODE, 4), (LOGIN_BEHIND, LOGIN_BEHIND_NODE, 2)]);
    cx.executor().allow_parking();
    let app = cx.update(|cx| {
        gpui_kit::init(cx);
        let app = Entities::for_test(Default::default(), Default::default(), cx);
        Windows::forget_closed(&app.windows, cx);
        app
    });
    app.prefs
        .update(cx, |prefs, cx| prefs.set_layout(layout, cx));
    let launch = crate::shell::Launch {
        args: vec![crate::shell::AT_LOGIN.into()],
        ..Default::default()
    };
    cx.update(|cx| crate::shell::boot::console(&app, None, launch, cx));
    cx.run_until_parked();
    connects(&app.net, LOGIN, LOGIN_NODE, cx);
    let behind = app.nets.update(cx, |nets, cx| {
        nets.kept(LOGIN_BEHIND.into(), LOGIN_BEHIND_NODE.into(), cx)
    });
    connects(&behind, LOGIN_BEHIND, LOGIN_BEHIND_NODE, cx);
    let opened = keys(&app, cx);
    assert!(
        opened.is_empty(),
        "a node answered and {opened:?} opened by itself"
    );
    assert_eq!(
        open_now(&app, cx),
        [LOGIN, LOGIN_BEHIND],
        "a network whose windows wait to be opened was closed"
    );
    (app, behind)
}

fn home(app: &Entities, cx: &TestAppContext) -> super::Net {
    app.windows
        .read_with(cx, |windows, _| windows.home().clone())
}

#[gpui_kit::test]
fn opened_after_a_start_at_login_the_app_has_every_window_it_quit_with(
    cx_a: &mut TestAppContext,
    cx_b: &mut TestAppContext,
) {
    let (before, console) = launched(LOGIN, cx_a);
    on_node(&before, LOGIN, LOGIN_NODE, cx_a);
    seeded(&before, console, cx_a);
    desk_of(&before, console, cx_a).update(cx_a, |desk, cx| desk.another("files", cx));
    let popped = before
        .windows
        .update(cx_a, |windows, cx| {
            windows.pop_out(console, 1, None, None, cx)
        })
        .expect("a window of its own");
    cx_a.run_until_parked();
    let kept_at = place(&before, console, size(px(1040.), px(700.)), cx_a);
    place(&before, popped, size(px(600.), px(500.)), cx_a);
    let kept = (shape(&before, console, cx_a), shape(&before, popped, cx_a));
    before.windows.update(cx_a, |windows, cx| windows.quit(cx));
    close(&before, popped, cx_a);
    close(&before, console, cx_a);

    let (after, behind) = started_at_login(crate::backend::Layout::Sidebar, cx_b);
    let console = launched_again(&after, cx_b);
    let opened = keys(&after, cx_b);
    let nets: Vec<super::Net> = after.windows.read_with(cx_b, |windows, _| {
        windows
            .by_window()
            .values()
            .map(|own| own.net.clone())
            .collect()
    });
    let its_own = nets.iter().filter(|net| **net == after.net).count();
    let behinds = nets.iter().filter(|net| **net == behind).count();
    assert_eq!((its_own, behinds), (2, 1), "{opened:?}");
    assert!(home(&after, cx_b) == after.net, "the one in front stays so");
    assert_eq!(bounds_of(&after, console, cx_b).size, kept_at.size);
    let popped = window_of(&after, "files", cx_b);
    assert_eq!(
        (shape(&after, console, cx_b), shape(&after, popped, cx_b)),
        kept
    );
}

fn pressed_after_login(
    pressed: &str,
    press: impl FnOnce(&mut Windows, &mut gpui_kit::Context<Windows>),
    cx: &mut TestAppContext,
) {
    let (app, behind) = started_at_login(crate::backend::Layout::Sidebar, cx);
    app.windows.update(cx, press);
    cx.run_until_parked();
    let opened = keys(&app, cx);
    assert_eq!(
        opened.len(),
        2,
        "{pressed}: the other network came back too"
    );
    let in_front = home(&app, cx) == behind;
    assert!(in_front, "{pressed}: the other network took the front");
}

#[gpui_kit::test]
fn a_network_pressed_after_a_start_at_login_opens_in_front_of_the_others(
    cx_a: &mut TestAppContext,
    cx_b: &mut TestAppContext,
) {
    let opened = crate::runtime::notify::Opened::Link {
        chain: Some(LOGIN_BEHIND.into()),
        link: "duck://at-login-behind-34343434/room/1".into(),
        opens_in: None,
    };
    pressed_after_login(
        "its notice",
        |windows, cx| windows.posted(super::windows::Posted::Banner(opened, None), cx),
        cx_a,
    );
    pressed_after_login(
        "its row in the tray",
        |windows, cx| windows.switch(LOGIN_BEHIND_NODE.into(), cx),
        cx_b,
    );
}

#[gpui_kit::test]
fn a_row_picked_in_spotlight_after_a_start_at_login_opens_its_network_in_front(
    cx: &mut TestAppContext,
) {
    let (app, behind) = started_at_login(crate::backend::Layout::Sidebar, cx);
    app.windows
        .update(cx, |windows, cx| windows.show_spotlight(None, cx));
    cx.run_until_parked();
    let alone = keys(&app, cx);
    assert_eq!(alone.len(), 1, "Spotlight opens alone");
    let overlays = app.windows.read_with(cx, |windows, _| {
        windows.own(alone[0]).unwrap().overlays.clone()
    });
    let row = super::Picked {
        chain: Some(LOGIN_BEHIND.into()),
        spot: super::Spot::Open("files"),
    };
    cx.update(|cx| super::actions::picked(&overlays, &app, alone[0], Some(row), cx));
    cx.run_until_parked();
    assert!(home(&app, cx) == behind, "the row's network is in front");
    let opened = keys(&app, cx);
    assert_eq!(opened.len(), 2, "the other network came back too");
    assert!(!opened.contains(&alone[0]), "Spotlight closed");
}

#[gpui_kit::test]
fn window_mode_windows_wait_for_the_app_to_be_opened_after_a_start_at_login(
    cx_a: &mut TestAppContext,
    cx_b: &mut TestAppContext,
    cx_c: &mut TestAppContext,
) {
    let headless = crate::backend::Layout::Headless;
    let before = started(LOGIN, headless, true, cx_a);
    pick(&before, "files", cx_a);
    pick(&before, "calendar", cx_a);
    before.windows.update(cx_a, |windows, cx| windows.quit(cx));
    for key in keys(&before, cx_a) {
        close(&before, key, cx_a);
    }

    let (after, _) = started_at_login(headless, cx_b);
    after.windows.update(cx_b, |windows, cx| {
        windows.launched(crate::shell::Launch::default(), cx)
    });
    cx_b.run_until_parked();
    assert_eq!(
        keys(&after, cx_b).len(),
        3,
        "its windows and the control center, and no Spotlight"
    );
    window_of(&after, "files", cx_b);
    window_of(&after, "calendar", cx_b);
    assert!(home(&after, cx_b) == after.net, "the one in front stays so");

    let (after, _) = started_at_login(headless, cx_c);
    pick(&after, "files", cx_c);
    assert_eq!(keys(&after, cx_c).len(), 3, "one picked opened twice");
}

fn asked_for_over_a_locked_seat(
    asked: &str,
    ask: impl FnOnce(&mut Windows, &mut gpui_kit::Context<Windows>),
    cx: &mut TestAppContext,
) {
    let (app, _) = started_at_login(crate::backend::Layout::Headless, cx);
    let roster = crate::runtime::Roster::listing(&["files"]);
    app.rail.update(cx, |rail, cx| rail.read_off(roster, cx));
    let locked = Screen::Unlock { awaiting: false };
    (app.screen).update(cx, |screen, cx| _ = screen.set(locked, cx));
    cx.run_until_parked();
    assert!(keys(&app, cx).is_empty(), "the seat locked and it opened");
    app.windows.update(cx, ask);
    cx.run_until_parked();
    let console = (app.windows).read_with(cx, |windows, _| windows.console());
    assert!(console.is_some(), "{asked} opened without the key step");
    assert_eq!(keys(&app, cx).len(), 2, "{asked} did not open beside it");
}

#[gpui_kit::test]
fn a_window_asked_for_over_a_locked_seat_after_a_start_at_login_opens_with_the_key_step(
    cx_a: &mut TestAppContext,
    cx_b: &mut TestAppContext,
    cx_c: &mut TestAppContext,
) {
    asked_for_over_a_locked_seat(
        "Settings",
        |windows, cx| windows.open_settings(None, cx),
        cx_a,
    );
    asked_for_over_a_locked_seat(
        "a program",
        |windows, cx| windows.select_view("files", &windows.home().clone(), cx),
        cx_b,
    );
    asked_for_over_a_locked_seat(
        "a link's own window",
        |windows, cx| {
            windows.open_link_window(&windows.home().clone(), "duck://files/room/9", None, cx)
        },
        cx_c,
    );
}

const KNOWN: &str = "known-elsewhere";
const KNOWN_NODE: &str = "http://127.0.0.1:26";

/// A launch with [`STAMPED`] in front at the last quit, and a notice of `chain` pressed before any
/// network connects. The device also knows the network [`KNOWN`].
fn pressed_at_launch(app: &Entities, chain: &str, cx: &mut TestAppContext) -> WindowKey {
    use crate::backend::{NetworkRecord, NodeRecord};
    let known = super::KnownState {
        networks: vec![NetworkRecord {
            network: KNOWN.into(),
            genesis: Some([7; 32]),
            nodes: vec![NodeRecord {
                url: KNOWN_NODE.into(),
                ..NodeRecord::default()
            }],
            ..NetworkRecord::default()
        }],
        ..super::KnownState::default()
    };
    let opened = crate::runtime::notify::Opened::Link {
        chain: Some(chain.to_owned()),
        link: "duck://chat".into(),
        opens_in: None,
    };
    let console = cx.update(|cx| {
        (app.known).update(cx, |it, cx| it.seed(known, cx));
        (app.windows).update(cx, |windows, cx| {
            let console = windows.open(crate::shell::WindowKind::Console, None, None, cx);
            windows.started(None, crate::profile::Launch::default(), cx);
            windows.posted(super::windows::Posted::Banner(opened, None), cx);
            console
        })
    });
    cx.run_until_parked();
    console
}

fn answers(app: &Entities, chain: &str, node: &str, cx: &mut TestAppContext) {
    let net = (app.nets).update(cx, |nets, cx| nets.kept(chain.into(), node.into(), cx));
    let state = SessionState {
        connected: true,
        chain: chain.into(),
        ..SessionState::default()
    };
    (net.session).update(cx, |session, cx| session.seed(state, cx));
    cx.run_until_parked();
}

fn in_front(app: &Entities, chain: &str, cx: &TestAppContext) -> bool {
    let home = (app.windows).read_with(cx, |windows, _| windows.home().clone());
    (app.nets).read_with(cx, |nets, cx| nets.of_chain(chain, cx)) == Some(home)
}

#[gpui_kit::test]
fn a_notice_pressed_at_launch_keeps_the_window_when_the_last_network_connects(
    cx: &mut TestAppContext,
) {
    kept_open(&[(STAMPED, STAMPED_NODE, 4)]);
    let app = unconnected(cx);
    let known = crate::runtime::chain_named(KNOWN, &[7; 32]);
    let console = pressed_at_launch(&app, &known, cx);
    assert!(
        in_front(&app, &known, cx),
        "the notice's network is not shown"
    );
    answers(&app, STAMPED, STAMPED_NODE, cx);
    assert!(
        in_front(&app, &known, cx),
        "the network in front at the last quit took the window back"
    );
    assert_eq!(keys(&app, cx), [console], "a window opened by itself");
}

#[gpui_kit::test]
fn a_notice_pressed_at_launch_opens_in_the_window_its_network_had(cx: &mut TestAppContext) {
    kept_open(&[(STAMPED, STAMPED_NODE, 4), (ANSWERS_SECOND, SECOND_NODE, 2)]);
    let app = unconnected(cx);
    let console = pressed_at_launch(&app, ANSWERS_SECOND, cx);
    assert!(in_front(&app, ANSWERS_SECOND, cx));
    let shown = keys(&app, cx);
    assert!((shown.len() == 2) & shown.contains(&console));
    let left = (app.windows).read_with(cx, |windows, _| windows.net_of(console));
    assert!(
        left == Some(app.net.clone()),
        "the window in front left its network"
    );
}
