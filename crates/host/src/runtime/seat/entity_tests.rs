//! The seat, turned off the draw path, under a bare root that draws it as
//! `layers::PaneView` does: its tree, cached, or its standin, and neither while the pane is hidden.
mod list_redraw;

mod at_rest;

mod ending;

mod going_on;

mod keyboard;

mod keys_in_order;

mod meanwhile;

mod stopped;

use super::tests::wait_for_seat;
use super::*;
use crate::locale::Tongue;
use gpui_kit::{
    Entity, IntoElement, ParentElement as _, Render, Styled as _, Subscription, TestAppContext,
    VisualTestContext, div, px, rgb, size,
};
use std::time::Duration;

/// A pane instance of this test's own, as `ui::layout::Pane::new` hands the
/// shell one: unique for the process.
fn instance() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// Counts `entity`'s notifies while the subscription lives.
fn notifies<T: 'static>(
    entity: &Entity<T>,
    cx: &mut TestAppContext,
) -> (std::rc::Rc<std::cell::Cell<usize>>, gpui_kit::Subscription) {
    let seen = std::rc::Rc::new(std::cell::Cell::new(0));
    let count = seen.clone();
    let observing = cx.update(|cx| cx.observe(entity, move |_, _| count.set(count.get() + 1)));
    (seen, observing)
}

struct Root {
    seat: Entity<Seat>,
    /// The desk's selection layer, whose sweep of a cached frame's
    /// paragraphs refreshed the window on every frame before #347.
    selection_layer: bool,
    /// `(ticks, frame_rev)` of the seated view at each draw that shows its
    /// tree: which of the view's frames the window drew, read off the log.
    drawn: Vec<(u64, u64)>,
    _watch: [Subscription; 2],
}

impl Root {
    fn drew(&mut self, cx: &gpui_kit::App) {
        let seat = self.seat.read(cx);
        if !seat.placed().hidden && seat.standin().is_none() && seat.tree().is_some() {
            let mounted =
                seat.network().seats.lock().unwrap()[&(seat.program(), seat.instance())].clone();
            if let Slot::Ready(view) = &mounted.lock().unwrap().slot {
                self.drawn.push((view.ticks, view.frame_rev));
            }
        }
    }
}

impl Render for Root {
    fn render(
        &mut self,
        _: &mut gpui_kit::Window,
        cx: &mut gpui_kit::Context<Self>,
    ) -> impl IntoElement {
        use gpui_kit::prelude::FluentBuilder as _;
        let seat = self.seat.read(cx);
        let shown = match seat.placed().hidden {
            true => (None, None),
            false => (seat.standin(), seat.tree()),
        };
        let body = match shown {
            (Some(standin), _) => standin.element(self.seat.clone(), cx),
            // the cached path, no a11y reader
            (None, Some(tree)) => gpui_kit::AnyView::from(tree)
                .cached(gpui_kit::StyleRefinement::default().size_full())
                .into_any_element(),
            (None, None) => div().size_full().into_any_element(),
        };
        div()
            .size_full()
            .when(self.selection_layer, |root| {
                root.child(gpui_kit::base::TextSelectionLayer)
            })
            .child(body)
    }
}

/// A window whose root draws one seat of `program`, placed in it (so its
/// first turn is deferred, and has run once this returns).
fn open(
    network: &std::sync::Arc<crate::runtime::Network>,
    cx: &mut TestAppContext,
    program: &'static str,
    selection_layer: bool,
) -> (Entity<Seat>, Entity<Root>, VisualTestContext) {
    cx.update(gpui_kit::init);
    another(network, cx, program, selection_layer)
}

/// [`open`] in an app already set up: one more window, one more seat.
fn another(
    network: &std::sync::Arc<crate::runtime::Network>,
    cx: &mut TestAppContext,
    program: &'static str,
    selection_layer: bool,
) -> (Entity<Seat>, Entity<Root>, VisualTestContext) {
    in_a_window(network, cx, program, selection_layer, true)
}

/// [`another`], whose window is the one in front or, from its start on, is not.
fn in_a_window(
    network: &std::sync::Arc<crate::runtime::Network>,
    cx: &mut TestAppContext,
    program: &'static str,
    selection_layer: bool,
    is_in_front: bool,
) -> (Entity<Seat>, Entity<Root>, VisualTestContext) {
    let window = cx.open_window(size(px(400.), px(300.)), |window, cx| {
        let seat = cx.new(|cx| Seat::on(network.clone(), program, instance(), cx));
        seat.update(cx, |seat, cx| {
            seat.place(window.window_handle(), Some((400., 300.)), is_in_front, cx)
        });
        Root {
            seat: seat.clone(),
            selection_layer,
            drawn: Vec::new(),
            _watch: [
                cx.observe(&seat, |_, _, cx| cx.notify()),
                cx.observe_window_draws(window, |root: &mut Root, _, cx| root.drew(cx)),
            ],
        }
    });
    let root = window.root(cx).unwrap();
    let seat = root.read_with(cx, |root, _| root.seat.clone());
    let native = VisualTestContext::from_window(window.into(), cx);
    native.run_until_parked();
    (seat, root, native)
}

/// The seat's registry entry.
fn mounted_of(seat: &Entity<Seat>, cx: &TestAppContext) -> Arc<Mutex<Mounted>> {
    let (network, key) = seat.read_with(cx, |seat, _| {
        (seat.network(), (seat.program(), seat.instance()))
    });
    network.seats.lock().unwrap()[&key].clone()
}

fn ticks_of(seat: &Entity<Seat>, cx: &TestAppContext) -> u64 {
    match &mounted_of(seat, cx).lock().unwrap().slot {
        Slot::Ready(view) => view.ticks,
        _ => panic!("not seated"),
    }
}

fn turns_of(seat: &Entity<Seat>, cx: &TestAppContext) -> u64 {
    seat.read_with(cx, |seat, _| seat.turns)
}

fn renders_of(program: &str) -> u64 {
    crate::perf::snapshot(false)["views"][program]["renders"]
        .as_u64()
        .unwrap_or(0)
}

#[gpui_kit::test]
fn same_program_instances_receive_independent_props(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    // each in a pane with a body: a seat is not ticked before it has one
    let (first, _, _first) = open(&network, cx, "independent-props-test", false);
    let (second, _, _second) = another(&network, cx, "independent-props-test", false);
    // after both: it readies every seat the program has
    crate::runtime::seat_for_test(&network, "independent-props-test", 320);
    for (seat, network) in [(&first, "channel-one"), (&second, "channel-two")] {
        seat.update(cx, |seat, cx| {
            seat.set_props(on_network(network), cx);
            seat.turn(cx);
        });
    }
    cx.run_until_parked();
    // what the view is handed: `Mounted.props`, the slot `redraw` reads
    let props = |seat: &Entity<Seat>, cx: &TestAppContext| {
        mounted_of(seat, cx).lock().unwrap().props.clone()
    };
    assert_eq!(props(&first, cx), Some(on_network("channel-one")));
    assert_eq!(props(&second, cx), Some(on_network("channel-two")));
    cx.update(|cx| {
        let (first, second) = (first.read(cx), second.read(cx));
        assert_ne!(first.instance(), second.instance());
        let registry = network.seats.lock().unwrap();
        assert!(!Arc::ptr_eq(
            &registry[&(first.program(), first.instance())],
            &registry[&(second.program(), second.instance())]
        ));
    });
    first.update(cx, |seat, cx| {
        seat.set_props(on_network("channel-three"), cx);
        seat.turn(cx);
    });
    cx.run_until_parked();
    assert_eq!(props(&first, cx), Some(on_network("channel-three")));
    assert_eq!(props(&second, cx), Some(on_network("channel-two")));
}

/// The root a view is drawn in is laid out from the view's own minimum.
#[gpui_kit::test]
fn a_view_is_laid_out_from_its_own_minimum(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    crate::runtime::seat_for_test(&network, "laid-out-from", 560);
    let (seat, _, _native) = open(&network, cx, "laid-out-from", false);
    assert_eq!(seat.read_with(cx, |seat, cx| seat.min_width(cx)), 560.);
}

/// A float's window is narrower than its view's own minimum, and is drawn before the view has
/// taken a turn in it.
#[gpui_kit::test]
fn a_view_that_floats_is_laid_out_from_the_float_before_its_next_turn(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    crate::runtime::seat_for_test(&network, "floats-narrow", 560);
    let (seat, _, _native) = open(&network, cx, "floats-narrow", false);
    seat.update(cx, |seat, cx| {
        let on_the_desk = seat.placed();
        let floating = Placed {
            float_min: Some(240.),
            ..on_the_desk
        };
        seat.set_placed(floating, cx);
        assert_eq!(seat.min_width(cx), 240.);
        seat.set_placed(on_the_desk, cx);
        assert_eq!(seat.min_width(cx), 560.);
    });
}

/// The idle rule of docs/perf/view-draw.md, on the counters `GET /perf` serves: a
/// seated view at rest is drawn by the window every frame, but its tree
/// renders again only for a tick that changed it, so `renders ≤ ticks + 2`.
/// The view draws #347's tree — a paragraph in id-less boxes in a named
/// one — under the selection layer whose sweep of a cached frame's
/// paragraphs refreshed the window on every frame before #347: renders far
/// above ticks is that loop, or any other that keeps a cached tree dirty.
/// On the cached path, no a11y reader.
#[gpui_kit::test]
fn an_idle_view_renders_no_more_than_it_ticks(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "idle-renders-test";
    let bare = |children: Vec<wire::Node>| {
        wire::Node::Container(view_wire::ContainerNode {
            id: None,
            style: crate::render::test_style(div().p_2().style().clone()),
            interactivity: Default::default(),
            children,
        })
    };
    let paragraph = wire::Node::RichText {
        id: Some(wire::ElementIdWire::Name("line".into())),
        style: crate::render::test_style(div().h(px(20.)).style().clone()),
        text: "a line".into(),
        runs: wire::RichTextRuns::Highlights(Vec::new()),
        font_family_overrides: Vec::new(),
        clickable_ranges: Vec::new(),
        on_click: None,
        on_hover: None,
        tooltip: None,
        code_line: None,
        language: None,
        marks: Default::default(),
        drawn_ranges: Default::default(),
        children: Vec::new(),
        aux_ranges: Default::default(),
    };
    let card = wire::Node::Container(view_wire::ContainerNode {
        id: Some(wire::ElementIdWire::Name("card".into())),
        style: crate::render::test_style(div().w(px(200.)).h(px(100.)).style().clone()),
        interactivity: Default::default(),
        children: vec![bare(vec![bare(vec![paragraph])])],
    });
    let _on = crate::perf::on_for_test();
    crate::runtime::seat_drawing_for_test(&network, PROGRAM, 320, card);
    let (_, root, mut native) = open(&network, cx, PROGRAM, true);
    // the desk redraws its panes on every frame it draws
    for _ in 0..8 {
        native.update(|window, cx| {
            root.update(cx, |_, cx| cx.notify());
            window.draw(cx).clear(cx);
        });
        native.run_until_parked();
    }
    let counted = &crate::perf::snapshot(false)["views"][PROGRAM];
    let (ticks, renders) = (counted["ticks"].as_u64(), counted["renders"].as_u64());
    let (Some(ticks), Some(renders)) = (ticks, renders) else {
        panic!("the seat counts its ticks and its tree's renders: {counted}");
    };
    assert!(
        renders <= ticks + 2,
        "{renders} renders over {ticks} ticks: the tree is redrawn without a tick"
    );
}

/// A view with a field at rest never renders, whether the field has the keys
/// or not: the caret's blink is the window's to play
/// (`a_caret_blinks_and_its_view_renders_nothing`), and it stands only while
/// the field is focused.
#[gpui_kit::test]
fn a_one_line_field_renders_nothing_at_rest_focused_or_not(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "blink-renders-test";
    let field = wire::Node::Field {
        options: Box::new(wire::InputOptions {
            label: "Filter members".into(),
            ..Default::default()
        }),
        id: wire::ElementIdWire::Name("filter".into()),
        multiline: false,
        cursor: wire::TextRange::caret("a value the mount sets".len()),
        generation: 1,
        revision: 0,
        tokens: Default::default(),
        claims: Default::default(),
        marks: Default::default(),
        edge_claims: Default::default(),
        conceal: Default::default(),
        placeholder: "Filter by name".into(),
        value: "a value the mount sets".into(),
        on_change: Some(1),
        on_key: None,
        on_submit: None,
        secure: false,
        style: crate::render::test_style(div().w(px(200.)).h(px(24.)).style().clone()),
        language: None,
        drawn_tokens: Default::default(),
        children: Vec::new(),
    };
    let card = wire::Node::Container(view_wire::ContainerNode {
        id: Some(wire::ElementIdWire::Name("card".into())),
        style: crate::render::test_style(div().w(px(240.)).h(px(100.)).style().clone()),
        interactivity: Default::default(),
        children: vec![field],
    });
    let _on = crate::perf::on_for_test();
    crate::runtime::seat_drawing_for_test(&network, PROGRAM, 320, card);
    let (seat, root, mut native) = open(&network, cx, PROGRAM, false);
    native.update(|_, cx| crate::theme::configure_native_theme(cx));
    let frame = |native: &mut VisualTestContext| {
        native.update(|window, cx| {
            root.update(cx, |_, cx| cx.notify());
            window.draw(cx).clear(cx);
        });
        native.run_until_parked();
    };
    // two seconds at rest, drawn every 100 ms as the desk draws its panes
    let idle = |native: &mut VisualTestContext| {
        let before = renders_of(PROGRAM);
        for _ in 0..20 {
            native.executor().advance_clock(Duration::from_millis(100));
            frame(native);
        }
        renders_of(PROGRAM) - before
    };
    for _ in 0..4 {
        frame(&mut native);
    }
    // the caret only shows in an active window
    native.update(|window, _| window.activate_window());
    frame(&mut native);
    assert!(native.update(|window, _| window.is_window_active()));
    let unfocused = idle(&mut native);

    native.update(|window, cx| window.focus_next(cx));
    frame(&mut native);
    let input = native.update(|_, cx| {
        let tree = seat.read(cx).tree().expect("mounted");
        tree.read(cx).first_input_for_test().expect("a field")
    });
    assert!(native.update(|window, cx| {
        gpui_kit::Focusable::focus_handle(input.read(cx), cx).is_focused(window)
    }));
    let focused = idle(&mut native);

    native.update(|window, cx| window.blur(cx));
    frame(&mut native);
    let blurred = idle(&mut native);

    assert_eq!(
        (unfocused, focused, blurred),
        (0, 0, 0),
        "a field at rest rendered its view"
    );
}

/// A view out of budget (`frame.busy`) is turned again after the next frame,
/// never back to back, and not a third time without a wake.
#[gpui_kit::test]
fn a_busy_frame_turns_once_per_frame(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "busy-frame-test";
    crate::runtime::seat_busy_for_test(&network, PROGRAM, 320, 2);
    let (seat, _, mut native) = open(&network, cx, PROGRAM, false);
    assert_eq!(ticks_of(&seat, cx), 1);
    cx.run_until_parked();
    assert_eq!(
        ticks_of(&seat, cx),
        1,
        "a busy view is not turned back to back"
    );
    next_frame(&mut native);
    assert_eq!(ticks_of(&seat, cx), 2, "one more turn, a frame later");
    cx.run_until_parked();
    assert_eq!(ticks_of(&seat, cx), 2, "and not a third without a wake");
    next_frame(&mut native);
    assert_eq!(ticks_of(&seat, cx), 3, "the second busy frame's turn");
    next_frame(&mut native);
    assert_eq!(ticks_of(&seat, cx), 3, "a quiet frame arms nothing");
}

/// A busy view no window draws has no frame to leave room for: its next
/// turn follows at once, until it has nothing left.
#[gpui_kit::test]
fn a_busy_view_out_of_sight_finishes_without_a_frame(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "busy-hidden-test";
    crate::runtime::seat_busy_for_test(&network, PROGRAM, 320, 2);
    let (seat, _, mut native) = open(&network, cx, PROGRAM, false);
    assert_eq!(ticks_of(&seat, &native), 1);
    hidden(&seat, true, &mut native);
    assert_eq!(ticks_of(&seat, &native), 3, "every turn it asked for");
}

/// What the person did is kept to revive a view from once it ticked on it;
/// an answer that lands on its own is not: the view asks for it again.
#[gpui_kit::test]
fn a_view_is_kept_after_the_persons_act_and_not_after_an_answer(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    use super::first_frame_tests::frames_wat;
    const PROGRAM: &str = "keep-act";
    crate::contract::testing::revives_for_test(true);
    let runner = DeferredRunner::default();
    let pump = runner.pump.clone();
    let runner: Arc<dyn ViewRunner> = Arc::new(runner);
    let code = crate::runtime::view::prepared_on_for_test(&runner, frames_wat(&five_trees()));
    crate::runtime::seat_code_on_for_test(&runner, &network, PROGRAM, 320, code);
    let (seat, _, mut native) = open(&network, cx, PROGRAM, false);
    draw_now(&mut native);
    subscribe_props(&seat, &native);
    pump.hold();
    nudge(&seat, on_network("a"), &mut native);
    assert_eq!(pump.held_kinds(), ["Frame"]);
    assert!(pump.release_next());
    native.run_until_parked();
    assert_eq!(pump.held(), 0, "an answer alone was kept");
    draw_now(&mut native);
    presses(&seat, &mut native);
    lands_and_is_kept(&pump, &mut native, "a press");
    crate::contract::testing::revives_for_test(false);
    pump.at_once();
    pump.release_all();
    native.run_until_parked();
}

/// A pane that hears a Back, a scroll anywhere, and a drag of the handle in its corner.
fn heard_by_hand() -> wire::Frame {
    let handle = wire::Node::ResizeHandle {
        id: wire::ElementIdWire::Name("handle".into()),
        style: crate::render::test_style(div().style().clone()),
        interactivity: Default::default(),
        on_press: None,
        on_release: None,
        on_drag: Some(5),
        cursor: None,
        content: Box::new(wire::Node::Container(view_wire::ContainerNode {
            id: None,
            style: crate::render::test_style(div().w(px(100.)).h(px(100.)).style().clone()),
            interactivity: Default::default(),
            children: Vec::new(),
        })),
        hold: None,
    };
    wire::Frame {
        root: Some(wire::Node::Container(view_wire::ContainerNode {
            id: Some(wire::ElementIdWire::Name("pane".into())),
            style: crate::render::test_style(div().size_full().style().clone()),
            interactivity: Some(Box::new(wire::Interactivity {
                on_back: Some(3),
                on_scroll_wheel: Some(4),
                ..Default::default()
            })),
            children: vec![handle],
        })),
        ..Default::default()
    }
}

fn kept_by_hand(
    network: &std::sync::Arc<crate::runtime::Network>,
    cx: &mut TestAppContext,
    program: &'static str,
) -> (Entity<Seat>, VisualTestContext, Pump) {
    kept_after_an_act(network, cx, program, heard_by_hand())
}

fn kept_after_an_act(
    network: &std::sync::Arc<crate::runtime::Network>,
    cx: &mut TestAppContext,
    program: &'static str,
    frame: wire::Frame,
) -> (Entity<Seat>, VisualTestContext, Pump) {
    use super::first_frame_tests::frames_wat;
    crate::contract::testing::revives_for_test(true);
    let runner = DeferredRunner::default();
    let pump = runner.pump.clone();
    let runner: Arc<dyn ViewRunner> = Arc::new(runner);
    let wat = frames_wat(&[frame]);
    let code = crate::runtime::view::prepared_on_for_test(&runner, wat);
    crate::runtime::seat_code_on_for_test(&runner, network, program, 320, code);
    let (seat, _, mut native) = open(network, cx, program, false);
    draw_now(&mut native);
    pump.hold();
    (seat, native, pump)
}

/// A drag and a Back are kept as a press is, and one that comes while a snapshot is being
/// taken is not in it: the next one holds it.
#[gpui_kit::test]
fn a_drag_and_a_back_under_a_held_snapshot_are_kept_by_the_next(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    let (seat, mut native, pump) = kept_by_hand(&network, cx, "keep-by-hand");
    let left = gpui_kit::MouseButton::Left;
    let at = |x: f32| gpui_kit::point(px(x), px(50.));
    native.simulate_mouse_down(at(20.), left, Default::default());
    native.simulate_mouse_move(at(40.), Some(left), Default::default());
    lands_and_is_kept(&pump, &mut native, "a drag");
    native.simulate_mouse_move(at(60.), Some(left), Default::default());
    native.simulate_mouse_up(at(60.), left, Default::default());
    assert_eq!(pump.held_kinds(), ["Snapshot"], "a tick began under it");
    assert!(pump.release_next());
    native.run_until_parked();
    lands_and_is_kept(&pump, &mut native, "the drag's end");
    let back = native.update(|_, cx| seat.update(cx, |seat, cx| seat.back(cx)));
    assert_eq!(back, Back::Heard);
    native.run_until_parked();
    assert_eq!(pump.held_kinds(), ["Snapshot"], "a tick began under it");
    assert!(pump.release_next());
    native.run_until_parked();
    lands_and_is_kept(&pump, &mut native, "a Back");
    assert!(pump.release_next());
    native.run_until_parked();
    assert_eq!(pump.held(), 0, "nothing was done since, and one was asked");
    crate::contract::testing::revives_for_test(false);
}

/// The seat waits on a snapshot it asked for, so a scroll asks none at each step: one, when the
/// finger lets go.
#[gpui_kit::test]
fn a_scroll_is_kept_when_the_finger_lets_go(cx: &mut TestAppContext) {
    use gpui_kit::{InputEvent as _, TouchPhase};
    let network = crate::runtime::Network::new();
    let (_seat, mut native, pump) = kept_by_hand(&network, cx, "keep-scroll");
    let scrolled = |touch_phase, native: &mut VisualTestContext| {
        let event = gpui_kit::ScrollEvent {
            position: gpui_kit::point(px(200.), px(200.)),
            delta: gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(-5.))),
            touch_phase,
            ..Default::default()
        };
        native.update(|window, cx| {
            let _ = window.dispatch_event(event.to_platform_input(), cx);
        });
        native.run_until_parked();
    };
    for phase in [TouchPhase::Started, TouchPhase::Moved] {
        scrolled(phase, &mut native);
        assert_eq!(pump.held_kinds(), ["Frame"]);
        assert!(pump.release_next());
        draw_now(&mut native);
        assert_eq!(pump.held(), 0, "a snapshot was asked mid-scroll");
    }
    scrolled(TouchPhase::Ended, &mut native);
    lands_and_is_kept(&pump, &mut native, "a scroll");
    crate::contract::testing::revives_for_test(false);
    pump.at_once();
    pump.release_all();
    native.run_until_parked();
}

#[gpui_kit::test]
fn a_seat_tells_its_frame_when_its_view_stops_filling_its_body(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "fills-moved-test";
    let notes = |fills: bool| {
        let style = match fills {
            true => gpui_kit::StyleRefinement::default().size_full(),
            false => gpui_kit::StyleRefinement::default().w_full(),
        };
        let root = wire::Node::Container(view_wire::ContainerNode {
            id: Some(wire::ElementIdWire::Integer(u64::from(fills))),
            style: crate::render::test_style(style),
            interactivity: Default::default(),
            children: vec![],
        });
        wire::Frame {
            root: Some(root),
            ..Default::default()
        }
    };
    let (seat, _, mut native, _pump) =
        deferred(&network, cx, PROGRAM, &[notes(true), notes(false)]);
    draw_now(&mut native);
    assert!(
        seat.read_with(&native, |seat, _| seat.fills_its_body()),
        "the view's first frame fills its body"
    );
    subscribe_props(&seat, &native);
    let (told, _observing) = notifies(&seat, cx);
    let (rev, ticks) = (frame_rev_of(&seat, &native), ticks_of(&seat, &native));
    nudge(&seat, on_network("one"), &mut native);
    draw_now(&mut native);
    assert!(
        frame_rev_of(&seat, &native) > rev && ticks_of(&seat, &native) > ticks,
        "the second frame landed"
    );
    assert!(
        !seat.read_with(&native, |seat, _| seat.fills_its_body()),
        "its second draws to its content, inside the seat's own root"
    );
    assert!(told.get() > 0, "and the seat tells whoever frames it");
}

/// A view that asks first what the app answers follows `spotlight.ask` a turn after it opened, its
/// tree as it was. Until then the shell has another view lay asking out, so it is told.
#[gpui_kit::test]
fn a_seat_tells_its_frame_when_its_view_begins_to_lay_ask_out(cx: &mut TestAppContext) {
    use wire::methods::{Capability, Method as _, WatchSpotlightAsk};
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "lays-ask-out-later-test";
    let unchanged = || wire::Frame {
        unchanged: true,
        ..Default::default()
    };
    let follows = wire::Frame {
        requests: vec![wire::Request {
            id: 7,
            kind: WatchSpotlightAsk::KIND.into(),
            payload: WatchSpotlightAsk::encode_request(&()),
        }],
        ..unchanged()
    };
    let frames = [keyed("rows"), unchanged(), follows, unchanged()];
    let (seat, _, mut native, _pump) = deferred(&network, cx, PROGRAM, &frames);
    draw_now(&mut native);
    subscribe_props(&seat, &native);
    {
        let mounted = mounted_of(&seat, &native);
        let mut locked = mounted.lock().unwrap();
        let Slot::Ready(view) = &mut locked.slot else {
            panic!("seated")
        };
        let declared = [Capability::Host, Capability::Spotlight];
        view.listing.capabilities.extend(declared);
    }
    let lays_ask_out =
        |native: &VisualTestContext| seat.read_with(native, |seat, _| seat.lays_ask_out());
    let (told, _observing) = notifies(&seat, cx);
    nudge(&seat, on_network("one"), &mut native);
    let for_a_quiet_turn = told.take();
    assert!(!lays_ask_out(&native));
    nudge(&seat, on_network("two"), &mut native);
    assert!(lays_ask_out(&native));
    assert!(told.get() > for_a_quiet_turn, "nobody heard of it");
}

/// Props land as a turn only when they moved.
#[gpui_kit::test]
fn a_seat_turns_when_its_props_move_and_not_otherwise(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    cx.update(gpui_kit::init);
    let seat = cx.new(|cx| Seat::on(network.clone(), "props-turn-test", instance(), cx));
    seat.update(cx, |seat, cx| seat.set_props(on_network("one"), cx));
    cx.run_until_parked();
    assert_eq!(turns_of(&seat, cx), 1);
    seat.update(cx, |seat, cx| seat.set_props(on_network("one"), cx));
    cx.run_until_parked();
    assert_eq!(turns_of(&seat, cx), 1, "the same props turn nothing");
    seat.update(cx, |seat, cx| seat.set_props(on_network("two"), cx));
    cx.run_until_parked();
    assert_eq!(turns_of(&seat, cx), 2);
}

/// A load that lands wakes the seat once: the standin goes, the tree is
/// drawn on the next frame, and no frame was asked for per frame while the
/// load was on its way (the old `request_animation_frame` loop).
#[gpui_kit::test]
fn a_load_landing_replaces_the_standin_without_a_frame_loop(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "load-landing-test";
    let _on = crate::perf::on_for_test();
    let (seat, _, mut native) = open(&network, cx, PROGRAM, false);
    let draw = |native: &mut VisualTestContext| {
        native.update(|window, cx| {
            window.draw(cx).clear(cx);
        });
        native.run_until_parked();
    };
    draw(&mut native);
    assert!(
        seat.read_with(&native, |seat, _| seat.standin().is_some_and(|s| s.loads())),
        "a seat with nothing in it shows the load"
    );
    assert_eq!(
        native.update(|window, cx| window.simulate_next_frame(cx)),
        0,
        "a loading seat asks for no frame"
    );
    assert_eq!(renders_of(PROGRAM), 0);
    crate::runtime::seat_for_test(&network, PROGRAM, 320);
    native.run_until_parked();
    assert!(
        seat.read_with(&native, |seat, _| seat.standin().is_none()
            && seat.tree().is_some()),
        "the landing woke the seat: the standin is gone and the tree is up"
    );
    assert_eq!(
        native.update(|window, cx| window.simulate_next_frame(cx)),
        0
    );
    draw(&mut native);
    draw(&mut native);
    assert_eq!(
        renders_of(PROGRAM),
        1,
        "the tree rendered once and is cached"
    );
}

/// A load that lands wakes the seat: `Load::land`'s install signals
/// `Mounted.wake`, which is what replaces the per-frame redraw loop in the
/// running app. No gpui task is involved: the loader's signal is read off
/// the watch directly.
#[test]
fn a_load_that_lands_wakes_the_seat() {
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "install-wake-test";
    let mounted = Mounted::seat();
    let mut woke = mounted.lock().unwrap().wake.subscribe();
    let generation = mounted.lock().unwrap().start();
    let snapshot = network.connection.lock().unwrap().clone();
    queue(Load {
        program: PROGRAM,
        seat: mounted.clone(),
        generation,
        asked_of: snapshot,
        code: None,
    });
    futures::executor::block_on(woke.changed()).expect("the install signalled the seat's wake");
}

fn fills(window: &gpui_kit::Window) -> usize {
    let quads = window.painted_quads().into_iter();
    let fills = quads.filter_map(|quad| quad.background.as_solid());
    fills.filter(|fill| fill.a > 0.).count()
}

fn fills_after(millis: u64, native: &mut VisualTestContext) -> usize {
    native
        .executor()
        .advance_clock(Duration::from_millis(millis));
    native.update(crate::render::refresh_and_draw);
    native.update(|window, _| fills(window))
}

/// A load is seen once it is a wait, and its next stage goes on with it: a view that comes sooner
/// has nothing flash ahead of it.
#[gpui_kit::test]
fn a_load_is_seen_once_it_is_a_wait_and_no_stage_starts_it_again(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    let (seat, _, mut native) = open(&network, cx, "load-seen-test", false);
    let tall_enough_for_every_row = size(px(400.), px(800.));
    native.simulate_resize(tall_enough_for_every_row);
    assert_eq!(fills_after(0, &mut native), 0);
    assert_eq!(fills_after(150, &mut native), 0, "not a wait yet");
    let stage = Slot::Fetching {
        received: 12_000,
        total: None,
    };
    let mounted = mounted_of(&seat, &native);
    mounted.lock().unwrap().show(0, stage);
    native.run_until_parked();
    fills_after(60, &mut native);
    let bars = 2 * standin::ROWS;
    let rules = 1 + standin::ROWS;
    let seen = fills_after(100, &mut native);
    assert_eq!(
        seen,
        bars + rules,
        "the step's row, then the rows' names and captions, each over its rule"
    );
}

/// A page whose seat is to come.
struct Page(Arc<crate::runtime::Network>, Option<&'static str>);

impl Render for Page {
    fn render(
        &mut self,
        _: &mut gpui_kit::Window,
        cx: &mut gpui_kit::Context<Self>,
    ) -> impl IntoElement {
        let view = self.1.map(|program| (&*self.0, program));
        standin::Standin::before_its_seat(view, cx)
    }
}

#[gpui_kit::test]
fn a_page_draws_its_views_load_before_the_seat_is_there(cx: &mut TestAppContext) {
    use gpui_kit::test::TestWindowExt as _;
    const PROGRAM: &str = "before-its-seat-test";
    let network = crate::runtime::Network::new();
    let (_seat, _, mut seated) = open(&network, cx, PROGRAM, false);
    let tall_enough_for_every_row = size(px(400.), px(800.));
    let mut page = |program| {
        let page = Page(network.clone(), program);
        let window = cx.open_window(tall_enough_for_every_row, |_, _| page);
        VisualTestContext::from_window(window.into(), cx)
    };
    let (mut named, mut unnamed) = (page(Some(PROGRAM)), page(None));
    let drawn = |native: &mut VisualTestContext| {
        native.simulate_resize(tall_enough_for_every_row);
        fills_after(0, native);
        fills_after(400, native);
        let fills = fills_after(400, native);
        let said = native.update(|window, _| {
            let stage = window.try_find("view-loading-stage");
            stage.and_then(|stage| stage.label().map(str::to_owned))
        });
        (fills, said.expect("a load is told"))
    };
    let of_its_seat = drawn(&mut seated);
    assert_eq!(drawn(&mut named), of_its_seat);
    let before_it_is_known = (of_its_seat.0, "Opening the screen…".to_owned());
    assert_eq!(drawn(&mut unnamed), before_it_is_known);
    assert_eq!(of_its_seat, before_it_is_known);
    crate::runtime::seat_listed_for_test(&network, PROGRAM, "News", false);
    assert_eq!(drawn(&mut named).1, "Opening News");
}

#[gpui_kit::test]
fn a_part_whose_view_loads_goes_on_with_the_wait_of_its_screen(cx: &mut TestAppContext) {
    const PROGRAM: &str = "wait-goes-on-test";
    let network = crate::runtime::Network::new();
    let (seat, root, mut native) = open(&network, cx, PROGRAM, false);
    seat.update(&mut native, |seat, _| {
        let opens = |_: &str, _: &gpui_kit::App| Some((crate::runtime::intern("wait-part"), None));
        seat.set_opener(std::rc::Rc::new(opens));
    });
    fills_after(0, &mut native);
    fills_after(210, &mut native);
    assert!(fills_after(100, &mut native) > 0, "the load is a wait");

    let drawn = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let draws = drawn.clone();
    let _watch = native.update(|window, cx| {
        root.update(cx, |_, cx| {
            cx.observe_window_draws(window, move |_, window, _| {
                draws.borrow_mut().push(fills(window))
            })
        })
    });
    let part = wire::Node::Embed {
        shares_layer: false,
        id: wire::ElementIdWire::Name("part".into()),
        link: "test:wait-part".into(),
        style: crate::render::test_style(div().size_full().style().clone()),
        given: Vec::new(),
        on_ask: None,
        on_stopped: None,
        flows: false,
        retired_lend: false,
        fits: false,
        body: true,
    };
    let screen = wire::Node::Container(view_wire::ContainerNode {
        id: Some(wire::ElementIdWire::Name("screen".into())),
        style: crate::render::test_style(div().size_full().style().clone()),
        interactivity: Default::default(),
        children: vec![part],
    });
    crate::runtime::seat_drawing_for_test(&network, PROGRAM, 320, screen);
    native.run_until_parked();
    fills_after(0, &mut native);
    native.run_until_parked();
    fills_after(0, &mut native);
    let is_up = seat.read_with(&native, |seat, _| {
        seat.standin().is_none() && !seat.has_come()
    });
    assert!(is_up, "its view draws, and a part of it is still to come");
    let drawn = drawn.borrow();
    assert!(!drawn.is_empty());
    assert!(!drawn.contains(&0), "{drawn:?}");
}

/// A stage the loader shows and a Retry each turn the seat once: the
/// stage moves the standin, the retry re-asks and turns.
#[gpui_kit::test]
fn a_stage_change_and_a_retry_each_turn_the_seat_once(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "stage-retry-test";
    let (seat, _, mut native) = open(&network, cx, PROGRAM, false);
    let (notifies, _watch) = notifies(&seat, &mut native);
    let mounted = mounted_of(&seat, &native);
    let turns = turns_of(&seat, &native);
    let words = |native: &TestAppContext| {
        seat.read_with(native, |seat, _| seat.standin().map(|s| s.words.english()))
    };
    assert_eq!(words(&native).as_deref(), Some("Opening the screen…"));

    mounted.lock().unwrap().show(
        0,
        Slot::Fetching {
            received: 12_000,
            total: None,
        },
    );
    native.run_until_parked();
    assert_eq!(turns_of(&seat, &native), turns + 1);
    assert_eq!(notifies.get(), 1);
    assert_eq!(words(&native).as_deref(), Some("Downloading the screen…"));

    mounted.lock().unwrap().show(0, Slot::Listed);
    native.run_until_parked();
    assert_eq!(turns_of(&seat, &native), turns + 2);
    assert_eq!(notifies.get(), 2);
    assert_eq!(words(&native).as_deref(), Some("Opening the screen…"));

    mounted.lock().unwrap().show(0, Slot::Compiling);
    native.run_until_parked();
    assert_eq!(turns_of(&seat, &native), turns + 3);
    assert_eq!(notifies.get(), 2, "it opens still");

    // Retry: the load it starts fails at once (no node), so its signal and
    // the install's coalesce into the one turn the retry is
    let instance = seat.read_with(&native, |seat, _| seat.instance());
    retry(&network, PROGRAM, instance);
    wait_for_seat(&mounted, |seat| matches!(seat.slot, Slot::Failed(..)));
    native.run_until_parked();
    assert_eq!(
        turns_of(&seat, &native),
        turns + 4,
        "a retry turns the seat once"
    );
    assert!(
        matches!(mounted.lock().unwrap().slot, Slot::Failed(..)),
        "the retried load failed without a node"
    );
}

/// A view whose frame both mounts a `TextInput` and asks `Focus` on it: the
/// input has the keys with no "focus handle is not mounted" refusal. Then the
/// same with the turn entered from an `on_next_frame` callback, where the
/// window is borrowed: `wake` defers it to app level.
#[gpui_kit::test]
fn a_command_finds_the_field_its_own_frame_mounts(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "widget-commands-test";
    let field = wire::Node::Field {
        options: Box::new(wire::InputOptions {
            label: "Filter".into(),
            ..Default::default()
        }),
        id: wire::ElementIdWire::Name("filter".into()),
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
        style: crate::render::test_style(div().w(px(200.)).h(px(24.)).style().clone()),
        language: None,
        drawn_tokens: Default::default(),
        children: Vec::new(),
    };
    let focus_it = |instance| {
        let registry = network.seats.lock().unwrap();
        let Slot::Ready(view) = &mut registry[&(PROGRAM, instance)].lock().unwrap().slot else {
            panic!("seated");
        };
        view.widget_commands.push((
            7,
            wire::WidgetCommand::Focus {
                target: vec![wire::ElementIdWire::Name("filter".into())],
            },
        ));
    };
    crate::runtime::seat_drawing_for_test(&network, PROGRAM, 320, field);
    // queued before the first turn: that turn's frame mounts the input
    focus_it(0);
    // the turn and the frame's first callbacks in one App update, before
    // the harness's flush-time draw. The assertion is on the focus itself,
    // not the reply: a Focus answered `Ok` may still lose it silently.
    cx.update(gpui_kit::init);
    let window = cx.open_window(size(px(400.), px(300.)), |window, cx| {
        let seat = cx.new(|cx| Seat::on(network.clone(), PROGRAM, instance(), cx));
        Root {
            seat: seat.clone(),
            selection_layer: false,
            drawn: Vec::new(),
            _watch: [
                cx.observe(&seat, |_, _, cx| cx.notify()),
                cx.observe_window_draws(window, |root: &mut Root, _, cx| root.drew(cx)),
            ],
        }
    });
    let root = window.root(cx).unwrap();
    let seat = root.read_with(cx, |root, _| root.seat.clone());
    let handle: gpui_kit::AnyWindowHandle = window.into();
    cx.update(|cx| {
        seat.update(cx, |seat, cx| {
            // the pane in front, as the pane layer would say
            seat.set_keys_free(true, cx);
            seat.place(handle, Some((400., 300.)), true, cx);
            seat.turn(cx);
        });
        handle
            .update(cx, |_, window, cx| window.simulate_next_frame(cx))
            .unwrap();
    });
    let mut native = VisualTestContext::from_window(handle, cx);
    native.run_until_parked();
    let input_focused = |native: &mut VisualTestContext| {
        native.update(|window, cx| {
            let tree = seat.read(cx).tree().expect("mounted");
            let input = tree.read(cx).first_input_for_test().expect("a field");
            gpui_kit::Focusable::focus_handle(input.read(cx), cx).is_focused(window)
        })
    };
    // each frame's callbacks and its draw in their own updates
    let two_frames = |native: &mut VisualTestContext| {
        for _ in 0..2 {
            native.update(|window, cx| {
                window.simulate_next_frame(cx);
            });
            native.update(|window, cx| {
                window.draw(cx).clear(cx);
            });
            native.run_until_parked();
        }
    };
    two_frames(&mut native);
    assert!(
        input_focused(&mut native),
        "the Focus did not find the input its frame mounts"
    );

    native.update(|window, cx| window.blur(cx));
    assert!(!input_focused(&mut native));
    let instance = seat.read_with(&native, |seat, _| seat.instance());
    focus_it(instance);
    let woken = seat.clone();
    native.update(|window, _| {
        window.on_next_frame(move |_, cx| {
            woken.update(cx, |seat, cx| seat.wake(cx));
        });
    });
    // the wake's callback, then the deferred turn at app level
    native.update(|window, cx| {
        window.simulate_next_frame(cx);
    });
    native.run_until_parked();
    two_frames(&mut native);
    assert!(
        input_focused(&mut native),
        "a turn woken from a window callback still runs its commands"
    );
}

const SENT: &str = "On my way.";

fn message_box(generation: u64, value: &str) -> wire::Node {
    wire::Node::Field {
        options: Default::default(),
        id: wire::ElementIdWire::Name("message".into()),
        multiline: false,
        cursor: Default::default(),
        generation,
        revision: 0,
        tokens: Default::default(),
        claims: Default::default(),
        marks: Default::default(),
        edge_claims: Default::default(),
        conceal: Default::default(),
        placeholder: String::new(),
        value: value.into(),
        on_change: None,
        on_key: None,
        on_submit: None,
        secure: false,
        style: crate::render::test_style(div().w(px(200.)).h(px(24.)).style().clone()),
        language: None,
        drawn_tokens: Default::default(),
        children: Vec::new(),
    }
}

fn message_box_target() -> wire::WidgetTarget {
    vec![wire::ElementIdWire::Name("message".into())]
}

fn emptied(generation: u64, text: &str) -> wire::WidgetCommand {
    wire::WidgetCommand::Replace {
        target: message_box_target(),
        generation,
        revision: 0,
        range: (0..text.len()).into(),
        text: String::new(),
        token: None,
        cursor: wire::TextRange::caret(0),
    }
}

fn message_line(seat: &Seat, cx: &gpui_kit::App) -> Entity<gpui_kit::component::input::InputState> {
    let tree = seat.tree().expect("mounted");
    tree.read(cx).first_input_for_test().expect("a field")
}

fn message_box_says(seat: &Seat, cx: &gpui_kit::App) -> String {
    message_line(seat, cx).read(cx).value().to_string()
}

fn says_in_the_turn_that_asks(
    seat: &Entity<Seat>,
    native: &mut VisualTestContext,
    asked: Vec<wire::WidgetCommand>,
) -> String {
    let mounted = mounted_of(seat, native);
    {
        let mut locked = mounted.lock().unwrap();
        let Slot::Ready(view) = &mut locked.slot else {
            panic!("seated")
        };
        for (id, command) in (7..).zip(asked) {
            view.widget_commands.push((id, command));
        }
    }
    seat.update(native, |seat, cx| {
        seat.turn(cx);
        message_box_says(seat, cx)
    })
}

fn three_frames(native: &mut VisualTestContext) {
    for _ in 0..3 {
        native.update(|window, cx| window.simulate_next_frame(cx));
        draw_now(native);
    }
}

#[gpui_kit::test]
fn a_drawn_field_is_edited_with_the_tree_the_edit_came_with(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "field-edit-test";
    crate::runtime::seat_drawing_for_test(&network, PROGRAM, 320, message_box(1, SENT));
    let (seat, _, mut native) = open(&network, cx, PROGRAM, false);
    draw_now(&mut native);
    let before = seat.read_with(&native, message_box_says);
    assert_eq!(before, SENT);
    let says = says_in_the_turn_that_asks(&seat, &mut native, vec![emptied(1, SENT)]);
    assert_eq!(
        says, "",
        "the sent words stand below the message they became"
    );
}

#[gpui_kit::test]
fn an_edit_behind_a_command_the_draw_answers_waits_for_it(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "field-edit-order-test";
    crate::runtime::seat_drawing_for_test(&network, PROGRAM, 320, message_box(1, SENT));
    let (seat, _, mut native) = open(&network, cx, PROGRAM, false);
    draw_now(&mut native);
    let asked = vec![wire::WidgetCommand::FocusNext, emptied(1, SENT)];
    let says = says_in_the_turn_that_asks(&seat, &mut native, asked);
    assert_eq!(
        says, SENT,
        "the edit went before what was asked ahead of it"
    );
    three_frames(&mut native);
    let at_last = seat.read_with(&native, message_box_says);
    assert_eq!(at_last, "", "the edit behind it was never made");
}

#[gpui_kit::test]
fn an_edit_of_a_text_its_tree_brings_is_made_once_the_person_has_composed(cx: &mut TestAppContext) {
    use gpui_kit::EntityInputHandler as _;
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "field-edit-compose-test";
    const NEXT: &str = "See you there.";
    let shows = |generation, value| wire::Frame {
        root: Some(message_box(generation, value)),
        ..Default::default()
    };
    let code = crate::runtime::frames_code(&shows(1, SENT), 1, &shows(2, NEXT));
    crate::runtime::seat_code_for_test(&network, PROGRAM, 320, code);
    let (seat, _, mut native) = open(&network, cx, PROGRAM, false);
    draw_now(&mut native);
    let composes = |native: &mut VisualTestContext, committed: bool| {
        native.update(|window, cx| {
            let line = message_line(seat.read(cx), cx);
            line.update(cx, |line, cx| match committed {
                true => line.replace_text_in_range(None, "か", window, cx),
                false => {
                    line.set_selected_range(0..0, cx);
                    line.replace_and_mark_text_in_range(None, "k", None, window, cx);
                }
            });
        });
        native.run_until_parked();
    };
    composes(&mut native, false);
    seat.read_with(&native, |seat, _| {
        seat.with_view_for_test(|view| view.pending.push(wire::Event::Message(1)))
    });
    let asked = vec![emptied(2, NEXT)];
    let says = says_in_the_turn_that_asks(&seat, &mut native, asked);
    assert_eq!(says, format!("k{SENT}"));
    three_frames(&mut native);
    composes(&mut native, true);
    three_frames(&mut native);
    let at_last = seat.read_with(&native, message_box_says);
    assert_eq!(at_last, "", "the edit waits for a text that came before it");
}

/// A view moves the keys only while its keys are free (`Seat::keys_free`,
/// as `PaneLayer` says it: its pane in front, nothing open over the desk,
/// no hold), on the real command path, and is judged as the command RUNS:
/// a `Focus` or `FocusHandle` asked while the keys were free and run once
/// Spotlight or Approve opened over the desk takes nothing.
#[gpui_kit::test]
fn a_view_moves_the_keys_only_while_its_keys_are_free(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "focus-gate-test";
    let field = wire::Node::Field {
        options: Box::new(wire::InputOptions {
            label: "Filter".into(),
            ..Default::default()
        }),
        id: wire::ElementIdWire::Name("filter".into()),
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
        style: crate::render::test_style(div().w(px(200.)).h(px(24.)).style().clone()),
        language: None,
        drawn_tokens: Default::default(),
        children: Vec::new(),
    };
    let mut button = view_wire::ContainerNode {
        id: Some(wire::ElementIdWire::Name("button".into())),
        style: crate::render::test_style(div().w(px(200.)).h(px(24.)).style().clone()),
        interactivity: Default::default(),
        children: Vec::new(),
    };
    button.interactivity.get_or_insert_default().focus_handle = Some(9);
    let root = wire::Node::Container(view_wire::ContainerNode {
        id: Some(wire::ElementIdWire::Name("root".into())),
        style: crate::render::plain_style(),
        interactivity: Default::default(),
        children: vec![field, wire::Node::Container(button)],
    });
    crate::runtime::seat_drawing_for_test(&network, PROGRAM, 320, root);
    let (seat, _, mut native) = open(&network, cx, PROGRAM, false);
    let queue = |seat: &Entity<Seat>, native: &mut VisualTestContext, command| {
        let mounted = mounted_of(seat, native);
        let mut locked = mounted.lock().unwrap();
        let Slot::Ready(view) = &mut locked.slot else {
            panic!("seated")
        };
        view.widget_commands.push((7, command));
    };
    let run = |seat: &Entity<Seat>, native: &mut VisualTestContext| {
        let woken = seat.clone();
        native.update(|window, _| {
            window.on_next_frame(move |_, cx| {
                woken.update(cx, |seat, cx| seat.wake(cx));
            });
        });
        native.update(|window, cx| window.simulate_next_frame(cx));
        native.run_until_parked();
        for _ in 0..2 {
            native.update(|window, cx| window.simulate_next_frame(cx));
            native.update(|window, cx| window.draw(cx).clear(cx));
            native.run_until_parked();
        }
    };
    let focus = wire::WidgetCommand::Focus {
        target: vec![
            wire::ElementIdWire::Name("root".into()),
            wire::ElementIdWire::Name("filter".into()),
        ],
    };
    let handle = wire::WidgetCommand::FocusHandle { handle: 9 };
    let input_focused = |native: &mut VisualTestContext| {
        native.update(|window, cx| {
            let tree = seat.read(cx).tree().expect("mounted");
            let input = tree.read(cx).first_input_for_test().expect("a field");
            gpui_kit::Focusable::focus_handle(input.read(cx), cx).is_focused(window)
        })
    };
    let button_focused = |native: &mut VisualTestContext| {
        native.update(|window, cx| {
            let tree = seat.read(cx).tree().expect("mounted");
            tree.read(cx)
                .view_focus_for_test(9)
                .expect("drawn")
                .is_focused(window)
        })
    };
    let keys_free = |native: &mut VisualTestContext, free: bool| {
        seat.update(native, |seat, cx| seat.set_keys_free(free, cx));
    };
    // a fresh seat's keys are not free until the pane layer says so
    assert!(!seat.read_with(&native, |seat, _| seat.keys_free()));
    queue(&seat, &mut native, focus.clone());
    run(&seat, &mut native);
    assert!(
        !input_focused(&mut native),
        "Focus took the keys from a back pane"
    );
    queue(&seat, &mut native, handle.clone());
    run(&seat, &mut native);
    assert!(
        !button_focused(&mut native),
        "FocusHandle took the keys from a back pane"
    );
    keys_free(&mut native, true);
    queue(&seat, &mut native, handle);
    run(&seat, &mut native);
    assert!(
        button_focused(&mut native),
        "a front pane's FocusHandle was refused"
    );
    native.update(|window, cx| window.blur(cx));
    queue(&seat, &mut native, focus.clone());
    run(&seat, &mut native);
    assert!(
        input_focused(&mut native),
        "a front pane's Focus was refused"
    );
    native.update(|window, cx| window.blur(cx));
    // asked with the keys free, run after something opened over the desk
    queue(&seat, &mut native, focus);
    keys_free(&mut native, false);
    run(&seat, &mut native);
    assert!(
        !input_focused(&mut native),
        "a Focus asked before Spotlight opened took the keys from it"
    );
}

/// The host's stamp reaches the view: a press or key the tree received
/// (`ViewTree::activate`) is the view's activation at its next turn, and
/// the tree's is taken (one input, one stamp).
#[gpui_kit::test]
fn a_trees_activation_reaches_its_view_on_the_next_turn(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "activation-carry-test";
    crate::runtime::seat_for_test(&network, PROGRAM, 320);
    let (seat, _, mut native) = open(&network, cx, PROGRAM, false);
    let tree = seat.read_with(&native, |seat, _| seat.tree().expect("mounted"));
    let view_activation = |native: &VisualTestContext| {
        let mounted = mounted_of(&seat, native);
        let locked = mounted.lock().unwrap();
        let Slot::Ready(view) = &locked.slot else {
            panic!("seated")
        };
        view.activation.clone()
    };
    assert!(
        view_activation(&native).is_none(),
        "activated before any input"
    );
    tree.update(&mut native, |tree, _| tree.activate());
    seat.update(&mut native, |seat, cx| seat.wake(cx));
    native.run_until_parked();
    assert!(
        view_activation(&native).is_some(),
        "the tree's activation did not reach the view"
    );
    assert!(
        tree.read_with(&native, |tree, _| tree.take_activation().is_none()),
        "the tree kept the stamp it handed over"
    );
}

/// A view's own `host.widget` cursor command on its field is no input: the
/// view ends its turn with no activation to spend on the clipboard or a link.
#[gpui_kit::test]
fn a_views_own_cursor_command_grants_it_no_activation(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "self-stamp-test";
    let target = vec![wire::ElementIdWire::Name("document".into())];
    let root = wire::Node::Field {
        id: target[0].clone(),
        multiline: true,
        value: "some words".into(),
        cursor: Default::default(),
        generation: 1,
        revision: 0,
        tokens: Default::default(),
        claims: Default::default(),
        marks: Default::default(),
        edge_claims: Default::default(),
        conceal: Default::default(),
        options: Default::default(),
        placeholder: String::new(),
        secure: false,
        on_change: Some(1),
        on_key: None,
        on_submit: None,
        style: crate::render::test_style(div().w(px(240.)).h(px(80.)).style().clone()),
        language: None,
        drawn_tokens: Default::default(),
        children: Vec::new(),
    };
    crate::runtime::seat_drawing_for_test(&network, PROGRAM, 320, root);
    let (seat, _, mut native) = open(&network, cx, PROGRAM, false);
    let with_view = |native: &VisualTestContext, f: &mut dyn FnMut(&mut View)| {
        let mounted = mounted_of(&seat, native);
        let mut locked = mounted.lock().unwrap();
        let Slot::Ready(view) = &mut locked.slot else {
            panic!("seated")
        };
        f(view)
    };
    native.run_until_parked();
    let mut activation = None;
    with_view(&native, &mut |view| {
        view.widget_commands.push((
            7,
            wire::WidgetCommand::SelectAll {
                target: target.clone(),
            },
        ));
    });
    seat.update(&mut native, |seat, cx| seat.wake(cx));
    for _ in 0..3 {
        native.update(|window, cx| window.simulate_next_frame(cx));
        native.update(|window, cx| window.draw(cx).clear(cx));
        native.run_until_parked();
    }
    with_view(&native, &mut |view| {
        assert!(view.widget_commands.is_empty(), "SelectAll was never run");
        activation = view.activation.clone();
    });
    assert!(
        activation.is_none(),
        "the view's own SelectAll gave it an activation"
    );
}

/// What a pane is told of the app moves its open view at once: nothing else
/// wakes a view that waits for no news.
#[gpui_kit::test]
fn a_view_at_rest_hears_a_language_chosen_and_a_text_size(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "told-at-rest-test";
    crate::runtime::seat_for_test(&network, PROGRAM, 320);
    let (seat, _, mut native) = open(&network, cx, PROGRAM, false);
    let told = |native: &VisualTestContext| {
        let mounted = mounted_of(&seat, native);
        let locked = lock(&mounted);
        let Slot::Ready(view) = &locked.slot else {
            panic!("not seated");
        };
        (view.tongue(), view.viewport_sent.unwrap())
    };
    let at_first = told(&native);
    assert_eq!(at_first, (Tongue::ENGLISH, (400., 300.)));
    native.update(|_, cx| crate::locale::choose(Some("ko"), cx));
    native.run_until_parked();
    assert_eq!(told(&native), (Tongue::brought("ko"), (400., 300.)));
    let twice = crate::session::TextSize::of_points(Some(34));
    native.update(|_, cx| cx.set_global(twice));
    native.run_until_parked();
    let (_, (width, _)) = told(&native);
    assert!(
        width < 400.,
        "laid out {width} wide in letters twice as large"
    );
}

/// A pane with no view says why: its program ships none, or left the
/// roster. The pane shows that, not its frozen tree: the retire itself
/// wakes the seat, since no clock redraws the window.
#[gpui_kit::test]
fn a_pane_with_no_view_says_whether_its_program_runs_without_one(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "retired-test";
    crate::runtime::seat_for_test(&network, PROGRAM, 320);
    let (seat, _, native) = open(&network, cx, PROGRAM, false);
    assert!(seat.read_with(&native, |s, _| s.tree().is_some() && s.standin().is_none()));
    mounted_of(&seat, &native).lock().unwrap().retire();
    native.run_until_parked();
    let words = |native: &VisualTestContext| {
        let standin = seat.read_with(native, |s, _| s.standin().cloned());
        let words = standin.expect("the seat still shows its tree").words;
        words.english().to_string()
    };
    let gone = "This workspace no longer runs Retired test.";
    assert_eq!(words(&native), gone);
    network.faces.wear_for_test(PROGRAM, None);
    mounted_of(&seat, &native).lock().unwrap().retire();
    native.run_until_parked();
    let unseen = "Retired test works in the background and has no screen.";
    assert_eq!(words(&native), unseen);
}

#[gpui_kit::test]
fn a_pane_of_a_view_that_only_lays_spotlight_out_says_so(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "lays-spotlight-out-test";
    let lines = [("name", "Compact"), ("capabilities", "spotlight,")];
    crate::runtime::seat_started_for_test(&network, PROGRAM, &lines);
    let (seat, _, native) = open(&network, cx, PROGRAM, false);
    native.run_until_parked();
    let standin = seat.read_with(&native, |seat, _| seat.standin().cloned());
    let words = standin.expect("the pane is blank").words;
    let said = "Compact has no page of its own. It lays out what Spotlight finds, in Ducktape on a computer.";
    assert_eq!(words.english(), said);
}

/// A load that panics fails as any failed load does: the pane names the
/// failure and offers Retry, where it showed "Loading" for good, and the
/// panic stops at the loader, which goes on to the next load.
#[gpui_kit::test]
fn a_load_that_panics_shows_the_failure_with_retry(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "panicking-load-test";
    let (seat, _, native) = open(&network, cx, PROGRAM, false);
    let mounted = mounted_of(&seat, &native);
    // asked as `retry` asks: the seat's wake is signalled here, on the
    // test's thread, so the loader's signal finds no waker to run off-thread
    let generation = {
        let mut locked = lock(&mounted);
        locked.wake.send_replace(());
        locked.start()
    };
    let load = Load {
        program: PROGRAM,
        seat: mounted,
        generation,
        asked_of: network.connection.lock().unwrap().clone(),
        code: None,
    };
    let landed = std::thread::spawn(move || load.land(|_, _| panic!("a loader bug"))).join();
    assert!(landed.is_ok(), "the panic got past the loader");
    native.run_until_parked();
    let standin = seat.read_with(&native, |s, _| s.standin().cloned());
    assert!(
        standin
            .as_ref()
            .is_some_and(|s| s.retry && s.words.english().contains("a loader bug")),
        "{standin:?}"
    );
}

/// The person allowed `program` this network's camera and microphone.
#[cfg(feature = "av")]
fn allow_devices(network: &std::sync::Arc<crate::runtime::Network>, program: &str) {
    use crate::runtime::devices::{Device, Grantee, grants};
    let view = Grantee {
        chain: network.connection.lock().unwrap().chain.clone(),
        program: program.to_owned(),
    };
    grants().allow(&view, &[Device::Camera, Device::Microphone].into());
}

#[cfg(feature = "av")]
fn a_camera() -> wire::Node {
    wire::Node::Camera {
        id: wire::ElementIdWire::Name("camera".into()),
        style: crate::render::test_style(div().size_full().style().clone()),
        device: Some("no-such-camera".into()),
        mirror: true,
        object_fit: wire::ImageObjectFit::Cover,
        on_state: None,
        publish: None,
    }
}

#[cfg(feature = "av")]
#[gpui_kit::test]
fn a_view_that_mounts_in_a_covered_window_sends_at_once(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    cx.executor().allow_parking();
    cx.update(gpui_kit::init);
    const PROGRAM: &str = "mounted-covered";
    crate::runtime::seat_drawing_for_test(&network, PROGRAM, 320, a_camera());
    crate::runtime::declare_for_test(&network, PROGRAM, &[wire::methods::Capability::Camera]);
    allow_devices(&network, PROGRAM);
    let window = cx.open_window(size(px(400.), px(300.)), |window, cx| {
        let seat = cx.new(|cx| Seat::on(network.clone(), PROGRAM, instance(), cx));
        seat.update(cx, |seat, cx| {
            let covered = Placed {
                hidden: true,
                ..seat.placed()
            };
            seat.set_placed(covered, cx);
            seat.place(window.window_handle(), Some((400., 300.)), true, cx)
        });
        Root {
            seat: seat.clone(),
            selection_layer: false,
            drawn: Vec::new(),
            _watch: [
                cx.observe(&seat, |_, _, cx| cx.notify()),
                cx.observe_window_draws(window, |root: &mut Root, _, cx| root.drew(cx)),
            ],
        }
    });
    let root = window.root(cx).unwrap();
    cx.run_until_parked();
    let tree = root.read_with(cx, |root, cx| {
        assert!(root.drawn.is_empty(), "nobody saw it");
        root.seat.read(cx).tree()
    });
    let tree = tree.expect("mounted");
    let cameras = tree.read_with(cx, |tree, _| tree.media_for_test().0);
    assert_eq!(cameras.len(), 1);
}

/// A view that stops keeps no camera open under its standin: the trap's
/// standin closes every device the view opened, which stayed on (its light
/// with it) until Retry or the pane's close.
#[cfg(feature = "av")]
#[gpui_kit::test]
fn a_view_that_traps_lets_its_camera_go(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    cx.executor().allow_parking();
    const PROGRAM: &str = "trapping-camera";
    crate::runtime::seat_drawing_for_test(&network, PROGRAM, 320, a_camera());
    crate::runtime::declare_for_test(&network, PROGRAM, &[wire::methods::Capability::Camera]);
    allow_devices(&network, PROGRAM);
    let (seat, _, mut native) = open(&network, cx, PROGRAM, false);
    draw_now(&mut native);
    let tree = seat
        .read_with(&native, |seat, _| seat.tree())
        .expect("drawn");
    let mut cameras = tree.read_with(&native, |tree, _| tree.media_for_test().0);
    let camera = cameras.pop().expect("its camera piece");
    assert!(!camera.read_with(&native, |camera, _| camera.let_go()));
    let instance = seat.read_with(&native, |seat, _| seat.instance());
    crate::runtime::fault_for_test(&network, PROGRAM, instance);
    native.run_until_parked();
    assert!(seat.read_with(&native, |seat, _| seat.standin().is_some()));
    assert!(
        camera.read_with(&native, |camera, _| camera.let_go()),
        "the camera stayed open under the standin"
    );
    assert!(tree.read_with(&native, |tree, _| tree.media_for_test().0.is_empty()));
}

/// A pane out of sight is drawn by nothing and its view turns on: what it commands of a piece
/// reaches the piece, though the frame that carried the command was replaced before a draw.
#[cfg(feature = "av")]
#[gpui_kit::test]
fn a_piece_hears_the_commands_its_view_gave_out_of_sight(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    cx.executor().allow_parking();
    const PROGRAM: &str = "commanded-hidden";
    let frame = |revision, commands| wire::Frame {
        root: Some(wire::Node::Microphone {
            id: wire::ElementIdWire::Name("mic".into()),
            style: crate::render::test_style(div().size_full().style().clone()),
            device: Some("no-such-microphone".into()),
            output: None,
            monitor: false,
            revision,
            commands,
            on_state: None,
            publish: None,
            muted: false,
            on_level: None,
        }),
        ..Default::default()
    };
    let frames = [
        frame(0, Vec::new()),
        frame(1, vec![wire::MicCommand::Stop]),
        frame(1, Vec::new()),
    ];
    crate::runtime::seat_ticking_for_test(&network, PROGRAM, 320, &frames);
    let microphone = [wire::methods::Capability::Microphone];
    crate::runtime::declare_for_test(&network, PROGRAM, &microphone);
    allow_devices(&network, PROGRAM);
    let (seat, root, mut native) = open(&network, cx, PROGRAM, false);
    draw_now(&mut native);
    subscribe_props(&seat, &native);
    let tree = seat.read_with(&native, |seat, _| seat.tree());
    let mut meters = tree
        .expect("drawn")
        .read_with(&native, |tree, _| tree.media_for_test().1);
    let meter = meters.pop().expect("its microphone piece");
    hidden(&seat, true, &mut native);
    let drawn = root.read_with(&native, |root, _| root.drawn.len());
    nudge(&seat, on_network("one"), &mut native);
    nudge(&seat, on_network("two"), &mut native);
    assert_eq!(ticks_of(&seat, &native), 3, "each frame landed");
    let after = root.read_with(&native, |root, _| root.drawn.len());
    assert_eq!(after, drawn, "and none was drawn");
    let asked = meter.read_with(&native, |meter, _| meter.asked());
    assert_eq!(
        asked,
        Some(ducktape_av::Ask::Stop),
        "a microphone left open out of sight does what its view says"
    );
}

/// A pane nobody sees goes on hearing and its trees are let be; it is drawn from the newest of
/// them as it comes into sight. Its view hears that it rests with the first thing it hears there,
/// and is asked for a tree as it shows.
#[gpui_kit::test]
fn a_pane_out_of_sight_takes_no_tree_in_and_the_newest_as_it_shows(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "rests-hidden";
    let (seat, _, mut native, _pump) = deferred(&network, cx, PROGRAM, &five_trees());
    draw_now(&mut native);
    subscribe_props(&seat, &native);
    let taken = |native: &VisualTestContext| seat.read_with(native, |seat, _| seat.revision);
    hidden(&seat, true, &mut native);
    let (before, ticks) = (taken(&native), ticks_of(&seat, &native));
    for said in ["one", "two"] {
        nudge(&seat, on_network(said), &mut native);
    }
    assert_eq!(ticks_of(&seat, &native), ticks + 2, "it heard each");
    assert!(
        frame_rev_of(&seat, &native) > before,
        "and drew newer trees"
    );
    assert_eq!(taken(&native), before, "a tree nobody sees was taken in");
    hidden(&seat, false, &mut native);
    assert_eq!(taken(&native), frame_rev_of(&seat, &native));
    let told = |native: &VisualTestContext| -> Vec<Vec<bool>> {
        let mounted = mounted_of(&seat, native);
        let locked = mounted.lock().unwrap();
        let Slot::Ready(view) = &locked.slot else {
            panic!("seated")
        };
        let drawn = |event: &wire::Event| match event {
            wire::Event::Drawn { drawn } => Some(*drawn),
            _ => None,
        };
        let ticks = view.ticked_with.iter().skip(ticks as usize);
        ticks
            .map(|events| events.iter().filter_map(drawn).collect())
            .collect()
    };
    assert_eq!(told(&native), [vec![false], vec![], vec![true]]);
    hidden(&seat, true, &mut native);
    hidden(&seat, false, &mut native);
    assert_eq!(told(&native).len(), 3, "nothing came while it was hidden");
}

/// A view from before the level is told nothing, and shows the tree it made out of sight.
#[gpui_kit::test]
fn an_older_view_out_of_sight_is_asked_for_nothing_as_it_shows(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "rests-older";
    let (seat, _, mut native, _pump) = deferred(&network, cx, PROGRAM, &five_trees());
    match &mut mounted_of(&seat, &native).lock().unwrap().slot {
        Slot::Ready(view) => view.listing.wire = (wire::DRAWN_LEVEL - 1).to_string(),
        _ => panic!("seated"),
    }
    draw_now(&mut native);
    subscribe_props(&seat, &native);
    hidden(&seat, true, &mut native);
    nudge(&seat, on_network("one"), &mut native);
    let ticks = ticks_of(&seat, &native);
    hidden(&seat, false, &mut native);
    let taken = seat.read_with(&native, |seat, _| seat.revision);
    assert_eq!(taken, frame_rev_of(&seat, &native));
    assert_eq!(ticks_of(&seat, &native), ticks);
}

fn in_a_call() -> wire::Frame {
    wire::Frame {
        root: Some(crate::render::in_a_live_room()),
        ..Default::default()
    }
}

#[gpui_kit::test]
fn a_voice_that_comes_out_of_sight_reaches_the_pane(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    cx.executor().allow_parking();
    const PROGRAM: &str = "voice-hidden";
    let frames = [
        keyed("knocking"),
        in_a_call(),
        keyed("left"),
        keyed("resting"),
    ];
    crate::runtime::seat_ticking_for_test(&network, PROGRAM, 320, &frames);
    let live = [wire::methods::Capability::Live];
    crate::runtime::declare_for_test(&network, PROGRAM, &live);
    let (seat, _, mut native) = open(&network, cx, PROGRAM, false);
    draw_now(&mut native);
    subscribe_props(&seat, &native);
    hidden(&seat, true, &mut native);
    let mut taken = |said: &str| {
        nudge(&seat, on_network(said), &mut native);
        seat.read_with(&native, |seat, _| seat.revision) == frame_rev_of(&seat, &native)
    };
    assert!(taken("one"), "the voice that came was let be");
    assert!(taken("two"), "the voice that went was let play on");
    assert!(!taken("three"), "with nothing open the pane rests again");
}

#[gpui_kit::test]
fn a_clocks_timer_that_rings_before_its_tick_is_due_is_set_again(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "clock-rings-early";
    const HOUR: Duration = Duration::from_secs(3600);
    crate::runtime::seat_for_test(&network, PROGRAM, 320);
    crate::runtime::declare_for_test(&network, PROGRAM, &[wire::methods::Capability::Clock]);
    let (seat, _, mut native) = open(&network, cx, PROGRAM, false);
    draw_now(&mut native);
    let ticks = wire::Request {
        id: 77,
        kind: "clock.ticks".into(),
        payload: wire::encode(&(HOUR.as_millis() as i64)),
    };
    let instance = seat.read_with(&native, |seat, _| seat.instance());
    crate::runtime::answer_for_test(&network, PROGRAM, instance, ticks);
    seat.update(&mut native, |seat, cx| seat.turn(cx));
    native.run_until_parked();
    for nth in ["the first", "the one set again"] {
        let turns = turns_of(&seat, &native);
        native.executor().advance_clock(HOUR);
        native.run_until_parked();
        assert!(
            turns_of(&seat, &native) > turns,
            "{nth} rang and no turn came"
        );
    }
}

#[gpui_kit::test]
fn a_command_given_out_of_sight_runs_against_the_tree_it_names(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "commands-hidden";
    let (seat, _, mut native, _pump) = deferred(&network, cx, PROGRAM, &five_trees());
    draw_now(&mut native);
    subscribe_props(&seat, &native);
    hidden(&seat, true, &mut native);
    seat.update(&mut native, |seat, cx| seat.set_keys_free(true, cx));
    let mounted = mounted_of(&seat, &native);
    if let Slot::Ready(view) = &mut lock(&mounted).slot {
        let target = vec![wire::ElementIdWire::Name("two".into())];
        (view.widget_commands).push((7, wire::WidgetCommand::Focus { target }));
    }
    nudge(&seat, on_network("one"), &mut native);
    let locked = lock(&mounted);
    let Slot::Ready(view) = &locked.slot else {
        panic!("seated")
    };
    let is_done = |event: &wire::Event| {
        let wire::Event::Response { id: 7, result, .. } = event else {
            return false;
        };
        result.is_ok()
    };
    assert!(view.ticked_with.iter().flatten().any(is_done));
}

/// A loader that panics holding a seat's lock poisons it. The window
/// thread's next turn still takes the lock and draws what the seat holds,
/// where an `expect` on it panicked, and took every window with it.
#[gpui_kit::test]
fn a_poisoned_seat_still_draws(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "poisoned-seat-test";
    crate::runtime::seat_for_test(&network, PROGRAM, 320);
    let (seat, _, native) = open(&network, cx, PROGRAM, false);
    let mounted = mounted_of(&seat, &native);
    let held = mounted.clone();
    let _ = std::thread::spawn(move || {
        let _held = held.lock();
        panic!("a loader panicked holding the seat");
    })
    .join();
    assert!(mounted.is_poisoned());
    lock(&mounted).retire();
    native.run_until_parked();
    let words = seat.read_with(&native, |s, _| s.standin().map(|s| s.words.english()));
    let gone = "This workspace no longer runs Poisoned seat test.";
    assert_eq!(
        words.as_deref(),
        Some(gone),
        "the poisoned seat drew nothing new"
    );
}

/// A link's route to a view that is already open (`Layout::open` only
/// focuses it): the seat is woken, so the route does not wait for an
/// unrelated turn.
#[gpui_kit::test]
fn a_route_reaches_an_open_view(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "route-test";
    crate::runtime::seat_for_test(&network, PROGRAM, 320);
    let (seat, _, native) = open(&network, cx, PROGRAM, false);
    let before = ticks_of(&seat, &native);
    {
        let mounted = mounted_of(&seat, &native);
        let mut locked = mounted.lock().unwrap();
        let Slot::Ready(view) = &mut locked.slot else {
            panic!("seated")
        };
        view.subscribers.add(crate::runtime::Topic::Route, 99);
    }
    let instance = seat.read_with(&native, |seat, _| seat.instance());
    crate::runtime::route_to(&network, PROGRAM, instance, "somewhere".into());
    native.run_until_parked();
    assert_eq!(
        ticks_of(&seat, &native),
        before + 1,
        "the route was not delivered to the open view"
    );
}

/// A clipboard answer is pushed by `clipboard::mount` after `redraw` has
/// decided whether the view wants another frame: the answer still counts.
#[gpui_kit::test]
fn a_clipboard_answer_reaches_the_view(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "clipboard-test";
    let frame = |requests| wire::Frame {
        root: Some(wire::Node::empty()),
        requests,
        ..Default::default()
    };
    let code = crate::runtime::frames_code(&frame(Vec::new()), 1, &frame(Vec::new()));
    crate::runtime::seat_code_for_test(&network, PROGRAM, 320, code);
    {
        let registry = network.seats.lock().unwrap();
        let Slot::Ready(view) = &mut registry[&(PROGRAM, 0)].lock().unwrap().slot else {
            panic!("seated")
        };
        view.listing.capabilities.push(Capability::Clipboard);
        view.clipboard.paste = Some(gpui_kit::Task::ready(Ok(Some(
            gpui_kit::ClipboardItem::new_string("one".into()),
        ))));
        view.activation = Some(crate::runtime::view::Press::now());
        view.answer(
            wire::Request {
                id: 5,
                kind: "clipboard.read".into(),
                payload: Vec::new(),
            },
            &None,
        );
    }
    let (seat, _, mut native) = open(&network, cx, PROGRAM, false);
    native.run_until_parked();
    next_frame(&mut native);
    assert_eq!(
        ticks_of(&seat, &native),
        2,
        "the clipboard answer was delivered in a second tick"
    );
}

/// One tick per draw: two wakes in one flush (moved props and a route)
/// tick twice, but the second tick waits until the first's frame has
/// drawn, so every frame the view produced is drawn once, in order, and
/// none is skipped past on the way to the draw.
#[gpui_kit::test]
fn a_seat_ticks_once_per_draw_of_its_tree(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "fresh-draws-first-test";
    let _on = crate::perf::on_for_test();
    crate::runtime::seat_for_test(&network, PROGRAM, 320);
    let (seat, _, mut native) = open(&network, cx, PROGRAM, false);
    native.update(|window, cx| {
        window.draw(cx).clear(cx);
    });
    native.run_until_parked();
    assert_eq!((ticks_of(&seat, &native), renders_of(PROGRAM)), (1, 1));
    {
        let mounted = mounted_of(&seat, &native);
        let mut locked = mounted.lock().unwrap();
        let Slot::Ready(view) = &mut locked.slot else {
            panic!("seated")
        };
        view.subscribers.add(crate::runtime::Topic::Session, 98);
        view.subscribers.add(crate::runtime::Topic::Route, 99);
    }
    // the props turn is deferred; the route lands after it has run, still
    // before any draw, and asks for a turn of its own
    let routed = seat.clone();
    native.update(|_, cx| {
        seat.update(cx, |seat, cx| seat.set_props(on_network("moved"), cx));
        let instance = routed.read(cx).instance();
        cx.defer(move |cx| {
            crate::runtime::route_to(&network, PROGRAM, instance, "somewhere".into());
            routed.update(cx, |seat, cx| seat.turn(cx));
        });
    });
    native.run_until_parked();
    for _ in 0..2 {
        native.update(|window, cx| {
            window.draw(cx).clear(cx);
        });
        native.run_until_parked();
    }
    assert_eq!(
        ticks_of(&seat, &native),
        3,
        "the props and the route each ticked the view"
    );
    assert_eq!(
        renders_of(PROGRAM),
        3,
        "each fresh frame drew before the next turn replaced it"
    );
}

/// A tick the view answers `unchanged` gives the tree nothing to draw: the
/// tree is not re-rendered for it (before, every tick notified the tree, so
/// an idle view's whole tree was rebuilt per clock item and per reply with
/// nothing to show), and the seat holds nothing for it, so the next wake
/// still turns.
#[gpui_kit::test]
fn an_unchanged_tick_redraws_nothing_and_holds_nothing(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "unchanged-tick-test";
    let _on = crate::perf::on_for_test();
    crate::runtime::seat_ticking_for_test(
        &network,
        PROGRAM,
        320,
        &[
            wire::Frame {
                root: Some(wire::Node::empty()),
                ..Default::default()
            },
            wire::Frame {
                unchanged: true,
                ..Default::default()
            },
        ],
    );
    let (seat, _, mut native) = open(&network, cx, PROGRAM, false);
    native.update(|window, cx| {
        window.draw(cx).clear(cx);
    });
    native.run_until_parked();
    assert_eq!((ticks_of(&seat, &native), renders_of(PROGRAM)), (1, 1));
    // a props move ticks only a view subscribed to them (`redraw`'s
    // `quiet` gate): subscribe it, as `a_seat_ticks_once_per_draw_of_its_tree`
    // does
    {
        let mounted = mounted_of(&seat, &native);
        let mut locked = mounted.lock().unwrap();
        let Slot::Ready(view) = &mut locked.slot else {
            panic!("seated")
        };
        view.subscribers.add(crate::runtime::Topic::Session, 98);
    }
    // no draw asked for here: the harness draws a window only once
    // something dirtied it (a notified tree did, before)
    for network in ["one", "two"] {
        native.update(|_, cx| {
            seat.update(cx, |seat, cx| seat.set_props(on_network(network), cx));
        });
        native.run_until_parked();
    }
    assert_eq!(
        ticks_of(&seat, &native),
        3,
        "moved props tick the view; an unchanged tick holds no turn back"
    );
    assert_eq!(renders_of(PROGRAM), 1, "an unchanged tick dirties nothing");
    // a draw asked for by something else leaves the cached tree alone too
    native.update(|window, cx| {
        window.draw(cx).clear(cx);
    });
    native.run_until_parked();
    assert_eq!(
        renders_of(PROGRAM),
        1,
        "an unchanged tick does not re-render the tree"
    );
}

/// The colour of [`row`].
const ROW: u32 = 0x123456;

/// A 24 px row with nothing in it but its colour.
fn row() -> wire::Node {
    wire::Node::Container(view_wire::ContainerNode {
        id: None,
        style: crate::render::test_style(div().h(px(24.)).w_full().bg(rgb(ROW)).style().clone()),
        interactivity: Default::default(),
        children: vec![],
    })
}

/// A 2,000-row uniform list filling the view, carrying `rows` and, as the
/// view always does, the measurement row 0.
fn uniform(rows: std::ops::Range<u32>) -> wire::Node {
    let id = wire::ElementIdWire::Name("rows".into());
    let mut indices: Vec<u32> = rows.collect();
    if !indices.contains(&0) {
        indices.insert(0, 0);
    }
    wire::Node::UniformList {
        id: id.clone(),
        path: vec![id],
        route: 1,
        style: crate::render::test_style(div().size_full().style().clone()),
        interactivity: Default::default(),
        count: 2_000,
        measure_index: 0,
        sizing: wire::list::UniformListSizing::Auto,
        horizontal_sizing: wire::list::UniformListHorizontalSizing::FitList,
        y_flipped: false,
        scroll_request: None,
        revision: 0,
        children: indices.iter().map(|_| row()).collect(),
        indices,
    }
}

/// A uniform list's first frame carries one row. The layout that draws it
/// asks for the rows (a tick, drawn next) and reports the list's scroll
/// state (`UniformListState`), a third tick the view answers `unchanged`:
/// that one draws nothing, so the open costs two draws, the one-row frame
/// and the rows, and the second is the list's alone: the frame moved nothing
/// else, whole as it came. Before, every tick notified the tree, and the
/// state tick drew the same rows a third time.
#[gpui_kit::test]
fn a_uniform_lists_open_draws_its_two_frames_and_nothing_for_its_state(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "uniform-open-test";
    let _on = crate::perf::on_for_test();
    let full = |root| wire::Frame {
        root: Some(root),
        ..Default::default()
    };
    crate::runtime::seat_ticking_for_test(
        &network,
        PROGRAM,
        320,
        &[
            full(uniform(0..1)),
            full(uniform(0..16)),
            wire::Frame {
                unchanged: true,
                ..Default::default()
            },
        ],
    );
    let (seat, root, mut native) = open(&network, cx, PROGRAM, false);
    native.run_until_parked();
    assert_eq!(
        root.read_with(&native, |root, _| root.drawn.clone()),
        [(1, 1), (2, 2)],
        "draw 1 showed the one-row frame, draw 2 the rows asked for, and nothing drew for the state tick"
    );
    let rows = native.update(|window, _| {
        let quads = window.painted_quads();
        let rows = quads.iter();
        rows.filter(|quad| quad.background.as_solid() == Some(rgb(ROW).into()))
            .count()
    });
    assert!(rows > 1, "the rows asked for are on the screen: {rows}");
    assert_eq!((ticks_of(&seat, &native), renders_of(PROGRAM)), (3, 1));
}

/// A seat claimed or dropped moves what `Roster::rail` reads, so each wakes
/// the rail; so do a retry (its row reads Loading again), the load it
/// starts (its row leaves Loading) and a roster read that moved the list. The only test that installs the app's
/// channel: another test's seat may send into it meanwhile, which can pass
/// this by accident but never fail it.
#[gpui_kit::test]
fn a_seat_claimed_or_dropped_wakes_the_rail(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    cx.update(gpui_kit::init);
    let mut changes = crate::runtime::changes_channel();
    let mut woken = move || {
        let mut n = 0;
        while changes.try_recv().is_ok() {
            n += 1;
        }
        n
    };
    let seat = cx.new(|cx| Seat::on(network.clone(), "rail-wake-seat", instance(), cx));
    assert!(woken() > 0, "a claimed seat told the rail nothing");
    let key = seat.read_with(cx, |seat, _| (seat.program(), seat.instance()));
    // a retry (Loading again) and the load it starts (no node: a failure
    // installed) each tell the rail
    let mounted = network.seats.lock().unwrap()[&key].clone();
    retry(&network, key.0, key.1);
    wait_for_seat(&mounted, |seat| matches!(seat.slot, Slot::Failed(..)));
    assert!(
        woken() >= 2,
        "a retry and its load did not both tell the rail"
    );
    // a load's stage shown tells the rail: Home's count reads it
    {
        let mut locked = lock(&mounted);
        locked.slot = Slot::Loading;
        let generation = locked.generation;
        let fetching = Slot::Fetching {
            received: 0,
            total: None,
        };
        locked.show(generation, fetching);
    }
    assert!(woken() > 0, "a stage shown told the rail nothing");
    drop(seat);
    cx.update(|_| {});
    cx.run_until_parked();
    assert!(!network.seats.lock().unwrap().contains_key(&key));
    assert!(woken() > 0, "a dropped seat told the rail nothing");
    // a roster read that lists something else tells the rail too
    let listed = crate::backend::views::Program {
        name: "rail-wake-listed".into(),
        code: abi::BlobId::Sha256([0; 32]),
        bare: false,
    };
    crate::runtime::roster::relist(&Roster::default(), vec![listed]);
    assert!(woken() > 0, "a changed roster told the rail nothing");
}

/// A parked start from another test must never wake this test's window
/// thread. Park the receiver before sending so the wake is exercised.
#[gpui_kit::test]
fn a_parked_start_does_not_wake_another_tests_window_thread(cx: &mut TestAppContext) {
    cx.update(serve_starts);
    cx.run_until_parked();
    std::thread::spawn(|| {
        entity::begin_start(Mounted::seat(), "another-tests-start");
    })
    .join()
    .unwrap();
    cx.run_until_parked();
}

// ---------- the landed-later gate (SPEC §13.3) ----------
//
// The seat's one path for a tick that lands later than its turn, run on
// Linux through `DeferredRunner`: the wasmtime runner whose answers land
// when the test's pump releases them (at once, on a later release, or
// never), as a JSC page's do across its process boundary.

use crate::runner::deferred::{DeferredRunner, Pump};

/// A frame whose tree is a box named `key`: each one a tree of its own.
fn keyed(key: &str) -> wire::Frame {
    wire::Frame {
        root: Some(wire::Node::Container(view_wire::ContainerNode {
            id: Some(wire::ElementIdWire::Name(key.into())),
            style: crate::render::test_style(div().size_full().style().clone()),
            interactivity: Default::default(),
            children: Vec::new(),
        })),
        ..Default::default()
    }
}

fn asking(key: &str, request: u64) -> wire::Frame {
    wire::Frame {
        animation_frame: Some(request),
        ..keyed(key)
    }
}

fn animation_frames_told(mounted: &Arc<Mutex<Mounted>>) -> Vec<u64> {
    match &mounted.lock().unwrap().slot {
        Slot::Ready(view) => view
            .pending
            .iter()
            .filter_map(|event| match event {
                wire::Event::AnimationFrame {
                    requests_through, ..
                } => Some(*requests_through),
                _ => None,
            })
            .collect(),
        _ => panic!("not seated"),
    }
}

#[gpui_kit::test]
fn an_animation_frame_reaches_the_view_when_its_window_draws(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "animation-frame-drawn";
    let (seat, _, mut native, _pump) = deferred(&network, cx, PROGRAM, &[asking("walk", 3)]);
    let mounted = mounted_of(&seat, &native);
    assert!(
        animation_frames_told(&mounted).is_empty(),
        "before the draw"
    );
    let told = native.update(|window, cx| {
        window.simulate_next_frame(cx);
        animation_frames_told(&mounted)
    });
    assert_eq!(told, [3], "the draw answers the request the frame named");
}

fn board() -> wire::Frame {
    let mut frame = keyed("board");
    if let Some(wire::Node::Container(view_wire::ContainerNode { interactivity, .. })) =
        &mut frame.root
    {
        let interactivity = interactivity.get_or_insert_default();
        interactivity.on_key_down = Some(1);
        interactivity.on_key_up = Some(2);
    }
    frame
}

#[gpui_kit::test]
fn a_key_held_in_a_hidden_pane_comes_up_in_its_view(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "held-key-hidden";
    let (seat, _, mut native, pump) = deferred(&network, cx, PROGRAM, &[board()]);
    draw_now(&mut native);
    let tree = seat
        .read_with(&native, |seat, _| seat.tree())
        .expect("the board is drawn");
    native.update(|window, cx| {
        window.activate_window();
        let target = vec![wire::ElementIdWire::Name("board".into())];
        tree.update(cx, |tree, cx| {
            tree.execute_widget_command(wire::WidgetCommand::Focus { target }, window, cx)
        })
        .unwrap();
        crate::render::draw_frame(window, cx);
    });
    pump.hold();
    native.update(|window, cx| {
        window.dispatch_keystroke(gpui_kit::Keystroke::parse("left").unwrap(), cx);
        window.dispatch_keystroke(gpui_kit::Keystroke::parse("up").unwrap(), cx);
    });
    native.run_until_parked();
    assert!(in_flight(&seat, &native), "the press's tick waits");
    let before = crate::render::host_clock_micros(rt::time::Instant::now());
    let _ = native.update(|_, cx| seat.update(cx, |seat, cx| seat.hide(cx)));
    let after = crate::render::host_clock_micros(rt::time::Instant::now());
    let mounted = mounted_of(&seat, &native);
    let came_up: Vec<(u32, u64)> = pending_of(&mounted)
        .iter()
        .filter_map(|event| match event {
            wire::Event::KeyUp { handler, event, .. } => Some((*handler, event.at_micros)),
            _ => None,
        })
        .collect();
    let [(first, lifted_at), (second, also_lifted_at)] = came_up.as_slice() else {
        panic!("a KeyUp for each held key: {came_up:?}")
    };
    assert_eq!(
        (*first, *second),
        (2, 2),
        "the view hears the held keys come up before it is shown again"
    );
    assert_eq!(
        lifted_at, also_lifted_at,
        "keys let go together come up at one moment"
    );
    assert!(
        (before..=after).contains(lifted_at),
        "the made-up KeyUp carries the moment the pane was let go: {before} <= {lifted_at} <= {after}"
    );
    pump.release_all();
}

fn pending_of(mounted: &Arc<Mutex<Mounted>>) -> Vec<wire::Event> {
    match &mounted.lock().unwrap().slot {
        Slot::Ready(view) => view.pending.clone(),
        _ => panic!("not seated"),
    }
}

fn stamp_of(event: &wire::Event) -> Option<(&'static str, u64)> {
    match event {
        wire::Event::KeyDown { event, .. } => Some(("down", event.at_micros)),
        wire::Event::KeyUp { event, .. } => Some(("up", event.at_micros)),
        wire::Event::AnimationFrame { at_micros, .. } => Some(("frame", *at_micros)),
        _ => None,
    }
}

fn focus_board(seat: &Entity<Seat>, native: &mut VisualTestContext) {
    let tree = seat
        .read_with(native, |seat, _| seat.tree())
        .expect("the board is drawn");
    native.update(|window, cx| {
        window.activate_window();
        let target = vec![wire::ElementIdWire::Name("board".into())];
        tree.update(cx, |tree, cx| {
            tree.execute_widget_command(wire::WidgetCommand::Focus { target }, window, cx)
        })
        .unwrap();
        crate::render::draw_frame(window, cx);
    });
}

#[gpui_kit::test]
fn a_tap_between_two_frames_reaches_the_view_in_order_on_one_clock(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "stamped-tap";
    let asking_board = wire::Frame {
        animation_frame: Some(0),
        ..board()
    };
    let (seat, _, mut native, pump) = deferred(&network, cx, PROGRAM, &[asking_board]);
    draw_now(&mut native);
    let mounted = mounted_of(&seat, &native);
    let first = native.update(|window, cx| {
        window.simulate_next_frame(cx);
        pending_of(&mounted)
            .iter()
            .filter_map(stamp_of)
            .collect::<Vec<_>>()
    });
    let [("frame", first_frame)] = first.as_slice() else {
        panic!("one frame first: {first:?}")
    };
    let first_frame = *first_frame;
    native.run_until_parked();
    draw_now(&mut native);
    focus_board(&seat, &mut native);
    subscribe_props(&seat, &native);
    pump.hold();
    nudge(&seat, on_network("moved"), &mut native);
    assert!(in_flight(&seat, &native), "the batch waits for this tick");
    native.update(|window, cx| {
        let left = gpui_kit::Keystroke::parse("left").unwrap();
        window.dispatch_keystroke(left.clone(), cx);
        let up = gpui_kit::KeyUpEvent { keystroke: left };
        window.dispatch_event(gpui_kit::PlatformInput::KeyUp(up), cx);
    });
    native.update(|window, cx| window.simulate_next_frame(cx));
    let batched: Vec<(&str, u64)> = pending_of(&mounted).iter().filter_map(stamp_of).collect();
    let kinds: Vec<&str> = batched.iter().map(|(kind, _)| *kind).collect();
    assert_eq!(
        kinds,
        ["down", "up", "frame"],
        "one tick's batch, in the order the host took them"
    );
    let stamps: Vec<u64> = std::iter::once(first_frame)
        .chain(batched.iter().map(|(_, at)| *at))
        .collect();
    assert!(
        stamps.windows(2).all(|pair| pair[0] <= pair[1]),
        "the frames bracket the tap and no stamp goes back: {stamps:?}"
    );
    pump.release_all();
}

#[gpui_kit::test]
fn a_hidden_seat_tells_its_view_of_no_animation_frame(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "animation-frame-hidden";
    let (seat, _, mut native, _pump) = deferred(&network, cx, PROGRAM, &[asking("walk", 3)]);
    let mounted = mounted_of(&seat, &native);
    let _ = native.update(|_, cx| seat.update(cx, |seat, cx| seat.hide(cx)));
    let told = native.update(|window, cx| {
        window.simulate_next_frame(cx);
        animation_frames_told(&mounted)
    });
    assert!(
        told.is_empty(),
        "a hidden pane's draw told the view {told:?}"
    );
}

/// Five frames, each a tree of its own, the last on every tick after.
fn five_trees() -> Vec<wire::Frame> {
    ["one", "two", "three", "four", "five"]
        .into_iter()
        .map(keyed)
        .collect()
}

/// A seat of `program` placed in its window, its view answering `frames`
/// in order on a [`DeferredRunner`], which lands at once until its pump is
/// told to hold.
fn deferred(
    network: &std::sync::Arc<crate::runtime::Network>,
    cx: &mut TestAppContext,
    program: &'static str,
    frames: &[wire::Frame],
) -> (Entity<Seat>, Entity<Root>, VisualTestContext, Pump) {
    let pump = answers_in_order(network, program, frames);
    let (seat, root, native) = open(network, cx, program, false);
    (seat, root, native, pump)
}

/// `network`'s seat of `program`, whose view answers `frames` in order on a [`DeferredRunner`].
fn answers_in_order(
    network: &std::sync::Arc<crate::runtime::Network>,
    program: &'static str,
    frames: &[wire::Frame],
) -> Pump {
    let runner = DeferredRunner::default();
    let pump = runner.pump.clone();
    let runner: Arc<dyn ViewRunner> = Arc::new(runner);
    let code = super::first_frame_tests::frames_wat(frames);
    let code = crate::runtime::view::prepared_on_for_test(&runner, code);
    crate::runtime::seat_code_on_for_test(&runner, network, program, 320, code);
    pump
}

/// [`deferred`]'s seat on the installed (wasmtime) runner, in the app
/// [`deferred`] set up.
fn on_wasmtime(
    network: &std::sync::Arc<crate::runtime::Network>,
    cx: &mut TestAppContext,
    program: &'static str,
    frames: &[wire::Frame],
) -> (Entity<Seat>, Entity<Root>, VisualTestContext) {
    crate::runtime::seat_ticking_for_test(network, program, 320, frames);
    another(network, cx, program, false)
}

/// The window draws, and whatever the draw lets go of runs.
fn next_frame(native: &mut VisualTestContext) {
    native.update(|window, cx| window.simulate_next_frame(cx));
    native.run_until_parked();
}

fn pressed(mounted: &Arc<Mutex<Mounted>>) {
    match &mut mounted.lock().unwrap().slot {
        Slot::Ready(view) => view.pending.push(wire::Event::Message(1)),
        _ => panic!("not seated"),
    }
}

fn presses(seat: &Entity<Seat>, native: &mut VisualTestContext) {
    pressed(&mounted_of(seat, native));
    native.update(|_, cx| seat.update(cx, |seat, cx| seat.turn(cx)));
    native.run_until_parked();
}

/// What a stuck app leaves in its log: which view does not hear the person, and what it waits for.
#[gpui_kit::test]
fn a_press_that_finds_an_earlier_one_unheard_says_what_the_view_waits_for(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    let (seat, _, mut native, pump) = deferred(&network, cx, "deferred-unheard", &five_trees());
    draw_now(&mut native);
    let press = |native: &mut VisualTestContext| {
        let tree = seat.read_with(native, |seat, _| seat.tree().expect("mounted"));
        let ((), log) = crate::send_trace::tests::capture(|| {
            tree.update(native, |_, cx| cx.emit(wire::Event::Message(1)));
            native.run_until_parked();
        });
        log.lines()
            .find(|line| line.contains("press_unheard"))
            .map(str::to_owned)
    };
    pump.hold();
    assert_eq!(press(&mut native), None, "its tick has it");
    assert_eq!(press(&mut native), None, "the first that waits");
    let said = press(&mut native).expect("one waits already");
    assert!(said.contains("deferred-unheard"), "{said}");
    assert!(said.contains("ticks_for=Some("), "{said}");
    pump.at_once();
    pump.release_all();
    draw_now(&mut native);
    assert_eq!(press(&mut native), None, "the view heard them all");
}

/// Nobody waits any longer for a screen whose view stopped, so what nobody opened loads on.
#[gpui_kit::test]
fn a_view_that_stops_after_its_turn_holds_back_no_load(cx: &mut TestAppContext) {
    use super::awaited::Awaited;
    let network = crate::runtime::Network::new();
    let (seat, _, mut native, pump) = deferred(&network, cx, "deferred-stops", &five_trees());
    draw_now(&mut native);
    assert!(!Awaited::is_held_on(&network), "it has come");
    pump.hold();
    native.update(|_, cx| {
        seat.update(cx, |seat, cx| {
            seat.goes_elsewhere(super::Until::ItHeardWhere, cx)
        })
    });
    presses(&seat, &mut native);
    assert!(in_flight(&seat, &native));
    assert!(Awaited::is_held_on(&network), "somebody waits for it");
    assert_eq!(pump.die(), 1);
    native.run_until_parked();
    let stops = |seat: &Seat| seat.standin().is_some_and(|standin| !standin.loads());
    assert!(seat.read_with(&native, |seat, _| stops(seat)));
    assert!(!Awaited::is_held_on(&network), "no view comes");
}

fn lands_and_is_kept(pump: &Pump, native: &mut VisualTestContext, act: &str) {
    assert_eq!(pump.held_kinds(), ["Frame"], "{act} did not tick the view");
    assert!(pump.release_next());
    draw_now(native);
    assert_eq!(pump.held_kinds(), ["Snapshot"], "{act} was not kept");
}

fn draw_now(native: &mut VisualTestContext) {
    native.update(|window, cx| {
        window.draw(cx).clear(cx);
    });
    native.run_until_parked();
}

fn in_flight(seat: &Entity<Seat>, cx: &TestAppContext) -> bool {
    seat.read_with(cx, |seat, _| seat.in_flight())
}

fn frame_rev_of(seat: &Entity<Seat>, cx: &TestAppContext) -> u64 {
    match &mounted_of(seat, cx).lock().unwrap().slot {
        Slot::Ready(view) => view.frame_rev,
        _ => panic!("not seated"),
    }
}

fn on_network(network: &str) -> Props {
    crate::runtime::props(true, network, "", None, "")
}

/// Moves the seat's props: a turn with something to deliver.
fn nudge(seat: &Entity<Seat>, props: Props, native: &mut VisualTestContext) {
    native.update(|_, cx| seat.update(cx, |seat, cx| seat.set_props(props, cx)));
    native.run_until_parked();
}

fn hidden(seat: &Entity<Seat>, hidden: bool, native: &mut VisualTestContext) {
    native.update(|_, cx| {
        seat.update(cx, |seat, cx| {
            let placed = Placed {
                hidden,
                ..seat.placed()
            };
            seat.set_placed(placed, cx);
        });
    });
    native.run_until_parked();
}

/// A phone opens on the place a press led to with its own lock still over it: whoever waited for the lock finds what they
/// came for there, and it counts as seen from then on alone. A pane the shell hides reads nothing yet.
#[gpui_kit::test]
fn a_pane_shown_under_the_phones_lock_begins_to_follow_there(cx: &mut TestAppContext) {
    const PROGRAM: &str = "under-the-lock";
    cx.update(gpui_kit::init);
    let network = crate::runtime::Network::new();
    crate::runtime::seat_for_test(&network, PROGRAM, 320);
    let (seat, _, mut native) = in_a_window(&network, cx, PROGRAM, false, false);
    let mounted = mounted_of(&seat, &native);
    let follows_and_is_seen = || match &lock(&mounted).slot {
        Slot::Ready(view) => (*view.was_shown.borrow(), view.visible),
        _ => panic!("not seated"),
    };
    assert_eq!(follows_and_is_seen(), (true, false), "under the lock");

    hidden(&seat, true, &mut native);
    match &lock(&mounted).slot {
        Slot::Ready(view) => view.was_shown.send_replace(false),
        _ => panic!("not seated"),
    };
    native.update(|_, cx| seat.update(cx, |seat, cx| seat.turn(cx)));
    native.run_until_parked();
    assert_eq!(follows_and_is_seen(), (false, false), "not shown yet");
    hidden(&seat, false, &mut native);
    assert_eq!(follows_and_is_seen(), (true, false));

    native.update(|window, cx| {
        let window = window.window_handle();
        seat.update(cx, |seat, cx| {
            seat.place(window, Some((400., 300.)), true, cx)
        });
    });
    native.run_until_parked();
    assert_eq!(follows_and_is_seen(), (true, true), "the lock opens");
}

/// The view listens for its props, so moved props are a tick's worth.
fn subscribe_props(seat: &Entity<Seat>, cx: &TestAppContext) {
    let mounted = mounted_of(seat, cx);
    let mut locked = mounted.lock().unwrap();
    let Slot::Ready(view) = &mut locked.slot else {
        panic!("seated")
    };
    view.subscribers.add(crate::runtime::Topic::Session, 98);
}

/// A turn asked for while a tick is in flight waits, however often it is
/// asked, and runs once after the frame lands (and draws); the landing
/// finishes the turn that began the tick, the tree shows the landed frame.
#[gpui_kit::test]
fn a_turn_queued_while_a_tick_is_in_flight_runs_once_after_the_landing(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "deferred-queued-turn";
    let (seat, _, mut native, pump) = deferred(&network, cx, PROGRAM, &five_trees());
    draw_now(&mut native);
    assert_eq!(
        ticks_of(&seat, &native),
        1,
        "the first frame landed at once"
    );
    subscribe_props(&seat, &native);
    pump.hold();
    nudge(&seat, on_network("one"), &mut native);
    assert!(in_flight(&seat, &native), "the tick waits for its frame");
    assert_eq!((pump.held(), ticks_of(&seat, &native)), (1, 1));
    let turns = turns_of(&seat, &native);
    let rev = frame_rev_of(&seat, &native);
    // asked for three times while the frame is out: no turn runs
    nudge(&seat, on_network("two"), &mut native);
    native.update(|_, cx| {
        seat.update(cx, |seat, cx| {
            seat.turn(cx);
            seat.turn(cx);
        })
    });
    native.run_until_parked();
    assert_eq!(
        turns_of(&seat, &native),
        turns,
        "a turn ran with a tick in flight"
    );
    assert_eq!(
        pump.held(),
        1,
        "a second tick began before the first landed"
    );
    // the frame lands: the turn finishes, the tree draws it, the owed turn
    // runs once and begins the next tick (moved props to deliver)
    assert_eq!(pump.release_all(), 1);
    native.run_until_parked();
    assert_eq!(ticks_of(&seat, &native), 2);
    assert!(
        frame_rev_of(&seat, &native) > rev,
        "the landed frame was not taken in"
    );
    draw_now(&mut native);
    assert_eq!(
        turns_of(&seat, &native),
        turns + 1,
        "the owed turn ran once"
    );
    assert_eq!(pump.held(), 1, "the owed turn delivered the moved props");
    assert_eq!(pump.release_all(), 1);
    draw_now(&mut native);
    assert_eq!(ticks_of(&seat, &native), 3);
    assert!(!in_flight(&seat, &native));
    assert_eq!(pump.held(), 0, "nothing was left to deliver");
}

/// The in-place order: a seat on the wasmtime runner run in place, and one on the
/// deferred runner with every answer landing at once, draw the frames dev
/// drew before the runner seam (recorded off dev 309ea554's seat by this
/// same script: `DEV`), in that order, with its turns, ticks and renders.
#[gpui_kit::test]
fn the_in_place_order_is_unchanged_when_every_answer_lands_at_once(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    fn script(
        program: &str,
        seat: &Entity<Seat>,
        root: &Entity<Root>,
        native: &mut VisualTestContext,
    ) -> (Vec<(u64, u64)>, u64, u64, u64) {
        draw_now(native);
        subscribe_props(seat, native);
        for network in ["a", "b", "c"] {
            nudge(seat, on_network(network), native);
            draw_now(native);
        }
        // two wakes before one draw: one ticks, the other waits for it
        nudge(seat, on_network("d"), native);
        nudge(seat, on_network("e"), native);
        draw_now(native);
        draw_now(native);
        (
            root.read_with(native, |root, _| root.drawn.clone()),
            turns_of(seat, native),
            ticks_of(seat, native),
            renders_of(program),
        )
    }
    // (drawn (ticks, frame_rev) per draw, turns, ticks, renders) on dev
    const DEV: ([(u64, u64); 12], u64, u64, u64) = (
        [
            (1, 1),
            (1, 1),
            (2, 2),
            (2, 2),
            (3, 3),
            (3, 3),
            (4, 4),
            (4, 4),
            (5, 5),
            (6, 6),
            (6, 6),
            (6, 6),
        ],
        6,
        6,
        6,
    );
    let dev = (DEV.0.to_vec(), DEV.1, DEV.2, DEV.3);
    let _on = crate::perf::on_for_test();
    let (seat, root, mut native, pump) = deferred(&network, cx, "order-on-deferred", &five_trees());
    let at_once = script("order-on-deferred", &seat, &root, &mut native);
    assert_eq!(pump.held(), 0);
    let wasmtime = {
        let (seat, root, mut native) =
            on_wasmtime(&network, cx, "order-on-wasmtime", &five_trees());
        script("order-on-wasmtime", &seat, &root, &mut native)
    };
    assert_eq!(wasmtime, dev, "the in-place order moved from dev's");
    assert_eq!(at_once, dev, "answers landing at once moved the order");
}

/// On the desktop a tick lands inside the turn that began it
/// (`landed_now`): the turn takes its frame in before it returns, and
/// nothing is left in flight for a later poll.
#[gpui_kit::test]
fn a_desktop_tick_lands_inside_its_turn(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "desktop-inside-turn";
    crate::runtime::seat_ticking_for_test(&network, PROGRAM, 320, &five_trees());
    let (seat, _, mut native) = open(&network, cx, PROGRAM, false);
    draw_now(&mut native);
    let mounted = mounted_of(&seat, &native);
    let ticks = ticks_of(&seat, &native);
    native.update(|_, cx| {
        match &mut mounted.lock().unwrap().slot {
            Slot::Ready(view) => view.pending.push(wire::Event::Theme {
                dark: true,
                colours: Vec::new(),
                strong: None,
            }),
            _ => panic!("not seated"),
        }
        seat.update(cx, |seat, cx| seat.turn(cx));
        assert!(
            !seat.read(cx).in_flight(),
            "the frame did not land inside its turn"
        );
    });
    assert_eq!(ticks_of(&seat, &native), ticks + 1);
}

/// A seat of `program` placed by the session's `Seats` in a window of its
/// own, its view answering `frames` in order on a [`DeferredRunner`]: the
/// door's `settle` is then `Seats::settle`, as the shell's door has it.
#[cfg(feature = "door")]
fn placed_by_seats(
    network: &std::sync::Arc<crate::runtime::Network>,
    cx: &mut TestAppContext,
    program: &'static str,
    frames: &[wire::Frame],
) -> (
    Entity<crate::session::Seats>,
    Entity<Seat>,
    VisualTestContext,
    Pump,
) {
    let runner = DeferredRunner::default();
    let pump = runner.pump.clone();
    let runner: Arc<dyn ViewRunner> = Arc::new(runner);
    crate::runtime::seat_ticking_on_for_test(&runner, network, program, 320, frames);
    let seats = cx.update(|cx| {
        gpui_kit::init(cx);
        crate::session::Shared::for_test_on(network.clone(), Default::default(), cx).seats
    });
    let pane = instance();
    let placing = seats.clone();
    let window = cx.open_window(size(px(400.), px(300.)), |window, cx| {
        let place = (
            program,
            Some((window.window_handle(), Some((400., 300.)), true)),
            crate::runtime::Placed::default(),
        );
        placing.update(cx, |seats, cx| {
            seats.place(std::collections::BTreeMap::from([(pane, place)]), cx)
        });
        let seat = placing.read(cx).seat(pane).expect("placed");
        Root {
            seat: seat.clone(),
            selection_layer: false,
            drawn: Vec::new(),
            _watch: [
                cx.observe(&seat, |_, _, cx| cx.notify()),
                cx.observe_window_draws(window, |root: &mut Root, _, cx| root.drew(cx)),
            ],
        }
    });
    let seat = window
        .root(cx)
        .unwrap()
        .read_with(cx, |root, _| root.seat.clone());
    let native = VisualTestContext::from_window(window.into(), cx);
    native.run_until_parked();
    (seats, seat, native, pump)
}

#[cfg(feature = "door")]
async fn door_settles(
    seats: Entity<crate::session::Seats>,
    window: gpui_kit::AnyWindowHandle,
    until: Option<std::time::Instant>,
    cx: &mut gpui_kit::AsyncApp,
) {
    let working_seats = seats.clone();
    let settle = move |cx: &mut gpui_kit::App| seats.update(cx, |seats, cx| seats.settle(cx));
    let key = crate::runtime::WindowKey(window.window_id().as_u64());
    let door = crate::ax::Door {
        windows: &|_| vec![("1".into(), key, window)],
        settle: &settle,
        keep: &|_, _| None,
        chords: &|_| Vec::new(),
        views: &|_| Vec::new(),
        reach: &|_| Some(Default::default()),
        stopped: &|_| Vec::new(),
        working: &|cx| working_seats.read(cx).working(cx),
    };
    crate::ax::settled(&door, until, cx).await;
}

/// The AX door's reads park while a seat's tick is in flight (the session's
/// `Seats::settle` says not every tick landed) and go on once the frame
/// lands, on the polls `/wait` parks on; a read whose client's deadline
/// passed goes on with the tick still out.
#[cfg(feature = "door")]
#[gpui_kit::test]
fn the_doors_settle_parks_a_read_until_the_frame_lands(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "deferred-door-settle";
    let (seats, seat, mut native, pump) = placed_by_seats(&network, cx, PROGRAM, &five_trees());
    draw_now(&mut native);
    subscribe_props(&seat, &native);
    pump.hold();
    nudge(&seat, on_network("moved"), &mut native);
    assert!(in_flight(&seat, &native));
    let read = std::rc::Rc::new(std::cell::Cell::new(0));
    for until in [Some(std::time::Instant::now()), None] {
        let done = read.clone();
        let seats = seats.clone();
        let window = native.update(|window, _| window.window_handle());
        native
            .spawn(async move |mut cx| {
                door_settles(seats, window, until, &mut cx).await;
                done.set(done.get() + 1);
            })
            .detach();
    }
    for _ in 0..3 {
        native.executor().advance_clock(Duration::from_millis(100));
        native.run_until_parked();
    }
    assert_eq!(
        read.get(),
        1,
        "the read past its client's deadline went on; the other waits"
    );
    assert!(in_flight(&seat, &native));
    assert_eq!(pump.release_all(), 1);
    native.run_until_parked();
    native.executor().advance_clock(Duration::from_millis(100));
    native.run_until_parked();
    assert_eq!(
        read.get(),
        2,
        "the read stayed parked after the frame landed"
    );
    assert_eq!(ticks_of(&seat, &native), 2);
}

/// A frame that lands after `hide` is kept on the view (its tick counted,
/// its tree taken in) and never drawn: the tree the pane last drew stays,
/// and no turn follows.
#[gpui_kit::test]
fn a_landing_after_hide_is_kept_not_drawn(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "deferred-hide";
    let _on = crate::perf::on_for_test();
    let (seat, _, mut native, pump) = deferred(&network, cx, PROGRAM, &five_trees());
    draw_now(&mut native);
    subscribe_props(&seat, &native);
    pump.hold();
    nudge(&seat, on_network("moved"), &mut native);
    assert!(in_flight(&seat, &native));
    let renders = renders_of(PROGRAM);
    let turns = turns_of(&seat, &native);
    let rev = frame_rev_of(&seat, &native);
    let tree = seat.read_with(&native, |seat, _| seat.tree());
    let intents = native.update(|_, cx| seat.update(cx, |seat, cx| seat.hide(cx)));
    assert!(intents.is_empty());
    assert_eq!(pump.release_all(), 1);
    draw_now(&mut native);
    draw_now(&mut native);
    assert_eq!(ticks_of(&seat, &native), 2, "the landed frame was not kept");
    assert!(
        frame_rev_of(&seat, &native) > rev,
        "the landed tree was not taken in"
    );
    assert_eq!(
        renders_of(PROGRAM),
        renders,
        "a frame landing after hide was drawn"
    );
    assert_eq!(
        seat.read_with(&native, |seat, _| seat.tree())
            .map(|tree| tree.entity_id()),
        tree.map(|tree| tree.entity_id()),
        "the hidden seat mounted a new tree"
    );
    nudge(&seat, on_network("again"), &mut native);
    assert_eq!(turns_of(&seat, &native), turns, "a hidden seat turned");
    assert_eq!(pump.held(), 0);
}

/// A deployment swap on a runner that answers later (SPEC §4.6): the seat's
/// thread asks the drawn view for its snapshot, seats the new code,
/// restores it and takes its first frame, each step begun only once the
/// one before landed. Meanwhile the drawn view is not turned (a turn asked
/// for waits), its tree stays up, and the AX door parks; the new tree is
/// drawn once the last answer lands.
#[gpui_kit::test]
fn the_hot_swap_sequence_lands_in_order(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    use super::first_frame_tests::frames_wat;
    const PROGRAM: &str = "deferred-swap";
    let _on = crate::perf::on_for_test();
    let runner = DeferredRunner::default();
    let pump = runner.pump.clone();
    let runner: Arc<dyn ViewRunner> = Arc::new(runner);
    let old = crate::runtime::view::prepared_on_for_test(&runner, frames_wat(&[keyed("old")]));
    crate::runtime::seat_code_on_for_test(&runner, &network, PROGRAM, 320, old);
    let (seat, root, mut native) = open(&network, cx, PROGRAM, false);
    draw_now(&mut native);
    subscribe_props(&seat, &native);
    let mounted = mounted_of(&seat, &native);
    let alive = match &mounted.lock().unwrap().slot {
        Slot::Ready(view) => view.alive.clone(),
        _ => panic!("not seated"),
    };
    let tree = seat.read_with(&native, |seat, _| seat.tree().map(|tree| tree.entity_id()));
    let renders = renders_of(PROGRAM);
    let turns = turns_of(&seat, &native);
    // a new deployment's code, prepared on the same runner and parked as
    // a load parks it
    let new = crate::runtime::view::prepared_on_for_test(&runner, frames_wat(&[keyed("new")]));
    pump.hold();
    park_swap(&network, &mounted, PROGRAM, &runner, new);
    native.run_until_parked();
    let started = turns_of(&seat, &native);
    assert_eq!(
        started,
        turns + 1,
        "the parked swap's wake turned the seat once"
    );
    for step in ["Snapshot", "Seated", "Restored", "Frame"] {
        assert_eq!(
            pump.held_kinds(),
            [step],
            "one call out at a time, in order"
        );
        assert!(in_flight(&seat, &native), "{step}: the door parks");
        assert!(
            matches!(&mounted.lock().unwrap().slot, Slot::Ready(view) if Arc::ptr_eq(&view.alive, &alive)),
            "{step}: the drawn view keeps its seat"
        );
        assert_eq!(
            seat.read_with(&native, |seat, _| seat.tree().map(|tree| tree.entity_id())),
            tree,
            "{step}: the drawn tree stays up"
        );
        assert_eq!(renders_of(PROGRAM), renders, "{step}: nothing drew");
        // a turn asked for meanwhile waits for the swap
        nudge(&seat, on_network(step), &mut native);
        assert_eq!(
            turns_of(&seat, &native),
            started,
            "{step}: the drawn view turned"
        );
        assert!(pump.release_next());
        native.run_until_parked();
    }
    // what the new view asks after its first frame lands as it comes
    pump.at_once();
    pump.release_all();
    draw_now(&mut native);
    assert!(!in_flight(&seat, &native));
    let locked = mounted.lock().unwrap();
    let Slot::Ready(fresh) = &locked.slot else {
        panic!("not seated");
    };
    assert!(
        !Arc::ptr_eq(&fresh.alive, &alive),
        "the new code took the seat"
    );
    assert!(locked.swap.is_none() && locked.step.is_none() && locked.retry.is_none());
    drop(locked);
    assert!(renders_of(PROGRAM) > renders, "the new tree was drawn");
    let (ticks, rev) = *root
        .read_with(&native, |root, _| root.drawn.clone())
        .last()
        .unwrap();
    assert_eq!(
        rev,
        frame_rev_of(&seat, &native),
        "the window drew the new view's tree"
    );
    assert!(ticks >= 1);
    assert_eq!(pump.held(), 0);
}

/// Parks a swap of `program`'s drawn view to the code `new`, prepared on
/// `runner`, on its seat as a load parks it (`Loaded::Swap`).
fn park_swap(
    network: &std::sync::Arc<crate::runtime::Network>,
    mounted: &Arc<Mutex<Mounted>>,
    program: &'static str,
    runner: &Arc<dyn ViewRunner>,
    new: [u8; 32],
) {
    let generation = mounted.lock().unwrap().start();
    // read before the load: its install reads the connection too
    let asked_of = network.connection.lock().unwrap().clone();
    Load {
        program,
        seat: mounted.clone(),
        generation,
        asked_of,
        code: Some((::abi::BlobId::Sha256([9; 32]), false)),
    }
    .land(|load, _| {
        let mut code = ViewCode::for_test("", "", 320);
        code.runner = runner.clone();
        code.hash = new;
        Ok(Loaded::Swap {
            code,
            shown: load.program.into(),
        })
    });
}

/// The drawn view of a seated swap, on [`DeferredRunner`] answering at
/// once: the seat, its window, its registry entry, the pump, the runner,
/// and the drawn instance's `alive`.
#[allow(clippy::type_complexity)]
fn swappable(
    network: &std::sync::Arc<crate::runtime::Network>,
    cx: &mut TestAppContext,
    program: &'static str,
) -> (
    Entity<Seat>,
    VisualTestContext,
    Arc<Mutex<Mounted>>,
    Pump,
    Arc<dyn ViewRunner>,
    Arc<()>,
) {
    use super::first_frame_tests::frames_wat;
    let runner = DeferredRunner::default();
    let pump = runner.pump.clone();
    let runner: Arc<dyn ViewRunner> = Arc::new(runner);
    let old = crate::runtime::view::prepared_on_for_test(&runner, frames_wat(&[keyed("old")]));
    crate::runtime::seat_code_on_for_test(&runner, network, program, 320, old);
    let (seat, _, mut native) = open(network, cx, program, false);
    draw_now(&mut native);
    let mounted = mounted_of(&seat, &native);
    let alive = match &mounted.lock().unwrap().slot {
        Slot::Ready(view) => view.alive.clone(),
        _ => panic!("not seated"),
    };
    (seat, native, mounted, pump, runner, alive)
}

/// One call in flight per instance: a swap whose task first runs after a
/// tree event already began a tick on the drawn view waits for that tick's
/// frame, and the turn the frame finishes runs it then. Without the wait
/// the swap asked the same instance for its snapshot with the tick out,
/// the tick took the snapshot's answer, and the view stopped.
#[gpui_kit::test]
fn a_swap_waits_for_a_tick_in_flight_on_the_drawn_view(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    use super::first_frame_tests::frames_wat;
    const PROGRAM: &str = "deferred-swap-after-tick";
    let (seat, mut native, mounted, pump, runner, alive) = swappable(&network, cx, PROGRAM);
    let new = crate::runtime::view::prepared_on_for_test(&runner, frames_wat(&[keyed("new")]));
    native.update(|_, cx| {
        pump.hold();
        park_swap(&network, &mounted, PROGRAM, &runner, new);
        // a turn finds the swap parked and the view settled: `swap_in` is
        // spawned, and has not run yet
        seat.update(cx, |seat, cx| seat.turn(cx));
        // a tree event, as the tree's subscription delivers it, and the turn
        // it asks for, before `swap_in` first runs: a tick begins
        match &mut mounted.lock().unwrap().slot {
            Slot::Ready(view) => view.pending.push(wire::Event::Theme {
                dark: true,
                colours: Vec::new(),
                strong: None,
            }),
            _ => panic!("not seated"),
        }
        seat.update(cx, |seat, cx| seat.turn(cx));
    });
    native.run_until_parked();
    assert_eq!(
        pump.held_kinds(),
        ["Frame"],
        "one call in flight on the drawn instance"
    );
    {
        let locked = mounted.lock().unwrap();
        assert!(
            locked.swap.is_some() && locked.step.is_none(),
            "the swap waits, parked"
        );
    }
    pump.at_once();
    assert_eq!(pump.release_all(), 1);
    native.run_until_parked();
    draw_now(&mut native);
    let locked = mounted.lock().unwrap();
    let Slot::Ready(fresh) = &locked.slot else {
        panic!("not seated");
    };
    assert!(
        !Arc::ptr_eq(&fresh.alive, &alive),
        "the new code took the seat once the tick landed"
    );
    assert_eq!(fresh.fault, None);
    assert!(locked.swap.is_none() && locked.step.is_none() && locked.retry.is_none());
}

fn drawn_view(mounted: &Arc<Mutex<Mounted>>) -> Arc<()> {
    match &mounted.lock().unwrap().slot {
        Slot::Ready(view) => view.alive.clone(),
        _ => panic!("not seated"),
    }
}

fn seated_as_a_load_seats_it(mounted: &Arc<Mutex<Mounted>>) -> [u8; 32] {
    match &mut mounted.lock().unwrap().slot {
        Slot::Ready(view) => {
            let code = view.code_hash_for_test();
            view.deployed(code);
            code
        }
        _ => panic!("not seated"),
    }
}

#[gpui_kit::test]
fn a_view_starts_over_once_it_heard_what_it_asked_and_other_code_waits_for_nothing(
    cx: &mut TestAppContext,
) {
    let network = crate::runtime::Network::new();
    use super::first_frame_tests::frames_wat;
    const PROGRAM: &str = "over-again-later";
    let (_seat, mut native, mounted, pump, runner, alive) = swappable(&network, cx, PROGRAM);
    let same = seated_as_a_load_seats_it(&mounted);
    let asks = || match &mut mounted.lock().unwrap().slot {
        Slot::Ready(view) => crate::runtime::kernel::asked_for_test(view, 90),
        _ => panic!("not seated"),
    };
    let answer = asks();
    park_swap(&network, &mounted, PROGRAM, &runner, same);
    native.run_until_parked();
    draw_now(&mut native);
    assert!(Arc::ptr_eq(&drawn_view(&mounted), &alive));
    assert!(mounted.lock().unwrap().swap.is_some(), "it does not wait");
    pump.hold();
    answer(Ok(Vec::new()));
    native.run_until_parked();
    assert_eq!(pump.held_kinds(), ["Frame"], "it is ticked first");
    match &mounted.lock().unwrap().slot {
        Slot::Ready(view) => {
            let last = view.ticked_with.last().expect("ticked");
            let heard = |event: &wire::Event| matches!(event, wire::Event::Response { id: 90, .. });
            assert!(Arc::ptr_eq(&view.alive, &alive));
            assert!(last.iter().any(heard), "the answer was not heard");
        }
        _ => panic!("not seated"),
    }
    pump.at_once();
    pump.release_all();
    native.run_until_parked();
    draw_now(&mut native);
    let over_again = drawn_view(&mounted);
    assert!(!Arc::ptr_eq(&over_again, &alive), "it did not start over");
    let _unanswered = asks();
    let new = crate::runtime::view::prepared_on_for_test(&runner, frames_wat(&[keyed("new")]));
    park_swap(&network, &mounted, PROGRAM, &runner, new);
    native.run_until_parked();
    draw_now(&mut native);
    assert!(!Arc::ptr_eq(&drawn_view(&mounted), &over_again));
    let locked = mounted.lock().unwrap();
    assert!(locked.swap.is_none() && locked.step.is_none() && locked.retry.is_none());
}

#[gpui_kit::test]
fn a_view_in_a_call_does_not_start_over(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    cx.executor().allow_parking();
    use super::first_frame_tests::frames_wat;
    const PROGRAM: &str = "over-again-in-a-call";
    let runner: Arc<dyn ViewRunner> = Arc::new(DeferredRunner::default());
    let code = crate::runtime::view::prepared_on_for_test(&runner, frames_wat(&[in_a_call()]));
    crate::runtime::seat_code_on_for_test(&runner, &network, PROGRAM, 320, code);
    let live = [wire::methods::Capability::Live];
    crate::runtime::declare_for_test(&network, PROGRAM, &live);
    let (seat, _, mut native) = open(&network, cx, PROGRAM, false);
    draw_now(&mut native);
    let mounted = mounted_of(&seat, &native);
    let alive = drawn_view(&mounted);
    let same = seated_as_a_load_seats_it(&mounted);
    park_swap(&network, &mounted, PROGRAM, &runner, same);
    native.run_until_parked();
    draw_now(&mut native);
    assert!(Arc::ptr_eq(&drawn_view(&mounted), &alive), "the call ended");
    assert!(mounted.lock().unwrap().swap.is_some());
}

/// The page dies while the swap's snapshot is out (SPEC §6.5): the
/// replacement goes on from the state last kept of the view, so newer code
/// never waits on a view that cannot answer.
#[gpui_kit::test]
fn a_death_under_the_swaps_snapshot_swaps_from_the_state_last_kept(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    use super::first_frame_tests::frames_wat;
    const PROGRAM: &str = "deferred-swap-death";
    crate::contract::testing::revives_for_test(true);
    let (_seat, mut native, mounted, pump, runner, _) = swappable(&network, cx, PROGRAM);
    let new = crate::runtime::view::prepared_on_for_test(&runner, frames_wat(&[keyed("new")]));
    match &mut mounted.lock().unwrap().slot {
        Slot::Ready(view) => view.kept.as_mut().expect("kept").snapshot = Some(vec![0]),
        _ => panic!("not seated"),
    }
    pump.hold();
    park_swap(&network, &mounted, PROGRAM, &runner, new);
    native.run_until_parked();
    assert_eq!(pump.held_kinds(), ["Snapshot"]);
    assert_eq!(pump.die(), 1);
    pump.hold();
    let mut asked = Vec::new();
    native.run_until_parked();
    while let Some(kind) = pump.held_kinds().first().cloned() {
        asked.push(kind);
        assert!(pump.release_next());
        native.run_until_parked();
    }
    draw_now(&mut native);
    crate::contract::testing::revives_for_test(false);
    assert!(
        asked.starts_with(&["Seated".into(), "Restored".into()]),
        "{asked:?}"
    );
    let locked = mounted.lock().unwrap();
    let Slot::Ready(view) = &locked.slot else {
        panic!("not seated");
    };
    assert_eq!(view.code_hash_for_test(), new);
    assert_eq!(view.fault, None);
    assert!(locked.swap.is_none() && locked.step.is_none() && locked.retry.is_none());
}

/// One tick of the drawn view on `seat` (a tree event, a turn), its answer
/// held and seen, then landed: what the instance answered, by kind.
fn next_tick_kinds(
    seat: &Entity<Seat>,
    mounted: &Arc<Mutex<Mounted>>,
    pump: &Pump,
    native: &mut VisualTestContext,
) -> Vec<String> {
    pump.hold();
    native.update(|_, cx| {
        match &mut mounted.lock().unwrap().slot {
            Slot::Ready(view) => view.pending.push(wire::Event::Theme {
                dark: true,
                colours: Vec::new(),
                strong: None,
            }),
            _ => panic!("not seated"),
        }
        seat.update(cx, |seat, cx| seat.turn(cx));
    });
    native.run_until_parked();
    let kinds = pump.held_kinds();
    pump.at_once();
    pump.release_all();
    native.run_until_parked();
    kinds
}

/// The page dies under the swap's restore, the state taken and in hand
/// (SPEC §6.5): the swap fails, as at the snapshot, and the drawn view
/// keeps its seat and its state; the new instance is not started clean
/// in its place.
#[gpui_kit::test]
fn a_death_under_the_swaps_restore_fails_only_the_swap(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    use super::first_frame_tests::frames_wat;
    const PROGRAM: &str = "deferred-swap-restore-death";
    crate::contract::testing::revives_for_test(true);
    let (seat, mut native, mounted, pump, runner, alive) = swappable(&network, cx, PROGRAM);
    let new = crate::runtime::view::prepared_on_for_test(&runner, frames_wat(&[keyed("new")]));
    pump.hold();
    park_swap(&network, &mounted, PROGRAM, &runner, new);
    for step in ["Snapshot", "Seated"] {
        native.run_until_parked();
        assert_eq!(pump.held_kinds(), [step]);
        assert!(pump.release_next());
    }
    native.run_until_parked();
    assert_eq!(pump.held_kinds(), ["Restored"]);
    assert_eq!(pump.die(), 1);
    native.run_until_parked();
    draw_now(&mut native);
    crate::contract::testing::revives_for_test(false);
    {
        let locked = mounted.lock().unwrap();
        let Slot::Ready(view) = &locked.slot else {
            panic!("not seated");
        };
        assert!(
            Arc::ptr_eq(&view.alive, &alive),
            "a replacement started clean took the seat: the state is lost"
        );
        assert_eq!(view.fault, None);
        assert!(locked.retry.is_some() && locked.swap.is_none() && locked.step.is_none());
    }
    assert_eq!(
        next_tick_kinds(&seat, &mounted, &pump, &mut native),
        ["Frame"],
        "the drawn view's own page is alive"
    );
}

/// The frames view of `five_trees`, its `snapshot` always refusing (the
/// view's own word: it has work in hand, a write in flight).
fn refusing_frames_wat() -> String {
    use super::first_frame_tests::frames_wat;
    let wat = frames_wat(&five_trees());
    let answer = format!("i64.const {}", wire::abi::pack(32, 2));
    assert!(wat.contains(&answer));
    wat.replace(
        "(i32.store8 (i32.const 33) (global.get $n))",
        "(i32.store8 (i32.const 32) (i32.const 1))",
    )
    .replace(&answer, &format!("i64.const {}", wire::abi::pack(32, 1)))
}

/// A kept snapshot the view refuses (its own word, while work is in hand)
/// is asked again after the next tick, not at once: the turn its refusal
/// wakes asks nothing, and the main thread is not kept busy asking.
#[gpui_kit::test]
fn a_refused_kept_snapshot_is_asked_again_after_a_tick(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "deferred-keep-refused";
    crate::contract::testing::revives_for_test(true);
    let runner = DeferredRunner::default();
    let pump = runner.pump.clone();
    let runner: Arc<dyn ViewRunner> = Arc::new(runner);
    let code = crate::runtime::view::prepared_on_for_test(&runner, refusing_frames_wat());
    crate::runtime::seat_code_on_for_test(&runner, &network, PROGRAM, 320, code);
    let (seat, _, mut native) = open(&network, cx, PROGRAM, false);
    draw_now(&mut native);
    let mounted = mounted_of(&seat, &native);
    pump.hold();
    presses(&seat, &mut native);
    assert_eq!(pump.held_kinds(), ["Frame"]);
    assert!(pump.release_next());
    draw_now(&mut native);
    assert_eq!(pump.held_kinds(), ["SnapshotRefused"]);
    assert!(pump.release_next());
    native.run_until_parked();
    assert_eq!(pump.held(), 0, "a refused snapshot was asked again at once");
    // a tick: due again after it
    native.update(|_, cx| {
        match &mut mounted.lock().unwrap().slot {
            Slot::Ready(view) => view.pending.push(wire::Event::Theme {
                dark: true,
                colours: Vec::new(),
                strong: None,
            }),
            _ => panic!("not seated"),
        }
        seat.update(cx, |seat, cx| seat.turn(cx));
    });
    native.run_until_parked();
    assert_eq!(pump.held_kinds(), ["Frame"]);
    assert!(pump.release_next());
    native.run_until_parked();
    assert_eq!(
        pump.held_kinds(),
        ["SnapshotRefused"],
        "asked after the tick"
    );
    crate::contract::testing::revives_for_test(false);
    pump.at_once();
    pump.release_all();
    native.run_until_parked();
}

/// The page dies under a kept snapshot (SPEC §6.5): the death is taken up
/// where it lands as a swap is, a new instance of the same code (inited, no
/// snapshot having been kept yet) drawing its first tree, and the dead page
/// is not asked again; the next tick goes to the new page.
#[gpui_kit::test]
fn a_death_under_a_kept_snapshot_is_taken_up_where_it_lands(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    use super::first_frame_tests::frames_wat;
    const PROGRAM: &str = "deferred-keep-death";
    crate::contract::testing::revives_for_test(true);
    let runner = DeferredRunner::default();
    let pump = runner.pump.clone();
    let runner: Arc<dyn ViewRunner> = Arc::new(runner);
    let code = crate::runtime::view::prepared_on_for_test(&runner, frames_wat(&five_trees()));
    crate::runtime::seat_code_on_for_test(&runner, &network, PROGRAM, 320, code);
    let (seat, _, mut native) = open(&network, cx, PROGRAM, false);
    draw_now(&mut native);
    subscribe_props(&seat, &native);
    for network in ["a", "b"] {
        nudge(&seat, on_network(network), &mut native);
        draw_now(&mut native);
    }
    let mounted = mounted_of(&seat, &native);
    pump.hold();
    presses(&seat, &mut native);
    lands_and_is_kept(&pump, &mut native, "a press");
    // the revive's calls land at once; anything after it is held, and seen
    assert_eq!(pump.die(), 1);
    native.run_until_parked();
    pump.hold();
    native.run_until_parked();
    assert_eq!(pump.held(), 0, "the dead page was asked again");
    {
        let locked = mounted.lock().unwrap();
        let Slot::Ready(view) = &locked.slot else {
            panic!("not seated");
        };
        assert!(view.fault.is_none() && !view.ticking() && locked.step.is_none());
        assert_eq!(view.ticks, 1, "the revived page drew its first tree");
    }
    pump.at_once();
    assert_eq!(
        next_tick_kinds(&seat, &mounted, &pump, &mut native),
        ["Frame"],
        "the next tick went into the dead page"
    );
    let locked = mounted.lock().unwrap();
    let Slot::Ready(view) = &locked.slot else {
        panic!("not seated");
    };
    crate::contract::testing::revives_for_test(false);
    assert_eq!(view.fault, None);
    assert_eq!(view.ticks, 2);
    assert_eq!(
        wire::encode(&view.root().cloned()),
        wire::encode(&keyed("two").root),
        "the revived view started from init: its second tick draws the second tree"
    );
}

/// The page dies under a kept snapshot after the app went to the
/// background (SPEC §4.3, §6.5): no call is begun there; the death waits
/// on the view, no fault of its own, and the turn in front again takes it
/// up on a new page before the view's next tick.
#[gpui_kit::test]
fn a_death_in_the_background_under_a_kept_snapshot_is_taken_up_in_front(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    use super::first_frame_tests::frames_wat;
    const PROGRAM: &str = "deferred-keep-death-background";
    crate::contract::testing::revives_for_test(true);
    let runner = DeferredRunner::default();
    let pump = runner.pump.clone();
    let runner: Arc<dyn ViewRunner> = Arc::new(runner);
    let code = crate::runtime::view::prepared_on_for_test(&runner, frames_wat(&five_trees()));
    crate::runtime::seat_code_on_for_test(&runner, &network, PROGRAM, 320, code);
    let (seat, _, mut native) = open(&network, cx, PROGRAM, false);
    draw_now(&mut native);
    subscribe_props(&seat, &native);
    for network in ["a", "b"] {
        nudge(&seat, on_network(network), &mut native);
        draw_now(&mut native);
    }
    let mounted = mounted_of(&seat, &native);
    pump.hold();
    presses(&seat, &mut native);
    lands_and_is_kept(&pump, &mut native, "a press");
    native.update(|_, cx| cx.set_global(crate::runtime::Backgrounded(true)));
    native.run_until_parked();
    assert_eq!(pump.die(), 1);
    // anything begun from now on is held, and seen
    pump.hold();
    native.run_until_parked();
    assert_eq!(pump.held(), 0, "a revive began calls in the background");
    {
        let locked = mounted.lock().unwrap();
        let Slot::Ready(view) = &locked.slot else {
            panic!("not seated");
        };
        assert!(view.fault.is_none() && !view.ticking() && locked.step.is_none());
        assert!(view.parked.is_some(), "the death waits on the view");
    }
    native.update(|_, cx| cx.set_global(crate::runtime::Backgrounded(false)));
    native.run_until_parked();
    assert_eq!(
        pump.held_kinds(),
        ["Seated"],
        "the turn in front takes the death up on a new page"
    );
    pump.at_once();
    pump.release_all();
    native.run_until_parked();
    draw_now(&mut native);
    {
        let locked = mounted.lock().unwrap();
        let Slot::Ready(view) = &locked.slot else {
            panic!("not seated");
        };
        assert!(view.fault.is_none() && view.parked.is_none() && locked.step.is_none());
        assert_eq!(view.ticks, 1, "the revived page drew its first tree");
    }
    assert_eq!(
        next_tick_kinds(&seat, &mounted, &pump, &mut native),
        ["Frame"],
        "the next tick went into the dead page"
    );
    crate::contract::testing::revives_for_test(false);
    let locked = mounted.lock().unwrap();
    let Slot::Ready(view) = &locked.slot else {
        panic!("not seated");
    };
    assert_eq!(view.ticks, 2);
    assert_eq!(
        wire::encode(&view.root().cloned()),
        wire::encode(&keyed("two").root),
        "the revived view started from init: its second tick draws the second tree"
    );
}

/// A seat whose view hears routes, sent to `room/one` with the tick that tells it held: at that tick, or later, the
/// app learns that iOS ended the views' page while it was behind.
struct Sent {
    seat: Entity<Seat>,
    native: VisualTestContext,
    mounted: Arc<Mutex<Mounted>>,
    pump: Pump,
}

impl Sent {
    fn off(
        network: &Arc<crate::runtime::Network>,
        cx: &mut TestAppContext,
        program: &'static str,
    ) -> Self {
        crate::contract::testing::revives_for_test(true);
        use super::first_frame_tests::hearing_routes;
        let frames = [
            hearing_routes(keyed("home")),
            keyed("room"),
            hearing_routes(keyed("again")),
        ];
        let pump = answers_in_order(network, program, &frames);
        crate::runtime::declare_for_test(network, program, &[wire::methods::Capability::Host]);
        let (seat, _, mut native) = open(network, cx, program, false);
        draw_now(&mut native);
        let mounted = mounted_of(&seat, &native);
        pump.hold();
        let instance = seat.read_with(&native, |seat, _| seat.instance());
        crate::runtime::route_to(network, program, instance, "room/one".into());
        native.run_until_parked();
        assert_eq!(pump.held_kinds(), ["Frame"], "it was not told where to go");
        Sent {
            seat,
            native,
            mounted,
            pump,
        }
    }

    /// The page dies, and a new one takes the view up: the places it was told to go to since.
    fn dies_and_hears(mut self) -> Vec<String> {
        self.dies_and_is_taken_up();
        self.heard()
    }

    fn dies_and_is_taken_up(&mut self) {
        let dead = drawn_view(&self.mounted);
        assert_eq!(self.pump.die(), 1);
        self.native.run_until_parked();
        for _ in 0..3 {
            self.a_frame_later();
        }
        crate::contract::testing::revives_for_test(false);
        assert!(!Arc::ptr_eq(&drawn_view(&self.mounted), &dead));
    }

    /// The places the view that is drawn was told to go to.
    fn heard(&self) -> Vec<String> {
        let locked = self.mounted.lock().unwrap();
        let Slot::Ready(view) = &locked.slot else {
            panic!("not seated");
        };
        assert_eq!(view.fault, None);
        let place = |event: &wire::Event| match event {
            wire::Event::Response { id: 1, result, .. } => {
                wire::decode::<String>(result.as_ref().ok()?).ok()
            }
            _ => None,
        };
        (view.ticked_with.iter().flatten())
            .filter_map(place)
            .collect()
    }

    /// The page dies, and the view a new one takes up is at the tick that tells it where to go.
    fn dies_and_goes_again(&mut self) {
        let dead = drawn_view(&self.mounted);
        assert_eq!(self.pump.die(), 1);
        self.pump.hold();
        self.native.run_until_parked();
        while Arc::ptr_eq(&drawn_view(&self.mounted), &dead) || self.heard().is_empty() {
            assert!(self.pump.release_next(), "it was not sent there again");
            self.a_frame_later();
        }
    }

    fn a_frame_later(&mut self) {
        draw_now(&mut self.native);
        next_frame(&mut self.native);
    }
}

/// A notice pressed after the app was behind: the page is found dead at the very tick that hands over its place.
#[gpui_kit::test]
fn a_view_that_dies_as_it_is_sent_somewhere_is_sent_there_again(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    let sent = Sent::off(&network, cx, "sent-to-a-dead-page");
    assert_eq!(sent.dies_and_hears(), ["room/one"]);
}

#[gpui_kit::test]
fn a_place_is_kept_as_soon_as_the_view_was_told_and_told_again_until_then(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    let mut sent = Sent::off(&network, cx, "sent-and-not-kept");
    lands_and_is_kept(&sent.pump, &mut sent.native, "a place to go to");
    assert_eq!(sent.dies_and_hears(), ["room/one"]);
}

#[gpui_kit::test]
fn a_place_the_kept_state_knows_is_not_told_twice(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    let mut sent = Sent::off(&network, cx, "sent-and-kept");
    lands_and_is_kept(&sent.pump, &mut sent.native, "a place to go to");
    assert!(sent.pump.release_next());
    sent.native.run_until_parked();
    presses(&sent.seat, &mut sent.native);
    assert_eq!(sent.dies_and_hears(), [""; 0]);
}

/// The view taken up asks for its places with its first tick, and hears of one with the next: what is kept between the
/// two knows nothing of it.
#[gpui_kit::test]
fn a_view_sent_there_again_is_kept_once_it_was_told_with_no_act_of_the_person(
    cx: &mut TestAppContext,
) {
    let network = crate::runtime::Network::new();
    let mut sent = Sent::off(&network, cx, "sent-again-and-kept");
    sent.dies_and_goes_again();
    lands_and_is_kept(&sent.pump, &mut sent.native, "a place told again");
    crate::contract::testing::revives_for_test(false);
}

#[gpui_kit::test]
fn a_newer_link_told_to_the_view_taken_up_is_owed_as_the_first_was(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "sent-twice-and-dies-twice";
    let mut sent = Sent::off(&network, cx, PROGRAM);
    let instance = (sent.seat).read_with(&sent.native, |seat, _| seat.instance());
    crate::runtime::route_to(&network, PROGRAM, instance, "room/two".into());
    sent.dies_and_goes_again();
    assert_eq!(sent.dies_and_hears(), ["room/two"]);
}

/// A page that dies of the place itself would die of it for ever.
#[gpui_kit::test]
fn a_place_that_two_views_died_at_is_not_told_a_third(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    use super::first_frame_tests::{frames_wat, give_wat, hearing_routes, press_retry};
    const PROGRAM: &str = "sent-to-its-death";
    let mut sent = Sent::off(&network, cx, PROGRAM);
    sent.dies_and_goes_again();
    sent.dies_and_is_taken_up();
    assert!(sent.heard().is_empty());

    // The third instance finds another page before a later stop. Try again
    // must not inherit the delivery the first two instances died hearing.
    let instance = sent.seat.read_with(&sent.native, |seat, _| seat.instance());
    {
        let mut mounted = lock(&sent.mounted);
        let Slot::Ready(view) = &mut mounted.slot else {
            panic!("the third instance was not seated");
        };
        view.shows("room/elsewhere".into());
    }
    give_wat(
        &network,
        PROGRAM,
        &frames_wat(&[hearing_routes(keyed("home"))]),
    );
    crate::runtime::fault_for_test(&network, PROGRAM, instance);
    sent.native.run_until_parked();
    draw_now(&mut sent.native);
    press_retry(&mut sent.native);
    assert_eq!(sent.heard(), ["room/elsewhere"]);
}

#[gpui_kit::test]
fn a_newer_link_stands_over_the_place_a_dead_view_was_sent_to(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "sent-twice";
    let sent = Sent::off(&network, cx, PROGRAM);
    let instance = (sent.seat).read_with(&sent.native, |seat, _| seat.instance());
    crate::runtime::route_to(&network, PROGRAM, instance, "room/two".into());
    assert_eq!(sent.dies_and_hears(), ["room/two"]);
}

/// A start a load parked (`Mounted::to_start`) runs on the seat's turn,
/// its answers landing late, as JSC's do (SPEC §4.4): the pane shows its
/// stand-in until the start lands, and a page that dies under the start's
/// `init` ends it Failed, with Retry.
#[gpui_kit::test]
fn a_parked_start_lands_late_and_a_death_under_its_init_fails_it(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    use super::first_frame_tests::frames_wat;
    const PROGRAM: &str = "deferred-start-late";
    let runner = DeferredRunner::default();
    let pump = runner.pump.clone();
    let runner: Arc<dyn ViewRunner> = Arc::new(runner);
    let hash = crate::runtime::view::prepared_on_for_test(&runner, frames_wat(&five_trees()));
    let (seat, _, mut native) = open(&network, cx, PROGRAM, false);
    let mounted = mounted_of(&seat, &native);
    pump.hold();
    {
        let mut locked = lock(&mounted);
        let mut code = ViewCode::for_test("Late", "", 320);
        code.runner = runner.clone();
        code.hash = hash;
        let generation = locked.start();
        locked.slot = Slot::Compiled(code.clone());
        locked.to_start = Some(Box::new(Parked {
            code,
            shown: "Late".into(),
            generation,
            asked_of: network.connection.lock().unwrap().clone(),
            timing: LoadTiming::default(),
        }));
    }
    native.update(|_, cx| seat.update(cx, |seat, cx| seat.turn(cx)));
    native.run_until_parked();
    let loading = |native: &VisualTestContext| {
        seat.read_with(native, |s, _| s.standin().is_some_and(|s| s.loads()))
    };
    assert_eq!(pump.held_kinds(), ["Seated"]);
    assert!(loading(&native), "no stand-in while the seating is out");
    assert!(pump.release_next());
    native.run_until_parked();
    assert_eq!(pump.held_kinds(), ["Inited"]);
    assert!(loading(&native), "no stand-in while the init is out");
    assert!(matches!(lock(&mounted).slot, Slot::Compiled(_)));
    // the page dies under the init
    assert_eq!(pump.die(), 1);
    native.run_until_parked();
    draw_now(&mut native);
    assert!(matches!(lock(&mounted).slot, Slot::Failed(..)));
    let standin = seat.read_with(&native, |s, _| s.standin().cloned());
    assert!(
        standin.as_ref().is_some_and(|s| s.retry && !s.loads()),
        "{standin:?}"
    );
}

/// In the background `hide` begins no call into the view (SPEC §4.3): its
/// last update (the view told it is hidden) is not run.
#[gpui_kit::test]
fn hide_in_the_background_begins_no_tick(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "hide-background";
    let (seat, _, mut native, pump) = deferred(&network, cx, PROGRAM, &five_trees());
    draw_now(&mut native);
    let ticks = ticks_of(&seat, &native);
    pump.hold();
    native.update(|_, cx| cx.set_global(crate::runtime::Backgrounded(true)));
    let intents = native.update(|_, cx| seat.update(cx, |seat, cx| seat.hide(cx)));
    assert!(intents.is_empty());
    assert_eq!(pump.held(), 0, "hide began a tick in the background");
    assert_eq!(ticks_of(&seat, &native), ticks);
}

/// A death in the background is not taken up there (SPEC §4.3: no call
/// into a view is begun): it waits on the view, and the turn in front again
/// takes it up, seating the new instance then.
#[gpui_kit::test]
fn a_death_in_the_background_is_taken_up_in_front(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "background-death";
    crate::contract::testing::revives_for_test(true);
    let (seat, _, mut native, pump) = deferred(&network, cx, PROGRAM, &five_trees());
    draw_now(&mut native);
    subscribe_props(&seat, &native);
    pump.hold();
    nudge(&seat, on_network("moved"), &mut native);
    assert!(in_flight(&seat, &native));
    native.update(|_, cx| cx.set_global(Backgrounded(true)));
    assert_eq!(pump.die(), 1);
    // anything begun from here on is held, and seen
    pump.hold();
    native.run_until_parked();
    assert_eq!(pump.held(), 0, "a call was begun in the background");
    assert!(!in_flight(&seat, &native));
    {
        let mounted = mounted_of(&seat, &native);
        let locked = mounted.lock().unwrap();
        let Slot::Ready(view) = &locked.slot else {
            panic!("not seated");
        };
        assert!(view.fault.is_none() && !view.ticking() && view.parked.is_some());
    }
    pump.at_once();
    native.update(|_, cx| cx.set_global(Backgrounded(false)));
    native.run_until_parked();
    draw_now(&mut native);
    crate::contract::testing::revives_for_test(false);
    assert!(!in_flight(&seat, &native));
    assert_eq!(
        ticks_of(&seat, &native),
        1,
        "the revived page drew its first tree; the tick that died went with its page"
    );
    assert!(
        matches!(&mounted_of(&seat, &native).lock().unwrap().slot, Slot::Ready(view) if view.fault.is_none() && view.parked.is_none()),
        "taken up again in front"
    );
}

/// A view left in front as the app goes to the background hears that it is off screen then, and
/// on screen again in front: both, in that order, on its first tick in front.
#[gpui_kit::test]
fn a_view_in_front_hears_the_app_leave_the_front_and_come_back(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "visible-through-background";
    const VISIBILITY: u64 = 97;
    let (seat, _, mut native, pump) = deferred(&network, cx, PROGRAM, &five_trees());
    pump.at_once();
    draw_now(&mut native);
    {
        let mounted = mounted_of(&seat, &native);
        let mut locked = mounted.lock().unwrap();
        let Slot::Ready(view) = &mut locked.slot else {
            panic!("not seated");
        };
        view.subscribers
            .add(crate::runtime::Topic::Visible, VISIBILITY);
    }
    native.update(|_, cx| cx.set_global(Backgrounded(true)));
    native.run_until_parked();
    assert!(!crate::runtime::visible_for_test(&network, PROGRAM));
    native.update(|_, cx| cx.set_global(Backgrounded(false)));
    native.run_until_parked();
    draw_now(&mut native);
    let heard: Vec<Vec<u8>> = crate::runtime::ticks_for_test(&network, PROGRAM)
        .into_iter()
        .flatten()
        .filter_map(|event| match event {
            wire::Event::Response {
                id: VISIBILITY,
                result: Ok(item),
                ..
            } => Some(item),
            _ => None,
        })
        .collect();
    assert_eq!(heard, [wire::encode(&false), wire::encode(&true)]);
    assert!(crate::runtime::visible_for_test(&network, PROGRAM));
}

#[gpui_kit::test]
fn a_view_in_front_hears_its_window_stop_being_presented_and_come_back(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "visible-through-presentation";
    const VISIBILITY: u64 = 97;
    let (seat, _, mut native, pump) = deferred(&network, cx, PROGRAM, &five_trees());
    pump.at_once();
    draw_now(&mut native);
    {
        let mounted = mounted_of(&seat, &native);
        let mut locked = mounted.lock().unwrap();
        let Slot::Ready(view) = &mut locked.slot else {
            panic!("not seated");
        };
        view.subscribers
            .add(crate::runtime::Topic::Visible, VISIBILITY);
    }
    assert!(crate::runtime::visible_for_test(&network, PROGRAM));
    let not_presented = crate::runtime::Placed {
        hidden: true,
        ..Default::default()
    };
    native.update(|_, cx| seat.update(cx, |seat, cx| seat.set_placed(not_presented, cx)));
    native.run_until_parked();
    assert!(
        !crate::runtime::visible_for_test(&network, PROGRAM),
        "a window not presented shows no view on screen"
    );
    native.update(|_, cx| seat.update(cx, |seat, cx| seat.set_placed(Default::default(), cx)));
    native.run_until_parked();
    draw_now(&mut native);
    let heard: Vec<Vec<u8>> = crate::runtime::ticks_for_test(&network, PROGRAM)
        .into_iter()
        .flatten()
        .filter_map(|event| match event {
            wire::Event::Response {
                id: VISIBILITY,
                result: Ok(item),
                ..
            } => Some(item),
            _ => None,
        })
        .collect();
    assert_eq!(heard, [wire::encode(&false), wire::encode(&true)]);
    assert!(crate::runtime::visible_for_test(&network, PROGRAM));
}

/// The colour of [`pressable`] while it is held.
const HELD: u32 = 0xff0000;

/// [`row`], as large as its pane, that goes to another colour while it is held.
fn pressable() -> wire::Node {
    let timing = wire::Timing {
        duration_ms: 200,
        ..Default::default()
    };
    let motion = wire::Motion {
        press: Some(wire::Press {
            timing,
            ripple: None,
        }),
        ..Default::default()
    };
    wire::Node::Container(view_wire::ContainerNode {
        id: Some(wire::ElementIdWire::Name("pressable".into())),
        style: crate::render::test_style(div().size_full().bg(rgb(ROW)).style().clone()),
        interactivity: Some(Box::new(wire::Interactivity {
            active: Some(crate::render::test_style(
                div().bg(rgb(HELD)).style().clone(),
            )),
            motion: Some(Box::new(motion)),
            ..Default::default()
        })),
        children: vec![],
    })
}

/// Whether the pane is drawn in `colour` once every look has come to where it goes.
fn comes_to(colour: u32, native: &mut VisualTestContext) -> bool {
    fills_after(0, native);
    fills_after(300, native);
    is_painted(colour, native)
}

fn is_painted(colour: u32, native: &mut VisualTestContext) -> bool {
    let colour = rgb(colour);
    let is_it = |fill: gpui_kit::Rgba| {
        let apart = [fill.r - colour.r, fill.g - colour.g, fill.b - colour.b];
        apart.iter().all(|apart| apart.abs() < 0.05)
    };
    native.update(|window, _| {
        let quads = window.painted_quads().into_iter();
        let mut fills = quads.filter_map(|quad| quad.background.as_solid());
        fills.any(|fill| is_it(fill.into()))
    })
}

fn out_of_its_frame(seat: &Entity<Seat>, is_out: bool, native: &mut VisualTestContext) {
    native.update(|_, cx| seat.update(cx, |seat, cx| seat.show_in_its_frame(!is_out, cx)));
    native.run_until_parked();
}

/// A seat out of sight hears no release.
#[gpui_kit::test]
fn a_row_held_as_its_seat_goes_out_of_sight_rests_when_it_is_seen_again(cx: &mut TestAppContext) {
    const PROGRAM: &str = "held-out-of-sight";
    cx.update(gpui_kit::init);
    for goes_out_of_sight in [hidden, out_of_its_frame] {
        let network = crate::runtime::Network::new();
        crate::runtime::seat_drawing_for_test(&network, PROGRAM, 320, pressable());
        let (seat, _, mut native) = another(&network, cx, PROGRAM, false);
        assert!(comes_to(ROW, &mut native));
        let at = gpui_kit::point(px(20.), px(20.));
        native.simulate_mouse_down(at, gpui_kit::MouseButton::Left, Default::default());
        assert!(comes_to(HELD, &mut native));
        goes_out_of_sight(&seat, true, &mut native);
        goes_out_of_sight(&seat, false, &mut native);
        assert!(comes_to(ROW, &mut native), "the row is still held");
    }
}

/// A container of the pane's own holding `count` rows, each of which comes in from [`HELD`] to
/// [`ROW`].
fn coming_in(count: usize) -> wire::Node {
    let pose = wire::Pose {
        style: Some(crate::render::test_style(
            div().bg(rgb(HELD)).style().clone(),
        )),
        ..Default::default()
    };
    let timing = wire::Timing {
        duration_ms: 200,
        ..Default::default()
    };
    let motion = wire::Motion {
        enter: Some(wire::Enter {
            pose,
            timing,
            joining: false,
        }),
        ..Default::default()
    };
    let comes = |at: usize| {
        wire::Node::Container(view_wire::ContainerNode {
            id: Some(wire::ElementIdWire::Name(format!("comes-{at}").into())),
            style: crate::render::test_style(
                div().h(px(24.)).w_full().bg(rgb(ROW)).style().clone(),
            ),
            interactivity: Some(Box::new(wire::Interactivity {
                motion: Some(Box::new(motion.clone())),
                ..Default::default()
            })),
            children: vec![],
        })
    };
    let of_its_own = |name: &str, children| {
        wire::Node::Container(view_wire::ContainerNode {
            id: Some(wire::ElementIdWire::Name(name.into())),
            style: crate::render::test_style(div().size_full().style().clone()),
            interactivity: Default::default(),
            children,
        })
    };
    let list = of_its_own("list", (0..count).map(comes).collect());
    of_its_own("root", vec![list])
}

/// A seat whose view brings one row more at each press, one of them come in and at rest.
fn with_a_row_come_in(
    network: &std::sync::Arc<crate::runtime::Network>,
    cx: &mut TestAppContext,
    program: &'static str,
) -> (Entity<Seat>, VisualTestContext) {
    // the first drawing plays no entrance, so a row comes with the view's next frame
    let frames = [0, 1, 2].map(|count| wire::Frame {
        root: Some(coming_in(count)),
        ..Default::default()
    });
    answers_in_order(network, program, &frames);
    let (seat, _, mut native) = another(network, cx, program, false);
    presses(&seat, &mut native);
    fills_after(0, &mut native);
    assert!(is_painted(HELD, &mut native), "it comes in");
    assert!(comes_to(ROW, &mut native));
    (seat, native)
}

/// A pane behind another tab is not drawn, and what it had played goes with its drawing.
#[gpui_kit::test]
fn what_came_into_a_seat_plays_no_entrance_again_as_it_is_seen_again(cx: &mut TestAppContext) {
    const PROGRAM: &str = "entered-out-of-sight";
    cx.update(gpui_kit::init);
    let network = crate::runtime::Network::new();
    let (seat, mut native) = with_a_row_come_in(&network, cx, PROGRAM);
    hidden(&seat, true, &mut native);
    fills_after(0, &mut native);
    fills_after(0, &mut native);
    hidden(&seat, false, &mut native);
    fills_after(0, &mut native);
    assert!(!is_painted(HELD, &mut native), "it came in again");
    assert!(is_painted(ROW, &mut native), "it stands at once");
}

/// A covered window draws nothing and keeps its drawings, as does a frame scrolled out of sight.
#[gpui_kit::test]
fn a_seat_out_of_sight_that_keeps_its_drawing_plays_what_comes_next(cx: &mut TestAppContext) {
    const PROGRAM: &str = "kept-out-of-sight";
    cx.update(gpui_kit::init);
    let network = crate::runtime::Network::new();
    let (seat, mut native) = with_a_row_come_in(&network, cx, PROGRAM);
    out_of_its_frame(&seat, true, &mut native);
    out_of_its_frame(&seat, false, &mut native);
    presses(&seat, &mut native);
    fills_after(0, &mut native);
    assert!(is_painted(HELD, &mut native), "the new row comes in");
    assert!(comes_to(ROW, &mut native));
}

/// A frame that lands in the background begins nothing after it: no kept
/// snapshot, however due (SPEC §4.3); the turn in front again takes it.
#[gpui_kit::test]
fn a_frame_landing_in_the_background_begins_no_snapshot(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    use super::first_frame_tests::frames_wat;
    const PROGRAM: &str = "background-keep";
    crate::contract::testing::revives_for_test(true);
    let runner = DeferredRunner::default();
    let pump = runner.pump.clone();
    let runner: Arc<dyn ViewRunner> = Arc::new(runner);
    let code = crate::runtime::view::prepared_on_for_test(&runner, frames_wat(&five_trees()));
    crate::runtime::seat_code_on_for_test(&runner, &network, PROGRAM, 320, code);
    let (seat, _, mut native) = open(&network, cx, PROGRAM, false);
    draw_now(&mut native);
    subscribe_props(&seat, &native);
    let mounted = mounted_of(&seat, &native);
    pump.hold();
    // one to keep from here on
    pressed(&mounted);
    nudge(&seat, on_network("moved"), &mut native);
    assert!(in_flight(&seat, &native));
    native.update(|_, cx| cx.set_global(Backgrounded(true)));
    assert!(pump.release_next());
    native.run_until_parked();
    assert!(!in_flight(&seat, &native));
    assert_eq!(pump.held(), 0, "a snapshot was begun in the background");
    native.update(|_, cx| cx.set_global(Backgrounded(false)));
    native.run_until_parked();
    assert_eq!(
        pump.held_kinds(),
        ["Snapshot"],
        "in front, the due snapshot"
    );
    pump.at_once();
    assert_eq!(pump.release_all(), 1);
    native.run_until_parked();
    crate::contract::testing::revives_for_test(false);
}

/// A death `hide`'s last update lands at once, where a snapshot is kept, is
/// no fault of the view's (SPEC §6.5): the update begins no call to take it
/// up again, and it stays on the view, which goes with the seat.
#[gpui_kit::test]
fn a_death_under_hide_is_no_fault_of_the_views(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "hide-death";
    crate::contract::testing::revives_for_test(true);
    let (seat, _, mut native, pump) = deferred(&network, cx, PROGRAM, &five_trees());
    draw_now(&mut native);
    subscribe_props(&seat, &native);
    let mounted = mounted_of(&seat, &native);
    // the props the hidden pane's last update delivers
    mounted.lock().unwrap().props = Some(on_network("last"));
    pump.dying(true);
    let intents = native.update(|_, cx| seat.update(cx, |seat, cx| seat.hide(cx)));
    pump.dying(false);
    crate::contract::testing::revives_for_test(false);
    assert!(intents.is_empty());
    let locked = mounted.lock().unwrap();
    let Slot::Ready(view) = &locked.slot else {
        panic!("not seated");
    };
    assert_eq!(
        view.fault, None,
        "the page's death taken as the view's fault"
    );
    assert!(view.ticking() && view.parked.is_some());
}

/// In the background no seat turns, so no call into a view is begun: the
/// moved props wait, and the seat turns once, delivering them, when the app
/// is in front again (SPEC §4.3).
#[gpui_kit::test]
fn no_seat_turns_in_the_background(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "background-turns";
    crate::runtime::seat_ticking_for_test(&network, PROGRAM, 320, &five_trees());
    let (seat, _, mut native) = open(&network, cx, PROGRAM, false);
    draw_now(&mut native);
    subscribe_props(&seat, &native);
    let (turns, ticks) = (turns_of(&seat, &native), ticks_of(&seat, &native));
    native.update(|_, cx| cx.set_global(Backgrounded(true)));
    nudge(&seat, on_network("moved"), &mut native);
    native.update(|_, cx| seat.update(cx, |seat, cx| seat.turn(cx)));
    native.run_until_parked();
    assert_eq!(
        (turns_of(&seat, &native), ticks_of(&seat, &native)),
        (turns, ticks),
        "a seat turned in the background"
    );
    native.update(|_, cx| cx.set_global(Backgrounded(false)));
    draw_now(&mut native);
    assert_eq!(
        turns_of(&seat, &native),
        turns + 1,
        "one turn in front again"
    );
    assert_eq!(
        ticks_of(&seat, &native),
        ticks + 1,
        "the props it held, delivered"
    );
}

/// The edge swipe let go as Back while another tick is in flight (a JSC
/// page answers later): the frame that tick lands, at the page's depth,
/// is not the view's answer to the Back, so the page stays where the
/// finger left it; the Back's own tick lands the page under, which pops
/// from there, not from the start.
#[gpui_kit::test]
fn a_swipe_let_go_during_a_tick_waits_for_the_backs_own_answer(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    use gpui_kit::test::TestWindowExt as _;
    const PROGRAM: &str = "deferred-swipe-back";
    crate::contract::testing::touch_first_for_test(true);
    let style = crate::render::test_style(div().size_full().style().clone());
    let page = |key: &str, depth: u32| wire::Frame {
        root: Some(wire::Node::Container(view_wire::ContainerNode {
            id: Some(wire::ElementIdWire::Name("view".into())),
            style,
            interactivity: Some(Box::new(wire::Interactivity {
                on_back: (depth > 0).then_some(5),
                ..Default::default()
            })),
            children: vec![wire::Node::Container(view_wire::ContainerNode {
                id: Some(wire::ElementIdWire::Name(key.into())),
                style,
                interactivity: Some(Box::new(wire::Interactivity {
                    page: Some(depth),
                    ..Default::default()
                })),
                children: Vec::new(),
            })],
        })),
        ..Default::default()
    };
    // the root page; the page pushed over it; that page again (the tick
    // in flight); the root page on every tick after (the Back's answer)
    let frames = [
        page("rooms", 0),
        page("room", 1),
        page("room", 1),
        page("rooms", 0),
    ];
    let (seat, _, mut native, pump) = deferred(&network, cx, PROGRAM, &frames);
    draw_now(&mut native);
    subscribe_props(&seat, &native);
    nudge(&seat, on_network("one"), &mut native);
    draw_now(&mut native);
    native.executor().advance_clock(Duration::from_secs(1));
    draw_now(&mut native);
    assert_eq!(ticks_of(&seat, &native), 2, "the page pushed is not on top");
    let tree = seat
        .read_with(&native, |seat, _| seat.tree())
        .expect("a tree");
    let finger = |native: &VisualTestContext| tree.read_with(native, |tree, _| tree.page_finger());
    assert!(
        native.update(|_, cx| tree.update(cx, |tree, cx| {
            tree.hold_page(crate::render::Uncovers::Parent, cx) && tree.drag_page(0.5, 0., cx)
        })),
        "the page did not follow"
    );

    pump.hold();
    nudge(&seat, on_network("two"), &mut native);
    assert!(in_flight(&seat, &native));
    let back = native.update(|_, cx| seat.update(cx, |seat, cx| seat.back(cx)));
    assert_eq!(back, Back::Heard);
    assert!(pump.release_next());
    native.run_until_parked();
    assert_eq!(ticks_of(&seat, &native), 3);
    assert_eq!(
        finger(&native),
        Some((0.5, true)),
        "a frame the Back was not in let the page go"
    );

    // the Back's own tick, begun and held, lands
    pump.at_once();
    pump.release_all();
    draw_now(&mut native);
    draw_now(&mut native);
    assert_eq!(ticks_of(&seat, &native), 4, "the Back's tick did not land");
    assert_eq!(finger(&native), None);
    assert!(tree.read_with(&native, |tree, _| tree.page_moving()));
    let going = native.update(|window, _| {
        let page = crate::render::native_id(&wire::ElementIdWire::Name("room".into()));
        f32::from(window.find(page).bounds().left())
    });
    assert!(
        (going - 200.).abs() < 1.,
        "the pop did not start at the finger: {going}"
    );
    crate::contract::testing::touch_first_for_test(false);
}

fn session(signer: &str) -> Props {
    crate::runtime::props(true, "fake-network#00000000", signer, None, "")
}

fn holding_a_socket(
    seat: &Entity<Seat>,
    cx: &TestAppContext,
) -> tokio::sync::oneshot::Receiver<()> {
    let mounted = mounted_of(seat, cx);
    let mut locked = mounted.lock().unwrap();
    let Slot::Ready(view) = &mut locked.slot else {
        panic!("not seated")
    };
    let mut code = ViewCode::for_test("Keyed", "", 320);
    code.hash = view.code_hash_for_test();
    view.code = Some(code);
    let (held, closed) = tokio::sync::oneshot::channel::<()>();
    crate::runtime::kernel::hold_for_test(view, 7, async move {
        let _held = held;
        std::future::pending::<()>().await
    });
    closed
}

fn alive_of(seat: &Entity<Seat>, cx: &TestAppContext) -> Arc<()> {
    match &mounted_of(seat, cx).lock().unwrap().slot {
        Slot::Ready(view) => view.alive.clone(),
        _ => panic!("not seated"),
    }
}

#[gpui_kit::test]
fn a_key_change_while_a_swap_owns_the_view_starts_the_update(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    use super::first_frame_tests::frames_wat;
    const PROGRAM: &str = "rekey-mid-swap";
    let (seat, mut native, mounted, pump, runner, alive) = swappable(&network, cx, PROGRAM);
    nudge(&seat, session("aa"), &mut native);
    let old = match &mut mounted.lock().unwrap().slot {
        Slot::Ready(view) => {
            let mut code = ViewCode::for_test("", "", 320);
            code.runner = runner.clone();
            code.hash = view.code_hash_for_test();
            view.code = Some(code);
            view.code_hash_for_test()
        }
        _ => panic!("not seated"),
    };
    let new = crate::runtime::view::prepared_on_for_test(&runner, frames_wat(&[keyed("new")]));
    pump.hold();
    park_swap(&network, &mounted, PROGRAM, &runner, new);
    native.run_until_parked();
    assert_eq!(pump.held_kinds(), ["Snapshot"]);
    assert!(
        mounted.lock().unwrap().step.is_some(),
        "the swap owns the view"
    );
    native.update(|_, cx| seat.update(cx, |seat, cx| seat.set_props(session("bb"), cx)));
    pump.at_once();
    pump.release_all();
    native.run_until_parked();
    draw_now(&mut native);
    let locked = mounted.lock().unwrap();
    let Slot::Ready(fresh) = &locked.slot else {
        panic!("not seated");
    };
    assert!(
        !Arc::ptr_eq(&fresh.alive, &alive),
        "the old instance kept the seat"
    );
    assert_ne!(old, new);
    assert_eq!(
        fresh.code_hash_for_test(),
        new,
        "the key change started the old code, not the update"
    );
    assert_eq!(locked.props, Some(session("bb")));
    assert!(locked.swap.is_none() && locked.step.is_none());
}

#[gpui_kit::test]
fn a_key_change_in_the_background_ends_the_old_instance_at_once(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "rekey-background";
    crate::runtime::seat_for_test(&network, PROGRAM, 320);
    let (seat, _, mut native) = open(&network, cx, PROGRAM, false);
    nudge(&seat, session("aa"), &mut native);
    let closed = holding_a_socket(&seat, &native);
    let old = alive_of(&seat, &native);
    native.update(|_, cx| cx.set_global(Backgrounded(true)));
    native.update(|_, cx| seat.update(cx, |seat, cx| seat.set_props(session("bb"), cx)));
    assert!(
        matches!(
            mounted_of(&seat, &native).lock().unwrap().slot,
            Slot::Compiled(_)
        ),
        "the old instance runs on in the background"
    );
    assert!(
        futures::executor::block_on(closed).is_err(),
        "the old instance's subscription runs on"
    );
    native.update(|_, cx| cx.set_global(Backgrounded(false)));
    native.run_until_parked();
    draw_now(&mut native);
    let fresh = alive_of(&seat, &native);
    assert!(!Arc::ptr_eq(&fresh, &old), "the old instance came back");
    assert_eq!(
        mounted_of(&seat, &native).lock().unwrap().props,
        Some(session("bb"))
    );
}

#[gpui_kit::test]
fn a_key_change_ends_a_hidden_seats_instance_at_once(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "rekey-hidden";
    crate::runtime::seat_for_test(&network, PROGRAM, 320);
    let (seat, _, mut native) = open(&network, cx, PROGRAM, false);
    nudge(&seat, session("aa"), &mut native);
    let closed = holding_a_socket(&seat, &native);
    native.update(|_, cx| seat.update(cx, |seat, cx| seat.hide(cx)));
    native.update(|_, cx| seat.update(cx, |seat, cx| seat.set_props(session(""), cx)));
    assert!(
        matches!(
            mounted_of(&seat, &native).lock().unwrap().slot,
            Slot::Compiled(_)
        ),
        "a hidden seat's instance runs on after the lock"
    );
    assert!(futures::executor::block_on(closed).is_err());
}

#[gpui_kit::test]
fn a_view_starts_again_where_it_was_once_somebody_reads_there(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "rekey-place";
    crate::runtime::seat_for_test(&network, PROGRAM, 320);
    let (seat, _, mut native) = open(&network, cx, PROGRAM, false);
    let instance = seat.read_with(&native, |seat, _| seat.instance());
    let on = network.connection.lock().unwrap().clone();
    let mut goes_to = |showed: &str, handed: Option<&str>, asked: Option<&str>| {
        network.set_reader_to_come(false);
        nudge(&seat, session("aa"), &mut native);
        draw_now(&mut native);
        let _closed = holding_a_socket(&seat, &native);
        if let Some(handed) = handed {
            crate::runtime::route_to(&network, PROGRAM, instance, handed.to_owned());
        }
        match &mut mounted_of(&seat, &native).lock().unwrap().slot {
            Slot::Ready(view) => {
                view.connection = on.clone();
                view.shows(showed.to_owned());
                if handed.is_some() {
                    view.subscribers.add(Topic::Route, 321);
                    view.sync_route();
                    assert!(!crate::runtime::is_sent(&network, PROGRAM, instance));
                }
            }
            _ => panic!("not seated"),
        }
        if let Some(asked) = asked {
            crate::runtime::route_to(&network, PROGRAM, instance, asked.to_owned());
        }
        network.set_reader_to_come(true);
        nudge(&seat, session(""), &mut native);
        assert!(
            matches!(
                mounted_of(&seat, &native).lock().unwrap().slot,
                Slot::Compiled(_)
            ),
            "a view started with nobody to read it"
        );
        crate::runtime::take_route(&network, PROGRAM, instance)
    };
    assert_eq!(
        goes_to("general", Some("call/1"), None).as_deref(),
        Some("general")
    );
    assert_eq!(
        goes_to("general", Some("call/1"), Some("fix")).as_deref(),
        Some("fix"),
        "a link pressed since went unread"
    );
    assert_eq!(
        goes_to("", Some("call/1"), None),
        None,
        "a view at its own first page"
    );
}

#[gpui_kit::test]
fn the_first_unlock_and_the_same_key_restart_nothing(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "rekey-unlock";
    crate::runtime::seat_for_test(&network, PROGRAM, 320);
    let (seat, _, mut native) = open(&network, cx, PROGRAM, false);
    nudge(&seat, session(""), &mut native);
    let old = alive_of(&seat, &native);
    nudge(&seat, session("aa"), &mut native);
    assert!(
        Arc::ptr_eq(&alive_of(&seat, &native), &old),
        "a first unlock restarted the view"
    );
    let moved = crate::runtime::props(false, "fake-network#00000000", "aa", Some(Some(4)), "");
    nudge(&seat, moved, &mut native);
    assert!(
        Arc::ptr_eq(&alive_of(&seat, &native), &old),
        "the same key restarted the view"
    );
}

/// A view is kept to revive from whether or not it is busy (SPEC §6.5): one
/// that always has work in hand or input unticked is still kept after each act.
#[gpui_kit::test]
fn a_busy_view_is_still_kept_to_revive_from(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "keep-busy";
    crate::contract::testing::revives_for_test(true);
    let (seat, _, mut native, _pump) = deferred(&network, cx, PROGRAM, &five_trees());
    draw_now(&mut native);
    subscribe_props(&seat, &native);
    nudge(&seat, on_network("a"), &mut native);
    draw_now(&mut native);
    let mounted = mounted_of(&seat, &native);
    let mut locked = mounted.lock().unwrap();
    let Slot::Ready(view) = &mut locked.slot else {
        panic!("not seated");
    };
    view.pending.push(wire::Event::Message(1));
    view.begin_tick();
    let landed = view.landed_now().expect("the tick landed at once");
    view.redraw_landed(landed);
    view.frame.busy = true;
    view.pending.push(wire::Event::Resync);
    let due = view.keep_due();
    crate::contract::testing::revives_for_test(false);
    assert!(due, "a busy view with input unticked was not kept");
}

/// A phone's page dies under a tick after a snapshot was kept: the new
/// page is restored from the snapshot, which holds none of the host's
/// facts, so its first tick tells them as a swap's replacement hears them,
/// and its frames draw for a finger, as the dead page's did.
#[gpui_kit::test]
fn a_page_revived_from_a_kept_snapshot_hears_the_hosts_facts_first(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    use super::first_frame_tests::frames_wat;
    const PROGRAM: &str = "deferred-keep-facts";
    crate::contract::testing::revives_for_test(true);
    crate::contract::testing::touch_first_for_test(true);
    let runner = DeferredRunner::default();
    let pump = runner.pump.clone();
    let runner: Arc<dyn ViewRunner> = Arc::new(runner);
    let code = crate::runtime::view::prepared_on_for_test(&runner, frames_wat(&five_trees()));
    crate::runtime::seat_code_on_for_test(&runner, &network, PROGRAM, 320, code);
    let (seat, _, mut native) = open(&network, cx, PROGRAM, false);
    draw_now(&mut native);
    subscribe_props(&seat, &native);
    nudge(&seat, on_network("a"), &mut native);
    draw_now(&mut native);
    presses(&seat, &mut native);
    draw_now(&mut native);
    nudge(&seat, on_network("b"), &mut native);
    draw_now(&mut native);
    pump.ticked();
    pump.hold();
    nudge(&seat, on_network("c"), &mut native);
    assert_eq!(pump.held_kinds(), ["Frame"]);
    assert_eq!(pump.ticked().len(), 1);
    assert_eq!(pump.die(), 1);
    native.run_until_parked();
    crate::contract::testing::touch_first_for_test(false);
    crate::contract::testing::revives_for_test(false);
    let ticked = pump.ticked();
    assert_eq!(
        ticked.len(),
        1,
        "the revived page's first tick; the one in flight went with its page"
    );
    let facts: Vec<wire::Event> = wire::decode(&ticked[0]).unwrap();
    assert!(
        facts.contains(&wire::Event::Pointer { touch: true }),
        "the revived page was not told it is under a finger: {facts:?}"
    );
    assert!(
        facts
            .iter()
            .any(|fact| matches!(fact, wire::Event::Theme { dark: false, .. }))
    );
    assert!(
        facts
            .iter()
            .any(|event| matches!(event, wire::Event::Viewport { .. }))
    );
}

#[gpui_kit::test]
fn a_newer_view_that_failed_says_so_over_the_drawn_one_until_one_lands(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    use super::notice::Notice;
    const PROGRAM: &str = "outdated-notice-test";
    crate::runtime::seat_for_test(&network, PROGRAM, 320);
    let (seat, _, native) = open(&network, cx, PROGRAM, false);
    let mounted = mounted_of(&seat, &native);
    let failure = Failure::Refused(noded_client::words::own("the view trapped in init"));
    {
        let mut locked = lock(&mounted);
        locked.load_failed(
            PROGRAM,
            Some([7; 32]),
            Unloaded {
                hash: Some([7; 32]),
                failure: failure.clone(),
            },
        );
        locked.wake.send_replace(());
    }
    native.run_until_parked();
    let notice = seat.read_with(&native, |seat, _| seat.notice().clone());
    assert_eq!(notice.outdated, Some(failure));
    assert!(
        seat.read_with(&native, |s, _| s.tree().is_some() && s.standin().is_none()),
        "the drawn view stays drawn"
    );
    let generation = {
        let mut locked = lock(&mounted);
        locked.wake.send_replace(());
        locked.start()
    };
    let load = Load {
        program: PROGRAM,
        seat: mounted,
        generation,
        asked_of: network.connection.lock().unwrap().clone(),
        code: None,
    };
    let landed = std::thread::spawn(move || load.land(|_, _| Ok(Loaded::Unchanged))).join();
    assert!(landed.is_ok());
    native.run_until_parked();
    let notice = seat.read_with(&native, |seat, _| seat.notice().clone());
    assert_eq!(notice, Notice::default());
}

#[gpui_kit::test]
fn a_newer_view_no_node_could_give_says_nothing_over_the_drawn_one(cx: &mut TestAppContext) {
    const PROGRAM: &str = "unreached-notice-test";
    let network = crate::runtime::Network::new();
    crate::runtime::seat_for_test(&network, PROGRAM, 320);
    let (seat, _, native) = open(&network, cx, PROGRAM, false);
    let mounted = mounted_of(&seat, &native);
    {
        let mut locked = lock(&mounted);
        locked.load_failed(
            PROGRAM,
            Some([7; 32]),
            Unloaded {
                hash: Some([7; 32]),
                failure: Failure::Unreachable(noded_client::words::own("no node")),
            },
        );
        assert!(locked.outdated.is_some(), "the load did not fail");
        locked.wake.send_replace(());
    }
    native.run_until_parked();
    let notice = seat.read_with(&native, |seat, _| seat.notice().clone());
    assert_eq!(notice, super::notice::Notice::default());
}

#[test]
fn a_pane_offers_a_press_only_where_nothing_else_brings_its_view() {
    let cut = Failure::Unreachable(noded_client::words::own("tcp connect error"));
    let shown = super::standin::Standin::from(&cut);
    assert!(!shown.retry, "the next block asks for it");
    let words = shown.words.english();
    assert!(!words.contains("tcp"), "{words}");
    assert_eq!(cut.to_string(), "tcp connect error", "what the log says");
    let held_nowhere = super::standin::Standin::from(&Failure::NotHeld);
    assert!(held_nowhere.retry, "no block asks for it");
}

#[gpui_kit::test]
fn a_failed_load_of_the_drawn_code_says_nothing_over_it(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "current-notice-test";
    crate::runtime::seat_for_test(&network, PROGRAM, 320);
    let (seat, _, native) = open(&network, cx, PROGRAM, false);
    let mounted = mounted_of(&seat, &native);
    let blob = ::abi::BlobId::Sha256([7; 32]);
    {
        let mut locked = lock(&mounted);
        let Slot::Ready(view) = &mut locked.slot else {
            panic!("not seated");
        };
        let mut code = ViewCode::for_test("Current", "", 320);
        code.blob = Some(blob);
        view.code = Some(code);
        locked.load_failed(
            PROGRAM,
            Some(code_digest(&blob)),
            Unloaded {
                hash: None,
                failure: Failure::Unreachable(noded_client::words::own("no node")),
            },
        );
        locked.wake.send_replace(());
    }
    native.run_until_parked();
    let notice = seat.read_with(&native, |seat, _| seat.notice().clone());
    assert_eq!(notice.outdated, None);
}

#[gpui_kit::test]
fn a_view_drawn_from_the_override_names_its_file_over_it(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "override-notice-test";
    const FILE: &str = "/views/override_notice_test_view.wasm";
    crate::runtime::seat_for_test(&network, PROGRAM, 320);
    let (seat, _, native) = open(&network, cx, PROGRAM, false);
    let mounted = mounted_of(&seat, &native);
    {
        let mut locked = lock(&mounted);
        let Slot::Ready(view) = &mut locked.slot else {
            panic!("not seated");
        };
        let mut code = ViewCode::for_test("Override", "", 320);
        code.from_file = Some(FILE.into());
        view.code = Some(code);
        locked.wake.send_replace(());
    }
    native.run_until_parked();
    let notice = seat.read_with(&native, |seat, _| seat.notice().clone());
    assert_eq!(
        notice.from_file.as_deref(),
        Some(std::path::Path::new(FILE))
    );
}

#[gpui_kit::test]
fn a_view_that_stopped_may_be_copied_and_none_is_sent_that_nobody_can_mend(
    cx: &mut TestAppContext,
) {
    const PROGRAM: &str = "crash-report-test";
    const CHAIN: &str = "crash-report-net";
    let network = crate::runtime::Network::new();
    network.connection.lock().unwrap().chain = CHAIN.into();
    let (seat, _, native) = open(&network, cx, PROGRAM, false);
    let mounted = mounted_of(&seat, &native);
    let stops = |code| {
        let failure = Failure::Trapped(Box::new(Stopped {
            reason: noded_client::words::own("unreachable executed"),
            vm_dump: "Runner: Wasmtime\nwasm function 7".into(),
            stop: crate::runtime::ScreenStop::Trace(None),
            code,
        }));
        mounted.lock().unwrap().show(0, Slot::Failed(failure));
    };
    stops(None);
    cx.run_until_parked();
    let asking = seat.read_with(cx, |seat, _| seat.asking().cloned());
    asking.unwrap().read_with(cx, |asking, _| {
        assert!(
            (asking.copied()).starts_with("View crash: crash-report-test\nApp: "),
            "{}",
            asking.copied()
        );
        assert!(
            asking
                .copied()
                .contains("\nNetwork: crash-report-net\nError: ")
        );
        assert!(
            asking
                .copied()
                .ends_with("Runner: Wasmtime\nwasm function 7")
        );
        assert!(!asking.has_a_report());
    });
}

fn park_a_start(
    network: &std::sync::Arc<crate::runtime::Network>,
    mounted: &Arc<Mutex<Mounted>>,
    program: &'static str,
    runner: &Arc<dyn ViewRunner>,
    hash: [u8; 32],
) {
    let asked_of = network.connection.lock().unwrap().clone();
    let mut locked = lock(mounted);
    let mut code = ViewCode::for_test("", "", 320);
    code.runner = runner.clone();
    code.hash = hash;
    let generation = locked.start();
    locked.slot = Slot::Compiled(code.clone());
    locked.to_start = Some(Box::new(Parked {
        code,
        shown: program.into(),
        generation,
        asked_of,
        timing: LoadTiming::default(),
    }));
}

fn asked_until_at_rest(pump: &Pump, native: &VisualTestContext) -> Vec<String> {
    let mut asked = Vec::new();
    while let Some(kind) = pump.held_kinds().first() {
        asked.push(kind.to_string());
        assert!(pump.release_next());
        native.run_until_parked();
    }
    asked
}

#[gpui_kit::test]
fn a_pane_that_leaves_keeps_its_views_state_and_the_next_seat_of_its_route_restores_it(
    cx: &mut TestAppContext,
) {
    let network = crate::runtime::Network::new();
    use super::first_frame_tests::frames_wat;
    const PROGRAM: &str = "deferred-left";
    network.connection.lock().unwrap().chain = "left-net".into();
    crate::contract::testing::snapshot_to_disk_for_test(true);
    let runner = DeferredRunner::default();
    let pump = runner.pump.clone();
    let runner: Arc<dyn ViewRunner> = Arc::new(runner);
    let code = crate::runtime::view::prepared_on_for_test(&runner, frames_wat(&[keyed("left")]));
    crate::runtime::seat_code_on_for_test(&runner, &network, PROGRAM, 330, code);
    let (seat, _root, mut native) = open(&network, cx, PROGRAM, false);
    draw_now(&mut native);
    pump.hold();
    let _ = seat.update(&mut native, |seat, cx| seat.hide(cx));
    native.run_until_parked();
    assert_eq!(
        pump.held_kinds(),
        ["Snapshot"],
        "the leaving pane's view was asked for its state"
    );
    pump.at_once();
    pump.release_all();
    native.run_until_parked();
    let (again, _root_again, mut reopened) = another(&network, cx, PROGRAM, false);
    let mounted = mounted_of(&again, &reopened);
    pump.hold();
    park_a_start(&network, &mounted, PROGRAM, &runner, code);
    reopened.update(|_, cx| again.update(cx, |seat, cx| seat.turn(cx)));
    reopened.run_until_parked();
    let asked = asked_until_at_rest(&pump, &reopened);
    crate::contract::testing::snapshot_to_disk_for_test(false);
    assert!(
        asked.iter().any(|kind| kind == "Restored"),
        "the next seat restored the state: {asked:?}"
    );
    assert!(
        !asked.iter().any(|kind| kind == "Inited"),
        "the next seat started fresh: {asked:?}"
    );
}

#[gpui_kit::test]
fn a_pane_that_leaves_with_a_tick_in_flight_hands_its_state_over_after_that_tick_lands(
    cx: &mut TestAppContext,
) {
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "deferred-left-ticking";
    network.connection.lock().unwrap().chain = "left-ticking-net".into();
    crate::contract::testing::snapshot_to_disk_for_test(true);
    use super::first_frame_tests::frames_wat;
    let runner = DeferredRunner::default();
    let pump = runner.pump.clone();
    let runner: Arc<dyn ViewRunner> = Arc::new(runner);
    let frames = frames_wat(&[keyed("one"), keyed("two")]);
    let code = crate::runtime::view::prepared_on_for_test(&runner, frames);
    crate::runtime::seat_code_on_for_test(&runner, &network, PROGRAM, 330, code);
    let (seat, _root, mut native) = open(&network, cx, PROGRAM, false);
    draw_now(&mut native);
    subscribe_props(&seat, &native);
    pump.hold();
    nudge(&seat, on_network("one"), &mut native);
    assert!(in_flight(&seat, &native), "the tick waits for its frame");
    let _ = seat.update(&mut native, |seat, cx| seat.hide(cx));
    native.run_until_parked();
    assert_eq!(pump.held(), 1, "the state was asked before the tick landed");
    assert!(pump.release_next());
    native.run_until_parked();
    let asked = pump.held_kinds();
    crate::contract::testing::snapshot_to_disk_for_test(false);
    assert_eq!(
        asked,
        ["Snapshot"],
        "the leaving seat took its tick's frame, not the leave"
    );
}

#[gpui_kit::test]
fn a_pane_closed_and_its_seat_given_back_in_one_update_leaves_its_state_first(
    cx: &mut TestAppContext,
) {
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "closed-at-rest";
    network.connection.lock().unwrap().chain = "closed-at-rest-net".into();
    crate::contract::testing::snapshot_to_disk_for_test(true);
    let (seat, mut native, mounted, pump, runner, _) = swappable(&network, cx, PROGRAM);
    let code = mark_its_code(&mounted, &runner);
    pump.hold();
    let step = seat.update(&mut native, |seat, cx| {
        let instance = seat.instance();
        let _ = seat.hide(cx);
        crate::runtime::seat::let_go(&network, PROGRAM, instance);
        lock(&mounted).step
    });
    native.run_until_parked();
    let asked = pump.held_kinds();
    let on = network.connection.lock().unwrap().clone();
    let mut left = Box::pin(crate::runtime::left::found(&on, PROGRAM, 999, &None));
    let waits = crate::runtime::left::waits(&on, PROGRAM, 999, &None);
    let is_early = futures::FutureExt::now_or_never(&mut left).is_some();
    pump.at_once();
    pump.release_all();
    native.run_until_parked();
    let left = futures::executor::block_on(left);
    crate::contract::testing::snapshot_to_disk_for_test(false);
    assert_eq!(step, Some(Step::Leaving), "the close is not on the seat");
    assert!(
        waits && !is_early,
        "a pane opened meanwhile starts without the state on its way"
    );
    assert_eq!(asked, ["Snapshot"], "the drawn view was not asked");
    assert!(left.is_some(), "the person's place was not kept");
    let spare = lock(&network.seats).get(&(PROGRAM, 0)).cloned();
    let spare = spare.expect("the seat did not go back");
    assert!(Arc::ptr_eq(&spare, &mounted));
    let locked = lock(&spare);
    assert!(locked.step.is_none() && locked.closed.is_none());
    assert!(matches!(&locked.slot, Slot::Compiled(held) if held.hash == code));
}

fn on_disk(network: &crate::runtime::Network, program: &'static str) -> bool {
    futures::executor::block_on(crate::runtime::kernel::drain());
    let on = network.connection.lock().unwrap().clone();
    let found = crate::runtime::left::found(&on, program, 999, &None);
    futures::executor::block_on(found).is_some()
}

#[gpui_kit::test]
fn the_apps_quit_waits_until_each_open_views_state_is_on_disk(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "open-at-quit";
    network.connection.lock().unwrap().chain = "open-at-quit-net".into();
    crate::runtime::left::a_key_every_test_shares();
    crate::contract::testing::snapshot_to_disk_for_test(true);
    let (seat, mut native, mounted, _pump, _, _) = swappable(&network, cx, PROGRAM);
    let left = seat.update(&mut native, |seat, cx| seat.quit(cx));
    assert_eq!(lock(&mounted).step, Some(Step::Leaving));
    futures::executor::block_on(futures::future::join_all(left));
    let kept = on_disk(&network, PROGRAM);
    crate::contract::testing::snapshot_to_disk_for_test(false);
    assert!(kept, "what the pane showed ended with the app");
}

#[gpui_kit::test]
fn a_view_that_started_from_a_state_and_was_not_drawn_yet_leaves_that_state_as_the_app_goes(
    cx: &mut TestAppContext,
) {
    let network = crate::runtime::Network::new();
    use super::first_frame_tests::frames_wat;
    const PROGRAM: &str = "started-undrawn";
    network.connection.lock().unwrap().chain = "started-undrawn-net".into();
    crate::runtime::left::a_key_every_test_shares();
    crate::contract::testing::snapshot_to_disk_for_test(true);
    let runner = DeferredRunner::default();
    let pump = runner.pump.clone();
    let runner: Arc<dyn ViewRunner> = Arc::new(runner);
    let code = crate::runtime::view::prepared_on_for_test(&runner, frames_wat(&[keyed("left")]));
    crate::runtime::seat_code_on_for_test(&runner, &network, PROGRAM, 330, code);
    let (seat, _root, mut native) = open(&network, cx, PROGRAM, false);
    draw_now(&mut native);
    let _ = seat.update(&mut native, |seat, cx| seat.hide(cx));
    native.run_until_parked();

    let (again, _root_again, mut reopened) = another(&network, cx, PROGRAM, false);
    let mounted = mounted_of(&again, &reopened);
    pump.hold();
    park_a_start(&network, &mounted, PROGRAM, &runner, code);
    reopened.update(|_, cx| again.update(cx, |seat, cx| seat.turn(cx)));
    reopened.run_until_parked();
    let undrawn = || matches!(&lock(&mounted).slot, Slot::Ready(view) if view.from.is_some());
    while !undrawn() {
        assert!(pump.release_next(), "it never started from what was left");
        reopened.run_until_parked();
    }
    let started = on_disk(&network, PROGRAM);
    again.update(&mut reopened, |seat, cx| seat.put_by(cx));
    let behind = on_disk(&network, PROGRAM);
    again.update(&mut reopened, |seat, cx| seat.in_front_again(cx));
    let in_front = on_disk(&network, PROGRAM);
    let left = again.update(&mut reopened, |seat, cx| seat.quit(cx));
    futures::executor::block_on(futures::future::join_all(left));
    let gone = on_disk(&network, PROGRAM);
    crate::contract::testing::snapshot_to_disk_for_test(false);
    assert!(!started && !in_front, "another pane would start from it");
    assert!(behind && gone, "its state ended with the app");
}

#[gpui_kit::test]
fn a_former_runs_copy_ends_once_the_view_it_started_drew_with_the_app_in_front(
    cx: &mut TestAppContext,
) {
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "started-behind";
    network.connection.lock().unwrap().chain = "started-behind-net".into();
    crate::contract::testing::snapshot_to_disk_for_test(true);
    let (seat, mut native, mounted, pump, runner, _) = swappable(&network, cx, PROGRAM);
    let hash = mark_its_code(&mounted, &runner);
    let on = network.connection.lock().unwrap().clone();
    let path = crate::runtime::left::located(&on, PROGRAM, "", &None).expect("kept on disk");
    let copy = crate::runtime::left::an_older_build_left(&path, b"\x80the place");
    let on_disk = || {
        crate::runtime::left::settled();
        copy.exists()
    };
    pump.hold();
    park_a_start(&network, &mounted, PROGRAM, &runner, hash);
    native.update(|_, cx| seat.update(cx, |seat, cx| seat.turn(cx)));
    native.run_until_parked();
    assert_eq!(pump.held_kinds(), ["Seated"], "the start runs");
    native.update(|_, cx| cx.set_global(crate::runtime::MayEnd(true)));
    seat.update(&mut native, |seat, cx| seat.put_by(cx));
    let started = || matches!(&lock(&mounted).slot, Slot::Ready(view) if view.from.is_some());
    while !started() {
        assert!(pump.release_next(), "it never started from the copy");
        native.run_until_parked();
    }
    let started_behind = on_disk();
    pump.at_once();
    pump.release_all();
    native.run_until_parked();
    let drew = matches!(&lock(&mounted).slot, Slot::Ready(view) if view.ticks > 0);
    let drew_behind = on_disk();
    native.update(|_, cx| cx.set_global(crate::runtime::MayEnd(false)));
    seat.update(&mut native, |seat, cx| seat.in_front_again(cx));
    let in_front = on_disk();
    crate::contract::testing::snapshot_to_disk_for_test(false);
    assert!(started_behind, "it ended as its view started");
    assert!(drew && drew_behind, "it ended as its view drew behind");
    assert!(!in_front, "it waits for another pane");
}

#[gpui_kit::test]
fn a_view_of_an_app_that_may_end_is_kept_on_disk_and_forgotten_in_front_again(
    cx: &mut TestAppContext,
) {
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "behind-on-a-phone";
    network.connection.lock().unwrap().chain = "behind-on-a-phone-net".into();
    crate::runtime::left::a_key_every_test_shares();
    crate::contract::testing::snapshot_to_disk_for_test(true);
    use super::first_frame_tests::frames_wat;
    let runner = DeferredRunner::default();
    let pump = runner.pump.clone();
    let runner: Arc<dyn ViewRunner> = Arc::new(runner);
    let frames = frames_wat(&[keyed("one"), keyed("two")]);
    let code = crate::runtime::view::prepared_on_for_test(&runner, frames);
    crate::runtime::seat_code_on_for_test(&runner, &network, PROGRAM, 330, code);
    let (seat, _root, mut native) = open(&network, cx, PROGRAM, false);
    draw_now(&mut native);
    subscribe_props(&seat, &native);
    let mounted = mounted_of(&seat, &native);
    pump.hold();
    nudge(&seat, on_network("one"), &mut native);
    assert!(in_flight(&seat, &native), "the tick waits for its frame");
    seat.update(&mut native, |seat, cx| seat.put_by(cx));
    native.update(|_, cx| cx.set_global(crate::runtime::Backgrounded(true)));
    native.run_until_parked();
    assert_eq!(pump.held(), 1, "the state was asked before the tick landed");
    assert!(pump.release_next());
    native.run_until_parked();
    assert_eq!(pump.held_kinds(), ["Snapshot"], "the view was not asked");
    pump.at_once();
    pump.release_all();
    native.run_until_parked();
    assert!(on_disk(&network, PROGRAM), "nothing outlives the app");
    assert!(lock(&mounted).step.is_none(), "the view does not go on");
    native.update(|_, cx| cx.set_global(crate::runtime::Backgrounded(false)));
    seat.update(&mut native, |seat, cx| seat.in_front_again(cx));
    let forgotten = !on_disk(&network, PROGRAM);
    crate::contract::testing::snapshot_to_disk_for_test(false);
    assert!(
        forgotten,
        "another pane would start from what this one shows"
    );
}

#[gpui_kit::test]
fn a_pane_closed_while_a_swap_runs_leaves_its_state_and_its_seat_goes_back(
    cx: &mut TestAppContext,
) {
    let network = crate::runtime::Network::new();
    use super::first_frame_tests::frames_wat;
    const PROGRAM: &str = "closed-mid-swap";
    network.connection.lock().unwrap().chain = "closed-mid-swap-net".into();
    crate::contract::testing::snapshot_to_disk_for_test(true);
    let (seat, mut native, mounted, pump, runner, _) = swappable(&network, cx, PROGRAM);
    let code = mark_its_code(&mounted, &runner);
    let new = crate::runtime::view::prepared_on_for_test(&runner, frames_wat(&[keyed("new")]));
    pump.hold();
    park_swap(&network, &mounted, PROGRAM, &runner, new);
    native.run_until_parked();
    assert_eq!(pump.held_kinds(), ["Snapshot"]);
    assert!(pump.release_next());
    native.run_until_parked();
    assert_eq!(pump.held_kinds(), ["Seated"], "the new instance is made");
    let _ = seat.update(&mut native, |seat, cx| seat.hide(cx));
    crate::runtime::seat::let_go(
        &network,
        PROGRAM,
        seat.read_with(&native, |seat, _| seat.instance()),
    );
    native.run_until_parked();
    let asked = pump.held_kinds();
    let asked_the_drawn_view = asked.iter().any(|kind| kind == "Snapshot");
    pump.at_once();
    pump.release_all();
    native.run_until_parked();
    let on = network.connection.lock().unwrap().clone();
    let left = futures::executor::block_on(crate::runtime::left::found(&on, PROGRAM, 999, &None));
    crate::contract::testing::snapshot_to_disk_for_test(false);
    assert!(
        asked_the_drawn_view,
        "the drawn view was not asked: {asked:?}"
    );
    assert!(left.is_some(), "the person's place was not kept");
    let spare = lock(&network.seats).get(&(PROGRAM, 0)).cloned();
    let spare = spare.expect("the seat did not go back");
    assert!(Arc::ptr_eq(&spare, &mounted));
    let locked = lock(&spare);
    assert!(locked.step.is_none() && locked.closed.is_none());
    assert!(matches!(&locked.slot, Slot::Compiled(held) if held.hash == code));
}

#[gpui_kit::test]
fn a_pane_that_walked_to_a_place_and_closed_there_leaves_the_older_copy_for_the_next_one(
    cx: &mut TestAppContext,
) {
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "closed-at-a-place";
    const PLACE: &str = "a/place";
    lock(&network.connection).chain = "closed-at-a-place-net".into();
    crate::contract::testing::snapshot_to_disk_for_test(true);
    let (seat, mut native, mounted, _, _, _) = swappable(&network, cx, PROGRAM);
    let on = lock(&network.connection).clone();
    let path = crate::runtime::left::located(&on, PROGRAM, PLACE, &None).expect("kept on disk");
    crate::runtime::left::an_older_build_left(&path, b"older words");
    match &mut lock(&mounted).slot {
        Slot::Ready(view) => view.showing = Some(PLACE.into()),
        _ => panic!("not seated"),
    }
    let instance = seat.read_with(&native, |seat, _| seat.instance());
    let _ = seat.update(&mut native, |seat, cx| seat.hide(cx));
    crate::runtime::seat::let_go(&network, PROGRAM, instance);
    native.run_until_parked();
    crate::runtime::left::settled();
    let is_left_again = path.exists();
    crate::runtime::route_to(&network, PROGRAM, 999, PLACE.into());
    let next = futures::executor::block_on(crate::runtime::left::found(&on, PROGRAM, 999, &None));
    crate::contract::testing::snapshot_to_disk_for_test(false);
    assert!(
        is_left_again,
        "the pane left no state at the place it showed"
    );
    assert_eq!(next.expect("the older copy").state, b"older words");
}

#[gpui_kit::test]
fn a_pane_closed_on_a_view_from_before_level_95_leaves_its_state_for_the_next_start(
    cx: &mut TestAppContext,
) {
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "closed-on-an-older-view";
    lock(&network.connection).chain = "closed-on-an-older-view-net".into();
    crate::runtime::left::a_key_every_test_shares();
    crate::contract::testing::snapshot_to_disk_for_test(true);
    let (seat, mut native, mounted, _, _, _) = swappable(&network, cx, PROGRAM);
    let on = lock(&network.connection).clone();
    let path = crate::runtime::left::located(&on, PROGRAM, "", &None).expect("kept on disk");
    match &mut lock(&mounted).slot {
        Slot::Ready(view) => view.listing.wire = "94".into(),
        _ => panic!("not seated"),
    }
    let instance = seat.read_with(&native, |seat, _| seat.instance());
    let _ = seat.update(&mut native, |seat, cx| seat.hide(cx));
    crate::runtime::seat::let_go(&network, PROGRAM, instance);
    native.run_until_parked();
    crate::runtime::left::settled();
    crate::contract::testing::snapshot_to_disk_for_test(false);
    assert!(
        crate::runtime::left::waits_sealed(&path),
        "a restart loses what was written there"
    );
}

#[gpui_kit::test]
fn a_pane_closed_before_its_view_drew_leaves_the_older_copy_for_the_next_one(
    cx: &mut TestAppContext,
) {
    let next = next_after_a_close_undrawn(cx, "closed-undrawn", None);
    assert_eq!(next.expect("the older copy"), b"\x80the place");
}

#[gpui_kit::test]
fn a_copy_that_ended_its_view_before_it_drew_ends_with_the_pane(cx: &mut TestAppContext) {
    let trap = Some("a trap".to_owned());
    let next = next_after_a_close_undrawn(cx, "ended-undrawn", trap);
    assert!(next.is_none(), "every pane at that place would end so");
}

fn next_after_a_close_undrawn(
    cx: &mut TestAppContext,
    program: &'static str,
    fault: Option<String>,
) -> Option<Vec<u8>> {
    let network = crate::runtime::Network::new();
    lock(&network.connection).chain = format!("{program}-net");
    crate::contract::testing::snapshot_to_disk_for_test(true);
    let (seat, mut native, mounted, pump, runner, _) = swappable(&network, cx, program);
    let hash = mark_its_code(&mounted, &runner);
    let on = lock(&network.connection).clone();
    let path = crate::runtime::left::located(&on, program, "", &None).expect("kept on disk");
    let copy = crate::runtime::left::an_older_build_left(&path, b"\x80the place");
    pump.hold();
    park_a_start(&network, &mounted, program, &runner, hash);
    native.update(|_, cx| seat.update(cx, |seat, cx| seat.turn(cx)));
    native.run_until_parked();
    let started = || matches!(&lock(&mounted).slot, Slot::Ready(view) if view.from.is_some());
    while !started() {
        assert!(pump.release_next(), "it never started from the copy");
        native.run_until_parked();
    }
    if let Slot::Ready(view) = &mut lock(&mounted).slot {
        view.fault = fault.map(Into::into);
    }
    let instance = seat.read_with(&native, |seat, _| seat.instance());
    let _ = seat.update(&mut native, |seat, cx| seat.hide(cx));
    crate::runtime::seat::let_go(&network, program, instance);
    pump.at_once();
    pump.release_all();
    native.run_until_parked();
    crate::runtime::left::settled();
    let next = futures::executor::block_on(crate::runtime::left::found(&on, program, 999, &None));
    crate::contract::testing::snapshot_to_disk_for_test(false);
    assert_eq!(
        next.is_some(),
        copy.exists(),
        "it is held for this run alone"
    );
    next.map(|left| left.state)
}

#[gpui_kit::test]
fn a_seat_whose_start_ends_after_its_pane_left_keeps_the_state_it_was_to_start_from(
    cx: &mut TestAppContext,
) {
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "closed-mid-start";
    network.connection.lock().unwrap().chain = "closed-mid-start-net".into();
    crate::contract::testing::snapshot_to_disk_for_test(true);
    let (seat, mut native, mounted, pump, runner, _) = swappable(&network, cx, PROGRAM);
    let hash = mark_its_code(&mounted, &runner);
    let on = network.connection.lock().unwrap().clone();
    let path = crate::runtime::left::located(&on, PROGRAM, "", &None).expect("kept on disk");
    crate::runtime::left::a_pane_left(path, b"\x80the place");
    pump.hold();
    park_a_start(&network, &mounted, PROGRAM, &runner, hash);
    native.update(|_, cx| seat.update(cx, |seat, cx| seat.turn(cx)));
    native.run_until_parked();
    assert_eq!(pump.held_kinds(), ["Seated"], "the start runs");
    assert!(pump.release_next());
    native.run_until_parked();
    let instance = seat.read_with(&native, |seat, _| seat.instance());
    crate::runtime::seat::let_go(&network, PROGRAM, instance);
    pump.at_once();
    pump.release_all();
    native.run_until_parked();
    let left = futures::executor::block_on(crate::runtime::left::found(&on, PROGRAM, 999, &None));
    crate::contract::testing::snapshot_to_disk_for_test(false);
    assert!(left.is_some(), "the start took the state with it");
}

#[gpui_kit::test]
fn a_view_starts_on_what_its_account_left_once_its_reader_is_known(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "started-while-opening";
    network.connection.lock().unwrap().chain = "started-while-opening-net".into();
    crate::contract::testing::snapshot_to_disk_for_test(true);
    let (seat, mut native, mounted, pump, runner, _) = swappable(&network, cx, PROGRAM);
    let hash = mark_its_code(&mounted, &runner);
    let on = network.connection.lock().unwrap().clone();
    let session = crate::runtime::props(true, &on.chain, "aa", Some(Some(7)), "");
    let path = crate::runtime::left::located(&on, PROGRAM, "", &Some(session.clone()));
    crate::runtime::left::a_pane_left(path.expect("kept on disk"), b"\x80the place");
    network.set_reader_to_come(true);
    pump.hold();
    park_a_start(&network, &mounted, PROGRAM, &runner, hash);
    native.update(|_, cx| seat.update(cx, |seat, cx| seat.turn(cx)));
    native.run_until_parked();
    let while_opening = asked_until_at_rest(&pump, &native);
    network.set_reader_to_come(false);
    network.set_props(session);
    native.run_until_parked();
    let once_open = asked_until_at_rest(&pump, &native);
    crate::contract::testing::snapshot_to_disk_for_test(false);
    assert_eq!(
        while_opening,
        ["Seated"],
        "the view started before anyone knew whose it is"
    );
    assert_eq!(
        once_open.first().map(String::as_str),
        Some("Restored"),
        "the view did not start on what its account left"
    );
}

#[gpui_kit::test]
fn a_card_neither_restarts_a_spare_nor_takes_the_panes_saved_place(cx: &mut TestAppContext) {
    use super::first_frame_tests::{frames_wat, open_in};
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "card-beside-pane";
    lock(&network.connection).chain = "card-beside-pane-net".into();
    crate::contract::testing::snapshot_to_disk_for_test(true);
    let runner = DeferredRunner::default();
    let pump = runner.pump.clone();
    let runner: Arc<dyn ViewRunner> = Arc::new(runner);
    let frames = frames_wat(&[keyed("card")]);
    let code = crate::runtime::view::prepared_on_for_test(&runner, frames);
    crate::runtime::seat_code_on_for_test(&runner, &network, PROGRAM, 320, code);
    let spare = lock(&network.seats)[&(PROGRAM, 0)].clone();
    let hash = mark_its_code(&spare, &runner);
    let on = lock(&network.connection).clone();
    let path = crate::runtime::left::located(&on, PROGRAM, "", &None).expect("kept on disk");
    crate::runtime::left::a_pane_left(path, b"\x80the place");
    let (seat, _, mounted, opened) = open_in(&network, cx, PROGRAM, Some((400., 300.)), None, true);
    let mut native = opened.native;
    assert!(matches!(&lock(&mounted).slot, Slot::Ready(_)));
    pump.hold();
    park_a_start(&network, &mounted, PROGRAM, &runner, hash);
    native.update(|_, cx| seat.update(cx, |seat, cx| seat.turn(cx)));
    native.run_until_parked();
    let asked = asked_until_at_rest(&pump, &native);
    let waits = crate::runtime::left::waits(&on, PROGRAM, 999, &None);
    crate::contract::testing::snapshot_to_disk_for_test(false);
    assert_eq!(asked.first().map(String::as_str), Some("Seated"));
    assert!(!asked.iter().any(|kind| kind == "Restored"));
    assert!(waits, "the next pane lost its place to the card");
}

#[gpui_kit::test]
fn a_spare_that_runs_already_starts_again_for_a_pane_a_state_waits_for(cx: &mut TestAppContext) {
    use super::first_frame_tests::frames_wat;
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "claimed-while-running";
    network.connection.lock().unwrap().chain = "claimed-while-running-net".into();
    crate::contract::testing::snapshot_to_disk_for_test(true);
    let runner: Arc<dyn ViewRunner> = Arc::new(DeferredRunner::default());
    let frames = frames_wat(&[keyed("spare")]);
    let code = crate::runtime::view::prepared_on_for_test(&runner, frames);
    crate::runtime::seat_code_on_for_test(&runner, &network, PROGRAM, 320, code);
    let spare = lock(&network.seats)[&(PROGRAM, 0)].clone();
    mark_its_code(&spare, &runner);
    let on = network.connection.lock().unwrap().clone();
    let path = crate::runtime::left::located(&on, PROGRAM, "", &None).expect("kept on disk");
    crate::runtime::left::a_pane_left(path, b"\x80the place");
    assert!(!crate::runtime::left::waits(&on, PROGRAM, 0, &None));
    let (seat, _root, native) = open(&network, cx, PROGRAM, false);
    crate::contract::testing::snapshot_to_disk_for_test(false);
    let claimed = mounted_of(&seat, &native);
    assert!(Arc::ptr_eq(&claimed, &spare), "the pane took another seat");
    assert!(
        matches!(&lock(&claimed).slot, Slot::Compiled(held) if held.hash == code),
        "the pane shows the spare's own empty start"
    );
}

/// The drawn view says which code it runs, as one a load started does.
fn mark_its_code(mounted: &Arc<Mutex<Mounted>>, runner: &Arc<dyn ViewRunner>) -> [u8; 32] {
    let mut locked = lock(mounted);
    let Slot::Ready(view) = &mut locked.slot else {
        panic!("not seated");
    };
    let mut code = ViewCode::for_test("", "", 320);
    code.runner = runner.clone();
    code.hash = view.code_hash_for_test();
    let hash = code.hash;
    view.code = Some(code);
    hash
}
