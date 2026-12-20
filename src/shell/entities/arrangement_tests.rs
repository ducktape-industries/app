//! The arrangement kept across launches: the windows an app had as it quit, or restarted to update,
//! are the ones the next launch on that network opens, each at its bounds with its panes and routes.
//! A network stays open across a quit and closes once it is let go; an old copy keeps its own.
use super::arrangement::{Arrangement, Open, Seen};
use super::tests::{desk_of, entities};
use super::{Entities, Screen, SessionEvent, SessionState, Windows};
use crate::runtime::WindowKey;
use crate::ui::layout::{Frame, Layout};
use gpui_kit::{Bounds, Pixels, TestAppContext, WindowBounds, point, px, size};

const HOME: &str = "home#0a0a0a0a";
const DESK: (f32, f32) = (1180., 744.);

fn launched(chain: &str, cx: &mut TestAppContext) -> (Entities, WindowKey) {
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
    cx.update(|cx| {
        handle.update(cx, |_, window, cx| {
            window.resize(to);
            window.bounds_changed(cx);
        })
    })
    .unwrap();
    cx.run_until_parked();
    bounds_of(app, key, cx)
}

fn close(app: &Entities, key: WindowKey, cx: &mut TestAppContext) {
    let handle = handle(app, key, cx);
    cx.update(|cx| handle.update(cx, |_, window, _| window.remove_window()))
        .unwrap();
    cx.run_until_parked();
}

type Shape = (
    Vec<(&'static str, Option<Frame>, u64, bool, Option<String>)>,
    usize,
    bool,
);

fn shape(app: &Entities, key: WindowKey, cx: &TestAppContext) -> Shape {
    desk_of(app, key, cx).read_with(cx, |desk, _| {
        let layout = desk.get();
        let panes = layout.panes.iter().map(|pane| {
            let showing = pane.showing.clone();
            (pane.program, pane.frame, pane.z, pane.by_hand, showing)
        });
        (panes.collect(), layout.focused, layout.filled)
    })
}

fn routed(app: &Entities, key: WindowKey, cx: &TestAppContext) -> Vec<Option<String>> {
    desk_of(app, key, cx).read_with(cx, |desk, _| {
        let panes = desk.get().panes.iter();
        panes
            .map(|pane| crate::runtime::take_route(&app.net.network, pane.program, pane.instance))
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
        desk.split("calendar", cx);
        desk.split("files", cx);
        let left = Frame {
            x: 40.,
            y: 30.,
            w: 700.,
            h: 500.,
        };
        let right = Frame {
            x: 520.,
            y: 180.,
            w: 640.,
            h: 480.,
        };
        desk.set_frame(0, left, cx);
        desk.set_frame(1, right, cx);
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
    before.windows.update(cx_a, |windows, cx| windows.quit(cx));
    close(&before, popped, cx_a);
    close(&before, console, cx_a);

    let (after, console) = launched(HOME, cx_b);
    let opened = keys(&after, cx_b);
    assert_eq!(opened.len(), 2, "the pop-out came back: {opened:?}");
    let popped = *opened.iter().find(|key| **key != console).unwrap();
    assert_eq!(bounds_of(&after, console, cx_b), console_at);
    assert_eq!(bounds_of(&after, popped, cx_b), popped_at);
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
        desk.split("files", cx);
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
    console.split("chat");
    let mut call = Layout::default();
    call.split("call");
    let mut files = Layout::default();
    files.split("files");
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
        floated,
        on_top: console,
        seen,
        layout,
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
        let layout = read.windows[index].desk.layout();
        layout.panes.iter().map(|pane| pane.program).collect()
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

fn kept_open(app: &Entities, chain: &str, cx: &TestAppContext) -> Option<bool> {
    app.windows
        .read_with(cx, |windows, _| windows.kept_open(chain))
}

fn seeded(app: &Entities, key: WindowKey, cx: &mut TestAppContext) {
    desk_of(app, key, cx).update(cx, |desk, cx| {
        desk.resize(DESK, cx);
        desk.seed("chat", cx);
    });
    place(app, key, at(0., 0., 1200., 780.).size, cx);
}

#[gpui_kit::test]
fn a_quit_keeps_a_network_open_and_closing_its_last_window_closes_it(
    cx_a: &mut TestAppContext,
    cx_b: &mut TestAppContext,
) {
    let (before, console) = launched(OPEN, cx_a);
    seeded(&before, console, cx_a);
    before.windows.update(cx_a, |windows, cx| windows.quit(cx));
    close(&before, console, cx_a);
    assert_eq!(
        kept_open(&before, OPEN, cx_a),
        Some(true),
        "a quit closed the network"
    );

    let (after, console) = launched(OPEN, cx_b);
    seeded(&after, console, cx_b);
    close(&after, console, cx_b);
    assert_eq!(
        kept_open(&after, OPEN, cx_b),
        Some(false),
        "its last window closed and it stayed open"
    );
}

#[gpui_kit::test]
fn closing_a_network_whose_console_shows_the_launcher_keeps_it_closed(cx: &mut TestAppContext) {
    const LAUNCHER: &str = "launcher-closed#1d1d1d1d";
    let (app, console) = launched(LAUNCHER, cx);
    seeded(&app, console, cx);
    app.screen.update(cx, |screen, cx| {
        screen.set(Screen::Connect, cx);
    });
    cx.run_until_parked();
    close(&app, console, cx);
    assert_eq!(
        kept_open(&app, LAUNCHER, cx),
        Some(false),
        "a network closed on its launcher opens again"
    );
}

#[gpui_kit::test]
fn a_network_left_by_disconnecting_is_kept_closed(cx: &mut TestAppContext) {
    const LEFT: &str = "left#1e1e1e1e";
    let (app, console) = launched(LEFT, cx);
    seeded(&app, console, cx);
    app.windows.update(cx, |windows, cx| windows.leave(cx));
    cx.run_until_parked();
    assert_eq!(
        kept_open(&app, LEFT, cx),
        Some(false),
        "a network left by disconnecting opens again"
    );
}

#[gpui_kit::test]
fn a_network_an_old_copy_holds_is_handed_to_it_and_one_freed_opens_here(cx: &mut TestAppContext) {
    use crate::migrate::{Moved, Open};
    use crate::runtime::notify::Opened;
    cx.executor().allow_parking();
    let (app, _) = launched(HOME, cx);
    let chain = ducklink::ChainId::of("moved", &[0; 32])
        .unwrap()
        .to_string();
    let profile = crate::profile::of_chain(&chain).unwrap();
    app.windows.update(cx, |windows, cx| {
        let held = Moved::Held {
            profile: profile.clone(),
            socket: None,
        };
        windows.moved(held, cx)
    });
    let link = ducklink::mint(&chain, "chat", &[]).unwrap();
    let banner = super::windows::Posted::Banner(
        Opened::Link {
            chain: Some(chain.clone()),
            link,
        },
        None,
    );
    app.windows
        .update(cx, |windows, cx| windows.posted(banner, cx));
    cx.run_until_parked();
    let toast = app.toast.read_with(cx, |toast, _| toast.get().clone());
    assert!(toast.contains("held by an old window"), "{toast:?}");

    let open = Open {
        chain: chain.clone(),
        node: Some("http://127.0.0.1:9".into()),
        windows: None,
    };
    app.windows.update(cx, |windows, cx| {
        let freed = Moved::Freed {
            profile,
            open: Some(open),
        };
        windows.moved(freed, cx)
    });
    assert_eq!(
        kept_open(&app, &chain, cx),
        Some(true),
        "the network freed does not open again"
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
    use crate::migrate::{Moved, Open};
    let app = unconnected(cx);
    app.windows.update(cx, |windows, cx| {
        let open = Open {
            chain: HOME.into(),
            node: Some(NODE.into()),
            windows: None,
        };
        windows.take_move(Moved::Open(open), cx);
    });
    assert_eq!(
        recent_held(&app, cx),
        0,
        "a move taken before the launch connected"
    );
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

#[gpui_kit::test]
fn a_launch_leaves_the_network_an_old_copy_holds_to_it(cx: &mut TestAppContext) {
    use crate::migrate::{Moved, Open};
    let app = unconnected(cx);
    let chain = ducklink::ChainId::of("moved", &[0; 32])
        .unwrap()
        .to_string();
    let profile = crate::profile::of_chain(&chain).unwrap();
    app.windows.update(cx, |windows, cx| {
        let held = Moved::Held {
            profile,
            socket: None,
        };
        windows.take_move(held, cx);
        let open = Open {
            chain: chain.clone(),
            node: Some(NODE.into()),
            windows: None,
        };
        windows.take_move(Moved::Open(open), cx);
        windows.started(Some(NODE.into()), crate::profile::Launch::default(), cx);
    });
    assert_eq!(
        recent_held(&app, cx),
        0,
        "a Recent Net was made for the copy's network"
    );
    let connecting = app
        .session
        .read_with(cx, |session, _| session.get().connecting);
    assert!(!connecting, "home connected the copy's network");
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
        cx.emit(SessionEvent::Connected);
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
            desk.get().panes.iter().any(|pane| pane.program == program)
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
        2,
        "node first: {node_first}: each kept window came back, and no other"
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

    let after = started(LATE, crate::backend::Layout::MenuBar, false, cx_b);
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

#[gpui_kit::test]
fn a_relaunch_opens_only_the_network_shown_at_quit(
    cx_a: &mut TestAppContext,
    cx_b: &mut TestAppContext,
) {
    let (before, console) = launched(SHOWN, cx_a);
    let state = SessionState {
        connected: true,
        chain: SHOWN.into(),
        connected_rpc: SHOWN_NODE.into(),
        ..SessionState::default()
    };
    before
        .session
        .update(cx_a, |session, cx| session.seed(state, cx));
    seeded(&before, console, cx_a);
    before.windows.update(cx_a, |windows, cx| {
        let reached_later = Arrangement {
            fronted: 7,
            node: Some("http://127.0.0.1:22".into()),
            ..Arrangement::default()
        };
        windows.keep_for_test(NOT_SHOWN, reached_later, cx);
        let never_back = Arrangement {
            open: true,
            node: Some("http://127.0.0.1:23".into()),
            ..Arrangement::default()
        };
        windows.keep_for_test(NEVER_BACK, never_back, cx);
    });
    before.nets.update(cx_a, |nets, _| {
        nets.reopen(NEVER_BACK.into(), Some("http://127.0.0.1:23".into()))
    });
    before.windows.update(cx_a, |windows, cx| windows.quit(cx));
    close(&before, console, cx_a);
    assert_eq!(
        kept_open(&before, NEVER_BACK, cx_a),
        Some(false),
        "a network no window showed this run stays open for the next"
    );
    let shown = before
        .windows
        .read_with(cx_a, |windows, _| windows.kept(SHOWN))
        .expect("the network shown is kept");
    assert!(shown.open, "the network shown at quit closed");
    assert!(
        shown.fronted > 0,
        "the quit did not stamp the network in front"
    );

    let after = unconnected(cx_b);
    after.windows.update(cx_b, |windows, cx| {
        windows.started(None, crate::profile::Launch::default(), cx);
    });
    let reaching = after
        .session
        .read_with(cx_b, |session, _| session.get().reaching.clone());
    assert_eq!(
        reaching, SHOWN_NODE,
        "the launch reached a network that was not shown at quit"
    );
}

const STAMPED: &str = "stamped-front#2d2d2d2d";
const ANSWERS_SECOND: &str = "answers-second#2e2e2e2e";
const STAMPED_NODE: &str = "http://127.0.0.1:24";
const SECOND_NODE: &str = "http://127.0.0.1:25";

#[gpui_kit::test]
fn a_network_kept_open_behind_comes_back_behind_the_one_in_front(cx: &mut TestAppContext) {
    let app = unconnected(cx);
    app.windows.update(cx, |windows, cx| {
        let stamped = Arrangement {
            open: true,
            fronted: 4,
            node: Some(STAMPED_NODE.into()),
            ..Arrangement::default()
        };
        windows.keep_for_test(STAMPED, stamped, cx);
        let behind = Arrangement {
            open: true,
            fronted: 2,
            node: Some(SECOND_NODE.into()),
            ..Arrangement::default()
        };
        windows.keep_for_test(ANSWERS_SECOND, behind, cx);
    });
    app.nets.update(cx, |nets, _| {
        nets.reopen(STAMPED.into(), Some(STAMPED_NODE.into()));
        nets.reopen(ANSWERS_SECOND.into(), Some(SECOND_NODE.into()));
    });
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
