//! The window's layers, counted: each draws for what it observes and for
//! nothing else (P1, P6 in the app), and the root lays them out as the
//! window's kind and screen say (docs/perf/shell.md).
use super::tests::{
    DESK_AT, Seed, draw_as, edges, frame, its_view_comes, line, open_console, pane, polled,
    pop_out, popped, press, reconnecting, run_spot, set_motion, set_screen, toast, tree_renders,
};
use super::{BAR, NETWORK_RAIL as RAIL, TITLE};
use crate::runtime::WindowKey;
use crate::shell::entities::tests::{source, status};
use crate::shell::entities::{Entities, Overlay, Popover, Screen, Spot, SpotlightMode};
use crate::shell::layouts::DrawnLayout;
use crate::shell::panes_tests::{console, draw, ids, key, settle, window_count};
use crate::shell::{PaneMessage, WindowKind};
use ducktape_host::backend::{NetworkEnded, RecentEndpoint};
use ducktape_host::locale::{InEach, Phrase, Words};
use ducktape_host::session::{KnownState, Link, NodeRun, SessionState, Silence};
use gpui_kit::{TestAppContext, VisualTestContext, px, size};
use view_wire::methods::SlotAskable;

#[gpui_kit::test]
fn a_breathing_dot_renders_nothing(cx: &mut TestAppContext) {
    let _on = crate::perf::on_for_test();
    let (app, key, _, mut native) = console(cx);
    native.update(|_, cx| cx.set_reduce_motion(false));
    native.update(|window, _| window.activate_window());
    set_motion(&app, true, &mut native);
    polled(&app, status(7), &mut native);
    reconnecting(&app, &mut native);
    for _ in 0..4 {
        frame(&mut native);
    }
    its_view_comes(&app, &mut native);
    native.run_until_parked();
    assert!(window_count(key, "renders.dot") > 0, "the dot drew");
    let drawn = render_counts(key);
    let painted = |native: &mut gpui_kit::VisualTestContext| {
        native.update(|window, _| format!("{:?}", window.painted_quads()))
    };
    let mut stood = painted(&mut native);
    for _ in 0..15 {
        ducktape_host::frames::deliver(&mut native, std::time::Duration::from_secs(1) / 15);
        let stands = painted(&mut native);
        assert_ne!(stands, stood, "the dot held still");
        stood = stands;
    }
    assert_eq!(render_counts(key), drawn, "a breath rendered");
}

fn render_counts(key: crate::runtime::WindowKey) -> Vec<(String, u64)> {
    let snapshot = crate::perf::snapshot(false);
    let counts = snapshot["windows"][key.0.to_string()]
        .as_object()
        .expect("the window counts");
    counts
        .iter()
        .filter(|(name, _)| name.starts_with("renders"))
        .map(|(name, count)| (name.clone(), count.as_u64().unwrap_or(0)))
        .collect()
}

#[gpui_kit::test]
fn a_still_chain_draws_no_frame(cx: &mut TestAppContext) {
    use crate::shell::entities::SessionState;
    const PROGRAM: &str = "root-still-view";
    let _on = crate::perf::on_for_test();
    let (app, key, view, mut native) = console(cx);
    crate::runtime::seat_drawing_for_test(&app.net.network, PROGRAM, 400, line("a line"));
    set_motion(&app, false, &mut native);
    pane(&view, PaneMessage::Select(PROGRAM), &mut native);
    let (source, _) = source(|_| Ok(status(7)));
    let (fed, heads) = ducktape_host::session::tests::heads();
    let chain = app
        .session
        .read_with(&native, |session, _| session.parts().0);
    chain.update(&mut native, |chain, _| chain.height = 7);
    app.session.update(&mut native, |session, cx| {
        let on_node = SessionState {
            connected: true,
            network: "testkit".into(),
            chain: "testkit".into(),
            ..SessionState::booted(&ducktape_host::session::KnownState::load())
        };
        session.heads_through(fed);
        session.seed_connected(on_node, source, cx)
    });
    let poll = |native: &mut VisualTestContext| {
        heads.send(7);
        native.run_until_parked();
    };
    poll(&mut native);
    for _ in 0..4 {
        frame(&mut native);
    }
    let still = render_counts(key);
    let tree = tree_renders(PROGRAM);
    assert!(
        still
            .iter()
            .any(|(name, count)| name == "renders.chrome" && *count > 0),
        "the bar never drew: {still:?}"
    );
    for _ in 0..6 {
        poll(&mut native);
    }
    assert_eq!(
        render_counts(key),
        still,
        "a head that moved nothing drew the window"
    );
    assert_eq!(
        tree_renders(PROGRAM),
        tree,
        "a still chain drew a pane's tree"
    );
    heads.send(8);
    native.run_until_parked();
    let height = chain.read_with(&native, |chain, _| chain.height);
    assert_eq!(height, 8, "the heads were not followed");
    assert!(
        crate::perf::snapshot(false)["shell"]
            .get("dispatch")
            .is_none(),
        "something still times a reducer dispatch"
    );
}

#[gpui_kit::test]
fn a_pane_wake_leaves_the_chrome_alone(cx: &mut TestAppContext) {
    const PROGRAM: &str = "root-wake-view";
    let _on = crate::perf::on_for_test();
    let (app, key, view, mut native) = console(cx);
    crate::runtime::seat_drawing_for_test(&app.net.network, PROGRAM, 400, line("first"));
    set_motion(&app, false, &mut native);
    pane(&view, PaneMessage::Select(PROGRAM), &mut native);
    for _ in 0..8 {
        frame(&mut native);
    }
    let (chrome, tree) = (window_count(key, "renders.chrome"), tree_renders(PROGRAM));
    assert!(chrome > 0 && tree > 0, "the bar and the tree drew");
    crate::runtime::seat_drawing_for_test(&app.net.network, PROGRAM, 400, line("again"));
    for _ in 0..4 {
        frame(&mut native);
    }
    assert_eq!(
        tree_renders(PROGRAM),
        tree + 1,
        "the woken tree drew other than once"
    );
    assert_eq!(
        window_count(key, "renders.chrome"),
        chrome,
        "a pane's wake drew the bar"
    );
}

/// A failure's room is made once, as it comes: up, the frames after it, another as tall and what
/// was done draw neither the bar nor a pane's tree.
#[gpui_kit::test]
fn a_failure_up_leaves_the_bar_and_the_panes_still(cx: &mut TestAppContext) {
    const PROGRAM: &str = "root-toast-view";
    let _on = crate::perf::on_for_test();
    let (app, key, view, mut native) = console(cx);
    crate::runtime::seat_drawing_for_test(&app.net.network, PROGRAM, 400, line("a line"));
    set_motion(&app, false, &mut native);
    pane(&view, PaneMessage::Select(PROGRAM), &mut native);
    toast(&app, "Not saved", &mut native);
    for _ in 0..8 {
        frame(&mut native);
    }
    let counts = || (window_count(key, "renders.chrome"), tree_renders(PROGRAM));
    let (still, shown) = (counts(), window_count(key, "renders.toast"));
    assert!(still.0 > 0 && still.1 > 0 && shown > 0, "every layer drew");
    toast(&app, "Not sent", &mut native);
    app.toast.update(&mut native, |toast, cx| {
        toast.done(Phrase::as_is("Copied"), cx)
    });
    for _ in 0..3 {
        frame(&mut native);
    }
    assert!(window_count(key, "renders.toast") > shown);
    assert_eq!(counts(), still, "a notice drew the bar or a pane's tree");
    let nodes = native.update(draw);
    assert!(
        ids(&nodes).iter().any(|id| id == "console:toast"),
        "no toast up: {nodes}"
    );
}

#[gpui_kit::test]
fn typing_in_spotlight_renders_the_overlay_layer_only(cx: &mut TestAppContext) {
    const PROGRAM: &str = "root-keystroke-view";
    let _on = crate::perf::on_for_test();
    let (app, key, view, mut native) = console(cx);
    crate::runtime::seat_drawing_for_test(&app.net.network, PROGRAM, 400, line("a line"));
    set_motion(&app, false, &mut native);
    pane(&view, PaneMessage::Select(PROGRAM), &mut native);
    super::tests::show(&view, Some(Overlay::Spotlight), &mut native);
    native.simulate_input("a");
    for _ in 0..8 {
        frame(&mut native);
    }
    let counts = || (window_count(key, "renders.chrome"), tree_renders(PROGRAM));
    let (still, overlays) = (counts(), window_count(key, "renders.overlays"));
    assert!(
        still.0 > 0 && still.1 > 0 && overlays > 0,
        "every layer drew"
    );
    native.simulate_input("l");
    frame(&mut native);
    let spotlight = app
        .windows
        .read_with(&native, |windows, _| windows.spotlight().clone());
    let query = native.update(|_, cx| spotlight.read(cx).get().query.clone());
    assert_eq!(query, "al", "the keystrokes never reached the slice");
    assert!(
        window_count(key, "renders.overlays") > overlays,
        "the keystrokes drew no overlay layer"
    );
    assert_eq!(
        counts(),
        still,
        "a Spotlight keystroke drew the bar or a pane's tree"
    );
}

#[gpui_kit::test]
fn a_pop_out_draws_panes_and_a_notice_and_no_sidebar(cx: &mut TestAppContext) {
    let _on = crate::perf::on_for_test();
    let (app, key, view, mut native) = console(cx);
    settle(&mut native);
    let (popped_key, popped_handle, _) = pop_out(&app, key, &view, &mut native);
    toast(&app, "Not saved", &mut native);
    let nodes = native.update(|_, cx| {
        popped_handle
            .update(cx, |_, window, cx| {
                window.simulate_next_frame(cx);
                draw(window, cx)
            })
            .unwrap()
    });
    let ids = ids(&nodes);
    assert!(
        ids.iter().any(|id| id == "console:pane/0/view"),
        "no pane in the pop-out: {nodes}"
    );
    assert!(
        !ids.iter().any(|id| id == "console:sidebar"),
        "a sidebar in the pop-out: {nodes}"
    );
    assert!(
        window_count(popped_key, "renders.panes") > 0,
        "the pop-out drew no panes"
    );
    assert!(
        ids.iter().any(|id| id == "console:toast"),
        "no notice in the pop-out: {nodes}"
    );
    assert_eq!(
        window_count(popped_key, "renders.chrome"),
        0,
        "the pop-out drew a sidebar"
    );
    assert_eq!(
        window_count(popped_key, "renders.dot"),
        0,
        "the pop-out drew a dot"
    );
}

#[gpui_kit::test]
fn a_headless_pop_out_carries_the_bell_status_and_account_in_its_header(cx: &mut TestAppContext) {
    let _on = crate::perf::on_for_test();
    let (app, key, view, mut native) = console(cx);
    settle(&mut native);
    let (popped_key, popped_handle, _) = pop_out(&app, key, &view, &mut native);
    TestAppContext::update(&native, |cx| {
        app.prefs.update(cx, |prefs, cx| {
            prefs.set_layout(crate::backend::Layout::Headless, cx)
        })
    });
    native.run_until_parked();
    let nodes = gpui_kit::AppContext::update_window(&mut native, popped_handle, |_, window, cx| {
        window.simulate_next_frame(cx);
        draw(window, cx)
    })
    .unwrap();
    let ids = ids(&nodes);
    for tool in ["network-switcher", "rail-notifications", "rail-connection"] {
        assert!(
            ids.iter().any(|id| id.ends_with(tool)),
            "no {tool} in the pop-out's header: {nodes}"
        );
    }
    assert!(
        !ids.iter().any(|id| id.ends_with("/popin")),
        "an arrow to a desk this layout has none of: {nodes}"
    );
    assert!(
        window_count(popped_key, "renders.chrome") > 0,
        "the pop-out's header drew no tools"
    );
    TestAppContext::update(&native, |cx| {
        app.prefs.update(cx, |prefs, cx| {
            prefs.set_layout(crate::backend::Layout::Sidebar, cx)
        })
    });
}

fn badge_beside_the_bell(nodes: &serde_json::Value, layout: &str) {
    let edges = |tool: &str| -> [f64; 4] {
        let node = (nodes.as_array().unwrap().iter())
            .find(|node| node["id"].as_str().is_some_and(|id| id.ends_with(tool)))
            .unwrap_or_else(|| panic!("no {tool} in the {layout}: {nodes}"));
        std::array::from_fn(|n| node["bounds"][n].as_f64().unwrap())
    };
    let bell = edges("rail-notifications");
    let badge = edges("rail-unread");
    let status = edges("rail-connection");
    let into = badge[0] - bell[0] - (bell[2] - badge[2]);
    assert!(
        into >= 16.,
        "{layout}: the 99+ badge starts {into}px into the bell's content, over its icon"
    );
    assert!(
        badge[2] <= bell[2] && bell[2] <= status[0],
        "{layout}: the 99+ badge ends at {}, the bell at {}, the node status starts at {}",
        badge[2],
        bell[2],
        status[0]
    );
}

#[gpui_kit::test]
fn a_full_badge_clears_bell_and_status_in_every_layout_and_the_headless_dot_keeps_its_place(
    cx: &mut TestAppContext,
) {
    let (app, key, view, mut native) = console(cx);
    settle(&mut native);
    set_motion(&app, false, &mut native);
    native.update(|_, cx| {
        let notifications = app.notifications.read(cx);
        let mut center = notifications.center().lock();
        let at = crate::runtime::notify::wall();
        for n in 0..100 {
            let (title, body) = (Phrase::as_is("A notice."), Phrase::as_is("Read it."));
            center.post_host(title, body, &format!("notice-{n}"), at);
        }
    });
    app.notifications.update(&mut native, |notifications, cx| {
        _ = notifications.refresh(cx)
    });
    for (layout, named) in [(DrawnLayout::Bar, "bar"), (DrawnLayout::Sidebar, "sidebar")] {
        draw_as(&app, layout, &mut native);
        let nodes = native.update(draw);
        badge_beside_the_bell(&nodes, named);
    }
    let (_, popped_handle, _) = pop_out(&app, key, &view, &mut native);
    TestAppContext::update(&native, |cx| {
        app.prefs.update(cx, |prefs, cx| {
            prefs.set_layout(crate::backend::Layout::Headless, cx)
        })
    });
    native.run_until_parked();
    let nodes = gpui_kit::AppContext::update_window(&mut native, popped_handle, |_, window, cx| {
        window.simulate_next_frame(cx);
        draw(window, cx)
    })
    .unwrap();
    badge_beside_the_bell(&nodes, "headless header");
    let slot = VisualTestContext::from_window(popped_handle, &native)
        .debug_bounds("status-dot")
        .expect("the header drew the dot");
    let (quads, scale) =
        gpui_kit::AppContext::update_window(&mut native, popped_handle, |_, window, cx| {
            window.simulate_next_frame(cx);
            (window.painted_quads(), window.scale_factor())
        })
        .unwrap();
    let x = f32::from(slot.origin.x) + f32::from(slot.size.width) / 2.;
    let y = f32::from(slot.origin.y) + f32::from(slot.size.height) / 2.;
    let top = (quads.iter())
        .map(|quad| quad.bounds.intersect(&quad.content_mask.bounds))
        .rfind(|drawn| {
            let (left, top) = (drawn.origin.x.0 / scale, drawn.origin.y.0 / scale);
            let right = left + drawn.size.width.0 / scale;
            let bottom = top + drawn.size.height.0 / scale;
            (left..=right).contains(&x) && (top..=bottom).contains(&y)
        })
        .expect("something paints where the dot is");
    let wide = top.size.width.0 / scale;
    assert!(
        wide <= f32::from(slot.size.width),
        "a quad {wide}px wide paints over the dot"
    );
    TestAppContext::update(&native, |cx| {
        app.prefs.update(cx, |prefs, cx| {
            prefs.set_layout(crate::backend::Layout::Sidebar, cx)
        })
    });
}

fn spotlight_in(app: &Entities, cx: &TestAppContext) -> Vec<WindowKey> {
    app.windows.read_with(cx, |windows, cx| {
        (windows.by_window().iter())
            .filter(|(_, own)| *own.overlays.read(cx).get() == Some(Overlay::Spotlight))
            .map(|(key, _)| *key)
            .collect()
    })
}

fn in_front(handle: gpui_kit::AnyWindowHandle, native: &VisualTestContext) -> VisualTestContext {
    let mut window = VisualTestContext::from_window(handle, native);
    window.update(|window, _| window.activate_window());
    settle(&mut window);
    window
}

fn front(app: &Entities, cx: &TestAppContext) -> Option<WindowKey> {
    app.windows.read_with(cx, |windows, _| windows.front())
}

#[gpui_kit::test]
fn search_pressed_in_a_pop_out_opens_and_closes_spotlight_there(cx: &mut TestAppContext) {
    let (app, console, view, mut native) = console(cx);
    settle(&mut native);
    let (popped, handle, root) = pop_out(&app, console, &view, &mut native);
    let mut window = in_front(handle, &native);
    for closes in ["secondary-k", "escape"] {
        key(&mut window, "secondary-k");
        settle(&mut window);
        assert_eq!(spotlight_in(&app, &window), [popped], "before {closes}");
        assert_eq!(front(&app, &window), Some(popped), "a window was raised");
        window.simulate_input("sett");
        settle(&mut window);
        let typed = window.update(|window, cx| {
            let layer = root.read(cx).overlay_layer.clone().expect("its dialogs");
            let layer = layer.read(cx);
            assert!(layer.field_focused(window, cx), "the field has no keys");
            app.windows
                .read(cx)
                .spotlight()
                .read(cx)
                .get()
                .query
                .clone()
        });
        assert_eq!(typed, "sett");
        key(&mut window, closes);
        settle(&mut window);
        assert_eq!(spotlight_in(&app, &window), [], "{closes} left it open");
        assert_eq!(front(&app, &window), Some(popped));
    }
}

#[gpui_kit::test]
fn ask_pressed_in_a_pop_out_opens_there(cx: &mut TestAppContext) {
    const PROGRAM: &str = "pane-ax-test";
    let mut seed = Seed::boot();
    seed.roster = Default::default();
    seed.center = Default::default();
    seed.session.chain = "asks-in-a-pop-out".into();
    seed.screen = Screen::Desk;
    seed.active = Some(PROGRAM);
    let (app, console, view, mut native) = open_console(seed, cx);
    let _notifier = crate::runtime::slot::errands::Notifier::listening(
        "asks-in-a-pop-out",
        SlotAskable::These(Vec::new()),
    );
    let roster = crate::runtime::Roster::listing(&[PROGRAM]);
    app.rail
        .update(&mut native, |rail, cx| rail.read_off(roster, cx));
    settle(&mut native);
    let (popped, handle, _) = pop_out(&app, console, &view, &mut native);
    let mut window = in_front(handle, &native);
    key(&mut window, "secondary-e");
    settle(&mut window);
    assert_eq!(spotlight_in(&app, &window), [popped]);
    assert_eq!(front(&app, &window), Some(popped), "a window was raised");
    let mode = app.windows.read_with(&window, |windows, cx| {
        windows.spotlight().read(cx).get().mode
    });
    assert_eq!(mode, SpotlightMode::Ask);
}

#[gpui_kit::test]
fn spotlight_is_shown_in_one_window_the_last_it_was_asked_over(cx: &mut TestAppContext) {
    let (app, console, view, mut native) = console(cx);
    settle(&mut native);
    let (popped, handle, _) = pop_out(&app, console, &view, &mut native);
    let console_handle = native.update(|window, _| window.window_handle());
    let mut over_the_console = in_front(console_handle, &native);
    key(&mut over_the_console, "secondary-k");
    assert_eq!(spotlight_in(&app, &native), [console]);
    let mut window = in_front(handle, &native);
    key(&mut window, "secondary-k");
    assert_eq!(spotlight_in(&app, &window), [popped]);
    app.windows
        .update(&mut window, |windows, cx| windows.show_spotlight(None, cx));
    settle(&mut window);
    assert_eq!(spotlight_in(&app, &window), [console]);
    assert_eq!(front(&app, &window), Some(console), "a summon raises it");
}

#[gpui_kit::test]
fn search_pressed_in_the_settings_window_opens_over_settings(cx: &mut TestAppContext) {
    let (app, console, _, mut native) = console(cx);
    settle(&mut native);
    app.windows
        .update(&mut native, |windows, cx| windows.open_settings(None, cx));
    native.run_until_parked();
    let (settings, handle, _) = popped(&app, console, &mut native);
    let mut window = in_front(handle, &native);
    key(&mut window, "secondary-k");
    settle(&mut window);
    assert_eq!(spotlight_in(&app, &window), [settings]);
    edges(&mut window, "spotlight");
    let shown = app.windows.read_with(&window, |windows, cx| {
        *windows.settings_over(settings).unwrap().read(cx).get()
    });
    assert!(matches!(shown, Some(Overlay::Settings(_))), "{shown:?}");
    key(&mut window, "escape");
    settle(&mut window);
    assert_eq!(spotlight_in(&app, &window), []);
}

#[gpui_kit::test]
fn settings_left_open_reads_the_oss_own_settings_again_whichever_window_the_person_comes_back_to(
    cx: &mut TestAppContext,
) {
    use crate::shell::entities::SettingsPage;
    use ducktape_host::backend::guard;
    use ducktape_host::contract::testing::login_item_for_test;
    use ducktape_host::session::LocalNodes;
    login_item_for_test(true);
    let (app, console, _, mut native) = console(cx);
    settle(&mut native);
    app.windows.update(&mut native, |windows, cx| {
        windows.open_settings(Some(SettingsPage::Networks), cx)
    });
    native.run_until_parked();
    let (_, handle, _) = popped(&app, console, &mut native);
    let settings = in_front(handle, &native);
    let nodes = native.update(|_, cx| LocalNodes::of(cx).expect("the app's own nodes"));
    let login =
        |window: &VisualTestContext| nodes.read_with(window, |nodes, _| nodes.login().cloned());
    for (comes_back_to, mut window) in [("Settings", settings), ("the console", native)] {
        window.update(|window, _| window.activate_window());
        settle(&mut window);
        nodes.update(&mut window, |nodes, cx| nodes.set_login(true, cx));
        window.deactivate_window();
        settle(&mut window);
        assert_eq!(login(&window), Some(Ok(true)));
        let check = guard::follow();
        window.update(|window, _| window.activate_window());
        settle(&mut window);
        let said = "Settings still shows what the OS let before";
        assert_eq!(login(&window), Some(Ok(false)), "{comes_back_to}: {said}");
        let said = "how the computer checks its person is not looked at again";
        assert!(check.has_changed().unwrap(), "{comes_back_to}: {said}");
    }
    login_item_for_test(false);
}

#[gpui_kit::test]
fn spotlight_fits_every_size_a_pop_out_and_a_float_go_down_to(cx: &mut TestAppContext) {
    use crate::shell::windows::POPOUT_MIN;
    let (app, console, view, mut native) = console(cx);
    settle(&mut native);
    let (_, handle, root) = pop_out(&app, console, &view, &mut native);
    let mut window = in_front(handle, &native);
    key(&mut window, "secondary-k");
    let float = |wide, tall| (wide, tall + TITLE);
    for (wide, tall) in [
        (1280., 800.),
        (POPOUT_MIN, POPOUT_MIN),
        float(320., 200.),
        float(240., 150.),
    ] {
        window.simulate_resize(size(px(wide), px(tall)));
        settle(&mut window);
        let [left, top, right, bottom] = edges(&mut window, "spotlight");
        assert!(top >= TITLE as i32, "over the title at {wide} by {tall}");
        assert!(
            left >= 0 && right <= wide as i32,
            "{left}..{right} of {wide}"
        );
        assert!(bottom <= tall as i32, "{bottom} of {tall}");
        let [_, top, _, bottom] = edges(&mut window, "spotlight-rows");
        let row = window.update(|window, cx| {
            let first = super::tests::native(None, "spotlight/0", window, cx);
            let bounds = first.borrow().shown.bounds(window);
            f32::from(bounds.size.height).round() as i32
        });
        assert!(bottom - top >= row, "no whole row at {wide} by {tall}");
        let layer =
            window.update(|_, cx| root.read(cx).overlay_layer.clone().expect("its dialogs"));
        assert!(window.update(|window, cx| layer.read(cx).field_focused(window, cx)));
    }
}

#[gpui_kit::test]
fn a_pick_over_a_pop_out_shows_where_it_landed(cx: &mut TestAppContext) {
    const PROGRAM: &str = "root-picked-view";
    let (app, console, view, mut native) = console(cx);
    crate::runtime::seat_drawing_for_test(&app.net.network, PROGRAM, 400, line("a line"));
    settle(&mut native);
    let (popped, handle, root) = pop_out(&app, console, &view, &mut native);
    let mut window = in_front(handle, &native);
    key(&mut window, "secondary-k");
    run_spot(&root, Spot::KeepOnTop(popped), &mut window);
    settle(&mut window);
    let on_top = |key| {
        app.windows
            .read_with(&native, |windows, _| windows.on_top(key))
    };
    assert!(
        on_top(popped) && !on_top(console),
        "this window is the pop-out"
    );
    assert_eq!(front(&app, &window), Some(popped));
    key(&mut window, "secondary-k");
    run_spot(&root, Spot::Open(PROGRAM), &mut window);
    settle(&mut window);
    assert_eq!(spotlight_in(&app, &window), []);
    assert_eq!(front(&app, &window), Some(console));
    let shown = native.update(|_, cx| view.read(cx).layout(cx).program_shown());
    assert_eq!(shown, Some(PROGRAM));
}

#[gpui_kit::test]
fn search_offers_what_acts_on_the_window_it_is_over(cx: &mut TestAppContext) {
    let (app, console, view, mut native) = console(cx);
    settle(&mut native);
    let (popped, handle, root) = pop_out(&app, console, &view, &mut native);
    let mut window = in_front(handle, &native);
    key(&mut window, "secondary-k");
    settle(&mut window);
    let offered = window.update(|_, cx| {
        let layer = root.read(cx).overlay_layer.clone().expect("its dialogs");
        let rows = layer.read(cx).rows(cx);
        rows.into_iter().map(|row| row.spot).collect::<Vec<_>>()
    });
    assert!(offered.contains(&Spot::KeepOnTop(popped)), "{offered:?}");
    let is_the_desks = |spot: &Spot| matches!(spot, Spot::Alone(_) | Spot::Side(_));
    assert!(
        !offered.iter().any(is_the_desks),
        "a pop-out has no desk to arrange: {offered:?}"
    );
}

#[gpui_kit::test]
fn the_launcher_is_the_console_root_before_the_desk(cx: &mut TestAppContext) {
    let _on = crate::perf::on_for_test();
    let mut seed = Seed::boot();
    seed.center = Default::default();
    seed.roster = Default::default();
    seed.account.key = ducktape_host::backend::KeySeat::Password;
    let (_, key, view, mut native) = open_console(seed, cx);
    let nodes = native.update(draw);
    let shown = ids(&nodes);
    assert!(
        shown.iter().any(|id| id == "console:connect"),
        "no connect screen: {nodes}"
    );
    assert!(
        !shown.iter().any(|id| id == "console:sidebar"),
        "a sidebar before the desk: {nodes}"
    );
    let launcher = window_count(key, "renders.launcher");
    assert!(launcher > 0, "the launcher never drew");
    assert_eq!(
        window_count(key, "renders.chrome"),
        0,
        "the sidebar drew before the desk"
    );
    set_screen(&view, Screen::Unlock { awaiting: false }, &mut native);
    frame(&mut native);
    assert_eq!(
        window_count(key, "renders.launcher"),
        launcher + 1,
        "a screen change and its figure drew the launcher other than once"
    );
    let nodes = native.update(draw);
    assert!(
        ids(&nodes).iter().any(|id| id == "console:unlock"),
        "no unlock screen: {nodes}"
    );
    assert_eq!(
        window_count(key, "renders.chrome"),
        0,
        "the sidebar drew before the desk"
    );
    set_screen(&view, Screen::Desk, &mut native);
    frame(&mut native);
    let nodes = native.update(draw);
    assert!(
        ids(&nodes).iter().any(|id| id == "console:sidebar"),
        "no sidebar on the desk: {nodes}"
    );
    assert!(
        window_count(key, "renders.chrome") > 0,
        "the desk drew no sidebar"
    );
}

#[gpui_kit::test]
fn the_figure_follows_the_screen_without_a_render_write(cx: &mut TestAppContext) {
    use crate::shell::figure::Figure;
    let _on = crate::perf::on_for_test();
    let mut seed = Seed::boot();
    seed.center = Default::default();
    seed.roster = Default::default();
    seed.prefs.motion = false;
    let (_, key, view, mut native) = open_console(seed, cx);
    frame(&mut native);
    let spin = native.update(|_, cx| view.read(cx).launcher().read(cx).spin.clone());
    let drawn = |native: &mut VisualTestContext| native.update(|_, cx| spin.read(cx).drawn());
    assert_eq!(
        drawn(&mut native),
        Some(Figure::Roll),
        "Connect draws the roll"
    );
    let launcher = window_count(key, "renders.launcher");

    set_screen(&view, Screen::Unlock { awaiting: false }, &mut native);
    native.run_until_parked();
    assert_eq!(
        (drawn(&mut native), window_count(key, "renders.launcher")),
        (Some(Figure::Roll), launcher + 1),
        "the frame showing the key screen drew other than the last figure, once"
    );
    frame(&mut native);
    assert_eq!(
        (drawn(&mut native), window_count(key, "renders.launcher")),
        (Some(Figure::Ring), launcher + 1),
        "the frame after it drew other than the key screen's figure alone"
    );
    frame(&mut native);
    assert_eq!(
        window_count(key, "renders.launcher"),
        launcher + 1,
        "a third frame followed the screen change"
    );
}

#[gpui_kit::test]
fn a_frame_of_the_launchers_figure_draws_no_launcher(cx: &mut TestAppContext) {
    let _on = crate::perf::on_for_test();
    let mut seed = Seed::boot();
    seed.center = Default::default();
    seed.roster = Default::default();
    seed.screen = Screen::Unlock { awaiting: true };
    let (app, key, _, mut native) = open_console(seed, cx);
    native.update(|_, cx| cx.set_reduce_motion(false));
    native.update(|window, _| window.activate_window());
    set_motion(&app, true, &mut native);
    frame(&mut native);
    frame(&mut native);
    let (launcher, figure) = (
        window_count(key, "renders.launcher"),
        window_count(key, "renders.figure"),
    );
    ducktape_host::frames::deliver(&mut native, std::time::Duration::from_secs(1));
    assert!(
        window_count(key, "renders.figure") >= figure + 29,
        "the figure held still"
    );
    assert_eq!(
        window_count(key, "renders.launcher"),
        launcher,
        "a frame of the figure drew the launcher"
    );
}

#[gpui_kit::test]
fn a_figure_back_from_the_desk_comes_with_its_screen(cx: &mut TestAppContext) {
    use crate::shell::figure::Figure;
    let mut seed = Seed::boot();
    seed.center = Default::default();
    seed.roster = Default::default();
    seed.prefs.motion = false;
    let (_, _, view, mut native) = open_console(seed, cx);
    let spin = native.update(|_, cx| view.read(cx).launcher().read(cx).spin.clone());
    let drawn = |native: &mut VisualTestContext| native.update(|_, cx| spin.read(cx).drawn());
    for screen in [Screen::Unlock { awaiting: false }, Screen::Desk] {
        set_screen(&view, screen, &mut native);
        frame(&mut native);
        frame(&mut native);
    }
    assert_eq!(
        drawn(&mut native),
        Some(Figure::Ring),
        "the key screen drew"
    );
    set_screen(&view, Screen::Connect, &mut native);
    native.run_until_parked();
    assert_eq!(
        drawn(&mut native),
        Some(Figure::Roll),
        "the connect screen came back with the key screen's figure"
    );
}

/// A failure stands under the title bar, as tall as its words need. It is over nothing a person can
/// press or read, the panes and every dialog begin under it, and a pane's foot, where a composer
/// is, stays where it was.
#[gpui_kit::test]
fn a_failure_meets_nothing_and_leaves_a_panes_foot_in_place(cx: &mut TestAppContext) {
    use gpui_kit::{px, size};
    const PROGRAM: &str = "root-notice-view";
    const SAID: &str = "Nothing answered at Dachshund (dachspond.byeongsu.dev). Check the address, \
                        and that the node is up and reachable from this computer's network.";
    let (app, _, view, mut native) = console(cx);
    crate::runtime::seat_drawing_for_test(&app.net.network, PROGRAM, 400, line("a composer"));
    pane(&view, PaneMessage::Select(PROGRAM), &mut native);
    let drawn = |native: &mut VisualTestContext| {
        settle(native);
        native.update(draw).as_array().unwrap().clone()
    };
    let edges = |nodes: &[serde_json::Value], id: &str| {
        let node = nodes.iter().find(|node| node["id"] == id);
        let node = node.unwrap_or_else(|| panic!("no {id}: {nodes:?}"));
        [0, 1, 2, 3].map(|n| node["bounds"][n].as_i64().unwrap())
    };
    const PANE: &str = "console:pane/0/view";
    const TOAST: &str = "console:toast";
    let kept = |native: &mut VisualTestContext| {
        native.update(|_, cx| {
            let layout = view.read(cx).layout(cx);
            let frames = layout.placed();
            let seat =
                (app.seats.read(cx).seat(layout.panes[0].instance)).expect("the pane's seat");
            (layout.desk, frames, seat.read(cx).body().expect("its body"))
        })
    };
    for (layout, top, left) in [
        (DrawnLayout::Bar, BAR as i64, RAIL as i64),
        (DrawnLayout::Sidebar, 0, (RAIL + super::SIDEBAR) as i64),
    ] {
        draw_as(&app, layout, &mut native);
        for (wide, high) in [(1280., 800.), (720., 480.)] {
            native.simulate_resize(size(px(wide), px(high)));
            super::tests::show(&view, None, &mut native);
            app.toast.update(&mut native, |toast, cx| toast.dismiss(cx));
            settle(&mut native);
            let before = edges(&drawn(&mut native), PANE);
            let (desk, frames, body) = kept(&mut native);
            toast(&app, "Not saved", &mut native);
            let short = edges(&drawn(&mut native), TOAST);
            assert_eq!((short[0], short[1], short[2]), (left, top, wide as i64));
            toast(&app, SAID, &mut native);
            let nodes = drawn(&mut native);
            let (stands, after) = (edges(&nodes, TOAST), edges(&nodes, PANE));
            assert_eq!(
                (after[0], after[2], after[3]),
                (before[0], before[2], before[3])
            );
            assert!(after[1] > before[1]);
            let (still, unmoved, told) = kept(&mut native);
            assert_eq!(
                (still, &unmoved),
                (desk, &frames),
                "the desk was laid out again"
            );
            assert_eq!(told.0, body.0);
            let cut = (after[1] - before[1]) as f32;
            assert!(
                (body.1 - told.1 - cut).abs() < 1.,
                "{body:?} {told:?} {cut}"
            );
            for over in [
                None,
                Some(Overlay::Spotlight),
                Some(Overlay::Settings(Default::default())),
            ] {
                super::tests::show(&view, over, &mut native);
                for node in &drawn(&mut native) {
                    let id = node["id"].as_str().unwrap();
                    let own = [
                        TOAST,
                        "console:toast-copy",
                        "console:toast-dismiss",
                        "console:desktop-root",
                    ];
                    let [x, y, right, foot] = edges(std::slice::from_ref(node), id);
                    let meets = x < stands[2] && right > stands[0] && y < stands[3];
                    let meets = meets && foot > stands[1];
                    assert!(own.contains(&id) || !meets, "{node} meets {stands:?}");
                }
            }
        }
    }
}

/// What was done passes under a pane's title and moves nothing.
#[gpui_kit::test]
fn what_was_done_moves_nothing(cx: &mut TestAppContext) {
    let (app, _, _, mut native) = console(cx);
    let drawn = |native: &mut VisualTestContext| {
        settle(native);
        native.update(draw).as_array().unwrap().clone()
    };
    let before = drawn(&mut native);
    app.toast.update(&mut native, |toast, cx| {
        toast.done(Phrase::as_is("Copied"), cx)
    });
    let after = drawn(&mut native);
    let passing = |node: &&serde_json::Value| node["id"] == "console:toast-passing";
    assert_eq!(after.iter().filter(passing).count(), 1, "{after:?}");
    let rest: Vec<_> = after.iter().filter(|node| !passing(node)).collect();
    assert_eq!(rest, before.iter().collect::<Vec<_>>());
    let up = after.iter().find(passing).unwrap();
    let top = up["bounds"][1].as_i64().unwrap();
    assert!(top >= super::TITLE as i64, "{up} is over a title");
}

fn asked(app: &Entities, native: &mut VisualTestContext) -> (u64, crate::runtime::consent::Told) {
    use crate::runtime::consent;
    let words = InEach::made(|_| consent::Card {
        head: Words::as_is("chat asks to suspend agent #3."),
        verb: Words::as_is("Approve"),
        ..Default::default()
    });
    let told = consent::queue("chat", 0, words).expect("queued");
    app.windows
        .update(native, |windows, cx| windows.sync_consent(cx));
    let (ask, _) = consent::front().expect("waits");
    (ask, told)
}

#[gpui_kit::test]
fn what_was_done_is_not_laid_over_a_question(cx: &mut TestAppContext) {
    let (app, _, _, mut native) = console(cx);
    let (ask, told) = asked(&app, &mut native);
    app.toast.update(&mut native, |toast, cx| {
        toast.done(Phrase::as_is("Press Approve to go on. ".repeat(99)), cx)
    });
    let passes = |native: &mut VisualTestContext| {
        settle(native);
        native.update(draw);
        native.debug_bounds("toast-passing").is_some()
    };
    assert!(!passes(&mut native), "a program's words over the question");
    crate::runtime::consent::answer(ask, false);
    app.windows
        .update(&mut native, |windows, cx| windows.sync_consent(cx));
    assert!(passes(&mut native), "never said once the question is gone");
    drop(told);
}

#[gpui_kit::test]
fn what_failed_leaves_a_question_its_room(cx: &mut TestAppContext) {
    let (app, _, _, mut native) = console(cx);
    let (ask, told) = asked(&app, &mut native);
    let card = format!("console:consent-{ask}");
    let tall = |native: &mut VisualTestContext| {
        settle(native);
        let nodes = native.update(draw);
        let nodes = nodes.as_array().unwrap();
        let shown = nodes.iter().find(|node| node["id"] == *card);
        let shown = shown.unwrap_or_else(|| panic!("no {card}: {nodes:?}"));
        shown["bounds"][3].as_i64().unwrap() - shown["bounds"][1].as_i64().unwrap()
    };
    let alone = tall(&mut native);
    app.toast.update(&mut native, |toast, cx| {
        toast.failed(Phrase::as_is("It could not be done. ".repeat(999)), cx)
    });
    assert_eq!(tall(&mut native), alone);
    drop(told);
}

/// A press on what was done reaches what is under it.
#[gpui_kit::test]
fn what_was_done_takes_no_press(cx: &mut TestAppContext) {
    use gpui_kit::{InteractiveElement as _, IntoElement, ParentElement as _, Styled as _};
    use gpui_kit::{StatefulInteractiveElement as _, div};
    struct Page(std::rc::Rc<std::cell::Cell<u32>>);
    impl gpui_kit::Render for Page {
        fn render(
            &mut self,
            _: &mut gpui_kit::Window,
            cx: &mut gpui_kit::Context<Self>,
        ) -> impl IntoElement {
            let ink = crate::shell::ink::Ink::of(ducktape_host::theme::chosen(cx), false);
            let pressed = self.0.clone();
            div()
                .id("page")
                .size_full()
                .on_click(move |_, _, _| pressed.set(pressed.get() + 1))
                .child(super::toast::passing(Words::as_is("Copied"), &ink))
        }
    }
    cx.update(gpui_kit::init);
    let pressed = std::rc::Rc::new(std::cell::Cell::new(0));
    let page = pressed.clone();
    let (_, cx) = cx.add_window_view(|_, _| Page(page));
    cx.run_until_parked();
    let up = cx.debug_bounds("toast-passing").expect("the notice");
    cx.simulate_click(up.center(), gpui_kit::Modifiers::none());
    assert_eq!(pressed.get(), 1, "the notice took the press");
}

#[gpui_kit::test]
fn the_centre_hears_the_front_pane_without_a_frame(cx: &mut TestAppContext) {
    const PROGRAM: &str = "root-front-view";
    let (app, key, view, mut native) = console(cx);
    crate::runtime::seat_for_test(&app.net.network, PROGRAM, 400);
    native.update(|window, _| window.activate_window());
    settle(&mut native);
    let front = |native: &mut VisualTestContext| {
        native.update(|_, cx| {
            app.notifications
                .read(cx)
                .center()
                .lock()
                .front
                .clone()
                .map(|(key, _, program, _)| (key, program))
        })
    };
    assert_ne!(front(&mut native), Some((key, PROGRAM)));
    pane(&view, PaneMessage::Select(PROGRAM), &mut native);
    assert_eq!(front(&mut native), Some((key, PROGRAM)));
}

#[gpui_kit::test]
fn a_view_is_visible_only_while_its_window_is_in_front(cx: &mut TestAppContext) {
    const PROGRAM: &str = "root-visible-view";
    let (app, _, view, mut native) = console(cx);
    crate::runtime::seat_for_test(&app.net.network, PROGRAM, 400);
    native.update(|window, _| window.activate_window());
    pane(&view, PaneMessage::Select(PROGRAM), &mut native);
    for _ in 0..4 {
        frame(&mut native);
    }
    assert!(
        crate::runtime::visible_for_test(&app.net.network, PROGRAM),
        "the window in front shows its pane"
    );
    native.deactivate_window();
    settle(&mut native);
    assert!(
        !crate::runtime::visible_for_test(&app.net.network, PROGRAM),
        "a window the person left still read as looked at"
    );
    native.update(|window, _| window.activate_window());
    settle(&mut native);
    assert!(
        crate::runtime::visible_for_test(&app.net.network, PROGRAM),
        "back in front"
    );
}

#[gpui_kit::test]
fn a_pane_move_between_windows_keeps_its_seat_and_tree(cx: &mut TestAppContext) {
    const PROGRAM: &str = "root-move-view";
    let _on = crate::perf::on_for_test();
    let (app, key, view, mut native) = console(cx);
    crate::runtime::seat_drawing_for_test(&app.net.network, PROGRAM, 400, line("kept"));
    set_motion(&app, false, &mut native);
    pane(&view, PaneMessage::Select(PROGRAM), &mut native);
    for _ in 0..4 {
        frame(&mut native);
    }
    let instance = native.update(|_, cx| view.read(cx).layout(cx).panes[0].instance);
    let seat = native.update(|_, cx| app.seats.read(cx).seat(instance).expect("seated"));
    let console_handle = native.update(|_, cx| app.windows.read(cx).handles()[&key]);
    assert_eq!(
        seat.read_with(&native, |seat, _| seat.window()),
        Some(console_handle)
    );
    let drawn = tree_renders(PROGRAM);
    assert!(drawn > 0, "the tree drew in the console");

    let (popped_key, popped_handle, popped) = pop_out(&app, key, &view, &mut native);
    native.update(|_, cx| {
        popped_handle
            .update(cx, |_, window, cx| {
                window.simulate_next_frame(cx);
                draw(window, cx);
            })
            .unwrap();
    });
    native.run_until_parked();
    native.update(|_, cx| {
        assert_eq!(
            popped.read(cx).layout(cx).panes[0].instance,
            instance,
            "the pane changed instance on its way out"
        );
        assert_eq!(
            app.seats.read(cx).seat(instance).map(|it| it.entity_id()),
            Some(seat.entity_id()),
            "the pop-out got a new seat"
        );
        assert_eq!(seat.read(cx).window(), Some(popped_handle));
    });
    assert!(
        window_count(popped_key, "renders.panes") > 0,
        "the pop-out drew no panes"
    );

    app.windows
        .update(&mut native, |windows, cx| windows.pop_in(popped_key, cx));
    native.run_until_parked();
    native.update(|_, cx| {
        assert!(
            view.read(cx)
                .layout(cx)
                .panes
                .iter()
                .any(|pane| pane.instance == instance),
            "the pane never came back"
        );
        assert_eq!(
            app.seats.read(cx).seat(instance).map(|it| it.entity_id()),
            Some(seat.entity_id()),
            "the return got a new seat"
        );
        assert_eq!(seat.read(cx).window(), Some(console_handle));
        assert!(
            !app.windows.read(cx).handles().contains_key(&popped_key),
            "the pop-out's window stayed"
        );
    });
    frame(&mut native);
    assert!(
        tree_renders(PROGRAM) > drawn,
        "the tree never drew again after its moves"
    );
}

#[gpui_kit::test]
fn raising_an_active_window_closes_its_switch_timer(cx: &mut TestAppContext) {
    let _on = crate::perf::on_for_test();
    let (app, key, _, mut native) = console(cx);
    native.update(|window, _| window.activate_window());
    settle(&mut native);
    let samples = |native: &mut VisualTestContext| {
        native.run_until_parked();
        crate::perf::snapshot(false)["windows"][key.0.to_string()]["switch"]["n"]
            .as_u64()
            .unwrap_or(0)
    };
    let before = samples(&mut native);
    app.windows
        .update(&mut native, |windows, cx| windows.raise(key, cx));
    frame(&mut native);
    frame(&mut native);
    assert_eq!(
        samples(&mut native),
        before + 1,
        "the switch timer stayed open"
    );
}

fn cached_frame_quads_without_reader(native: &mut VisualTestContext) -> Vec<gpui_kit::Quad> {
    native.update(|window, _| window.painted_quads())
}

#[gpui_kit::test]
fn a_cached_dialog_dims_the_panes(cx: &mut TestAppContext) {
    use gpui_kit::Styled as _;
    use view_wire as wire;
    const PROGRAM: &str = "root-scrim-view";
    const CYAN: u32 = 0x00ffff;
    let mut ground = gpui_kit::div().size_full().bg(gpui_kit::rgb(CYAN));
    let ground = wire::Node::Container(view_wire::ContainerNode {
        id: Some(wire::ElementIdWire::Name("ground".into())),
        style: crate::render::test_style(ground.style().clone()),
        interactivity: Default::default(),
        children: Vec::new(),
    });
    let (app, _, view, mut native) = console(cx);
    crate::runtime::seat_drawing_for_test(&app.net.network, PROGRAM, 400, ground);
    set_motion(&app, false, &mut native);
    pane(&view, PaneMessage::Select(PROGRAM), &mut native);
    for _ in 0..4 {
        frame(&mut native);
    }
    for overlay in [Overlay::Spotlight, Overlay::Approve] {
        super::tests::show(&view, Some(overlay), &mut native);
        for _ in 0..3 {
            frame(&mut native);
            let quads = cached_frame_quads_without_reader(&mut native);
            let scale = native.update(|window, _| window.scale_factor());
            let (scrim_at, scrim) = (quads.iter().enumerate())
                .find(|(_, quad)| {
                    quad.background
                        .as_solid()
                        .is_some_and(|color| (color.a - 0.6).abs() < 0.01)
                })
                .unwrap_or_else(|| panic!("{overlay:?}'s scrim paints"));
            assert_eq!(
                (
                    scrim.bounds.origin.x.0,
                    scrim.bounds.size.width.0,
                    scrim.bounds.size.height.0,
                ),
                (DESK_AT.0 * scale, (1280. - DESK_AT.0) * scale, 800. * scale),
                "{overlay:?}'s scrim fills the window beside the sidebar"
            );
            let pane = quads
                .iter()
                .rposition(|quad| quad.background == gpui_kit::rgb(CYAN).into())
                .expect("a pane paints");
            assert!(
                scrim_at > pane,
                "{overlay:?}'s scrim {scrim_at} under a pane {pane}"
            );
        }
        super::tests::show(&view, None, &mut native);
        frame(&mut native);
    }
}

#[gpui_kit::test]
fn a_dialog_follows_the_chrome_when_the_layout_switches(cx: &mut TestAppContext) {
    let (app, _, view, mut native) = console(cx);
    set_motion(&app, false, &mut native);
    let settings = Overlay::Settings(Default::default());
    super::tests::show(&view, Some(settings), &mut native);
    let placed = |native: &mut VisualTestContext| {
        for _ in 0..3 {
            frame(native);
        }
        let scale = native.update(|window, _| window.scale_factor());
        let scrim = cached_frame_quads_without_reader(native)
            .into_iter()
            .find(|quad| {
                quad.background
                    .as_solid()
                    .is_some_and(|color| (color.a - 0.6).abs() < 0.01)
            })
            .expect("the scrim paints")
            .bounds;
        let scrim = [
            scrim.origin.x,
            scrim.origin.y,
            scrim.size.width,
            scrim.size.height,
        ]
        .map(|it| it.0 / scale);
        native.update(draw);
        let [x, y, ..] = super::tests::edges(native, "settings-window");
        (scrim, [x as f32, y as f32])
    };
    let switch = |layout, native: &mut VisualTestContext| draw_as(&app, layout, native);
    switch(DrawnLayout::Bar, &mut native);
    assert_eq!(
        placed(&mut native),
        (
            [RAIL, BAR, 1280. - RAIL, 800. - BAR],
            [260. + RAIL / 2., BAR + 72.]
        ),
        "under the bar, beside the rail"
    );
    switch(DrawnLayout::Sidebar, &mut native);
    assert_eq!(
        placed(&mut native),
        (
            [RAIL + 220., 0., 1060. - RAIL, 800.],
            [220. + 150. + RAIL / 2., 74.]
        ),
        "right of the sidebar"
    );
    switch(DrawnLayout::Bar, &mut native);
    assert_eq!(
        placed(&mut native),
        (
            [RAIL, BAR, 1280. - RAIL, 800. - BAR],
            [260. + RAIL / 2., BAR + 72.]
        ),
        "under the bar again"
    );
    assert_eq!(super::tests::open_now(&view, &mut native), Some(settings));
}

#[gpui_kit::test]
fn a_views_deferred_draw_stays_under_a_dialog(cx: &mut TestAppContext) {
    use gpui_kit::Styled as _;
    use view_wire as wire;
    const MAGENTA: u32 = 0xff00ff;
    let lookalike = || {
        let mut style = gpui_kit::div()
            .absolute()
            .inset_0()
            .bg(gpui_kit::rgb(MAGENTA));
        wire::Node::Container(view_wire::ContainerNode {
            id: Some(wire::ElementIdWire::Name("lookalike".into())),
            style: crate::render::test_style(style.style().clone()),
            interactivity: Some(Box::new(wire::Interactivity {
                on_click: Some(1),
                occlude: true,
                ..Default::default()
            })),
            children: Vec::new(),
        })
    };
    let deferred = |content| wire::Node::Deferred {
        priority: 16,
        content: Box::new(content),
    };
    let views = [
        ("root-deferred-view", deferred(lookalike())),
        ("root-nested-view", deferred(deferred(lookalike()))),
    ];
    for (program, root) in views {
        let (app, _, view, mut native) = console(cx);
        let root = wire::Node::Container(view_wire::ContainerNode {
            id: Some(wire::ElementIdWire::Name("slot".into())),
            style: crate::render::test_style(
                gpui_kit::div().size_full().relative().style().clone(),
            ),
            interactivity: Default::default(),
            children: vec![root],
        });
        crate::runtime::seat_drawing_for_test(&app.net.network, program, 400, root);
        set_motion(&app, false, &mut native);
        pane(&view, PaneMessage::Select(program), &mut native);
        for _ in 0..4 {
            frame(&mut native);
        }
        super::tests::show(&view, Some(Overlay::Approve), &mut native);
        for _ in 0..3 {
            frame(&mut native);
        }
        let quads = cached_frame_quads_without_reader(&mut native);
        let scale = native.update(|window, _| window.scale_factor());
        let (drawn_at, drawn) = (quads.iter().enumerate())
            .find(|(_, quad)| quad.background.as_solid() == Some(gpui_kit::rgb(MAGENTA).into()))
            .unwrap_or_else(|| panic!("{program}: the view's deferred draw paints"));
        let scrim_at = quads
            .iter()
            .position(|quad| {
                quad.background
                    .as_solid()
                    .is_some_and(|color| (color.a - 0.6).abs() < 0.01)
            })
            .expect("the dialog's scrim paints");
        assert!(
            drawn_at < scrim_at,
            "{program}: the view's draw {drawn_at} over the scrim {scrim_at}"
        );
        let at = gpui_kit::point(
            gpui_kit::px(drawn.bounds.origin.x.0 / scale + 8.),
            gpui_kit::px((drawn.bounds.origin.y.0 + drawn.bounds.size.height.0) / scale - 8.),
        );
        native.simulate_click(at, gpui_kit::Modifiers::none());
        frame(&mut native);
        let open = native.update(|_, cx| *view.read(cx).overlays().read(cx).get());
        assert_eq!(open, None, "{program}: the view took the scrim's click");
    }
}

/// Where the shell frames an artifact's page itself (a browser), the page lies above all the app draws.
#[gpui_kit::test]
fn a_framed_page_goes_out_of_sight_while_a_dialog_stands_over_its_window(cx: &mut TestAppContext) {
    use gpui_kit::Styled as _;
    use view_wire as wire;
    const FRAMING: &str = "root-framing-view";
    const PAGE: &str = "duck://testnet-0a1b2c3d/blobs/\
        000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f";
    let frames = ducktape_host::contract::testing::TestFrames::kept();
    let (app, _, view, mut native) = console(cx);
    let page = wire::Node::Artifact {
        id: wire::ElementIdWire::Name("page".into()),
        link: PAGE.into(),
        style: crate::render::test_style(gpui_kit::div().size_full().style().clone()),
        open: true,
    };
    crate::runtime::seat_drawing_for_test(&app.net.network, FRAMING, 400, page);
    crate::runtime::declare_for_test(
        &app.net.network,
        FRAMING,
        &[wire::methods::Capability::Artifact],
    );
    set_motion(&app, false, &mut native);
    pane(&view, PaneMessage::Select(FRAMING), &mut native);
    let mut is_in_sight = |over: Option<Overlay>| {
        super::tests::show(&view, over, &mut native);
        for _ in 0..4 {
            frame(&mut native);
        }
        let (address, lies) = frames.last().expect("the shell framed the page");
        assert_eq!(address, PAGE);
        lies.is_some()
    };
    assert!(is_in_sight(None));
    assert!(
        !is_in_sight(Some(Overlay::Spotlight)),
        "it hid the launcher"
    );
    assert!(is_in_sight(None));
}

#[gpui_kit::test]
fn a_dialogs_scrim_over_a_views_tooltip_source_closes_the_tooltip(cx: &mut TestAppContext) {
    use gpui_kit::Styled as _;
    use view_wire as wire;
    const MAGENTA: u32 = 0xff00ff;
    const CYAN: u32 = 0x00ffff;
    for (program, hoverable) in [("root-tip-hoverable", true), ("root-tip-plain", false)] {
        let (app, _, view, mut native) = console(cx);
        let mut tip = gpui_kit::div()
            .size(gpui_kit::px(3000.))
            .bg(gpui_kit::rgb(MAGENTA));
        let tip = wire::Node::Container(view_wire::ContainerNode {
            id: Some(wire::ElementIdWire::Name("tip".into())),
            style: crate::render::test_style(tip.style().clone()),
            interactivity: Some(Box::new(wire::Interactivity {
                on_click: Some(1),
                occlude: true,
                ..Default::default()
            })),
            children: Vec::new(),
        });
        let mut source = gpui_kit::div().size_full().bg(gpui_kit::rgb(CYAN));
        let root = wire::Node::Container(view_wire::ContainerNode {
            id: Some(wire::ElementIdWire::Name("source".into())),
            style: crate::render::test_style(source.style().clone()),
            interactivity: Some(Box::new(wire::Interactivity {
                tooltip: Some(wire::Tooltip {
                    request: 7,
                    hoverable,
                }),
                ..Default::default()
            })),
            children: Vec::new(),
        });
        crate::runtime::seat_frame_for_test(
            &app.net.network,
            program,
            400,
            tooltip_frame(root, 7, tip),
        );
        set_motion(&app, false, &mut native);
        pane(&view, PaneMessage::Select(program), &mut native);
        for _ in 0..4 {
            frame(&mut native);
        }
        let scale = native.update(|window, _| window.scale_factor());
        let painted = |native: &mut VisualTestContext, color: u32| {
            cached_frame_quads_without_reader(native)
                .into_iter()
                .find(|quad| quad.background.as_solid() == Some(gpui_kit::rgb(color).into()))
        };
        let pane = painted(&mut native, CYAN)
            .unwrap_or_else(|| panic!("{program}: the view paints"))
            .bounds;
        let middle = gpui_kit::point(
            gpui_kit::px((pane.origin.x.0 + pane.size.width.0 / 2.) / scale),
            gpui_kit::px((pane.origin.y.0 + pane.size.height.0 / 2.) / scale),
        );
        native.simulate_mouse_move(middle, None, Default::default());
        native
            .executor()
            .advance_clock(std::time::Duration::from_millis(11));
        native.run_until_parked();
        for _ in 0..3 {
            frame(&mut native);
        }
        assert!(
            painted(&mut native, MAGENTA).is_some(),
            "{program}: the tooltip opened"
        );
        super::tests::show(&view, Some(Overlay::Approve), &mut native);
        for _ in 0..3 {
            frame(&mut native);
        }
        let quads = cached_frame_quads_without_reader(&mut native);
        let scrim = quads
            .iter()
            .find(|quad| {
                quad.background
                    .as_solid()
                    .is_some_and(|color| (color.a - 0.6).abs() < 0.01)
            })
            .expect("the dialog's scrim paints");
        let tip = quads
            .iter()
            .find(|quad| quad.background.as_solid() == Some(gpui_kit::rgb(MAGENTA).into()));
        assert!(
            tip.is_none(),
            "{program}: the dialog's scrim {} covers the source, yet its tooltip paints at {:?}",
            scrim.order,
            tip.map(|tip| tip.order)
        );
        let at = gpui_kit::point(
            gpui_kit::px(pane.origin.x.0 / scale + 8.),
            gpui_kit::px((pane.origin.y.0 + pane.size.height.0) / scale - 8.),
        );
        native.simulate_click(at, gpui_kit::Modifiers::none());
        frame(&mut native);
        let open = native.update(|_, cx| *view.read(cx).overlays().read(cx).get());
        assert_eq!(open, None, "{program}: the tooltip took the scrim's click");
    }
}

#[gpui_kit::test]
fn a_views_deferred_draw_takes_no_click_outside_its_pane(cx: &mut TestAppContext) {
    use gpui_kit::Styled as _;
    use std::{cell::RefCell, rc::Rc};
    use view_wire as wire;
    const HOSTILE: &str = "root-hostile-view";
    const NEIGHBOUR: &str = "root-neighbour-view";
    const CYAN: u32 = 0x00ffff;
    let mut cover = gpui_kit::div()
        .w(gpui_kit::px(1280.))
        .h(gpui_kit::px(800.))
        .bg(gpui_kit::rgb(0xff00ff));
    let cover = wire::Node::Container(view_wire::ContainerNode {
        id: Some(wire::ElementIdWire::Name("cover".into())),
        style: crate::render::test_style(cover.style().clone()),
        interactivity: Some(Box::new(wire::Interactivity {
            on_click: Some(1),
            occlude: true,
            ..Default::default()
        })),
        children: Vec::new(),
    });
    let hostile = wire::Node::Container(view_wire::ContainerNode {
        id: Some(wire::ElementIdWire::Name("slot".into())),
        style: crate::render::test_style(gpui_kit::div().size_full().relative().style().clone()),
        interactivity: Default::default(),
        children: vec![wire::Node::Deferred {
            priority: 16,
            content: Box::new(wire::Node::Anchored {
                anchor: wire::Anchor::TopLeft,
                fit: wire::AnchoredFitMode::SnapToWindow,
                position: Some([0., 0.]),
                position_mode: wire::AnchoredPositionMode::Window,
                offset: None,
                children: vec![cover],
            }),
        }],
    });
    let mut neighbour = gpui_kit::div().size_full().bg(gpui_kit::rgb(CYAN));
    let neighbour = wire::Node::Container(view_wire::ContainerNode {
        id: Some(wire::ElementIdWire::Name("neighbour".into())),
        style: crate::render::test_style(neighbour.style().clone()),
        interactivity: Some(Box::new(wire::Interactivity {
            on_click: Some(2),
            ..Default::default()
        })),
        children: Vec::new(),
    });
    let mut seed = Seed::boot();
    seed.roster = Default::default();
    seed.center = Default::default();
    seed.screen = Screen::Desk;
    seed.account.key = ducktape_host::backend::KeySeat::Open("ab".into());
    seed.account.account = Some(Some((7, "ada".into())));
    let (app, _, view, mut native) = open_console(seed, cx);
    crate::runtime::seat_drawing_for_test(&app.net.network, HOSTILE, 400, hostile);
    crate::runtime::seat_drawing_for_test(&app.net.network, NEIGHBOUR, 400, neighbour);
    set_motion(&app, false, &mut native);
    pane(&view, PaneMessage::Select(HOSTILE), &mut native);
    pane(&view, PaneMessage::Another(NEIGHBOUR.into()), &mut native);
    pane(
        &view,
        PaneMessage::Carry(crate::ui::layout::Side::Right),
        &mut native,
    );
    for _ in 0..4 {
        frame(&mut native);
    }
    let clicks = |program: &str, native: &mut VisualTestContext| {
        let clicks = Rc::new(RefCell::new(Vec::new()));
        let seen = clicks.clone();
        native.update(|_, cx| {
            let layout = view.read(cx).layout(cx);
            let pane = layout
                .panes
                .iter()
                .find(|pane| pane.program() == Some(program))
                .expect("the pane opened");
            let tree = app.seats.read(cx).seat(pane.instance).expect("seated");
            let tree = tree.read(cx).tree().expect("the view drew");
            cx.subscribe(&tree, move |_, event: &wire::Event, _| {
                if let wire::Event::Click { handler, .. } = event {
                    seen.borrow_mut().push(*handler);
                }
            })
            .detach();
        });
        clicks
    };
    let hostile = clicks(HOSTILE, &mut native);
    let neighbour = clicks(NEIGHBOUR, &mut native);
    let account = native.update(|window, cx| {
        draw(window, cx);
        let nodes = crate::shell::layers::tests::natives("shell", window, cx);
        let button = nodes
            .as_array()
            .unwrap()
            .iter()
            .find(|node| node["id"] == "shell:rail-account")
            .cloned()
            .unwrap_or_else(|| panic!("the bar's account button: {nodes}"));
        let at = |n: usize| button["bounds"][n].as_f64().unwrap() as f32;
        gpui_kit::point(
            gpui_kit::px((at(0) + at(2)) / 2.),
            gpui_kit::px((at(1) + at(3)) / 2.),
        )
    });
    native.simulate_click(account, gpui_kit::Modifiers::none());
    frame(&mut native);
    let open = native.update(|_, cx| *view.read(cx).overlays().read(cx).get());
    super::tests::show(&view, None, &mut native);
    frame(&mut native);
    let scale = native.update(|window, _| window.scale_factor());
    let beside = cached_frame_quads_without_reader(&mut native)
        .into_iter()
        .find(|quad| quad.background.as_solid() == Some(gpui_kit::rgb(CYAN).into()))
        .expect("the neighbour paints")
        .bounds;
    let middle = gpui_kit::point(
        gpui_kit::px((beside.origin.x.0 + beside.size.width.0 / 2.) / scale),
        gpui_kit::px((beside.origin.y.0 + beside.size.height.0 / 2.) / scale),
    );
    native.simulate_click(middle, gpui_kit::Modifiers::none());
    frame(&mut native);
    assert_eq!(
        (open, neighbour.take(), hostile.take()),
        (Some(Overlay::Menu(Popover::Account)), vec![2], vec![]),
        "a click outside the view's pane reached its layer"
    );
}

type Clicks = std::rc::Rc<std::cell::RefCell<Vec<u32>>>;

fn tooltip_frame(
    root: view_wire::Node,
    request: u32,
    content: view_wire::Node,
) -> view_wire::Frame {
    view_wire::Frame {
        root: Some(root),
        tooltip_responses: vec![view_wire::TooltipResponse {
            request,
            character_index: None,
            content: Some(Box::new(content)),
        }],
        ..Default::default()
    }
}

fn side_by_side(
    left: &'static str,
    right: &'static str,
    tree: view_wire::Frame,
    cx: &mut TestAppContext,
) -> (VisualTestContext, Clicks, Clicks) {
    use gpui_kit::Styled as _;
    use view_wire as wire;
    let mut body = gpui_kit::div().size_full().bg(gpui_kit::rgb(RIGHT));
    let body = wire::Node::Container(view_wire::ContainerNode {
        id: Some(wire::ElementIdWire::Name("right".into())),
        style: crate::render::test_style(body.style().clone()),
        interactivity: Some(Box::new(wire::Interactivity {
            on_click: Some(2),
            ..Default::default()
        })),
        children: Vec::new(),
    });
    let mut seed = Seed::boot();
    seed.roster = Default::default();
    seed.center = Default::default();
    seed.screen = Screen::Desk;
    let (app, _, view, mut native) = open_console(seed, cx);
    crate::runtime::seat_frame_for_test(&app.net.network, left, 400, tree);
    crate::runtime::seat_drawing_for_test(&app.net.network, right, 400, body);
    set_motion(&app, false, &mut native);
    pane(&view, PaneMessage::Select(left), &mut native);
    pane(&view, PaneMessage::Another(right.into()), &mut native);
    pane(
        &view,
        PaneMessage::Carry(crate::ui::layout::Side::Right),
        &mut native,
    );
    for _ in 0..4 {
        frame(&mut native);
    }
    let clicks = |program: &str, native: &mut VisualTestContext| {
        let clicks = Clicks::default();
        let seen = clicks.clone();
        native.update(|_, cx| {
            let layout = view.read(cx).layout(cx);
            let pane = layout
                .panes
                .iter()
                .find(|pane| pane.program() == Some(program))
                .expect("the pane opened");
            let tree = app.seats.read(cx).seat(pane.instance).expect("seated");
            let tree = tree.read(cx).tree().expect("the view drew");
            cx.subscribe(&tree, move |_, event: &wire::Event, _| {
                if let wire::Event::Click { handler, .. } = event {
                    seen.borrow_mut().push(*handler);
                }
            })
            .detach();
        });
        clicks
    };
    let (left, right) = (clicks(left, &mut native), clicks(right, &mut native));
    (native, left, right)
}

const RIGHT: u32 = 0x00ffff;

fn right_middle(native: &mut VisualTestContext) -> gpui_kit::Point<gpui_kit::Pixels> {
    let scale = native.update(|window, _| window.scale_factor());
    let body = cached_frame_quads_without_reader(native)
        .into_iter()
        .find(|quad| quad.background.as_solid() == Some(gpui_kit::rgb(RIGHT).into()))
        .expect("the window on the right paints");
    gpui_kit::point(
        gpui_kit::px((body.bounds.origin.x.0 + body.bounds.size.width.0 / 2.) / scale),
        gpui_kit::px((body.bounds.origin.y.0 + body.bounds.size.height.0 / 2.) / scale),
    )
}

#[gpui_kit::test]
fn a_windows_tooltip_takes_no_click_in_the_window_beside_it(cx: &mut TestAppContext) {
    use gpui_kit::Styled as _;
    use view_wire as wire;
    const MAGENTA: u32 = 0xff00ff;
    const YELLOW: u32 = 0xffff00;
    let mut tip = gpui_kit::div()
        .size(gpui_kit::px(3000.))
        .bg(gpui_kit::rgb(MAGENTA));
    let tip = wire::Node::Container(view_wire::ContainerNode {
        id: Some(wire::ElementIdWire::Name("tip".into())),
        style: crate::render::test_style(tip.style().clone()),
        interactivity: Some(Box::new(wire::Interactivity {
            on_click: Some(1),
            occlude: true,
            ..Default::default()
        })),
        children: Vec::new(),
    });
    let mut source = gpui_kit::div().size_full().bg(gpui_kit::rgb(YELLOW));
    let source = wire::Node::Container(view_wire::ContainerNode {
        id: Some(wire::ElementIdWire::Name("source".into())),
        style: crate::render::test_style(source.style().clone()),
        interactivity: Some(Box::new(wire::Interactivity {
            tooltip: Some(wire::Tooltip {
                request: 7,
                hoverable: true,
            }),
            ..Default::default()
        })),
        children: Vec::new(),
    });
    let (mut native, left, right) = side_by_side(
        "root-beside-tip-view",
        "root-beside-tip-right-view",
        tooltip_frame(source, 7, tip),
        cx,
    );
    let scale = native.update(|window, _| window.scale_factor());
    let painted = |native: &mut VisualTestContext, color: u32| {
        cached_frame_quads_without_reader(native)
            .into_iter()
            .find(|quad| quad.background.as_solid() == Some(gpui_kit::rgb(color).into()))
    };
    let source = painted(&mut native, YELLOW)
        .expect("the view on the left paints")
        .bounds;
    let bare = gpui_kit::point(
        gpui_kit::px(source.origin.x.0 / scale + 8.),
        gpui_kit::px((source.origin.y.0 + source.size.height.0 / 2.) / scale),
    );
    native.simulate_mouse_move(bare, None, Default::default());
    native
        .executor()
        .advance_clock(std::time::Duration::from_millis(11));
    native.run_until_parked();
    for _ in 0..3 {
        frame(&mut native);
    }
    assert!(
        painted(&mut native, MAGENTA).is_some(),
        "the tooltip opened"
    );
    let middle = right_middle(&mut native);
    native.simulate_click(middle, gpui_kit::Modifiers::none());
    frame(&mut native);
    assert_eq!(
        (right.take(), left.take()),
        (vec![2], vec![]),
        "a click reached the tooltip of the window beside it"
    );
}

#[gpui_kit::test]
fn settings_opens_in_a_window_of_its_own_over_the_launcher(cx: &mut TestAppContext) {
    use super::tests::open_now;
    let (app, _, view, mut native) = open_console(Seed::boot(), cx);
    set_motion(&app, false, &mut native);
    let windows_open =
        |native: &VisualTestContext| app.windows.read_with(native, |it, _| it.handles().len());
    let before = windows_open(&native);
    native.simulate_keystrokes("secondary-,");
    native.run_until_parked();
    assert_eq!(
        open_now(&view, &mut native),
        None,
        "Settings was drawn over the launcher"
    );
    assert_eq!(
        windows_open(&native),
        before + 1,
        "Settings did not open in a window of its own"
    );
}

#[gpui_kit::test]
fn an_idle_window_takes_no_frames(cx: &mut TestAppContext) {
    let _on = crate::perf::on_for_test();
    let (app, key, _, mut native) = console(cx);
    native.update(|_, cx| cx.set_reduce_motion(false));
    set_motion(&app, false, &mut native);
    for _ in 0..4 {
        frame(&mut native);
    }
    its_view_comes(&app, &mut native);
    let drawn = window_count(key, "renders");
    assert_eq!(
        ducktape_host::frames::deliver(&mut native, std::time::Duration::from_secs(1)),
        0,
        "an idle window took frames"
    );
    assert_eq!(window_count(key, "renders"), drawn, "an idle window drew");
}

#[gpui_kit::test]
fn a_window_in_front_takes_no_frames_while_its_node_answers(cx: &mut TestAppContext) {
    let _on = crate::perf::on_for_test();
    let (app, key, _, mut native) = console(cx);
    native.update(|_, cx| cx.set_reduce_motion(false));
    native.update(|window, _| window.activate_window());
    set_motion(&app, true, &mut native);
    polled(&app, status(7), &mut native);
    for _ in 0..4 {
        frame(&mut native);
    }
    its_view_comes(&app, &mut native);
    let drawn = window_count(key, "renders");
    assert_eq!(
        ducktape_host::frames::deliver(&mut native, std::time::Duration::from_secs(1)),
        0,
        "a window in front took frames while its node answered"
    );
    assert_eq!(
        window_count(key, "renders"),
        drawn,
        "a window in front drew while its node answered"
    );
    reconnecting(&app, &mut native);
    frame(&mut native);
    native
        .executor()
        .advance_clock(std::time::Duration::from_millis(500));
    assert!(
        native.update(|window, cx| window.simulate_motion(cx)),
        "reconnecting, the dot held still"
    );
}

#[gpui_kit::test]
fn copy_takes_a_views_selection_wherever_the_window_holds_the_keys(cx: &mut TestAppContext) {
    use gpui_kit::Styled as _;
    use view_wire as wire;
    const MAGENTA: u32 = 0xff00ff;
    const PROGRAM: &str = "root-copy-view";
    const POISON: &str = "not copied";
    let copy_key = match cfg!(target_os = "macos") {
        true => "cmd-c",
        false => "ctrl-c",
    };
    let mut style = gpui_kit::div()
        .w(gpui_kit::px(200.))
        .h(gpui_kit::px(20.))
        .bg(gpui_kit::rgb(MAGENTA));
    let copied_line = wire::Node::Container(view_wire::ContainerNode {
        id: Some(wire::ElementIdWire::Name("copied".into())),
        style: crate::render::test_style(style.style().clone()),
        interactivity: Default::default(),
        children: vec![line("copy me")],
    });
    let mut field_style = gpui_kit::div()
        .w(gpui_kit::px(200.))
        .h(gpui_kit::px(24.))
        .bg(gpui_kit::rgb(0x00ffff));
    let field = wire::Node::Field {
        id: wire::ElementIdWire::Name("composer".into()),
        multiline: false,
        value: String::new(),
        cursor: wire::TextRange::caret(0),
        generation: 1,
        revision: 0,
        tokens: Default::default(),
        claims: Default::default(),
        marks: Default::default(),
        edge_claims: Default::default(),
        conceal: Default::default(),
        options: Box::new(wire::InputOptions {
            label: "Message".into(),
            ..Default::default()
        }),
        placeholder: String::new(),
        secure: false,
        on_change: Some(1),
        on_key: None,
        on_submit: None,
        style: crate::render::test_style(field_style.style().clone()),
        language: None,
        drawn_tokens: Default::default(),
        children: Vec::new(),
    };
    let mut form_style = gpui_kit::div().flex().flex_col();
    let root = wire::Node::Container(view_wire::ContainerNode {
        id: Some(wire::ElementIdWire::Name("form".into())),
        style: crate::render::test_style(form_style.style().clone()),
        interactivity: Default::default(),
        children: vec![copied_line, field],
    });
    let (app, _, view, mut native) = console(cx);
    crate::runtime::seat_drawing_for_test(&app.net.network, PROGRAM, 400, root);
    set_motion(&app, false, &mut native);
    pane(&view, PaneMessage::Select(PROGRAM), &mut native);
    for _ in 0..4 {
        frame(&mut native);
    }
    let scale = native.update(|window, _| window.scale_factor());
    let painted = |color: u32, native: &mut VisualTestContext| {
        cached_frame_quads_without_reader(native)
            .into_iter()
            .find(|quad| quad.background.as_solid() == Some(gpui_kit::rgb(color).into()))
            .map(|quad| quad.bounds)
    };
    let line =
        |native: &mut VisualTestContext| painted(MAGENTA, native).expect("the view's line paints");
    let at = |x: f32, y: f32| gpui_kit::point(gpui_kit::px(x / scale), gpui_kit::px(y / scale));
    let (left, none) = (gpui_kit::MouseButton::Left, gpui_kit::Modifiers::none());
    let select = |native: &mut VisualTestContext| {
        let drawn = line(native);
        let middle = drawn.origin.y.0 + drawn.size.height.0 / 2.;
        let from = at(drawn.origin.x.0 + 1., middle);
        let to = at(drawn.origin.x.0 + drawn.size.width.0 - 1., middle);
        native.simulate_mouse_move(from, None, none);
        native.simulate_mouse_down(from, left, none);
        native.simulate_mouse_move(to, Some(left), none);
        frame(native);
        native.simulate_mouse_up(to, left, none);
        frame(native);
        native.update(crate::render::pointer::selected_text)
    };
    assert_eq!(
        select(&mut native),
        "copy me",
        "the drag selects the view's line"
    );
    let copied = |native: &mut VisualTestContext| {
        native.write_to_clipboard(gpui_kit::ClipboardItem::new_string(POISON.into()));
        native.simulate_keystrokes(copy_key);
        native.run_until_parked();
        native.update(|_, cx| {
            cx.read_from_clipboard()
                .and_then(|item| item.text())
                .unwrap_or_default()
        })
    };
    native.update(|window, cx| view.read(cx).focus.clone().focus(window, cx));
    frame(&mut native);
    let on_root = native.update(|window, cx| view.read(cx).focus.is_focused(window));
    assert!(on_root, "the window root holds the keys");
    assert_eq!(copied(&mut native), "copy me", "keys on the window root");
    native.update(|window, cx| window.focus_next(cx));
    frame(&mut native);
    let inside = native.update(|window, cx| {
        let root = &view.read(cx).focus;
        root.contains_focused(window, cx) && !root.is_focused(window)
    });
    assert!(inside, "a control inside the window holds the keys");
    assert_eq!(copied(&mut native), "copy me", "keys inside the window");
    let field = painted(0x00ffff, &mut native).expect("the view's field paints");
    let on_field = at(
        field.origin.x.0 + field.size.width.0 / 2.,
        field.origin.y.0 + field.size.height.0 / 2.,
    );
    let held_before = native.update(|window, cx| window.focused(cx));
    native.simulate_click(on_field, none);
    frame(&mut native);
    let held_after = native.update(|window, cx| window.focused(cx));
    let the_click_gave_the_field_the_keys = held_after.is_some() && held_after != held_before;
    assert!(
        the_click_gave_the_field_the_keys,
        "the view's field holds the keys"
    );
    assert_eq!(
        select(&mut native),
        "copy me",
        "the drag selects beside the field"
    );
    assert_eq!(
        copied(&mut native),
        "copy me",
        "a drag made while a field held the keys"
    );
    native.update(|window, cx| window.blur(cx));
    frame(&mut native);
    assert_eq!(
        select(&mut native),
        "copy me",
        "the drag selects with no keys held"
    );
    assert_eq!(
        copied(&mut native),
        "copy me",
        "a drag made while nothing held the keys"
    );
}

const HARBOR: &str = "http://127.0.0.1:41";

fn on_harbor(link: Link) -> SessionState {
    SessionState {
        connected: true,
        connected_rpc: HARBOR.into(),
        network: "harbor".into(),
        genesis: Some([1; 32]),
        link,
        ..SessionState::default()
    }
}

fn harbor(ended: Option<NetworkEnded>) -> KnownState {
    let mut known = KnownState::reached(vec![RecentEndpoint {
        network: "harbor".into(),
        url: HARBOR.into(),
        genesis: Some([1; 32]),
        ..Default::default()
    }]);
    known.networks[0].ended = ended;
    known
}

fn ended_by_nari() -> Option<NetworkEnded> {
    Some(NetworkEnded {
        by: Some(9),
        name: Some("Nari".into()),
        at: 1_798_731_840_000,
    })
}

#[gpui_kit::test]
fn a_network_that_ended_and_still_answers_is_removed_only_after_the_question(
    cx: &mut TestAppContext,
) {
    let (app, _, _, mut native) = console(cx);
    let known = harbor(ended_by_nari());
    (app.known).update(&mut native, |it, cx| it.seed(known, cx));
    let answers = on_harbor(Link::Connected);
    (app.session).update(&mut native, |it, cx| it.seed(answers, cx));
    native.run_until_parked();
    press("Remove from this computer", &mut native);
    native.run_until_parked();
    let settings = app.windows.read_with(&native, |windows, _| {
        let kind = WindowKind::View(crate::ui::layout::Content::Settings);
        let mut own = windows.by_window().iter();
        let settings = own.find(|(_, own)| own.kind == kind);
        let (key, _) = settings.expect("Settings opens with the question");
        windows.settings_over(*key).unwrap().clone()
    });
    let asks = settings.read_with(&native, |overlays, _| {
        (overlays.network()).is_some_and(|network| network.forgets.is_some())
    });
    assert!(asks);
    let is_on_it = |native: &VisualTestContext| {
        (app.session).read_with(native, |session, _| session.get().connected)
    };
    assert!(is_on_it(&native), "gone before the answer");

    let silent = on_harbor(Link::Away(Silence::Unexplained));
    (app.session).update(&mut native, |it, cx| it.seed(silent, cx));
    native.run_until_parked();
    press("Remove from this computer", &mut native);
    native.run_until_parked();
    assert!(!is_on_it(&native), "asked though nothing is left to lose");
}

#[gpui_kit::test]
fn who_ended_the_network_stands_for_the_desk_until_the_person_goes_past_it(
    cx: &mut TestAppContext,
) {
    let (app, _, _, mut native) = console(cx);
    let has_a_sidebar = |native: &mut VisualTestContext| {
        let nodes = native.update(draw);
        ids(&nodes).iter().any(|id| id == "console:sidebar")
    };
    let says = |words: &str, native: &mut VisualTestContext| {
        frame(native);
        native.update(|window, _| {
            let mut painted = window.painted_words();
            painted.any(|(painted, _)| **painted == *words)
        })
    };
    let roster = crate::runtime::Roster::listing(&["root-ended-view"]);
    (app.rail).update(&mut native, |rail, cx| rail.read_off(roster, cx));
    let away = on_harbor(Link::Away(Silence::Unexplained));
    (app.known).update(&mut native, |it, cx| it.seed(harbor(None), cx));
    (app.session).update(&mut native, |it, cx| it.seed(away, cx));
    native.run_until_parked();
    assert!(has_a_sidebar(&mut native));
    assert!(!says("harbor has ended", &mut native), "it is only away");

    let known = harbor(ended_by_nari());
    (app.known).update(&mut native, |it, cx| it.seed(known, cx));
    native.run_until_parked();
    assert!(says("harbor has ended", &mut native));
    assert!(
        !has_a_sidebar(&mut native),
        "what was open of it is there still"
    );

    assert!(!says("Keep it going", &mut native), "no node of it is here");

    let network = ("harbor".to_owned(), 0);
    app.common.local_nodes.update(&mut native, |nodes, cx| {
        nodes.seed("/nodes/harbor".into(), network, NodeRun::Stopped, cx)
    });
    let answers = on_harbor(Link::Connected);
    (app.session).update(&mut native, |it, cx| it.seed(answers, cx));
    native.run_until_parked();
    let stays = "The copy on this computer stays until you remove it.";
    assert!(says(stays, &mut native));
    press("Keep it going", &mut native);
    native.run_until_parked();
    let refused =
        "It could not be kept going. The app's log says why. Settings, About shows where it is.";
    assert!(says(refused, &mut native), "nobody answers there");

    press("See what was open", &mut native);
    native.run_until_parked();
    assert!(!says("harbor has ended", &mut native));
    assert!(has_a_sidebar(&mut native));
}
