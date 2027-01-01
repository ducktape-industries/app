//! The Sheet node: a bottom sheet under a Compact body, a centred modal at
//! a wider one; the view decides whether it is open.
use super::*;

use crate::contract::testing::haptics_played_for_test;
use view_wire::methods::Haptic;

const DISMISS: u32 = 7;

fn page(open: bool) -> wire::Node {
    let mut children = vec![container("base", [button("open", "Actions")])];
    if open {
        children.push(wire::Node::Sheet {
            id: named_id("actions"),
            label: Some("Message actions".into()),
            style: crate::render::plain_style(),
            detents: vec![0.5, 1.],
            on_dismiss: Some(DISMISS),
            docks_below: None,
            child: Box::new(container("rows", [button("copy", "Copy text")])),
        });
    }
    sized(
        "root",
        container("page", children),
        Some(fill()),
        Some(fill()),
    )
}

fn open(
    cx: &mut gpui_kit::TestAppContext,
    width: f32,
    height: f32,
) -> (
    Entity<ViewTree>,
    gpui_kit::VisualTestContext,
    Rc<RefCell<Vec<wire::Event>>>,
    Subscription,
) {
    cx.update(gpui_kit::init);
    let window = cx.open_window(size(px(width), px(height)), |_, _| {
        ViewTree::new(page(true)).with_keys_grant(true)
    });
    let tree = window.root(cx).unwrap();
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    let (events, subscription) = emitted(&tree, &mut native);
    native.update(crate::render::draw_frame);
    (tree, native, events, subscription)
}

fn dismissals(events: &RefCell<Vec<wire::Event>>) -> usize {
    events
        .borrow()
        .iter()
        .filter(|event| matches!(event, wire::Event::Message(DISMISS)))
        .count()
}

fn rest(tree: &Entity<ViewTree>, native: &gpui_kit::VisualTestContext) -> Option<usize> {
    tree.read_with(native, |tree, _| {
        tree.sheets.values().next().map(|state| state.rest())
    })
}

fn show(tree: &Entity<ViewTree>, native: &mut gpui_kit::VisualTestContext, open: bool) {
    tree.update(native, |tree, cx| tree.replace(page(open), &[], cx));
    native.update(crate::render::draw_frame);
}

fn press(native: &mut gpui_kit::VisualTestContext, x: f32, y: f32) {
    let at = point(px(x), px(y));
    native.simulate_mouse_move(at, None, Default::default());
    native.simulate_mouse_down(at, MouseButton::Left, Default::default());
    native.simulate_mouse_up(at, MouseButton::Left, Default::default());
}

fn drag(native: &mut gpui_kit::VisualTestContext, x: f32, from: f32, to: f32) {
    let (from, to) = (point(px(x), px(from)), point(px(x), px(to)));
    native.simulate_mouse_move(from, None, Default::default());
    native.simulate_mouse_down(from, MouseButton::Left, Default::default());
    native.simulate_mouse_move(to, Some(MouseButton::Left), Default::default());
    native.simulate_mouse_up(to, MouseButton::Left, Default::default());
    native.update(crate::render::draw_frame);
}

#[gpui_kit::test]
fn a_sheet_closed_by_its_scrim_opens_again(cx: &mut gpui_kit::TestAppContext) {
    let (tree, mut native, events, _subscription) = open(cx, 390., 844.);
    assert_eq!(rest(&tree, &native), Some(0), "opened at the first detent");
    haptics_played_for_test();
    press(&mut native, 195., 600.);
    assert_eq!(
        dismissals(&events),
        0,
        "a press on the panel is the panel's"
    );
    assert!(haptics_played_for_test().is_empty());
    press(&mut native, 195., 100.);
    assert_eq!(
        dismissals(&events),
        1,
        "the scrim asks the view to close it"
    );
    assert_eq!(haptics_played_for_test(), [Haptic::Touch]);
    show(&tree, &mut native, false);
    assert_eq!(rest(&tree, &native), None, "the view closed it");
    show(&tree, &mut native, true);
    assert_eq!(
        rest(&tree, &native),
        Some(0),
        "open again, at its first detent"
    );
    press(&mut native, 195., 100.);
    assert_eq!(dismissals(&events), 2, "and its scrim works again");
}

#[gpui_kit::test]
fn the_handle_drags_between_detents_and_down_to_dismiss(cx: &mut gpui_kit::TestAppContext) {
    let (tree, mut native, events, _subscription) = open(cx, 390., 844.);
    haptics_played_for_test();
    drag(&mut native, 195., 432., 40.);
    assert_eq!(
        rest(&tree, &native),
        Some(1),
        "dragged up to the second detent"
    );
    assert_eq!(dismissals(&events), 0);
    drag(&mut native, 195., 10., 500.);
    assert_eq!(
        rest(&tree, &native),
        Some(0),
        "short of the bottom: back at the first"
    );
    assert_eq!(dismissals(&events), 0);
    assert!(haptics_played_for_test().is_empty());
    drag(&mut native, 195., 432., 800.);
    assert_eq!(
        dismissals(&events),
        1,
        "let go near the bottom: the view is asked to close it"
    );
    assert_eq!(haptics_played_for_test(), [Haptic::Touch]);
    assert_eq!(rest(&tree, &native), Some(0));
}

#[gpui_kit::test]
fn a_wide_body_centres_the_sheet(cx: &mut gpui_kit::TestAppContext) {
    let (_tree, mut native, events, _subscription) = open(cx, 1000., 700.);
    press(&mut native, 500., 350.);
    assert_eq!(dismissals(&events), 0, "the panel is in the middle");
    press(&mut native, 20., 350.);
    assert_eq!(dismissals(&events), 1, "beside it is the scrim");
}

#[gpui_kit::test]
fn a_sheet_is_closed_by_the_keys_from_its_last_stop(cx: &mut gpui_kit::TestAppContext) {
    for wide in [390., 1000.] {
        let (tree, mut native, events, _subscription) = open(cx, wide, 700.);
        native.update(|window, _| window.simulate_a11y());
        native.run_until_parked();
        let first = native.update(|window, cx| keys_at(tree.read(cx), window));
        assert_eq!(first.as_deref(), Some("root/page/actions/rows/copy"));
        native.update(|window, cx| window.focus_next(cx));
        native.update(crate::render::draw_frame);
        let told = super::heard::told_to_a_reader(&mut native);
        let last = told.focused().map(|it| (&it["role"], &it["label"]));
        assert_eq!(last, Some((&"Button".into(), &"Close".into())), "{wide}");
        native.update(|window, cx| {
            let keystroke = gpui_kit::Keystroke::parse("enter").unwrap();
            window.dispatch_keystroke(keystroke.clone(), cx);
            let up = gpui_kit::KeyUpEvent { keystroke };
            window.dispatch_event(gpui_kit::PlatformInput::KeyUp(up), cx);
        });
        native.run_until_parked();
        assert_eq!(dismissals(&events), 1, "{wide}");
    }
}

#[gpui_kit::test]
fn a_reader_closes_a_sheet_by_its_close(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::accesskit::{Action, ActionRequest, NodeId, TreeId};
    for (wide, fingers) in [(390., false), (390., true), (1000., false)] {
        crate::contract::testing::touch_first_for_test(fingers);
        let (_tree, mut native, events, _subscription) = open(cx, wide, 700.);
        native
            .executor()
            .advance_clock(crate::motion::idiom().sheet.duration);
        native.update(|window, _| window.simulate_a11y());
        native.run_until_parked();
        native.update(crate::render::draw_frame);
        native.update(|window, cx| {
            let json = window.debug_a11y_tree_json().expect("a tree");
            let tree: serde_json::Value = serde_json::from_str(&json).unwrap();
            let mut nodes = tree["nodes"].as_object().unwrap().values();
            let close = nodes.find(|node| node["aria"]["label"] == "Close");
            let id = close.expect("Close is told")["accesskit_id"].as_str();
            let press = ActionRequest {
                action: Action::Click,
                target_tree: TreeId::ROOT,
                target_node: NodeId(id.unwrap().parse().unwrap()),
                data: None,
            };
            window.simulate_a11y_action(press, cx);
        });
        crate::contract::testing::touch_first_for_test(false);
        assert_eq!(dismissals(&events), 1, "{wide}, fingers {fingers}");
    }
}

#[gpui_kit::test]
fn escape_asks_to_close_the_sheet(cx: &mut gpui_kit::TestAppContext) {
    let (_tree, mut native, events, _subscription) = open(cx, 390., 844.);
    native.run_until_parked();
    native.simulate_keystrokes("escape");
    assert_eq!(dismissals(&events), 1);
}

#[gpui_kit::test]
fn escape_closes_the_sheet_under_touch_too(cx: &mut gpui_kit::TestAppContext) {
    crate::contract::testing::touch_first_for_test(true);
    let (_tree, mut native, events, _subscription) = open(cx, 390., 844.);
    native.run_until_parked();
    native.simulate_keystrokes("escape");
    crate::contract::testing::touch_first_for_test(false);
    assert_eq!(dismissals(&events), 1);
}

#[gpui_kit::test]
fn a_centred_sheet_under_touch_keeps_the_handle_band(cx: &mut gpui_kit::TestAppContext) {
    crate::contract::testing::touch_first_for_test(true);
    let (tree, mut native, _events, _subscription) = open(cx, 1000., 700.);
    let below_centre = |native: &mut gpui_kit::VisualTestContext| {
        native.update(|window, _| {
            let rows = window.find(crate::render::view_id("rows")).bounds();
            f32::from(rows.top() - (px(700.) - rows.size.height) / 2.)
        })
    };
    let band = crate::render::sheet::HANDLE_BAND;
    assert!(
        (below_centre(&mut native) - band / 2.).abs() < 1.,
        "the band is over the rows"
    );
    crate::contract::testing::touch_first_for_test(false);
    show(&tree, &mut native, false);
    show(&tree, &mut native, true);
    assert!(
        below_centre(&mut native).abs() < 1.,
        "a desktop sheet is the view's own"
    );
}

fn fitted(rows: f32) -> wire::Node {
    let sheet = wire::Node::Sheet {
        id: named_id("actions"),
        label: Some("Agent".into()),
        style: crate::render::plain_style(),
        detents: Vec::new(),
        on_dismiss: Some(DISMISS),
        docks_below: None,
        child: Box::new(sized(
            "rows",
            button("rename", "Rename"),
            Some(fill()),
            Some(fixed(rows)),
        )),
    };
    sized(
        "root",
        container(
            "page",
            [container("base", [button("open", "Agents")]), sheet],
        ),
        Some(fill()),
        Some(fill()),
    )
}

/// Where the rows of a modal stand, from their top down.
fn stands(
    tree: &Entity<ViewTree>,
    native: &mut gpui_kit::VisualTestContext,
    rows: Option<f32>,
) -> (f32, f32) {
    let page = rows.map_or_else(|| page(false), fitted);
    tree.update(native, |tree, cx| tree.replace(page, &[], cx));
    native.update(crate::render::draw_frame);
    native.update(|window, _| {
        let bounds = window
            .try_find(crate::render::view_id("rows"))
            .map(|rows| rows.bounds())
            .unwrap_or_default();
        (f32::from(bounds.top()), f32::from(bounds.bottom()))
    })
}

#[gpui_kit::test]
fn a_modal_keeps_its_top_even_when_the_extra_rows_have_to_scroll(
    cx: &mut gpui_kit::TestAppContext,
) {
    let (tree, mut native, _events, _subscription) = open(cx, 1000., 900.);
    stands(&tree, &mut native, None);
    let opened = stands(&tree, &mut native, Some(600.));
    assert_eq!(opened, (150., 750.), "it opens in the middle");
    let shorter = stands(&tree, &mut native, Some(100.));
    assert_eq!(shorter, (150., 250.), "only its foot came up");
    let taller = stands(&tree, &mut native, Some(400.));
    assert_eq!(taller, (150., 550.), "and went down again");
    let tallest = stands(&tree, &mut native, Some(800.));
    assert_eq!(tallest, (150., 950.), "the rows keep their place and size");
    native.update(|window, _| {
        let panel = window.find(host_id("sheet-panel")).bounds();
        assert_eq!(panel.top(), px(150.));
        assert_eq!(panel.bottom(), px(884.), "it scrolls inside the inset");
    });
    let folded = stands(&tree, &mut native, Some(600.));
    assert_eq!(folded, opened);
    stands(&tree, &mut native, Some(800.));
    let over = point(px(500.), px(450.));
    native.simulate_mouse_move(over, None, Default::default());
    native.simulate_event(gpui_kit::ScrollEvent {
        position: over,
        delta: gpui_kit::ScrollDelta::Pixels(point(px(0.), px(-800.))),
        ..Default::default()
    });
    native.update(crate::render::draw_frame);
    native.update(|window, _| {
        let rows = window.find(crate::render::view_id("rows")).bounds();
        assert_eq!(rows.bottom(), px(884.), "the last row comes into view");
    });
    stands(&tree, &mut native, None);
    let again = stands(&tree, &mut native, Some(100.));
    assert_eq!(again, (400., 500.), "opened anew, in the middle");
}

#[gpui_kit::test]
fn a_modal_stands_whole_in_a_window_that_gets_shorter(cx: &mut gpui_kit::TestAppContext) {
    let (tree, mut native, _events, _subscription) = open(cx, 1000., 900.);
    stands(&tree, &mut native, None);
    stands(&tree, &mut native, Some(800.));
    stands(&tree, &mut native, Some(100.));
    native.simulate_resize(size(px(1000.), px(400.)));
    let whole = stands(&tree, &mut native, Some(100.));
    assert_eq!(whole, (150., 250.), "its top would be over the edge");
}

#[gpui_kit::test]
fn a_press_on_a_fitted_handle_closes_it_once(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let window = cx.open_window(size(px(390.), px(844.)), |_, _| {
        ViewTree::new(fitted(300.)).with_keys_grant(true)
    });
    let tree = window.root(cx).unwrap();
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    let (events, _subscription) = emitted(&tree, &mut native);
    native.update(crate::render::draw_frame);
    let band = crate::render::sheet::HANDLE_BAND;
    press(&mut native, 195., 844. - 300. - band / 2.);
    assert_eq!(dismissals(&events), 1);
}

#[gpui_kit::test]
fn a_sheet_with_no_detents_is_as_tall_as_its_child(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let window = cx.open_window(size(px(390.), px(844.)), |_, _| {
        ViewTree::new(fitted(300.)).with_keys_grant(true)
    });
    let tree = window.root(cx).unwrap();
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    let (events, _subscription) = emitted(&tree, &mut native);
    native.update(crate::render::draw_frame);
    native.update(crate::render::draw_frame);
    let top = |native: &mut gpui_kit::VisualTestContext| {
        native.update(|window, _| {
            f32::from(window.find(crate::render::view_id("rows")).bounds().top())
        })
    };
    let band = crate::render::sheet::HANDLE_BAND;
    assert!((top(&mut native) - (844. - 300.)).abs() < 1., "fitted");
    let handle = 844. - 300. - band / 2.;
    drag(&mut native, 195., handle, handle + 60.);
    native.update(crate::render::draw_frame);
    assert!(
        (top(&mut native) - (844. - 300.)).abs() < 1.,
        "a short drag snaps back to the fitted height"
    );
    assert_eq!(dismissals(&events), 0);
    drag(&mut native, 195., handle, 830.);
    assert_eq!(dismissals(&events), 1, "near the bottom it asks to close");
    tree.update(&mut native, |tree, cx| tree.replace(fitted(2000.), &[], cx));
    native.update(crate::render::draw_frame);
    let capped = top(&mut native);
    assert!(
        (capped - (1. + band)).abs() < 1.,
        "capped at the body: {capped}"
    );
}

#[gpui_kit::test]
fn under_touch_a_sheet_slides_up_and_down_and_then_stays_still(cx: &mut gpui_kit::TestAppContext) {
    crate::contract::testing::touch_first_for_test(true);
    let (tree, mut native, events, _subscription) = open(cx, 390., 844.);
    let rows = |native: &mut gpui_kit::VisualTestContext| {
        native.update(|window, _| {
            window
                .try_find(crate::render::view_id("rows"))
                .map(|rows| f32::from(rows.bounds().top()))
        })
    };
    let frames = |native: &mut gpui_kit::VisualTestContext| {
        native.update(|window, cx| window.simulate_next_frame(cx))
    };
    let coming = rows(&mut native).expect("drawn");
    assert!(frames(&mut native) > 0, "a sheet coming asked for no frame");
    native
        .executor()
        .advance_clock(crate::motion::idiom().sheet.duration);
    native.update(crate::render::draw_frame);
    let up = rows(&mut native).expect("drawn");
    assert!(coming > up + 100., "it did not come up: {coming} -> {up}");
    frames(&mut native);
    assert_eq!(frames(&mut native), 0, "a sheet at rest asked for a frame");

    show(&tree, &mut native, false);
    let going = rows(&mut native).expect("a sheet going is drawn");
    assert!(frames(&mut native) > 0, "a sheet going asked for no frame");
    press(&mut native, 195., 100.);
    assert_eq!(dismissals(&events), 0, "a sheet going took a press");
    native
        .executor()
        .advance_clock(crate::motion::idiom().sheet.duration);
    native.update(crate::render::draw_frame);
    assert_eq!(rows(&mut native), None, "a sheet gone is still drawn");
    assert!(going >= up, "it went up as it went");
    frames(&mut native);
    assert_eq!(frames(&mut native), 0, "a frame asked for after it went");

    crate::contract::testing::touch_first_for_test(false);
    show(&tree, &mut native, true);
    assert_eq!(
        rows(&mut native),
        Some(up),
        "the touch sheet landed elsewhere"
    );
    assert_eq!(frames(&mut native), 0, "a pointer's sheet moved");
}

#[gpui_kit::test]
fn a_sheet_is_on_its_way_in_its_first_drawing(cx: &mut gpui_kit::TestAppContext) {
    crate::contract::testing::touch_first_for_test(true);
    let (tree, mut native, _, _subscription) = open(cx, 390., 844.);
    let top = |window: &Window| {
        let rows = window.try_find(crate::render::view_id("rows"));
        f32::from(rows.expect("drawn").bounds().top())
    };
    let hidden = native.update(|window, _| top(window));
    show(&tree, &mut native, false);
    (native.executor()).advance_clock(crate::motion::idiom().sheet.duration);
    native.update(crate::render::draw_frame);
    native.run_until_parked();
    let first = native.update(|window, cx| {
        tree.update(cx, |tree, cx| tree.replace(page(true), &[], cx));
        (cx.background_executor()).advance_clock(std::time::Duration::from_millis(40));
        crate::render::draw_frame(window, cx);
        top(window)
    });
    assert!(first < hidden, "{first}, from {hidden}");
    crate::contract::testing::touch_first_for_test(false);
}

fn put_a_row_that_moves(node: &mut wire::Node) {
    let holds_the_rows = node.identity() == Some(&named_id("rows"));
    if holds_the_rows {
        *node = container("rows", [moves_by_itself("row")]);
        return;
    }
    for child in node.children_mut() {
        put_a_row_that_moves(child);
    }
}

#[gpui_kit::test]
fn under_touch_a_row_that_moves_by_itself_goes_where_its_sheet_goes(
    cx: &mut gpui_kit::TestAppContext,
) {
    crate::contract::testing::touch_first_for_test(true);
    let (tree, mut native, _events, _subscription) = open(cx, 390., 844.);
    let top = |native: &mut gpui_kit::VisualTestContext, key: &str| {
        native.update(|window, _| {
            let found = window.find(crate::render::view_id(key));
            f32::from(found.bounds().top())
        })
    };
    for up in [true, false] {
        let mut root = page(up);
        put_a_row_that_moves(&mut root);
        tree.update(&mut native, |tree, cx| tree.replace(root, &[], cx));
        native.update(crate::render::draw_frame);
        for _ in 0..3 {
            let before = top(&mut native, "rows");
            native
                .executor()
                .advance_clock(crate::motion::idiom().sheet.duration / 8);
            native.update(crate::render::draw_frame);
            let (sheet, row) = (top(&mut native, "rows"), top(&mut native, "row"));
            assert_ne!(sheet, before, "up {up}: the sheet stands still");
            assert!((row - sheet).abs() < 1., "up {up}: {row} {sheet}");
        }
    }
    crate::contract::testing::touch_first_for_test(false);
}

/// The keyboard takes room before the view has answered for the body it leaves, as the sheet comes, rests or goes.
#[gpui_kit::test]
fn a_sheet_keeps_its_share_of_a_room_its_view_has_not_heard_of(cx: &mut gpui_kit::TestAppContext) {
    crate::contract::testing::touch_first_for_test(true);
    for stage in ["it comes", "it rests", "it goes"] {
        let (tree, mut native, _events, _subscription) = open(cx, 390., 800.);
        let tell = |height: f32, native: &mut gpui_kit::VisualTestContext| {
            tree.update(native, |tree, cx| tree.set_body(Some((390., height)), cx));
            native.update(crate::render::draw_frame);
        };
        let top = |native: &mut gpui_kit::VisualTestContext| {
            native.update(|window, _| {
                f32::from(window.find(crate::render::view_id("rows")).bounds().top())
            })
        };
        let after = |part: u32, native: &mut gpui_kit::VisualTestContext| {
            let whole = crate::motion::idiom().sheet.duration;
            native.executor().advance_clock(whole / part);
            native.update(crate::render::draw_frame);
        };
        tell(800., &mut native);
        let over_its_rows = top(&mut native) - 800.;
        if stage == "it comes" {
            after(8, &mut native);
        } else {
            after(1, &mut native);
            assert_eq!(top(&mut native), 400. + over_its_rows);
        }
        if stage == "it goes" {
            show(&tree, &mut native, false);
            after(8, &mut native);
        }
        let share = (top(&mut native) - over_its_rows) / 800.;
        native.simulate_resize(size(px(390.), px(500.)));
        native.update(crate::render::draw_frame);
        let unheard = top(&mut native);
        let is_its_share = (unheard - over_its_rows - 500. * share).abs() < 1.;
        assert!(is_its_share, "{stage}: {share} of 500 is at {unheard}");
        tell(500., &mut native);
        let heard = top(&mut native);
        assert!(
            (heard - unheard).abs() < 1.,
            "{stage}: it moved as the view answered: {unheard} -> {heard}"
        );
        if stage == "it goes" {
            show(&tree, &mut native, true);
            let back = top(&mut native);
            assert!(
                (back - heard).abs() < 1.,
                "{stage}: it turned back from elsewhere: {heard} -> {back}"
            );
        }
    }
    crate::contract::testing::touch_first_for_test(false);
}

/// A pull down puts a phone's keyboard away while it moves a sheet, so the room grows under the hand, and it may let
/// go while the room still grows, before the view has answered for it.
#[gpui_kit::test]
fn a_held_sheet_stays_under_the_hand_as_its_room_grows(cx: &mut gpui_kit::TestAppContext) {
    const HOME_BAR: f32 = 34.;
    crate::contract::testing::touch_first_for_test(true);
    cx.update(gpui_kit::init);
    for (sheet, is_fitted) in [(page(true), false), (fitted(300.), true)] {
        let window = cx.open_window(size(px(390.), px(500.)), move |_, cx| {
            let mut tree = ViewTree::new(sheet).with_keys_grant(true);
            tree.set_home_bar(px(HOME_BAR), cx);
            tree
        });
        let tree = window.root(cx).unwrap();
        let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
        // The view is told of the room at its own time, which the room does not wait for.
        let tell = |height: f32, native: &mut gpui_kit::VisualTestContext| {
            tree.update(native, |tree, cx| tree.set_body(Some((390., height)), cx));
            native.update(crate::render::draw_frame);
        };
        let edges = |native: &mut gpui_kit::VisualTestContext| {
            native.update(|window, _| {
                let panel = window.find(host_id("sheet-panel")).bounds();
                let [top, foot] = [panel.top(), panel.bottom()].map(|at| f32::from(at).round());
                (top, foot)
            })
        };
        let rests = |native: &mut gpui_kit::VisualTestContext| {
            native.update(crate::render::draw_frame);
            native.update(crate::render::draw_frame);
            let whole = crate::motion::idiom().sheet.duration;
            native.executor().advance_clock(whole);
            native.update(crate::render::draw_frame);
        };
        tell(500., &mut native);
        rests(&mut native);
        let (taken, foot) = edges(&mut native);
        assert_eq!(foot, 500., "fitted: {is_fitted}");
        let [handle, lower] = [10., 40.].map(|y| point(px(195.), px(taken + y)));
        native.simulate_mouse_move(handle, None, Default::default());
        native.simulate_mouse_down(handle, MouseButton::Left, Default::default());
        native.simulate_mouse_move(lower, Some(MouseButton::Left), Default::default());
        native.update(crate::render::draw_frame);
        assert_eq!(edges(&mut native).0, taken + 30., "fitted: {is_fitted}");

        native.simulate_resize(size(px(390.), px(800.)));
        native.update(crate::render::draw_frame);
        assert_eq!(
            edges(&mut native),
            (taken + 30., 800.),
            "fitted: {is_fitted}: held, it ends at the room's foot"
        );
        native.simulate_mouse_move(handle, Some(MouseButton::Left), Default::default());
        native.update(crate::render::draw_frame);
        assert_eq!(edges(&mut native).0, taken, "fitted: {is_fitted}");
        native.simulate_mouse_move(lower, Some(MouseButton::Left), Default::default());
        native.update(crate::render::draw_frame);

        native.simulate_mouse_up(lower, MouseButton::Left, Default::default());
        native.update(crate::render::draw_frame);
        assert_eq!(
            edges(&mut native).0,
            taken + 30.,
            "fitted: {is_fitted}: let go before the view answered, it jumped"
        );
        tell(800., &mut native);
        assert_eq!(edges(&mut native).0, taken + 30., "fitted: {is_fitted}");
        // It settles at its detent in the room there is now.
        rests(&mut native);
        let settled = match is_fitted {
            true => 800. - (500. - taken),
            false => 400.,
        };
        assert_eq!(edges(&mut native).0, settled, "fitted: {is_fitted}");
    }
    crate::contract::testing::touch_first_for_test(false);
}

#[gpui_kit::test]
fn under_touch_a_release_settles_at_its_detent(cx: &mut gpui_kit::TestAppContext) {
    crate::contract::testing::touch_first_for_test(true);
    let (tree, mut native, _events, _subscription) = open(cx, 390., 844.);
    native
        .executor()
        .advance_clock(crate::motion::idiom().sheet.duration);
    native.update(crate::render::draw_frame);
    let top = |native: &mut gpui_kit::VisualTestContext| {
        native.update(|window, _| {
            f32::from(window.find(crate::render::view_id("rows")).bounds().top())
        })
    };
    let half = top(&mut native);
    drag(&mut native, 195., 432., 150.);
    assert_eq!(rest(&tree, &native), Some(1));
    let let_go = top(&mut native);
    native
        .executor()
        .advance_clock(crate::motion::idiom().sheet.duration);
    native.update(crate::render::draw_frame);
    let settled = top(&mut native);
    crate::contract::testing::touch_first_for_test(false);
    assert!(
        settled < let_go && let_go < half,
        "{half} {let_go} {settled}"
    );
    show(&tree, &mut native, true);
    assert_eq!(top(&mut native), settled, "it settled off its detent");
}

#[gpui_kit::test]
fn under_touch_a_sheet_turns_back_from_where_it_is(cx: &mut gpui_kit::TestAppContext) {
    crate::contract::testing::touch_first_for_test(true);
    let (tree, mut native, _events, _subscription) = open(cx, 390., 844.);
    let rows = |native: &mut gpui_kit::VisualTestContext| {
        native.update(|window, cx| {
            crate::render::draw_frame(window, cx);
            f32::from(window.find(crate::render::view_id("rows")).bounds().top())
        })
    };
    let bottom = rows(&mut native);
    native
        .executor()
        .advance_clock(crate::motion::idiom().sheet.duration / 8);
    let coming = rows(&mut native);
    assert!(coming < bottom, "it did not start up: {bottom} -> {coming}");

    show(&tree, &mut native, false);
    let going = rows(&mut native);
    assert!(
        (going - coming).abs() < 1.,
        "it jumped as it went: {coming} -> {going}"
    );
    native
        .executor()
        .advance_clock(crate::motion::idiom().sheet.duration / 8);
    let lower = rows(&mut native);
    assert!(lower > going, "it did not go down: {going} -> {lower}");

    show(&tree, &mut native, true);
    let again = rows(&mut native);
    crate::contract::testing::touch_first_for_test(false);
    assert!(
        (again - lower).abs() < 1.,
        "opened again from elsewhere: {lower} -> {again}"
    );
}

fn holding(id: &str, detents: &[f32], tall: f32) -> wire::Node {
    let rows = sized(
        &format!("{id}-rows"),
        button(&format!("{id}-press"), "Press"),
        Some(fill()),
        Some(fixed(tall)),
    );
    let sheet = wire::Node::Sheet {
        id: named_id(id),
        label: Some(id.into()),
        style: crate::render::plain_style(),
        detents: detents.to_vec(),
        on_dismiss: Some(DISMISS),
        docks_below: None,
        child: Box::new(rows),
    };
    let base = container("base", [button("open", "Open")]);
    let page = container("page", [base, sheet]);
    sized("root", page, Some(fill()), Some(fill()))
}

#[gpui_kit::test]
fn under_touch_a_sheet_that_takes_anothers_place_goes_on_from_it_under_one_scrim(
    cx: &mut gpui_kit::TestAppContext,
) {
    crate::contract::testing::touch_first_for_test(true);
    cx.update(gpui_kit::init);
    let half: &[f32] = &[0.5];
    for (case, was, now) in [
        ("both at half the screen", (half, 200.), (half, 300.)),
        (
            "each as tall as what it holds",
            (&[][..], 200.),
            (&[][..], 400.),
        ),
    ] {
        let window = cx.open_window(size(px(390.), px(844.)), |_, _| {
            ViewTree::new(holding("menu", was.0, was.1))
        });
        let tree = window.root(cx).unwrap();
        let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
        let next = |after: std::time::Duration, native: &mut gpui_kit::VisualTestContext| {
            native.executor().advance_clock(after);
            native.update(|window, cx| {
                window.simulate_next_frame(cx);
            });
            native.run_until_parked();
            native.update(crate::render::draw_frame);
        };
        let stands_at = |rows: &str, window: &gpui_kit::Window| {
            let rows = window.try_find(crate::render::view_id(rows))?;
            Some(f32::from(rows.bounds().top()))
        };
        let top = |rows: &str, native: &mut gpui_kit::VisualTestContext| {
            native.update(|window, _| stands_at(rows, window))
        };
        let comes = crate::motion::idiom().sheet.duration;
        native.update(crate::render::draw_frame);
        next(std::time::Duration::ZERO, &mut native);
        next(comes, &mut native);
        let stood = top("menu-rows", &mut native).expect("the menu is up");

        let at_once = native.update(|window, cx| {
            tree.update(cx, |tree, cx| {
                tree.replace(holding("panel", now.0, now.1), &[], cx)
            });
            crate::render::draw_frame(window, cx);
            let up = ["menu-rows", "panel-rows"].map(|rows| stands_at(rows, window));
            up.into_iter().flatten().fold(f32::MAX, f32::min)
        });
        assert!(
            (at_once - stood).abs() < 1.,
            "{case}: nothing was up in the first drawing: {stood} -> {at_once}"
        );
        native.update(crate::render::draw_frame);
        for drawing in 0..3 {
            let up = ["menu-rows", "panel-rows"].map(|rows| top(rows, &mut native));
            let up = up.into_iter().flatten().fold(f32::MAX, f32::min);
            assert!(
                (up - stood).abs() < 1.,
                "{case}, {drawing}: {stood} -> {up}"
            );
            next(std::time::Duration::ZERO, &mut native);
        }
        assert_eq!(top("menu-rows", &mut native), None, "{case}: both are up");
        let shade = tree.read_with(&native, |tree, _| {
            tree.sheets.values().next().and_then(|state| state.shade())
        });
        assert_eq!(shade, Some(1.), "{case}: the page behind flashed");
        next(comes, &mut native);
        let rests = top("panel-rows", &mut native).expect("the panel is up");
        assert!(rests <= stood, "{case}: {stood} -> {rests}");
    }
    crate::contract::testing::touch_first_for_test(false);
}

mod touch;
