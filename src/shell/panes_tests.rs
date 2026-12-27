//! Real pane controls exercised as the inspector's door presses them
//! (`ax::natives`).
use super::entities::tests::{active, notifies, status};
use super::entities::{Entities, Overlay, Popover, SettingsPage, Spot};
use super::layers::tests::{
    CONSOLES_VIEW, DESK_AT, draw_as, drawn, frame, its_view_comes, line, named, open_help,
    open_now, pane, polled, pop_out, popped, reconnecting, run_spot, select_view, set_motion, show,
    toast, tree_renders,
};
use super::layouts::DrawnLayout;
use super::screens_tests::told::{told, word};
use super::*;
use ducktape_host::locale::Phrase;
use gpui_kit::{Entity, TestAppContext, VisualTestContext, Window, px, size};

pub(super) fn draw(window: &mut Window, cx: &mut gpui_kit::App) -> serde_json::Value {
    ducktape_host::render::draw_frame(window, cx);
    // the frame's callbacks (the desk's size, a switch's end) run before
    // the next frame, as the platform delivers them
    window.simulate_next_frame(cx);
    ducktape_host::render::draw_frame(window, cx);
    crate::shell::layers::tests::natives("console", window, cx)
}

/// The ids in a snapshot, in the tree's order.
pub(super) fn ids(nodes: &serde_json::Value) -> Vec<String> {
    nodes
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|node| node["id"].as_str().map(str::to_owned))
        .collect()
}

fn press(id: &str, window: &mut Window, cx: &mut gpui_kit::App) {
    draw(window, cx);
    let target = super::layers::tests::native(None, id, window, cx);
    ducktape_host::ax::natives::press(&target, "click", window, cx)
        .unwrap_or_else(|(_, why)| panic!("{why}"));
}

/// A console window on a desk with a program to show, as the AX door sees it.
pub(super) fn console(
    cx: &mut TestAppContext,
) -> (Entities, WindowKey, Entity<WindowRoot>, VisualTestContext) {
    let mut seed = super::layers::tests::Seed::boot();
    // its own roster and centre, not the app's ones every test shares
    seed.roster = Default::default();
    seed.center = Default::default();
    seed.screen = super::entities::Screen::Desk;
    seed.active = Some(CONSOLES_VIEW);
    super::layers::tests::open_console(seed, cx)
}

#[gpui_kit::test]
fn pane_strip_ax_actions_open_close_and_move_instances(cx: &mut TestAppContext) {
    let (app, console_key, view, mut native) = console(cx);
    press_front("more", &view, &mut native);
    let nodes = native.update(draw);
    for (control, role) in [
        ("more", "Button"),
        ("close", "Button"),
        ("another", "MenuItem"),
        ("popout", "MenuItem"),
    ] {
        let id = format!("console:pane/0/{control}");
        assert!(
            nodes
                .as_array()
                .unwrap()
                .iter()
                .any(|node| node["id"] == id && node["role"] == role),
            "missing {id}: {nodes}"
        );
    }
    key(&mut native, "escape");
    assert_eq!(open_now(&view, &mut native), None);
    const MANY: usize = 12;
    for expected in 2..=MANY {
        choose_front("another", &view, &mut native);
        native.update(|window, cx| {
            draw(window, cx);
            assert_eq!(view.read(cx).layout(cx).panes.len(), expected);
        });
    }
    let instance = native.update(|_, cx| {
        let layout = view.read(cx).layout(cx);
        layout.panes[layout.focused()].instance
    });
    // the pane leaves for a window of its own, which `Windows` opens
    choose_front("popout", &view, &mut native);
    native.run_until_parked();
    let (popped_key, popped_handle, popped) = popped(&app, console_key, &mut native);
    native.update(|_, cx| {
        assert_eq!(view.read(cx).layout(cx).panes.len(), MANY - 1);
        assert_eq!(popped.read(cx).layout(cx).panes[0].instance, instance);
    });
    native.update(|_, cx| {
        popped_handle
            .update(cx, |_, window, cx| press("pane/0/popin", window, cx))
            .unwrap();
    });
    native.run_until_parked();
    native.update(|window, cx| {
        draw(window, cx);
        assert_eq!(view.read(cx).layout(cx).panes.len(), MANY);
        assert_eq!(view.read(cx).layout(cx).panes[MANY - 1].instance, instance);
        assert!(popped.read(cx).layout(cx).panes.is_empty());
        // its window went with it, and `Windows` heard so
        assert!(
            !app.windows.read(cx).handles().contains_key(&popped_key),
            "the pop-out's window is still listed"
        );
    });
    for remaining in (0..MANY).rev() {
        press_front("close", &view, &mut native);
        native.update(|window, cx| {
            draw(window, cx);
            assert_eq!(view.read(cx).layout(cx).panes.len(), remaining);
        });
    }
}

#[gpui_kit::test]
fn a_settings_window_offers_no_way_onto_the_consoles_desk_and_stays_out_of_it(
    cx: &mut TestAppContext,
) {
    let (app, console_key, view, mut native) = console(cx);
    app.windows
        .update(&mut native, |windows, cx| windows.open_settings(None, cx));
    native.run_until_parked();
    let (settings, handle, _) = popped(&app, console_key, &mut native);
    let controls = |native: &mut VisualTestContext| {
        let nodes = native.update(|_, cx| handle.update(cx, |_, window, cx| draw(window, cx)));
        ids(&nodes.expect("the Settings window stands"))
    };
    let offered = controls(&mut native);
    assert!(offered.contains(&"console:pane/0/close".to_owned()));
    assert!(!offered.contains(&"console:pane/0/popin".to_owned()));
    app.windows
        .update(&mut native, |windows, cx| windows.pop_in(settings, cx));
    native.run_until_parked();
    assert_eq!(controls(&mut native), offered, "its page went blank");
    native.update(|_, cx| {
        let desk = view.read(cx).layout(cx);
        let on_the_desk = |pane: &layout::Pane| pane.content == layout::Content::Settings;
        assert!(!desk.panes.iter().any(on_the_desk));
    });
}

/// A control of the strip of the window with the keys, pressed.
fn press_front(control: &str, view: &Entity<WindowRoot>, native: &mut VisualTestContext) {
    native.update(|window, cx| {
        let front = view.read(cx).layout(cx).focused();
        press(&format!("pane/{front}/{control}"), window, cx)
    });
}

/// A row of the menu of the window with the keys, pressed.
fn choose_front(row: &str, view: &Entity<WindowRoot>, native: &mut VisualTestContext) {
    press_front("more", view, native);
    press_front(row, view, native);
}

/// Two windows side by side, the second on the right with the keys.
fn side_by_side(view: &Entity<WindowRoot>, native: &mut VisualTestContext) {
    choose_front("another", view, native);
    pane(view, PaneMessage::Carry(layout::Side::Right), native);
    settle(native);
    let layout = native.update(|_, cx| view.read(cx).layout(cx));
    assert_eq!((layout.shown(), layout.focused()), (vec![0, 1], 1));
}

#[gpui_kit::test]
fn a_press_on_the_other_window_of_a_split_gives_it_the_keys(cx: &mut TestAppContext) {
    let (_, _, view, mut native) = console(cx);
    side_by_side(&view, &mut native);
    let title = gpui_kit::point(px(DESK_AT.0 + 100.), px(DESK_AT.1 + 14.));
    // over a menu's backdrop the press closes the menu, and raises nothing
    show(&view, Some(Overlay::Menu(Popover::Account)), &mut native);
    native.update(|window, cx| {
        draw(window, cx);
    });
    native.simulate_click(title, gpui_kit::Modifiers::none());
    native.update(|window, cx| {
        draw(window, cx);
        assert_eq!(view.read(cx).layout(cx).focused(), 1, "taken under a menu");
    });
    assert_eq!(open_now(&view, &mut native), None);
    native.simulate_click(title, gpui_kit::Modifiers::none());
    native.update(|window, cx| {
        draw(window, cx);
        let layout = view.read(cx).layout(cx);
        assert_eq!(layout.focused(), 0);
        assert_eq!(layout.shown(), [0, 1], "both stay where they are");
    });
    settle(&mut native);
    assert!(
        in_front(&mut native, &view),
        "the pressed window has the keys"
    );
    let keys = native.update(|window, cx| window.focused(cx));
    // a double press on its title bar shows it alone
    native.simulate_click(title, gpui_kit::Modifiers::none());
    settle(&mut native);
    assert_eq!(
        native.update(|window, cx| window.focused(cx)),
        keys,
        "a press on the front window's title bar moved the keys"
    );
    native.simulate_event(gpui_kit::MouseDownEvent {
        button: gpui_kit::MouseButton::Left,
        position: title,
        modifiers: gpui_kit::Modifiers::none(),
        click_count: 2,
        first_mouse: false,
    });
    native.update(|window, cx| {
        draw(window, cx);
        let layout = view.read(cx).layout(cx);
        assert_eq!(layout.shown(), [0], "the pressed window alone");
    });
    settle(&mut native);
    assert_eq!(
        native.update(|window, cx| window.focused(cx)),
        keys,
        "showing it alone moved the keys"
    );
}

/// The pointer pressed at `from`, moved to `to` and let go, in one go.
pub(super) fn drag(native: &mut VisualTestContext, from: (f32, f32), to: (f32, f32)) {
    use gpui_kit::{MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput};
    let (from, to) = (
        gpui_kit::point(px(from.0), px(from.1)),
        gpui_kit::point(px(to.0), px(to.1)),
    );
    native.update(|window, cx| {
        for event in [
            PlatformInput::MouseDown(MouseDownEvent {
                position: from,
                button: MouseButton::Left,
                modifiers: Default::default(),
                click_count: 1,
                first_mouse: false,
            }),
            PlatformInput::MouseMove(MouseMoveEvent {
                position: to,
                pressed_button: Some(MouseButton::Left),
                modifiers: Default::default(),
            }),
            PlatformInput::MouseUp(MouseUpEvent {
                position: to,
                button: MouseButton::Left,
                modifiers: Default::default(),
                click_count: 1,
            }),
        ] {
            window.dispatch_event(event, cx);
        }
    });
    settle(native);
}

fn pane_box(native: &mut VisualTestContext, index: usize) -> [i64; 4] {
    const PANES: [&str; 4] = ["pane/0", "pane/1", "pane/2", "pane/3"];
    native.update(draw);
    super::layers::tests::edges(native, PANES[index]).map(i64::from)
}

/// The bounds of the AX node with `id`, in the window: `[x0, y0, x1, y1]`.
fn bounds(native: &mut VisualTestContext, id: &str) -> [i64; 4] {
    native.update(|window, cx| {
        draw(window, cx);
        let nodes = crate::shell::layers::tests::natives("console", window, cx);
        let node = nodes
            .as_array()
            .unwrap()
            .iter()
            .find(|node| node["id"] == format!("console:{id}"))
            .unwrap_or_else(|| panic!("no {id}: {nodes}"))
            .clone();
        serde_json::from_value(node["bounds"].clone()).unwrap()
    })
}

/// Alone, the window in front has the whole desk, edge to edge, its view laid out at the desk less
/// its strip, and its own strip carries it nowhere; its button brings the split back as it was. What
/// is popped out of a split leaves its room to the other, and comes back over it.
#[gpui_kit::test]
fn a_window_shown_alone_covers_the_desk_and_its_button_brings_the_split_back(
    cx: &mut TestAppContext,
) {
    let (app, key, view, mut native) = console(cx);
    side_by_side(&view, &mut native);
    let split = [pane_box(&mut native, 0), pane_box(&mut native, 1)];
    let (width, height) = layers::tests::WINDOW;
    let (left, top) = DESK_AT;
    let whole = [left as i64, top as i64, width as i64, height as i64];
    assert_eq!([split[0][0], split[1][2]], [whole[0], whole[2]]);
    assert_eq!(split[1][0] - split[0][2], 1, "a line between them");
    choose_front("alone", &view, &mut native);
    settle(&mut native);
    assert_eq!(pane_box(&mut native, 1), whole);
    assert_eq!(
        bounds(&mut native, "pane/1/view"),
        [
            left as i64,
            (top + layers::STRIP) as i64,
            width as i64,
            height as i64
        ],
        "under its strip"
    );
    let instance = native.update(|_, cx| view.read(cx).layout(cx).panes[1].instance);
    let seat = native.update(|_, cx| app.seats.read(cx).seat(instance).unwrap());
    assert_eq!(
        native.update(|_, cx| seat.read(cx).body()),
        Some((width - left, height - top - layers::STRIP)),
        "its view is laid out at the desk's size"
    );
    let its_tab = (left + 300., top + 18.);
    drag(&mut native, its_tab, (its_tab.0 + 80., top + 120.));
    assert_eq!(pane_box(&mut native, 1), whole);
    press_front("split", &view, &mut native);
    settle(&mut native);
    assert_eq!(
        [pane_box(&mut native, 0), pane_box(&mut native, 1)],
        split,
        "back as it was"
    );
    choose_front("popout", &view, &mut native);
    native.run_until_parked();
    settle(&mut native);
    assert_eq!(pane_box(&mut native, 0), whole);
    let (_, popped_handle, _) = popped(&app, key, &mut native);
    native.update(|_, cx| {
        popped_handle
            .update(cx, |_, window, cx| press("pane/0/popin", window, cx))
            .unwrap();
    });
    native.run_until_parked();
    settle(&mut native);
    let layout = native.update(|_, cx| view.read(cx).layout(cx));
    assert_eq!(layout.panes[layout.focused()].instance, instance);
    assert_eq!(pane_box(&mut native, layout.focused()), whole);
}

/// A desk made too narrow for its split shows one window at a time, the others as tabs in its strip: a
/// press on one shows it, and a desk made wide again shows them side by side.
#[gpui_kit::test]
fn a_split_a_narrow_desk_has_no_room_for_is_gone_between_by_its_tabs(cx: &mut TestAppContext) {
    let (_, _, view, mut native) = console(cx);
    side_by_side(&view, &mut native);
    let shown =
        |native: &mut VisualTestContext| native.update(|_, cx| view.read(cx).layout(cx).shown());
    let tab = |native: &mut VisualTestContext, id: &str| {
        let nodes = native.update(draw);
        ids(&nodes).contains(&format!("console:{id}"))
    };
    let (_, height) = layers::tests::WINDOW;
    let resized = |width: f32, native: &mut VisualTestContext| {
        native.simulate_resize(gpui_kit::size(px(width), px(height)));
        settle(native);
    };
    assert!(!tab(&mut native, "pane/1/show/0"));
    resized(layers::NETWORK_RAIL + 600., &mut native);
    assert_eq!(shown(&mut native), [1]);
    native.update(|window, cx| press("pane/1/show/0", window, cx));
    settle(&mut native);
    assert_eq!(shown(&mut native), [0]);
    assert!(tab(&mut native, "pane/0/show/1"));
    resized(layers::tests::WINDOW.0, &mut native);
    assert_eq!(shown(&mut native), [0, 1]);
    assert!(!tab(&mut native, "pane/0/show/1"));
}

/// While one window of a split stands alone the other is out of sight, and out of reach: Tab
/// goes round the bar and the window in front, never onto the covered
/// one's controls, and assistive technology lists none of them. The split back,
/// it is back.
#[gpui_kit::test]
fn tab_never_reaches_a_window_another_stands_alone_over(cx: &mut TestAppContext) {
    let (_, _, view, mut native) = console(cx);
    side_by_side(&view, &mut native);
    let covered = 0;
    let mine = |id: &str| id.contains(&format!("pane/{covered}/"));
    let behind = native.update(|window, cx| {
        draw(window, cx);
        let pane = super::layers::tests::native(None, &format!("pane/{covered}"), window, cx);
        pane.borrow().at.clone()
    });
    pane(&view, PaneMessage::Alone(1), &mut native);
    settle(&mut native);
    let nodes = native.update(draw);
    assert!(!ids(&nodes).iter().any(|id| mine(id)), "listed: {nodes}");
    let focused = |native: &mut VisualTestContext| {
        native.update(|window, cx| {
            draw(window, cx);
            super::layers::tests::holding(window, cx)
                .map(|held| (held.borrow().id.clone(), held.borrow().at.clone()))
                .unwrap_or_default()
        })
    };
    let mut seen = Vec::new();
    for _ in 0..24 {
        key(&mut native, "tab");
        let (held, at) = focused(&mut native);
        assert!(!at.starts_with(&behind), "Tab reached {held} at {at}");
        seen.push(held);
    }
    assert!(
        seen.iter().any(|id| id.ends_with("/split")),
        "Tab went round the window in front"
    );
    pane(&view, PaneMessage::Alone(1), &mut native);
    let nodes = native.update(draw);
    assert!(
        ids(&nodes).contains(&format!("console:pane/{covered}/close")),
        "back: {nodes}"
    );
}

/// What the strip of the window in front says of its tabs: each one's window, and whether it is the one shown.
fn strip_tabs(view: &Entity<WindowRoot>, native: &mut VisualTestContext) -> Vec<(usize, bool)> {
    let front = native.update(|_, cx| view.read(cx).layout(cx).focused());
    let (own, other) = (
        format!("console:pane/{front}/title"),
        format!("console:pane/{front}/show/"),
    );
    let nodes = native.update(draw);
    let tabs = nodes.as_array().unwrap().iter();
    tabs.filter(|node| node["role"] == "Tab")
        .filter_map(|node| {
            let id = node["id"].as_str()?;
            let shown = (id == own).then_some((front, true));
            shown.or_else(|| Some((id.strip_prefix(&other)?.parse().ok()?, false)))
        })
        .collect()
}

/// A pane that holds more than one window says so, and which it shows: each has its tab, a press on one
/// shows its window, its × closes that window alone, and what ⌘W shows next is the tab to the left.
#[gpui_kit::test]
fn a_pane_lists_its_windows_as_tabs_and_shows_which_is_next(cx: &mut TestAppContext) {
    let (_, _, view, mut native) = console(cx);
    assert!(strip_tabs(&view, &mut native).is_empty(), "one window");
    for _ in 0..2 {
        key(&mut native, "secondary-n");
    }
    settle(&mut native);
    let tabs = strip_tabs(&view, &mut native);
    assert_eq!(tabs, [(0, false), (1, false), (2, true)]);
    native.update(|window, cx| press("pane/2/show/1", window, cx));
    settle(&mut native);
    let tabs = strip_tabs(&view, &mut native);
    assert_eq!(tabs, [(0, false), (1, true), (2, false)]);
    assert!(in_front(&mut native, &view), "a press puts the keys in it");
    key(&mut native, "secondary-w");
    let tabs = strip_tabs(&view, &mut native);
    assert_eq!(tabs, [(0, true), (1, false)], "the one to the left");
    native.update(|window, cx| press("pane/0/close/1", window, cx));
    settle(&mut native);
    assert_eq!(panes(&mut native, &view), (1, 0));
    assert!(strip_tabs(&view, &mut native).is_empty());
}

/// The arrows go along the tabs and keep the keys on them, whichever window they show; Enter on the one
/// shown puts the keys in it.
#[gpui_kit::test]
fn the_arrows_turn_a_panes_tabs_and_stay_on_them(cx: &mut TestAppContext) {
    let (_, _, view, mut native) = console(cx);
    key(&mut native, "secondary-n");
    let holds = |native: &mut VisualTestContext| {
        native.update(|window, cx| {
            draw(window, cx);
            let held = super::layers::tests::holding(window, cx);
            held.map(|held| held.borrow().id.clone())
                .unwrap_or_default()
        })
    };
    native.update(|window, cx| {
        draw(window, cx);
        let front = view.read(cx).layout(cx).panes[1].instance;
        let panes = view.read(cx).panes.clone();
        let tabs = panes.read(cx).tabs(front, cx).expect("two windows");
        tabs.focus(window, cx);
    });
    assert_eq!(holds(&mut native), "pane/1/title");
    for shown in [0, 1, 0] {
        key(&mut native, "left");
        settle(&mut native);
        assert_eq!(panes(&mut native, &view), (2, shown));
        assert_eq!(holds(&mut native), format!("pane/{shown}/title"));
    }
    let keystroke = gpui_kit::Keystroke::parse("enter").unwrap();
    key(&mut native, "enter");
    native.simulate_event(gpui_kit::KeyUpEvent { keystroke });
    settle(&mut native);
    assert!(in_front(&mut native, &view));
}

#[gpui_kit::test]
fn the_arrows_stay_on_the_tabs_of_the_half_behind(cx: &mut TestAppContext) {
    let (app, _, view, mut native) = console(cx);
    for program in ["pane-half-behind-view", "pane-half-in-front-view"] {
        crate::runtime::seat_drawing_for_test(&app.net.network, program, 400, line(program));
        pane(&view, PaneMessage::Another(program.into()), &mut native);
    }
    pane(&view, PaneMessage::Carry(layout::Side::Right), &mut native);
    settle(&mut native);
    let stands = |native: &mut VisualTestContext| {
        let layout = native.update(|_, cx| view.read(cx).layout(cx));
        (layout.shown(), layout.focused())
    };
    assert_eq!(stands(&mut native), (vec![1, 2], 2));
    native.update(|window, cx| {
        let behind = view.read(cx).layout(cx).panes[1].instance;
        let panes = view.read(cx).panes.clone();
        let tabs = panes.read(cx).tabs(behind, cx).expect("two windows");
        tabs.focus(window, cx);
    });
    settle(&mut native);
    assert_eq!(stands(&mut native), (vec![1, 2], 2));
    for shown in [0, 1] {
        key(&mut native, "left");
        settle(&mut native);
        assert_eq!(stands(&mut native), (vec![shown, 2], shown));
        let held = native.update(|window, cx| {
            draw(window, cx);
            let held = super::layers::tests::holding(window, cx)?;
            let id = held.borrow().id.clone();
            Some(id)
        });
        assert_eq!(held, Some(format!("pane/{shown}/title")));
    }
}

/// Tabs that do not all fit are counted by a button whose menu lists every one; it goes with the button.
#[gpui_kit::test]
fn tabs_with_no_room_are_listed_by_the_button_that_counts_them(cx: &mut TestAppContext) {
    let (_, _, view, mut native) = console(cx);
    let (_, height) = layers::tests::WINDOW;
    let resized = |width: f32, native: &mut VisualTestContext| {
        native.simulate_resize(gpui_kit::size(px(width), px(height)));
        settle(native);
    };
    for _ in 0..4 {
        key(&mut native, "secondary-n");
    }
    let rest = "console:pane/4/tabs/rest".to_owned();
    settle(&mut native);
    assert!(!ids(&native.update(draw)).contains(&rest));
    resized(layers::NETWORK_RAIL + 420., &mut native);
    let tabs = strip_tabs(&view, &mut native);
    assert_eq!(tabs, [(3, false), (4, true)], "two have room");
    native.update(|window, cx| press("pane/4/tabs/rest", window, cx));
    let listed = ids(&native.update(draw));
    for index in 0..5 {
        let row = format!("console:pane-tabs-menu/{index}");
        assert!(listed.contains(&row), "{listed:?}");
    }
    native.update(|window, cx| press("pane-tabs-menu/1", window, cx));
    settle(&mut native);
    assert_eq!(panes(&mut native, &view), (5, 1));
    let tabs = strip_tabs(&view, &mut native);
    assert_eq!(tabs, [(0, false), (1, true)]);
    for (pressed, shown) in [("pane/1/show/0", 0), ("pane/0/show/1", 1)] {
        native.update(|window, cx| press(pressed, window, cx));
        settle(&mut native);
        let tabs = strip_tabs(&view, &mut native);
        assert_eq!(
            tabs,
            [(0, shown == 0), (1, shown == 1)],
            "a press moves none"
        );
    }
    let is_open = |native: &mut VisualTestContext| {
        native.update(|_, cx| view.read(cx).overlays.read(cx).get().is_some())
    };
    native.update(|window, cx| press("pane/1/tabs/rest", window, cx));
    settle(&mut native);
    assert!(is_open(&mut native));
    resized(layers::tests::WINDOW.0, &mut native);
    assert!(
        !is_open(&mut native),
        "a menu no button opened covers the desk"
    );
}

pub(super) fn key(native: &mut VisualTestContext, stroke: &str) {
    native.update(|window, cx| {
        draw(window, cx);
    });
    native.update(|window, cx| {
        let keystroke =
            gpui_kit::Keystroke::parse_with_os(stroke, crate::shell::keys::os()).unwrap();
        window.dispatch_keystroke(keystroke, cx);
    });
    native.update(|window, cx| {
        draw(window, cx);
    });
}

pub(super) fn panes(native: &mut VisualTestContext, view: &Entity<WindowRoot>) -> (usize, usize) {
    native.update(|_, cx| {
        let layout = view.read(cx).layout(cx);
        (layout.panes.len(), layout.focused())
    })
}

/// The desk's own keys (⌘N, ⌘1, ⌘W) act on its windows only while no
/// overlay is open; an overlay keeps its keys, and ⌘W closes it and nothing
/// under it. Once the desk is empty ⌘W closes the app's window.
#[gpui_kit::test]
fn desk_keys_act_on_windows_only_with_no_overlay_open(cx: &mut TestAppContext) {
    let (_, _, view, mut native) = console(cx);
    native.update(|window, cx| {
        draw(window, cx);
    });
    assert_eq!(panes(&mut native, &view), (1, 0));
    key(&mut native, "secondary-n");
    assert_eq!(panes(&mut native, &view), (2, 1), "⌘N opens a window");
    key(&mut native, "secondary-1");
    assert_eq!(panes(&mut native, &view), (2, 0), "⌘1 focuses the first");

    for name in ALL_OVERLAYS {
        show(&view, Some(name), &mut native);
        for stroke in ["secondary-n", "secondary-2", "secondary-w"] {
            key(&mut native, stroke);
            assert_eq!(
                panes(&mut native, &view),
                (2, 0),
                "{stroke} reached the desk under {name:?}"
            );
        }
        assert_eq!(open_now(&view, &mut native), None, "⌘W left {name:?} open");
    }

    assert_eq!(
        native.update(|_, cx| view.read(cx).command_w_pane(cx)),
        Some(0)
    );
    key(&mut native, "secondary-w");
    assert_eq!(
        panes(&mut native, &view).0,
        1,
        "⌘W closes the focused window"
    );
    key(&mut native, "secondary-w");
    assert_eq!(panes(&mut native, &view).0, 0);
    assert_eq!(
        native.update(|_, cx| view.read(cx).command_w_pane(cx)),
        None,
        "with no window left, ⌘W is the app window's"
    );
    native.update(|window, cx| {
        let stroke = gpui_kit::Keystroke::parse_with_os("secondary-w", crate::shell::keys::os());
        window.dispatch_keystroke(stroke.unwrap(), cx);
    });
    native.run_until_parked();
    assert!(
        native.windows().is_empty(),
        "⌘W on the empty desk closes the app's window"
    );
}

/// The first key `does` has while nobody chose another.
fn comes_with(does: crate::shell::shortcuts::Does) -> String {
    let held = crate::shell::shortcuts::Held::of(&super::entities::Prefs::load(), false);
    let key = held.keys(does).first().expect("a key");
    ducktape_host::shortcuts::written(key, crate::shell::keys::mac())
}

/// From the text field an empty window opens on, as on any other window.
#[gpui_kit::test]
fn the_keys_carry_a_window_to_a_side_go_from_it_and_back_and_size_it(cx: &mut TestAppContext) {
    use crate::shell::shortcuts::{Does, Toward};
    use layout::Side;
    let (_, _, view, mut native) = console(cx);
    key(&mut native, "secondary-n");
    settle(&mut native);
    let mut pressed = |toward: Toward, side: Side| {
        let stroke = comes_with(Does::To(toward, side));
        key(&mut native, &stroke);
        settle(&mut native);
        native.update(|_, cx| view.read(cx).layout(cx))
    };
    let split = pressed(Toward::Carry, Side::Right);
    assert_eq!((split.shown(), split.focused()), (vec![0, 1], 1));
    assert_eq!(pressed(Toward::Go, Side::Left).focused(), 0);
    assert_eq!(pressed(Toward::Go, Side::Left).focused(), 0);
    assert_eq!(pressed(Toward::Go, Side::Right).focused(), 1);
    let sized = pressed(Toward::Size, Side::Left);
    let line = |layout: &layout::Layout| layout.lines()[0].at.x;
    assert!(line(&sized) < line(&split));
    let sized = pressed(Toward::Size, Side::Right);
    assert_eq!(line(&sized), line(&split));
    let joined = pressed(Toward::Carry, Side::Left);
    assert_eq!((joined.shown(), joined.focused()), (vec![1], 1));
}

fn presses_side_button(toward: gpui_kit::NavigationDirection, native: &mut VisualTestContext) {
    let button = gpui_kit::MouseButton::Navigate(toward);
    let over_a_pane = gpui_kit::point(px(600.), px(400.));
    native.simulate_mouse_down(over_a_pane, button, Default::default());
    native.simulate_mouse_up(over_a_pane, button, Default::default());
    settle(native);
}

#[gpui_kit::test]
fn a_mouses_side_buttons_and_the_keys_walk_the_tab_in_front_back_and_forward(
    cx: &mut TestAppContext,
) {
    use crate::shell::shortcuts::Does;
    use gpui_kit::NavigationDirection::{Back, Forward};
    use view_wire::methods::Navigation;
    let (_, _, view, mut native) = console(cx);
    settle(&mut native);
    pane(
        &view,
        PaneMessage::Another("pane-ax-other".into()),
        &mut native,
    );
    let desk = native.update(|_, cx| view.read(cx).desk.clone());
    let list = Navigation::Replace(b"list".to_vec());
    let page = Navigation::Visit(b"page/7".to_vec());
    desk.update(&mut native, |desk, cx| {
        let seat = desk.get().panes[1].instance;
        for step in [list, page] {
            desk.navigate(seat, step, cx);
        }
    });
    settle(&mut native);
    let stands = |native: &mut VisualTestContext| {
        let is_on_the_page = desk.read_with(native, |desk, _| {
            desk.leads_back_from(desk.get().panes[1].instance)
        });
        (panes(native, &view), is_on_the_page)
    };
    let (on_the_list, on_the_page) = (((2, 1), false), ((2, 1), true));
    assert_eq!(stands(&mut native), on_the_page);
    for (pressed, toward, there) in [
        ("back", Back, on_the_list),
        ("back, with nothing before", Back, on_the_list),
        ("forward", Forward, on_the_page),
        ("forward, with nothing ahead", Forward, on_the_page),
    ] {
        presses_side_button(toward, &mut native);
        assert_eq!(stands(&mut native), there, "{pressed}");
    }
    let [back, forward] = [Does::Back, Does::Forward].map(comes_with);
    key(&mut native, &back);
    assert_eq!(stands(&mut native), on_the_list, "{back}");
    key(&mut native, &forward);
    assert_eq!(stands(&mut native), on_the_page, "{forward}");

    show(&view, Some(Overlay::Spotlight), &mut native);
    settle(&mut native);
    presses_side_button(Back, &mut native);
    assert_eq!(stands(&mut native), on_the_page, "under Spotlight");
}

#[gpui_kit::test]
fn a_mouses_side_buttons_walk_the_places_of_a_window_of_its_own(cx: &mut TestAppContext) {
    use gpui_kit::NavigationDirection::{Back, Forward};
    use view_wire::methods::Navigation;
    let (app, key, view, mut native) = console(cx);
    let (_, handle, apart) = pop_out(&app, key, &view, &mut native);
    let mut own = VisualTestContext::from_window(handle, &native);
    let desk = own.update(|_, cx| apart.read(cx).desk.clone());
    let list = Navigation::Replace(b"list".to_vec());
    let page = Navigation::Visit(b"page/7".to_vec());
    desk.update(&mut own, |desk, cx| {
        let seat = desk.get().panes[0].instance;
        for step in [list, page] {
            desk.navigate(seat, step, cx);
        }
    });
    settle(&mut own);
    for (toward, is_on_the_page) in [(Back, false), (Forward, true), (Back, false)] {
        presses_side_button(toward, &mut own);
        let leads_back = desk.read_with(&own, |desk, _| {
            desk.leads_back_from(desk.get().panes[0].instance)
        });
        assert_eq!(leads_back, is_on_the_page, "{toward:?}");
    }
}

const ALL_OVERLAYS: [Overlay; 7] = [
    Overlay::Spotlight,
    Overlay::Approve,
    Overlay::Settings(SettingsPage::Appearance),
    Overlay::Network,
    Overlay::Menu(Popover::Node),
    Overlay::Menu(Popover::Account),
    Overlay::Menu(Popover::Notifications),
];

/// ⌘K opens and closes Spotlight; Escape closes whatever is open, and a
/// click on its backdrop does too.
#[gpui_kit::test]
fn command_k_toggles_spotlight_and_escape_closes_any_overlay(cx: &mut TestAppContext) {
    let (_, _, view, mut native) = console(cx);
    let open = |native: &mut VisualTestContext| open_now(&view, native);
    key(&mut native, "secondary-k");
    assert_eq!(open(&mut native), Some(Overlay::Spotlight));
    key(&mut native, "secondary-k");
    assert_eq!(open(&mut native), None);
    for overlay in ALL_OVERLAYS {
        show(&view, Some(overlay), &mut native);
        key(&mut native, "escape");
        assert_eq!(open(&mut native), None, "Escape left {overlay:?} open");
        // a click outside its card, low on the window: on its backdrop
        show(&view, Some(overlay), &mut native);
        native.update(|window, cx| {
            draw(window, cx);
        });
        native.simulate_click(
            gpui_kit::point(px(640.), px(790.)),
            gpui_kit::Modifiers::none(),
        );
        assert_eq!(
            open(&mut native),
            None,
            "its backdrop left {overlay:?} open"
        );
    }
}

/// What had the keys before something opened over the desk has them again
/// once it closes, however it closed: typing carries on where it was.
#[gpui_kit::test]
fn closing_an_overlay_gives_the_keys_back_to_what_had_them(cx: &mut TestAppContext) {
    let (_, _, view, mut native) = console(cx);
    let focused = |native: &mut VisualTestContext| native.update(|window, cx| window.focused(cx));
    key(&mut native, "tab");
    let before = focused(&mut native);
    assert!(before.is_some());
    key(&mut native, "secondary-k");
    native.run_until_parked();
    assert_ne!(
        focused(&mut native),
        before,
        "Spotlight's field takes the keys"
    );
    key(&mut native, "escape");
    native.run_until_parked();
    native.update(|window, cx| {
        draw(window, cx);
    });
    assert_eq!(focused(&mut native), before, "Escape");
    // a bar menu, closed by a click outside or a pick
    show(&view, Some(Overlay::Menu(Popover::Node)), &mut native);
    native.update(|window, cx| {
        draw(window, cx);
    });
    show(&view, None, &mut native);
    native.run_until_parked();
    native.update(|window, cx| {
        draw(window, cx);
    });
    assert_eq!(focused(&mut native), before, "a menu");
}

/// The window in front is the model's active program, however it got
/// there, and a window's own change asks nothing back of the desk.
#[gpui_kit::test]
fn the_focused_window_is_the_active_program(cx: &mut TestAppContext) {
    let (app, _, view, mut native) = console(cx);
    native.update(|window, cx| {
        draw(window, cx);
    });
    native.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.pane_message(PaneMessage::Another("pane-ax-other".into()), window, cx)
        })
    });
    assert_eq!(active(&app, &native), Some("pane-ax-other"));
    native.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.pane_message(PaneMessage::Focus(0), window, cx)
        })
    });
    assert_eq!(active(&app, &native), Some("pane-ax-test"));
    key(&mut native, "secondary-2");
    assert_eq!(active(&app, &native), Some("pane-ax-other"));
    // a pick (Spotlight's) lands on the console's desk
    select_view(&app, "pane-ax-test", &mut native);
    native.update(|window, cx| {
        draw(window, cx);
    });
    assert_eq!(panes(&mut native, &view), (2, 0));
    assert_eq!(active(&app, &native), Some("pane-ax-test"));
}

/// A window that comes to the front (⌘N, ⌘W, ⌘1…9, ⌃Tab) has the keys:
/// what had them in it before, else its first control, else the window
/// itself — never the root, where typing goes nowhere.
#[gpui_kit::test]
fn a_window_brought_to_the_front_has_the_keys(cx: &mut TestAppContext) {
    let (_, _, view, mut native) = console(cx);
    let focused = |native: &mut VisualTestContext| native.update(|window, cx| window.focused(cx));
    key(&mut native, "secondary-n");
    assert!(in_front(&mut native, &view), "⌘N: the new window");
    key(&mut native, "secondary-1");
    assert!(in_front(&mut native, &view), "⌘1");
    let first = focused(&mut native);
    key(&mut native, "ctrl-tab");
    assert!(in_front(&mut native, &view), "⌃Tab");
    assert_ne!(focused(&mut native), first);
    key(&mut native, "secondary-w");
    assert_eq!(panes(&mut native, &view), (1, 0));
    assert_eq!(focused(&mut native), first, "⌘W: back to what had them");
}

/// The window in front has the keys, somewhere in its own box.
pub(super) fn in_front(native: &mut VisualTestContext, view: &Entity<WindowRoot>) -> bool {
    native.update(|window, cx| {
        let view = view.read(cx);
        let layout = view.layout(cx);
        let instance = layout.panes[layout.focused()].instance;
        view.panes.read(cx).pane_keys[&instance]
            .0
            .contains_focused(window, cx)
    })
}

/// Draws until the deferred focus moves have landed.
pub(super) fn settle(native: &mut VisualTestContext) {
    for _ in 0..3 {
        native.update(|window, cx| {
            draw(window, cx);
        });
        native.run_until_parked();
    }
}

/// A window the model brings to the front, not the desk's keys, has the
/// keys too: Help from ⌘/, the Help menu or the empty desk's button.
#[gpui_kit::test]
fn help_the_model_opens_has_the_keys(cx: &mut TestAppContext) {
    let (app, _, view, mut native) = console(cx);
    settle(&mut native);
    open_help(&app, &mut native);
    settle(&mut native);
    assert_eq!(panes(&mut native, &view), (2, 1));
    assert!(
        in_front(&mut native, &view),
        "the keys stayed out of Help: focused = {:?}",
        native.update(|window, cx| window.focused(cx))
    );
}

/// A dialog over the desk keeps the keys from a window the model opens
/// behind it (Help from the app's menu while Settings is open); that
/// window has them once the dialog closes.
#[gpui_kit::test]
fn a_dialog_keeps_the_keys_until_it_closes(cx: &mut TestAppContext) {
    let (app, _, view, mut native) = console(cx);
    settle(&mut native);
    show(
        &view,
        Some(Overlay::Settings(SettingsPage::Appearance)),
        &mut native,
    );
    settle(&mut native);
    open_help(&app, &mut native);
    settle(&mut native);
    assert_eq!(panes(&mut native, &view), (2, 1));
    native.update(|window, cx| {
        assert!(
            view.read(cx)
                .dialogs()
                .read(cx)
                .modal
                .contains_focused(window, cx),
            "Help took the keys from Settings"
        )
    });
    show(&view, None, &mut native);
    settle(&mut native);
    assert!(in_front(&mut native, &view), "Settings closed");
}

/// A program Spotlight or a menu picks comes to the front with the keys,
/// not the window it was picked over.
#[gpui_kit::test]
fn a_view_the_model_selects_has_the_keys(cx: &mut TestAppContext) {
    let (app, _, view, mut native) = console(cx);
    native.update(|window, cx| {
        draw(window, cx);
        view.update(cx, |view, cx| {
            view.pane_message(PaneMessage::Another("pane-ax-other".into()), window, cx)
        })
    });
    settle(&mut native);
    assert!(in_front(&mut native, &view), "the split has the keys");
    select_view(&app, "pane-ax-test", &mut native);
    settle(&mut native);
    assert_eq!(panes(&mut native, &view), (2, 0));
    assert!(in_front(&mut native, &view), "SelectView");
    // picked in Spotlight: it closes, and the keys go to the pick, not
    // back to what had them when it opened
    key(&mut native, "secondary-k");
    settle(&mut native);
    run_spot(&view, Spot::Open("pane-ax-other"), &mut native);
    settle(&mut native);
    assert_eq!(panes(&mut native, &view), (2, 1));
    assert!(in_front(&mut native, &view), "Spotlight");
}

/// A dialog on a scrim is modal: Tab and Shift+Tab go round its controls
/// and never reach the bar behind it.
#[gpui_kit::test]
fn tab_stays_in_a_modal_dialog(cx: &mut TestAppContext) {
    let (_, _, view, mut native) = console(cx);
    show(
        &view,
        Some(Overlay::Settings(SettingsPage::Appearance)),
        &mut native,
    );
    native.update(|window, cx| {
        draw(window, cx);
    });
    let mut seen = Vec::new();
    for stroke in ["tab"; 12].into_iter().chain(["shift-tab"; 12]) {
        key(&mut native, stroke);
        native.update(|window, cx| {
            assert!(
                view.read(cx)
                    .dialogs()
                    .read(cx)
                    .modal
                    .contains_focused(window, cx),
                "{stroke} left Settings"
            );
            let now = window.focused(cx);
            if !seen.contains(&now) {
                seen.push(now);
            }
        });
    }
    assert!(seen.len() > 2, "Tab went round Settings' controls");
}

/// Settings moves by its title strip: a drag there carries the dialog by
/// the drag's delta, and it opens there again; a press on its close or on
/// a page in its nav carries nothing. However far it is dragged, or however
/// the window is sized under it, the whole dialog stays inside the window,
/// and the next drag carries it on from where it shows.
#[gpui_kit::test]
fn settings_moves_by_its_title_strip_and_stays_inside(cx: &mut TestAppContext) {
    let (_, _, view, mut native) = console(cx);
    let settings = Some(Overlay::Settings(SettingsPage::Appearance));
    show(&view, settings, &mut native);
    settle(&mut native);
    let card = |native: &mut VisualTestContext| {
        native.update(draw);
        super::layers::tests::edges(native, "settings-window").map(i64::from)
    };
    // on the strip, clear of its close
    let strip = |[x0, y0, ..]: [i64; 4]| ((x0 + 200) as f32, (y0 + 17) as f32);
    let centre = |[x0, y0, x1, y1]: [i64; 4]| (((x0 + x1) / 2) as f32, ((y0 + y1) / 2) as f32);
    let [x0, y0, x1, y1] = card(&mut native);
    let from = strip([x0, y0, x1, y1]);
    drag(&mut native, from, (from.0 - 100., from.1 - 40.));
    let moved = card(&mut native);
    assert_eq!(
        moved,
        [x0 - 100, y0 - 40, x1 - 100, y1 - 40],
        "moved by the drag"
    );
    for handle in ["settings-close", "settings/notifications"] {
        let at = centre(bounds(&mut native, handle));
        drag(&mut native, at, (at.0 - 300., at.1 + 100.));
        assert_eq!(
            card(&mut native),
            moved,
            "a press on {handle} moved Settings"
        );
    }
    show(&view, None, &mut native);
    show(&view, settings, &mut native);
    settle(&mut native);
    assert_eq!(card(&mut native), moved, "reopened where it was put");
    // past the top left: 12px inside the scrim's corner, as far as it goes
    drag(&mut native, strip(moved), (-5000., -5000.));
    let [x0, y0, ..] = card(&mut native);
    assert_eq!([x0, y0], [DESK_AT.0 as i64 + 12, DESK_AT.1 as i64 + 12]);
    // a taller window, past the bottom right: the whole dialog 12px
    // inside that corner, its body too
    let (width, height) = layers::tests::WINDOW;
    native.simulate_resize(size(px(width), px(height + 100.)));
    settle(&mut native);
    let from = strip(card(&mut native));
    drag(&mut native, from, (5000., 5000.));
    let [.., x1, y1] = card(&mut native);
    assert_eq!([x1, y1], [width as i64 - 12, (height + 100.) as i64 - 12]);
    // the window shrunk under it: still whole inside
    native.simulate_resize(size(px(width - 100.), px(height)));
    settle(&mut native);
    let [x0, _, x1, y1] = card(&mut native);
    assert_eq!([x1, y1], [(width - 100.) as i64 - 12, height as i64 - 12]);
    let from = strip(card(&mut native));
    drag(&mut native, from, (from.0 - 100., from.1));
    assert_eq!(
        card(&mut native)[0],
        x0 - 100,
        "carried on from where it shows"
    );
}

#[gpui_kit::test]
fn settings_is_one_flat_list_of_pages(cx: &mut TestAppContext) {
    let (_, _, view, mut native) = console(cx);
    show(
        &view,
        Some(Overlay::Settings(SettingsPage::Appearance)),
        &mut native,
    );
    settle(&mut native);
    let nodes = native.update(draw);
    let nodes = nodes.as_array().unwrap();
    let node = |id: &str| {
        nodes
            .iter()
            .find(|node| node["id"].as_str().is_some_and(|at| at.ends_with(id)))
            .unwrap_or_else(|| panic!("no {id}: {nodes:?}"))
    };
    let grouped = (nodes.iter())
        .any(|node| (node["id"].as_str()).is_some_and(|id| id.contains("settings-group/")));
    assert!(!grouped, "Settings has no group headings: {nodes:?}");
    for page in ["settings/appearance", "settings/networks"] {
        assert_eq!(node(page)["role"], "Tab", "{page} stays a page");
    }
}

#[gpui_kit::test]
fn camera_and_mic_is_in_the_menu_while_a_view_of_this_network_is_allowed_one(
    cx: &mut TestAppContext,
) {
    use ducktape_host::runtime::devices::{Device, Grantee, grants};
    cx.executor().allow_parking();
    let (app, _, view, mut native) = console(cx);
    let chain = (app.session).read_with(&native, |session, _| session.get().chain.clone());
    let allow = |chain: &str, native: &mut VisualTestContext| {
        let huddle = Grantee {
            chain: chain.to_owned(),
            program: "huddle".into(),
        };
        grants().allow(&huddle, &[Device::Microphone].into());
        native.run_until_parked();
    };
    let menu = |native: &mut VisualTestContext| -> Vec<(String, serde_json::Value)> {
        settle(native);
        let nodes = native.update(draw);
        let pages = nodes.as_array().unwrap().iter();
        pages
            .filter(|node| node["role"] == "Tab")
            .filter_map(|node| Some((node["id"].as_str()?.to_owned(), node["bounds"].clone())))
            .filter(|(id, _)| id.starts_with("console:settings/"))
            .collect()
    };
    let lists_it = |menu: &[(String, serde_json::Value)]| {
        menu.iter().any(|(id, _)| id == "console:settings/devices")
    };
    let click = |id: &str, native: &mut VisualTestContext| {
        let [x0, y0, x1, y1] = bounds(native, id).map(|edge| edge as f32);
        let centre = gpui_kit::point(px((x0 + x1) / 2.), px((y0 + y1) / 2.));
        native.simulate_click(centre, Default::default());
        settle(native);
    };
    let appearance = Some(Overlay::Settings(SettingsPage::Appearance));
    show(&view, appearance, &mut native);
    assert!(!lists_it(&menu(&mut native)), "a page with nothing on it");
    allow("elsewhere#1", &mut native);
    assert!(
        !lists_it(&menu(&mut native)),
        "another network's view is not on this one's page"
    );
    allow(&chain, &mut native);
    let listed = menu(&mut native);
    assert!(lists_it(&listed));

    click("settings/devices", &mut native);
    click("devices/huddle/remove", &mut native);
    assert_eq!(grants().listed().len(), 1, "only elsewhere's is left");
    assert_eq!(
        open_now(&view, &mut native),
        Some(Overlay::Settings(SettingsPage::Devices))
    );
    assert_eq!(menu(&mut native), listed, "the menu moved as it was used");
    click("settings/about", &mut native);
    assert_eq!(menu(&mut native), listed, "the menu moved as it was used");

    click("settings-close", &mut native);
    assert_eq!(open_now(&view, &mut native), None);
    show(&view, appearance, &mut native);
    assert!(!lists_it(&menu(&mut native)));
}

/// An empty window's field has the keys as soon as the window opens: what
/// is typed narrows the programs, ↓ picks the next, Enter opens it there.
#[gpui_kit::test]
fn an_empty_window_opens_what_its_field_finds(cx: &mut TestAppContext) {
    let (app, _, view, mut native) = console(cx);
    for program in ["cmdtest-alpha", "cmdtest-beta"] {
        crate::runtime::seat_compiled_for_test(&app.net.network, program, program, "");
    }
    let roster = crate::runtime::Roster::listing(&["cmdtest-alpha", "cmdtest-beta"]);
    app.rail
        .update(&mut native, |rail, cx| rail.read_off(roster, cx));
    native.update(|window, cx| {
        draw(window, cx);
        window.dispatch_action(Box::new(keys::NewWindow), cx);
    });
    native.update(|window, cx| {
        draw(window, cx);
    });
    native.update(|window, cx| {
        draw(window, cx);
    });
    native.simulate_input("cmdtest");
    native.simulate_keystrokes("down enter");
    native.update(|window, cx| {
        draw(window, cx);
        let layout = view.read(cx).layout(cx);
        assert_eq!(layout.panes[1].program(), Some("cmdtest-beta"));
    });
}

/// ⌘T opens a tab in the window with the keys, of a split too, whose field has them at once, and ⌘W
/// takes it away and leaves the window as it was.
#[gpui_kit::test]
fn a_new_tab_opens_where_the_keys_are_and_closes_back_to_the_tab_before(cx: &mut TestAppContext) {
    let (_, _, view, mut native) = console(cx);
    side_by_side(&view, &mut native);
    for window_with_the_keys in ["secondary-1", "secondary-2"] {
        key(&mut native, window_with_the_keys);
        settle(&mut native);
        let before = native.update(|_, cx| view.read(cx).layout(cx));
        let held = native.update(|window, cx| window.focused(cx));

        key(&mut native, "secondary-t");
        settle(&mut native);
        let opened = native.update(|_, cx| view.read(cx).layout(cx));
        assert!(opened.panes[opened.focused()].is_empty());
        assert_eq!(
            opened.shown().len(),
            before.shown().len(),
            "a split of its own"
        );
        assert_eq!(strip_tabs(&view, &mut native).len(), 2);
        native.simulate_input("zebra");
        let shown = drawn(&mut native);
        assert!(named(&shown, "Search everything for “zebra”"), "{shown:?}");

        key(&mut native, "secondary-w");
        settle(&mut native);
        let after = native.update(|_, cx| view.read(cx).layout(cx));
        assert_eq!(
            (after.shown(), after.focused()),
            (before.shown(), before.focused())
        );
        assert_eq!(native.update(|window, cx| window.focused(cx)), held);
    }
}

/// What no program is called is looked for everywhere: Search opens with what was typed, and goes on from it.
#[gpui_kit::test]
fn a_new_tab_hands_what_is_typed_in_it_on_to_search(cx: &mut TestAppContext) {
    let (app, _, view, mut native) = console(cx);
    key(&mut native, "secondary-t");
    settle(&mut native);
    native.simulate_input("zebr");
    native.simulate_keystrokes("enter");
    settle(&mut native);
    assert_eq!(open_now(&view, &mut native), Some(Overlay::Spotlight));
    native.simulate_input("a");
    let searched = app.windows.read_with(&native, |windows, cx| {
        windows.spotlight().read(cx).get().query.clone()
    });
    assert_eq!(searched, "zebra");
}

/// The keys given to what is not drawn, and given so again before the next frame, are lost with nobody told.
#[gpui_kit::test]
fn a_shortcut_is_heard_while_nothing_drawn_has_the_keys(cx: &mut TestAppContext) {
    let (_, _, view, mut native) = console(cx);
    key(&mut native, "secondary-t");
    settle(&mut native);
    native.update(|window, cx| {
        let nowhere = [cx.focus_handle(), cx.focus_handle()];
        window.focus(&nowhere[0], cx);
        ducktape_host::render::draw_frame(window, cx);
        window.focus(&nowhere[1], cx);
    });
    settle(&mut native);
    assert!(
        !in_front(&mut native, &view),
        "something drawn has the keys"
    );
    key(&mut native, "secondary-w");
    assert_eq!(panes(&mut native, &view), (1, 0));
}

/// A view can take away the field one types in as it draws again, and the keys go to what stands around it.
/// ⌘W closes the tab at each moment of that.
#[gpui_kit::test]
fn command_w_closes_the_tab_as_its_view_takes_away_the_field_typed_in(cx: &mut TestAppContext) {
    const PROGRAM: &str = "pane-field-goes-view";
    let (app, _, view, mut native) = console(cx);
    let draws = |node| crate::runtime::seat_drawing_for_test(&app.net.network, PROGRAM, 400, node);
    let close =
        gpui_kit::Keystroke::parse_with_os("secondary-w", crate::shell::keys::os()).unwrap();
    for frames_since in 0..4 {
        draws(a_views_field("message"));
        pane(&view, PaneMessage::Another(PROGRAM.into()), &mut native);
        settle(&mut native);
        native.simulate_input("half a wo");
        let typed_in = native.update(|window, cx| window.focused(cx));
        draws(line("an agent works"));
        for _ in 0..frames_since {
            frame(&mut native);
        }
        if frames_since == 3 {
            let has_the_keys = native.update(|window, cx| window.focused(cx));
            assert!(typed_in.is_some() && has_the_keys != typed_in);
        }
        native.update(|window, cx| window.dispatch_keystroke(close.clone(), cx));
        settle(&mut native);
        assert_eq!(
            panes(&mut native, &view),
            (1, 0),
            "{frames_since} frames since"
        );
    }
}

/// ⌘/ opens Help in a window of its own: the app draws it, with no program
/// mounted behind it and no pop-out, since nothing there could leave.
#[gpui_kit::test]
fn help_opens_in_a_window_the_app_draws(cx: &mut TestAppContext) {
    let (app, _, view, mut native) = console(cx);
    native.update(|window, cx| {
        draw(window, cx);
        window.dispatch_action(Box::new(keys::OpenHelp), cx);
    });
    let nodes = native.update(draw);
    native.update(|_, cx| {
        let layout = view.read(cx).layout(cx);
        let index = layout
            .panes
            .iter()
            .position(|pane| pane.content == layout::Content::Help)
            .expect("help opened");
        let instance = layout.panes[index].instance;
        assert!(app.seats.read(cx).seat(instance).is_none());
        let ids: Vec<&str> = nodes
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|node| node["id"].as_str())
            .collect();
        assert!(ids.contains(&"console:help/page"), "{ids:?}");
        assert_eq!(layout.focused(), index);
    });
    press_front("more", &view, &mut native);
    let menu = ids(&native.update(draw));
    assert!(menu.iter().any(|id| id.ends_with("/another")), "{menu:?}");
    assert!(!menu.iter().any(|id| id.ends_with("/popout")), "{menu:?}");
}

/// The window with the keys on the right of the desk, as narrow as it goes.
fn narrowed(view: &Entity<WindowRoot>, native: &mut VisualTestContext) -> f32 {
    pane(view, PaneMessage::Carry(layout::Side::Right), native);
    native.update(|_, cx| {
        let desk = view.read(cx).desk.clone();
        desk.update(cx, |desk, cx| desk.move_line(0, f32::MAX, cx));
    });
    settle(native);
    let layout = native.update(|_, cx| view.read(cx).layout(cx));
    let wide = layout.frame(layout.focused()).map(|frame| frame.w);
    assert_eq!(wide, Some(layout::MIN_WIDTH));
    layout::MIN_WIDTH
}

#[gpui_kit::test]
fn a_narrow_help_window_is_read_without_scrolling_sideways(cx: &mut TestAppContext) {
    let (app, _, view, mut native) = console(cx);
    native.simulate_resize(size(px(2560.), px(1600.)));
    settle(&mut native);
    open_help(&app, &mut native);
    settle(&mut native);
    let mut rows = 0;
    for letters in [1., 2.] {
        native.simulate_text_scale_factor(letters);
        settle(&mut native);
        let wide = narrowed(&view, &mut native);
        let nodes = native.update(draw);
        let nodes = nodes.as_array().expect("what the desk draws");
        let page = (nodes.iter().find(|node| node["id"] == "console:help/page")).expect("help");
        let [left, right] = [0, 2].map(|edge| page["bounds"][edge].as_f64().expect("an edge"));
        assert!(
            right - left <= f64::from(wide),
            "{page}, the letters {letters} times the usual"
        );
        let within = nodes.iter().filter(|node| {
            let at = node["at"].as_str().unwrap_or_default();
            at.split('.').any(|part| part == "help/page")
        });
        for node in within {
            assert!(
                node["bounds"][2].as_f64() <= Some(right),
                "{node}, the letters {letters} times the usual"
            );
        }
        for key in nodes {
            let id = key["id"].as_str().unwrap_or_default();
            let Some(row) = id.strip_suffix("/chord") else {
                continue;
            };
            let what = nodes.iter().find(|node| node["id"] == row);
            let what = what.expect("what the key does");
            assert_eq!(what["bounds"][1], key["bounds"][1], "{what}");
            rows += 1;
        }
    }
    assert!(rows > 0, "no key was seen");
}

/// A window opened before its view came says so once the view draws (`Intent::Seated`).
#[gpui_kit::test]
fn a_view_that_draws_says_it_is_seated(cx: &mut TestAppContext) {
    const PROGRAM: &str = "pane-seated-view";
    let (app, _, view, mut native) = console(cx);
    native.update(|window, cx| {
        draw(window, cx);
    });
    pane(&view, PaneMessage::Select(PROGRAM), &mut native);
    let tab = native.update(|_, cx| {
        let instance = view.read(cx).layout(cx).panes[0].instance;
        app.seats
            .read(cx)
            .seat(instance)
            .expect("a seat for the pane")
    });
    let said = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let _heard = native.update(|_, cx| {
        let said = said.clone();
        cx.subscribe(&tab, move |_, turn: &crate::runtime::Turn, _| {
            said.borrow_mut().extend(turn.0.iter().cloned())
        })
    });
    crate::runtime::seat_for_test(&app.net.network, PROGRAM, 1000);
    native.update(|window, cx| {
        draw(window, cx);
    });
    native.run_until_parked();
    assert!(
        said.borrow().contains(&crate::runtime::Intent::Seated),
        "{:?}",
        said.borrow()
    );
}

/// A view says how narrow it can be used as it comes, and its pane is that wide from then on: the one
/// beside it makes room.
#[gpui_kit::test]
fn a_view_that_needs_more_than_its_half_has_it_as_it_comes(cx: &mut TestAppContext) {
    const PROGRAM: &str = "pane-wide-view";
    let (app, _, view, mut native) = console(cx);
    pane(&view, PaneMessage::Select(PROGRAM), &mut native);
    pane(&view, PaneMessage::Carry(layout::Side::Left), &mut native);
    settle(&mut native);
    let [x0, y0, x1, y1] = pane_box(&mut native, 0);
    assert!(x1 - x0 < 600, "half the desk is less than it needs");
    crate::runtime::seat_for_test(&app.net.network, PROGRAM, 600);
    settle(&mut native);
    assert_eq!(pane_box(&mut native, 0), [x0, y0, x0 + 600, y1]);
    assert_eq!(pane_box(&mut native, 1)[0], x0 + 601);
}

/// A window narrower than its view can be used shows the rest of the view when it is scrolled sideways,
/// as far as the view goes and never by a wheel turned down; wide again, it shows the view whole.
#[gpui_kit::test]
fn a_view_wider_than_the_window_is_reached_by_scrolling_sideways(cx: &mut TestAppContext) {
    const PROGRAM: &str = "pane-wider-than-the-window";
    const NEEDS: f32 = 560.;
    const NARROW: f32 = layers::NETWORK_RAIL + 400.;
    let (app, _, view, mut native) = console(cx);
    let words = line("a line");
    crate::runtime::seat_drawing_for_test(&app.net.network, PROGRAM, NEEDS as u32, words);
    pane(&view, PaneMessage::Select(PROGRAM), &mut native);
    let (wide, height) = layers::tests::WINDOW;
    let resized = |width: f32, native: &mut VisualTestContext| {
        native.simulate_resize(size(px(width), px(height)));
        settle(native);
    };
    let sides = |native: &mut VisualTestContext| {
        let [left, _, right, _] = layers::tests::edges(native, "seat/pane-wider-than-the-window");
        (left as f32, right as f32)
    };
    let scrolled = |x: f32, y: f32, native: &mut VisualTestContext| {
        let position = gpui_kit::point(px(NARROW / 2.), px(height / 2.));
        native.simulate_event(gpui_kit::MouseMoveEvent {
            position,
            pressed_button: None,
            modifiers: Default::default(),
        });
        frame(native);
        native.simulate_event(gpui_kit::ScrollEvent {
            position,
            delta: gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(x), px(y))),
            ..Default::default()
        });
        settle(native);
    };
    let start = (layers::NETWORK_RAIL, layers::NETWORK_RAIL + NEEDS);
    resized(NARROW, &mut native);
    assert_eq!(sides(&mut native), start);
    scrolled(0., -60., &mut native);
    assert_eq!(sides(&mut native), start, "a wheel turned down");
    scrolled(-60., 0., &mut native);
    assert_eq!(sides(&mut native), (start.0 - 60., start.1 - 60.));
    scrolled(-1000., 0., &mut native);
    assert_eq!(
        sides(&mut native),
        (NARROW - NEEDS, NARROW),
        "its right end"
    );
    resized(wide, &mut native);
    assert_eq!(sides(&mut native), (DESK_AT.0, wide));
}

/// What came to nothing in a pane, where its view hears nothing of it (a folder dropped on it), stands
/// in the app's own notice.
#[gpui_kit::test]
fn a_failure_in_a_pane_stands_in_the_apps_notice(cx: &mut TestAppContext) {
    use crate::runtime::{Intent, Turn};
    let (app, _, view, mut native) = console(cx);
    pane(&view, PaneMessage::Select("pane-failure"), &mut native);
    let why = ducktape_host::locale::Phrase::as_is("Photos is a folder.");
    native.update(|_, cx| {
        let instance = view.read(cx).layout(cx).panes[0].instance;
        let tab = app.seats.read(cx).seat(instance).expect("a seat");
        tab.update(cx, |_, cx| cx.emit(Turn(vec![Intent::Failed(why.clone())])));
    });
    native.run_until_parked();
    native.update(|_, cx| assert_eq!(app.toast.read(cx).standing(), &why));
}

/// A window redraws for whatever moved around its panes (a menu, the bar,
/// the toast). With nothing in the pane changed that redraw must not
/// render a seated view's tree again: the counts of
/// `GET /perf`, with no `draw` helper here (its `activate_a11y` refreshes
/// the window: every cache misses once). Times are flaky under the test scheduler; counts are not.
#[gpui_kit::test]
fn a_desk_redraw_with_nothing_changed_renders_no_view_tree(cx: &mut TestAppContext) {
    const PROGRAM: &str = "pane-desk-redraw-view";
    let _on = crate::perf::on_for_test();
    let (app, key, view, mut native) = console(cx);
    frame(&mut native);
    pane(&view, PaneMessage::Select(PROGRAM), &mut native);
    crate::runtime::seat_drawing_for_test(&app.net.network, PROGRAM, 400, line("a line"));
    for _ in 0..8 {
        frame(&mut native);
    }
    let settled = tree_renders(PROGRAM);
    assert!(settled > 0, "the view drew its tree once");
    let desk = window_count(key, "renders");
    for _ in 0..3 {
        view.update(&mut native, |_, cx| cx.notify());
        for _ in 0..3 {
            frame(&mut native);
        }
    }
    assert!(
        window_count(key, "renders") >= desk + 3,
        "the desk drew again"
    );
    assert_eq!(
        tree_renders(PROGRAM),
        settled,
        "a redraw of the desk rendered the view's tree again"
    );
}

/// A window's count under `stage` in the perf registry.
pub(super) fn window_count(key: WindowKey, stage: &str) -> u64 {
    crate::perf::snapshot(false)["windows"][key.0.to_string()][stage]
        .as_u64()
        .unwrap_or(0)
}

/// A modifier key going down or up changes nothing on screen, so it draws
/// no frame.
#[gpui_kit::test]
fn a_modifier_press_draws_no_frame(cx: &mut TestAppContext) {
    let _on = crate::perf::on_for_test();
    let (_, key, _, mut native) = console(cx);
    native.run_until_parked();
    let still = window_count(key, "renders");
    assert!(still > 0, "the window never drew");
    for modifiers in [gpui_kit::Modifiers::control(), gpui_kit::Modifiers::none()] {
        native.simulate_modifiers_change(modifiers);
        native.run_until_parked();
    }
    assert_eq!(
        window_count(key, "renders"),
        still,
        "a modifier key drew the window"
    );
}

/// A Help window brought to the front keeps the keys in its own box: it
/// draws no finder field, so nothing off-screen may take them.
#[gpui_kit::test]
fn a_help_window_in_front_keeps_the_keys_in_its_box(cx: &mut TestAppContext) {
    let (_, _, view, mut native) = console(cx);
    native.update(|window, cx| {
        draw(window, cx);
        window.dispatch_action(Box::new(keys::OpenHelp), cx);
    });
    let index = native.update(|window, cx| {
        draw(window, cx);
        let layout = view.read(cx).layout(cx);
        layout
            .panes
            .iter()
            .position(|pane| pane.content == layout::Content::Help)
            .expect("help opened")
    });
    // brought to the front by a desk key, as the other windows are
    key(&mut native, "secondary-1");
    key(&mut native, &format!("secondary-{}", index + 1));
    // one draw restores the focus, the next sees where it landed
    for _ in 0..3 {
        native.update(|window, cx| {
            draw(window, cx);
        });
        native.run_until_parked();
    }
    native.update(|window, cx| {
        let view = view.read(cx);
        let layout = view.layout(cx);
        assert_eq!(layout.focused(), index, "Help is in front");
        let own = view.panes.read(cx).pane_keys[&layout.panes[index].instance]
            .0
            .clone();
        assert!(
            own.contains_focused(window, cx),
            "the keys left the Help window: focused = {:?}",
            window.focused(cx)
        );
    });
}

/// The colour seen at a point of the window, of what is filled there.
fn seen_at(native: &mut VisualTestContext, (x, y): (f32, f32)) -> Option<gpui_kit::Hsla> {
    let (quads, scale) = native.update(|window, _| (window.painted_quads(), window.scale_factor()));
    let at = gpui_kit::point(px(x), px(y)).scale(scale);
    let there = quads.iter().rev().filter(|quad| {
        let seen = quad.bounds.intersect(&quad.content_mask.bounds);
        seen.contains(&at)
    });
    let mut filled = there.filter_map(|quad| quad.background.as_solid());
    filled.find(|colour| colour.a > 0.)
}

/// What is seen `within` pixels of the middle of each side of a box: left, top, right and bottom.
fn seen_on_the_sides(
    [x0, y0, x1, y1]: [i64; 4],
    within: f32,
    native: &mut VisualTestContext,
) -> [Option<gpui_kit::Hsla>; 4] {
    let [x0, y0, x1, y1] = [x0, y0, x1, y1].map(|edge| edge as f32);
    let (x, y) = ((x0 + x1) / 2., (y0 + y1) / 2.);
    let sides = [
        (x0 + within, y),
        (x, y0 + within),
        (x1 - within, y),
        (x, y1 - within),
    ];
    sides.map(|at| seen_at(native, at))
}

/// A line in the accent a person picked goes all round the window with the keys, on the line it shares with the
/// other, and over to that one as the keys go, moving neither. Where only one window shows, none is drawn.
#[gpui_kit::test]
fn a_line_in_the_accent_goes_round_the_window_with_the_keys(cx: &mut TestAppContext) {
    let (app, _, view, mut native) = console(cx);
    let ink = native.update(|_, cx| {
        let blue = design::Look {
            accent: design::look::Accent::Blue,
            ..design::Look::default()
        };
        ducktape_host::theme::choose(blue, cx);
        ink::Ink::of(blue, app.prefs.read(cx).get().dark())
    });
    side_by_side(&view, &mut native);
    let [left, right] = [0, 1].map(|index| pane_box(&mut native, index));
    let with_the_line = [
        [left[0], left[1], left[2] + 1, left[3]],
        [right[0] - 1, right[1], right[2], right[3]],
    ];
    let lit = |edges, within, native: &mut VisualTestContext| {
        seen_on_the_sides(edges, within, native).map(|seen| seen == Some(ink.accent))
    };
    assert_eq!(lit(with_the_line[1], 0.5, &mut native), [true; 4]);
    assert_eq!(
        lit(with_the_line[1], 1.5, &mut native),
        [false; 4],
        "one thick"
    );
    assert_eq!(lit(left, 0.5, &mut native), [false; 4], "the other window");
    pane(&view, PaneMessage::Focus(0), &mut native);
    settle(&mut native);
    assert_eq!(lit(with_the_line[0], 0.5, &mut native), [true; 4]);
    assert_eq!(lit(right, 0.5, &mut native), [false; 4], "the keys left it");
    assert_eq!(
        [0, 1].map(|index| pane_box(&mut native, index)),
        [left, right]
    );
    let on_the_line = (left[2] as f32 + 0.5, (left[1] + left[3]) as f32 / 2.);
    native.simulate_mouse_down(
        gpui_kit::point(px(on_the_line.0), px(on_the_line.1)),
        gpui_kit::MouseButton::Left,
        gpui_kit::Modifiers::none(),
    );
    native.update(draw);
    assert_eq!(seen_at(&mut native, on_the_line), Some(ink.ink), "held");
    let_go(&mut native, on_the_line);
    pane(&view, PaneMessage::Alone(0), &mut native);
    settle(&mut native);
    let shown = pane_box(&mut native, 0);
    assert_eq!(lit(shown, 0.5, &mut native), [false; 4], "shown by itself");
}

/// The line between two windows follows the moves that come before the next frame: a quick hand's, or
/// the AX door's drag, which presses, moves and lets go in one go. Let go, it follows no more, and a
/// double press makes the two even again.
#[gpui_kit::test]
fn the_line_between_two_windows_follows_the_pointer_that_took_it(cx: &mut TestAppContext) {
    let (_, _, view, mut native) = console(cx);
    side_by_side(&view, &mut native);
    let split = pane_box(&mut native, 0);
    let line = split[2] as f32 + 0.5;
    drag(&mut native, (line, 400.), (line + 120., 380.));
    let [x0, y0, x1, y1] = split;
    assert_eq!(pane_box(&mut native, 0), [x0, y0, x1 + 120, y1]);
    assert_eq!(pane_box(&mut native, 1)[0], x1 + 121);
    assert!(native.update(|_, cx| view.read(cx).panes.read(cx).line.is_none()));
    native.simulate_event(gpui_kit::MouseDownEvent {
        button: gpui_kit::MouseButton::Left,
        position: gpui_kit::point(px(line + 120.), px(400.)),
        modifiers: gpui_kit::Modifiers::none(),
        click_count: 2,
        first_mouse: false,
    });
    settle(&mut native);
    assert_eq!(pane_box(&mut native, 0), split);
}

/// Tab reaches the line between two windows, and the arrows along its way move it, further with Shift.
#[gpui_kit::test]
fn the_line_between_two_windows_moves_by_the_arrows(cx: &mut TestAppContext) {
    let (_, _, view, mut native) = console(cx);
    side_by_side(&view, &mut native);
    let [x0, y0, x1, y1] = pane_box(&mut native, 0);
    let reached = (0..64).any(|_| {
        native.update(|window, cx| {
            window.focus_next(cx);
            let nodes = draw(window, cx);
            let mut nodes = nodes.as_array().unwrap().iter();
            nodes.any(|node| node["role"] == "Splitter" && node["keys"] == true)
        })
    });
    assert!(reached, "Tab never comes to the line");
    for (stroke, moved) in [("right", 8), ("shift-right", 40), ("up", 40), ("left", 32)] {
        key(&mut native, stroke);
        assert_eq!(
            pane_box(&mut native, 0),
            [x0, y0, x1 + moved, y1],
            "{stroke}"
        );
    }
}

fn chain() -> String {
    let chain = ducklink::ChainId::of("carried", &[0; 32]);
    chain.expect("a name and a genesis").to_string()
}

/// A console whose network lists `programs`, by a name links can be made of.
fn console_listing(
    programs: &[&'static str],
    cx: &mut TestAppContext,
) -> (Entities, WindowKey, Entity<WindowRoot>, VisualTestContext) {
    let mut seed = super::layers::tests::Seed::boot();
    seed.roster = crate::runtime::Roster::listing(programs);
    seed.center = Default::default();
    seed.screen = super::entities::Screen::Desk;
    seed.session.connected = true;
    seed.session.chain = chain();
    super::layers::tests::open_console(seed, cx)
}

fn pointer(native: &mut VisualTestContext, event: impl gpui_kit::InputEvent) {
    native.simulate_event(event);
    frame(native);
}

/// The left button pressed at `from` and moved to `to`, still held.
fn carried(native: &mut VisualTestContext, from: (f32, f32), to: (f32, f32)) {
    native.update(draw);
    let at = |(x, y)| gpui_kit::point(px(x), px(y));
    pointer(
        native,
        gpui_kit::MouseDownEvent {
            position: at(from),
            click_count: 1,
            ..Default::default()
        },
    );
    moved(native, to);
}

fn moved(native: &mut VisualTestContext, to: (f32, f32)) {
    pointer(
        native,
        gpui_kit::MouseMoveEvent {
            position: gpui_kit::point(px(to.0), px(to.1)),
            pressed_button: Some(gpui_kit::MouseButton::Left),
            modifiers: Default::default(),
        },
    );
}

fn let_go(native: &mut VisualTestContext, at: (f32, f32)) {
    pointer(
        native,
        gpui_kit::MouseUpEvent {
            position: gpui_kit::point(px(at.0), px(at.1)),
            click_count: 1,
            ..Default::default()
        },
    );
    settle(native);
}

/// That `place` was shown as far in from each edge of the room `taken` since, and never at one.
fn assert_stood_within(place: [i64; 4], taken: [i64; 4]) {
    let [left, top, right, bottom] = std::array::from_fn(|edge| match edge < 2 {
        true => place[edge] - taken[edge],
        false => taken[edge] - place[edge],
    });
    assert!(
        left > 0 && [top, right, bottom] == [left; 3],
        "{place:?} was shown for {taken:?}"
    );
}

/// The place shown for what is carried, once it stands still.
fn place(native: &mut VisualTestContext) -> Option<[i64; 4]> {
    ducktape_host::frames::deliver(native, std::time::Duration::from_secs(1));
    native.debug_bounds("carried/place")?;
    Some(super::layers::tests::edges(native, "carried/place").map(i64::from))
}

fn programs(native: &mut VisualTestContext, view: &Entity<WindowRoot>) -> Vec<&'static str> {
    native.update(|_, cx| {
        let layout = view.read(cx).layout(cx);
        let shown = layout.shown().into_iter();
        shown
            .map(|index| layout.panes[index].content.word())
            .collect()
    })
}

/// On each side of a window, over its middle and on an empty desk, the place is shown a little in from
/// every edge of the room it stands for, and what is let go there takes that room whole.
#[gpui_kit::test]
fn the_place_shown_stands_in_from_the_edges_of_the_room_taken(cx: &mut TestAppContext) {
    const CARRIED: &str = "tests/carried-all-round";
    const STAYS: &str = "tests/stays-all-round";
    let (app, _, view, mut native) = console_listing(&[STAYS, CARRIED], cx);
    draw_as(&app, DrawnLayout::Bar, &mut native);
    settle(&mut native);
    let slug = crate::runtime::slug(CARRIED);
    let [x0, y0, x1, y1] = bounds(&mut native, &format!("rail/{slug}"));
    let tab = ((x0 + x1) as f32 / 2., (y0 + y1) as f32 / 2.);
    let opened_as_shown = |to: (f32, f32), index: usize, native: &mut VisualTestContext| {
        carried(native, tab, to);
        let shown = place(native).expect("a place is shown for it");
        let_go(native, to);
        let taken = pane_box(native, index);
        assert_stood_within(shown, taken);
        pane(&view, PaneMessage::Close(index), native);
        settle(native);
        taken
    };
    let middle = (layers::tests::WINDOW.0 / 2., layers::tests::WINDOW.1 / 2.);
    let desk = opened_as_shown(middle, 0, &mut native);
    pane(&view, PaneMessage::Select(STAYS), &mut native);
    settle(&mut native);
    assert_eq!(pane_box(&mut native, 0), desk);
    assert_eq!(opened_as_shown(middle, 1, &mut native), desk);
    let [x0, y0, x1, y1] = desk.map(|edge| edge as f32);
    let sides = [
        (x0 + 20., middle.1),
        (middle.0, y0 + layers::STRIP + 20.),
        (x1 - 20., middle.1),
        (middle.0, y1 - 20.),
    ];
    for side in sides {
        assert_ne!(opened_as_shown(side, 1, &mut native), desk, "{side:?}");
    }
}

/// A program's name taken from the bar shows where it would open from the moment it is taken, stands
/// over the half it would have once it is over it, and opens there when let go.
#[gpui_kit::test]
fn a_name_carried_from_the_bar_opens_where_it_is_let_go(cx: &mut TestAppContext) {
    const CARRIED: &str = "tests/carried-from-the-bar";
    let (app, _, view, mut native) = console_listing(&["tests/stays", CARRIED], cx);
    draw_as(&app, DrawnLayout::Bar, &mut native);
    pane(&view, PaneMessage::Select("tests/stays"), &mut native);
    settle(&mut native);
    let slug = crate::runtime::slug(CARRIED);
    let [x0, y0, x1, y1] = bounds(&mut native, &format!("rail/{slug}"));
    let tab = ((x0 + x1) as f32 / 2., (y0 + y1) as f32 / 2.);
    assert_eq!(place(&mut native), None);
    carried(&mut native, tab, (tab.0 + 6., tab.1 + 2.));
    let desk = pane_box(&mut native, 0);
    let rests = place(&mut native).expect("a place is shown as it is taken");
    assert!(
        rests[0] > desk[0] && rests[1] > desk[1] && rests[3] < desk[3],
        "{rests:?} rests inside {desk:?}"
    );
    let right = (layers::tests::WINDOW.0 - 20., 400.);
    moved(&mut native, right);
    let shown = place(&mut native).unwrap();
    let_go(&mut native, right);
    assert_eq!(programs(&mut native, &view), ["tests/stays", CARRIED]);
    assert_stood_within(shown, pane_box(&mut native, 1));
    assert_eq!(place(&mut native), None);
}

/// Let go at once after a quick move, the place shown is still on its way: it does not stay over the
/// other half once the half is taken.
#[gpui_kit::test]
fn a_place_on_its_way_is_shown_no_more_once_what_was_carried_has_landed(cx: &mut TestAppContext) {
    const CARRIED: &str = "tests/carried-quickly";
    let (app, _, view, mut native) = console_listing(&["tests/stood-there", CARRIED], cx);
    draw_as(&app, DrawnLayout::Bar, &mut native);
    pane(&view, PaneMessage::Select("tests/stood-there"), &mut native);
    settle(&mut native);
    let slug = crate::runtime::slug(CARRIED);
    let [x0, y0, x1, y1] = bounds(&mut native, &format!("rail/{slug}"));
    let tab = ((x0 + x1) as f32 / 2., (y0 + y1) as f32 / 2.);
    let top = (
        layers::tests::WINDOW.0 / 2.,
        pane_box(&mut native, 0)[1] as f32 + layers::STRIP + 20.,
    );
    carried(&mut native, tab, top);
    assert!(place(&mut native).is_some());
    let right = (layers::tests::WINDOW.0 - 20., 400.);
    moved(&mut native, right);
    let_go(&mut native, right);
    assert_eq!(programs(&mut native, &view), ["tests/stood-there", CARRIED]);
    let shown = native.debug_bounds("carried/place");
    assert_eq!(shown, None, "a place is shown over the desk still");
}

/// A name let go on a pane's strip is a tab of that pane, over the tabs it has as beside them, and so is
/// a pane carried there by its own strip.
#[gpui_kit::test]
fn what_is_let_go_on_a_panes_strip_is_a_tab_of_that_pane(cx: &mut TestAppContext) {
    const STAYS: &str = "tests/strip-stays";
    const BESIDE: &str = "tests/strip-beside";
    const NAMED: &str = "tests/strip-named";
    let (app, _, view, mut native) = console_listing(&[STAYS, BESIDE, NAMED], cx);
    draw_as(&app, DrawnLayout::Bar, &mut native);
    pane(&view, PaneMessage::Select(STAYS), &mut native);
    settle(&mut native);
    let on_the_bar = |program, native: &mut VisualTestContext| {
        let named = format!("rail/{}", crate::runtime::slug(program));
        let [x0, y0, x1, y1] = bounds(native, &named);
        ((x0 + x1) as f32 / 2., (y0 + y1) as f32 / 2.)
    };
    let beside = on_the_bar(BESIDE, &mut native);
    let right = (layers::tests::WINDOW.0 - 20., 400.);
    carried(&mut native, beside, right);
    let_go(&mut native, right);
    assert_eq!(programs(&mut native, &view), [STAYS, BESIDE]);

    let strip = |index, native: &mut VisualTestContext| {
        let [x0, y0, x1, _] = pane_box(native, index);
        [x0, y0, x1, y0 + layers::STRIP as i64]
    };
    let near_its_start = |[x0, y0, _, y1]: [i64; 4]| (x0 as f32 + 40., (y0 + y1) as f32 / 2.);
    let tabs = |native: &mut VisualTestContext| {
        native.update(|_, cx| {
            let layout = view.read(cx).layout(cx);
            let tabs = layout.tabs(layout.focused()).into_iter();
            tabs.map(|index| layout.panes[index].content.word())
                .collect::<Vec<_>>()
        })
    };
    let right_strip = strip(1, &mut native);
    let named = on_the_bar(NAMED, &mut native);
    carried(&mut native, named, near_its_start(right_strip));
    let shown = place(&mut native).expect("a place is shown on the strip");
    assert_stood_within(shown, right_strip);
    let_go(&mut native, near_its_start(right_strip));
    assert_eq!(programs(&mut native, &view), [STAYS, NAMED]);
    assert_eq!(tabs(&mut native), [BESIDE, NAMED]);

    let over_a_tab = near_its_start(right_strip);
    let at = gpui_kit::point(px(over_a_tab.0), px(over_a_tab.1));
    native.simulate_mouse_move(at, None, Default::default());
    let one_second = std::time::Duration::from_secs(1);
    ducktape_host::frames::deliver(&mut native, one_second);
    assert!(native.debug_bounds("tip").is_some(), "a tab says its name");

    let own = near_its_start(strip(0, &mut native));
    carried(&mut native, own, (own.0 + 30., own.1));
    moved(&mut native, over_a_tab);
    ducktape_host::frames::deliver(&mut native, one_second);
    assert_eq!(
        native.debug_bounds("tip"),
        None,
        "and not over what is carried"
    );
    let_go(&mut native, over_a_tab);
    assert_eq!(programs(&mut native, &view), [STAYS]);
    assert_eq!(tabs(&mut native), [BESIDE, NAMED, STAYS]);
}

/// A tab dragged along its own strip goes where the one it is over stood, to either side and wherever the
/// strip begins, and is the one shown; let go where it was, it is only turned to.
#[gpui_kit::test]
fn a_tab_dragged_along_its_strip_takes_the_place_of_the_one_it_is_over(cx: &mut TestAppContext) {
    const ROW: [&str; 4] = ["tests/row-a", "tests/row-b", "tests/row-c", "tests/row-d"];
    let [a, b, c, d] = ROW;
    let (_, _, view, mut native) = console_listing(&ROW, cx);
    for program in ROW {
        pane(&view, PaneMessage::Open(program), &mut native);
    }
    settle(&mut native);
    let row = |native: &mut VisualTestContext| {
        native.update(|_, cx| {
            let layout = view.read(cx).layout(cx);
            let tabs = layout.tabs(layout.focused()).into_iter();
            tabs.map(|index| layout.panes[index].content.word())
                .collect::<Vec<_>>()
        })
    };
    let tab = |program: &str, native: &mut VisualTestContext| {
        let (front, index) = native.update(|_, cx| {
            let layout = view.read(cx).layout(cx);
            let mut panes = layout.panes.iter();
            let index = panes.position(|pane| pane.content.word() == program);
            (layout.focused(), index.expect("a pane shows it"))
        });
        let known_as = match index == front {
            true => format!("pane/{front}/title"),
            false => format!("pane/{front}/show/{index}"),
        };
        bounds(native, &known_as)
    };
    let middle = |[x0, y0, x1, y1]: [i64; 4]| ((x0 + x1) as f32 / 2., (y0 + y1) as f32 / 2.);
    let dragged = |program: &str, over: &str, native: &mut VisualTestContext| {
        let (from, stood) = (tab(program, native), tab(over, native));
        carried(native, middle(from), middle(stood));
        let shown = place(native).expect("the place it would take is shown");
        assert!(
            shown[0] > stood[0] && shown[2] > stood[2] && shown[0] - stood[0] < 10,
            "{shown:?} is over the tab at {stood:?}"
        );
        let_go(native, middle(stood));
        assert_eq!(
            tab(program, native),
            stood,
            "it stands where that one stood"
        );
        assert_eq!(programs(native, &view), [program]);
    };
    assert_eq!(row(&mut native), ROW);
    dragged(a, c, &mut native);
    assert_eq!(row(&mut native), [b, c, a, d]);
    dragged(d, b, &mut native);
    assert_eq!(row(&mut native), [d, b, c, a]);
    dragged(d, a, &mut native);
    assert_eq!(row(&mut native), [b, c, a, d]);

    let own = middle(tab(c, &mut native));
    carried(&mut native, own, (own.0 + 20., own.1));
    let_go(&mut native, (own.0 + 20., own.1));
    assert_eq!(row(&mut native), [b, c, a, d]);
    assert_eq!(programs(&mut native, &view), [c]);

    let (_, height) = layers::tests::WINDOW;
    pane(&view, PaneMessage::Open(d), &mut native);
    native.simulate_resize(gpui_kit::size(px(layers::NETWORK_RAIL + 420.), px(height)));
    settle(&mut native);
    dragged(d, a, &mut native);
    assert_eq!(row(&mut native), [b, c, d, a], "two of the four stand");
}

/// What a program's view says its row stands for, and where a link in its words leads: each is carried
/// out of the view it is in and opens on the side of the window it is let go on, with nothing in the
/// app knowing the view.
#[gpui_kit::test]
fn a_row_and_a_link_carried_out_of_a_view_open_where_they_are_let_go(cx: &mut TestAppContext) {
    use gpui_kit::Styled as _;
    use view_wire as wire;
    const LISTS: &str = "tests/lists-rows";
    const LED_TO: &str = "tests/led-to";
    const TALL: f32 = 20.;
    let (app, _, view, mut native) = console_listing(&[LISTS, LED_TO], cx);
    let address = |row: &str| ducklink::mint(&chain(), LED_TO, &["row", row]).expect("a link");
    let row = wire::Node::Container(view_wire::ContainerNode {
        id: Some(wire::ElementIdWire::Name("row".into())),
        style: crate::render::test_style(gpui_kit::div().w_full().h(px(TALL)).style().clone()),
        interactivity: Some(Box::new(wire::Interactivity {
            resource: Some(address("7").into()),
            ..Default::default()
        })),
        children: Vec::new(),
    });
    let mut words = line("See the row it is about");
    if let wire::Node::RichText { marks, .. } = &mut words {
        *marks = Box::new([wire::TextMark {
            range: (0..23).into(),
            mark: wire::Mark::Link(address("8")),
        }]);
    }
    let rows = wire::Node::Container(view_wire::ContainerNode {
        id: Some(wire::ElementIdWire::Name("rows".into())),
        style: crate::render::test_style(
            (gpui_kit::div().size_full().flex().flex_col())
                .style()
                .clone(),
        ),
        interactivity: None,
        children: vec![row, words],
    });
    crate::runtime::seat_drawing_for_test(&app.net.network, LISTS, 320, rows);
    pane(&view, PaneMessage::Select(LISTS), &mut native);
    settle(&mut native);
    let [x0, y0, x1, y1] = pane_box(&mut native, 0).map(|edge| edge as f32);
    let on_line = |line: f32| (x0 + 40., y0 + layers::STRIP + TALL * (line + 0.5));
    let sides = [
        (on_line(0.), (x1 - 40., 400.)),
        (on_line(1.), (x0 + 100., y1 - 40.)),
    ];
    for (opened, (from, to)) in sides.into_iter().enumerate() {
        carried(&mut native, from, to);
        let shown = place(&mut native).expect("a place is shown for it");
        let_go(&mut native, to);
        assert_stood_within(shown, pane_box(&mut native, opened + 1));
    }
    let opened_for = native.update(|_, cx| {
        let layout = view.read(cx).layout(cx);
        let led_to = layout
            .panes
            .iter()
            .filter(|pane| pane.program() == Some(LED_TO));
        led_to
            .map(|pane| pane.opened_for.clone().unwrap_or_default())
            .collect::<Vec<_>>()
    });
    assert_eq!(opened_for, ["row/7", "row/8"]);
}

/// What is carried goes back with Escape, when a dialog opens over the desk, and when let go where
/// nothing takes it: the desk is as it was.
#[gpui_kit::test]
fn what_is_carried_goes_back_with_escape_or_off_the_desk(cx: &mut TestAppContext) {
    const CARRIED: &str = "tests/goes-back";
    let (app, _, view, mut native) = console_listing(&["tests/stays-put", CARRIED], cx);
    draw_as(&app, DrawnLayout::Bar, &mut native);
    pane(&view, PaneMessage::Select("tests/stays-put"), &mut native);
    settle(&mut native);
    let slug = crate::runtime::slug(CARRIED);
    let [x0, y0, x1, y1] = bounds(&mut native, &format!("rail/{slug}"));
    let tab = ((x0 + x1) as f32 / 2., (y0 + y1) as f32 / 2.);
    let right = (layers::tests::WINDOW.0 - 20., 400.);
    carried(&mut native, tab, right);
    assert!(place(&mut native).is_some());
    key(&mut native, "escape");
    assert_eq!(place(&mut native), None);
    let_go(&mut native, right);
    assert_eq!(programs(&mut native, &view), ["tests/stays-put"]);
    carried(&mut native, tab, right);
    show(&view, Some(Overlay::Approve), &mut native);
    assert_eq!(place(&mut native), None);
    let_go(&mut native, right);
    show(&view, None, &mut native);
    settle(&mut native);
    assert_eq!(programs(&mut native, &view), ["tests/stays-put"]);
    carried(&mut native, tab, (tab.0 + 60., tab.1));
    let_go(&mut native, (tab.0 + 60., tab.1));
    assert_eq!(programs(&mut native, &view), ["tests/stays-put"]);
}

/// A window goes by its strip to the side it is let go on.
#[gpui_kit::test]
fn a_window_carried_by_its_strip_changes_sides(cx: &mut TestAppContext) {
    let (_, _, view, mut native) = console(cx);
    side_by_side(&view, &mut native);
    let before = [pane_box(&mut native, 0), pane_box(&mut native, 1)];
    let strip = (before[1][0] as f32 + 100., DESK_AT.1 + 14.);
    let left = (DESK_AT.0 + 20., 400.);
    drag(&mut native, strip, left);
    assert_eq!(pane_box(&mut native, 1), before[0]);
    assert_eq!(pane_box(&mut native, 0), before[1]);
}

/// A row of the bell's list clicked closes the menu and opens what the
/// notice is about: its program's seat on the console (`Windows::open_notice`).
#[gpui_kit::test]
fn a_bell_row_opens_the_notices_program(cx: &mut TestAppContext) {
    const PROGRAM: &str = "pane-bell-row-view";
    let (app, _, view, mut native) = console(cx);
    let id = in_the_open_bell(&app, &view, PROGRAM, &mut native);
    native.update(|window, cx| press(&format!("notif/{id}"), window, cx));
    settle(&mut native);
    assert_eq!(
        native.update(|_, cx| *view.read(cx).overlays().read(cx).get()),
        None,
        "the bell stayed open"
    );
    assert!(
        native.update(|_, cx| view.read(cx).desk.read(cx).holds(PROGRAM)),
        "the notice's program never opened"
    );
}

/// The key that opens a view's link in a window of its own does the same for a row of the bell.
#[gpui_kit::test]
fn a_bell_row_clicked_with_the_secondary_key_opens_in_a_window_of_its_own(cx: &mut TestAppContext) {
    const PROGRAM: &str = "pane-bell-row-apart";
    let (app, _, view, mut native) = console(cx);
    let id = in_the_open_bell(&app, &view, PROGRAM, &mut native);
    let nodes = native.update(draw);
    let [x, y, ..] = bell_node(&nodes, &format!("console:notif/{id}"));
    let secondary = native.update(|_, cx| gpui_kit::Modifiers::secondary_key(cx));
    native.simulate_click(
        gpui_kit::point(px(x as f32 + 40.), px(y as f32 + 10.)),
        secondary,
    );
    settle(&mut native);
    let (on_the_desk, windows) = native.update(|_, cx| {
        let windows = app.windows.read(cx).by_window().values();
        let of_its_own = windows.filter(|own| own.kind == WindowKind::View(PROGRAM.into()));
        (
            view.read(cx).desk.read(cx).holds(PROGRAM),
            of_its_own.count(),
        )
    });
    assert!(!on_the_desk, "it opened on the console's desk");
    assert_eq!(windows, 1, "it opened no window of its own");
}

/// A notice of `program`'s posted, and the bell opened on it: its row.
fn in_the_open_bell(
    app: &Entities,
    view: &Entity<WindowRoot>,
    program: &'static str,
    native: &mut VisualTestContext,
) -> u64 {
    let roster = crate::runtime::Roster::listing(&[program]);
    app.rail
        .update(native, |rail, cx| rail.read_off(roster, cx));
    let id = native.update(|_, cx| {
        let notifications = app.notifications.read(cx);
        let settings = app.prefs.read(cx).get().notify.clone();
        let post = view_wire::methods::Notification {
            title: "Ping".into(),
            body: "From the bell".into(),
            tag: String::new(),
            link: String::new(),
            ..Default::default()
        };
        let _ = notifications.center().lock().post(
            notifications.chain(),
            &settings,
            program,
            "Bell",
            post,
            0,
        );
        notifications.row_at(0).unwrap().0.id
    });
    app.notifications
        .update(native, |notifications, cx| _ = notifications.refresh(cx));
    show(view, Some(Overlay::Menu(Popover::Notifications)), native);
    id
}

fn post_bell_rows(
    app: &Entities,
    rows: std::ops::Range<i64>,
    native: &mut VisualTestContext,
) -> Vec<u64> {
    let posted: Vec<u64> = native.update(|_, cx| {
        let notifications = app.notifications.read(cx);
        let mut center = notifications.center().lock();
        rows.map(|n| {
            let title = Phrase::as_is(format!("Row {n}"));
            center.post_host(title, Phrase::as_is("A notice."), &format!("row-{n}"), n);
            center.entries(notifications.chain()).next().unwrap().id
        })
        .collect()
    });
    app.notifications
        .update(native, |notifications, cx| _ = notifications.refresh(cx));
    posted
}

fn bell_edges(node: &serde_json::Value) -> [i64; 4] {
    std::array::from_fn(|at| node["bounds"][at].as_i64().unwrap())
}

fn bell_node(nodes: &serde_json::Value, id: &str) -> [i64; 4] {
    let node = (nodes.as_array().unwrap().iter()).find(|node| node["id"] == id);
    bell_edges(node.unwrap_or_else(|| panic!("no {id}: {nodes}")))
}

fn bell_list(nodes: &serde_json::Value) -> [i64; 4] {
    bell_node(nodes, "console:notif-rows")
}

fn bell_top_row(nodes: &serde_json::Value) -> String {
    let top = bell_list(nodes)[1];
    nodes
        .as_array()
        .unwrap()
        .iter()
        .filter(|node| {
            node["id"]
                .as_str()
                .is_some_and(|id| id.starts_with("console:notif/"))
        })
        .filter(|node| bell_edges(node)[3] > top)
        .min_by_key(|node| bell_edges(node)[1])
        .and_then(|node| node["id"].as_str())
        .unwrap_or_else(|| panic!("no bell row drawn: {nodes}"))
        .to_owned()
}

#[gpui_kit::test]
fn a_long_log_opens_the_bell_with_only_the_rows_on_screen_drawn(cx: &mut TestAppContext) {
    let (app, _, view, mut native) = console(cx);
    let posted = post_bell_rows(&app, 0..400, &mut native);
    show(
        &view,
        Some(Overlay::Menu(Popover::Notifications)),
        &mut native,
    );
    let nodes = native.update(draw);
    let drawn: Vec<String> = ids(&nodes)
        .into_iter()
        .filter(|id| id.starts_with("console:notif/"))
        .collect();
    let row = |id: u64| format!("console:notif/{id}");
    assert!(
        drawn.contains(&row(posted[399])),
        "the newest row is not drawn: {drawn:?}"
    );
    assert!(!drawn.contains(&row(posted[0])), "the oldest row was drawn");
    assert!(drawn.len() < posted.len(), "every row was drawn");
    let (list, card) = (
        bell_list(&nodes),
        bell_node(&nodes, "console:notifications"),
    );
    let footer = bell_node(&nodes, "console:notif-settings");
    assert!(
        list[3] <= footer[1] && footer[3] <= card[3],
        "the bell's rows ran past its card: {list:?} {footer:?} in {card:?}"
    );
    let newest = bell_node(&nodes, &row(posted[399]));
    assert_eq!(
        (newest[0], newest[2]),
        (list[0], list[2]),
        "a row is narrower than the bell"
    );
}

/// The bell's row that has the keys, in sight as it has them.
fn bell_row_with_keys(native: &mut VisualTestContext) -> Option<String> {
    let nodes = native.update(draw);
    let held = native.update(crate::shell::layers::tests::holding)?;
    let id = format!("console:{}", held.borrow().id);
    if !id.starts_with("console:notif/") {
        return None;
    }
    let ([_, top, _, bottom], [_, y0, _, y1]) = (bell_list(&nodes), bell_node(&nodes, &id));
    let in_sight = top - 1..=bottom + 1;
    assert!(
        in_sight.contains(&y0) && in_sight.contains(&y1),
        "{id} is out of sight: {nodes}"
    );
    Some(id)
}

#[gpui_kit::test]
fn the_keys_walk_the_bell_past_the_rows_on_screen_and_on_to_its_other_controls(
    cx: &mut TestAppContext,
) {
    let (app, _, view, mut native) = console(cx);
    let posted = post_bell_rows(&app, 0..40, &mut native);
    show(
        &view,
        Some(Overlay::Menu(Popover::Notifications)),
        &mut native,
    );
    let row = |nth: usize| Some(format!("console:notif/{}", posted[39 - nth]));
    native.update(draw);
    assert_eq!(bell_row_with_keys(&mut native), None, "Mark all read");
    native.simulate_keystrokes("tab");
    assert_eq!(bell_row_with_keys(&mut native), row(0));
    for nth in 1..20 {
        native.simulate_keystrokes("down");
        assert_eq!(bell_row_with_keys(&mut native), row(nth), "{nth} down");
    }
    native.simulate_keystrokes("up");
    assert_eq!(bell_row_with_keys(&mut native), row(18));
    native.simulate_keystrokes("home");
    assert_eq!(bell_row_with_keys(&mut native), row(0));
    native.simulate_keystrokes("end");
    assert_eq!(bell_row_with_keys(&mut native), row(39));
    native.simulate_keystrokes("down");
    assert_eq!(bell_row_with_keys(&mut native), None, "past the last row");
    native.simulate_keystrokes("up");
    assert_eq!(bell_row_with_keys(&mut native), row(39));
    native.simulate_keystrokes("shift-tab");
    assert_eq!(bell_row_with_keys(&mut native), None, "Mark all read");
    assert_eq!(
        open_now(&view, &mut native),
        Some(Overlay::Menu(Popover::Notifications))
    );
}

#[gpui_kit::test]
fn the_keys_stay_in_sight_as_the_bell_scrolls_under_them(cx: &mut TestAppContext) {
    let (app, _, view, mut native) = console(cx);
    let posted = post_bell_rows(&app, 0..400, &mut native);
    show(
        &view,
        Some(Overlay::Menu(Popover::Notifications)),
        &mut native,
    );
    native.update(draw);
    native.simulate_keystrokes("tab down");
    let second = Some(format!("console:notif/{}", posted[398]));
    assert_eq!(bell_row_with_keys(&mut native), second);
    post_bell_rows(&app, 400..401, &mut native);
    assert_eq!(bell_row_with_keys(&mut native), second, "a notice came");
    scroll_the_bell(&mut native);
    let scrolled = bell_row_with_keys(&mut native);
    assert!(scrolled.is_some_and(|row| Some(row) != second));
    native.simulate_keystrokes("shift-tab");
    assert_eq!(bell_row_with_keys(&mut native), None, "Mark all read");
}

fn scroll_the_bell(native: &mut VisualTestContext) {
    let [left, top, right, bottom] = bell_list(&native.update(draw));
    let middle = gpui_kit::point(
        px((left + right) as f32 / 2.),
        px((top + bottom) as f32 / 2.),
    );
    native.simulate_event(gpui_kit::MouseMoveEvent {
        position: middle,
        pressed_button: None,
        modifiers: Default::default(),
    });
    frame(native);
    native.simulate_event(gpui_kit::ScrollEvent {
        position: middle,
        delta: gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(-1500.))),
        ..Default::default()
    });
}

#[gpui_kit::test]
fn a_notice_arriving_keeps_the_scrolled_bell_where_it_was(cx: &mut TestAppContext) {
    let (app, _, view, mut native) = console(cx);
    let posted = post_bell_rows(&app, 0..400, &mut native);
    show(
        &view,
        Some(Overlay::Menu(Popover::Notifications)),
        &mut native,
    );
    let nodes = native.update(draw);
    let newest = format!("console:notif/{}", posted[399]);
    assert_eq!(bell_top_row(&nodes), newest);
    scroll_the_bell(&mut native);
    let scrolled = bell_top_row(&native.update(draw));
    assert_ne!(scrolled, newest, "the wheel never scrolled the bell");
    post_bell_rows(&app, 400..401, &mut native);
    assert_eq!(
        bell_top_row(&native.update(draw)),
        scrolled,
        "a notice arriving moved the scrolled bell"
    );
}

fn bell_open_on_read_rows(
    rows: std::ops::Range<i64>,
    cx: &mut TestAppContext,
) -> (Entities, Entity<WindowRoot>, VisualTestContext) {
    let (app, _, view, mut native) = console(cx);
    native.update(|_, cx| cx.set_reduce_motion(false));
    set_motion(&app, true, &mut native);
    its_view_comes(&app, &mut native);
    post_bell_rows(&app, rows, &mut native);
    app.notifications.update(&mut native, |notifications, cx| {
        notifications.mark_all_read(cx)
    });
    show(
        &view,
        Some(Overlay::Menu(Popover::Notifications)),
        &mut native,
    );
    native.update(draw);
    assert_eq!(bell_frames(1000, &mut native), 0, "a bell at rest moves");
    (app, view, native)
}

fn bell_frames(millis: u64, native: &mut VisualTestContext) -> usize {
    ducktape_host::frames::deliver(native, std::time::Duration::from_millis(millis))
}

fn clear_bell(native: &mut VisualTestContext) {
    native.update(|window, cx| press("notif-clear-read", window, cx));
    native.run_until_parked();
}

fn bell_is_empty(native: &mut VisualTestContext) -> bool {
    let ids = ids(&native.update(draw));
    let rows = ids.iter().any(|id| id.starts_with("console:notif/"));
    let empty = ids.iter().any(|id| id == "console:notif-empty");
    assert_ne!(rows, empty, "{ids:?}");
    empty
}

#[gpui_kit::test]
fn a_bell_emptied_by_hand_plays_once_and_is_still_when_opened_again(cx: &mut TestAppContext) {
    let (_, view, mut native) = bell_open_on_read_rows(0..40, cx);
    let card =
        |native: &mut VisualTestContext| bell_node(&native.update(draw), "console:notifications");
    let stood = card(&mut native);
    clear_bell(&mut native);
    assert!(bell_is_empty(&mut native), "a row was left to press");
    assert_eq!(card(&mut native), stood, "the card shrank under the press");
    assert!(bell_frames(400, &mut native) > 0, "the rows left at once");
    assert!(bell_frames(1000, &mut native) > 0, "the duck never nodded");
    bell_frames(400, &mut native);
    assert_eq!(bell_frames(1000, &mut native), 0, "it goes on past its end");
    assert_eq!(card(&mut native), stood, "the card shrank at the end");

    show(&view, None, &mut native);
    native.update(draw);
    let bell = Some(Overlay::Menu(Popover::Notifications));
    show(&view, bell, &mut native);
    assert!(bell_is_empty(&mut native));
    assert_eq!(bell_frames(1000, &mut native), 0, "opened again, it moved");
}

#[gpui_kit::test]
fn a_bell_is_still_when_asked_to_be_or_when_no_one_emptied_it(cx: &mut TestAppContext) {
    let (app, _, mut native) = bell_open_on_read_rows(0..3, cx);
    let refill = |unread: std::ops::Range<i64>, native: &mut VisualTestContext| {
        post_bell_rows(&app, 0..3, native);
        app.notifications
            .update(native, |notifications, cx| notifications.mark_all_read(cx));
        post_bell_rows(&app, unread, native);
        native.update(draw);
    };

    native.update(|_, cx| cx.set_reduce_motion(true));
    clear_bell(&mut native);
    assert!(bell_is_empty(&mut native));
    assert_eq!(bell_frames(1000, &mut native), 0, "less motion was asked");

    native.update(|_, cx| cx.set_reduce_motion(false));
    set_motion(&app, false, &mut native);
    refill(0..0, &mut native);
    clear_bell(&mut native);
    assert!(bell_is_empty(&mut native));
    assert_eq!(bell_frames(1000, &mut native), 0, "animations are off");

    set_motion(&app, true, &mut native);
    refill(3..4, &mut native);
    clear_bell(&mut native);
    assert!(!bell_is_empty(&mut native), "an unread row went");
    assert_eq!(bell_frames(1000, &mut native), 0, "a row was left");

    app.notifications.update(&mut native, |notifications, cx| {
        notifications.center().lock().withdraw_host("row-3");
        _ = notifications.refresh(cx);
    });
    assert!(bell_is_empty(&mut native));
    assert_eq!(bell_frames(1000, &mut native), 0, "no one emptied it");
}

#[gpui_kit::test]
fn a_notice_arriving_while_the_rows_leave_brings_the_bell_back(cx: &mut TestAppContext) {
    let (app, view, mut native) = bell_open_on_read_rows(0..3, cx);
    clear_bell(&mut native);
    assert!(bell_frames(300, &mut native) > 0);
    let came = post_bell_rows(&app, 9..10, &mut native);
    let row = format!("console:notif/{}", came[0]);
    assert!(ids(&native.update(draw)).contains(&row), "the notice waits");
    assert!(!bell_is_empty(&mut native));
    assert_eq!(bell_frames(1000, &mut native), 0, "the duck plays unseen");
    open_the_bell_again(&view, &mut native);
}

/// Opens the bell anew, so the keys stand on its first row: one that opened with no rows had them on
/// what is under where the rows came.
fn open_the_bell_again(view: &Entity<WindowRoot>, native: &mut VisualTestContext) {
    show(view, None, native);
    show(view, Some(Overlay::Menu(Popover::Notifications)), native);
}

#[gpui_kit::test]
fn a_bell_row_says_how_many_notices_are_folded_in_it(cx: &mut TestAppContext) {
    const PROGRAM: &str = "pane-bell-folded-view";
    const KEPT: &str = "bell-folded#1";
    let (app, _, view, mut native) = console(cx);
    app.net.network.bind_for_test(KEPT);
    app.session.update(&mut native, |_, cx| {
        cx.emit(super::entities::SessionEvent::Connected {
            origin: String::new(),
        })
    });
    native.run_until_parked();
    native.update(|_, cx| {
        let settings = app.prefs.read(cx).get().notify.clone();
        let mut center = app.notifications.read(cx).center().lock();
        for (at, body) in [(0, "Two files"), (1, "Three files")] {
            let post = view_wire::methods::Notification {
                title: "Uploads".into(),
                body: body.into(),
                tag: "uploads".into(),
                ..Default::default()
            };
            let _ = center.post(KEPT, &settings, PROGRAM, "Bell", post, at);
        }
    });
    app.notifications.update(&mut native, |notifications, cx| {
        _ = notifications.refresh(cx)
    });
    show(
        &view,
        Some(Overlay::Menu(Popover::Notifications)),
        &mut native,
    );
    let nodes = told(&mut native);
    let holds_both = |node: &serde_json::Value| {
        let is_the_row = word(node, "name").contains("Uploads: Three files");
        is_the_row & word(node, "description").contains("2 notifications")
    };
    assert!(nodes.iter().any(holds_both), "{nodes:?}");
}

#[gpui_kit::test]
fn a_bell_open_through_the_connect_lists_the_rows_it_counts(cx: &mut TestAppContext) {
    const PROGRAM: &str = "pane-bell-kept-view";
    const KEPT: &str = "bell-kept#1";
    let (app, _, view, mut native) = console(cx);
    let id = native.update(|_, cx| {
        let settings = app.prefs.read(cx).get().notify.clone();
        let post = view_wire::methods::Notification {
            title: "Kept".into(),
            body: "From the last launch".into(),
            ..Default::default()
        };
        let mut center = app.notifications.read(cx).center().lock();
        let _ = center.post(KEPT, &settings, PROGRAM, "Bell", post, 0);
        center.logged(KEPT).unwrap()
    });
    app.notifications.update(&mut native, |notifications, cx| {
        _ = notifications.refresh(cx)
    });
    show(
        &view,
        Some(Overlay::Menu(Popover::Notifications)),
        &mut native,
    );
    let row = format!("console:notif/{id}");
    let nodes = native.update(draw);
    assert!(
        !ids(&nodes).contains(&row),
        "listed before its network was known"
    );

    app.net.network.bind_for_test(KEPT);
    app.session.update(&mut native, |_, cx| {
        cx.emit(super::entities::SessionEvent::Connected {
            origin: String::new(),
        })
    });
    native.run_until_parked();
    let nodes = native.update(draw);
    assert!(
        ids(&nodes).contains(&row),
        "counted and not listed: {nodes}"
    );
    open_the_bell_again(&view, &mut native);
}

/// The updater's own row in the bell, a program the roster does not list:
/// named by its words and where it is from, never blank; clicked, the bell
/// closes and Settings opens on its Updates page.
#[gpui_kit::test]
fn a_bell_row_of_the_updater_opens_settings_updates(cx: &mut TestAppContext) {
    let (app, _, view, mut native) = console(cx);
    let id = native.update(|_, cx| {
        let notifications = app.notifications.read(cx);
        let mut center = notifications.center().lock();
        let at = crate::runtime::notify::wall();
        center.post_host(
            Phrase::as_is("Ducktape 0.2.0 is ready."),
            Phrase::as_is("Restart to update."),
            "update",
            at,
        );
        center.entries(notifications.chain()).next().unwrap().id
    });
    app.notifications.update(&mut native, |notifications, cx| {
        _ = notifications.refresh(cx)
    });
    show(
        &view,
        Some(Overlay::Menu(Popover::Notifications)),
        &mut native,
    );
    let nodes = native.update(draw);
    let row = nodes
        .as_array()
        .unwrap()
        .iter()
        .find(|node| node["id"] == format!("console:notif/{id}"))
        .unwrap_or_else(|| panic!("no row: {nodes}"));
    assert_eq!(
        row["name"],
        "Unread. Ducktape 0.2.0 is ready.: Restart to update."
    );
    native.update(|window, cx| press(&format!("notif/{id}"), window, cx));
    settle(&mut native);
    assert_eq!(
        native.update(|_, cx| *view.read(cx).overlays().read(cx).get()),
        None,
        "the bell stayed open"
    );
    let settings = native.update(|_, cx| {
        let windows = app.windows.read(cx);
        let settings = WindowKind::View(layout::Content::Settings);
        let (key, _) = (windows.by_window().iter()).find(|(_, own)| own.kind == settings)?;
        Some(*windows.settings_over(*key)?.read(cx).get())
    });
    assert_eq!(
        settings,
        Some(Some(Overlay::Settings(SettingsPage::Updates))),
        "Settings did not open on Updates in a window of its own"
    );
}

/// A pane that leaves the desk with an intent still to hand over (a badge
/// its last update set) gets it to the rail: `hide` returns them and the
/// reconcile routes them, since the seat's own route is dropped in the
/// same update.
#[gpui_kit::test]
fn a_hidden_seats_intents_still_arrive(cx: &mut TestAppContext) {
    const PROGRAM: &str = "pane-hidden-intent-view";
    let (app, _, view, mut native) = console(cx);
    crate::runtime::seat_for_test(&app.net.network, PROGRAM, 400);
    pane(&view, PaneMessage::Select(PROGRAM), &mut native);
    let (index, instance) = native.update(|_, cx| {
        let layout = view.read(cx).layout(cx);
        let index = layout
            .panes
            .iter()
            .position(|pane| pane.program() == Some(PROGRAM))
            .expect("the pane opened");
        let instance = layout.panes[index].instance;
        let seat = app.seats.read(cx).seat(instance).expect("seated");
        (index, seat.read(cx).instance())
    });
    crate::runtime::intent_for_test(
        &app.net.network,
        PROGRAM,
        instance,
        crate::runtime::Intent::Badge(3),
    );
    pane(&view, PaneMessage::Close(index), &mut native);
    assert_eq!(
        native.update(|_, cx| app.rail.read(cx).badge(PROGRAM)),
        3,
        "the badge the hidden seat handed over reached the rail"
    );
}

/// Closing a pane drops its seat, and the pictures its view drew leave
/// the window's GPU atlas with it.
#[gpui_kit::test]
fn a_closed_panes_pictures_stay_drawn_for_the_next_view(cx: &mut TestAppContext) {
    use gpui_kit::Styled as _;
    const PROGRAM: &str = "pane-closed-picture-view";
    const HASH: u64 = 31;
    let (app, _, view, mut native) = console(cx);
    crate::runtime::seat_drawing_for_test(
        &app.net.network,
        PROGRAM,
        400,
        view_wire::Node::Image {
            id: Some(view_wire::ElementIdWire::Name("picture".into())),
            hash: HASH,
            data: Some(view_wire::ImageData::Rgba {
                width: 2,
                height: 2,
                pixels: [255, 0, 0, 255].repeat(4),
            }),
            label: None,
            image_style: view_wire::ImageStyle {
                grayscale: false,
                object_fit: view_wire::ImageObjectFit::Fill,
            },
            loading: false,
            fallback: false,
            state_children: Vec::new(),
            style: crate::render::test_style(gpui_kit::div().size(px(30.)).style().clone()),
            interactivity: Default::default(),
        },
    );
    pane(&view, PaneMessage::Select(PROGRAM), &mut native);
    for _ in 0..8 {
        frame(&mut native);
    }
    let (index, image) = native.update(|_, cx| {
        let layout = view.read(cx).layout(cx);
        let index = layout
            .panes
            .iter()
            .position(|pane| pane.program() == Some(PROGRAM))
            .expect("the pane opened");
        let image = ducktape_host::render::ViewTree::rasters_for_test(cx)
            .pop()
            .expect("the picture decoded");
        (index, image)
    });
    assert!(
        native.update(|window, _| window.image_atlas_entries(&image) == 1),
        "the picture painted"
    );
    pane(&view, PaneMessage::Close(index), &mut native);
    frame(&mut native);
    assert!(
        native.update(|window, _| window.image_atlas_entries(&image) == 1),
        "the closed pane's picture left the atlas before another view could draw it"
    );
    let cached = native.update(|_, cx| ducktape_host::render::ViewTree::rasters_for_test(cx));
    assert!(
        cached
            .iter()
            .any(|kept| std::sync::Arc::ptr_eq(kept, &image)),
        "the closed pane's picture left the cache"
    );
}

/// `Seat::keys_free`, as `PaneLayer` pushes it: a
/// seat's keys are free only while its pane is in front and nothing is open
/// over the desk; the back pane's never are.
#[gpui_kit::test]
fn a_seats_keys_are_free_only_in_front_with_nothing_over_the_desk(cx: &mut TestAppContext) {
    const FRONT: &str = "pane-keys-front-view";
    const BACK: &str = "pane-keys-back-view";
    let (app, _, view, mut native) = console(cx);
    crate::runtime::seat_for_test(&app.net.network, BACK, 400);
    crate::runtime::seat_for_test(&app.net.network, FRONT, 400);
    pane(&view, PaneMessage::Select(BACK), &mut native);
    pane(&view, PaneMessage::Another(FRONT.into()), &mut native);
    let keys_free = |program: &str, native: &mut VisualTestContext| {
        native.update(|_, cx| {
            let layout = view.read(cx).layout(cx);
            let pane = layout
                .panes
                .iter()
                .find(|pane| pane.program() == Some(program))
                .expect("the pane opened");
            let seat = app.seats.read(cx).seat(pane.instance).expect("seated");
            seat.read(cx).keys_free()
        })
    };
    assert!(
        keys_free(FRONT, &mut native),
        "the front pane's keys are free"
    );
    assert!(
        !keys_free(BACK, &mut native),
        "a back pane's keys are never free"
    );
    show(&view, Some(Overlay::Spotlight), &mut native);
    native.run_until_parked();
    assert!(!keys_free(FRONT, &mut native), "free under Spotlight");
    show(&view, None, &mut native);
    native.run_until_parked();
    assert!(
        keys_free(FRONT, &mut native),
        "not free again once Spotlight closed"
    );
}

/// A view's link (`link.visit`) is routed by `Seats` to `Windows::open_link`
/// on the seat's next turn: the listed view opens on the console's desk,
/// comes to the front, and the route waits for that new pane's seat.
#[gpui_kit::test]
fn a_views_link_opens_its_seat_on_the_console(cx: &mut TestAppContext) {
    const PROGRAM: &str = "pane-link-intent-view";
    const LINKED: &str = "pane-link-intent-target";
    let (app, _, view, mut native) = console(cx);
    crate::runtime::seat_for_test(&app.net.network, PROGRAM, 400);
    let roster = crate::runtime::Roster::listing(&[PROGRAM, LINKED]);
    app.rail
        .update(&mut native, |rail, cx| rail.read_off(roster, cx));
    pane(&view, PaneMessage::Select(PROGRAM), &mut native);
    let instance = native.update(|_, cx| {
        let layout = view.read(cx).layout(cx);
        let pane = layout
            .panes
            .iter()
            .find(|pane| pane.program() == Some(PROGRAM))
            .expect("the pane opened");
        let seat = app.seats.read(cx).seat(pane.instance).expect("seated");
        seat.read(cx).instance()
    });
    crate::runtime::intent_for_test(
        &app.net.network,
        PROGRAM,
        instance,
        crate::runtime::Intent::OpenLink(format!("duck://{LINKED}/room/7")),
    );
    // the seat's next turn, as the door settles them; a turn owed to a
    // frame lands after it
    for _ in 0..2 {
        app.seats.update(&mut native, |seats, cx| seats.settle(cx));
        native.run_until_parked();
        frame(&mut native);
    }
    let layout = native.update(|_, cx| view.read(cx).layout(cx).clone());
    let opened = layout
        .panes
        .iter()
        .find(|pane| pane.program() == Some(LINKED));
    let Some(opened) = opened else {
        panic!("the link opened nothing: {:?}", layout.panes);
    };
    assert_eq!(active(&app, &native), Some(LINKED));
    assert_eq!(
        crate::runtime::take_route(&app.net.network, LINKED, opened.instance).as_deref(),
        Some("room/7"),
        "the view was not handed its route"
    );
}

/// Two windows of one program (two Chat windows: a channel picked in one
/// switched the other): a link one view opens into its own program is that
/// view's alone. The other window's view, listening for routes, hears
/// nothing and the desk does not move; the route waits for the view that
/// opened it.
#[gpui_kit::test]
fn a_views_link_into_its_own_program_reaches_its_own_window_only(cx: &mut TestAppContext) {
    use crate::runtime::{Intent, intent_for_test, listen_for_routes_for_test, routes_for_test};
    const PROGRAM: &str = "pane-own-link-view";
    let (app, _, view, mut native) = console(cx);
    crate::runtime::seat_for_test(&app.net.network, PROGRAM, 400);
    let roster = crate::runtime::Roster::listing(&[PROGRAM]);
    app.rail
        .update(&mut native, |rail, cx| rail.read_off(roster, cx));
    pane(&view, PaneMessage::Select(PROGRAM), &mut native);
    pane(&view, PaneMessage::Another(PROGRAM.into()), &mut native);
    let right = PaneMessage::Carry(layout::Side::Right);
    pane(&view, right, &mut native);
    // the second window's seat holds a view too
    crate::runtime::seat_for_test(&app.net.network, PROGRAM, 400);
    let turn = |native: &mut VisualTestContext| {
        for _ in 0..2 {
            app.seats.update(native, |seats, cx| seats.settle(cx));
            native.run_until_parked();
            frame(native);
        }
    };
    turn(&mut native);
    let focused =
        |native: &mut VisualTestContext| native.update(|_, cx| view.read(cx).layout(cx).focused());
    let seats: Vec<u64> = native.update(|_, cx| {
        view.read(cx)
            .layout(cx)
            .panes
            .iter()
            .map(|pane| {
                let seat = app.seats.read(cx).seat(pane.instance).expect("seated");
                seat.read(cx).instance()
            })
            .collect()
    });
    let [other, own] = seats[..] else {
        panic!("two windows of {PROGRAM}: {seats:?}");
    };
    assert_eq!(focused(&mut native), 1, "the split window is in front");
    // the other window listens and the opener not yet: a route kept for
    // the program would reach the other, whichever seat turned first
    listen_for_routes_for_test(&app.net.network, PROGRAM, other);
    intent_for_test(
        &app.net.network,
        PROGRAM,
        own,
        Intent::OpenLink(format!("duck://{PROGRAM}/room/7")),
    );
    turn(&mut native);
    assert_eq!(
        routes_for_test(&app.net.network, PROGRAM, other),
        Vec::<String>::new(),
        "the other window was handed the route"
    );
    assert_eq!(focused(&mut native), 1, "the link moved the desk");
    listen_for_routes_for_test(&app.net.network, PROGRAM, own);
    turn(&mut native);
    assert_eq!(routes_for_test(&app.net.network, PROGRAM, own), ["room/7"]);
}

/// Two windows of one program are named by their own views (`host.title`):
/// each title reaches the pane its seat is in, by the pane's instance, and
/// names that window's box for assistive technology; the same title again
/// moves nothing on the desk, an empty one clears it.
#[gpui_kit::test]
fn each_window_takes_the_title_its_own_view_gave(cx: &mut TestAppContext) {
    use crate::runtime::{Intent, intent_for_test};
    const PROGRAM: &str = "pane-title-view";
    let (app, _, view, mut native) = console(cx);
    crate::runtime::seat_for_test(&app.net.network, PROGRAM, 400);
    pane(&view, PaneMessage::Select(PROGRAM), &mut native);
    pane(&view, PaneMessage::Another(PROGRAM.into()), &mut native);
    let right = PaneMessage::Carry(layout::Side::Right);
    pane(&view, right, &mut native);
    // the second window's seat holds a view too
    crate::runtime::seat_for_test(&app.net.network, PROGRAM, 400);
    let turn = |native: &mut VisualTestContext| {
        for _ in 0..2 {
            app.seats.update(native, |seats, cx| seats.settle(cx));
            native.run_until_parked();
            frame(native);
        }
    };
    turn(&mut native);
    // each pane's instance on the desk, and its seat's in the runtime
    let seats: Vec<(u64, u64)> = native.update(|_, cx| {
        view.read(cx)
            .layout(cx)
            .panes
            .iter()
            .map(|pane| {
                let seat = app.seats.read(cx).seat(pane.instance).expect("seated");
                (pane.instance, seat.read(cx).instance())
            })
            .collect()
    });
    assert_eq!(seats.len(), 2, "two windows of {PROGRAM}");
    let titles = |native: &mut VisualTestContext| -> Vec<(u64, Option<String>)> {
        native.update(|_, cx| {
            view.read(cx)
                .layout(cx)
                .panes
                .iter()
                .map(|pane| (pane.instance, pane.title.clone()))
                .collect()
        })
    };
    for ((_, seat), title) in seats.iter().zip(["#general", "#random"]) {
        intent_for_test(
            &app.net.network,
            PROGRAM,
            *seat,
            Intent::Title(title.into()),
        );
    }
    turn(&mut native);
    assert_eq!(
        titles(&mut native),
        [
            (seats[0].0, Some("#general".to_owned())),
            (seats[1].0, Some("#random".to_owned())),
        ]
    );
    let nodes = native.update(draw);
    for (index, title) in ["#general", "#random"].into_iter().enumerate() {
        let node = nodes
            .as_array()
            .unwrap()
            .iter()
            .find(|node| node["id"] == format!("console:pane/{index}/view"))
            .expect("the window's box");
        assert_eq!(
            node["name"],
            format!("Pane title view, {title}"),
            "window {index}"
        );
    }
    let desk = native.update(|_, cx| view.read(cx).desk.clone());
    let (seen, _seen) = notifies(&desk, cx);
    intent_for_test(
        &app.net.network,
        PROGRAM,
        seats[0].1,
        Intent::Title("#general".into()),
    );
    turn(&mut native);
    assert_eq!(seen.get(), 0, "the same title again moved the desk");
    intent_for_test(
        &app.net.network,
        PROGRAM,
        seats[1].1,
        Intent::Title(String::new()),
    );
    turn(&mut native);
    assert_eq!(titles(&mut native)[1], (seats[1].0, None), "empty clears");
    assert_eq!(seen.get(), 1);
}

#[test]
fn a_program_the_network_lists_no_more_goes_by_the_name_its_pane_says() {
    use ducktape_host::locale::Tongue;
    let content = layout::Content::View("owner/foo-bar");
    let label = super::panes::label(&[], content, Tongue::English);
    let says = crate::runtime::name_as_read("owner/foo-bar");
    assert_eq!((label.as_str(), says.as_str()), ("Foo bar", "Foo bar"));
}

/// A window of its own carries its name on the system's title bar, where
/// on Linux, Windows and in macOS fullscreen its strip draws none: "<program>
/// — <title>", the program alone while its view gives no title, following
/// the program's name as its view loads. The console keeps the app's.
#[gpui_kit::test]
fn a_popped_out_window_names_its_os_window(cx: &mut TestAppContext) {
    use crate::runtime::{Intent, Roster, intent_for_test, name_for_test};
    const PROGRAM: &str = "popout-title-view";
    let (app, key, view, mut native) = console(cx);
    crate::runtime::seat_for_test(&app.net.network, PROGRAM, 400);
    app.rail.update(&mut native, |rail, cx| {
        rail.read_off(Roster::listing(&[PROGRAM]), cx)
    });
    // the console keeps a window of its own, so its title is in play too
    pane(
        &view,
        PaneMessage::Another(layout::Content::Empty),
        &mut native,
    );
    pane(&view, PaneMessage::Select(PROGRAM), &mut native);
    let (_, handle, popped) = super::layers::tests::pop_out(&app, key, &view, &mut native);
    let mut out = VisualTestContext::from_window(handle, cx);
    let shown = |out: &mut VisualTestContext| {
        for _ in 0..2 {
            app.seats.update(out, |seats, cx| seats.settle(cx));
            app.rail.update(out, |rail, cx| {
                rail.refresh(cx);
            });
            out.run_until_parked();
            out.update(|window, cx| {
                draw(window, cx);
            });
        }
        out.window_title()
    };
    let unnamed = "Popout title view";
    assert_eq!(shown(&mut out).as_deref(), Some(unnamed), "its id, as read");
    name_for_test(&app.net.network, PROGRAM, "Chat");
    assert_eq!(shown(&mut out).as_deref(), Some("Chat"), "its view loaded");
    let seat = out.update(|_, cx| {
        let instance = popped.read(cx).layout(cx).panes[0].instance;
        let seat = app.seats.read(cx).seat(instance).expect("seated");
        seat.read(cx).instance()
    });
    intent_for_test(
        &app.net.network,
        PROGRAM,
        seat,
        Intent::Title("#general".into()),
    );
    assert_eq!(shown(&mut out).as_deref(), Some("Chat — #general"));
    intent_for_test(
        &app.net.network,
        PROGRAM,
        seat,
        Intent::Title(String::new()),
    );
    assert_eq!(shown(&mut out).as_deref(), Some("Chat"), "cleared");
    native.update(|window, cx| {
        draw(window, cx);
        assert_eq!(view.read(cx).layout(cx).panes.len(), 1);
    });
    assert_eq!(native.window_title(), None, "the console took a view's");
}

pub(super) fn bare_desk(app: &Entities, view: &Entity<WindowRoot>, native: &mut VisualTestContext) {
    app.rail.update(native, |rail, cx| {
        rail.read_off(crate::runtime::Roster::listing(&["bare-desk"]), cx)
    });
    pane(view, PaneMessage::Close(0), native);
    assert_eq!(panes(native, view).0, 0, "the desk is bare");
}

const WHILE: std::time::Duration = std::time::Duration::from_millis(400);

#[gpui_kit::test]
fn an_empty_pane_stops_its_figure_when_motion_goes_off_without_a_frame_loop(
    cx: &mut TestAppContext,
) {
    let _on = crate::perf::on_for_test();
    let (app, key, view, mut native) = console(cx);
    native.update(|_, cx| cx.set_reduce_motion(false));
    native.update(|window, _| window.activate_window());
    set_motion(&app, true, &mut native);
    bare_desk(&app, &view, &mut native);
    let drawn = window_count(key, "renders.figure");
    ducktape_host::frames::deliver(&mut native, WHILE);
    assert!(
        window_count(key, "renders.figure") >= drawn + 10,
        "with motion on the figure tumbles"
    );

    // the frame that shows it still is the one the switch draws
    set_motion(&app, false, &mut native);
    let drawn = window_count(key, "renders.figure");
    ducktape_host::frames::deliver(&mut native, WHILE);
    assert_eq!(
        window_count(key, "renders.figure"),
        drawn,
        "the still figure drew on"
    );

    set_motion(&app, true, &mut native);
    ducktape_host::frames::deliver(&mut native, WHILE);
    assert!(
        window_count(key, "renders.figure") >= drawn + 10,
        "switched on again, the figure stayed still"
    );
}

#[gpui_kit::test]
fn the_window_draws_for_the_figure_and_not_the_breath(cx: &mut TestAppContext) {
    let _on = crate::perf::on_for_test();
    let (app, key, view, mut native) = console(cx);
    native.update(|_, cx| cx.set_reduce_motion(false));
    native.update(|window, _| window.activate_window());
    set_motion(&app, true, &mut native);
    polled(&app, status(7), &mut native);
    reconnecting(&app, &mut native);
    bare_desk(&app, &view, &mut native);
    for _ in 0..4 {
        frame(&mut native);
    }
    let at_rest = |name: &'static str| window_count(key, name);
    let cached = ["renders.empty", "renders.chrome", "renders.toast"];
    let still = cached.map(at_rest);
    let figure = window_count(key, "renders.figure");
    let interval = native
        .update(|window, cx| window.refresh_interval(cx))
        .unwrap();
    let drawn = window_count(key, "renders");
    for _ in 0..std::time::Duration::from_secs(1).as_nanos() / interval.as_nanos() {
        ducktape_host::frames::deliver(&mut native, interval);
    }
    let instants = window_count(key, "renders.figure") - figure;
    assert_eq!(window_count(key, "renders"), drawn, "the window drew");
    assert_eq!(
        cached.map(at_rest),
        still,
        "a frame of the figure drew the desk's words, the bar or the footer"
    );
    assert!(
        (29..=31).contains(&instants),
        "the figure draws at 30 instants a second: {instants}"
    );
}

/// The system asking for less motion, or the motion switch off: the bare
/// desk's breath and figure hold still, and the window draws nothing over
/// two seconds.
#[gpui_kit::test]
fn a_still_desk_draws_no_frame(cx: &mut TestAppContext) {
    let _on = crate::perf::on_for_test();
    let (app, key, view, mut native) = console(cx);
    native.update(|_, cx| cx.set_reduce_motion(false));
    native.update(|window, _| window.activate_window());
    set_motion(&app, true, &mut native);
    polled(&app, status(7), &mut native);
    bare_desk(&app, &view, &mut native);
    let run = |native: &mut VisualTestContext, ms: u64| {
        ducktape_host::frames::deliver(native, std::time::Duration::from_millis(ms));
    };
    run(&mut native, 400);
    assert!(window_count(key, "renders.figure") > 1, "the figure moved");
    for (reduce, motion) in [(true, true), (false, false)] {
        native.update(|_, cx| cx.set_reduce_motion(reduce));
        set_motion(&app, motion, &mut native);
        // the frame that shows them still, and a tick already waiting
        run(&mut native, 200);
        let drawn = window_count(key, "renders");
        run(&mut native, 2000);
        assert_eq!(
            window_count(key, "renders"),
            drawn,
            "less motion asked {reduce}, the switch {motion}: the window drew"
        );
    }
}

#[gpui_kit::test]
fn a_desk_behind_another_window_draws_no_frame(cx: &mut TestAppContext) {
    let _on = crate::perf::on_for_test();
    let (app, key, view, mut native) = console(cx);
    native.update(|_, cx| cx.set_reduce_motion(false));
    native.update(|window, _| window.activate_window());
    set_motion(&app, true, &mut native);
    polled(&app, status(7), &mut native);
    reconnecting(&app, &mut native);
    bare_desk(&app, &view, &mut native);
    let run = |native: &mut VisualTestContext, ms: u64| {
        ducktape_host::frames::deliver(native, std::time::Duration::from_millis(ms));
    };
    run(&mut native, 400);
    assert!(window_count(key, "renders.figure") > 1, "the figure moved");
    native.deactivate_window();
    run(&mut native, 200);
    let drawn = window_count(key, "renders");
    run(&mut native, 2000);
    assert_eq!(
        window_count(key, "renders"),
        drawn,
        "a window behind another drew"
    );
    native.update(|window, _| window.activate_window());
    run(&mut native, 200);
    let figure = window_count(key, "renders.figure");
    run(&mut native, 1000);
    assert!(
        window_count(key, "renders.figure") >= figure + 29,
        "in front again, the figure held still"
    );
    native
        .executor()
        .advance_clock(std::time::Duration::from_millis(500));
    assert!(
        native.update(|window, cx| window.simulate_motion(cx)),
        "in front again, the breath held still"
    );
}

/// The system stops asking for less motion: the bare desk's figure
/// tumbles again, from the frame that redraws the window (AX-122).
#[gpui_kit::test]
fn the_figure_moves_again_when_less_motion_is_no_longer_asked(cx: &mut TestAppContext) {
    let _on = crate::perf::on_for_test();
    let (app, key, view, mut native) = console(cx);
    native.update(|_, cx| cx.set_reduce_motion(false));
    native.update(|window, _| window.activate_window());
    set_motion(&app, true, &mut native);
    bare_desk(&app, &view, &mut native);
    let second = |native: &mut VisualTestContext| {
        let drawn = window_count(key, "renders.figure");
        ducktape_host::frames::deliver(native, std::time::Duration::from_secs(1));
        window_count(key, "renders.figure") - drawn
    };
    native.update(|_, cx| cx.set_reduce_motion(true));
    second(&mut native);
    assert_eq!(
        second(&mut native),
        0,
        "asked for less motion, it holds still"
    );
    native.update(|_, cx| cx.set_reduce_motion(false));
    let moved = second(&mut native);
    assert!(
        moved >= 29,
        "no longer asked, it drew {moved} frames in a second"
    );
}

#[gpui_kit::test]
fn a_dialog_over_the_bare_desk_holds_its_figure(cx: &mut TestAppContext) {
    let _on = crate::perf::on_for_test();
    let (app, key, view, mut native) = console(cx);
    native.update(|_, cx| cx.set_reduce_motion(false));
    native.update(|window, _| window.activate_window());
    set_motion(&app, true, &mut native);
    bare_desk(&app, &view, &mut native);
    let second = |native: &mut VisualTestContext| {
        let drawn = window_count(key, "renders.figure");
        ducktape_host::frames::deliver(native, std::time::Duration::from_secs(1));
        window_count(key, "renders.figure") - drawn
    };
    assert!(second(&mut native) >= 29, "the bare desk's figure moves");
    for (open, moves) in [
        (Some(Overlay::Approve), false),
        (Some(Overlay::Menu(Popover::Node)), true),
        (Some(Overlay::Spotlight), false),
        (None, true),
    ] {
        show(&view, open, &mut native);
        ducktape_host::frames::deliver(&mut native, std::time::Duration::from_millis(200));
        let drawn = second(&mut native);
        assert_eq!(drawn >= 29, moves, "under {open:?} it drew {drawn} times");
        assert_eq!(drawn == 0, !moves, "under {open:?} it drew {drawn} times");
    }
}

/// The bare desk reads the programs off the `Rail`, not the model: a
/// roster change draws it once, with no dispatch between.
#[gpui_kit::test]
fn a_roster_change_redraws_the_bare_desk(cx: &mut TestAppContext) {
    let _on = crate::perf::on_for_test();
    let (app, key, view, mut native) = console(cx);
    // a still figure: its frames are not the roster's
    set_motion(&app, false, &mut native);
    pane(&view, PaneMessage::Close(0), &mut native);
    assert_eq!(panes(&mut native, &view).0, 0, "the desk is bare");
    let drawn = window_count(key, "renders.empty");
    app.rail.update(&mut native, |rail, cx| {
        rail.read_off(crate::runtime::Roster::listing(&["bare-desk-view"]), cx)
    });
    native.run_until_parked();
    assert_eq!(
        window_count(key, "renders.empty"),
        drawn + 1,
        "the roster moved and the bare desk did not draw once"
    );
}

/// The keys going to an empty window's own box (a press on its
/// background, or the keys coming back to it with the window) go on to its
/// field, so typing starts at once: in front, and again when the window
/// comes back to the front; not while the keyboard holds the window.
#[gpui_kit::test]
fn the_command_field_takes_the_keys_when_its_pane_comes_to_the_front(cx: &mut TestAppContext) {
    let (_, _, view, mut native) = console(cx);
    // gpui reports focus moves only in the active window
    native.update(|window, _| window.activate_window());
    key(&mut native, "secondary-n");
    settle(&mut native);
    let focused = |native: &mut VisualTestContext| native.update(|window, cx| window.focused(cx));
    let own = native.update(|_, cx| {
        let view = view.read(cx);
        let layout = view.layout(cx);
        assert!(
            layout.panes[layout.focused()].is_empty(),
            "⌘N: an empty window"
        );
        view.panes.read(cx).pane_keys[&layout.panes[layout.focused()].instance]
            .0
            .clone()
    });
    let field = focused(&mut native);
    assert!(
        field.is_some() && field.as_ref() != Some(&own),
        "⌘N: the field has the keys"
    );

    // a press on the window's background gives the keys to its box
    native.update(|window, cx| own.focus(window, cx));
    settle(&mut native);
    assert_eq!(focused(&mut native), field, "the box kept the keys");

    key(&mut native, "secondary-1");
    settle(&mut native);
    assert_ne!(focused(&mut native), field);
    key(&mut native, "secondary-2");
    settle(&mut native);
    assert_eq!(
        focused(&mut native),
        field,
        "back in front, the keys are not in the field"
    );
}

/// Help greets a new account and is plain help otherwise, and a Help
/// window already showing follows the model when that changes.
#[gpui_kit::test]
fn help_greets_a_new_account_and_titles_otherwise(cx: &mut TestAppContext) {
    let (app, _, _, mut native) = console(cx);
    let title = |native: &mut VisualTestContext| {
        let nodes = native.update(draw);
        let page = nodes
            .as_array()
            .unwrap()
            .iter()
            .find(|node| node["id"] == "console:help/page")
            .unwrap_or_else(|| panic!("no help page: {nodes}"));
        let heading = nodes
            .as_array()
            .unwrap()
            .iter()
            .find(|node| node["id"] == "console:heading" && node["role"] == "Heading")
            .unwrap_or_else(|| panic!("no heading: {nodes}"));
        assert_eq!(
            page["name"], heading["name"],
            "the page is named by its heading"
        );
        heading["name"].as_str().unwrap().to_owned()
    };
    open_help(&app, &mut native);
    assert_eq!(title(&mut native), "Ducktape help");
    // a new account lands on it greeted (`Account::welcome`)
    app.account.update(&mut native, |account, cx| {
        let mut state = account.get().clone();
        state.welcome = true;
        account.seed(state, None, None, cx);
    });
    assert_eq!(title(&mut native), "Welcome to Ducktape");
    // asked for again, it is just help
    open_help(&app, &mut native);
    assert_eq!(title(&mut native), "Ducktape help");
}

fn focus_control(id: &str, window: &mut Window, cx: &mut gpui_kit::App) {
    for _ in 0..64 {
        draw(window, cx);
        let held = super::layers::tests::holding(window, cx);
        if held.is_some_and(|held| held.borrow().id == id) {
            return;
        }
        window.focus_next(cx);
    }
    panic!("Tab never reached {id}");
}

/// The window itself takes the keys once its last pane leaves, wherever
/// they were (the bar, here); while something open over the desk holds
/// them it keeps them, and they go to the window when it closes.
#[gpui_kit::test]
fn the_window_takes_the_keys_when_its_last_pane_leaves(cx: &mut TestAppContext) {
    let (app, _, view, mut native) = console(cx);
    let root_has_them = |native: &mut VisualTestContext| {
        native.update(|window, cx| view.read(cx).focus.is_focused(window))
    };
    settle(&mut native);
    native.update(|window, cx| focus_control("rail-connection", window, cx));
    settle(&mut native);
    assert!(!root_has_them(&mut native));
    pane(&view, PaneMessage::Close(0), &mut native);
    settle(&mut native);
    assert_eq!(panes(&mut native, &view).0, 0);
    assert!(root_has_them(&mut native), "the keys stayed on the bar");

    // Settings open over the desk when its last pane leaves
    self::key(&mut native, "secondary-n");
    settle(&mut native);
    show(
        &view,
        Some(Overlay::Settings(SettingsPage::Appearance)),
        &mut native,
    );
    settle(&mut native);
    pane(&view, PaneMessage::Close(0), &mut native);
    settle(&mut native);
    native.update(|window, cx| {
        assert!(
            view.read(cx)
                .dialogs()
                .read(cx)
                .modal
                .contains_focused(window, cx),
            "the last pane leaving took the keys from Settings"
        )
    });
    show(&view, None, &mut native);
    settle(&mut native);
    assert!(
        root_has_them(&mut native),
        "Settings closed over a bare desk"
    );
    // and a later model notify leaves them where they went next
    native.update(|window, cx| focus_control("rail-connection", window, cx));
    settle(&mut native);
    toast(&app, "saved", &mut native);
    settle(&mut native);
    assert!(
        !root_has_them(&mut native),
        "a later notify pulled the keys back to the root"
    );
}

/// A pane whose seat holds both a tree and a standin draws the standin: a
/// view that traps after its tree mounted shows "This screen stopped" and
/// its Retry, not the frozen tree.
#[gpui_kit::test]
fn a_trapped_view_shows_its_standin(cx: &mut TestAppContext) {
    const PROGRAM: &str = "pane-trapped-view";
    let (app, _, view, mut native) = console(cx);
    crate::runtime::seat_for_test(&app.net.network, PROGRAM, 400);
    pane(&view, PaneMessage::Select(PROGRAM), &mut native);
    let (instance, before) = native.update(|window, cx| {
        let nodes = draw(window, cx);
        let layout = view.read(cx).layout(cx);
        let pane = layout
            .panes
            .iter()
            .find(|pane| pane.program() == Some(PROGRAM))
            .unwrap();
        let seat = app.seats.read(cx).seat(pane.instance).unwrap();
        (seat.read(cx).instance(), ids(&nodes))
    });
    let unavailable = "console:view-unavailable".to_owned();
    assert!(
        !before.contains(&unavailable),
        "a live view shows no standin: {before:?}"
    );
    crate::runtime::fault_for_test(&app.net.network, PROGRAM, instance);
    native.run_until_parked();
    let after = native.update(|window, cx| ids(&draw(window, cx)));
    assert!(
        after.contains(&unavailable),
        "the trapped view shows its standin over the tree it keeps: {after:?}"
    );
    assert!(
        after.contains(&"console:view-retry".to_owned()),
        "{after:?}"
    );
    assert!(
        after.contains(&"console:view-report".to_owned()),
        "{after:?}"
    );
    native.update(|window, cx| press("view-report-copy", window, cx));
    let copied = native.read_from_clipboard().and_then(|item| item.text());
    assert!(copied.is_some_and(|copied| !copied.trim().is_empty()));
    super::layers::tests::frame(&mut native);
    let checked = native.update(|window, _| window.drawn_as("done-for-a-moment").count());
    assert_eq!(checked, 1, "nothing shows that it was copied");
}

/// A popped-out pane's seat is placed in the new window as soon as that
/// window opens, not at the next dispatch: a view's Focus right after
/// the pop-out runs in the window the pane is in.
#[gpui_kit::test]
fn a_popped_out_seat_moves_into_its_window_when_it_opens(cx: &mut TestAppContext) {
    const PROGRAM: &str = "pane-popout-place-view";
    let (app, key, view, mut native) = console(cx);
    crate::runtime::seat_for_test(&app.net.network, PROGRAM, 400);
    pane(&view, PaneMessage::Select(PROGRAM), &mut native);
    let (index, instance) = native.update(|_, cx| {
        let layout = view.read(cx).layout(cx);
        let index = layout
            .panes
            .iter()
            .position(|pane| pane.program() == Some(PROGRAM))
            .unwrap();
        (index, layout.panes[index].instance)
    });
    let seat = native.update(|_, cx| app.seats.read(cx).seat(instance).unwrap());
    assert_eq!(
        seat.read_with(&native, |seat, _| seat.window()),
        Some(native.update(|_, cx| app.windows.read(cx).handles()[&key])),
        "the seat starts in the console"
    );
    // the pane leaves for a window of its own, which `Windows` opens
    for control in ["more", "popout"] {
        native.update(|window, cx| press(&format!("pane/{index}/{control}"), window, cx));
    }
    native.run_until_parked();
    let (_, popped_handle, _) = popped(&app, key, &mut native);
    assert_eq!(
        seat.read_with(&native, |seat, _| seat.window()),
        Some(popped_handle),
        "the seat moved into the popped-out window as it opened"
    );
}

/// A field that a view draws.
fn a_views_field(name: &str) -> view_wire::Node {
    use gpui_kit::Styled as _;
    view_wire::Node::Field {
        options: Box::new(view_wire::InputOptions {
            label: name.into(),
            ..Default::default()
        }),
        id: view_wire::ElementIdWire::Name(name.to_owned().into()),
        multiline: false,
        cursor: Default::default(),
        generation: 1,
        revision: 0,
        tokens: Default::default(),
        claims: Default::default(),
        marks: Default::default(),
        edge_claims: Default::default(),
        conceal: Default::default(),
        placeholder: String::new(),
        value: String::new(),
        on_change: Some(1),
        on_key: None,
        on_submit: None,
        secure: false,
        style: crate::render::test_style(gpui_kit::div().w(px(200.)).h(px(24.)).style().clone()),
        language: None,
        drawn_tokens: Default::default(),
        children: Vec::new(),
    }
}

/// A pane picked in Spotlight hands the keys by its view's first frame, as
/// the draw that showed that frame did while the view ticked on the draw
/// path: a view whose first frame has no control keeps them on the pane's
/// box even though its second frame, ticked before that draw (props, a
/// reply, a busy frame), has a field. The seat holds that second tick
/// until the first's frame has drawn (`Seat::turn`, one tick per draw).
#[gpui_kit::test]
fn a_pane_picked_in_spotlight_hands_the_keys_by_its_first_frame(cx: &mut TestAppContext) {
    const PROGRAM: &str = "pane-first-frame-view";
    let field = a_views_field("search");
    let (app, _, view, mut native) = console(cx);
    settle(&mut native);
    key(&mut native, "secondary-k");
    settle(&mut native);
    crate::runtime::seat_frames_for_test(
        &app.net.network,
        PROGRAM,
        200,
        view_wire::Node::empty(),
        field,
    );
    run_spot(&view, Spot::Open(PROGRAM), &mut native);
    settle(&mut native);
    let field = native.update(|window, cx| {
        draw(window, cx);
        let (_, _, tree) = app
            .seats
            .read(cx)
            .seated(cx)
            .into_iter()
            .find(|(_, program, _)| *program == PROGRAM)
            .expect("the view is seated");
        tree.read(cx)
            .inspect(window, cx)
            .into_iter()
            .any(|node| node.path == "search")
    });
    assert!(field, "the second frame's field is up");
    native.update(|window, cx| {
        let view = view.read(cx);
        let layout = view.layout(cx);
        let own = view.panes.read(cx).pane_keys[&layout.panes[layout.focused()].instance]
            .0
            .clone();
        assert!(
            own.is_focused(window),
            "the box keeps the keys, its first frame had no control: {:?}",
            window.focused(cx)
        );
    });
}

/// A wake of one pane's seat (here a load landing: a fresh tree) draws that
/// pane's tree again and no other pane's. Each body is cached on its own
/// under the uncached layer and pane views (P6), so the sibling's tree
/// hits; the pane views themselves render with the window, so
/// `renders.pane.1` is not asserted flat.
#[gpui_kit::test]
fn a_pane_wake_re_renders_its_tree_and_not_the_siblings(cx: &mut TestAppContext) {
    const FIRST: &str = "pane-wake-first-view";
    const SECOND: &str = "pane-wake-second-view";
    let _on = crate::perf::on_for_test();
    let (app, key, view, mut native) = console(cx);
    crate::runtime::seat_drawing_for_test(&app.net.network, FIRST, 400, line("first"));
    crate::runtime::seat_drawing_for_test(&app.net.network, SECOND, 400, line("second"));
    pane(&view, PaneMessage::Select(FIRST), &mut native);
    pane(&view, PaneMessage::Another(SECOND.into()), &mut native);
    pane(&view, PaneMessage::Carry(layout::Side::Right), &mut native);
    for _ in 0..8 {
        frame(&mut native);
    }
    let (first, second) = (tree_renders(FIRST), tree_renders(SECOND));
    assert!(first > 0 && second > 0, "both trees drew");
    let panes = window_count(key, "renders.panes");
    // the first seat wakes: its view lands again, a fresh tree
    crate::runtime::seat_drawing_for_test(&app.net.network, FIRST, 400, line("first again"));
    for _ in 0..4 {
        frame(&mut native);
    }
    assert_eq!(
        tree_renders(FIRST),
        first + 1,
        "the woken pane's tree drew once"
    );
    assert_eq!(
        tree_renders(SECOND),
        second,
        "the sibling's tree drew again"
    );
    assert!(
        window_count(key, "renders.panes") > panes,
        "the layer drew with the window"
    );
}

/// The keys going to another pane and a window coming to the front draw what shows them, and no
/// view's tree: a switch that draws every pane costs what every view on the desk weighs.
#[gpui_kit::test]
fn a_switch_between_panes_or_windows_renders_no_view_tree(cx: &mut TestAppContext) {
    const VIEWS: [&str; 3] = [
        "pane-switch-one-view",
        "pane-switch-two-view",
        "pane-switch-out-view",
    ];
    let _on = crate::perf::on_for_test();
    let (app, key, view, mut native) = console(cx);
    set_motion(&app, false, &mut native);
    for name in VIEWS {
        crate::runtime::seat_drawing_for_test(&app.net.network, name, 400, line(name));
        pane(&view, PaneMessage::Another(name.into()), &mut native);
    }
    let (_, out, _) = pop_out(&app, key, &view, &mut native);
    pane(&view, PaneMessage::Focus(2), &mut native);
    pane(&view, PaneMessage::Carry(layout::Side::Right), &mut native);
    let mut windows = [VisualTestContext::from_window(out, &native), native];
    let settled = |windows: &mut [VisualTestContext; 2]| {
        for _ in 0..8 {
            for native in windows.iter_mut() {
                native.simulate_display_frame();
                native.run_until_parked();
            }
        }
        VIEWS.map(tree_renders)
    };
    let drawn = settled(&mut windows);
    assert!(drawn.iter().all(|renders| *renders > 0), "{drawn:?}");
    for at in [1, 0, 1] {
        windows[at].update(|window, _| window.activate_window());
        assert_eq!(settled(&mut windows), drawn, "window {at} to the front");
    }
    for at in [1, 2, 1] {
        pane(&view, PaneMessage::Focus(at), &mut windows[1]);
        let focused = windows[1].update(|_, cx| view.read(cx).layout(cx).focused());
        assert_eq!(focused, at);
        assert_eq!(settled(&mut windows), drawn, "the keys to pane {at}");
    }
}

const PICTURE: u32 = 0xff0000;

/// A room whose picture stands small in its message, or large over the page once it is `open`: the
/// one goes to the other over everything the room draws.
fn pictured(open: bool) -> view_wire::Node {
    use gpui_kit::{Styled as _, div};
    let boxed = |id: &str, mut look: gpui_kit::Div, motion, children| {
        view_wire::Node::Container(view_wire::ContainerNode {
            id: Some(view_wire::ElementIdWire::Name(id.to_owned().into())),
            style: crate::render::test_style(look.style().clone()),
            interactivity: Some(Box::new(view_wire::Interactivity {
                motion,
                ..Default::default()
            })),
            children,
        })
    };
    let picture = |side: f32| {
        let motion = view_wire::Motion {
            moves: Some(view_wire::Moves {
                timing: view_wire::Timing {
                    duration_ms: 200,
                    ..Default::default()
                },
                name: Some("picture".to_owned()),
                above: true,
                ..Default::default()
            }),
            ..Default::default()
        };
        let look = div().size(px(side)).bg(gpui_kit::rgb(PICTURE));
        boxed("picture", look, Some(Box::new(motion)), Vec::new())
    };
    let (small, large) = match open {
        true => (Vec::new(), vec![picture(160.)]),
        false => (vec![picture(40.)], Vec::new()),
    };
    let places = vec![
        boxed("message", div().h(px(60.)), None, small),
        boxed("whole", div().h(px(200.)), None, large),
    ];
    boxed("room", div().size_full(), None, places)
}

/// Where the picture of [`pictured`] is seen, in the window's own pixels.
fn picture_seen(native: &mut VisualTestContext) -> Vec<[i32; 4]> {
    let quads = native.update(|window, _| window.painted_quads());
    let red = Some(gpui_kit::rgb(PICTURE).into());
    let pictures = (quads.iter()).filter(|quad| quad.background.as_solid() == red);
    pictures
        .map(|quad| {
            let painted = quad.transformation.transform_bounds(quad.bounds);
            let seen = painted.intersect(&quad.content_mask.bounds);
            let (at, size) = (seen.origin, seen.size);
            [at.x, at.y, size.width, size.height].map(|side| side.0.round() as i32)
        })
        .collect()
}

/// A picture opened and put back lies in its place, and its room is not drawn anew, as a window
/// opens beside the room and closes again.
#[gpui_kit::test]
fn a_picture_put_back_lies_still_as_a_window_opens_and_closes_beside_its_own(
    cx: &mut TestAppContext,
) {
    const FRONT: &str = "pane-picture-front-view";
    const ROOM: &str = "pane-picture-room-view";
    const NOW: &str = "pane-picture-now-view";
    let _on = crate::perf::on_for_test();
    let (app, _, view, mut native) = console(cx);
    for name in [FRONT, NOW] {
        crate::runtime::seat_drawing_for_test(&app.net.network, name, 400, line(name));
    }
    crate::runtime::seat_drawn_once_for_test(&app.net.network, ROOM, 400, pictured(false));
    pane(&view, PaneMessage::Select(FRONT), &mut native);
    pane(&view, PaneMessage::Another(ROOM.into()), &mut native);
    pane(&view, PaneMessage::Carry(layout::Side::Right), &mut native);
    pane(&view, PaneMessage::Focus(0), &mut native);
    let passes = |count: usize, native: &mut VisualTestContext| {
        for _ in 0..count {
            let time = std::time::Duration::from_millis(16);
            native.executor().advance_clock(time);
            frame(native);
        }
    };
    passes(8, &mut native);
    let tree = native.update(|_, cx| {
        let instance = view.read(cx).layout(cx).panes[1].instance;
        let seat = app.seats.read(cx).seat(instance).expect("the room's seat");
        seat.read(cx).tree().expect("the room is drawn")
    });
    let small = picture_seen(&mut native);
    assert_eq!(small.len(), 1, "{small:?}");
    for open in [true, false] {
        tree.update(&mut native, |tree, cx| {
            tree.replace(pictured(open), &[], cx)
        });
        passes(24, &mut native);
    }
    assert_eq!(picture_seen(&mut native), small, "back in its place");
    let drawn = tree_renders(ROOM);
    for (panes, message) in [
        (3, PaneMessage::Another(NOW.into())),
        (2, PaneMessage::Close(1)),
    ] {
        pane(&view, message, &mut native);
        for passed in 0..16 {
            passes(1, &mut native);
            let seen = picture_seen(&mut native);
            assert_eq!(seen, small, "{panes} windows, frame {passed}");
        }
        let there = native.update(|_, cx| view.read(cx).layout(cx).panes.len());
        assert_eq!(there, panes);
    }
    assert_eq!(tree_renders(ROOM), drawn, "the room was drawn anew");
}

/// The desk's size reaches the model from the frame's callback, after the
/// frame that measured it, never from the draw itself; and a frame at a
/// size the model already has commits nothing.
#[gpui_kit::test]
fn the_desk_size_is_committed_after_the_frame_not_during_it(cx: &mut TestAppContext) {
    let (app, _, view, mut native) = console(cx);
    set_motion(&app, false, &mut native);
    ducktape_host::frames::deliver(&mut native, std::time::Duration::from_secs(1) / 30);
    let desk =
        |native: &mut VisualTestContext| native.update(|_, cx| view.read(cx).layout(cx).desk);
    // the fixture delivered the first frame's callback
    let column = DESK_AT.0;
    assert_eq!(desk(&mut native), Some((1280. - column, 800.)));
    native.simulate_resize(size(px(1000.), px(700.)));
    native.run_until_parked();
    // the window drew at its new size; the model still has the old one
    native.update(|window, cx| {
        ducktape_host::render::draw_frame(window, cx);
    });
    assert_eq!(
        desk(&mut native),
        Some((1280. - column, 800.)),
        "the draw itself moved the desk"
    );
    let ran = native.update(|window, cx| window.simulate_next_frame(cx));
    assert!(ran > 0, "the frame asked for no callback");
    assert_eq!(desk(&mut native), Some((1000. - column, 700.)));
    // the same size again: nothing to commit, no callback asked for
    native.update(|window, cx| {
        ducktape_host::render::draw_frame(window, cx);
    });
    assert_eq!(
        native.update(|window, cx| window.simulate_next_frame(cx)),
        0,
        "a frame at the same size asked for a callback"
    );
    assert_eq!(desk(&mut native), Some((1000. - column, 700.)));
}

/// What opens or closes over the desk reaches the panes by their window's
/// `Overlays` alone: the layer draws again, so the handoff after its draw
/// (`keys_move`) sees it, with nothing else drawing the window.
#[gpui_kit::test]
fn an_overlay_moving_draws_the_panes_by_its_slice_alone(cx: &mut TestAppContext) {
    let _on = crate::perf::on_for_test();
    let (app, key, _, mut native) = console(cx);
    native.run_until_parked();
    let overlays = app.windows.read_with(&native, |windows, _| {
        windows.own(key).expect("the console").overlays.clone()
    });
    for overlay in [Some(Overlay::Spotlight), None] {
        let before = window_count(key, "renders.panes");
        overlays.update(&mut native, |overlays, cx| match overlay {
            Some(overlay) => overlays.open(overlay, cx),
            None => overlays.close(Overlay::Spotlight, cx),
        });
        native.run_until_parked();
        assert!(
            window_count(key, "renders.panes") > before,
            "{overlay:?} over the desk and the panes did not draw"
        );
    }
}

#[gpui_kit::test]
fn the_memory_window_comes_with_debug_mode_and_asks_for_no_frame(cx: &mut TestAppContext) {
    let _on = crate::perf::on_for_test();
    let mut seed = super::layers::tests::Seed::boot();
    seed.roster = Default::default();
    seed.center = Default::default();
    seed.screen = super::entities::Screen::Desk;
    seed.active = Some("pane-ax-test");
    seed.account.key = ducktape_host::backend::KeySeat::Open("ab".into());
    seed.account.account = Some(Some((7, "ada".into())));
    let (app, key, view, mut native) = super::layers::tests::open_console(seed, cx);
    native.update(|_, cx| cx.set_reduce_motion(true));
    set_motion(&app, false, &mut native);
    polled(&app, status(7), &mut native);
    let menu = |native: &mut VisualTestContext| {
        show(&view, Some(Overlay::Menu(Popover::Account)), native);
        ids(&native.update(draw))
    };
    let offers = |ids: &[String]| {
        ids.iter()
            .any(|id| id.rsplit(['/', ':']).next() == Some("account-memory"))
    };
    let shown = menu(&mut native);
    assert!(!offers(&shown), "Memory without debug mode in {shown:?}");
    app.prefs
        .update(&mut native, |prefs, cx| prefs.set_debug(true, cx));
    let shown = menu(&mut native);
    assert!(offers(&shown), "no Memory with debug mode in {shown:?}");
    native.update(|window, cx| press("account-memory", window, cx));
    let shown = ids(&native.update(draw));
    for want in ["memory/heading", "memory/regions", "memory/os"] {
        assert!(
            shown.iter().any(|id| id.ends_with(want)),
            "{want} in {shown:?}"
        );
    }
    native.update(|window, cx| press("memory/regions", window, cx));
    let run = |native: &mut VisualTestContext, ms: u64| {
        ducktape_host::frames::deliver(native, std::time::Duration::from_millis(ms));
    };
    run(&mut native, 1000);
    let drawn = window_count(key, "renders");
    run(&mut native, 2000);
    assert_eq!(
        window_count(key, "renders"),
        drawn,
        "the Memory window asked for frames"
    );
}

#[gpui_kit::test]
fn a_pane_is_hidden_under_another_beside_one_alone_and_in_a_hidden_window(cx: &mut TestAppContext) {
    const FRONT: &str = "pane-presented-front-view";
    const BACK: &str = "pane-presented-back-view";
    let (app, _, view, mut native) = console(cx);
    crate::runtime::seat_for_test(&app.net.network, BACK, 400);
    crate::runtime::seat_for_test(&app.net.network, FRONT, 400);
    pane(&view, PaneMessage::Select(BACK), &mut native);
    pane(&view, PaneMessage::Another(FRONT.into()), &mut native);
    let hidden = |program: &str, native: &mut VisualTestContext| {
        native.update(|_, cx| {
            let layout = view.read(cx).layout(cx);
            let pane = layout
                .panes
                .iter()
                .find(|pane| pane.program() == Some(program))
                .expect("the pane opened");
            let seat = app.seats.read(cx).seat(pane.instance).expect("seated");
            seat.read(cx).placed().hidden
        })
    };
    assert!(!hidden(FRONT, &mut native));
    assert!(hidden(BACK, &mut native), "under it");
    let right = PaneMessage::Carry(layout::Side::Right);
    for (message, back_is_hidden) in [
        (right, false),
        (PaneMessage::Alone(1), true),
        (PaneMessage::Alone(1), false),
    ] {
        pane(&view, message, &mut native);
        assert!(!hidden(FRONT, &mut native), "{message:?}");
        assert_eq!(hidden(BACK, &mut native), back_is_hidden, "{message:?}");
    }
    native.simulate_visibility_change(gpui_kit::WindowVisibility::Hidden);
    native.run_until_parked();
    assert!(hidden(FRONT, &mut native), "its window hidden");
    assert!(hidden(BACK, &mut native), "its window hidden");
    native.simulate_visibility_change(gpui_kit::WindowVisibility::Visible);
    native.run_until_parked();
    assert!(!hidden(FRONT, &mut native), "its window presented again");
    assert!(!hidden(BACK, &mut native), "its window presented again");
}

#[gpui_kit::test]
fn a_pane_under_another_is_told_nobody_sees_it_and_beside_it_that_they_do(cx: &mut TestAppContext) {
    const OVER: &str = "pane-over-view";
    const UNDER: &str = "pane-under-view";
    let (app, _, view, mut native) = console(cx);
    crate::runtime::seat_for_test(&app.net.network, UNDER, 320);
    crate::runtime::seat_for_test(&app.net.network, OVER, 320);
    native.update(|window, _| window.activate_window());
    pane(&view, PaneMessage::Select(UNDER), &mut native);
    pane(&view, PaneMessage::Another(OVER.into()), &mut native);
    let drawn_and_seen = |native: &mut VisualTestContext| {
        native.update(|_, cx| {
            let layout = view.read(cx).layout(cx);
            [UNDER, OVER].map(|program| {
                let pane = (layout.panes.iter()).find(|pane| pane.program() == Some(program));
                let instance = pane.expect("the pane opened").instance;
                let seat = app.seats.read(cx).seat(instance).expect("seated");
                (!seat.read(cx).placed().hidden, seat.read(cx).in_front())
            })
        })
    };
    assert_eq!(drawn_and_seen(&mut native), [(false, false), (true, true)]);
    let right = PaneMessage::Carry(layout::Side::Right);
    pane(&view, right, &mut native);
    native.run_until_parked();
    assert_eq!(drawn_and_seen(&mut native), [(true, true); 2], "beside it");
}

#[test]
fn a_panes_link_names_its_program_and_the_route_its_view_shows() {
    use crate::ui::layout::{Content, Pane};
    let chain = "testkit#0a1b2c3d";
    let link_of = |content: Content, showing: Option<&str>| {
        let mut pane = Pane::new(content);
        pane.showing = showing.map(str::to_owned);
        pane.link(chain)
    };
    let link = |program: &'static str, showing| link_of(program.into(), showing);
    assert_eq!(
        link("ducktape-industries/monitor", Some("agents/17/metrics/7d")).as_deref(),
        Some("duck://testkit-0a1b2c3d/@ducktape-industries/monitor/agents/17/metrics/7d")
    );
    assert_eq!(
        link("chat", Some("general")).as_deref(),
        Some("duck://testkit-0a1b2c3d/chat/general")
    );
    assert_eq!(
        link("files", None).as_deref(),
        Some("duck://testkit-0a1b2c3d/files")
    );
    assert_eq!(
        link("files", Some("")).as_deref(),
        Some("duck://testkit-0a1b2c3d/files")
    );
    assert_eq!(
        link("files", Some("home//x")).as_deref(),
        Some("duck://testkit-0a1b2c3d/files")
    );
    let review = link("forge", Some("forge:web:3/42")).expect("a link");
    assert_eq!(
        ducklink::Link::parse(&review).expect("it parses").tail,
        ["forge:web:3", "42"]
    );
    let artifact = "duck://testkit-0a1b2c3d/files/shared/design/system.html";
    assert_eq!(
        link_of(Content::Artifact, Some(artifact)).as_deref(),
        Some(artifact)
    );
    assert_eq!(link_of(Content::Artifact, None), None);
    assert_eq!(link_of(Content::Empty, Some("x")), None);
}

#[gpui_kit::test]
fn copy_link_copies_the_route_the_panes_view_shows(cx: &mut TestAppContext) {
    let mut seed = super::layers::tests::Seed::boot();
    seed.roster = Default::default();
    seed.center = Default::default();
    seed.screen = super::entities::Screen::Desk;
    seed.active = Some("pane-ax-test");
    seed.session.chain = "testkit#0a1b2c3d".into();
    let (_, _, view, mut native) = super::layers::tests::open_console(seed, cx);
    let copied = |native: &mut VisualTestContext| {
        native.update(|window, cx| press("pane/0/more", window, cx));
        native.update(|window, cx| press("pane/0/copy-link", window, cx));
        native.read_from_clipboard().and_then(|item| item.text())
    };
    let checked = |native: &mut VisualTestContext| {
        super::layers::tests::frame(native);
        native.update(|window, _| window.drawn_as("done-for-a-moment").count())
    };
    assert_eq!(checked(&mut native), 0);
    assert_eq!(
        copied(&mut native).as_deref(),
        Some("duck://testkit-0a1b2c3d/pane-ax-test")
    );
    assert_eq!(checked(&mut native), 1, "nothing shows that it was copied");
    native.update(|_, cx| {
        let desk = view.read(cx).desk.clone();
        let instance = desk.read(cx).get().panes[0].instance;
        desk.update(cx, |desk, cx| {
            desk.set_showing(instance, "agents/17/metrics/7d".into(), cx)
        });
    });
    assert_eq!(
        copied(&mut native).as_deref(),
        Some("duck://testkit-0a1b2c3d/pane-ax-test/agents/17/metrics/7d")
    );
}

/// What a window's strip keeps goes with the window: its link stays marked as copied while another
/// opens before it and closes again.
#[gpui_kit::test]
fn a_copied_link_stays_marked_as_a_window_opens_and_closes_before_its_own(cx: &mut TestAppContext) {
    const LINKED: &str = "pane-ax-test";
    let mut seed = super::layers::tests::Seed::boot();
    seed.roster = Default::default();
    seed.center = Default::default();
    seed.screen = super::entities::Screen::Desk;
    seed.active = Some(LINKED);
    seed.session.chain = "testkit#0a1b2c3d".into();
    let (_, _, view, mut native) = super::layers::tests::open_console(seed, cx);
    let marked = |native: &mut VisualTestContext| {
        frame(native);
        native.update(|window, _| window.drawn_as("done-for-a-moment").count())
    };
    pane(&view, PaneMessage::Another(LINKED.into()), &mut native);
    pane(&view, PaneMessage::Carry(layout::Side::Right), &mut native);
    assert_eq!(marked(&mut native), 0);
    native.update(|window, cx| press("pane/1/more", window, cx));
    native.update(|window, cx| press("pane/1/copy-link", window, cx));
    pane(&view, PaneMessage::Focus(0), &mut native);
    assert_eq!(marked(&mut native), 1);
    for (panes, message) in [
        (3, PaneMessage::Another(LINKED.into())),
        (2, PaneMessage::Close(1)),
    ] {
        pane(&view, message, &mut native);
        assert_eq!(marked(&mut native), 1, "{panes} windows");
        let there = native.update(|_, cx| view.read(cx).layout(cx).panes.len());
        assert_eq!(there, panes);
    }
}

#[gpui_kit::test]
fn a_view_whose_update_failed_draws_the_notice_over_its_tree(cx: &mut TestAppContext) {
    const PROGRAM: &str = "pane-outdated-view";
    let (app, _, view, mut native) = console(cx);
    crate::runtime::seat_for_test(&app.net.network, PROGRAM, 400);
    pane(&view, PaneMessage::Select(PROGRAM), &mut native);
    let instance = native.update(|window, cx| {
        draw(window, cx);
        let layout = view.read(cx).layout(cx);
        let pane = layout
            .panes
            .iter()
            .find(|pane| pane.program() == Some(PROGRAM))
            .unwrap();
        let seat = app.seats.read(cx).seat(pane.instance).unwrap();
        seat.read(cx).instance()
    });
    crate::runtime::outdated_for_test(
        &app.net.network,
        PROGRAM,
        instance,
        "the view trapped in init",
    );
    native.run_until_parked();
    let after = native.update(|window, cx| ids(&draw(window, cx)));
    assert!(
        after.contains(&"console:view-update".to_owned()),
        "{after:?}"
    );
    assert!(
        after.contains(&"console:view-update-retry".to_owned()),
        "{after:?}"
    );
    assert!(
        !after.contains(&"console:view-unavailable".to_owned()),
        "the view stays drawn under the notice: {after:?}"
    );
}

#[gpui_kit::test]
fn settings_pages_lie_over_the_page_where_no_room_is_left_beside_them(cx: &mut TestAppContext) {
    let (_, _, view, mut native) = console(cx);
    show(
        &view,
        Some(Overlay::Settings(SettingsPage::Appearance)),
        &mut native,
    );
    for (letters, wide, over) in [
        (1., 1280., false),
        (1., 500., true),
        (1., 940., false),
        (2., 1880., false),
        (2., 900., true),
        (2., 1880., false),
    ] {
        native.simulate_text_scale_factor(letters);
        native.simulate_resize(gpui_kit::size(gpui_kit::px(wide), gpui_kit::px(1600.)));
        settle(&mut native);
        native.update(draw);
        let [left, top, right, bottom] = super::layers::tests::edges(&mut native, "settings-nav");
        assert_eq!(
            right - left > bottom - top,
            over,
            "{wide} wide, the letters {letters} times the usual"
        );
    }
}

#[gpui_kit::test]
fn the_settings_page_on_screen_is_in_sight_among_the_pages_over_it(cx: &mut TestAppContext) {
    let (_, _, view, mut native) = console(cx);
    for (page, tab) in [
        (SettingsPage::About, "settings/about"),
        (SettingsPage::Networks, "settings/networks"),
        (SettingsPage::Appearance, "settings/appearance"),
    ] {
        show(&view, Some(Overlay::Settings(page)), &mut native);
        for wide in [500., 353., 500.] {
            native.simulate_resize(size(px(wide), px(800.)));
            settle(&mut native);
            native.update(draw);
            assert!(
                super::layers::tests::is_in_sight(tab, &mut native),
                "{tab} at {wide} wide"
            );
        }
    }
}

#[gpui_kit::test]
fn a_settings_control_stands_under_its_words_where_it_leaves_them_too_little_room(
    cx: &mut TestAppContext,
) {
    let (_, _, view, mut native) = console(cx);
    show(
        &view,
        Some(Overlay::Settings(SettingsPage::Appearance)),
        &mut native,
    );
    for (wide, under) in [(1280., false), (353., true), (720., false)] {
        native.simulate_resize(size(px(wide), px(1600.)));
        settle(&mut native);
        let [words, control] = ["Theme/hint", "theme"].map(|id| {
            native.update(|window, cx| {
                draw(window, cx);
                let shown = super::layers::tests::native(None, id, window, cx);
                shown.borrow().shown.bounds(window)
            })
        });
        assert_eq!(control.top() >= words.bottom(), under, "{wide} wide");
        assert_eq!(control.left() >= words.right(), !under, "{wide} wide");
    }
}
