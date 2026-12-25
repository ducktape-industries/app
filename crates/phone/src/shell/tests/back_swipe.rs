//! Whatever holds the swipe back from beginning lets it go however that ends, on a screen that then draws nothing more.
use super::*;

const SWIPED: &str = "phone-back-swipe-test";

type Step = fn(&Entity<Root>, &mut VisualTestContext);
type Named = (&'static str, Step);
type Holds = (&'static str, Step, Vec<Named>);

fn stage() -> view_wire::Node {
    view_wire::Node::Container(view_wire::ContainerNode {
        id: Some(view_wire::ElementIdWire::Name("stage".into())),
        style: ducktape_host::render::test_style(div().size_full().style().clone()),
        interactivity: Some(Box::new(view_wire::Interactivity {
            on_scroll_wheel: Some(7),
            ..Default::default()
        })),
        children: Vec::new(),
    })
}

pub(super) fn actions() -> view_wire::Node {
    view_wire::Node::Sheet {
        id: view_wire::ElementIdWire::Name("actions".into()),
        label: Some("Message actions".into()),
        style: ducktape_host::render::test_style(div().style().clone()),
        detents: Vec::new(),
        on_dismiss: Some(8),
        child: Box::new(strip(Some("copy"), 40., None)),
        docks_below: None,
    }
}

pub(super) fn in_a_room(root: &Entity<Root>, cx: &mut VisualTestContext) {
    let still = view_wire::Frame {
        unchanged: true,
        ..Default::default()
    };
    let ticks = [
        page_frame("rooms", 0, false, true),
        page_frame("room", 1, true, false),
        still,
    ];
    open_ticking(root, SWIPED, &ticks, cx);
}

pub(super) fn room_shows(
    root: &Entity<Root>,
    holds: Vec<view_wire::Node>,
    cx: &mut VisualTestContext,
) {
    let tree = root.read_with(cx, |root, cx| root.seat_on_screen(cx)?.read(cx).tree());
    if let Some(tree) = tree {
        let room = view_page_of("room", 1, true, holds);
        tree.update(cx, |tree, cx| tree.replace(room, &[], cx));
    }
    cx.run_until_parked();
}

fn begins(root: &Entity<Root>, cx: &mut VisualTestContext) -> bool {
    let width = root.read_with(cx, |root, _| root.width);
    swipe::begins_here(point(px(width / 2.), px(400.)), point(px(300.), px(20.)))
}

fn dragged(by: f32, root: &Entity<Root>, cx: &mut VisualTestContext) {
    let width = root.read_with(cx, |root, _| root.width);
    root.update(cx, |root, cx| root.drag(width * by, 0., cx));
}

fn cancelled(root: &Entity<Root>, cx: &mut VisualTestContext) {
    root.update(cx, |root, cx| root.drag_cancelled(cx));
}

fn back(root: &Entity<Root>, cx: &mut VisualTestContext) {
    root.update(cx, |root, cx| root.back(cx));
}

fn swiped_off(root: &Entity<Root>, cx: &mut VisualTestContext) {
    dragged(0.75, root, cx);
    let_go(root, cx);
}

fn plain(root: &Entity<Root>, cx: &mut VisualTestContext) {
    room_shows(root, vec![marked_row(true)], cx);
}

pub(super) fn alerted(root: &Entity<Root>, cx: &mut VisualTestContext) {
    root.update(cx, |root, cx| {
        root.alert(Phrase::as_is("Alert"), Phrase::as_is("Over the view"), cx)
    });
}

fn redrawn(root: &Entity<Root>, cx: &mut VisualTestContext) {
    root.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
}

#[gpui_kit::test]
fn a_box_that_took_the_drag_is_gone_with_the_draw_that_took_it_away(cx: &mut TestAppContext) {
    ducktape_host::contract::testing::touch_first_for_test(true);
    let (root, _, cx) = phone(cx);
    in_a_room(&root, cx);
    assert!(begins(&root, cx), "no swipe begins in a room");
    for _ in 0..2 {
        room_shows(&root, vec![stage()], cx);
        assert!(!begins(&root, cx), "a swipe began on what takes every drag");
        plain(&root, cx);
        assert_eq!(swipe::published().claimed, []);
        assert!(begins(&root, cx), "what is gone still takes the drag");
    }
    ducktape_host::contract::testing::touch_first_for_test(false);
}

#[gpui_kit::test]
fn a_swipe_nothing_followed_leaves_the_next_one_free(cx: &mut TestAppContext) {
    let (root, _, cx) = phone(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    root.update(cx, |root, cx| root.open(PROGRAM, cx));
    run_out(cx);
    let ends: [Named; 2] = [("let go short", let_go), ("cancelled", cancelled)];
    for (end, ends) in ends {
        assert!(begins(&root, cx));
        dragged(0.1, &root, cx);
        redrawn(&root, cx);
        assert!(!begins(&root, cx), "one began under a finger");
        ends(&root, cx);
        cx.run_until_parked();
        assert!(begins(&root, cx), "none begins after one {end}");
    }
}

#[gpui_kit::test]
fn all_that_holds_the_swipe_lets_it_go_however_it_ends(cx: &mut TestAppContext) {
    ducktape_host::contract::testing::touch_first_for_test(true);
    let (root, _, cx) = phone(cx);
    in_a_room(&root, cx);
    let sheet_up: Step = |root, cx| {
        root.update(cx, |root, cx| {
            root.set_sheet(Some(Sheet::Program(SWIPED)), cx)
        })
    };
    let sheet_closed: Step = |root, cx| root.update(cx, |root, cx| root.close_sheet(cx));
    let held: [Holds; 6] = [
        (
            "the invite scan",
            |root, cx| drop(invites::scan(root, cx)),
            vec![("Back", back)],
        ),
        (
            "an alert",
            alerted,
            vec![("Back", back), ("the edge's swipe", swiped_off)],
        ),
        (
            "a sheet of the shell's",
            sheet_up,
            vec![
                ("Back", back),
                ("closed", sheet_closed),
                ("the edge's swipe", swiped_off),
            ],
        ),
        (
            "a sheet of the view's",
            |root, cx| room_shows(root, vec![actions()], cx),
            vec![("taken away", plain)],
        ),
        (
            "a box that takes every drag",
            |root, cx| room_shows(root, vec![stage()], cx),
            vec![("taken away", plain)],
        ),
        (
            "a finger",
            |root, cx| dragged(0.1, root, cx),
            vec![
                ("let go short", let_go),
                ("cancelled", cancelled),
                ("a Back the view stays through", swiped_off),
            ],
        ),
    ];
    for (what, holds, ends) in held {
        for (end, ends) in ends {
            assert!(begins(&root, cx), "before {what}");
            holds(&root, cx);
            cx.run_until_parked();
            assert!(!begins(&root, cx), "a swipe began under {what}");
            run_out(cx);
            assert!(!begins(&root, cx), "a swipe began under {what}, at rest");
            ends(&root, cx);
            run_out(cx);
            assert!(begins(&root, cx), "{what} ended by {end} still holds it");
        }
    }
    dragged(0.1, &root, cx);
    root.update(cx, |root, cx| root.left_network(cx));
    cancelled(&root, cx);
    run_out(cx);
    in_a_room(&root, cx);
    assert!(begins(&root, cx), "none begins after a network left");
    ducktape_host::contract::testing::touch_first_for_test(false);
}

#[gpui_kit::test]
fn what_an_embedded_part_has_open_shuts_before_the_room_it_stands_in(cx: &mut TestAppContext) {
    const PART: &str = "phone-back-part-test";
    ducktape_host::contract::testing::touch_first_for_test(true);
    let (root, stack, cx) = phone(cx);
    let shared = root.read_with(cx, |root, _| root.shared.clone());
    shared.rail.update(cx, |rail, cx| {
        rail.read_off(Roster::listing(&[SWIPED, PART]), cx)
    });
    run_out(cx);
    let network = &shared.net.network;
    let part = view_wire::Frame {
        root: Some(view_page_of("messages", 0, true, vec![actions()])),
        ..Default::default()
    };
    ducktape_host::runtime::seat_ticking_for_test(network, PART, 320, &[part]);
    let embed = view_wire::Node::Embed {
        shares_layer: true,
        id: view_wire::ElementIdWire::Name("part".into()),
        link: format!("duck://{PART}/room/7"),
        style: ducktape_host::render::test_style(div().size_full().style().clone()),
        given: Vec::new(),
        on_ask: None,
        on_stopped: None,
        flows: false,
        retired_lend: false,
        fits: false,
        body: true,
    };
    let room = view_wire::Frame {
        root: Some(view_page_of("room", 1, true, vec![embed])),
        ..Default::default()
    };
    let ticks = [page_frame("rooms", 0, false, true), room];
    open_ticking(&root, SWIPED, &ticks, cx);
    run_out(cx);
    let backs = |program: &str| {
        ducktape_host::runtime::ticks_for_test(network, program)
            .iter()
            .flatten()
            .filter(|event| matches!(event, view_wire::Event::Back { .. }))
            .count()
    };
    assert!(!begins(&root, cx), "the swipe drags the room from under it");
    root.update(cx, |root, cx| root.back(cx));
    run_out(cx);
    assert_eq!((backs(PART), backs(SWIPED)), (1, 0));
    assert_eq!(top(&stack, cx), Some(SWIPED));
    ducktape_host::contract::testing::touch_first_for_test(false);
}

fn held_by(root: &Entity<Root>, cx: &mut VisualTestContext) -> String {
    root.read_with(cx, |root, cx| {
        let tree = (root.seat_on_screen(cx)).and_then(|seat| seat.read(cx).tree());
        let rests = tree.map(|tree| tree.read(cx).page_rests(cx));
        format!(
            "{:?}: covered {}, sliding {}, a finger {:?}, the view's page at rest {rests:?}, published {:?}",
            root.page(cx),
            root.covered(cx),
            root.sliding(cx),
            root.swipe,
            swipe::published(),
        )
    })
}

fn now(root: &Entity<Root>, cx: &mut VisualTestContext) -> swipe::Shown {
    cx.update(|window, cx| root.read(cx).swipe_shown(window, cx))
}

#[gpui_kit::test]
fn back_that_takes_an_alert_lets_go_of_the_networks_under_the_finger(cx: &mut TestAppContext) {
    ducktape_host::contract::testing::touch_first_for_test(true);
    let (root, _, cx) = phone(cx);
    run_out(cx);
    dragged(0.5, &root, cx);
    let pulled = |root: &Root, _: &App| root.drawer.is_some();
    assert!(root.read_with(cx, pulled), "no networks under the finger");
    alerted(&root, cx);
    back(&root, cx);
    run_out(cx);
    frames(cx);
    assert!(root.read_with(cx, |root, _| root.alert.is_none()));
    assert!(
        !root.read_with(cx, pulled),
        "left half open under no finger"
    );
    ducktape_host::contract::testing::touch_first_for_test(false);
}

fn all_over(root: &Entity<Root>, cx: &mut VisualTestContext) {
    cancelled(root, cx);
    plain(root, cx);
    root.update(cx, |root, cx| {
        root.set_sheet(None, cx);
        root.shut_networks(cx);
    });
    if root.read_with(cx, |root, _| root.alert.is_some()) {
        back(root, cx);
    }
    run_out(cx);
    run_out(cx);
}

#[gpui_kit::test]
fn whatever_happens_in_whatever_order_the_next_swipe_begins(cx: &mut TestAppContext) {
    const ORDERS: u32 = 40;
    const LONG: usize = 24;
    let steps: [Named; 17] = [
        ("dragged a little", |root, cx| dragged(0.1, root, cx)),
        ("dragged far", |root, cx| dragged(0.75, root, cx)),
        ("dragged left", |root, cx| dragged(-0.3, root, cx)),
        ("let go", let_go),
        ("cancelled", cancelled),
        ("back", back),
        ("a moment", |_, cx| {
            cx.executor()
                .advance_clock(std::time::Duration::from_millis(100));
            frames(cx);
        }),
        ("a second", |_, cx| run_out(cx)),
        ("redrawn", redrawn),
        ("alerted", alerted),
        ("a sheet", |root, cx| {
            root.update(cx, |root, cx| {
                root.set_sheet(Some(Sheet::Program(SWIPED)), cx)
            })
        }),
        ("no sheet", |root, cx| {
            root.update(cx, |root, cx| root.set_sheet(None, cx))
        }),
        ("a view's sheet", |root, cx| {
            room_shows(root, vec![actions()], cx)
        }),
        ("a stage", |root, cx| room_shows(root, vec![stage()], cx)),
        ("plain", plain),
        ("home", |root, cx| {
            root.update(cx, |root, cx| root.go_to(Tab::Home, cx))
        }),
        ("the networks", |root, cx| {
            root.update(cx, |root, cx| root.go_to(Tab::Home, cx));
            run_out(cx);
            swiped_off(root, cx);
        }),
    ];
    ducktape_host::contract::testing::touch_first_for_test(true);
    let (root, _, cx) = phone(cx);
    in_a_room(&root, cx);
    let mut dice: u32 = 2035;
    let mut wrong = Vec::new();
    for _ in 0..ORDERS {
        let mut done = Vec::new();
        for _ in 0..LONG {
            dice = dice.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let (step, run) = steps[(dice >> 16) as usize % steps.len()];
            done.push(step);
            run(&root, cx);
            cx.run_until_parked();
            let now = now(&root, cx);
            if swipe::published() != now {
                let held = held_by(&root, cx);
                wrong.push(format!("the copy is not {now:?}: {held}, after {done:?}"));
            }
        }
        all_over(&root, cx);
        let shell = begins(&root, cx);
        let held = held_by(&root, cx);
        root.update(cx, |root, cx| root.open(SWIPED, cx));
        run_out(cx);
        all_over(&root, cx);
        for (begins, held) in [(shell, held), (begins(&root, cx), held_by(&root, cx))] {
            if !begins {
                wrong.push(format!("no swipe begins: {held}, after {done:?}"));
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "{}: {:#?}",
        wrong.len(),
        &wrong[..wrong.len().min(4)]
    );
    ducktape_host::contract::testing::touch_first_for_test(false);
}
