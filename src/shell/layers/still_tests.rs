//! What one part's change leaves alone, counted: a view waking, a badge, a notice, the updater's
//! word and a block each draw the part that shows them, and no other (docs/perf/shell.md), and
//! an edge of the shell's own that is dragged draws nothing for the pointer's passing over it.
use crate::runtime::slot;
use crate::shell::entities::tests::status;
use crate::shell::entities::{Entities, Overlay, Posted, Screen, SettingsPage};
use crate::shell::layers::tests::{
    DESK_AT, Seed, WINDOW, frame, line, open_console, pane, polled, show, tree_renders,
};
use crate::shell::layouts::DrawnLayout;
use crate::shell::panes_tests::window_count;
use crate::shell::{PaneMessage, WindowKey, WindowRoot};
use crate::ui::layout;
use ducktape_host::locale::Phrase;
use ducktape_host::perf::draws::told::{drawn, listen};
use gpui_kit::{
    AppContext as _, Entity, MouseButton, Styled as _, TestAppContext, VisualTestContext, div,
    point, px, rgb,
};
use view_wire as wire;

const VIEW: &str = "still-view";
const OTHER: &str = "still-other";
const THIRD: &str = "still-third";
const SLOT: &str = "still-slot";
const CHROME: [&str; 4] = [
    "renders.chrome",
    "renders.networks",
    "renders.head",
    "renders.search",
];
const STRIPS: [&str; 2] = ["renders.strip.0", "renders.strip.1"];

type Opened = (Entities, WindowKey, Entity<WindowRoot>, VisualTestContext);

fn counts(key: WindowKey, stages: &[&str]) -> Vec<u64> {
    stages
        .iter()
        .map(|stage| window_count(key, stage))
        .collect()
}

fn settle(native: &mut VisualTestContext) {
    for _ in 0..8 {
        frame(native);
    }
}

fn block(app: &Entities, height: u64, native: &mut VisualTestContext) {
    let status = crate::backend::NodeStatus {
        roles: abi::Roles::from_iter([(slot::ROLE, SLOT)]),
        ..status(height)
    };
    polled(app, status, native);
}

fn desk(layout: DrawnLayout, cx: &mut TestAppContext) -> Opened {
    let mut seed = Seed::boot();
    seed.known.networks.clear();
    seed.roster = crate::runtime::Roster::listing(&[VIEW, OTHER, THIRD, SLOT]);
    seed.center = Default::default();
    seed.screen = Screen::Desk;
    seed.active = Some(VIEW);
    seed.account.key = ducktape_host::backend::KeySeat::Open("ab".into());
    seed.account.account = Some(Some((7, "ada".into())));
    seed.prefs.motion = false;
    let (app, key, view, mut native) = open_console(seed.drawn_as(layout), cx);
    native.update(|window, _| window.activate_window());
    let network = &app.net.network;
    crate::runtime::seat_drawing_for_test(network, SLOT, 200, line("the slot"));
    crate::runtime::declare_for_test(
        network,
        SLOT,
        &[
            view_wire::methods::Capability::Host,
            view_wire::methods::Capability::Slot,
        ],
    );
    crate::runtime::seat_drawing_for_test(network, VIEW, 300, line("the view"));
    crate::runtime::seat_drawing_for_test(network, OTHER, 300, line("the other"));
    pane(&view, PaneMessage::Select(VIEW), &mut native);
    pane(&view, PaneMessage::Another(OTHER.into()), &mut native);
    pane(&view, PaneMessage::Carry(layout::Side::Right), &mut native);
    match layout {
        DrawnLayout::Bar => polled(&app, status(7), &mut native),
        _ => block(&app, 7, &mut native),
    }
    settle(&mut native);
    (app, key, view, native)
}

fn wake(app: &Entities, instance: u64, native: &mut VisualTestContext) {
    native.update(|_, cx| {
        let seat = app.seats.read(cx).seat(instance).expect("seated");
        let tree = seat.read(cx).tree().expect("drawn").entity_id();
        cx.notify(tree);
    });
    native.run_until_parked();
}

fn instance_of(view: &Entity<WindowRoot>, program: &str, native: &mut VisualTestContext) -> u64 {
    native.update(|_, cx| {
        let layout = view.read(cx).layout(cx);
        let pane = layout
            .panes
            .iter()
            .find(|pane| pane.program() == Some(program));
        pane.expect("open").instance
    })
}

fn badge(app: &Entities, count: i64, native: &mut VisualTestContext) {
    app.rail
        .update(native, |rail, cx| rail.set_badge(THIRD, count, cx));
    native.run_until_parked();
}

fn notice(app: &Entities, tag: &str, native: &mut VisualTestContext) {
    let at = crate::runtime::notify::wall();
    app.notifications.update(native, |it, cx| {
        it.center().lock().post_host(
            Phrase::as_is("A notice."),
            Phrase::as_is("Read it."),
            tag,
            at,
        );
        let _ = it.refresh(cx);
    });
    native.run_until_parked();
}

fn updater_says(app: &Entities, native: &mut VisualTestContext) {
    app.windows.update(native, |windows, cx| {
        windows.posted(Posted::UpdatesMoved, cx)
    });
    native.run_until_parked();
}

/// The view in the sidebar's slot waking draws that view, and none of the sidebar around it.
#[gpui_kit::test]
fn the_sidebars_view_waking_draws_none_of_the_sidebar(cx: &mut TestAppContext) {
    let _on = crate::perf::on_for_test();
    let (app, key, _, mut native) = desk(DrawnLayout::Sidebar, cx);
    crate::runtime::seat_drawing_for_test(&app.net.network, SLOT, 200, line("the slot"));
    app.net.seats.update(&mut native, |_, cx| cx.notify());
    block(&app, 8, &mut native);
    settle(&mut native);
    let hosted = native.update(|_, cx| {
        let windows = app.windows.read(cx);
        let own = windows.own(key).expect("its window");
        own.sidebar.read(cx).hosted()
    });
    let hosted = hosted.expect("the slot seats the sidebar").instance;
    let drawn = |_: &VisualTestContext| (counts(key, &CHROME), tree_renders(VIEW));
    let (before, slot) = (drawn(&native), tree_renders(SLOT));
    assert!(
        before.0.iter().all(|drawn| *drawn > 0),
        "a part of the sidebar never drew: {before:?}"
    );
    for _ in 0..3 {
        wake(&app, hosted, &mut native);
    }
    assert_eq!(tree_renders(SLOT), slot + 3, "the view drew each wake");
    assert_eq!(drawn(&native), before, "its wake drew another part");
}

/// A badge or a notice draws the bar's tools, where they show: no strip, no tree, and not a
/// dialog that shows neither.
#[gpui_kit::test]
fn a_badge_or_a_notice_draws_the_tools_alone(cx: &mut TestAppContext) {
    let _on = crate::perf::on_for_test();
    let (app, key, view, mut native) = desk(DrawnLayout::Bar, cx);
    let appearance = Overlay::Settings(SettingsPage::Appearance);
    for open in [None, Some(appearance)] {
        show(&view, open, &mut native);
        settle(&mut native);
        let rest = || {
            (
                counts(key, &STRIPS),
                window_count(key, "renders.overlays"),
                tree_renders(VIEW),
            )
        };
        let (before, tools) = (rest(), window_count(key, "renders.chrome"));
        assert!(before.0.iter().all(|drawn| *drawn > 0), "{before:?}");
        badge(&app, 3 + i64::from(open.is_some()), &mut native);
        let badged = window_count(key, "renders.chrome");
        assert!(badged > tools, "the badge drew no tab");
        notice(&app, &format!("still-{}", open.is_some()), &mut native);
        assert!(
            window_count(key, "renders.chrome") > badged,
            "the notice drew no bell"
        );
        assert_eq!(rest(), before, "with {open:?} over the desk");
    }
}

/// A failure stands until it is read, however long that is: a view waking under it neither
/// measures nor draws its rows, and the page keeps the room it was given.
#[gpui_kit::test]
fn a_view_waking_under_a_standing_failure_leaves_it_alone(cx: &mut TestAppContext) {
    let _on = crate::perf::on_for_test();
    let (app, key, view, mut native) = desk(DrawnLayout::Sidebar, cx);
    app.toast.update(&mut native, |toast, cx| {
        toast.failed(Phrase::as_is("Not saved"), cx)
    });
    settle(&mut native);
    let woken = instance_of(&view, OTHER, &mut native);
    let over =
        |native: &mut VisualTestContext| native.update(|_, cx| view.read(cx).layout(cx).over);
    let rows = || counts(key, &["renders.toast", "toast.measured"]);
    let (still, tree) = (rows(), tree_renders(OTHER));
    let stands = over(&mut native);
    assert!(
        still.iter().all(|laid| *laid > 0) && stands > 0.,
        "nothing stood"
    );
    for _ in 0..3 {
        wake(&app, woken, &mut native);
    }
    assert_eq!(tree_renders(OTHER), tree + 3, "the view drew each wake");
    assert_eq!(rows(), still, "a wake laid the failure out again");
    assert_eq!(over(&mut native), stands);
}

/// The updater's word draws Settings' Updates page, where its words show, and nothing with it
/// shut.
#[gpui_kit::test]
fn the_updaters_word_draws_the_updates_page_alone(cx: &mut TestAppContext) {
    let _on = crate::perf::on_for_test();
    let (app, key, view, mut native) = desk(DrawnLayout::Sidebar, cx);
    let rest = || {
        (
            counts(key, &["renders.chrome", "renders.strip.0"]),
            tree_renders(VIEW),
        )
    };
    let (window, before) = (window_count(key, "renders"), rest());
    for _ in 0..3 {
        updater_says(&app, &mut native);
    }
    assert_eq!(
        window_count(key, "renders"),
        window,
        "no page shows the updater and its word drew the window"
    );
    assert_eq!(rest(), before, "its word drew a cached layer");
    show(
        &view,
        Some(Overlay::Settings(SettingsPage::Updates)),
        &mut native,
    );
    settle(&mut native);
    let (page, before) = (window_count(key, "renders.overlays"), rest());
    crate::update::elsewhere_for_test(true);
    updater_says(&app, &mut native);
    crate::update::elsewhere_for_test(false);
    assert_eq!(
        window_count(key, "renders.overlays"),
        page + 1,
        "the page did not follow the updater"
    );
    assert_eq!(rest(), before, "the page's words drew a cached layer");
}

/// A view waking beside an artifact or a pane of Settings draws neither.
#[gpui_kit::test]
fn a_view_waking_draws_no_artifact_and_no_settings_beside_it(cx: &mut TestAppContext) {
    let _on = crate::perf::on_for_test();
    let (app, key, view, mut native) = desk(DrawnLayout::Sidebar, cx);
    let other = instance_of(&view, OTHER, &mut native);
    for (beside, over) in [
        (layout::Content::Artifact, VIEW),
        (layout::Content::Settings, OTHER),
    ] {
        let under_it = layout::Landing {
            at: Some(instance_of(&view, over, &mut native)),
            side: Some(layout::Side::Bottom),
            ..layout::Landing::default()
        };
        pane(&view, PaneMessage::Another(beside), &mut native);
        let front = native.update(|_, cx| view.read(cx).layout(cx).focused());
        pane(&view, PaneMessage::Put(front, under_it), &mut native);
    }
    settle(&mut native);
    let drawn = || counts(key, &["renders.artifact", "renders.overlays"]);
    let (before, tree) = (drawn(), tree_renders(OTHER));
    assert!(before.iter().all(|drawn| *drawn > 0), "{before:?}");
    for _ in 0..3 {
        wake(&app, other, &mut native);
    }
    assert_eq!(tree_renders(OTHER), tree + 3, "the view drew each wake");
    assert_eq!(drawn(), before, "its wake drew a pane beside it");
}

/// The status menu says no height, so a block builds none; its ages are worked out as it opens.
#[gpui_kit::test]
fn a_block_builds_no_status_menu_and_opening_it_does(cx: &mut TestAppContext) {
    use crate::tray::{Machine, Pick, Tray, picked};
    let _on = crate::perf::on_for_test();
    let (app, _, _, mut native) = desk(DrawnLayout::Sidebar, cx);
    let tray = native.update(|_, cx| cx.new(|cx| Tray::new(&app, Machine::default(), cx)));
    let builds = || {
        crate::perf::snapshot(false)["shell"]["tray.builds"]
            .as_u64()
            .expect("the tray counts its builds")
    };
    native.run_until_parked();
    let built = builds();
    for height in 8..11 {
        block(&app, height, &mut native);
    }
    assert_eq!(builds(), built, "a block built the menu again");
    native.update(|_, cx| picked(Pick::Opening, &tray, &app.windows, cx));
    assert_eq!(builds(), built + 1, "the menu opened on its old ages");
}

/// Do Not Disturb ends with nothing said: no block, no notice. The menu reads the clock as it
/// opens, so it says Off. The clock is the machine's own, so the end is moved behind it instead.
#[gpui_kit::test]
fn do_not_disturb_reads_off_in_a_menu_opened_after_it_ended(cx: &mut TestAppContext) {
    use crate::tray::{Item, Machine, Pausing, Pick, Tray, picked};
    let (app, _, _, mut native) = desk(DrawnLayout::Sidebar, cx);
    let tray = native.update(|_, cx| cx.new(|cx| Tray::new(&app, Machine::default(), cx)));
    let ends = |at: i64, native: &mut VisualTestContext| {
        native.update(|_, cx| {
            let until = u64::try_from(at).expect("a time");
            app.notifications.read(cx).center().lock().paused_until = until;
        });
        native.run_until_parked();
    };
    let opened = |native: &mut VisualTestContext| {
        native.update(|_, cx| picked(Pick::Opening, &tray, &app.windows, cx));
        native.run_until_parked();
    };
    let off = |native: &mut VisualTestContext| {
        native.update(|_, cx| {
            let rows = tray.read(cx).items().iter().flat_map(|item| match item {
                Item::Menu(_, choices) => choices.as_slice(),
                _ => &[],
            });
            rows.filter_map(|choice| match choice {
                Item::Row(row) => Some(row),
                _ => None,
            })
            .find(|row| row.pick == Some(Pick::Pause(Pausing::Resume)))
            .expect("Do Not Disturb offers Off")
            .checked
        })
    };
    let now = crate::runtime::notify::wall();
    ends(now + 3_600, &mut native);
    opened(&mut native);
    assert!(!off(&mut native), "an hour is left of it");
    ends(now - 1, &mut native);
    assert!(
        !off(&mut native),
        "something other than opening built the menu"
    );
    opened(&mut native);
    assert!(off(&mut native), "it ended and the menu opened saying On");
}

const LIT: u32 = 0x12fe34;

/// A view that lights up all over while the pointer is on it.
fn lights_up() -> wire::Node {
    let lit = div().bg(rgb(LIT)).style().clone();
    wire::Node::Container(wire::ContainerNode {
        id: Some(wire::ElementIdWire::Name("lights-up".into())),
        style: crate::render::test_style(div().size_full().style().clone()),
        interactivity: Some(Box::new(wire::Interactivity {
            hover: Some(crate::render::test_style(lit)),
            on_hover: Some(1),
            ..Default::default()
        })),
        children: Vec::new(),
    })
}

/// The line between two panes and the sidebar's edge go only as far as leaves each pane its least
/// width, so the pointer that drags one goes on into the pane beside it. That pane has the keys, as
/// a desk with room for one alone shows the one that has them.
#[gpui_kit::test]
fn a_pane_that_an_edge_of_the_shell_is_dragged_over_stays_unlit_and_draws_once(
    cx: &mut TestAppContext,
) {
    let (app, _, view, mut native) = desk(DrawnLayout::Sidebar, cx);
    crate::runtime::seat_drawing_for_test(&app.net.network, THIRD, 300, lights_up());
    pane(&view, PaneMessage::Another(THIRD.into()), &mut native);
    settle(&mut native);
    native.update(|_, cx| listen(cx));
    let at = |x: f32| point(px(x), px(WINDOW.1 / 2.));
    let is_lit = |native: &mut VisualTestContext| {
        let quads = native.update(|window, _| window.painted_quads());
        let mut colours = quads.iter().map(|quad| quad.background.as_solid());
        colours.any(|colour| colour == Some(rgb(LIT).into()))
    };
    let in_the_last_pane = WINDOW.0 - 40.;
    native.simulate_mouse_move(at(in_the_last_pane), None, Default::default());
    assert!(is_lit(&mut native), "under a pointer that holds nothing");
    let line = native.update(|_, cx| view.read(cx).layout(cx).lines()[0].at.x);
    let edges = [
        ("the line", DESK_AT.0 + line),
        ("the sidebar's edge", DESK_AT.0 - layout::GRAB / 2.),
    ];
    for (edge, taken_at) in edges {
        native.simulate_click(at(in_the_last_pane), Default::default());
        native.simulate_mouse_move(at(taken_at), None, Default::default());
        native.simulate_mouse_down(at(taken_at), MouseButton::Left, Default::default());
        for x in [in_the_last_pane - 20., in_the_last_pane] {
            drawn();
            native.simulate_mouse_move(at(x), Some(MouseButton::Left), Default::default());
            assert!(!is_lit(&mut native), "{edge} at {x}");
            let drawn = drawn();
            let is_drawn_once = drawn.iter().all(|told| told.given_up.is_empty());
            assert!(is_drawn_once, "{edge} at {x}: {drawn:?}");
            settle(&mut native);
            assert!(
                !is_lit(&mut native),
                "{edge} at {x}, the desk in its new size"
            );
        }
        native.simulate_mouse_up(at(in_the_last_pane), MouseButton::Left, Default::default());
        settle(&mut native);
        native.simulate_mouse_move(at(in_the_last_pane + 1.), None, Default::default());
        assert!(is_lit(&mut native), "{edge} let go of");
    }
}
