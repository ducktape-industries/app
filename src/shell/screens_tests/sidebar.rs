//! The sidebar (SPEC §5): the column seats the sidebar role's view and draws
//! no rows of its own; where its dot and its menus land. A dialog over it is
//! `root_tests.rs`'.
use super::*;
use crate::shell::PaneMessage;
use crate::shell::entities::Entities;
use crate::shell::entities::tests::status;
use crate::shell::layers::tests::{draw_as, pane, polled, show};
use crate::shell::panes_tests::{pressed_aside, programs, settle};
use crate::ui::layout::{Content, Side};
use ducktape_host::session::{Link, Silence};

const RAIL: f32 = crate::shell::layers::NETWORK_RAIL;

pub(super) fn sidebar(programs: &[&str], windows: &[(&'static str, Option<&str>)]) -> Seed {
    let mut seed = seeds::desk();
    seed.prefs.layout = Some(crate::backend::Layout::Sidebar);
    seed.roster = crate::runtime::Roster::listing(programs);
    let mut layout = crate::ui::layout::Layout::default();
    for (word, title) in windows {
        layout.another(Content::read(word).unwrap());
        let instance = layout.panes[layout.focused()].instance;
        layout.set_title(instance, title.map(Into::into));
    }
    layout.desk = Some((1280. - RAIL - crate::shell::layers::SIDEBAR, 800.));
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
        layout.panes[layout.focused()].instance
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
            (Content::Help.word(), None),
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

/// Such a network has nothing to fill the column with, so the app lists its programs itself.
#[gpui_kit::test]
fn a_network_that_names_no_sidebar_has_its_programs_in_a_bar_until_it_names_one(
    cx: &mut TestAppContext,
) {
    let (view, mut native) = open(sidebar(&["side-chat"], &[]), cx);
    let app = entities(&view, &mut native);
    let bar_lists = |native: &mut VisualTestContext| {
        let shown = ids(&native.update(drawn));
        shown.iter().any(|id| id == "shell:rail/side-chat")
    };
    assert!(!bar_lists(&mut native), "a bar before its roles were read");
    polled(&app, status(7), &mut native);
    assert!(bar_lists(&mut native), "nothing lists its programs");
    let names_one = crate::backend::NodeStatus {
        roles: abi::Roles::from_iter([(crate::runtime::slot::ROLE, "side-slot")]),
        ..status(8)
    };
    polled(&app, names_one, &mut native);
    assert!(!bar_lists(&mut native), "the bar stayed over its sidebar");
}

/// A view that is one button, which a press gives the keys to.
fn one_button(name: &str) -> view_wire::Node {
    use gpui_kit::Styled as _;
    let mut interactivity = view_wire::Interactivity {
        role: Some(gpui_kit::Role::Button),
        focusable: true,
        tab_stop: Some(true),
        on_click: Some(1),
        ..Default::default()
    };
    interactivity.aria.label = Some(name.into());
    view_wire::Node::Container(view_wire::ContainerNode {
        id: Some(view_wire::ElementIdWire::Name("button".into())),
        style: crate::render::test_style(gpui_kit::div().size_full().style().clone()),
        interactivity: Some(Box::new(interactivity)),
        children: Vec::new(),
    })
}

/// A menu of the slot's hears Escape only where its view was let give it the keys
/// (`Seat::keys_free`); let do so at any time, the view would take them out of what the person
/// writes in a pane.
#[gpui_kit::test]
fn the_slots_view_moves_the_keys_from_the_persons_press_in_it_until_they_leave(
    cx: &mut TestAppContext,
) {
    use view_wire::methods::Capability;
    const PANE: &str = "side-keys-pane";
    const SLOT: &str = "side-keys-slot";
    let (view, mut native) = open(sidebar(&[PANE, SLOT], &[]), cx);
    activate(&mut native);
    let app = entities(&view, &mut native);
    let network = &app.net.network;
    crate::runtime::seat_drawing_for_test(network, PANE, 400, one_button("Write"));
    crate::runtime::seat_drawing_for_test(network, SLOT, 200, one_button("New"));
    crate::runtime::declare_for_test(network, SLOT, &[Capability::Host, Capability::Slot]);
    pane(&view, PaneMessage::Select(PANE), &mut native);
    let names_the_slot = crate::backend::NodeStatus {
        roles: abi::Roles::from_iter([(crate::runtime::slot::ROLE, SLOT)]),
        ..status(7)
    };
    polled(&app, names_the_slot, &mut native);
    let settle = |native: &mut VisualTestContext| {
        for _ in 0..8 {
            native.update(draw);
            native.run_until_parked();
        }
    };
    let slot_and_pane = |native: &mut VisualTestContext| {
        settle(native);
        native.update(|_, cx| {
            let windows = app.windows.read(cx);
            let console = windows.console().and_then(|key| windows.own(key));
            let hosted = console.expect("the console").sidebar.read(cx).hosted();
            let layout = view.read(cx).layout(cx);
            let front = layout.front_pane().expect("the pane").instance;
            [hosted.expect("the slot's view").instance, front].map(|instance| {
                let seat = app.seats.read(cx).seat(instance).expect("seated");
                seat.read(cx).keys_free()
            })
        })
    };
    let none = gpui_kit::Modifiers::none();

    assert_eq!(slot_and_pane(&mut native), [false, true], "nobody is in it");
    let slot = native.debug_bounds("sidebar-slot").expect("the slot");
    native.simulate_click(slot.center(), none);
    assert_eq!(slot_and_pane(&mut native), [true, true], "pressed in it");
    show(&view, Some(Overlay::Spotlight), &mut native);
    assert_eq!(
        slot_and_pane(&mut native),
        [false, false],
        "under Spotlight"
    );
    show(&view, None, &mut native);
    assert_eq!(slot_and_pane(&mut native), [true, true], "Spotlight closed");
    native.simulate_click(gpui_kit::point(px(900.), px(400.)), none);
    assert_eq!(
        slot_and_pane(&mut native),
        [false, true],
        "pressed in a pane"
    );
}

/// A row of the network's own sidebar pressed twice with the secondary key held: it opens to the right of
/// the pane in front once, and the second press finds it there.
#[gpui_kit::test]
fn a_row_of_the_sidebar_pressed_with_the_key_held_opens_beside_the_pane_in_front(
    cx: &mut TestAppContext,
) {
    use view_wire::methods::Capability;
    const PANE: &str = "side-aside-pane";
    const SLOT: &str = "side-aside-slot";
    const LINKED: &str = "side-aside-linked";
    let (view, mut native) = open(sidebar(&[PANE, SLOT, LINKED], &[]), cx);
    let app = entities(&view, &mut native);
    let network = &app.net.network;
    let mut row = one_button("general");
    if let view_wire::Node::Container(view_wire::ContainerNode {
        interactivity: Some(interactivity),
        ..
    }) = &mut row
    {
        interactivity.resource = Some(format!("duck://{LINKED}/room/7").into());
    }
    crate::runtime::seat_drawing_for_test(network, PANE, 320, one_button("Write"));
    crate::runtime::seat_drawing_for_test(network, SLOT, 200, row);
    crate::runtime::declare_for_test(network, SLOT, &[Capability::Host, Capability::Slot]);
    pane(&view, PaneMessage::Select(PANE), &mut native);
    let names_the_slot = crate::backend::NodeStatus {
        roles: abi::Roles::from_iter([(crate::runtime::slot::ROLE, SLOT)]),
        ..status(7)
    };
    polled(&app, names_the_slot, &mut native);
    settle(&mut native);
    let read = front(&view, &mut native);
    let slot = native.debug_bounds("sidebar-slot").expect("the slot");
    let row = (slot.center().x.into(), slot.center().y.into());
    for _press in 0..2 {
        pressed_aside(&mut native, row);
        let shown = programs(&mut native, &view);
        assert_eq!(shown, [PANE, LINKED]);
        assert_eq!(instances(&view, &mut native).len(), 2);
        assert_eq!(front(&view, &mut native), read, "what is read has the keys");
    }
}

#[gpui_kit::test]
fn a_kept_list_that_names_no_sidebar_opens_with_the_bar(cx: &mut TestAppContext) {
    let seed = sidebar(&["side-chat"], &[]);
    seed.roster.bind(Some(crate::backend::test_roles()));
    let (_view, mut native) = open(seed, cx);
    let nodes = native.update(drawn);
    node(&nodes, "shell:rail/side-chat");
}

/// Leaving a network empties its program list and keeps its roles.
#[gpui_kit::test]
fn a_kept_role_draws_the_column_before_its_program_is_listed(cx: &mut TestAppContext) {
    let seed = sidebar(&["side-chat"], &[]);
    let names_one = abi::Roles::from_iter([(crate::runtime::slot::ROLE, "side-slot")]);
    seed.roster.bind(Some(names_one));
    let (_view, mut native) = open(seed, cx);
    let shown = ids(&native.update(drawn));
    assert!(shown.iter().all(|id| id != "shell:rail/side-chat"));
}

#[gpui_kit::test]
fn the_networks_place_on_the_rail_is_empty_while_the_mark_stands_on_the_desk(
    cx: &mut TestAppContext,
) {
    use crate::runtime::Roster;
    let (view, mut native) = open(sidebar(&["side-chat"], &[]), cx);
    let app = entities(&view, &mut native);
    let mut stands = |roster: Roster| {
        app.rail
            .update(&mut native, |rail, cx| rail.read_off(roster, cx));
        native.update(drawn);
        ["app-mark", "app-mark/place"].map(|at| native.debug_bounds(at).is_some())
    };
    assert_eq!(stands(Roster::unlisted("no route")), [true; 2]);
    assert_eq!(stands(Roster::listing(&["side-chat"])), [false; 2]);
}

fn linked(app: &Entities, link: Link, native: &mut VisualTestContext) {
    app.session.update(native, |session, cx| {
        let mut state = session.get().clone();
        state.link = link;
        session.seed(state, cx);
    });
    native.run_until_parked();
    native.update(drawn);
}

fn refused() -> Link {
    Link::Disconnected(Phrase::as_is("node answered 403: forbidden"))
}

fn animated(app: &Entities, native: &mut VisualTestContext) {
    native.update(|_, cx| cx.set_reduce_motion(false));
    crate::shell::layers::tests::set_motion(app, true, native);
    native.update(drawn);
}

#[gpui_kit::test]
fn a_refusal_is_said_by_the_networks_own_mark_and_leaves_with_a_press(cx: &mut TestAppContext) {
    use crate::shell::layers::tests::{named, press};
    let (view, mut native) = open(sidebar(&["side-chat"], &[("side-chat", None)]), cx);
    let app = entities(&view, &mut native);
    let desk = |native: &mut VisualTestContext| {
        native.update(drawn);
        native.update(|_, cx| view.read(cx).layout(cx).clone())
    };
    native.update(|_, cx| cx.set_reduce_motion(true));
    let before = desk(&mut native);
    linked(&app, refused(), &mut native);
    let after = desk(&mut native);
    assert_eq!((after.desk, after.over), (before.desk, before.over));
    assert_eq!(after.frame(0), before.frame(0));
    let marks = |native: &mut VisualTestContext| {
        ["refused/mark", "app-mark/place"].map(|at| native.debug_bounds(at).is_some())
    };
    assert_eq!(
        marks(&mut native),
        [true; 2],
        "out of its tile, its place empty"
    );
    press("Try again", &mut native);
    let shown = crate::shell::layers::tests::drawn(&mut native);
    assert!(!named(&shown, "Try again"), "{shown:?}");
    assert!(named(&shown, "Reconnecting"), "{shown:?}");
    assert_eq!(marks(&mut native), [false; 2], "it did not go home");
}

#[gpui_kit::test]
fn the_mark_steps_out_of_its_tile_and_the_rows_are_sized_once(cx: &mut TestAppContext) {
    let (view, mut native) = open(sidebar(&["side-chat"], &[]), cx);
    let app = entities(&view, &mut native);
    animated(&app, &mut native);
    let slot = |native: &mut VisualTestContext| native.debug_bounds("sidebar-slot").unwrap().size;
    let whole = slot(&mut native);
    linked(&app, refused(), &mut native);
    let place = native.debug_bounds("app-mark/place").unwrap();
    assert_eq!(native.debug_bounds("refused/mark"), Some(place));
    let mut seen = Vec::new();
    for _ in 0..60 {
        native
            .executor()
            .advance_clock(std::time::Duration::from_millis(16));
        native.update(drawn);
        seen.push(slot(&mut native).height);
    }
    seen.dedup();
    assert_eq!(seen.len(), 2, "the program among the rows was resized over");
    assert!(seen[0] == whole.height && seen[1] < whole.height);
    let mark = native.debug_bounds("refused/mark").unwrap().origin;
    assert_eq!(mark, gpui_kit::point(px(RAIL + 14.), px(36. + 14.)));
    linked(&app, Link::Away(Silence::Unexplained), &mut native);
    assert_eq!(slot(&mut native), whole, "the rows waited for the mark");
}

#[gpui_kit::test]
fn a_mark_out_of_its_tile_is_home_at_once_where_no_rows_are(cx: &mut TestAppContext) {
    let (view, mut native) = open(sidebar(&["side-chat"], &[]), cx);
    let app = entities(&view, &mut native);
    animated(&app, &mut native);
    linked(&app, refused(), &mut native);
    let place = |native: &mut VisualTestContext| native.debug_bounds("app-mark/place").is_some();
    assert!(place(&mut native));
    draw_as(&app, DrawnLayout::Bar, &mut native);
    native.update(drawn);
    assert!(
        !place(&mut native),
        "the rail under the bar has an empty tile"
    );
}

#[gpui_kit::test]
fn the_mark_in_its_tile_breathes_only_while_its_node_is_reached_for(cx: &mut TestAppContext) {
    let (view, mut native) = open(sidebar(&["side-chat"], &[]), cx);
    let app = entities(&view, &mut native);
    let mut breathes = |link: Link| {
        linked(&app, link, &mut native);
        native.update(|_, cx| {
            let root = view.read(cx);
            let networks = &root.app.windows.read(cx).own(root.key).unwrap().networks;
            let tiles = &networks.read(cx).get().tiles;
            tiles.iter().any(|tile| tile.reached_for)
        })
    };
    assert!(breathes(Link::Away(Silence::Unexplained)) && breathes(Link::Away(Silence::Barred)));
    assert!(!breathes(refused()) && !breathes(Link::Connected));
}

#[gpui_kit::test]
fn the_app_opens_with_its_mark_which_goes_to_the_networks_place_once_its_programs_are_listed(
    cx: &mut TestAppContext,
) {
    use crate::runtime::Roster;
    use crate::shell::layers::tests::{open_app, set_motion};
    use ducktape_host::render::MarkStands;
    let mut seed = sidebar(&[], &[]);
    seed.roster = Default::default();
    let (app, key, view, mut native) = open_app(seed, cx);
    native.update(|_, cx| cx.set_reduce_motion(false));
    set_motion(&app, true, &mut native);
    let opens = |native: &mut VisualTestContext| native.update(|_, cx| view.read(cx).opens());
    let frames = |native: &mut VisualTestContext| {
        for _ in 0..10 {
            let clock = native.executor().clone();
            clock.advance_clock(std::time::Duration::from_millis(100));
            native.update(|window, cx| window.simulate_next_frame(cx));
            native.update(drawn);
        }
    };
    frames(&mut native);
    let stands = |roster: Option<Roster>, native: &mut VisualTestContext| {
        if let Some(roster) = roster {
            (app.rail).update(native, |rail, cx| rail.read_off(roster, cx));
        }
        native.update(drawn);
        native.update(|_, cx| {
            let windows = app.windows.read(cx);
            let own = windows.own(key).unwrap();
            let stands = own.root.read(cx).get().mark;
            (stands, own.landing.at(stands))
        })
    };
    let over_the_window = (MarkStands::OverTheWindow, None);
    assert_eq!(stands(None, &mut native), over_the_window);
    assert!(opens(&mut native), "what was kept is still read");

    let (awaited, middle) = stands(Some(Roster::awaited()), &mut native);
    assert_eq!(awaited, MarkStands::InTheMiddle);
    assert_eq!(middle, native.debug_bounds("app-mark"));
    frames(&mut native);
    assert!(opens(&mut native), "the node is still asked");

    let (listed, lands) = stands(Some(Roster::listing(&["side-chat"])), &mut native);
    assert_eq!(listed, MarkStands::InItsPlace);
    let lands = lands.expect("the network's place was laid out");
    let (x, wide) = (f32::from(lands.origin.x), f32::from(lands.size.width));
    assert_eq!((x, wide), ((RAIL - 36.) / 2., 36.));
    assert!(opens(&mut native), "it is on its way");
    frames(&mut native);
    assert!(!opens(&mut native));
}

#[gpui_kit::test]
fn the_app_opens_with_the_logo_it_kept_of_its_network_and_asks_no_node_for_it(
    cx: &mut TestAppContext,
) {
    use crate::runtime::Roster;
    use crate::shell::layers::tests::{open_app, set_motion};
    use ducktape_host::render::{KeptPicture, opens_covered};
    use ducktape_host::session::{Wearer, read_once};
    const HERE: [u8; 32] = [1; 32];
    let mut seed = sidebar(&[], &[]);
    seed.roster = Default::default();
    seed.session.genesis = Some(HERE);
    seed.known.networks[0].genesis = Some(HERE);
    let known = seed.known.clone();
    seed.known.unread.insert(Wearer::Network(HERE));
    let (app, _, view, mut native) = open_app(seed, cx);
    native.update(|_, cx| cx.set_reduce_motion(false));
    set_motion(&app, true, &mut native);
    let logos = |native: &mut VisualTestContext| -> Vec<i32> {
        let clock = native.executor().clone();
        clock.advance_clock(std::time::Duration::from_millis(100));
        native.update(|window, cx| window.simulate_next_frame(cx));
        native.update(drawn);
        native.update(|window, _| {
            let scale = window.scale_factor();
            let wide = |image: &gpui_kit::PolychromeSprite| image.bounds.size.width.as_f32();
            let images = window.painted_images();
            (images.iter())
                .map(|image| (wide(image) / scale).round() as i32)
                .collect()
        })
    };
    let is_covered = |native: &mut VisualTestContext| {
        native.update(|_, cx| read_once(|reads| opens_covered(&app, reads), cx))
    };
    assert!(logos(&mut native).is_empty(), "it is still read");
    assert!(is_covered(&mut native), "by nothing yet");

    let with_logo = |shade| {
        let mut known = known.clone();
        let logo = KeptPicture::of_shade(shade);
        known.pictures.insert(Wearer::Network(HERE), logo);
        known
    };
    app.known
        .update(&mut native, |it, cx| it.seed(with_logo(1), cx));
    assert!(logos(&mut native).contains(&88), "over the window");
    assert!(is_covered(&mut native));
    (app.rail).update(&mut native, |rail, cx| {
        rail.read_off(Roster::unlisted("no route"), cx)
    });
    assert!(!is_covered(&mut native), "its screen shows from here on");
    for _ in 0..12 {
        assert!(!logos(&mut native).is_empty(), "on its way to the middle");
    }
    assert_eq!(logos(&mut native), [84], "in the middle");
    app.known
        .update(&mut native, |it, cx| it.seed(with_logo(2), cx));
    assert_eq!(logos(&mut native), [84], "the network's new one");

    (app.rail).update(&mut native, |rail, cx| {
        rail.read_off(Roster::listing(&["side-chat"]), cx)
    });
    for _ in 0..12 {
        assert!(!logos(&mut native).is_empty(), "on its way to its place");
    }
    assert_eq!(logos(&mut native), [36], "in its place");
    assert!(!native.update(|_, cx| view.read(cx).opens()));
}

#[gpui_kit::test]
fn the_desk_and_the_dot_follow_the_sidebar(cx: &mut TestAppContext) {
    let (view, mut native) = open(sidebar(&[], &[]), cx);
    let placed = |native: &mut VisualTestContext| {
        native.update(drawn);
        let dot = native.debug_bounds("status-dot");
        let desk = native.update(|_, cx| view.read(cx).layout(cx).desk);
        (desk, dot.expect("the dot was drawn"))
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
    draw_as(&app, DrawnLayout::Bar, &mut native);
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
fn the_columns_edge_is_pulled_beside_a_window_and_kept_once_let_go(cx: &mut TestAppContext) {
    use crate::shell::panes_tests::drag;
    let seed = sidebar(
        &["side-left", "side-front"],
        &[("side-left", None), ("side-front", None)],
    );
    let (view, mut native) = open(seed, cx);
    let at = instances(&view, &mut native);
    pane(&view, PaneMessage::Carry(Side::Right), &mut native);
    let column = (RAIL + 218., 400.);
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
    assert_eq!(
        front(&view, &mut native),
        at[1],
        "the window beside it took the press"
    );
}

/// A view that is one line across it, which its reader pulls to give its parts another height.
fn one_line_to_pull() -> view_wire::Node {
    use gpui_kit::Styled as _;
    let fills = || crate::render::test_style(gpui_kit::div().size_full().style().clone());
    let line = view_wire::Node::Container(view_wire::ContainerNode {
        id: None,
        style: fills(),
        interactivity: None,
        children: Vec::new(),
    });
    view_wire::Node::ResizeHandle {
        id: view_wire::ElementIdWire::Name("line".into()),
        style: fills(),
        interactivity: Default::default(),
        on_press: None,
        on_release: None,
        on_drag: Some(1),
        cursor: Some(view_wire::mouse::Cursor::ResizingVertically),
        content: Box::new(line),
        hold: None,
    }
}

/// A line of the slot's view reaches the column's edge, where both would take the press.
#[gpui_kit::test]
fn the_columns_edge_is_pulled_where_a_line_of_its_view_reaches_it(cx: &mut TestAppContext) {
    use crate::shell::panes_tests::drag;
    use view_wire::methods::Capability;
    const PANE: &str = "side-line-pane";
    const SLOT: &str = "side-line-slot";
    let (view, mut native) = open(sidebar(&[PANE, SLOT], &[(PANE, None)]), cx);
    let app = entities(&view, &mut native);
    let network = &app.net.network;
    crate::runtime::seat_drawing_for_test(network, SLOT, 200, one_line_to_pull());
    crate::runtime::declare_for_test(network, SLOT, &[Capability::Host, Capability::Slot]);
    let names_the_slot = crate::backend::NodeStatus {
        roles: abi::Roles::from_iter([(crate::runtime::slot::ROLE, SLOT)]),
        ..status(7)
    };
    polled(&app, names_the_slot, &mut native);
    for _ in 0..8 {
        native.update(draw);
        native.run_until_parked();
    }
    let width = |native: &VisualTestContext| {
        (app.prefs).read_with(native, |prefs, _| prefs.get().sidebar_width)
    };
    let inside = (RAIL + 100., 400.);
    drag(&mut native, inside, (inside.0 + 80., inside.1));
    assert_eq!(width(&native), None, "the view's own line was pulled");
    let edge = (RAIL + 218., 400.);
    drag(&mut native, edge, (edge.0 + 80., edge.1));
    assert_eq!(width(&native), Some(300.), "the edge was pulled");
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
fn a_window_with_no_room_beside_the_column_is_drawn_without_it(cx: &mut TestAppContext) {
    let seed = sidebar(&["side-left"], &[("side-left", None)]);
    let (view, mut native) = open(seed, cx);
    let (column, least) = (crate::shell::layers::SIDEBAR, crate::ui::layout::MIN_WIDTH);
    for (letters, wide, column) in [
        (1., RAIL + column + least, column),
        (1., RAIL + column + least - 1., 0.),
        (1., 1280., column),
        (2., 1280., column),
        (2., 1000., 0.),
        (2., 1280., column),
    ] {
        native.simulate_text_scale_factor(letters);
        native.simulate_resize(gpui_kit::size(gpui_kit::px(wide), gpui_kit::px(800.)));
        for _ in 0..3 {
            native.run_until_parked();
            let _ = native.update(drawn);
        }
        let desk = view.read_with(&native, |view, cx| view.layout(cx).desk);
        let desk = desk.expect("the desk is measured").0;
        let laid_out = native.update(|window, _| wide / window.zoom());
        assert!(
            (desk - (laid_out - RAIL - column)).abs() < 1.,
            "{desk} of {laid_out}, the letters {letters} times the usual"
        );
    }
    let kept = view.read_with(&native, |view, cx| view.app.prefs.read(cx).get().layout);
    assert_eq!(
        kept,
        Some(crate::backend::Layout::Sidebar),
        "the one chosen"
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
        native.simulate_keystrokes("tab shift-tab");
    }
}

#[gpui_kit::test]
fn the_control_center_is_the_column_alone_and_every_menu_fits_it(cx: &mut TestAppContext) {
    let mut seed = seeds::with_another(sidebar(&[], &[]));
    seed.prefs.layout = Some(crate::backend::Layout::Headless);
    let (view, mut native) = open(seed, cx);
    let control_center = crate::shell::windows::CONTROL_CENTER;
    native.simulate_resize(control_center);
    let nodes = native.update(drawn);
    let (wide, tall) = (
        f32::from(control_center.width),
        f32::from(control_center.height),
    );
    let [_, _, right, _] = bounds(&nodes, "shell:rail-search");
    assert_eq!(right, wide, "Search reaches the window's edge");
    for button in ["rail-notifications", "rail-connection", "settings"] {
        let [_, _, _, bottom] = bounds(&nodes, &format!("shell:{button}"));
        assert_eq!(bottom, tall, "{button} at the foot");
    }
    node(&nodes, &format!("shell:network-rail/{}", seeds::ANOTHER));
    let drawn_ids = ids(&nodes);
    for of_a_desk in ["bar", "sidebar-grip", "seat", "network-switcher"] {
        let name = format!("shell:{of_a_desk}");
        assert!(!drawn_ids.contains(&name), "{name} in {drawn_ids:?}");
    }
    for (menu, card) in [
        (Popover::Notifications, "notifications"),
        (Popover::Node, "node-status"),
        (Popover::Account, "account-menu"),
        (Popover::LeadsIn, "leads-in"),
        (Popover::NetworkTile(1), "network-tile-menu"),
    ] {
        crate::shell::layers::tests::show(&view, Some(Overlay::Menu(menu)), &mut native);
        native.update(drawn);
        let [x0, y0, x1, y1] =
            crate::shell::layers::tests::edges(&mut native, card).map(|at| at as f32);
        assert!(
            x0 >= 0. && y0 >= 0. && x1 <= wide && y1 <= tall,
            "{card} is cut: {x0},{y0} to {x1},{y1} in {wide} by {tall}"
        );
    }
}
