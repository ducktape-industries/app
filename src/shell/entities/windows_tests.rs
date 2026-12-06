//! The windows, moved by their methods (windows.rs), and what the app-wide
//! entities around them do on their own: a toast's clock, a pref's write,
//! the theme's sync, the network left.
use super::tests::{active, desk_of, entities, notifies, programs};
use super::{Entities, Overlay, SessionState, Windows};
use crate::runtime::WindowKey;
use crate::shell::WindowKind;
use crate::ui::layout::{EMPTY, Frame};
use gpui_kit::{AppContext as _, Bounds, TestAppContext, VisualTestContext, point, px, size};

const DESK: (f32, f32) = (1280., 764.);

/// The app's entities with a console open on a measured desk showing
/// "chat", its OS window on the test platform; a window that closes is
/// forgotten, as `launch::run` wires it.
fn console(cx: &mut TestAppContext) -> (Entities, WindowKey) {
    let app = cx.update(|cx| {
        gpui_kit::init(cx);
        let app = entities(cx);
        Windows::forget_closed(&app.windows, cx);
        app
    });
    let at = Bounds::new(point(px(0.), px(0.)), size(px(1280.), px(800.)));
    let key = app.windows.update(cx, |windows, cx| {
        windows.open(WindowKind::Console, Some(at), None, cx)
    });
    cx.run_until_parked();
    desk_of(&app, key, cx).update(cx, |desk, cx| {
        desk.resize(DESK, cx);
        desk.seed("chat", cx);
    });
    (app, key)
}

fn window_count(app: &Entities, cx: &TestAppContext) -> usize {
    app.windows
        .read_with(cx, |windows, _| windows.handles().len())
}

/// The one window that is not the console.
fn popped(app: &Entities, console: WindowKey, cx: &TestAppContext) -> WindowKey {
    app.windows.read_with(cx, |windows, _| {
        *windows
            .by_window()
            .keys()
            .find(|key| **key != console)
            .expect("a window of its own")
    })
}

fn listed(app: &Entities, programs: &[&str], cx: &mut TestAppContext) {
    let roster = crate::runtime::Roster::listing(programs);
    app.rail.update(cx, |rail, cx| rail.read_off(roster, cx));
}

/// The route waiting for the seat of window `key`'s pane showing `program`,
/// taken; none while no pane shows it.
fn routed(
    app: &Entities,
    key: WindowKey,
    program: &'static str,
    cx: &TestAppContext,
) -> Option<String> {
    let layout = desk_of(app, key, cx).read_with(cx, |desk, _| desk.get().clone());
    let pane = layout.panes.iter().find(|pane| pane.program == program)?;
    crate::runtime::take_route(crate::runtime::in_hand(), program, pane.instance)
}

/// A view picked from ⌘K or a menu opens as a bar click does: the focused
/// window keeps its program, and the pick is the program in front.
#[gpui_kit::test]
fn a_picked_view_opens_beside_the_focused_one(cx: &mut TestAppContext) {
    let (app, key) = console(cx);
    let pick = |program, cx: &mut TestAppContext| {
        app.windows.update(cx, |windows, cx| {
            windows.select_view(program, &windows.home().clone(), cx)
        })
    };
    pick("files", cx);
    assert_eq!(programs(&app, key, cx), ["chat", "files"]);
    assert_eq!(active(&app, cx), Some("files"));
    pick("chat", cx);
    assert_eq!(
        programs(&app, key, cx),
        ["chat", "files"],
        "the window it is in"
    );
    assert_eq!(active(&app, cx), Some("chat"));
    // a desk of many windows opens one more of its own
    let desk = desk_of(&app, key, cx);
    for _ in 0..16 {
        desk.update(cx, |desk, cx| desk.split("files", cx));
    }
    let before = desk.read_with(cx, |desk, _| desk.get().panes.len());
    pick("calendar", cx);
    assert_eq!(
        desk.read_with(cx, |desk, _| desk.get().shown()),
        Some("calendar")
    );
    assert_eq!(
        desk.read_with(cx, |desk, _| desk.get().panes.len()),
        before + 1
    );
}

/// A pane popped out keeps its instance (its view) in a window of its
/// own; popped back in, it lands on the desk and its window goes.
#[gpui_kit::test]
fn pop_out_and_back_in_keep_the_pane(cx: &mut TestAppContext) {
    let (app, console) = console(cx);
    let desk = desk_of(&app, console, cx);
    desk.update(cx, |desk, cx| desk.split("files", cx));
    let files = desk.read_with(cx, |desk, _| desk.get().panes[1].instance);
    app.windows.update(cx, |windows, cx| {
        windows.pop_out(console, 1, None, None, cx)
    });
    cx.run_until_parked();
    assert_eq!(programs(&app, console, cx), ["chat"]);
    let popped_key = popped(&app, console, cx);
    assert_eq!(window_count(&app, cx), 2, "the pop-out's window opened");
    assert_eq!(
        programs(&app, popped_key, cx),
        ["files"],
        "the pane is in its own window"
    );
    let popped_desk = desk_of(&app, popped_key, cx);
    assert_eq!(
        popped_desk.read_with(cx, |desk, _| desk.get().panes[0].instance),
        files
    );
    app.windows
        .update(cx, |windows, cx| windows.pop_in(popped_key, cx));
    cx.run_until_parked();
    assert_eq!(
        desk.read_with(cx, |desk, _| desk.get().panes[1].instance),
        files
    );
    assert!(
        app.windows
            .read_with(cx, |windows, _| windows.own(popped_key).is_none()),
        "the pop-out's window is still listed"
    );
    assert_eq!(window_count(&app, cx), 1);
    // an empty window has no view to carry out
    desk.update(cx, |desk, cx| desk.split(EMPTY, cx));
    let focused = desk.read_with(cx, |desk, _| desk.get().focused);
    app.windows.update(cx, |windows, cx| {
        windows.pop_out(console, focused, None, None, cx)
    });
    cx.run_until_parked();
    assert_eq!(window_count(&app, cx), 1);
    assert_eq!(programs(&app, console, cx), ["chat", "files", EMPTY]);
}

/// The AX door names a window for its life: the console closing renames
/// no other window, and the console opening after it is "console" again.
#[gpui_kit::test]
fn a_window_keeps_its_door_name(cx: &mut TestAppContext) {
    let (app, console) = console(cx);
    let desk = desk_of(&app, console, cx);
    desk.update(cx, |desk, cx| desk.split("files", cx));
    app.windows.update(cx, |windows, cx| {
        windows.pop_out(console, 1, None, None, cx)
    });
    cx.run_until_parked();
    let popped_key = popped(&app, console, cx);
    let names = |cx: &TestAppContext| {
        app.windows.read_with(cx, |windows, _| {
            windows
                .served()
                .into_iter()
                .map(|(name, key, _)| (key, name))
                .collect::<Vec<_>>()
        })
    };
    let before = names(cx);
    assert_eq!(before.len(), 2);
    assert_eq!(before[0], (console, "console".to_owned()));
    let popped_name = before[1].1.clone();
    assert_ne!(popped_name, "console");
    let handle = app
        .windows
        .read_with(cx, |windows, _| windows.handles()[&console]);
    cx.update_window(handle, |_, window, _| window.remove_window())
        .unwrap();
    cx.run_until_parked();
    assert_eq!(
        names(cx),
        [(popped_key, popped_name.clone())],
        "the pop-out kept its name"
    );
    app.windows
        .update(cx, |windows, cx| windows.raise_console(cx));
    cx.run_until_parked();
    let reopened = app
        .windows
        .read_with(cx, |windows, _| windows.console())
        .expect("a console");
    assert_eq!(
        names(cx),
        [(popped_key, popped_name), (reopened, "console".to_owned())]
    );
}

/// A link, read against the chain in hand: on this chain the seat opens
/// and its view is handed the route; another chain's link opens the seat,
/// routes nothing, and says why; a view nobody lists opens nothing.
#[gpui_kit::test]
fn a_link_opens_the_seat_and_a_bad_one_toasts(cx: &mut TestAppContext) {
    let (app, key) = console(cx);
    app.session.update(cx, |session, cx| {
        let mut state = SessionState::booted();
        state.chain = "testkit#0a1b2c3d".into();
        session.seed(state, cx);
    });
    listed(&app, &["link-test-here", "link-test-away"], cx);
    let toast = |cx: &TestAppContext| app.toast.read_with(cx, |toast, _| toast.get().clone());
    let open = |link: &str, cx: &mut TestAppContext| {
        app.windows
            .update(cx, |windows, cx| windows.open_link(link, None, cx))
    };
    open("duck://testkit-0a1b2c3d/link-test-here/tx/00ff", cx);
    assert_eq!(active(&app, cx), Some("link-test-here"));
    assert_eq!(programs(&app, key, cx), ["chat", "link-test-here"]);
    assert!(toast(cx).is_empty(), "the view coming forward says it");
    assert_eq!(
        routed(&app, key, "link-test-here", cx).as_deref(),
        Some("tx/00ff"),
        "the pane the link opened was not handed its route"
    );
    // another chain's link opens the seat, routes nothing, and says why
    open("duck://othernet-0a1b2c3d/link-test-away/tx/00ff", cx);
    assert_eq!(active(&app, cx), Some("link-test-away"));
    assert_eq!(routed(&app, key, "link-test-away", cx), None);
    assert!(toast(cx).contains("othernet"), "{:?}", toast(cx));
    // a view nobody lists opens nothing
    app.toast.update(cx, |toast, cx| toast.dismiss(cx));
    open("duck://testkit-0a1b2c3d/link-test-nowhere/x", cx);
    assert_eq!(active(&app, cx), Some("link-test-away"));
    assert!(toast(cx).contains("link-test-nowhere"), "{:?}", toast(cx));
    assert_eq!(
        programs(&app, key, cx),
        ["chat", "link-test-here", "link-test-away"]
    );
}

/// An http(s) link opens in the view whose manifest declares `browse`,
/// handed the whole address as its route, in a build with a web view;
/// without one, or for an address no page may load (one carrying
/// credentials), the system browser takes it. The live runner shows one view,
/// so this test is the routing's proof.
#[gpui_kit::test]
fn an_https_link_opens_in_the_web_view_else_in_the_system_browser(cx: &mut TestAppContext) {
    use view_wire::methods::Capability;
    let (app, key) = console(cx);
    crate::render::web::seen("web-link-test", &[Capability::Host]);
    app.session.update(cx, |session, cx| {
        let state = SessionState {
            connected: true,
            ..SessionState::default()
        };
        session.seed(state, cx)
    });
    listed(&app, &["web-link-test"], cx);
    app.screen
        .update(cx, |screen, cx| screen.set(super::Screen::Desk, cx));
    let handed = vec!["--flag".to_string(), "https://example.com/held".to_string()];
    app.windows
        .update(cx, |windows, cx| windows.hold_links(handed, cx));
    cx.run_until_parked();
    assert_eq!(
        cx.opened_url(),
        None,
        "handed on before the views were read"
    );
    assert_eq!(routed(&app, key, "web-link-test", cx), None);
    crate::render::web::seen("web-link-test", &[Capability::Host, Capability::Browse]);
    listed(&app, &["web-link-test", "chat"], cx);
    cx.run_until_parked();
    if cfg!(feature = "web") {
        assert_eq!(
            routed(&app, key, "web-link-test", cx).as_deref(),
            Some("https://example.com/held")
        );
        assert_eq!(cx.opened_url(), None);
    }
    let open = |link: &str, cx: &mut TestAppContext| {
        app.windows
            .update(cx, |windows, cx| windows.open_link(link, None, cx))
    };
    open("https://example.com/a?b=1", cx);
    if cfg!(feature = "web") {
        assert_eq!(active(&app, cx), Some("web-link-test"));
        assert_eq!(
            routed(&app, key, "web-link-test", cx).as_deref(),
            Some("https://example.com/a?b=1")
        );
        assert_eq!(cx.opened_url(), None);
    } else {
        assert_eq!(
            cx.opened_url().as_deref(),
            Some("https://example.com/a?b=1")
        );
        assert_eq!(routed(&app, key, "web-link-test", cx), None);
    }
    open("https://someone@example.com/b", cx);
    assert_eq!(
        cx.opened_url().as_deref(),
        Some("https://someone@example.com/b")
    );
    assert_eq!(routed(&app, key, "web-link-test", cx), None);
    crate::render::web::seen("web-link-test", &[Capability::Host, Capability::Web]);
    open("https://example.com/c", cx);
    assert_eq!(cx.opened_url().as_deref(), Some("https://example.com/c"));
}

#[gpui_kit::test]
fn the_update_notice_opens_settings_on_updates(cx: &mut TestAppContext) {
    let (app, _) = console(cx);
    let token = "mako-banner-7";
    let clicked =
        super::windows::Posted::Banner(crate::runtime::notify::Opened::Updates, Some(token.into()));
    app.windows
        .update(cx, |windows, cx| windows.posted(clicked, cx));
    cx.run_until_parked();
    assert_eq!(
        settings_shown(&app, cx),
        Some(Overlay::Settings(super::SettingsPage::Updates))
    );
    let activated = crate::shell::windows::ACTIVATED.with_borrow(|told| told.clone());
    assert_eq!(
        activated.last().map(|(_, told)| told.as_deref()),
        Some(Some(token)),
        "the console came forward with the click's token"
    );
}

/// The updater's notice put into the centre (its row, then `UpdatesMoved`
/// as its reading moves): the bell's count follows, and the row picked
/// opens Settings in its own window, on its Updates page, as its banner does.
#[gpui_kit::test]
fn an_update_notices_row_reaches_the_bell_and_opens_updates(cx: &mut TestAppContext) {
    let (app, _) = console(cx);
    let unread = |cx: &mut TestAppContext| app.notifications.read_with(cx, |it, _| it.unread());
    let before = unread(cx);
    app.notifications.read_with(cx, |notifications, _| {
        let at = crate::runtime::notify::wall();
        notifications.center().lock().post_host(
            "Ducktape 0.2.0 is ready.",
            "Restart to update.",
            "update",
            at,
        )
    });
    app.windows.update(cx, |windows, cx| {
        windows.posted(super::windows::Posted::UpdatesMoved, cx)
    });
    assert_eq!(unread(cx), before + 1, "the bell's count stayed");
    let row = app.notifications.read_with(cx, |notifications, _| {
        notifications
            .rows_where(|entry| entry.tag == "update")
            .into_iter()
            .next()
            .unwrap()
    });
    app.windows
        .update(cx, |windows, cx| windows.open_notice(&row, cx));
    cx.run_until_parked();
    assert_eq!(
        settings_shown(&app, cx),
        Some(Overlay::Settings(super::SettingsPage::Updates))
    );
}

/// Two windows of one program: a link from outside them (a notice,
/// Spotlight, the OS) goes to the one `open_program` brings forward and
/// to no other; with the program only in a pop-out, to the pop-out it
/// raises, and the desk opens nothing.
#[gpui_kit::test]
fn an_outside_link_reaches_only_the_window_it_brings_forward(cx: &mut TestAppContext) {
    const PROGRAM: &str = "two-window-link";
    let (app, console) = console(cx);
    listed(&app, &[PROGRAM], cx);
    let desk = desk_of(&app, console, cx);
    desk.update(cx, |desk, cx| {
        desk.split(PROGRAM, cx);
        desk.split(PROGRAM, cx);
    });
    let open = |cx: &mut TestAppContext| {
        app.windows.update(cx, |windows, cx| {
            windows.open_link(&format!("duck://{PROGRAM}/room/9"), None, cx)
        })
    };
    open(cx);
    let layout = desk.read_with(cx, |desk, _| desk.get().clone());
    let forward = layout.panes[layout.focused].instance;
    let other = layout
        .panes
        .iter()
        .find(|pane| pane.program == PROGRAM && pane.instance != forward)
        .expect("two windows of the program")
        .instance;
    assert_eq!(
        crate::runtime::take_route(crate::runtime::in_hand(), PROGRAM, forward).as_deref(),
        Some("room/9")
    );
    assert_eq!(
        crate::runtime::take_route(crate::runtime::in_hand(), PROGRAM, other),
        None,
        "the window left behind was handed the route too"
    );
    // the program in a pop-out only
    let at = |instance, cx: &TestAppContext| {
        let layout = desk.read_with(cx, |desk, _| desk.get().clone());
        layout
            .panes
            .iter()
            .position(|pane| pane.instance == instance)
    };
    let index = at(other, cx).unwrap();
    desk.update(cx, |desk, cx| _ = desk.close(index, cx));
    let index = at(forward, cx).unwrap();
    app.windows.update(cx, |windows, cx| {
        windows.pop_out(console, index, None, None, cx)
    });
    cx.run_until_parked();
    assert_eq!(programs(&app, console, cx), ["chat"]);
    open(cx);
    assert_eq!(
        programs(&app, console, cx),
        ["chat"],
        "the desk opened it again"
    );
    assert_eq!(
        crate::runtime::take_route(crate::runtime::in_hand(), PROGRAM, forward).as_deref(),
        Some("room/9"),
        "the pop-out was not handed the route"
    );
}

#[gpui_kit::test]
fn a_link_window_opens_a_window_of_its_own_and_the_same_link_raises_it(cx: &mut TestAppContext) {
    const PROGRAM: &str = "window-link-test";
    let (app, console) = console(cx);
    listed(&app, &[PROGRAM], cx);
    let open = |link: &str, cx: &mut TestAppContext| {
        app.windows
            .update(cx, |windows, cx| windows.open_link_window(link, None, cx));
        cx.run_until_parked();
    };
    let keys = |cx: &TestAppContext| {
        app.windows.read_with(cx, |windows, _| {
            windows.by_window().keys().copied().collect::<Vec<_>>()
        })
    };
    let room = format!("duck://{PROGRAM}/room/9");
    open(&room, cx);
    assert_eq!(window_count(&app, cx), 2, "the link's window did not open");
    assert_eq!(programs(&app, console, cx), ["chat"], "the desk opened it");
    let first = popped(&app, console, cx);
    assert_eq!(programs(&app, first, cx), [PROGRAM]);
    assert_eq!(active(&app, cx), Some(PROGRAM));
    assert_eq!(routed(&app, first, PROGRAM, cx).as_deref(), Some("room/9"));
    open(&room, cx);
    assert_eq!(
        window_count(&app, cx),
        2,
        "the same link opened a second window"
    );
    assert_eq!(
        routed(&app, first, PROGRAM, cx).as_deref(),
        Some("room/9"),
        "the window raised again was not handed the route"
    );
    open(&format!("duck://{PROGRAM}/room/10"), cx);
    assert_eq!(
        window_count(&app, cx),
        3,
        "another link took the first window"
    );
    open("https://example.com/a", cx);
    assert_eq!(cx.opened_url().as_deref(), Some("https://example.com/a"));
    assert_eq!(window_count(&app, cx), 3, "an https link opened a window");
    app.windows
        .update(cx, |windows, cx| windows.pop_in(first, cx));
    cx.run_until_parked();
    assert_eq!(programs(&app, console, cx), ["chat", PROGRAM]);
    let before = keys(cx);
    open(&room, cx);
    let after = keys(cx);
    let opened: Vec<_> = after.iter().filter(|key| !before.contains(key)).collect();
    let [again] = opened.as_slice() else {
        panic!("a link whose pane went back on the desk opened {opened:?}");
    };
    assert_eq!(programs(&app, **again, cx), [PROGRAM]);
    assert_eq!(
        routed(&app, **again, PROGRAM, cx).as_deref(),
        Some("room/9")
    );
    assert_eq!(
        programs(&app, console, cx),
        ["chat", PROGRAM],
        "the pane on the desk moved"
    );
}

#[gpui_kit::test]
fn a_views_link_window_opens_its_target_in_a_window_of_its_own(cx: &mut TestAppContext) {
    use crate::runtime::{Intent, intent_for_test};
    const PROGRAM: &str = "link-window-view";
    const LINKED: &str = "link-window-target";
    let (app, console, _, mut native, instance) = floating_console(PROGRAM, cx);
    let roster = crate::runtime::Roster::listing(&[PROGRAM, LINKED]);
    app.rail
        .update(&mut native, |rail, cx| rail.read_off(roster, cx));
    let link = format!("duck://{LINKED}/room/7");
    intent_for_test(PROGRAM, instance, Intent::OpenWindow(link));
    turn(&app, &mut native);
    assert_eq!(programs(&app, console, &native), [PROGRAM]);
    let opened = app.windows.read_with(&native, |windows, _| {
        windows
            .by_window()
            .keys()
            .copied()
            .find(|key| *key != console)
    });
    let Some(opened) = opened else {
        panic!("the link opened no window of its own");
    };
    assert_eq!(programs(&app, opened, &native), [LINKED]);
    let pane =
        desk_of(&app, opened, &native).read_with(&native, |desk, _| desk.get().panes[0].instance);
    assert_eq!(
        crate::runtime::take_route(crate::runtime::in_hand(), LINKED, pane).as_deref(),
        Some("room/7"),
        "the window's view was not handed its route"
    );
}

#[gpui_kit::test]
fn a_views_link_pane_opens_beside_it_behind_or_in_front(cx: &mut TestAppContext) {
    use crate::runtime::{Intent, intent_for_test};
    const PROGRAM: &str = "link-pane-view";
    let (app, console, _, mut native, instance) = floating_console(PROGRAM, cx);
    let roster = crate::runtime::Roster::listing(&[PROGRAM]);
    app.rail
        .update(&mut native, |rail, cx| rail.read_off(roster, cx));
    let link = format!("duck://{PROGRAM}/room/7");
    let panes = |native: &VisualTestContext| {
        desk_of(&app, console, native).read_with(native, |desk, _| {
            let layout = desk.get();
            let panes: Vec<u64> = layout.panes.iter().map(|pane| pane.instance).collect();
            let focused = panes[layout.focused];
            (panes, focused)
        })
    };
    intent_for_test(PROGRAM, instance, Intent::OpenPaneBehind(link.clone()));
    turn(&app, &mut native);
    let (behind, focused) = panes(&native);
    let [asking, opened] = behind.as_slice() else {
        panic!("one pane beside the view: {behind:?}");
    };
    assert_eq!(*asking, instance);
    assert_eq!(focused, instance, "the pane behind took the focus");
    assert_eq!(
        crate::runtime::take_route(crate::runtime::in_hand(), PROGRAM, *opened).as_deref(),
        Some("room/7")
    );
    intent_for_test(PROGRAM, instance, Intent::OpenPaneInFront(link));
    turn(&app, &mut native);
    let (in_front, focused) = panes(&native);
    assert_eq!(in_front.len(), 3, "{in_front:?}");
    assert_eq!(in_front[0], instance);
    assert_eq!(
        focused, in_front[1],
        "the pane in front did not take the focus"
    );
    assert_eq!(
        crate::runtime::take_route(crate::runtime::in_hand(), PROGRAM, in_front[1]).as_deref(),
        Some("room/7")
    );
}

/// The same link notice while it is up is not shown again, so a view
/// repeating a bad link cannot keep the notice up past its time.
#[gpui_kit::test]
fn a_repeated_link_notice_does_not_restart_the_toast(cx: &mut TestAppContext) {
    let (app, _) = console(cx);
    listed(&app, &["notice-test"], cx);
    let toast = |cx: &TestAppContext| app.toast.read_with(cx, |toast, _| toast.get().clone());
    let open = |cx: &mut TestAppContext| {
        app.windows.update(cx, |windows, cx| {
            windows.open_link("duck://testkit-0a1b2c3d/notice-test-nowhere/x", None, cx)
        })
    };
    open(cx);
    assert!(toast(cx).contains("notice-test-nowhere"), "{:?}", toast(cx));
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(3000));
    cx.run_until_parked();
    open(cx);
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(700));
    cx.run_until_parked();
    assert!(
        toast(cx).is_empty(),
        "the repeated notice restarted the toast"
    );
}

/// A pick and a link both land in the console's desk at once, each of
/// them; leaving the network empties every window, keeping its measure,
/// closes what is open over it, and takes the badges, the active program
/// and the program list with it: a link then opens nothing, never a
/// program of the network left.
#[gpui_kit::test]
fn spotlight_and_links_both_land_in_the_desk_and_leaving_clears_it(cx: &mut TestAppContext) {
    // leaving locks the signer: the seat is one for the process
    let _seat = crate::backend::seat_serial();
    let (app, key) = console(cx);
    listed(&app, &["pane-link"], cx);
    app.rail
        .update(cx, |rail, cx| rail.set_badge("pane-link", 2, cx));
    app.windows.update(cx, |windows, cx| {
        windows.select_view("forge", &windows.home().clone(), cx);
        windows.open_link("duck://pane-link/x", None, cx);
    });
    assert_eq!(programs(&app, key, cx), ["chat", "forge", "pane-link"]);
    assert_eq!(active(&app, cx), Some("pane-link"));
    let overlays = app
        .windows
        .read_with(cx, |windows, _| windows.own(key).unwrap().overlays.clone());
    overlays.update(cx, |it, cx| it.open(Overlay::Spotlight, cx));
    app.session.update(cx, |session, cx| session.disconnect(cx));
    cx.run_until_parked();
    let layout = desk_of(&app, key, cx).read_with(cx, |desk, _| desk.get().clone());
    assert!(layout.panes.is_empty(), "leaving left panes");
    assert_eq!(layout.desk, Some(DESK));
    assert!(!layout.initialized);
    assert_eq!(active(&app, cx), None);
    assert_eq!(overlays.read_with(cx, |it, _| *it.get()), None);
    assert!(app.rail.read_with(cx, |rail, _| rail.badges().is_empty()));
    assert!(
        app.rail.read_with(cx, |rail, _| rail.rows().is_empty()),
        "the left network's programs are still listed"
    );
    app.windows.update(cx, |windows, cx| {
        windows.open_link("duck://pane-link/x", None, cx)
    });
    assert_eq!(
        active(&app, cx),
        None,
        "a link opened a program of the network left"
    );
    assert!(programs(&app, key, cx).is_empty());
    assert!(!app.toast.read_with(cx, |toast, _| toast.get().is_empty()));
}

/// A badge set before its view opens stays until the view clears it.
#[gpui_kit::test]
fn opening_a_view_keeps_its_badge_until_the_view_clears_it(cx: &mut TestAppContext) {
    let (app, _) = console(cx);
    app.rail
        .update(cx, |rail, cx| rail.set_badge("chat", 3, cx));
    app.windows.update(cx, |windows, cx| {
        windows.select_view("chat", &windows.home().clone(), cx)
    });
    assert_eq!(app.rail.read_with(cx, |rail, _| rail.badge("chat")), 3);
    app.rail
        .update(cx, |rail, cx| rail.set_badge("chat", 0, cx));
    assert!(app.rail.read_with(cx, |rail, _| rail.badges().is_empty()));
}

/// A toast shows for 3.6 s on its own clock and takes itself down: one
/// notify up, one down, none between.
#[gpui_kit::test]
fn a_toast_dismisses_itself_after_3_6_s_with_two_notifies(cx: &mut TestAppContext) {
    let app = cx.update(entities);
    let (seen, _seen) = notifies(&app.toast, cx);
    app.toast
        .update(cx, |toast, cx| toast.show("Saved.".into(), cx));
    assert_eq!(
        app.toast.read_with(cx, |toast, _| toast.get().clone()),
        "Saved."
    );
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(3500));
    cx.run_until_parked();
    assert_eq!(seen.get(), 1, "the toast moved before its time");
    assert_eq!(
        app.toast.read_with(cx, |toast, _| toast.get().clone()),
        "Saved."
    );
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(200));
    cx.run_until_parked();
    assert!(app.toast.read_with(cx, |toast, _| toast.get().is_empty()));
    assert_eq!(seen.get(), 2);
    // the same notice again notifies nothing on its way up
    app.toast
        .update(cx, |toast, cx| toast.show("Again.".into(), cx));
    app.toast
        .update(cx, |toast, cx| toast.show("Again.".into(), cx));
    assert_eq!(seen.get(), 3);
}

/// A node answering (`SessionEvent::Connected`) brings the console back:
/// with its window closed to the tray, a new one opens.
#[gpui_kit::test]
fn a_node_answering_reopens_a_closed_console(cx: &mut TestAppContext) {
    use super::SessionEvent;
    let (app, key) = console(cx);
    let handle = app
        .windows
        .read_with(cx, |windows, _| windows.handles()[&key]);
    cx.update_window(handle, |_, window, _| window.remove_window())
        .unwrap();
    cx.run_until_parked();
    assert_eq!(window_count(&app, cx), 0, "the console never closed");
    app.session
        .update(cx, |_, cx| cx.emit(SessionEvent::Connected));
    cx.run_until_parked();
    assert_eq!(
        window_count(&app, cx),
        1,
        "the node answered and no console came"
    );
}

/// A notice setting saved reaches the file and `Prefs` in the call that
/// saved it, with one notify; a reload after it moves nothing.
#[gpui_kit::test]
fn a_pref_write_notifies_once_and_reaches_disk(cx: &mut TestAppContext) {
    use crate::runtime::notify;
    let app = cx.update(entities);
    let front = |cx: &TestAppContext| {
        app.prefs
            .read_with(cx, |prefs, _| prefs.get().notify.in_front)
    };
    let next = !front(cx);
    let (seen, _seen) = notifies(&app.prefs, cx);
    app.prefs
        .update(cx, |prefs, cx| prefs.set_notify_in_front(next, cx));
    assert_eq!(front(cx), next, "the saved setting never reached Prefs");
    assert_eq!(
        notify::Settings::load().in_front,
        next,
        "the saved setting never reached the file"
    );
    app.prefs.update(cx, |prefs, cx| prefs.reload(cx));
    assert_eq!(seen.get(), 1, "the save, and nothing after it");
}

/// The door's walk puts a saved notice setting back: `Prefs` follows the
/// file back, not only the next save.
#[gpui_kit::test]
fn a_kept_notice_setting_put_back_reaches_the_prefs_slice(cx: &mut TestAppContext) {
    use crate::shell::layers::Kept;
    let (app, key) = console(cx);
    let front = |cx: &TestAppContext| {
        app.prefs
            .read_with(cx, |prefs, _| prefs.get().notify.in_front)
    };
    let handle = app
        .windows
        .read_with(cx, |windows, _| windows.handles()[&key]);
    let kept = cx
        .update_window(handle, |_, window, cx| Kept::of(window, cx))
        .unwrap()
        .expect("the console is the shell's");
    let before = front(cx);
    app.prefs
        .update(cx, |prefs, cx| prefs.set_notify_in_front(!before, cx));
    cx.update(|cx| kept.restore(cx));
    assert_eq!(
        front(cx),
        before,
        "Prefs kept the setting the walk put back"
    );
}

/// The door's walk puts the layout back as it found it, not picked, in
/// `Prefs` as in the file.
#[gpui_kit::test]
fn a_kept_layout_put_back_reaches_the_prefs_slice(cx: &mut TestAppContext) {
    use crate::backend::{Layout, load_layout};
    use crate::shell::layers::Kept;
    let (app, key) = console(cx);
    let handle = app
        .windows
        .read_with(cx, |windows, _| windows.handles()[&key]);
    let kept = cx
        .update_window(handle, |_, window, cx| Kept::of(window, cx))
        .unwrap()
        .expect("the console is the shell's");
    app.prefs
        .update(cx, |prefs, cx| prefs.set_layout(Layout::Sidebar, cx));
    cx.update(|cx| kept.restore(cx));
    let layout = app.prefs.read_with(cx, |prefs, _| prefs.get().layout);
    assert_eq!((layout, load_layout()), (None, None));
}

/// The appearance chosen reaches the theme, and what the theme says the
/// OS is comes back into `Prefs`.
#[gpui_kit::test]
fn an_appearance_change_syncs_the_theme(cx: &mut TestAppContext) {
    use gpui_kit::component::Theme;
    let (app, _) = console(cx);
    let dark = |cx: &mut TestAppContext| {
        (
            cx.update(|cx| Theme::global(cx).is_dark()),
            app.prefs.read_with(cx, |prefs, _| prefs.get().system_dark),
        )
    };
    for (mode, expected) in [
        (crate::backend::Appearance::Dark, true),
        (crate::backend::Appearance::Light, false),
    ] {
        app.prefs
            .update(cx, |prefs, cx| prefs.set_appearance(mode, cx));
        cx.run_until_parked();
        assert_eq!(dark(cx), (expected, expected), "{mode:?}");
        assert_eq!(
            crate::backend::load_appearance(),
            mode,
            "the appearance never reached the file"
        );
    }
}

/// A drag frame moves the desk and leaves the front still; a focus that
/// brings another program forward moves it once.
#[gpui_kit::test]
fn the_front_follows_focus_and_not_frames(cx: &mut TestAppContext) {
    let (app, key) = console(cx);
    let desk = desk_of(&app, key, cx);
    desk.update(cx, |desk, cx| {
        desk.open("front-test-view", crate::ui::layout::Seat::Any, cx)
    });
    let front = app
        .windows
        .read_with(cx, |windows, _| windows.own(key).unwrap().front.clone());
    let layout = desk.read_with(cx, |desk, _| desk.get().clone());
    assert_eq!(programs(&app, key, cx), ["chat", "front-test-view"]);
    assert_eq!(layout.focused, 1);
    let (desks, _desks) = notifies(&desk, cx);
    let (fronts, _fronts) = notifies(&front, cx);
    let mut frame: Frame = layout.panes[1].frame.expect("a pane on the desk");
    frame.x += 10.;
    desk.update(cx, |desk, cx| desk.set_frame(1, frame, cx));
    assert_eq!(desks.get(), 1, "the frame did not move the desk");
    assert_eq!(fronts.get(), 0, "a drag frame moved the front");
    desk.update(cx, |desk, cx| desk.focus(0, cx));
    assert_eq!(fronts.get(), 1, "the focus moved and the front did not");
    assert_eq!(
        front.read_with(cx, |front, _| front.get().focused),
        Some("chat")
    );
    assert_eq!(active(&app, cx), Some("chat"));
}

/// What opens over a window's desk is heard here: anything opening lets
/// go of the desk's hold; a device approved closes "Add a device…", and
/// its closing forgets what it found.
#[gpui_kit::test]
fn the_windows_follow_what_opens_over_a_desk(cx: &mut TestAppContext) {
    let (app, key) = console(cx);
    let (desk, overlays) = app.windows.read_with(cx, |windows, _| {
        let own = windows.own(key).unwrap();
        (own.desk.clone(), own.overlays.clone())
    });
    let held = |cx: &TestAppContext| desk.read_with(cx, |desk, _| desk.get().held);
    desk.update(cx, |desk, cx| desk.hold(0, cx));
    assert!(held(cx).is_some());
    overlays.update(cx, |it, cx| it.open(Overlay::Spotlight, cx));
    assert_eq!(held(cx), None, "Search opened over a hold");

    overlays.update(cx, |it, cx| it.open(Overlay::Approve, cx));
    app.account.update(cx, |account, cx| {
        let key = vec![7; 32];
        let mut state = account.get().clone();
        state.approve = Some(noded_client::join::fingerprint(&key));
        let found = noded_client::join::Request {
            network: "testkit".into(),
            key,
        };
        account.seed(state, None, Some(found), cx);
    });
    app.account
        .update(cx, |account, cx| account.approve_done(Ok(()), cx));
    cx.run_until_parked();
    assert_eq!(overlays.read_with(cx, |it, _| *it.get()), None);
    let found = app
        .account
        .read_with(cx, |account, _| account.get().approve.clone());
    assert_eq!(found, None, "Approve closed and kept what it found");
    let toast = app.toast.read_with(cx, |toast, _| toast.get().clone());
    assert!(toast.starts_with("Approved."), "{toast:?}");
}

/// A view's ask waits behind what the person has open: with "Add a
/// device…" up, the ask leaves it there (its card is the same frame, Approve
/// in the same spot: a view in a pop-out window could land it under a press
/// meant for the device); the card shows once that closes, and a bare desk
/// shows it at once.
#[gpui_kit::test]
fn a_views_ask_never_replaces_an_open_dialog(cx: &mut TestAppContext) {
    use crate::runtime::consent;
    let (app, key) = console(cx);
    let overlays = app
        .windows
        .read_with(cx, |windows, _| windows.own(key).unwrap().overlays.clone());
    let open = |cx: &TestAppContext| overlays.read_with(cx, |it, _| *it.get());
    let words = consent::Words {
        title: consent::ACCOUNT,
        said: "chat asks to suspend agent #3.".into(),
        id: None,
        shown: Some("#3".into()),
        described: false,
        card: Default::default(),
        removal: None,
    };
    overlays.update(cx, |it, cx| it.open(Overlay::Approve, cx));
    let _told = consent::queue("chat", 0, words.clone()).expect("queued");
    app.windows
        .update(cx, |windows, cx| windows.sync_consent(cx));
    cx.run_until_parked();
    assert_eq!(open(cx), Some(Overlay::Approve), "the ask waits its turn");
    let (asked, _) = consent::front().expect("still waiting");
    overlays.update(cx, |it, cx| it.close(Overlay::Approve, cx));
    cx.run_until_parked();
    assert_eq!(open(cx), Some(Overlay::Consent(asked)), "its turn came");
    assert!(!consent::answer(asked, false));
    cx.run_until_parked();
    // the person's own close refuses it; nothing waits, nothing reopens
    overlays.update(cx, |it, cx| it.close(Overlay::Consent(asked), cx));
    cx.run_until_parked();
    assert_eq!(open(cx), None);
    let _told = consent::queue("chat", 0, words).expect("queued");
    app.windows
        .update(cx, |windows, cx| windows.sync_consent(cx));
    cx.run_until_parked();
    let (asked, _) = consent::front().unwrap();
    assert_eq!(
        open(cx),
        Some(Overlay::Consent(asked)),
        "a bare desk shows it at once"
    );
    consent::answer(asked, false);
    overlays.update(cx, |it, cx| it.close(Overlay::Consent(asked), cx));
    cx.run_until_parked();
}

#[gpui_kit::test]
fn an_ask_from_the_view_settings_shows_opens_on_the_console_and_settings_keeps_its_seat(
    cx: &mut TestAppContext,
) {
    use super::SettingsPage;
    use crate::runtime::consent;
    let (app, key) = console(cx);
    let overlays = app
        .windows
        .read_with(cx, |windows, _| windows.own(key).unwrap().overlays.clone());
    let open = |cx: &TestAppContext| overlays.read_with(cx, |it, _| *it.get());
    let page = SettingsPage::View {
        program: "hosted-view",
        route: Some("agents"),
    };
    app.windows
        .update(cx, |windows, cx| windows.open_settings(Some(page), cx));
    cx.run_until_parked();
    let settings = app.windows.read_with(cx, |windows, _| {
        let at = settings_window(windows).expect("a Settings window");
        windows.settings_over(at).unwrap().clone()
    });
    let shown = |cx: &TestAppContext| settings.read_with(cx, |it, _| *it.get());
    let hosted = settings.read_with(cx, |it, _| it.hosted()).expect("a seat");
    let words = consent::Words {
        title: consent::ACCOUNT,
        said: "hosted-view asks to suspend agent #3.".into(),
        id: None,
        shown: Some("#3".into()),
        described: false,
        card: Default::default(),
        removal: None,
    };
    let _told = consent::queue("hosted-view", hosted.instance, words).expect("queued");
    app.windows
        .update(cx, |windows, cx| windows.sync_consent(cx));
    cx.run_until_parked();
    let (asked, _) = consent::front().expect("waiting");
    assert_eq!(
        (open(cx), shown(cx)),
        (Some(Overlay::Consent(asked)), Some(Overlay::Settings(page))),
        "the card is the console's and Settings stays in its window"
    );
    let seated = |cx: &TestAppContext| {
        app.seats
            .read_with(cx, |seats, _| seats.seat(hosted.instance).is_some())
    };
    assert!(seated(cx), "the asking seat lives while its card shows");
    assert!(!consent::answer(asked, true));
    app.windows
        .update(cx, |windows, cx| windows.sync_consent(cx));
    cx.run_until_parked();
    assert_eq!(
        (open(cx), shown(cx)),
        (None, Some(Overlay::Settings(page))),
        "the answered card stayed"
    );
    let instance = settings.read_with(cx, |it, _| it.hosted().map(|it| it.instance));
    assert_eq!(instance, Some(hosted.instance), "the same seat");
    assert!(seated(cx));
}

/// A card whose request is gone (refused after it was queued, or its view
/// torn down) follows it off: the shell's sync closes it, and nothing is
/// left for Approve to tell.
#[gpui_kit::test]
fn a_card_follows_its_request_off(cx: &mut TestAppContext) {
    use crate::runtime::consent;
    let (app, key) = console(cx);
    let overlays = app
        .windows
        .read_with(cx, |windows, _| windows.own(key).unwrap().overlays.clone());
    let told = consent::queue(
        "chat",
        0,
        consent::Words {
            title: consent::ACCOUNT,
            said: "chat asks to suspend agent #3.".into(),
            id: None,
            shown: Some("#3".into()),
            described: false,
            card: Default::default(),
            removal: None,
        },
    )
    .expect("queued");
    let (asked, _) = consent::front().unwrap();
    app.windows
        .update(cx, |windows, cx| windows.sync_consent(cx));
    cx.run_until_parked();
    assert_eq!(
        overlays.read_with(cx, |it, _| *it.get()),
        Some(Overlay::Consent(asked))
    );
    drop(told);
    app.windows
        .update(cx, |windows, cx| windows.sync_consent(cx));
    cx.run_until_parked();
    assert_eq!(
        overlays.read_with(cx, |it, _| *it.get()),
        None,
        "the card went with its request"
    );
    assert_eq!(consent::front(), None);
}

/// A window's first frame is the self-update's healthy signal: the window
/// asks for it as it opens, and it is sent once that frame comes round.
#[gpui_kit::test]
fn a_windows_first_frame_tells_the_updater_it_rendered(cx: &mut TestAppContext) {
    let before = crate::update::rendered_here();
    let (app, key) = console(cx);
    let handle = app
        .windows
        .read_with(cx, |windows, _| windows.handles()[&key]);
    cx.update_window(handle, |_, window, cx| window.simulate_next_frame(cx))
        .unwrap();
    assert_eq!(crate::update::rendered_here(), before + 1);
}

// ---------- Keep on Top ----------

/// What the test platform was told to keep above (window, on), since the
/// last look.
fn told_above() -> Vec<(gpui_kit::WindowId, bool)> {
    crate::shell::windows::KEPT_ABOVE.with_borrow_mut(std::mem::take)
}

fn on_top(app: &Entities, key: WindowKey, cx: &TestAppContext) -> bool {
    app.windows.read_with(cx, |windows, _| windows.on_top(key))
}

/// ⌘⇧T in a pop-out keeps that window above other apps' windows and no
/// other; pressed again, it lets it back among them.
#[gpui_kit::test]
fn keep_on_top_keeps_the_window_it_was_pressed_in_and_no_other(cx: &mut TestAppContext) {
    let (app, console, view, mut native) = crate::shell::panes_tests::console(cx);
    let (popped, handle, _) =
        crate::shell::layers::tests::pop_out(&app, console, &view, &mut native);
    told_above();
    let mut window = gpui_kit::VisualTestContext::from_window(handle, &native);
    window.simulate_keystrokes("secondary-shift-t");
    window.run_until_parked();
    assert!(on_top(&app, popped, &window), "the pop-out is kept on top");
    assert!(
        !on_top(&app, console, &window),
        "the console stays among the others"
    );
    assert_eq!(told_above(), [(handle.window_id(), true)]);
    window.simulate_keystrokes("secondary-shift-t");
    window.run_until_parked();
    assert!(!on_top(&app, popped, &window));
    assert_eq!(told_above(), [(handle.window_id(), false)]);
}

/// A window kept on top stays so as it is raised, loses and gains the
/// front and has a pane popped out of it and back (the platform is told
/// nothing again); the macOS menu's check follows the window in front; a
/// window that closes is forgotten.
#[gpui_kit::test]
fn keep_on_top_holds_through_raising_and_panes_moving(cx: &mut TestAppContext) {
    use crate::shell::layers::tests::pop_out;
    let (app, console, view, mut native) = crate::shell::panes_tests::console(cx);
    let console_window = app
        .windows
        .read_with(&native, |windows, _| windows.handles()[&console]);
    native.update(|window, _| window.activate_window());
    native.run_until_parked();
    told_above();
    app.windows.update(&mut native, |windows, cx| {
        windows.toggle_on_top(console, cx)
    });
    native.run_until_parked();
    let menu = |native: &VisualTestContext| {
        app.windows
            .read_with(native, |windows, _| windows.menu_on_top())
    };
    assert!(on_top(&app, console, &native));
    assert!(menu(&native), "the menu checks the window in front");
    assert_eq!(told_above(), [(console_window.window_id(), true)]);

    let (popped, handle, _) = pop_out(&app, console, &view, &mut native);
    native.update(|_, cx| {
        handle
            .update(cx, |_, window, _| window.activate_window())
            .unwrap()
    });
    native.run_until_parked();
    assert!(!menu(&native), "the pop-out in front is not on top");
    app.windows
        .update(&mut native, |windows, cx| windows.toggle_on_top(popped, cx));
    native.run_until_parked();
    assert!(menu(&native));

    app.windows
        .update(&mut native, |windows, cx| windows.raise(console, cx));
    native.run_until_parked();
    assert!(on_top(&app, console, &native));
    assert!(menu(&native), "the console in front again");
    app.windows
        .update(&mut native, |windows, cx| windows.pop_in(popped, cx));
    native.run_until_parked();
    assert!(on_top(&app, console, &native), "its pane came back");
    assert!(
        !on_top(&app, popped, &native),
        "the closed window is forgotten"
    );
    assert_eq!(
        told_above(),
        [(handle.window_id(), true)],
        "nothing but the pop-out's own Keep on Top told the platform"
    );
}

/// Search's "Keep on top" acts on the console, where Search draws, and
/// reports ⌘⇧T as Help lists it (AX-114).
#[gpui_kit::test]
fn search_keeps_the_console_on_top(cx: &mut TestAppContext) {
    use crate::shell::entities::Spot;
    use crate::shell::layers::tests::{run_spot, show};
    let (app, console, view, mut native) = crate::shell::panes_tests::console(cx);
    show(&view, Some(Overlay::Spotlight), &mut native);
    told_above();
    run_spot(&view, Spot::KeepOnTop, &mut native);
    native.run_until_parked();
    assert!(on_top(&app, console, &native));
    assert_eq!(told_above().len(), 1);
}

// ---------- a view's float ----------

/// The huddle's float: its view laid out 320 by 200, never under 240 by
/// 150, kept on top.
const FLOAT: view_wire::methods::Float = view_wire::methods::Float {
    width: 320,
    height: 200,
    min_width: 240,
    min_height: 150,
    on_top: true,
};

/// What `program`'s view in the pane with `instance` asks next: `float`
/// (`host.float`, kept on top as `on_top` says), or `None` to unfloat
/// (`host.unfloat`).
fn ask(program: &str, instance: u64, float: Option<bool>) {
    use crate::runtime::{Intent, intent_for_test};
    let intent = match float {
        Some(on_top) => Intent::Float(view_wire::methods::Float { on_top, ..FLOAT }),
        None => Intent::Unfloat,
    };
    intent_for_test(program, instance, intent);
}

/// A console showing `program`'s view, its own minimum 560 (the huddle's),
/// alone on the desk and seated: the app, the console, its root, the
/// window, and the pane's instance.
fn floating_console(
    program: &'static str,
    cx: &mut TestAppContext,
) -> (
    Entities,
    WindowKey,
    gpui_kit::Entity<crate::shell::WindowRoot>,
    VisualTestContext,
    u64,
) {
    use crate::shell::PaneMessage;
    use crate::shell::layers::tests::pane;
    let (app, console, view, mut native) = crate::shell::panes_tests::console(cx);
    crate::runtime::seat_for_test(program, 560);
    pane(&view, PaneMessage::Select(program), &mut native);
    turn(&app, &mut native);
    let instance = native.update(|_, cx| {
        let layout = view.read(cx).layout(cx);
        layout.panes[layout.focused].instance
    });
    (app, console, view, native, instance)
}

/// Every seat turned, what they asked for routed, every window drawn.
fn turn(app: &Entities, native: &mut VisualTestContext) {
    for _ in 0..3 {
        app.seats.update(native, |seats, cx| seats.settle(cx));
        native.run_until_parked();
        let handles: Vec<_> = app.windows.read_with(native, |windows, _| {
            windows.handles().values().copied().collect()
        });
        for handle in handles {
            let _ = native.update(|_, cx| {
                handle.update(cx, |_, window, cx| {
                    window.draw(cx).clear(cx);
                    window.simulate_next_frame(cx);
                })
            });
        }
        native.run_until_parked();
    }
}

/// The pane with `instance`: the window it is in and its seat's entity id.
fn pane_at(app: &Entities, instance: u64, native: &mut VisualTestContext) -> (WindowKey, u64) {
    native.update(|_, cx| {
        let windows = app.windows.read(cx);
        let key = windows
            .by_window()
            .iter()
            .find(|(_, own)| {
                own.desk
                    .read(cx)
                    .get()
                    .panes
                    .iter()
                    .any(|pane| pane.instance == instance)
            })
            .map(|(key, _)| *key)
            .expect("the pane is on a desk");
        let seat = app.seats.read(cx).seat(instance).expect("seated");
        (key, seat.entity_id().as_u64())
    })
}

/// THE HEADLINE: Join floats the huddle. The view's `host.float` takes its
/// pane, seat and all (the call's state lives there), into a window of its
/// own kept above every other app's; its view hears it floats and is laid
/// out at the float's 320 by 200, not at its own 560. The pin (a float
/// while floating) only lets it among the others and back, and the Window
/// menu's Keep on Top reaches the view too. Leave (`host.unfloat`) puts
/// the pane back on the desk, the same seat, the window gone, the view
/// told.
#[gpui_kit::test]
fn a_view_floats_its_pane_on_top_and_unfloat_puts_it_back(cx: &mut TestAppContext) {
    use crate::runtime::{placement_for_test, viewport_for_test};
    use view_wire::methods::Placement;
    const PROGRAM: &str = "float-view";
    let (app, console, _, mut native, instance) = floating_console(PROGRAM, cx);
    let (_, seat) = pane_at(&app, instance, &mut native);
    assert_eq!(placement_for_test(PROGRAM), Placement::default());
    told_above();

    ask(PROGRAM, instance, Some(true));
    turn(&app, &mut native);
    let (floated, carried) = pane_at(&app, instance, &mut native);
    assert_ne!(floated, console, "the pane is in a window of its own");
    assert_eq!(
        carried, seat,
        "the same seat: the view's state went with it"
    );
    assert!(programs(&app, console, &native).is_empty());
    let handle = app
        .windows
        .read_with(&native, |windows, _| windows.handles()[&floated]);
    assert!(on_top(&app, floated, &native), "kept on top");
    assert_eq!(told_above(), [(handle.window_id(), true)]);
    assert_eq!(
        placement_for_test(PROGRAM),
        Placement {
            floating: true,
            on_top: true
        }
    );
    assert_eq!(
        viewport_for_test(PROGRAM),
        Some((320., 200.)),
        "the float's size, not 560"
    );

    // the pin: floating already, Keep on Top alone follows
    ask(PROGRAM, instance, Some(false));
    turn(&app, &mut native);
    assert_eq!(pane_at(&app, instance, &mut native).0, floated);
    assert!(!on_top(&app, floated, &native));
    assert_eq!(told_above(), [(handle.window_id(), false)]);
    assert_eq!(
        placement_for_test(PROGRAM),
        Placement {
            floating: true,
            on_top: false
        },
        "the pin follows"
    );
    // the Window menu's Keep on Top (⌘⇧T) reaches the view too
    app.windows.update(&mut native, |windows, cx| {
        windows.toggle_on_top(floated, cx)
    });
    turn(&app, &mut native);
    assert!(placement_for_test(PROGRAM).on_top, "the menu's toggle");

    ask(PROGRAM, instance, None);
    turn(&app, &mut native);
    let (back, carried) = pane_at(&app, instance, &mut native);
    assert_eq!(back, console, "back on the desk");
    assert_eq!(carried, seat, "the same seat");
    assert_eq!(app.windows.read_with(&native, |w, _| w.handles().len()), 1);
    assert_eq!(
        app.windows.read_with(&native, |w, _| w.float_min(floated)),
        None,
        "the float is forgotten"
    );
    assert_eq!(placement_for_test(PROGRAM), Placement::default());
    // a second unfloat does nothing
    ask(PROGRAM, instance, None);
    turn(&app, &mut native);
    assert_eq!(pane_at(&app, instance, &mut native).0, console);
}

/// A view asks any size: its float fits the display it opens on, the
/// view laid out no larger, its minimum no larger than that.
#[gpui_kit::test]
fn a_float_fits_its_display(cx: &mut TestAppContext) {
    use crate::runtime::{Intent, intent_for_test, viewport_for_test};
    const PROGRAM: &str = "float-huge-view";
    let (app, console, _, mut native, instance) = floating_console(PROGRAM, cx);
    let huge = view_wire::methods::Float {
        width: 100_000,
        height: 100_000,
        min_width: 90_000,
        min_height: 90_000,
        on_top: false,
    };
    intent_for_test(PROGRAM, instance, Intent::Float(huge));
    turn(&app, &mut native);
    let (floated, _) = pane_at(&app, instance, &mut native);
    assert_ne!(floated, console, "it floats");
    let handle = app
        .windows
        .read_with(&native, |windows, _| windows.handles()[&floated]);
    let (bounds, display) = native.update(|_, cx| {
        handle
            .update(cx, |_, window, cx| {
                let display = window.display(cx).expect("a display").visible_bounds();
                (window.bounds(), display)
            })
            .unwrap()
    });
    assert!(
        bounds.size.width <= display.size.width && bounds.size.height <= display.size.height,
        "{bounds:?} past {display:?}"
    );
    let (width, height) = viewport_for_test(PROGRAM).expect("laid out");
    assert!(width <= f32::from(display.size.width) && height <= f32::from(display.size.height));
    let min = app
        .windows
        .read_with(&native, |windows, _| windows.float_min(floated))
        .expect("floating");
    assert!(min <= f32::from(display.size.width));
}

/// The float's own close button does not end what is in it: the pane
/// goes back on the desk as the window closes. The next float opens where
/// that one was left.
#[gpui_kit::test]
fn closing_a_float_puts_its_pane_back_and_the_next_opens_there(cx: &mut TestAppContext) {
    const PROGRAM: &str = "float-close-view";
    let (app, console, _, mut native, instance) = floating_console(PROGRAM, cx);
    ask(PROGRAM, instance, Some(true));
    turn(&app, &mut native);
    let (floated, _) = pane_at(&app, instance, &mut native);
    let handle = app
        .windows
        .read_with(&native, |windows, _| windows.handles()[&floated]);
    let mut window = VisualTestContext::from_window(handle, &native);
    let moved = window.update(|window, _| {
        window.resize(size(px(400.), px(282.)));
        window.bounds()
    });
    window.run_until_parked();
    assert!(window.simulate_close(), "the window closes");
    turn(&app, &mut native);
    assert_eq!(pane_at(&app, instance, &mut native).0, console, "back");
    // the platform closes it (the test platform only asks)
    window.update(|window, _| window.remove_window());
    turn(&app, &mut native);
    assert_eq!(app.windows.read_with(&native, |w, _| w.handles().len()), 1);

    ask(PROGRAM, instance, Some(true));
    turn(&app, &mut native);
    let (again, _) = pane_at(&app, instance, &mut native);
    let handle = app
        .windows
        .read_with(&native, |windows, _| windows.handles()[&again]);
    let bounds = native.update(|_, cx| handle.update(cx, |_, window, _| window.bounds()).unwrap());
    assert_eq!(bounds, moved, "where the last one was left");
}

/// A pop-out's close closes it, its pane with it: only a float's pane
/// goes back.
#[gpui_kit::test]
fn a_popouts_close_takes_its_pane(cx: &mut TestAppContext) {
    let (app, console, view, mut native) = crate::shell::panes_tests::console(cx);
    let before = programs(&app, console, &native).len();
    let (popped, handle, _) =
        crate::shell::layers::tests::pop_out(&app, console, &view, &mut native);
    let mut window = VisualTestContext::from_window(handle, &native);
    assert!(window.simulate_close());
    native.run_until_parked();
    assert_eq!(programs(&app, console, &native).len(), before - 1);
    assert_eq!(programs(&app, popped, &native).len(), 1, "still its own");
}

/// A view popped out by hand floats from its pop-out: the pane moves to
/// the float, and the pop-out, its one pane gone, goes with it.
#[gpui_kit::test]
fn a_float_from_a_popout_leaves_no_empty_window(cx: &mut TestAppContext) {
    const PROGRAM: &str = "float-popout-view";
    let (app, console, view, mut native, instance) = floating_console(PROGRAM, cx);
    let (popped, _, _) = crate::shell::layers::tests::pop_out(&app, console, &view, &mut native);
    turn(&app, &mut native);
    assert_eq!(pane_at(&app, instance, &mut native).0, popped);
    ask(PROGRAM, instance, Some(true));
    turn(&app, &mut native);
    let (floated, _) = pane_at(&app, instance, &mut native);
    assert!(floated != popped && floated != console);
    let keys: Vec<WindowKey> = app.windows.read_with(&native, |windows, _| {
        windows.handles().keys().copied().collect()
    });
    assert_eq!(keys, [console, floated], "the emptied pop-out went");
}

/// The node a banner's switch reaches, and the one in hand before it.
const HERE: &str = "http://127.0.0.1:1";
const THERE: &str = "http://127.0.0.1:2";

/// `THERE` as a test node of `network`'s: its status, and its chain.
fn there(network: &str) -> (crate::backend::NodeStatus, String) {
    let status = crate::backend::NodeStatus {
        network: network.into(),
        ..super::tests::status(1)
    };
    let chain = crate::runtime::chain_of(&status);
    (status, chain)
}

fn listed_node(url: &str, network: &str) -> crate::backend::RecentEndpoint {
    crate::backend::RecentEndpoint {
        url: url.into(),
        network: network.into(),
        ..Default::default()
    }
}

/// A row of `program`'s logged in the followed set's log, in memory: its
/// id.
fn logged_there(followed: &crate::runtime::Followed, program: &str) -> u64 {
    use crate::runtime::notify::{Permission, Settings, wall};
    let allowed = Settings {
        banners: true,
        in_front: false,
        views: Default::default(),
        unasked: Some(Permission::Allow),
    };
    let notice = view_wire::methods::Notification {
        title: "ada mentioned you".into(),
        body: "look".into(),
        ..Default::default()
    };
    let center = followed.center();
    let mut center = center.lock();
    center.post(&allowed, program, "There", notice, wall());
    center.logged().expect("a row logged")
}

fn lands_there(app: &Entities, status: crate::backend::NodeStatus, cx: &mut TestAppContext) {
    let chain = crate::runtime::chain_of(&status);
    let answering = super::tests::source(move |_| Ok(status.clone())).0;
    app.session.update(cx, |session, cx| {
        session.connect_through(THERE.into(), answering, cx)
    });
    for _ in 0..500 {
        cx.run_until_parked();
        if app
            .session
            .read_with(cx, |session, _| session.get().chain == chain)
        {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

/// The switch a click started lands on `status` (a node of the test's own
/// in place of the real one): the centre takes the followed set's log up
/// in memory, and `program`'s row `row` opens once the rail lists it and
/// the desk shows, not before, read there.
fn switched_then_opened(
    app: &Entities,
    status: crate::backend::NodeStatus,
    program: &'static str,
    row: u64,
    cx: &mut TestAppContext,
) {
    lands_there(app, status, cx);
    let read = |cx: &mut TestAppContext| {
        app.notifications.read_with(cx, |notifications, _| {
            notifications
                .rows_where(|entry| entry.id == row)
                .first()
                .map(|entry| entry.read)
        })
    };
    assert_eq!(read(cx), Some(false), "the set's log was not taken up");
    assert_ne!(
        active(app, cx),
        Some(program),
        "opened before the rail listed it"
    );
    listed(app, &[program], cx);
    app.screen
        .update(cx, |screen, cx| screen.set(super::Screen::Desk, cx));
    cx.run_until_parked();
    assert_eq!(active(app, cx), Some(program), "the row did not open");
    assert_eq!(read(cx), Some(true));
}

/// A banner of another listed network's: a click switches to the node its
/// set follows, and its row opens there once the network lists its
/// programs and shows its desk.
#[gpui_kit::test]
fn another_networks_notice_switches_then_opens(cx: &mut TestAppContext) {
    const PROGRAM: &str = "switch-test-there";
    let _seat = crate::backend::seat_serial();
    // its connect lands: no other test seats a view meanwhile
    let _alone = crate::runtime::alone_for_test();
    cx.executor().allow_parking();
    let (app, _) = console(cx);
    let (status, chain) = there("switch-there");
    let here = "home#0a0a0a0a";
    app.notifications.read_with(cx, |notifications, _| {
        crate::runtime::take_up(notifications.center(), here)
    });
    app.session.update(cx, |session, cx| {
        let state = SessionState {
            connected: true,
            connected_rpc: HERE.into(),
            network: "home".into(),
            chain: here.into(),
            recent_endpoints: vec![
                listed_node(HERE, "home"),
                listed_node(THERE, "switch-there"),
            ],
            ..SessionState::default()
        };
        session.seed(state, cx)
    });
    let followed = crate::runtime::follow_for_test(THERE, &chain, "", None).expect("its set");
    let row = logged_there(&followed, PROGRAM);
    app.windows.update(cx, |windows, cx| {
        let opened = crate::runtime::notify::Opened::Row { chain, row };
        windows.posted(super::windows::Posted::Banner(opened, None), cx)
    });
    let reaching = app
        .session
        .read_with(cx, |session, _| session.get().reaching.clone());
    assert_eq!(reaching, THERE, "the click did not switch");
    switched_then_opened(&app, status, PROGRAM, row, cx);
}

#[gpui_kit::test]
fn another_networks_link_switches_then_opens_its_route(cx: &mut TestAppContext) {
    const PROGRAM: &str = "switch-test-link";
    let _seat = crate::backend::seat_serial();
    let _alone = crate::runtime::alone_for_test();
    cx.executor().allow_parking();
    let (app, key) = console(cx);
    let (status, chain) = there("switch-link");
    let here = "home#0a0a0a0a";
    app.notifications.read_with(cx, |notifications, _| {
        crate::runtime::take_up(notifications.center(), here)
    });
    app.session.update(cx, |session, cx| {
        let state = SessionState {
            connected: true,
            connected_rpc: HERE.into(),
            network: "home".into(),
            chain: here.into(),
            recent_endpoints: vec![listed_node(HERE, "home"), listed_node(THERE, "switch-link")],
            ..SessionState::default()
        };
        session.seed(state, cx)
    });
    listed(&app, &[PROGRAM], cx);
    let _followed = crate::runtime::follow_for_test(THERE, &chain, "", None).expect("its set");
    let link = ducklink::mint(&chain, PROGRAM, &["room", "42"]).expect("a link");
    app.windows.update(cx, |windows, cx| {
        let opened = crate::runtime::notify::Opened::Link(link);
        windows.posted(super::windows::Posted::Banner(opened, None), cx)
    });
    let reaching = app
        .session
        .read_with(cx, |session, _| session.get().reaching.clone());
    assert_eq!(reaching, THERE, "the click did not switch");
    lands_there(&app, status, cx);
    listed(&app, &[PROGRAM], cx);
    app.screen
        .update(cx, |screen, cx| screen.set(super::Screen::Desk, cx));
    cx.run_until_parked();
    assert_eq!(
        active(&app, cx),
        Some(PROGRAM),
        "the link did not open there"
    );
    assert_eq!(routed(&app, key, PROGRAM, cx).as_deref(), Some("room/42"));
}

/// As [`another_networks_notice_switches_then_opens`], from the Connect
/// screen with no network in hand and no set running yet (a click that
/// started the app): the switch waits until the listed nodes are asked.
#[gpui_kit::test]
fn another_networks_notice_switches_then_opens_cold(cx: &mut TestAppContext) {
    const PROGRAM: &str = "switch-test-cold";
    let _seat = crate::backend::seat_serial();
    // its connect lands: no other test seats a view meanwhile
    let _alone = crate::runtime::alone_for_test();
    cx.executor().allow_parking();
    let (app, _) = console(cx);
    let follower = cx.new(|cx| crate::shell::follow::Follower::new(&app.session, &app.account, cx));
    app.windows
        .update(cx, |windows, cx| windows.notified_by(follower, cx));
    let (status, chain) = there("switch-cold");
    app.screen
        .update(cx, |screen, cx| screen.set(super::Screen::Connect, cx));
    app.session.update(cx, |session, cx| {
        let state = SessionState {
            recent_endpoints: vec![listed_node(THERE, "switch-cold")],
            ..SessionState::default()
        };
        session.seed(state, cx)
    });
    let opened = crate::runtime::notify::Opened::Row {
        chain: chain.clone(),
        row: 1,
    };
    let posted = super::windows::Posted::Banner(opened, None);
    app.windows
        .update(cx, |windows, cx| windows.posted(posted, cx));
    let state = app
        .session
        .read_with(cx, |session, _| session.get().clone());
    assert!(
        state.reaching.is_empty(),
        "switched before its set was found"
    );
    assert!(state.error.is_empty() && !state.connecting);
    // its set starts as the follower asks the listed node (here, the test's
    // own: the real node refuses)
    let followed = crate::runtime::follow_for_test(THERE, &chain, "", None).expect("its set");
    let row = logged_there(&followed, PROGRAM);
    assert_eq!(row, 1);
    for _ in 0..500 {
        cx.run_until_parked();
        let reaching = app
            .session
            .read_with(cx, |session, _| session.get().reaching.clone());
        if !reaching.is_empty() {
            assert_eq!(reaching, THERE);
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    switched_then_opened(&app, status, PROGRAM, row, cx);
}

/// A switch to a chain another listed network's set follows: the centre
/// takes that set's log up in memory, a row it logged there and all, and
/// the set holds none from then on (its run left: a late write of it is
/// refused, `take_up_trades_logs_and_refuses_the_left_sets_post`). Here,
/// not beside the session's own tests: a connect that lands hands the
/// process's runtime its node.
#[gpui_kit::test]
fn a_switch_takes_the_followed_chains_log_in_memory(cx: &mut TestAppContext) {
    let _seat = crate::backend::seat_serial();
    // its connect lands: no other test seats a view meanwhile
    let _alone = crate::runtime::alone_for_test();
    cx.executor().allow_parking();
    let app = cx.update(entities);
    let center = app
        .notifications
        .read_with(cx, |notifications, _| notifications.center().clone());
    let (status, chain) = there("switch-takes");
    let followed = crate::runtime::follow_for_test(THERE, &chain, "", None).expect("its set");
    let row = logged_there(&followed, "chat");
    let answering = super::tests::source(move |_| Ok(status.clone())).0;
    app.session.update(cx, |session, cx| {
        session.connect_through(THERE.into(), answering, cx)
    });
    for _ in 0..500 {
        cx.run_until_parked();
        if app
            .session
            .read_with(cx, |session, _| session.get().chain == chain)
        {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(center.lock().network(), chain);
    assert!(
        center.lock().entries().any(|entry| entry.id == row),
        "the set's row did not come with its log"
    );
    assert_eq!(
        followed.center().lock().network(),
        "",
        "the set kept its log"
    );
}

#[gpui_kit::test]
#[ignore = "needs a unix socket, which the pods sandbox refuses: integration.toml runs it"]
fn a_link_a_later_launch_hands_over_reaches_its_pane_whole(cx: &mut TestAppContext) {
    const PROGRAM: &str = "handed-over-link";
    let (app, console) = console(cx);
    app.session.update(cx, |session, cx| {
        let state = SessionState {
            connected: true,
            ..SessionState::default()
        };
        session.seed(state, cx)
    });
    listed(&app, &[PROGRAM], cx);
    app.screen
        .update(cx, |screen, cx| screen.set(super::Screen::Desk, cx));
    let desk = desk_of(&app, console, cx);
    let (dir, sockets) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let first = crate::profile::Launch::default();
    let crate::profile::Claim::Held(profile) =
        crate::profile::claim_at(dir.path(), sockets.path(), &first).unwrap()
    else {
        panic!("the first launch holds the profile");
    };
    let (handed, launches) = std::sync::mpsc::channel();
    profile.serve(move |launch| handed.send(launch).is_ok());
    let token = "launcher-7_TIME4242";
    let later = crate::profile::Launch {
        args: vec![format!("duck://{PROGRAM}/channel-7/thread/42")],
        activation: Some(token.into()),
        notice: None,
    };
    let claim = crate::profile::claim_at(dir.path(), sockets.path(), &later).unwrap();
    assert!(matches!(claim, crate::profile::Claim::HandedOver));
    let launch = launches.recv().unwrap();
    assert_eq!(launch, later);
    app.windows
        .update(cx, |windows, cx| windows.launched(launch, cx));
    cx.run_until_parked();
    let activated = crate::shell::windows::ACTIVATED.with_borrow(|told| told.clone());
    assert_eq!(
        activated.last().map(|(_, told)| told.as_deref()),
        Some(Some(token))
    );
    let layout = desk.read_with(cx, |desk, _| desk.get().clone());
    let pane = &layout.panes[layout.focused];
    assert_eq!(pane.program, PROGRAM);
    assert_eq!(
        crate::runtime::take_route(crate::runtime::in_hand(), PROGRAM, pane.instance).as_deref(),
        Some("channel-7/thread/42")
    );
}

#[gpui_kit::test]
fn a_launch_that_becomes_the_app_opens_its_own_link_once_the_desk_is_up(cx: &mut TestAppContext) {
    const PROGRAM: &str = "own-launch-link";
    let (app, console) = console(cx);
    let desk = desk_of(&app, console, cx);
    app.screen
        .update(cx, |screen, cx| screen.set(super::Screen::Connect, cx));
    let args = vec![
        "--flag".to_string(),
        format!("duck://{PROGRAM}/channel-7/thread/42"),
    ];
    app.windows
        .update(cx, |windows, cx| windows.hold_links(args, cx));
    cx.run_until_parked();
    let shows = |cx: &TestAppContext| {
        let layout = desk.read_with(cx, |desk, _| desk.get().clone());
        layout.panes.iter().any(|pane| pane.program == PROGRAM)
    };
    assert!(!shows(cx), "opened before the network was in hand");
    app.session.update(cx, |session, cx| {
        let state = SessionState {
            connected: true,
            ..SessionState::default()
        };
        session.seed(state, cx)
    });
    listed(&app, &[PROGRAM], cx);
    app.screen
        .update(cx, |screen, cx| screen.set(super::Screen::Desk, cx));
    cx.run_until_parked();
    let layout = desk.read_with(cx, |desk, _| desk.get().clone());
    let pane = &layout.panes[layout.focused];
    assert_eq!(pane.program, PROGRAM, "the launch's own link did not open");
    assert_eq!(
        crate::runtime::take_route(crate::runtime::in_hand(), PROGRAM, pane.instance).as_deref(),
        Some("channel-7/thread/42")
    );
}

#[gpui_kit::test]
fn a_first_launch_ends_its_startup_as_its_console_maps(cx: &mut TestAppContext) {
    let app = cx.update(|cx| {
        gpui_kit::init(cx);
        let app = entities(cx);
        Windows::forget_closed(&app.windows, cx);
        app
    });
    let at = Bounds::new(point(px(0.), px(0.)), size(px(1280.), px(800.)));
    let token = "first-1_TIME5";
    app.windows.update(cx, |windows, cx| {
        windows.open(WindowKind::Console, Some(at), None, cx);
        let launch = crate::profile::Launch {
            args: Vec::new(),
            activation: Some(token.into()),
            notice: None,
        };
        windows.started(launch, cx);
    });
    cx.run_until_parked();
    let activated = crate::shell::windows::ACTIVATED.with_borrow(|told| told.clone());
    assert_eq!(
        activated
            .iter()
            .map(|(_, told)| told.as_deref())
            .collect::<Vec<_>>(),
        [Some(token)],
        "the console did not end its launch's startup, once"
    );
}

#[gpui_kit::test]
#[ignore = "starts Chromium, whose unix socket the pods sandbox refuses: integration.toml runs it"]
fn an_artifact_opens_in_its_window_beside_the_conversation_and_a_second_takes_its_place(
    cx: &mut TestAppContext,
) {
    let (app, key) = console(cx);
    let first = "duck://testkit-0a1b2c3d/files/shared/design/system.html";
    let second = "duck://testkit-0a1b2c3d/files/shared/design/chat.html";
    let desk = |cx: &mut TestAppContext| {
        desk_of(&app, key, cx).read_with(cx, |desk, _| {
            let layout = desk.get();
            let panes: Vec<(&str, Option<String>)> = layout
                .panes
                .iter()
                .map(|pane| (pane.program, pane.showing.clone()))
                .collect();
            (panes, layout.focused)
        })
    };
    let artifact = crate::ui::layout::ARTIFACT;
    let beside = Some(desk_of(&app, key, cx));
    app.windows
        .update(cx, |windows, cx| windows.open_artifact(beside, first, cx));
    cx.run_until_parked();
    let opened = vec![("chat", None), (artifact, Some(first.to_owned()))];
    assert_eq!(desk(cx), (opened, 1));
    desk_of(&app, key, cx).update(cx, |desk, cx| desk.focus(0, cx));
    app.windows
        .update(cx, |windows, cx| windows.open_artifact(None, second, cx));
    cx.run_until_parked();
    let replaced = vec![("chat", None), (artifact, Some(second.to_owned()))];
    assert_eq!(desk(cx), (replaced, 1));
}

#[gpui_kit::test]
#[ignore = "starts Chromium, whose unix socket the pods sandbox refuses: integration.toml runs it"]
fn an_artifact_window_pops_out_and_back_in_with_its_page(cx: &mut TestAppContext) {
    let (app, console) = console(cx);
    let artifact = crate::ui::layout::ARTIFACT;
    let link = "duck://testkit-0a1b2c3d/files/shared/design/system.html";
    let beside = Some(desk_of(&app, console, cx));
    app.windows
        .update(cx, |windows, cx| windows.open_artifact(beside, link, cx));
    cx.run_until_parked();
    app.windows.update(cx, |windows, cx| {
        windows.pop_out(console, 1, None, None, cx)
    });
    cx.run_until_parked();
    assert_eq!(programs(&app, console, cx), ["chat"]);
    let popped_key = popped(&app, console, cx);
    let popped_panes = desk_of(&app, popped_key, cx).read_with(cx, |desk, _| {
        let panes = &desk.get().panes;
        let shown: Vec<(&str, Option<String>)> = panes
            .iter()
            .map(|pane| (pane.program, pane.showing.clone()))
            .collect();
        shown
    });
    assert_eq!(popped_panes, [(artifact, Some(link.to_owned()))]);
    app.windows
        .update(cx, |windows, cx| windows.pop_in(popped_key, cx));
    cx.run_until_parked();
    let home = desk_of(&app, console, cx).read_with(cx, |desk, _| {
        let panes = &desk.get().panes;
        let shown: Vec<(&str, Option<String>)> = panes
            .iter()
            .map(|pane| (pane.program, pane.showing.clone()))
            .collect();
        shown
    });
    assert_eq!(home, [("chat", None), (artifact, Some(link.to_owned()))]);
    assert_eq!(window_count(&app, cx), 1);
}

#[gpui_kit::test]
fn headless_puts_each_program_in_a_window_of_its_own_and_closes_the_empty_console(
    cx: &mut TestAppContext,
) {
    let (app, _) = console(cx);
    app.screen
        .update(cx, |screen, cx| screen.set(super::Screen::Desk, cx));
    cx.run_until_parked();
    app.prefs.update(cx, |prefs, cx| {
        prefs.set_layout(crate::backend::Layout::Headless, cx)
    });
    cx.run_until_parked();
    let console_left = app.windows.read_with(cx, |windows, _| windows.console());
    assert_eq!(console_left, None, "the emptied console stayed open");
    assert_eq!(
        window_count(&app, cx),
        1,
        "chat left for a window of its own"
    );
    let pick = |program, cx: &mut TestAppContext| {
        app.windows.update(cx, |windows, cx| {
            windows.select_view(program, &windows.home().clone(), cx)
        });
        cx.run_until_parked();
    };
    pick("files", cx);
    assert_eq!(window_count(&app, cx), 2);
    pick("files", cx);
    assert_eq!(
        window_count(&app, cx),
        2,
        "a program that has a window comes forward, not a second"
    );
    assert_eq!(active(&app, cx), Some("files"));
    app.windows.update(cx, |windows, cx| {
        windows.open_another("files", &windows.home().clone(), None, cx)
    });
    cx.run_until_parked();
    assert_eq!(window_count(&app, cx), 3, "⌘↵ opened no second files");
    app.windows.update(cx, |windows, cx| windows.help_asked(cx));
    cx.run_until_parked();
    assert_eq!(window_count(&app, cx), 4, "Help found no window");
    app.prefs.update(cx, |prefs, cx| {
        prefs.set_layout(crate::backend::Layout::MenuBar, cx)
    });
    cx.run_until_parked();
    let console_back = app.windows.read_with(cx, |windows, _| windows.console());
    assert!(console_back.is_some(), "leaving headless left no console");
}

#[gpui_kit::test]
fn headless_brings_up_the_key_step_in_a_console_once_the_seat_locks(cx: &mut TestAppContext) {
    let _seat = crate::backend::seat_serial();
    let (app, _) = console(cx);
    app.account.update(cx, |account, cx| {
        let key: std::sync::Arc<dyn noded_client::Signer> =
            std::sync::Arc::new(ducktape_host::contract::testing::FakeKey([0xab; 32]));
        crate::backend::answer_open(account.network(), Ok(Some(key)));
        account.seat_moved(cx)
    });
    app.screen
        .update(cx, |screen, cx| screen.set(super::Screen::Desk, cx));
    cx.run_until_parked();
    app.prefs.update(cx, |prefs, cx| {
        prefs.set_layout(crate::backend::Layout::Headless, cx)
    });
    cx.run_until_parked();
    let emptied = app.windows.read_with(cx, |windows, _| windows.console());
    assert_eq!(emptied, None);
    app.account.update(cx, |account, cx| account.lock(cx));
    cx.run_until_parked();
    let console = app.windows.read_with(cx, |windows, _| windows.console());
    assert!(console.is_some(), "the key step had no window to show in");
}

#[gpui_kit::test]
fn headless_adding_a_network_shows_its_launcher_in_a_console(cx: &mut TestAppContext) {
    let (app, _) = console(cx);
    app.screen
        .update(cx, |screen, cx| screen.set(super::Screen::Desk, cx));
    cx.run_until_parked();
    app.prefs.update(cx, |prefs, cx| {
        prefs.set_layout(crate::backend::Layout::Headless, cx)
    });
    cx.run_until_parked();
    let (emptied, left) = app
        .windows
        .read_with(cx, |windows, _| (windows.console(), windows.home().clone()));
    assert_eq!(emptied, None);
    app.windows.update(cx, |windows, cx| windows.leave(cx));
    cx.run_until_parked();
    let (shown, home) = app.windows.read_with(cx, |windows, _| {
        let shown = (windows.console())
            .and_then(|key| windows.own(key))
            .map(|own| own.net.clone());
        (shown, windows.home().clone())
    });
    assert!(home != left, "the network left is still the one selected");
    assert!(
        shown.as_ref() == Some(&home),
        "no console shows the network added"
    );
    let launcher = home
        .screen
        .read_with(cx, |screen, _| *screen.get() != super::Screen::Desk);
    assert!(launcher, "the console does not show the launcher");
}

#[gpui_kit::test]
fn headless_spotlight_called_over_another_app_hands_it_back_unless_ours_came_forward(
    cx: &mut TestAppContext,
) {
    let (app, _) = console(cx);
    app.screen
        .update(cx, |screen, cx| screen.set(super::Screen::Desk, cx));
    app.prefs.update(cx, |prefs, cx| {
        prefs.set_layout(crate::backend::Layout::Headless, cx)
    });
    cx.run_until_parked();
    let keys = |cx: &TestAppContext| {
        app.windows.read_with(cx, |windows, _| {
            windows.by_window().keys().copied().collect::<Vec<_>>()
        })
    };
    let spotlight = |cx: &mut TestAppContext| {
        let front = app.windows.read_with(cx, |windows, _| windows.front());
        assert_eq!(front, None, "another app is in front");
        let before = keys(cx);
        app.windows.update(cx, |windows, cx| {
            windows.show_spotlight(&windows.home().clone(), cx)
        });
        cx.run_until_parked();
        let key = *keys(cx)
            .iter()
            .find(|key| !before.contains(key))
            .expect("a Spotlight window");
        app.windows
            .read_with(cx, |windows, _| windows.own(key).unwrap().overlays.clone())
    };
    let handed_back = |cx: &TestAppContext| {
        app.windows
            .read_with(cx, |windows, _| windows.handed_back())
    };
    let overlays = spotlight(cx);
    overlays.update(cx, |it, cx| it.close(Overlay::Spotlight, cx));
    cx.run_until_parked();
    assert_eq!(
        handed_back(cx),
        1,
        "closed, it gave the other app its turn back"
    );
    let overlays = spotlight(cx);
    app.windows
        .update(cx, |windows, cx| windows.open_settings(None, cx));
    cx.run_until_parked();
    overlays.update(cx, |it, cx| it.close(Overlay::Spotlight, cx));
    cx.run_until_parked();
    assert_eq!(
        handed_back(cx),
        1,
        "a window of ours came forward and kept the app"
    );
    app.prefs.update(cx, |prefs, cx| {
        prefs.set_layout(crate::backend::Layout::MenuBar, cx)
    });
}

#[gpui_kit::test]
fn headless_spotlight_still_hands_back_after_a_window_of_ours_turned_key_under_it(
    cx: &mut TestAppContext,
) {
    let (app, _) = console(cx);
    app.screen
        .update(cx, |screen, cx| screen.set(super::Screen::Desk, cx));
    app.prefs.update(cx, |prefs, cx| {
        prefs.set_layout(crate::backend::Layout::Headless, cx)
    });
    cx.run_until_parked();
    let keys = |cx: &TestAppContext| {
        app.windows.read_with(cx, |windows, _| {
            windows.by_window().keys().copied().collect::<Vec<_>>()
        })
    };
    let before = keys(cx);
    app.windows
        .update(cx, |windows, cx| windows.open_settings(None, cx));
    cx.run_until_parked();
    let settings = *keys(cx)
        .iter()
        .find(|key| !before.contains(key))
        .expect("a Settings window");
    let before = keys(cx);
    app.windows.update(cx, |windows, cx| {
        windows.show_spotlight(&windows.home().clone(), cx)
    });
    cx.run_until_parked();
    let spotlight = *keys(cx)
        .iter()
        .find(|key| !before.contains(key))
        .expect("a Spotlight window");
    let (overlays, handle) = app.windows.read_with(cx, |windows, _| {
        (
            windows.own(spotlight).unwrap().overlays.clone(),
            windows.handles()[&settings],
        )
    });
    cx.update_window(handle, |_, window, _| window.activate_window())
        .unwrap();
    cx.run_until_parked();
    overlays.update(cx, |it, cx| it.close(Overlay::Spotlight, cx));
    cx.run_until_parked();
    assert_eq!(
        app.windows
            .read_with(cx, |windows, _| windows.handed_back()),
        1,
        "the window that turned key under Spotlight kept the other app from its turn back"
    );
    app.prefs.update(cx, |prefs, cx| {
        prefs.set_layout(crate::backend::Layout::MenuBar, cx)
    });
}

#[gpui_kit::test]
fn headless_spotlight_is_a_window_of_its_own_that_goes_once_closed(cx: &mut TestAppContext) {
    let (app, _) = console(cx);
    app.screen
        .update(cx, |screen, cx| screen.set(super::Screen::Desk, cx));
    app.prefs.update(cx, |prefs, cx| {
        prefs.set_layout(crate::backend::Layout::Headless, cx)
    });
    cx.run_until_parked();
    let keys = |cx: &TestAppContext| {
        app.windows.read_with(cx, |windows, _| {
            windows.by_window().keys().copied().collect::<Vec<_>>()
        })
    };
    let before = keys(cx);
    app.windows.update(cx, |windows, cx| {
        windows.show_spotlight(&windows.home().clone(), cx)
    });
    cx.run_until_parked();
    let spotlight = *keys(cx)
        .iter()
        .find(|key| !before.contains(key))
        .expect("a Spotlight window");
    let overlays = app.windows.read_with(cx, |windows, _| {
        windows.own(spotlight).unwrap().overlays.clone()
    });
    assert_eq!(
        overlays.read_with(cx, |it, _| *it.get()),
        Some(Overlay::Spotlight)
    );
    let (view, handle) = app.windows.read_with(cx, |windows, _| {
        (
            windows.views()[&spotlight].clone(),
            windows.handles()[&spotlight],
        )
    });
    let focused = cx
        .update_window(handle, |_, window, cx| {
            let root = view.upgrade().expect("its root");
            let layer = root.read(cx).overlay_layer.clone().expect("its dialogs");
            layer.read(cx).field_focused(window, cx)
        })
        .unwrap();
    assert!(focused, "the launcher's field was not focused as it opened");
    overlays.update(cx, |it, cx| it.close(Overlay::Spotlight, cx));
    cx.run_until_parked();
    assert_eq!(keys(cx), before, "the closed Spotlight's window stayed");
    app.prefs.update(cx, |prefs, cx| {
        prefs.set_layout(crate::backend::Layout::MenuBar, cx)
    });
}

#[gpui_kit::test]
fn headless_spotlight_lists_a_held_program_once_and_is_as_tall_as_its_rows(
    cx: &mut TestAppContext,
) {
    let (app, _) = console(cx);
    listed(&app, &["chat", "files"], cx);
    app.screen
        .update(cx, |screen, cx| screen.set(super::Screen::Desk, cx));
    app.prefs.update(cx, |prefs, cx| {
        prefs.set_layout(crate::backend::Layout::Headless, cx)
    });
    cx.run_until_parked();
    let keys = |cx: &TestAppContext| {
        app.windows.read_with(cx, |windows, _| {
            windows.by_window().keys().copied().collect::<Vec<_>>()
        })
    };
    let spotlight = |cx: &mut TestAppContext| {
        let before = keys(cx);
        app.windows.update(cx, |windows, cx| {
            windows.show_spotlight(&windows.home().clone(), cx)
        });
        cx.run_until_parked();
        *keys(cx)
            .iter()
            .find(|key| !before.contains(key))
            .expect("a Spotlight window")
    };
    let rows = |key: WindowKey, cx: &mut TestAppContext| {
        let (view, handle) = app.windows.read_with(cx, |windows, _| {
            (windows.views()[&key].clone(), windows.handles()[&key])
        });
        cx.update_window(handle, |_, _, cx| {
            let root = view.upgrade().expect("its root");
            let layer = root.read(cx).overlay_layer.clone().expect("its dialogs");
            layer.read(cx).rows(cx)
        })
        .unwrap()
    };
    let key = spotlight(cx);
    let program = rows(key, cx)
        .iter()
        .find_map(|row| match row.spot {
            super::Spot::Open(program) => Some(program),
            _ => None,
        })
        .expect("a program to open");
    let overlays = app
        .windows
        .read_with(cx, |windows, _| windows.own(key).unwrap().overlays.clone());
    overlays.update(cx, |it, cx| it.close(Overlay::Spotlight, cx));
    cx.run_until_parked();
    app.windows.update(cx, |windows, cx| {
        windows.select_view(program, &windows.home().clone(), cx)
    });
    cx.run_until_parked();

    let key = spotlight(cx);
    let listed = rows(key, cx);
    let opens: Vec<_> = listed
        .iter()
        .filter(|row| row.spot == super::Spot::Open(program))
        .collect();
    assert_eq!(opens.len(), 1, "{program} listed once: {listed:?}");
    assert!(opens[0].held, "{program}'s window is open: {listed:?}");
    assert!(
        listed
            .iter()
            .filter(|row| row.spot != super::Spot::Open(program))
            .all(|row| !row.held),
        "only {program} holds a window: {listed:?}"
    );

    let handle = app
        .windows
        .read_with(cx, |windows, _| windows.handles()[&key]);
    let mut native = VisualTestContext::from_window(handle, cx);
    let fit = |native: &mut VisualTestContext| {
        for _ in 0..3 {
            native.run_until_parked();
            native.update(|window, cx| {
                ducktape_host::render::draw_frame(window, cx);
                window.simulate_next_frame(cx);
            });
        }
        let card = native
            .debug_bounds("spotlight")
            .expect("Spotlight's card")
            .size
            .height;
        let told = crate::shell::windows::BOUNDED.with_borrow(|told| {
            told.iter()
                .rev()
                .find(|(window, _)| *window == handle.window_id())
                .map(|(_, size)| size.height)
        });
        (Some(card), told)
    };
    let (card, tall) = fit(&mut native);
    assert_eq!(tall, card, "the window is asked to be as tall as its card");
    assert!(tall <= Some(px(crate::shell::windows::SPOTLIGHT_SIZE.1)));
    native.simulate_input("appearance");
    let (fewer, shorter) = fit(&mut native);
    assert_eq!(shorter, fewer, "the window follows its card");
    assert!(
        shorter < tall,
        "fewer rows, a shorter window: {shorter:?} of {tall:?}"
    );
    app.prefs.update(cx, |prefs, cx| {
        prefs.set_layout(crate::backend::Layout::MenuBar, cx)
    });
}

#[gpui_kit::test]
fn a_view_section_of_settings_seats_its_view_until_an_app_page_shows(cx: &mut TestAppContext) {
    use super::SettingsPage;
    let (app, _) = console(cx);
    app.screen
        .update(cx, |screen, cx| screen.set(super::Screen::Desk, cx));
    cx.run_until_parked();
    let page = SettingsPage::View {
        program: "hosted-view",
        route: Some("agents"),
    };
    app.windows
        .update(cx, |windows, cx| windows.open_settings(Some(page), cx));
    cx.run_until_parked();
    let hosted = app.windows.read_with(cx, |windows, cx| {
        let overlays = windows.settings_over(settings_window(windows)?)?;
        overlays.read(cx).hosted()
    });
    let hosted = hosted.expect("Settings holds a seat for the view");
    assert_eq!(hosted.program, "hosted-view");
    let seated = |cx: &TestAppContext| {
        app.seats
            .read_with(cx, |seats, _| seats.seat(hosted.instance).is_some())
    };
    assert!(seated(cx), "the seat is placed");
    let about = Some(SettingsPage::About);
    app.windows
        .update(cx, |windows, cx| windows.open_settings(about, cx));
    cx.run_until_parked();
    assert!(!seated(cx), "an app page lets the seat go");
}

/// The window Settings opened in, while one is open.
fn settings_window(windows: &Windows) -> Option<WindowKey> {
    let program = crate::ui::layout::SETTINGS;
    (windows.by_window().iter())
        .find(|(_, own)| own.kind == WindowKind::View { program })
        .map(|(key, _)| *key)
}

/// What the Settings window shows, while one is open.
fn settings_shown(app: &Entities, cx: &TestAppContext) -> Option<Overlay> {
    app.windows.read_with(cx, |windows, cx| {
        *windows
            .settings_over(settings_window(windows)?)?
            .read(cx)
            .get()
    })
}

#[gpui_kit::test]
fn settings_opens_in_a_window_of_its_own_on_every_layouts_desk(cx: &mut TestAppContext) {
    use super::SettingsPage;
    use crate::backend::Layout;
    let (app, key) = console(cx);
    app.screen
        .update(cx, |screen, cx| screen.set(super::Screen::Desk, cx));
    cx.run_until_parked();
    let shown = |cx: &TestAppContext| {
        app.windows.read_with(cx, |windows, cx| {
            let console = *windows.own(key)?.overlays.read(cx).get();
            let settings =
                settings_window(windows).and_then(|at| *windows.settings_over(at)?.read(cx).get());
            Some((console, settings))
        })
    };
    let updates = Some(Overlay::Settings(SettingsPage::Updates));
    for (layout, named) in [(Layout::MenuBar, "menu bar"), (Layout::Sidebar, "sidebar")] {
        app.prefs
            .update(cx, |prefs, cx| prefs.set_layout(layout, cx));
        cx.run_until_parked();
        app.windows.update(cx, |windows, cx| {
            windows.open_settings(Some(SettingsPage::Updates), cx)
        });
        cx.run_until_parked();
        assert_eq!(
            shown(cx),
            Some((None, updates)),
            "{named}: Settings did not open in a window of its own"
        );
        let overlays = app.windows.read_with(cx, |windows, _| {
            let at = settings_window(windows).expect("a Settings window");
            windows.settings_entities(at).unwrap().overlays.clone()
        });
        overlays.update(cx, |it, cx| {
            it.close(Overlay::Settings(SettingsPage::Updates), cx)
        });
        cx.run_until_parked();
        assert_eq!(
            app.windows
                .read_with(cx, |windows, _| settings_window(windows)),
            None,
            "{named}: a closed Settings' window stayed"
        );
    }
    app.prefs
        .update(cx, |prefs, cx| prefs.set_layout(Layout::MenuBar, cx));
}

#[gpui_kit::test]
fn headless_opens_a_views_link_pane_in_a_window_of_its_own(cx: &mut TestAppContext) {
    const PROGRAM: &str = "headless-pane-view";
    let (app, _) = console(cx);
    listed(&app, &[PROGRAM], cx);
    app.screen
        .update(cx, |screen, cx| screen.set(super::Screen::Desk, cx));
    app.prefs.update(cx, |prefs, cx| {
        prefs.set_layout(crate::backend::Layout::Headless, cx)
    });
    cx.run_until_parked();
    let link = format!("duck://{PROGRAM}/room/7");
    let windows_of = |cx: &TestAppContext| -> Vec<Vec<u64>> {
        app.windows.read_with(cx, |windows, cx| {
            (windows.by_window().values())
                .filter(|own| own.kind == WindowKind::View { program: PROGRAM })
                .map(|own| {
                    let panes = &own.desk.read(cx).get().panes;
                    panes.iter().map(|pane| pane.instance).collect()
                })
                .collect()
        })
    };
    app.windows
        .update(cx, |windows, cx| windows.open_link(&link, None, cx));
    cx.run_until_parked();
    let first = windows_of(cx);
    let [panes] = first.as_slice() else {
        panic!("one window for the view: {first:?}");
    };
    let asking = panes[0];
    for in_front in [true, false] {
        app.windows.update(cx, |windows, cx| {
            windows.open_link_pane(&link, Some((PROGRAM, asking)), in_front, cx)
        });
        cx.run_until_parked();
    }
    let opened = windows_of(cx);
    assert_eq!(
        opened.len(),
        3,
        "each new pane did not open a window of its own: {opened:?}"
    );
    assert!(
        opened.iter().all(|panes| panes.len() == 1),
        "a new pane joined the asking window: {opened:?}"
    );
    app.prefs.update(cx, |prefs, cx| {
        prefs.set_layout(crate::backend::Layout::MenuBar, cx)
    });
}

#[gpui_kit::test]
fn headless_opens_each_dialog_in_a_window_of_its_own_and_never_the_console(
    cx: &mut TestAppContext,
) {
    use super::{Popover, SettingsPage};
    let _seat = crate::backend::seat_serial();
    let (app, _) = console(cx);
    app.account.update(cx, |account, cx| {
        let key: std::sync::Arc<dyn noded_client::Signer> =
            std::sync::Arc::new(ducktape_host::contract::testing::FakeKey([0xab; 32]));
        crate::backend::answer_open(account.network(), Ok(Some(key)));
        account.seat_moved(cx)
    });
    app.screen
        .update(cx, |screen, cx| screen.set(super::Screen::Desk, cx));
    app.prefs.update(cx, |prefs, cx| {
        prefs.set_layout(crate::backend::Layout::Headless, cx)
    });
    cx.run_until_parked();
    let dialogs = |cx: &TestAppContext| {
        app.windows.read_with(cx, |windows, cx| {
            let mut open: Vec<(WindowKey, Option<Overlay>)> = windows
                .by_window()
                .iter()
                .filter(|(_, own)| matches!(own.kind, WindowKind::Dialog(_)))
                .map(|(key, own)| (*key, *own.overlays.read(cx).get()))
                .collect();
            open.sort_by_key(|(_, overlay)| format!("{overlay:?}"));
            open
        })
    };
    let shown = |cx: &TestAppContext| -> Vec<Option<Overlay>> {
        dialogs(cx)
            .into_iter()
            .map(|(_, overlay)| overlay)
            .collect()
    };
    let console_left =
        |cx: &TestAppContext| app.windows.read_with(cx, |windows, _| windows.console());
    let settings = |cx: &TestAppContext| -> Vec<(WindowKey, Option<Overlay>)> {
        app.windows.read_with(cx, |windows, cx| {
            windows
                .by_window()
                .iter()
                .filter(|(_, own)| {
                    let panes = &own.desk.read(cx).get().panes;
                    let alone = panes.len() == 1 && panes[0].program == crate::ui::layout::SETTINGS;
                    let program = crate::ui::layout::SETTINGS;
                    alone && own.kind == WindowKind::View { program }
                })
                .map(|(key, _)| {
                    let own = windows.settings_entities(*key).unwrap();
                    (*key, *own.overlays.read(cx).get())
                })
                .collect()
        })
    };
    app.windows.update(cx, |windows, cx| {
        windows.open_settings(Some(SettingsPage::Updates), cx);
        windows.show_account(cx);
        windows.show_notifications(cx);
    });
    cx.run_until_parked();
    assert_eq!(console_left(cx), None, "a dialog brought the console back");
    assert_eq!(
        shown(cx),
        [
            Some(Overlay::Menu(Popover::Account)),
            Some(Overlay::Menu(Popover::Notifications)),
        ]
    );
    let opened = settings(cx);
    assert_eq!(
        opened.iter().map(|(_, page)| *page).collect::<Vec<_>>(),
        [Some(Overlay::Settings(SettingsPage::Updates))],
        "Settings did not open as a window of its own"
    );
    let window = opened[0].0;
    assert!(
        app.windows
            .read_with(cx, |windows, _| windows.cycled().contains(&window)),
        "the window cycle skips Settings"
    );
    let bell = dialogs(cx)[1].0;
    let bell_overlays = app
        .windows
        .read_with(cx, |windows, _| windows.own(bell).unwrap().overlays.clone());
    bell_overlays.update(cx, |it, cx| {
        it.open(Overlay::Settings(SettingsPage::Notifications), cx)
    });
    cx.run_until_parked();
    assert_eq!(
        shown(cx),
        [Some(Overlay::Menu(Popover::Account))],
        "the bell's window stayed as Settings opened from it"
    );
    assert_eq!(
        settings(cx),
        [(window, Some(Overlay::Settings(SettingsPage::Notifications)))],
        "Settings opened from the bell's window did not move to the Settings window"
    );
    let settings_overlays = app.windows.read_with(cx, |windows, _| {
        windows.settings_entities(window).unwrap().overlays.clone()
    });
    settings_overlays.update(cx, |it, cx| {
        it.close(Overlay::Settings(SettingsPage::Notifications), cx)
    });
    cx.run_until_parked();
    assert!(settings(cx).is_empty(), "a closed Settings' window stayed");
    app.windows
        .update(cx, |windows, cx| windows.open_settings(None, cx));
    cx.run_until_parked();
    assert_eq!(
        settings(cx)
            .iter()
            .map(|(_, page)| *page)
            .collect::<Vec<_>>(),
        [Some(Overlay::Settings(SettingsPage::Notifications))],
        "Settings forgot the page it was left on"
    );
    assert_eq!(shown(cx), [Some(Overlay::Menu(Popover::Account))]);
    app.windows
        .update(cx, |windows, cx| windows.show_add_device(cx));
    cx.run_until_parked();
    assert!(shown(cx).contains(&Some(Overlay::Approve)));
    app.account
        .update(cx, |_, cx| cx.emit(super::AccountEvent::Approved));
    cx.run_until_parked();
    assert!(
        !shown(cx).contains(&Some(Overlay::Approve)),
        "the approved device's window stayed"
    );
    assert_eq!(console_left(cx), None, "a dialog brought the console back");
    app.prefs.update(cx, |prefs, cx| {
        prefs.set_layout(crate::backend::Layout::MenuBar, cx)
    });
}

#[gpui_kit::test]
fn headless_moves_what_a_pop_out_header_opens_to_a_dialog_of_its_own(cx: &mut TestAppContext) {
    use super::Popover;
    let (app, _) = console(cx);
    app.screen
        .update(cx, |screen, cx| screen.set(super::Screen::Desk, cx));
    app.prefs.update(cx, |prefs, cx| {
        prefs.set_layout(crate::backend::Layout::Headless, cx)
    });
    cx.run_until_parked();
    app.windows.update(cx, |windows, cx| windows.open_help(cx));
    cx.run_until_parked();
    let help = crate::ui::layout::HELP;
    let overlays = app.windows.read_with(cx, |windows, _| {
        let (_, own) = windows
            .by_window()
            .iter()
            .find(|(_, own)| own.kind == WindowKind::View { program: help })
            .unwrap();
        own.overlays.clone()
    });
    let dialogs = |cx: &TestAppContext| -> Vec<WindowKind> {
        app.windows.read_with(cx, |windows, _| {
            windows
                .by_window()
                .values()
                .map(|own| own.kind)
                .filter(|kind| matches!(kind, WindowKind::Dialog(_)))
                .collect()
        })
    };
    for opened in [Overlay::Approve, Overlay::Network] {
        overlays.update(cx, |it, cx| it.open(opened, cx));
        cx.run_until_parked();
        let left = overlays.read_with(cx, |it, _| *it.get());
        assert_eq!(left, None, "{opened:?} stayed in the pop-out");
        assert!(
            dialogs(cx).contains(&WindowKind::Dialog(opened)),
            "{opened:?} did not open a dialog of its own"
        );
    }
    let menu = Overlay::Menu(Popover::Account);
    overlays.update(cx, |it, cx| it.open(menu, cx));
    cx.run_until_parked();
    let left = overlays.read_with(cx, |it, _| *it.get());
    assert_eq!(left, Some(menu), "the header's own menu left its window");
    app.prefs.update(cx, |prefs, cx| {
        prefs.set_layout(crate::backend::Layout::MenuBar, cx)
    });
}

#[test]
fn the_window_cycle_steps_round_the_open_windows() {
    let next = super::windows::next_window;
    let order = [WindowKey(1), WindowKey(2), WindowKey(3)];
    assert_eq!(next(&order, WindowKey(3), true), Some(WindowKey(1)));
    assert_eq!(next(&order, WindowKey(2), true), Some(WindowKey(3)));
    assert_eq!(next(&order, WindowKey(1), false), Some(WindowKey(3)));
    assert_eq!(next(&order[..1], WindowKey(1), true), None);
    assert_eq!(next(&order, WindowKey(9), true), None);
}

#[gpui_kit::test]
fn an_outside_link_to_an_item_a_pane_shows_brings_that_pane_forward(cx: &mut TestAppContext) {
    const PROGRAM: &str = "item-link";
    let (app, console) = console(cx);
    listed(&app, &[PROGRAM], cx);
    let desk = desk_of(&app, console, cx);
    desk.update(cx, |desk, cx| {
        desk.split(PROGRAM, cx);
        desk.split(PROGRAM, cx);
    });
    let layout = desk.read_with(cx, |desk, _| desk.get().clone());
    let shown: Vec<u64> = (layout.panes.iter())
        .filter(|pane| pane.program == PROGRAM)
        .map(|pane| pane.instance)
        .collect();
    let (general, random) = (shown[0], shown[1]);
    desk.update(cx, |desk, cx| {
        desk.set_item(general, "general".into(), cx);
        desk.set_item(random, "random".into(), cx);
    });
    let at_random = (layout.panes.iter()).position(|pane| pane.instance == random);
    desk.update(cx, |desk, cx| {
        desk.focus(at_random.expect("random's pane"), cx)
    });
    app.windows.update(cx, |windows, cx| {
        windows.open_link(&format!("duck://{PROGRAM}/general"), None, cx)
    });
    let layout = desk.read_with(cx, |desk, _| desk.get().clone());
    assert_eq!(layout.panes[layout.focused].instance, general);
    assert_eq!(
        crate::runtime::take_route(crate::runtime::in_hand(), PROGRAM, general).as_deref(),
        Some("general")
    );
    assert_eq!(
        crate::runtime::take_route(crate::runtime::in_hand(), PROGRAM, random),
        None
    );
}

#[gpui_kit::test]
fn a_link_to_a_place_in_an_item_a_pane_shows_opens_there_once_its_view_names_the_item(
    cx: &mut TestAppContext,
) {
    use ducktape_host::session::SeatsEvent;
    const PROGRAM: &str = "item-place-link";
    let (app, console) = console(cx);
    listed(&app, &[PROGRAM], cx);
    crate::runtime::seat_for_test(PROGRAM, 200);
    let desk = desk_of(&app, console, cx);
    desk.update(cx, |desk, cx| {
        desk.split(PROGRAM, cx);
        desk.split(PROGRAM, cx);
    });
    cx.run_until_parked();
    let layout = desk.read_with(cx, |desk, _| desk.get().clone());
    let shown: Vec<u64> = (layout.panes.iter())
        .filter(|pane| pane.program == PROGRAM)
        .map(|pane| pane.instance)
        .collect();
    let (random, general) = (shown[0], shown[1]);
    desk.update(cx, |desk, cx| {
        desk.set_item(random, "random".into(), cx);
        desk.set_item(general, "general".into(), cx);
    });
    crate::runtime::follow_items_for_test(PROGRAM, random);
    app.windows.update(cx, |windows, cx| {
        windows.open_link(&format!("duck://{PROGRAM}/general/4"), None, cx)
    });
    let asks = crate::runtime::item_asks_for_test(PROGRAM, random);
    let [(ask, route)] = asks.as_slice() else {
        panic!("the link asks one item, not {asks:?}");
    };
    assert_eq!(route, "general/4");
    let routed =
        |instance: u64| crate::runtime::take_route(crate::runtime::in_hand(), PROGRAM, instance);
    assert_eq!((routed(random), routed(general)), (None, None));
    let seats = app.windows.read_with(cx, |windows, _| {
        windows.own(console).expect("its window").net.seats.clone()
    });
    let ask = *ask;
    seats.update(cx, |_, cx| {
        cx.emit(SeatsEvent::Item(random, ask, "general".into()))
    });
    cx.run_until_parked();
    let layout = desk.read_with(cx, |desk, _| desk.get().clone());
    assert_eq!(layout.panes[layout.focused].instance, general);
    assert_eq!(routed(general).as_deref(), Some("general/4"));
    assert_eq!(routed(random), None);
}

#[gpui_kit::test]
fn a_link_to_an_item_raises_no_pane_of_another_network(cx: &mut TestAppContext) {
    const PROGRAM: &str = "item-link-there";
    let (app, console) = console(cx);
    listed(&app, &[PROGRAM], cx);
    let desk = desk_of(&app, console, cx);
    desk.update(cx, |desk, cx| desk.split(PROGRAM, cx));
    let (at, there) = desk.read_with(cx, |desk, _| {
        let layout = desk.get();
        let at = (layout.panes.iter())
            .position(|pane| pane.program == PROGRAM)
            .expect("its pane");
        (at, layout.panes[at].instance)
    });
    desk.update(cx, |desk, cx| desk.set_item(there, "general".into(), cx));
    app.windows.update(cx, |windows, cx| {
        windows.pop_out(console, at, None, None, cx)
    });
    cx.run_until_parked();
    let popped_key = popped(&app, console, cx);
    app.windows.update(cx, |windows, cx| windows.leave(cx));
    cx.run_until_parked();
    let old = app.windows.read_with(cx, |windows, _| {
        (windows.own(popped_key)).map(|own| own.net.network.clone())
    });
    let old = old.expect("the other network's window stays");
    app.windows.update(cx, |windows, cx| {
        windows.open_link(&format!("duck://{PROGRAM}/general"), None, cx)
    });
    cx.run_until_parked();
    assert_eq!(crate::runtime::take_route(&old, PROGRAM, there), None);
}

#[gpui_kit::test]
fn a_new_window_opens_on_the_network_of_the_window_that_asked(cx: &mut TestAppContext) {
    const PROGRAM: &str = "another-there";
    let (app, console) = console(cx);
    listed(&app, &[PROGRAM], cx);
    let desk = desk_of(&app, console, cx);
    desk.update(cx, |desk, cx| desk.split(PROGRAM, cx));
    let at = desk.read_with(cx, |desk, _| {
        (desk.get().panes.iter())
            .position(|pane| pane.program == PROGRAM)
            .expect("its pane")
    });
    app.windows.update(cx, |windows, cx| {
        windows.pop_out(console, at, None, None, cx)
    });
    cx.run_until_parked();
    let there = popped(&app, console, cx);
    app.windows.update(cx, |windows, cx| windows.leave(cx));
    cx.run_until_parked();
    app.prefs.update(cx, |prefs, cx| {
        prefs.set_layout(crate::backend::Layout::Headless, cx)
    });
    cx.run_until_parked();
    let (before, handle) = app.windows.read_with(cx, |windows, _| {
        assert!(windows.headless(), "the layout is headless");
        let before: Vec<WindowKey> = windows.by_window().keys().copied().collect();
        (before, windows.handles()[&there])
    });
    cx.update_window(handle, |_, window, cx| {
        window.dispatch_action(Box::new(crate::shell::keys::NewWindow), cx)
    })
    .expect("the window that asks");
    cx.run_until_parked();
    let (asked, opened, home) = app.windows.read_with(cx, |windows, _| {
        let opened = (windows.by_window().iter())
            .find(|(key, _)| !before.contains(key))
            .map(|(_, own)| own.net.clone());
        let asked = windows.own(there).map(|own| own.net.clone());
        (asked, opened, windows.home().clone())
    });
    let opened = opened.expect("a new window");
    assert!(
        asked.as_ref() == Some(&opened),
        "the new window is not on the network of the window that asked"
    );
    assert!(opened != home, "the new window took the selected network");
}

#[gpui_kit::test]
fn spotlight_opens_on_the_network_of_the_window_that_asked(cx: &mut TestAppContext) {
    const THERE: &str = "spotlight-there";
    const PICKED: &str = "spotlight-picked";
    let (app, console) = console(cx);
    listed(&app, &[THERE, PICKED], cx);
    let desk = desk_of(&app, console, cx);
    desk.update(cx, |desk, cx| desk.split(THERE, cx));
    let at = desk.read_with(cx, |desk, _| {
        (desk.get().panes.iter())
            .position(|pane| pane.program == THERE)
            .expect("its pane")
    });
    app.windows.update(cx, |windows, cx| {
        windows.pop_out(console, at, None, None, cx)
    });
    cx.run_until_parked();
    let there = popped(&app, console, cx);
    app.windows.update(cx, |windows, cx| windows.leave(cx));
    cx.run_until_parked();
    app.prefs.update(cx, |prefs, cx| {
        prefs.set_layout(crate::backend::Layout::Headless, cx)
    });
    cx.run_until_parked();
    app.windows.update(cx, |windows, cx| {
        windows.select_view(PICKED, &windows.home().clone(), cx)
    });
    cx.run_until_parked();
    let (before, handle) = app.windows.read_with(cx, |windows, _| {
        assert!(windows.headless(), "the layout is headless");
        let before: Vec<WindowKey> = windows.by_window().keys().copied().collect();
        (before, windows.handles()[&there])
    });
    cx.update_window(handle, |_, window, cx| {
        window.dispatch_action(Box::new(crate::shell::keys::ToggleSpotlight), cx)
    })
    .expect("the window that asks");
    cx.run_until_parked();
    let (spotlight, asked, home) = app.windows.read_with(cx, |windows, _| {
        let spotlight = (windows.by_window().iter())
            .find(|(key, own)| {
                !before.contains(key) && own.kind == WindowKind::Dialog(Overlay::Spotlight)
            })
            .map(|(key, own)| (*key, own.net.clone()));
        let asked = windows.own(there).map(|own| own.net.clone());
        (spotlight, asked, windows.home().clone())
    });
    let (spotlight, on) = spotlight.expect("a Spotlight window");
    let asked = asked.expect("the window that asked");
    assert!(
        asked != home,
        "the window that asked is on the selected network"
    );
    assert!(
        on == asked,
        "Spotlight is not on the network of the window that asked"
    );
    let (view, handle) = app.windows.read_with(cx, |windows, _| {
        (
            windows.views()[&spotlight].clone(),
            windows.handles()[&spotlight],
        )
    });
    let view = view.upgrade().expect("Spotlight's root");
    let mut native = VisualTestContext::from_window(handle, cx);
    let held = native.update(|_, cx| {
        let layer = view.read(cx).overlay_layer.clone().expect("its dialogs");
        let rows = layer.read(cx).rows(cx);
        let row = (rows.into_iter())
            .find(|row| row.spot == super::Spot::Open(PICKED))
            .expect("the picked program's row");
        row.held
    });
    assert!(
        !held,
        "Spotlight counts another network's window as holding the program"
    );
    crate::shell::layers::tests::run_spot(&view, super::Spot::Open(PICKED), &mut native);
    native.run_until_parked();
    let opened = app.windows.read_with(cx, |windows, cx| {
        (windows.by_window().values())
            .filter(|own| (own.desk.read(cx).get().panes.iter()).any(|pane| pane.program == PICKED))
            .map(|own| own.net.clone())
            .collect::<Vec<_>>()
    });
    assert!(
        opened.contains(&asked),
        "the pick did not open on the network of the window that asked"
    );
    assert!(
        opened.contains(&home),
        "the selected network's window stays"
    );
}

#[gpui_kit::test]
fn a_pane_that_moves_names_no_item_until_its_new_place_is_answered(cx: &mut TestAppContext) {
    const PROGRAM: &str = "item-moves";
    let (app, console) = console(cx);
    listed(&app, &[PROGRAM], cx);
    let desk = desk_of(&app, console, cx);
    desk.update(cx, |desk, cx| desk.split(PROGRAM, cx));
    let pane = desk.read_with(cx, |desk, _| {
        let layout = desk.get();
        (layout.panes.iter())
            .find(|pane| pane.program == PROGRAM)
            .expect("its pane")
            .instance
    });
    let named = |cx: &mut TestAppContext| {
        desk.read_with(cx, |desk, _| {
            let layout = desk.get();
            let shown = (layout.panes.iter())
                .find(|shown| shown.instance == pane)
                .expect("its pane");
            (shown.item.clone(), shown.title.clone())
        })
    };
    desk.update(cx, |desk, cx| {
        desk.set_showing(pane, "general".into(), cx);
        desk.set_item(pane, "general".into(), cx);
        desk.set_title(pane, "#general".into(), cx);
    });
    assert_eq!(named(cx), (Some("general".into()), Some("#general".into())));
    desk.update(cx, |desk, cx| {
        desk.set_title(pane, "#random".into(), cx);
        desk.set_showing(pane, "random".into(), cx);
    });
    assert_eq!(named(cx), (None, Some("#random".into())));
    desk.update(cx, |desk, cx| desk.set_item(pane, "random".into(), cx));
    assert_eq!(named(cx), (Some("random".into()), Some("#random".into())));
    desk.update(cx, |desk, cx| desk.set_showing(pane, "random".into(), cx));
    assert_eq!(named(cx), (Some("random".into()), Some("#random".into())));
}

#[gpui_kit::test]
fn a_title_sent_before_its_showing_in_one_turn_names_the_new_item_not_the_old(
    cx: &mut TestAppContext,
) {
    use ducktape_host::session::SeatsEvent;
    let (app, key) = console(cx);
    let (seats, chain) = app.windows.read_with(cx, |windows, cx| {
        let net = &windows.own(key).expect("its window").net;
        (net.seats.clone(), net.session.read(cx).get().chain.clone())
    });
    let instance = desk_of(&app, key, cx).read_with(cx, |desk, _| desk.get().panes[0].instance);
    let mut heard = crate::runtime::slot::hear_opened(&chain);
    let mut turn = |said: Vec<SeatsEvent>, cx: &mut TestAppContext| {
        seats.update(cx, |_, cx| {
            for event in said {
                cx.emit(event);
            }
            cx.emit(SeatsEvent::Turned(instance));
        });
        cx.run_until_parked();
        std::iter::from_fn(|| heard.try_recv().ok())
            .filter(|opened| u64::from(opened.window) == key.0)
            .map(|opened| (opened.item, opened.title, opened.retitled))
            .collect::<Vec<_>>()
    };
    let place = |title: &str, route: &str| {
        vec![
            SeatsEvent::Title(instance, title.into()),
            SeatsEvent::Showing(instance, route.into()),
        ]
    };
    let told = |item: &str, title: &str, retitled| (item.to_owned(), title.to_owned(), retitled);
    assert_eq!(turn(place("#a", "a"), cx), [told("a", "#a", false)]);
    assert_eq!(
        turn(place("#b", "b"), cx),
        [told("b", "#b", false)],
        "the title names b, never a's row"
    );
    assert_eq!(
        turn(vec![SeatsEvent::Title(instance, "#b2".into())], cx),
        [told("b", "#b2", true)]
    );
}

mod scenarios;

#[gpui_kit::test]
fn a_close_from_the_sidebar_closes_its_item_in_every_window_of_the_network(
    cx: &mut TestAppContext,
) {
    use crate::runtime::{Intent, follow_items_for_test, intent_for_test, item_asks_for_test};
    use ducktape_host::session::SeatsEvent;
    const PROGRAM: &str = "close-everywhere";
    const ROUTE: &str = "room/9/thread/4";
    const ITEM: &str = "room/9";
    let (app, console, _, mut native, _) = floating_console(PROGRAM, cx);
    let roster = crate::runtime::Roster::listing(&[PROGRAM]);
    app.rail
        .update(&mut native, |rail, cx| rail.read_off(roster, cx));
    app.windows.update(&mut native, |windows, cx| {
        windows.open_link_window(&format!("duck://{PROGRAM}/{ROUTE}"), None, cx)
    });
    turn(&app, &mut native);
    let second = popped(&app, console, &native);
    desk_of(&app, second, &native).update(&mut native, |desk, cx| desk.resize(DESK, cx));
    turn(&app, &mut native);
    crate::runtime::seat_for_test(PROGRAM, 560);
    turn(&app, &mut native);
    let (seats, sidebar) = app.windows.read_with(&native, |windows, _| {
        let own = windows.own(console).expect("the console");
        (own.net.seats.clone(), own.sidebar.clone())
    });
    let pane_in = |key: WindowKey, native: &VisualTestContext| {
        let open = app
            .windows
            .read_with(native, |windows, _| windows.own(key).is_some());
        open.then(|| {
            desk_of(&app, key, native).read_with(native, |desk, _| {
                (desk.get().panes.iter())
                    .find(|pane| pane.program == PROGRAM)
                    .map(|pane| (pane.instance, pane.item.clone()))
            })
        })
        .flatten()
    };
    let shown = [console, second].map(|key| pane_in(key, &native).expect("its pane").0);
    for instance in shown {
        follow_items_for_test(PROGRAM, instance);
        intent_for_test(PROGRAM, instance, Intent::Showing(ROUTE.into()));
    }
    turn(&app, &mut native);
    for instance in shown {
        let asks = item_asks_for_test(PROGRAM, instance);
        let [(ask, route)] = asks.as_slice() else {
            panic!("pane {instance} was asked {asks:?}");
        };
        assert_eq!(route, ROUTE);
        intent_for_test(PROGRAM, instance, Intent::Item(*ask, ITEM.into()));
    }
    turn(&app, &mut native);
    let held = [console, second].map(|key| pane_in(key, &native).and_then(|(_, item)| item));
    assert_eq!(
        held,
        [Some(ITEM.into()), Some(ITEM.into())],
        "both panes hold the answered item, not the route"
    );
    native.update(|_, cx| {
        sidebar.update(cx, |slot, cx| slot.seat(Some("sidebar"), cx));
        let slotted = sidebar
            .read(cx)
            .hosted()
            .expect("a seated sidebar")
            .instance;
        let item = view_wire::methods::SlotItem {
            program: PROGRAM.into(),
            item: ITEM.into(),
        };
        seats.update(cx, |_, cx| cx.emit(SeatsEvent::CloseItem(slotted, item)));
    });
    native.run_until_parked();
    assert_eq!(
        pane_in(console, &native),
        None,
        "the console still shows the item"
    );
    assert_eq!(
        pane_in(second, &native),
        None,
        "the second window still shows the item"
    );
}

#[gpui_kit::test]
fn a_link_opens_its_route_while_the_pane_holding_its_program_is_covered(cx: &mut TestAppContext) {
    use crate::runtime::{
        Intent, follow_items_for_test, in_hand, intent_for_test, item_asks_for_test, take_route,
    };
    const CHAT: &str = "covered-chat";
    const PAGES: &str = "front-pages";
    let (app, console, _, mut native, chat) = floating_console(CHAT, cx);
    crate::runtime::seat_for_test(PAGES, 560);
    let roster = crate::runtime::Roster::listing(&[CHAT, PAGES]);
    app.rail
        .update(&mut native, |rail, cx| rail.read_off(roster, cx));
    follow_items_for_test(CHAT, chat);
    intent_for_test(CHAT, chat, Intent::Showing("room/1".into()));
    turn(&app, &mut native);
    let asks = item_asks_for_test(CHAT, chat);
    let [(ask, _)] = asks.as_slice() else {
        panic!("the chat pane was asked {asks:?}");
    };
    intent_for_test(CHAT, chat, Intent::Item(*ask, "room/1".into()));
    turn(&app, &mut native);
    let desk = desk_of(&app, console, &native);
    desk.update(&mut native, |desk, cx| {
        desk.split(PAGES, cx);
        desk.fill(cx);
    });
    turn(&app, &mut native);
    let covered = desk.read_with(&native, |desk, _| {
        let layout = desk.get();
        let at = (layout.panes.iter()).position(|pane| pane.instance == chat);
        at.is_some_and(|at| layout.covered(at, true))
    });
    assert!(covered, "the pages pane fills the desk over the chat pane");
    let handed = |native: &VisualTestContext| -> Vec<String> {
        let layout = desk.read_with(native, |desk, _| desk.get().clone());
        (layout.panes.iter())
            .filter(|pane| pane.program == CHAT)
            .filter_map(|pane| take_route(in_hand(), CHAT, pane.instance))
            .collect()
    };
    let in_sight = [("sidebar", "room/2", false), (PAGES, "room/3", true)];
    for (from, room, asked) in in_sight {
        app.windows.update(&mut native, |windows, cx| {
            windows.open_link(&format!("duck://{CHAT}/{room}"), Some((from, 1)), cx)
        });
        turn(&app, &mut native);
        let asks = item_asks_for_test(CHAT, chat);
        let ask = (asks.iter()).find(|(_, route)| route.as_str() == room);
        assert_eq!(ask.is_some(), asked, "a link from {from} asked {asks:?}");
        if let Some((ask, _)) = ask {
            intent_for_test(CHAT, chat, Intent::Item(*ask, room.into()));
            turn(&app, &mut native);
        }
        assert_eq!(handed(&native), [room], "a link from {from} did not open");
    }
}

#[gpui_kit::test]
fn each_sidebar_row_opens_its_own_pane_and_raises_it_again(cx: &mut TestAppContext) {
    use crate::runtime::{Intent, in_hand, intent_for_test, take_route};
    const CHAT: &str = "row-panes";
    let (app, console, _, mut native, _) = floating_console(CHAT, cx);
    let roster = crate::runtime::Roster::listing(&[CHAT]);
    app.rail
        .update(&mut native, |rail, cx| rail.read_off(roster, cx));
    let sidebar = app.windows.read_with(&native, |windows, _| {
        windows.own(console).expect("the console").sidebar.clone()
    });
    let click = |room: &str, native: &mut VisualTestContext| {
        native.update(|_, cx| {
            sidebar.update(cx, |slot, cx| slot.seat(Some("sidebar"), cx));
            let slotted = sidebar
                .read(cx)
                .hosted()
                .expect("a seated sidebar")
                .instance;
            app.windows.update(cx, |windows, cx| {
                windows.open_link(
                    &format!("duck://{CHAT}/{room}"),
                    Some(("sidebar", slotted)),
                    cx,
                )
            });
        });
        turn(&app, native);
    };
    let desk = desk_of(&app, console, &native);
    let panes = |native: &VisualTestContext| -> Vec<u64> {
        let layout = desk.read_with(native, |desk, _| desk.get().clone());
        (layout.panes.iter())
            .filter(|pane| pane.program == CHAT)
            .map(|pane| pane.instance)
            .collect()
    };
    let before = panes(&native);
    let mut opened = Vec::new();
    for room in ["room/all", "room/qa"] {
        click(room, &mut native);
        let new: Vec<u64> = (panes(&native).into_iter())
            .filter(|instance| !before.contains(instance) && !opened.contains(instance))
            .collect();
        let [instance] = new.as_slice() else {
            panic!("{room} opened {new:?}, not one pane of its own");
        };
        assert_eq!(
            take_route(in_hand(), CHAT, *instance).as_deref(),
            Some(room)
        );
        opened.push(*instance);
    }
    crate::runtime::seat_for_test(CHAT, 560);
    turn(&app, &mut native);
    for (instance, room) in opened.iter().zip(["room/all", "room/qa"]) {
        intent_for_test(CHAT, *instance, Intent::Showing(room.into()));
    }
    turn(&app, &mut native);
    let count = panes(&native).len();
    click("room/all", &mut native);
    assert_eq!(
        panes(&native).len(),
        count,
        "the first row opened a second pane"
    );
    let focused = desk.read_with(&native, |desk, _| {
        let layout = desk.get();
        layout.panes[layout.focused].instance
    });
    assert_eq!(focused, opened[0], "the first row's pane is not in front");
    for _ in 0..2 {
        native.update(|_, cx| {
            sidebar.update(cx, |slot, cx| slot.seat(Some("sidebar"), cx));
            let slotted = sidebar
                .read(cx)
                .hosted()
                .expect("a seated sidebar")
                .instance;
            app.windows.update(cx, |windows, cx| {
                windows.open_link(&format!("duck://{CHAT}"), Some(("sidebar", slotted)), cx)
            });
        });
        turn(&app, &mut native);
    }
    assert_eq!(
        panes(&native).len(),
        count,
        "a Programs row opened a pane of its own"
    );
}

/// A chain opened apart is its copy's: a switch to its node, a link to it and a banner of it go
/// to that copy, and the console stays on the network it shows.
#[gpui_kit::test]
fn a_chain_opened_apart_takes_its_switch_link_and_banner_and_the_console_stays(
    cx: &mut TestAppContext,
) {
    use crate::shell::apart::{Handed, Heard};
    let (app, _) = console(cx);
    let (apart, copies, _dir) = crate::shell::apart::tests::apart(cx);
    app.windows
        .update(cx, |windows, cx| windows.apart_by(apart.clone(), cx));
    let node = crate::backend::RecentEndpoint {
        genesis: Some([3; 32]),
        ..listed_node(THERE, "apart-test")
    };
    let chain = chain_of(&node);
    let here = crate::backend::RecentEndpoint {
        genesis: Some([4; 32]),
        ..listed_node(HERE, "apart-here")
    };
    let in_hand = chain_of(&here);
    app.session.update(cx, |session, cx| {
        let state = SessionState {
            connected: true,
            connected_rpc: HERE.into(),
            chain: in_hand,
            recent_endpoints: vec![here, node],
            ..SessionState::default()
        };
        session.seed(state, cx)
    });
    app.windows
        .update(cx, |windows, cx| windows.open_apart(HERE.into(), cx));
    app.windows
        .update(cx, |windows, cx| windows.open_apart(THERE.into(), cx));
    assert_eq!(
        copies.reached(),
        [(chain.clone(), THERE.into(), None)],
        "the chain in hand opened separately"
    );
    let watching = Heard::Watching {
        chain: chain.clone(),
        node: THERE.into(),
    };
    apart.update(cx, |apart, cx| apart.heard(watching, cx));
    app.windows
        .update(cx, |windows, cx| windows.switch(THERE.into(), cx));
    listed(&app, &["chat"], cx);
    let link = ducklink::mint(&chain, "chat", &["room", "42"]).expect("a link");
    app.windows
        .update(cx, |windows, cx| windows.open_link(&link, None, cx));
    let banner = crate::runtime::notify::Opened::Row {
        chain: chain.clone(),
        row: 1,
    };
    app.windows.update(cx, |windows, cx| {
        windows.posted(super::windows::Posted::Banner(banner, None), cx)
    });
    let state = app
        .session
        .read_with(cx, |session, _| session.get().clone());
    assert!(
        state.reaching.is_empty() && !state.connecting,
        "the console went to a chain opened apart"
    );
    assert_eq!(
        copies.handed(),
        [
            (chain.clone(), Handed::Forward),
            (chain.clone(), Handed::Link(link)),
            (chain, Handed::Row(1))
        ]
    );
}

/// A banner of a chain opened apart, its row or its link, goes whole to that chain's copy, and
/// this copy does not come forward for it.
#[gpui_kit::test]
fn a_banner_of_a_chain_opened_apart_goes_whole_to_its_copy_and_this_copy_stays_back(
    cx: &mut TestAppContext,
) {
    use crate::runtime::notify::Opened;
    use crate::shell::apart::{Handed, Heard};
    let (app, _) = console(cx);
    let (apart, copies, _dir) = crate::shell::apart::tests::apart(cx);
    app.windows
        .update(cx, |windows, cx| windows.apart_by(apart.clone(), cx));
    let node = crate::backend::RecentEndpoint {
        genesis: Some([5; 32]),
        ..listed_node(THERE, "apart-banner")
    };
    let chain = chain_of(&node);
    let here = crate::backend::RecentEndpoint {
        genesis: Some([6; 32]),
        ..listed_node(HERE, "apart-banner-here")
    };
    let in_hand = chain_of(&here);
    app.session.update(cx, |session, cx| {
        let state = SessionState {
            connected: true,
            connected_rpc: HERE.into(),
            chain: in_hand,
            recent_endpoints: vec![here, node],
            ..SessionState::default()
        };
        session.seed(state, cx)
    });
    let watching = Heard::Watching {
        chain: chain.clone(),
        node: THERE.into(),
    };
    apart.update(cx, |apart, cx| apart.heard(watching, cx));
    listed(&app, &["chat"], cx);
    let activated = || crate::shell::windows::ACTIVATED.with_borrow(|told| told.len());
    let before = activated();
    let link = ducklink::mint(&chain, "chat", &["room", "42"]).expect("a link");
    let clicked = [
        Opened::Row {
            chain: chain.clone(),
            row: 7,
        },
        Opened::Link(link.clone()),
    ];
    for opened in clicked {
        app.windows.update(cx, |windows, cx| {
            let banner = super::windows::Posted::Banner(opened, Some("banner-1_TIME9".into()));
            windows.posted(banner, cx)
        });
    }
    cx.run_until_parked();
    assert_eq!(
        copies.handed(),
        [(chain.clone(), Handed::Row(7)), (chain, Handed::Link(link))],
        "the copy was not handed the banner's row and link"
    );
    assert_eq!(
        activated(),
        before,
        "this copy came forward for a banner its copy opens"
    );
}

/// A launch handed a notice row of its chain (its banner clicked in another copy) opens that row
/// as a click on the banner here does.
#[gpui_kit::test]
fn a_launch_handed_a_notice_row_opens_that_row(cx: &mut TestAppContext) {
    let (app, _) = console(cx);
    let chain = "home#0b0b0b0b";
    app.session.update(cx, |session, cx| {
        let state = SessionState {
            connected: true,
            chain: chain.into(),
            ..SessionState::default()
        };
        session.seed(state, cx)
    });
    listed(&app, &["chat"], cx);
    app.screen
        .update(cx, |screen, cx| screen.set(super::Screen::Desk, cx));
    app.notifications.read_with(cx, |notifications, _| {
        let at = crate::runtime::notify::wall();
        notifications.center().lock().post_host(
            "Ducktape 0.2.0 is ready.",
            "Restart to update.",
            "update",
            at,
        )
    });
    let row = app.notifications.read_with(cx, |notifications, _| {
        notifications
            .rows_where(|entry| entry.tag == "update")
            .into_iter()
            .next()
            .expect("the update's row")
            .id
    });
    let launch = crate::profile::Launch {
        notice: Some(crate::shell::NoticeRow {
            chain: chain.into(),
            row,
        }),
        ..crate::profile::Launch::default()
    };
    app.windows
        .update(cx, |windows, cx| windows.launched(launch, cx));
    cx.run_until_parked();
    assert_eq!(
        settings_shown(&app, cx),
        Some(Overlay::Settings(super::SettingsPage::Updates)),
        "the handed row did not open"
    );
}

/// The founder's desk: #founders opens, then help greets in front of it.
#[gpui_kit::test]
fn a_founder_meets_help_in_front_of_the_room(cx: &mut TestAppContext) {
    const PROGRAM: &str = "founders-room";
    let (app, console) = console(cx);
    listed(&app, &[PROGRAM], cx);
    app.windows.update(cx, |windows, cx| {
        windows.open_link(&format!("duck://{PROGRAM}/founders"), None, cx)
    });
    app.account.update(cx, |account, cx| account.welcome(cx));
    cx.run_until_parked();
    let desk = desk_of(&app, console, cx);
    let layout = desk.read_with(cx, |desk, _| desk.get().clone());
    let room = (layout.panes.iter()).any(|pane| pane.program == PROGRAM);
    assert!(room, "the room stays on the desk");
    let front = layout.panes[layout.focused].program;
    assert_eq!(front, crate::ui::layout::HELP, "help in front");
}

/// The desk first opens over its display's work area, in place rather
/// than a full-screen space: crossing from the launcher, and opened as
/// the desk.
#[gpui_kit::test]
fn the_first_desk_fills_its_display(cx: &mut TestAppContext) {
    use crate::shell::layers::LAUNCHER_SIZE;
    let opened_on = |screen: super::Screen, cx: &mut TestAppContext| {
        let app = cx.update(|cx| {
            gpui_kit::init(cx);
            let app = super::tests::entities(cx);
            Windows::forget_closed(&app.windows, cx);
            app
        });
        app.screen.update(cx, |it, cx| it.set(screen, cx));
        cx.run_until_parked();
        let key = app.windows.update(cx, |windows, cx| {
            windows.open(WindowKind::Console, None, None, cx)
        });
        cx.run_until_parked();
        let handle = app
            .windows
            .read_with(cx, |windows, _| windows.handles()[&key]);
        (app, handle)
    };
    let frame = |handle: gpui_kit::AnyWindowHandle, cx: &mut TestAppContext| {
        cx.update(|cx| {
            handle
                .update(cx, |_, window, cx| {
                    let display = window.display(cx).expect("a display");
                    let work = display.visible_bounds().size;
                    (window.bounds().size, work, window.is_fullscreen())
                })
                .expect("the console")
        })
    };
    let (app, handle) = opened_on(super::Screen::Connect, cx);
    let launcher = size(px(LAUNCHER_SIZE.0), px(LAUNCHER_SIZE.1));
    assert_eq!(frame(handle, cx).0, launcher, "the launcher at its size");
    app.screen
        .update(cx, |it, cx| it.set(super::Screen::Desk, cx));
    cx.run_until_parked();
    let (desk, work, full) = frame(handle, cx);
    assert_eq!(desk, work, "crossed from the launcher, it fills");
    assert!(!full, "in place");

    let (_app, handle) = opened_on(super::Screen::Desk, cx);
    let (desk, work, full) = frame(handle, cx);
    assert_eq!(desk, work, "opened as the desk, it fills the work area");
    assert!(!full, "in place");
}

fn chain_of(node: &crate::backend::RecentEndpoint) -> String {
    ducktape_host::session::chain_of_node(std::slice::from_ref(node), &node.url).expect("its chain")
}

#[gpui_kit::test]
fn a_programs_root_opens_beside_its_open_item_rather_than_jumping_to_it(cx: &mut TestAppContext) {
    use ducktape_host::session::SeatsEvent;
    let (app, key) = console(cx);
    let seats = app.windows.read_with(cx, |windows, _| {
        windows.own(key).expect("its window").net.seats.clone()
    });
    let desk = desk_of(&app, key, cx);
    let pick = |program: &'static str, cx: &mut TestAppContext| {
        app.windows.update(cx, |windows, cx| {
            windows.select_view(program, &windows.home().clone(), cx)
        });
        cx.run_until_parked();
    };
    for program in ["chat", "pages"] {
        pick(program, cx);
        let shown = desk.read_with(cx, |desk, _| {
            let layout = desk.get();
            layout.panes[layout.focused].instance
        });
        let item = format!("{program}-item");
        seats.update(cx, |_, cx| {
            cx.emit(SeatsEvent::Showing(shown, item.clone()));
            cx.emit(SeatsEvent::Turned(shown));
        });
        cx.run_until_parked();
        pick(program, cx);
        let layout = desk.read_with(cx, |desk, _| desk.get().clone());
        let front = &layout.panes[layout.focused];
        assert_eq!(front.program, program);
        assert_ne!(
            front.instance, shown,
            "{program}'s root is in front, not its open item"
        );
        assert_eq!(front.item, None);
        let item_stays = (layout.panes.iter())
            .any(|pane| (pane.instance == shown) & (pane.item.as_deref() == Some(item.as_str())));
        assert!(item_stays, "{program}'s open item stays open");
        pick(program, cx);
        let again = desk.read_with(cx, |desk, _| desk.get().clone());
        assert_eq!(
            (again.panes.len(), again.panes[again.focused].instance),
            (layout.panes.len(), front.instance),
            "{program}'s root shown already comes forward, not opened twice"
        );
    }
}
