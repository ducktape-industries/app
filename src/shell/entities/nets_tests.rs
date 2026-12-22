//! Two networks at once, each on its own Net: the console switching to B leaves a pop-out on A
//! with A's network, a notice of A's opens A's own console beside B's, whose window stays on B
//! (D2), the console seats each network's sidebar on it, and each network keeps its own windows,
//! open no more once none of them shows it.
use super::tests::{desk_of, entities, source, status};
use super::{Entities, Net, Screen, Windows};
use crate::runtime::{WindowKey, slot};
use crate::shell::WindowKind;
use gpui_kit::{Bounds, TestAppContext, VisualTestContext, point, px, size};

const A: &str = "http://127.0.0.1:1";
const B: &str = "http://127.0.0.1:2";

struct Two {
    app: Entities,
    console: WindowKey,
    popped: WindowKey,
    instance: u64,
    a: Net,
    b: Net,
}

fn node(network: &str, height: u64) -> crate::backend::NodeStatus {
    crate::backend::NodeStatus {
        network: network.into(),
        ..status(height)
    }
}

fn net_of(app: &Entities, key: WindowKey, cx: &TestAppContext) -> Net {
    app.windows.read_with(cx, |windows, _| {
        windows.own(key).expect("its window").net.clone()
    })
}

fn chain_of(net: &Net, cx: &TestAppContext) -> String {
    net.session
        .read_with(cx, |session, _| session.get().chain.clone())
}

fn holder(app: &Entities, instance: u64, cx: &TestAppContext) -> WindowKey {
    app.windows.read_with(cx, |windows, cx| {
        let held = windows.by_window().iter().find(|(_, own)| {
            let layout = own.desk.read(cx).get();
            layout.panes.iter().any(|pane| pane.instance == instance)
        });
        *held.expect("the pane is on a desk").0
    })
}

/// A console on A's desk with `program` on it.
fn on_a(program: &'static str, cx: &mut TestAppContext) -> (Entities, WindowKey, Net) {
    cx.executor().allow_parking();
    let app = cx.update(|cx| {
        gpui_kit::init(cx);
        let app = entities(cx);
        Windows::forget_closed(&app.windows, cx);
        app
    });
    let at = Bounds::new(point(px(0.), px(0.)), size(px(1280.), px(800.)));
    let console = app.windows.update(cx, |windows, cx| {
        windows.open(WindowKind::Console, Some(at), None, cx)
    });
    cx.run_until_parked();
    let on_a = source(|_| Ok(node("nets-a", 1))).0;
    app.session.update(cx, |session, cx| {
        session.connect_through(A.into(), on_a, cx)
    });
    cx.run_until_parked();
    let a = net_of(&app, console, cx);
    assert_eq!(
        chain_of(&a, cx),
        crate::runtime::chain_of(&node("nets-a", 1)),
        "the console did not reach A"
    );
    a.screen
        .update(cx, |screen, cx| _ = screen.set(Screen::Desk, cx));
    desk_of(&app, console, cx).update(cx, |desk, cx| {
        desk.resize((1280., 764.), cx);
        desk.seed(program, cx);
    });
    (app, console, a)
}

fn to_b(app: &Entities, console: WindowKey, cx: &mut TestAppContext) -> Net {
    let on_b = source(|_| Ok(node("nets-b", 1))).0;
    app.windows
        .update(cx, |windows, cx| windows.switch_through(B.into(), on_b, cx));
    cx.run_until_parked();
    net_of(app, console, cx)
}

/// A console on A with `program` popped out of it, then switched to B.
fn two(program: &'static str, cx: &mut TestAppContext) -> Two {
    let (app, console, a) = on_a(program, cx);
    let popped = app
        .windows
        .update(cx, |windows, cx| {
            windows.pop_out(console, 0, None, None, cx)
        })
        .expect("popped out");
    cx.run_until_parked();
    let instance = desk_of(&app, popped, cx).read_with(cx, |desk, _| desk.get().panes[0].instance);
    let b = to_b(&app, console, cx);
    Two {
        app,
        console,
        popped,
        instance,
        a,
        b,
    }
}

fn bind_the_sidebar(net: &Net, program: &'static str, cx: &mut TestAppContext) {
    net.chain.update(cx, |chain, cx| {
        let mut next = chain.clone();
        let mut node = next.node.clone().unwrap_or_else(|| status(1));
        node.roles = abi::Roles::from_iter([(slot::ROLE, program)]);
        next.node = Some(node);
        chain.set(next, cx);
    });
}

fn assert_the_sidebar_is_seated_on(
    net: &Net,
    app: &Entities,
    console: WindowKey,
    cx: &TestAppContext,
) {
    let hosted = app.windows.read_with(cx, |windows, cx| {
        windows
            .own(console)
            .expect("the console")
            .sidebar
            .read(cx)
            .hosted()
    });
    let hosted = hosted.expect("the console's slot seats the network's sidebar");
    let placed = net
        .seats
        .read_with(cx, |seats, _| seats.seat(hosted.instance).is_some());
    assert!(placed, "the sidebar's seat was never placed on its network");
    let slotted = slot::seated_instances().contains(&(hosted.program, hosted.instance));
    assert!(slotted, "the sidebar was never seated in the slot");
}

#[gpui_kit::test]
fn spotlight_lists_each_networks_view_by_its_name_and_a_pick_runs_on_its_own_network(
    cx: &mut TestAppContext,
) {
    const VIEW: &str = "nets-spotlight-view";
    let two = two("nets-spotlight-seed", cx);
    for net in [&two.a, &two.b] {
        crate::runtime::seat_compiled_for_test(&net.network, VIEW, "Shared view", "");
        let roster = crate::runtime::Roster::listing(&[VIEW]);
        net.rail.update(cx, |rail, cx| rail.read_off(roster, cx));
    }
    cx.run_until_parked();
    let (view, handle) = two.app.windows.read_with(cx, |windows, _| {
        let view = windows.views()[&two.console].clone();
        (view, windows.handles()[&two.console])
    });
    let root = view.upgrade().expect("the console's root");
    let mut native = VisualTestContext::from_window(handle, cx);
    let overlays = native.update(|_, cx| root.read(cx).overlays());
    overlays.update(&mut native, |overlays, cx| {
        overlays.open(super::Overlay::Spotlight, cx)
    });
    native.run_until_parked();
    let rows = native.update(|_, cx| {
        let layer = root.read(cx).overlay_layer.clone().expect("its dialogs");
        layer.read(cx).rows(cx)
    });
    let (on_a, on_b) = (chain_of(&two.a, cx), chain_of(&two.b, cx));
    let shared: Vec<_> = (rows.iter())
        .filter(|row| row.spot == super::Spot::Open(VIEW))
        .collect();
    let chains: Vec<Option<&str>> = shared.iter().map(|row| row.chain()).collect();
    assert_eq!(chains.len(), 2, "the view once per network: {rows:?}");
    assert!(chains.contains(&Some(on_a.as_str())), "A's view: {rows:?}");
    assert!(chains.contains(&Some(on_b.as_str())), "B's view: {rows:?}");
    let picked = (shared.iter())
        .find(|row| row.chain() == Some(on_a.as_str()))
        .map(|row| row.picked())
        .expect("A's row");
    crate::shell::layers::tests::run_picked(&root, picked, &mut native);
    native.run_until_parked();
    let (home, shown) = two.app.windows.read_with(cx, |windows, cx| {
        let shown = (windows.by_window().values())
            .filter(|own| own.net == two.a)
            .any(|own| (own.desk.read(cx).get().panes.iter()).any(|pane| pane.program == VIEW));
        (windows.home().clone(), shown)
    });
    let console = two
        .app
        .windows
        .read_with(cx, |windows, _| windows.console());
    assert_eq!(
        console,
        Some(two.console),
        "A's row opened a second console"
    );
    assert!(home == two.a, "A's console came forward for A's row");
    assert!(shown, "A's view opened on A");
}

#[gpui_kit::test]
fn a_typed_app_comes_first_on_the_network_of_the_window_spotlight_opens_over(
    cx: &mut TestAppContext,
) {
    use crate::backend::Layout;
    const VIEW: &str = "nets-in-front-view";
    let two = two("nets-in-front-seed", cx);
    for net in [&two.a, &two.b] {
        crate::runtime::seat_compiled_for_test(&net.network, VIEW, "Shared view", "");
        let roster = crate::runtime::Roster::listing(&[VIEW]);
        net.rail.update(cx, |rail, cx| rail.read_off(roster, cx));
    }
    let (on_a, on_b) = (chain_of(&two.a, cx), chain_of(&two.b, cx));
    let first_over = |front: WindowKey, cx: &mut TestAppContext| {
        (two.app.windows).update(cx, |windows, cx| windows.raise(front, cx));
        cx.run_until_parked();
        let rows = cx.update(|cx| super::actions::rows(&two.app, "shared", cx));
        rows[0].chain().map(str::to_owned)
    };
    assert_eq!(first_over(two.popped, cx), Some(on_a.clone()));
    assert_eq!(first_over(two.console, cx), Some(on_b));

    (two.b.screen).update(cx, |screen, cx| _ = screen.set(Screen::Desk, cx));
    (two.app.prefs).update(cx, |prefs, cx| prefs.set_layout(Layout::Headless, cx));
    cx.run_until_parked();
    (two.app.windows).update(cx, |windows, cx| windows.raise(two.popped, cx));
    cx.run_until_parked();
    (two.app.windows).update(cx, |windows, cx| windows.show_spotlight(cx));
    cx.run_until_parked();
    let spotlight = WindowKind::Dialog(super::Overlay::Spotlight);
    let (view, handle) = two.app.windows.read_with(cx, |windows, _| {
        let open = (windows.by_window().iter()).find(|(_, own)| own.kind == spotlight);
        let key = *open.expect("a Spotlight window").0;
        (windows.views()[&key].clone(), windows.handles()[&key])
    });
    let root = view.upgrade().expect("its root");
    let mut native = VisualTestContext::from_window(handle, cx);
    native.update(|window, cx| {
        ducktape_host::render::draw_frame(window, cx);
    });
    native.simulate_input("shared");
    native.run_until_parked();
    let first = native.update(|_, cx| {
        let layer = root.read(cx).overlay_layer.clone().expect("its dialogs");
        layer.read(cx).rows(cx)[0].chain().map(str::to_owned)
    });
    assert_eq!(
        first,
        Some(on_a),
        "Spotlight's own window is on B, the one it opened over on A"
    );
    on_the_menu_bar(&two, cx);
}

#[gpui_kit::test]
fn a_spotlight_switch_to_a_held_network_moves_the_console_in_place(cx: &mut TestAppContext) {
    let two = two("nets-switch-held", cx);
    let (view, handle) = two.app.windows.read_with(cx, |windows, _| {
        let view = windows.views()[&two.console].clone();
        (view, windows.handles()[&two.console])
    });
    let root = view.upgrade().expect("the console's root");
    let mut native = VisualTestContext::from_window(handle, cx);
    let switch = ducktape_host::session::NetworkAction::Switch(A.into());
    let picked = super::Picked {
        chain: None,
        spot: super::Spot::Network(switch),
    };
    crate::shell::layers::tests::run_picked(&root, picked, &mut native);
    native.run_until_parked();
    let (console, home) =
        (two.app.windows).read_with(cx, |windows, _| (windows.console(), windows.home().clone()));
    assert_eq!(
        console,
        Some(two.console),
        "the switch opened a second console"
    );
    assert!(home == two.a, "the console did not switch to A");
}

#[gpui_kit::test]
fn a_popout_keeps_its_network_while_the_console_switches(cx: &mut TestAppContext) {
    let two = two("nets-popout-view", cx);
    let (chain_a, chain_b) = (chain_of(&two.a, cx), chain_of(&two.b, cx));
    assert_ne!(chain_a, chain_b, "the console did not reach B");
    assert!(
        net_of(&two.app, two.popped, cx) == two.a,
        "the pop-out left A"
    );
    assert_eq!(holder(&two.app, two.instance, cx), two.popped);
    assert!(
        !std::sync::Arc::ptr_eq(&two.a.network, &two.b.network),
        "two chains on one network"
    );
    assert_eq!(two.a.network.chain(), Some(chain_a.as_str()));
    assert_eq!(two.b.network.chain(), Some(chain_b.as_str()));
}

#[gpui_kit::test]
fn the_console_seats_each_networks_sidebar_on_it_as_it_switches_there_and_back(
    cx: &mut TestAppContext,
) {
    const SIDEBAR: &str = "nets-sidebar-view";
    let two = two("nets-sidebar-seed", cx);
    two.app.prefs.update(cx, |prefs, cx| {
        prefs.set_layout(crate::backend::Layout::Sidebar, cx)
    });
    cx.run_until_parked();
    bind_the_sidebar(&two.b, SIDEBAR, cx);
    cx.run_until_parked();
    assert_the_sidebar_is_seated_on(&two.b, &two.app, two.console, cx);
    bind_the_sidebar(&two.a, SIDEBAR, cx);
    cx.run_until_parked();
    let on_a = source(|_| Ok(node("nets-a", 1))).0;
    two.app
        .windows
        .update(cx, |windows, cx| windows.switch_through(A.into(), on_a, cx));
    cx.run_until_parked();
    assert!(
        net_of(&two.app, two.console, cx) == two.a,
        "the console did not come back to A"
    );
    assert_the_sidebar_is_seated_on(&two.a, &two.app, two.console, cx);
}

#[gpui_kit::test]
fn another_networks_notice_opens_its_own_console_and_the_front_one_stays(cx: &mut TestAppContext) {
    let two = two("nets-notice-view", cx);
    let opened = crate::runtime::notify::Opened::Link {
        chain: Some(chain_of(&two.a, cx)),
        link: "duck://nets-a/room/1".into(),
    };
    let posted = super::windows::Posted::Banner(opened, None);
    two.app
        .windows
        .update(cx, |windows, cx| windows.posted(posted, cx));
    cx.run_until_parked();
    let front = (two.app.windows)
        .read_with(cx, |windows, _| windows.console())
        .expect("a console in front");
    assert_ne!(front, two.console, "B's window was taken for A");
    assert!(
        net_of(&two.app, front, cx) == two.a,
        "A's console shows another network"
    );
    assert!(
        net_of(&two.app, two.console, cx) == two.b,
        "B's window left B"
    );
}

fn rail_of(two: &Two, cx: &TestAppContext) -> Vec<(String, bool, usize)> {
    two.app.windows.read_with(cx, |windows, cx| {
        let chrome = &windows.own(two.console).expect("the console").chrome;
        (chrome.read(cx).get().bar.networks.iter())
            .map(|tile| {
                let network = &tile.network;
                (network.name.clone(), network.current(), tile.unread)
            })
            .collect()
    })
}

fn names_on_rail(two: &Two, cx: &TestAppContext) -> Vec<String> {
    (rail_of(two, cx).into_iter())
        .map(|(name, _, _)| name)
        .collect()
}

fn on_the_menu_bar(two: &Two, cx: &mut TestAppContext) {
    two.app.prefs.update(cx, |prefs, cx| {
        prefs.set_layout(crate::backend::Layout::MenuBar, cx)
    });
    cx.run_until_parked();
}

fn act(
    two: &Two,
    action: ducktape_host::session::NetworkAction,
    from: &Net,
    cx: &mut TestAppContext,
) {
    (two.app.windows).update(cx, |windows, cx| windows.act(action, &from.session, cx));
    cx.run_until_parked();
}

fn added(two: &Two, cx: &mut TestAppContext) -> WindowKey {
    act(two, ducktape_host::session::NetworkAction::Add, &two.b, cx);
    (two.app.windows)
        .read_with(cx, |windows, _| windows.console())
        .expect("a console in front")
}

fn keys(app: &Entities, cx: &TestAppContext) -> Vec<WindowKey> {
    (app.windows).read_with(cx, |windows, _| {
        windows.by_window().keys().copied().collect()
    })
}

#[gpui_kit::test]
fn the_rail_tiles_each_network_with_its_own_unread_and_a_dropped_tile_takes_its_place(
    cx: &mut TestAppContext,
) {
    use ducktape_host::session::NetworkAction::Move;
    let two = two("nets-rail-seed", cx);
    on_the_menu_bar(&two, cx);
    let settings = ducktape_host::runtime::notify::Settings {
        banners: false,
        in_front: false,
        views: Default::default(),
        unasked: None,
    };
    let post = view_wire::methods::Notification {
        title: "a".into(),
        body: "b".into(),
        ..Default::default()
    };
    let chain = chain_of(&two.a, cx);
    let _ = (two.app.common.center.lock()).post(&chain, &settings, "chat", "Chat", post, 0);
    two.a
        .notifications
        .update(cx, |notifications, cx| _ = notifications.refresh(cx));
    cx.run_until_parked();
    assert_eq!(
        rail_of(&two, cx),
        [
            ("nets-a".to_owned(), false, 1),
            ("nets-b".to_owned(), true, 0)
        ]
    );
    act(&two, Move(B.into(), 0), &two.b, cx);
    assert_eq!(
        names_on_rail(&two, cx),
        ["nets-b", "nets-a"],
        "× the dropped tile did not take the first place"
    );
    act(&two, Move(B.into(), 1), &two.b, cx);
    assert_eq!(
        names_on_rail(&two, cx),
        ["nets-b", "nets-a"],
        "× a tile dropped on the one below it moved"
    );
    act(&two, Move(B.into(), 2), &two.b, cx);
    assert_eq!(
        names_on_rail(&two, cx),
        ["nets-a", "nets-b"],
        "× a tile dropped past the last did not go last"
    );
}

#[gpui_kit::test]
fn a_network_key_switches_to_the_network_at_its_place_never_to_the_windows_own(
    cx: &mut TestAppContext,
) {
    use ducktape_host::session::NetworkAction::Switch;
    let two = two("nets-network-keys", cx);
    on_the_menu_bar(&two, cx);
    let names = names_on_rail(&two, cx);
    let place_of = |name: &str| names.iter().position(|it| it == name).expect("on the rail");
    let switch_at = |key: WindowKey, place: usize, cx: &TestAppContext| {
        let net = net_of(&two.app, key, cx);
        two.app
            .windows
            .read_with(cx, |windows, cx| windows.network_switch_at(&net, place, cx))
    };
    let console_to_a = switch_at(two.console, place_of("nets-a"), cx);
    assert_eq!(
        console_to_a,
        Some(Switch(A.into())),
        "× the console did not go to A"
    );
    assert_eq!(
        switch_at(two.console, place_of("nets-b"), cx),
        None,
        "× the console switched to its own network"
    );
    assert_eq!(
        switch_at(two.console, names.len(), cx),
        None,
        "× a place no network stands at switched"
    );
    assert_eq!(
        switch_at(two.popped, place_of("nets-b"), cx),
        Some(Switch(B.into())),
        "× the pop-out on A did not go to B"
    );
    assert_eq!(
        switch_at(two.popped, place_of("nets-a"), cx),
        None,
        "× the pop-out switched to its own network"
    );
}

fn resize(app: &Entities, key: WindowKey, w: f32, h: f32, cx: &mut TestAppContext) -> (f32, f32) {
    let handle = app
        .windows
        .read_with(cx, |windows, _| windows.handles()[&key]);
    let bounds = cx
        .update(|cx| {
            handle.update(cx, |_, window, cx| {
                window.resize(size(px(w), px(h)));
                window.bounds_changed(cx);
                window.bounds()
            })
        })
        .unwrap();
    cx.run_until_parked();
    (f32::from(bounds.size.width), f32::from(bounds.size.height))
}

fn kept_size(
    app: &Entities,
    chain: &str,
    console: bool,
    cx: &TestAppContext,
) -> Option<(f32, f32)> {
    let kept = app
        .windows
        .read_with(cx, |windows, _| windows.kept(chain))?;
    let window = kept
        .windows
        .iter()
        .find(|window| window.console == console)?;
    Some((window.frame.w, window.frame.h))
}

#[gpui_kit::test]
fn a_popout_left_on_a_network_the_console_switched_away_from_keeps_its_place(
    cx: &mut TestAppContext,
) {
    let two = two("nets-keep-popout", cx);
    let chain_a = chain_of(&two.a, cx);
    let console = kept_size(&two.app, &chain_a, true, cx);
    assert!(console.is_some(), "A's console was never kept");
    let moved = resize(&two.app, two.popped, 613., 419., cx);
    assert_eq!(
        kept_size(&two.app, &chain_a, false, cx),
        Some(moved),
        "the pop-out on A, with B's console in front, was not kept under A"
    );
    assert_eq!(
        kept_size(&two.app, &chain_a, true, cx),
        console,
        "A's kept console went as its pop-out was kept"
    );
}

#[gpui_kit::test]
fn a_parked_networks_console_keeps_its_place_as_it_moves(cx: &mut TestAppContext) {
    let two = two("nets-keep-parked", cx);
    two.b
        .screen
        .update(cx, |screen, cx| _ = screen.set(Screen::Desk, cx));
    cx.run_until_parked();
    let opened = crate::runtime::notify::Opened::Link {
        chain: Some(chain_of(&two.a, cx)),
        link: "duck://nets-a/room/1".into(),
    };
    let posted = super::windows::Posted::Banner(opened, None);
    two.app
        .windows
        .update(cx, |windows, cx| windows.posted(posted, cx));
    cx.run_until_parked();
    let front = (two.app.windows)
        .read_with(cx, |windows, _| windows.console())
        .expect("a console in front");
    assert_ne!(front, two.console, "A's console is not in front");
    assert!(
        net_of(&two.app, two.console, cx) == two.b,
        "B's console left B"
    );
    let moved = resize(&two.app, two.console, 1111., 777., cx);
    assert_eq!(
        kept_size(&two.app, &chain_of(&two.b, cx), true, cx),
        Some(moved),
        "B's console, parked behind A's, was not kept under B"
    );
}

#[gpui_kit::test]
fn a_network_forgotten_from_another_net_leaves_the_consoles_rail(cx: &mut TestAppContext) {
    use ducktape_host::session::NetworkAction::Forget;
    let two = two("nets-forget-seed", cx);
    on_the_menu_bar(&two, cx);
    assert_eq!(names_on_rail(&two, cx), ["nets-a", "nets-b"]);
    act(&two, Forget(A.into()), &two.a, cx);
    assert_eq!(
        names_on_rail(&two, cx),
        ["nets-b"],
        "× the console's rail kept a network A's Net forgot"
    );
}

#[gpui_kit::test]
fn settings_follows_the_console_through_a_parked_console(cx: &mut TestAppContext) {
    let two = two("nets-settings-view", cx);
    two.app.windows.update(cx, |windows, cx| {
        windows.open_settings(Some(super::SettingsPage::About), cx)
    });
    cx.run_until_parked();
    let nets = |cx: &TestAppContext| {
        two.app.windows.read_with(cx, |windows, _| {
            let program = crate::ui::layout::SETTINGS;
            let settings = (windows.by_window().values())
                .find(|own| own.kind == WindowKind::View { program })
                .expect("a Settings window");
            (settings.net.clone(), windows.home().clone())
        })
    };
    let (shown, home) = nets(cx);
    assert!(
        home == two.b && shown == two.b,
        "Settings opens on B, the console's"
    );
    two.app
        .windows
        .update(cx, |windows, cx| windows.open_apart(A.into(), cx));
    cx.run_until_parked();
    let (shown, home) = nets(cx);
    assert!(home == two.a, "A's console came forward and B's was parked");
    assert!(shown == two.a, "Settings followed the console to A");
    two.app
        .windows
        .update(cx, |windows, cx| windows.switch(B.into(), cx));
    cx.run_until_parked();
    let (shown, home) = nets(cx);
    assert!(home == two.b, "B's parked console came back to the front");
    assert!(shown == two.b, "Settings followed it back to B");
}

#[gpui_kit::test]
fn connect_from_a_console_bound_to_another_network_opens_the_network_at_that_node(
    cx: &mut TestAppContext,
) {
    cx.executor().allow_parking();
    let app = cx.update(|cx| {
        gpui_kit::init(cx);
        let app = entities(cx);
        Windows::forget_closed(&app.windows, cx);
        app
    });
    let at = Bounds::new(point(px(0.), px(0.)), size(px(1280.), px(800.)));
    let console = app.windows.update(cx, |windows, cx| {
        windows.open(WindowKind::Console, Some(at), None, cx)
    });
    cx.run_until_parked();
    let on_a = source(|_| Ok(node("nets-a", 1))).0;
    app.session.update(cx, |session, cx| {
        session.connect_through(A.into(), on_a, cx)
    });
    cx.run_until_parked();
    let bound = net_of(&app, console, cx).session;
    bound.update(cx, |session, cx| session.set_endpoint(B.into(), cx));
    let on_b = source(|_| Ok(node("nets-b", 1))).0;
    app.windows.update(cx, |windows, cx| {
        windows.connect_typed_through(&bound, on_b, cx)
    });
    cx.run_until_parked();
    let reached = net_of(&app, console, cx);
    assert_eq!(
        chain_of(&reached, cx),
        crate::runtime::chain_of(&node("nets-b", 1)),
        "Connect from a console on A did not open B"
    );
}

fn is_open(app: &Entities, chain: &str, cx: &TestAppContext) -> bool {
    app.nets
        .read_with(cx, |nets, _| nets.open_in_front_order())
        .iter()
        .any(|open| open == chain)
}

#[gpui_kit::test]
fn a_network_the_console_left_with_no_window_of_its_own_stays_closed(cx: &mut TestAppContext) {
    let (app, console, a) = on_a("nets-left-view", cx);
    cx.run_until_parked();
    let chain_a = chain_of(&a, cx);
    assert!(
        is_open(&app, &chain_a, cx),
        "A shown in the console is not open"
    );
    let b = to_b(&app, console, cx);
    assert!(b != a, "the console did not reach B");
    assert!(
        !is_open(&app, &chain_a, cx),
        "A stays open with no window of its own"
    );
}

#[gpui_kit::test]
fn a_network_the_console_left_stays_open_while_its_popout_shows(cx: &mut TestAppContext) {
    let two = two("nets-left-popout", cx);
    let chain_a = chain_of(&two.a, cx);
    assert!(
        is_open(&two.app, &chain_a, cx),
        "A closed with its pop-out still showing"
    );
    let handle = (two.app.windows).read_with(cx, |windows, _| windows.handles()[&two.popped]);
    cx.update(|cx| handle.update(cx, |_, window, _| window.remove_window()))
        .unwrap();
    cx.run_until_parked();
    assert!(
        !is_open(&two.app, &chain_a, cx),
        "A stays open with its last window closed"
    );
}

fn rpc_of(net: &Net, cx: &TestAppContext) -> String {
    net.session
        .read_with(cx, |session, _| session.get().connected_rpc.clone())
}

fn nets_held(app: &Entities, cx: &TestAppContext) -> usize {
    app.nets.read_with(cx, |nets, _| nets.held().len())
}

#[gpui_kit::test]
fn adding_another_node_of_a_network_held_moves_its_one_net_there(cx: &mut TestAppContext) {
    const A2: &str = "http://127.0.0.1:3";
    let two = two("nets-add-node", cx);
    let held = nets_held(&two.app, cx);
    let added = added(&two, cx);
    let typed = net_of(&two.app, added, cx).session;
    typed.update(cx, |session, cx| session.set_endpoint(A2.into(), cx));
    let on_a = source(|_| Ok(node("nets-a", 1))).0;
    two.app.windows.update(cx, |windows, cx| {
        windows.connect_typed_through(&typed, on_a, cx)
    });
    cx.run_until_parked();
    assert!(
        net_of(&two.app, added, cx) == two.a,
        "A's own Net is not in the console it was added from"
    );
    assert!(
        net_of(&two.app, two.console, cx) == two.b,
        "B's console left B"
    );
    assert_eq!(
        rpc_of(&two.a, cx),
        A2,
        "A's Net did not move to the node added"
    );
    assert_eq!(
        nets_held(&two.app, cx),
        held,
        "adding a node of A made another Net"
    );
}

#[gpui_kit::test]
fn switching_to_another_node_of_the_network_in_front_keeps_its_one_net(cx: &mut TestAppContext) {
    const B2: &str = "http://127.0.0.1:4";
    let two = two("nets-switch-node", cx);
    let held = nets_held(&two.app, cx);
    let on_b = source(|_| Ok(node("nets-b", 1))).0;
    two.app.windows.update(cx, |windows, cx| {
        windows.switch_through(B2.into(), on_b, cx)
    });
    cx.run_until_parked();
    assert!(
        net_of(&two.app, two.console, cx) == two.b,
        "the console left B's Net"
    );
    assert_eq!(
        rpc_of(&two.b, cx),
        B2,
        "B's Net did not move to the node picked"
    );
    assert_eq!(
        nets_held(&two.app, cx),
        held,
        "another node of B made another Net"
    );
}

#[gpui_kit::test]
fn adding_a_network_keeps_the_one_it_left_connected_and_asks_the_new_node_once(
    cx: &mut TestAppContext,
) {
    const C: &str = "http://127.0.0.1:5";
    let two = two("nets-add-other", cx);
    let added = added(&two, cx);
    let typed = net_of(&two.app, added, cx).session;
    typed.update(cx, |session, cx| session.set_endpoint(C.into(), cx));
    let (on_c, asked) = source(|_| Ok(node("nets-c", 1)));
    two.app.windows.update(cx, |windows, cx| {
        windows.connect_typed_through(&typed, on_c, cx)
    });
    cx.run_until_parked();
    assert_eq!(
        chain_of(&net_of(&two.app, added, cx), cx),
        crate::runtime::chain_of(&node("nets-c", 1)),
        "the console it was added from did not reach C"
    );
    assert!(
        net_of(&two.app, two.console, cx) == two.b,
        "B's console left B"
    );
    assert_eq!(asked.get(), 1, "C was asked for its status more than once");
    let held = (two.app.nets).read_with(cx, |nets, _| nets.held().contains(&two.b));
    assert!(held, "B's Net was dropped");
    assert_eq!(rpc_of(&two.b, cx), B, "B's Net left its node");
    let connected = two.b.session.read_with(cx, |session, _| {
        matches!(session.get().link, ducktape_host::session::Link::Connected)
    });
    assert!(connected, "B's Net is not connected");
}

#[gpui_kit::test]
fn switching_away_keeps_the_network_left_connected_and_switching_back_takes_up_its_one_net(
    cx: &mut TestAppContext,
) {
    let (app, console, a) = on_a("nets-switch-back", cx);
    let b = to_b(&app, console, cx);
    assert!(b != a, "the console did not leave A");
    let held = app.nets.read_with(cx, |nets, _| nets.held().contains(&a));
    assert!(held, "A's Net was dropped once no window showed it");
    let connected = a.session.read_with(cx, |session, _| {
        matches!(session.get().link, ducktape_host::session::Link::Connected)
    });
    assert!(connected, "A's Net is not connected");
    assert_eq!(rpc_of(&a, cx), A, "A's Net left its node");
    let nets = nets_held(&app, cx);
    let on_a = source(|_| Ok(node("nets-a", 1))).0;
    app.windows
        .update(cx, |windows, cx| windows.switch_through(A.into(), on_a, cx));
    cx.run_until_parked();
    assert!(
        net_of(&app, console, cx) == a,
        "switching back did not take up A's Net"
    );
    assert_eq!(nets_held(&app, cx), nets, "switching back made another Net");
}

#[gpui_kit::test]
fn a_network_the_device_forgets_lets_its_net_go(cx: &mut TestAppContext) {
    let (app, console, a) = on_a("nets-forget", cx);
    to_b(&app, console, cx);
    app.windows
        .update(cx, |windows, cx| windows.forget_every_network(cx));
    cx.run_until_parked();
    let held = app.nets.read_with(cx, |nets, _| nets.held().contains(&a));
    assert!(!held, "A's Net outlived the device forgetting A");
}

#[gpui_kit::test]
fn nets_keep_a_network_the_device_keeps_whatever_the_windows_show(cx: &mut TestAppContext) {
    let (app, console, a) = on_a("nets-kept", cx);
    let b = to_b(&app, console, cx);
    app.nets.update(cx, |nets, cx| nets.hold(Vec::new(), cx));
    cx.run_until_parked();
    let held = app.nets.read_with(cx, |nets, _| nets.held());
    assert!(held.contains(&a), "A's Net went with the windows");
    assert!(held.contains(&b), "the console's Net was let go");
    app.windows
        .update(cx, |windows, cx| windows.forget_every_network(cx));
    cx.run_until_parked();
    let held = app.nets.read_with(cx, |nets, _| nets.held());
    assert!(
        !held.contains(&a),
        "A's Net outlived the device forgetting A"
    );
}

#[gpui_kit::test]
fn adding_a_network_opens_connect_in_a_console_of_its_own_and_every_window_stays(
    cx: &mut TestAppContext,
) {
    let two = two("nets-add-beside", cx);
    let before = keys(&two.app, cx);
    let added = added(&two, cx);
    assert_ne!(added, two.console, "adding a network took B's console");
    assert!(
        net_of(&two.app, two.console, cx) == two.b,
        "B's console left B"
    );
    assert!(
        net_of(&two.app, two.popped, cx) == two.a,
        "A's pop-out left A"
    );
    let after = keys(&two.app, cx);
    let kept = before.iter().all(|key| after.contains(key));
    assert!(kept, "a window closed as a network was added");
    let fresh = net_of(&two.app, added, cx);
    assert_eq!(
        chain_of(&fresh, cx),
        "",
        "the added console stands on a network"
    );
    let connect = (fresh.screen).read_with(cx, |screen, _| *screen.get() != Screen::Desk);
    assert!(connect, "the added console does not show Connect");
}

#[gpui_kit::test]
fn closing_the_added_console_leaves_every_network_as_it_was(cx: &mut TestAppContext) {
    let two = two("nets-add-closed", cx);
    let held = nets_held(&two.app, cx);
    let added = added(&two, cx);
    cx.update(|cx| super::windows::close(&two.app.windows, added, cx));
    cx.run_until_parked();
    let (front, home) =
        (two.app.windows).read_with(cx, |windows, _| (windows.console(), windows.home().clone()));
    assert_eq!(
        front,
        Some(two.console),
        "B's console is not in front again"
    );
    assert!(home == two.b, "the network in front is not B");
    assert!(
        net_of(&two.app, two.console, cx) == two.b,
        "B's console left B"
    );
    assert_eq!(
        nets_held(&two.app, cx),
        held,
        "the Net the closed console stood on is still held"
    );
}

#[gpui_kit::test]
fn a_network_the_added_console_reaches_behind_another_brings_it_forward(cx: &mut TestAppContext) {
    const C: &str = "http://127.0.0.1:5";
    let two = two("nets-add-parked", cx);
    let added = added(&two, cx);
    let fresh = net_of(&two.app, added, cx);
    (two.app.windows).update(cx, |windows, cx| windows.open_apart(B.into(), cx));
    cx.run_until_parked();
    let front = (two.app.windows).read_with(cx, |windows, _| windows.console());
    assert_eq!(front, Some(two.console), "B's console did not come forward");
    let on_c = source(|_| Ok(node("nets-c", 1))).0;
    (fresh.session).update(cx, |session, cx| session.identify(C.into(), on_c, cx));
    cx.run_until_parked();
    let front = (two.app.windows).read_with(cx, |windows, _| windows.console());
    assert_eq!(
        front,
        Some(added),
        "the added console stayed behind as its network answered"
    );
    assert_eq!(
        chain_of(&net_of(&two.app, added, cx), cx),
        crate::runtime::chain_of(&node("nets-c", 1)),
        "the added console did not reach C"
    );
    assert!(
        net_of(&two.app, two.console, cx) == two.b,
        "B's console left B"
    );
}

#[gpui_kit::test]
fn picking_a_network_with_its_own_console_from_the_added_console_closes_it(
    cx: &mut TestAppContext,
) {
    let two = two("nets-add-pick", cx);
    let held = nets_held(&two.app, cx);
    let added = added(&two, cx);
    (two.app.windows).update(cx, |windows, cx| windows.switch(B.into(), cx));
    cx.run_until_parked();
    let front = (two.app.windows).read_with(cx, |windows, _| windows.console());
    assert_eq!(
        front,
        Some(two.console),
        "B's own console did not come forward"
    );
    let open = keys(&two.app, cx).contains(&added);
    assert!(!open, "the added console stayed open with nothing to add");
    assert_eq!(
        nets_held(&two.app, cx),
        held,
        "the Net the added console stood on is still held"
    );
}
