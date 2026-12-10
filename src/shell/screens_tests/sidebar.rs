//! The sidebar (SPEC §5): the column seats the sidebar role's view and draws
//! no rows of its own; where its dot and its menus land. Its audit is
//! `gate.rs`' rows, a dialog over it `root_tests.rs`'.
use super::*;
use crate::shell::PaneMessage;
use crate::shell::layers::tests::pane;
use crate::ui::layout::HELP;

const RAIL: f32 = crate::shell::layers::NETWORK_RAIL;

pub(super) fn sidebar(programs: &[&str], windows: &[(&'static str, Option<&str>)]) -> Seed {
    let mut seed = seeds::desk();
    seed.prefs.layout = Some(crate::backend::Layout::Sidebar);
    seed.roster = crate::runtime::Roster::listing(programs);
    let mut layout = crate::ui::layout::Layout::default();
    for (program, title) in windows {
        layout.split(program);
        let instance = layout.panes[layout.focused].instance;
        layout.set_title(instance, title.map(Into::into));
    }
    layout.measure((1280. - RAIL - crate::shell::layers::SIDEBAR, 800.));
    layout.settle(&crate::runtime::Network::new());
    layout.initialized = true;
    seed.layout = Some(layout);
    seed
}

fn drawn(window: &mut Window, cx: &mut gpui_kit::App) -> serde_json::Value {
    draw(window, cx);
    crate::shell::layers::tests::natives("shell", window, cx)
}

fn instances(view: &Entity<WindowRoot>, native: &mut VisualTestContext) -> Vec<u64> {
    view.read_with(native, |view, cx| {
        view.layout(cx)
            .panes
            .iter()
            .map(|pane| pane.instance)
            .collect()
    })
}

fn front(view: &Entity<WindowRoot>, native: &mut VisualTestContext) -> u64 {
    view.read_with(native, |view, cx| {
        let layout = view.layout(cx);
        layout.panes[layout.focused].instance
    })
}

fn ids(nodes: &serde_json::Value) -> Vec<String> {
    nodes
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|node| node["id"].as_str().map(str::to_owned))
        .collect()
}

#[gpui_kit::test]
fn the_column_draws_no_rows_of_its_own(cx: &mut TestAppContext) {
    let seed = sidebar(
        &["side-chat", "side-forge"],
        &[
            ("side-chat", Some("# general")),
            ("side-forge", None),
            (HELP, None),
        ],
    );
    let (_view, mut native) = open(seed, cx);
    let nodes = native.update(drawn);
    let listed: Vec<String> = ids(&nodes)
        .into_iter()
        .filter(|id| {
            id.starts_with("shell:rail/")
                || id.starts_with("shell:rail-help/")
                || id.starts_with("shell:rail-new/")
        })
        .collect();
    assert!(listed.is_empty(), "{listed:?}");
    for id in ["rail-notifications", "rail-connection", "rail-account"] {
        node(&nodes, &format!("shell:{id}"));
    }
}

#[gpui_kit::test]
fn the_desk_and_the_dot_follow_the_sidebar(cx: &mut TestAppContext) {
    use crate::backend::Layout;
    let (view, mut native) = open(sidebar(&[], &[]), cx);
    let placed = |native: &mut VisualTestContext| {
        native.update(drawn);
        native.update(|_, cx| {
            let root = view.read(cx);
            let windows = root.app.windows.read(cx);
            let dot = windows.own(root.key).unwrap().dot.read(cx);
            let dot = (*dot.get()).expect("the well was laid out");
            (root.layout(cx).desk, dot)
        })
    };
    let (desk, dot) = placed(&mut native);
    assert_eq!(
        desk,
        Some((1280. - RAIL - 220., 800.)),
        "the desk beside the column"
    );
    let (x, y) = (f32::from(dot.origin.x), f32::from(dot.origin.y));
    assert!(x < RAIL + 220. && y > 800. - 40., "the dot at {dot:?}");
    let app = entities(&view, &mut native);
    app.prefs.update(&mut native, |prefs, cx| {
        prefs.set_layout(Layout::MenuBar, cx)
    });
    let (desk, dot) = placed(&mut native);
    assert_eq!(
        desk,
        Some((1280. - RAIL, 800. - 36.)),
        "the desk under the bar, beside the rail"
    );
    assert!(
        f32::from(dot.origin.y) < 36. && f32::from(dot.origin.x) > 220.,
        "the dot at {dot:?}"
    );
}

#[gpui_kit::test]
fn a_window_dragged_left_stops_at_the_sidebar(cx: &mut TestAppContext) {
    use crate::shell::panes_tests::drag;
    let seed = sidebar(
        &["side-left", "side-front"],
        &[("side-left", None), ("side-front", None)],
    );
    let (view, mut native) = open(seed, cx);
    let at = instances(&view, &mut native);
    let frame = |native: &mut VisualTestContext| {
        view.read_with(native, |view, cx| view.layout(cx).panes[0].frame.unwrap())
    };
    let start = frame(&mut native);
    let title = (RAIL + 220. + start.x + 100., start.y + 15.);
    drag(&mut native, title, (-500., title.1));
    let stopped = frame(&mut native);
    assert_eq!((stopped.x, stopped.y, stopped.w), (0., start.y, start.w));
    native.update(drawn);
    assert_eq!(
        crate::shell::layers::tests::edges(&mut native, "pane/0")[0],
        (RAIL + 220.) as i32,
        "at the column's edge"
    );
    pane(&view, PaneMessage::Focus(1), &mut native);
    let column = (RAIL + 218., stopped.y + stopped.h / 2.);
    drag(&mut native, column, (column.0 + 80., column.1));
    let app = entities(&view, &mut native);
    assert_eq!(
        app.prefs
            .read_with(&native, |prefs, _| prefs.get().sidebar_width),
        Some(300.),
        "the column took hold of its edge and widened"
    );
    assert_eq!(
        crate::backend::read_prefs().unwrap()["sidebar_width"],
        300.,
        "kept once it was let go"
    );
    let desk = view.read_with(&native, |view, cx| view.layout(cx).desk);
    assert_eq!(
        desk,
        Some((1280. - RAIL - 300., 800.)),
        "the desk beside it"
    );
    assert_eq!(front(&view, &mut native), at[1], "the column raised it");
}

#[gpui_kit::test]
fn a_wide_column_gives_way_when_the_window_narrows(cx: &mut TestAppContext) {
    use crate::shell::panes_tests::drag;
    let seed = sidebar(
        &["side-left", "side-front"],
        &[("side-left", None), ("side-front", None)],
    );
    let (view, mut native) = open(seed, cx);
    drag(&mut native, (RAIL + 218., 400.), (1200., 400.));
    let (least, side) = (crate::ui::layout::MIN_WIDTH, crate::shell::layers::SIDEBAR);
    let desk = view.read_with(&native, |view, cx| view.layout(cx).desk);
    let column = (1280. - RAIL - least).max(side);
    assert_eq!(
        desk.map(|desk| desk.0),
        Some(1280. - RAIL - column),
        "the drag left the desk its least"
    );
    native.simulate_resize(gpui_kit::size(gpui_kit::px(1000.), gpui_kit::px(800.)));
    let _ = native.update(drawn);
    let column = (1000. - RAIL - least).max(side);
    let desk = view.read_with(&native, |view, cx| view.layout(cx).desk);
    assert_eq!(
        desk.map(|desk| desk.0),
        Some(1000. - RAIL - column),
        "the kept width gave way to the narrower window"
    );
}

#[gpui_kit::test]
fn the_sidebars_menus_hang_beside_it(cx: &mut TestAppContext) {
    {
        let tile = Overlay::Menu(Popover::NetworkTile(1));
        let (_view, mut native) = open((seeds::with_another(sidebar(&[], &[])), tile), cx);
        let nodes = native.update(drawn);
        let face = format!("shell:network-rail/{}", seeds::ANOTHER);
        let [_, top, right, bottom] = bounds(&nodes, &face);
        let [x0, y0, ..] = (crate::shell::layers::tests::edges(&mut native, "network-tile-menu"))
            .map(|at| at as f32);
        assert!(
            x0 >= right && (y0 - top).abs() <= 1. && y0 < bottom,
            "the tile's menu beside it, level with its top: {x0},{y0} by {right},{top}..{bottom}"
        );
    }
    for (menu, card, button) in [
        (
            Popover::Notifications,
            "notifications",
            "rail-notifications",
        ),
        (Popover::Node, "node-status", "rail-connection"),
        (Popover::Account, "account-menu", "rail-account"),
    ] {
        let (_view, mut native) = open((sidebar(&[], &[]), Overlay::Menu(menu)), cx);
        let nodes = native.update(drawn);
        let [x0, _, _, y1] =
            crate::shell::layers::tests::edges(&mut native, card).map(|at| at as f32);
        let [left, top, ..] = bounds(&nodes, &format!("shell:{button}"));
        assert_eq!(
            top,
            800. - 39.,
            "{button} in the footer, under its hairline"
        );
        assert_eq!((x0, y1), (left, 800. - 40. - 4.), "{card} over {button}");
    }
    for (menu, card) in [
        (Popover::Notifications, "notifications"),
        (Popover::Node, "node-status"),
        (Popover::Account, "account-menu"),
    ] {
        let (_view, mut native) = open((sidebar(&[], &[]), Overlay::Menu(menu)), cx);
        native.simulate_resize(size(px(1280.), px(160.)));
        native.update(drawn);
        let [_, y0, _, y1] =
            crate::shell::layers::tests::edges(&mut native, card).map(|at| at as f32);
        assert_eq!((y0, y1), (36. + 4., 160. - 40. - 4.), "{card}, short");
    }
}
