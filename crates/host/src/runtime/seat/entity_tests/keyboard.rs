//! What is typed after a key or a press a view took: it waits for the answer, goes where the answer
//! leaves the focus, and waits no longer than the answer can still come.
use super::*;
use gpui_kit::component::input::InputState;
use gpui_kit::{ClipboardItem, KeyDownEvent, Keystroke, Pixels, Point};
use view_wire::keyboard::{Key, Named};

pub(super) fn line(name: &str, value: &str, on_change: u32) -> wire::Node {
    wire::Node::Field {
        options: Box::new(wire::InputOptions {
            label: name.into(),
            ..Default::default()
        }),
        id: wire::ElementIdWire::Name(name.to_owned().into()),
        multiline: false,
        cursor: wire::TextRange::caret(value.len()),
        generation: 1,
        revision: 0,
        tokens: Default::default(),
        claims: Box::new([wire::KeyClaim {
            key: Key::Named(Named::Enter),
            modifiers: Default::default(),
            command: false,
        }]),
        marks: Default::default(),
        edge_claims: Default::default(),
        conceal: Default::default(),
        placeholder: String::new(),
        value: value.into(),
        on_change: Some(on_change),
        on_key: Some(2),
        on_submit: None,
        secure: false,
        style: crate::render::test_style(div().w(px(200.)).h(px(24.)).style().clone()),
        language: None,
        drawn_tokens: Default::default(),
        children: Vec::new(),
    }
}

pub(super) fn button() -> wire::Node {
    wire::Node::Container(view_wire::ContainerNode {
        id: Some(wire::ElementIdWire::Name("opens".into())),
        style: crate::render::test_style(div().w(px(200.)).h(px(24.)).style().clone()),
        interactivity: Some(Box::new(wire::Interactivity {
            on_click: Some(3),
            focusable: true,
            ..Default::default()
        })),
        children: Vec::new(),
    })
}

pub(super) fn page(children: Vec<wire::Node>) -> wire::Frame {
    wire::Frame {
        root: Some(wire::Node::Container(view_wire::ContainerNode {
            id: Some(wire::ElementIdWire::Name("page".into())),
            style: crate::render::test_style(div().size_full().flex().flex_col().style().clone()),
            interactivity: Default::default(),
            children,
        })),
        ..Default::default()
    }
}

fn two_lines(new: &str) -> wire::Frame {
    page(vec![line("old", "", 11), line("new", new, 12), button()])
}

fn heard_back(mut page: wire::Frame) -> wire::Frame {
    let Some(wire::Node::Container(root)) = &mut page.root else {
        unreachable!()
    };
    root.interactivity = Some(Box::new(wire::Interactivity {
        on_back: Some(4),
        ..Default::default()
    }));
    page
}

pub(super) fn focus_on(name: &'static str) -> wire::WidgetCommand {
    wire::WidgetCommand::Focus {
        target: ["page", name]
            .map(|name| wire::ElementIdWire::Name(name.into()))
            .to_vec(),
    }
}

fn middles(seat: &Entity<Seat>, native: &mut VisualTestContext) -> [Point<Pixels>; 2] {
    seat.update(native, |seat, cx| seat.set_keys_free(true, cx));
    native.update(|window, _| window.activate_window());
    draw_now(native);
    lines(seat, native, |line| line.input_bounds().center())
}

fn page_of(
    program: &'static str,
    new: &str,
    cx: &mut TestAppContext,
) -> (Entity<Seat>, VisualTestContext, Pump, [Point<Pixels>; 2]) {
    let network = crate::runtime::Network::new();
    let (seat, _, mut native, pump) = deferred(&network, cx, program, &[two_lines(new)]);
    let middles = middles(&seat, &mut native);
    (seat, native, pump, middles)
}

fn lines<R>(
    seat: &Entity<Seat>,
    native: &mut VisualTestContext,
    read: impl Fn(&InputState) -> R,
) -> [R; 2] {
    native.update(|_, cx| {
        let tree = seat.read(cx).tree().expect("the page is drawn");
        ["old", "new"].map(|name| {
            let line = tree.read(cx).line_for_test(name).expect("a line");
            read(line.read(cx))
        })
    })
}

fn reads(seat: &Entity<Seat>, native: &mut VisualTestContext) -> [String; 2] {
    lines(seat, native, |line| line.value().to_string())
}

fn has_keys(seat: &Entity<Seat>, native: &mut VisualTestContext) -> [bool; 2] {
    native.update(|window, cx| {
        let tree = seat.read(cx).tree().expect("the page is drawn");
        ["old", "new"].map(|name| {
            let line = tree.read(cx).line_for_test(name).expect("a line");
            gpui_kit::Focusable::focus_handle(line.read(cx), cx).is_focused(window)
        })
    })
}

fn is_waiting(native: &mut VisualTestContext) -> bool {
    native.update(|window, _| window.keyboard_moves().is_some())
}

fn commands(command: wire::WidgetCommand, seat: &Entity<Seat>, native: &VisualTestContext) {
    match &mut lock(&mounted_of(seat, native)).slot {
        Slot::Ready(view) => view.widget_commands.push((7, command)),
        _ => panic!("not seated"),
    }
}

fn moves_the_focus_to(name: &'static str, seat: &Entity<Seat>, native: &VisualTestContext) {
    commands(focus_on(name), seat, native)
}

pub(super) fn two_frames(native: &mut VisualTestContext) {
    for _ in 0..2 {
        next_frame(native);
        draw_now(native);
    }
}

fn everything_lands(pump: &Pump, native: &mut VisualTestContext) {
    while pump.release_next() {
        native.run_until_parked();
    }
    two_frames(native);
}

#[gpui_kit::test]
fn what_is_typed_straight_after_enter_goes_to_the_line_enter_opens(cx: &mut TestAppContext) {
    let (seat, mut native, pump, [old, _]) = page_of("keyboard-enter", "", cx);
    native.simulate_click(old, Default::default());
    pump.hold();
    native.simulate_keystrokes("enter");
    native.simulate_input("ask Bo");
    assert!(in_flight(&seat, &native), "Enter's answer is still out");
    assert_eq!(reads(&seat, &mut native), ["", ""]);
    moves_the_focus_to("new", &seat, &native);
    everything_lands(&pump, &mut native);
    assert_eq!(reads(&seat, &mut native), ["", "ask Bo"]);
    assert!(!is_waiting(&mut native));
}

/// What a view draws that goes on in the next tick, at once.
fn goes_on(frame: wire::Frame) -> wire::Frame {
    wire::Frame {
        busy: true,
        ..frame
    }
}

fn nothing() -> wire::Frame {
    wire::Frame {
        root: Some(wire::Node::empty()),
        ..Default::default()
    }
}

fn one_lands(pump: &Pump, native: &mut VisualTestContext) {
    assert!(pump.release_next());
    native.run_until_parked();
    next_frame(native);
    draw_now(native);
}

/// A pane just opened has the keys before its view drew anything. The first tick of such a view only
/// asks where it was opened, and the second draws the line it gives them to.
#[gpui_kit::test]
fn what_is_typed_while_a_view_starts_goes_to_the_line_it_opens_with(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let network = crate::runtime::Network::new();
    let frames = [goes_on(page(vec![button()])), two_lines("")];
    let pump = answers_in_order(&network, "keyboard-tab", &frames);
    pump.hold();
    let (seat, _, mut native) = another(&network, cx, "keyboard-tab", false);
    opens_with_the_keys(&seat, &mut native);
    native.simulate_input("ask Bo");
    assert!(is_waiting(&mut native));
    one_lands(&pump, &mut native);
    assert!(is_waiting(&mut native), "the line is still to come");
    moves_the_focus_to("new", &seat, &native);
    everything_lands(&pump, &mut native);
    assert_eq!(reads(&seat, &mut native), ["", "ask Bo"]);
    assert!(!is_waiting(&mut native));
}

/// What `seat`'s view asked for, answered by the test: a read of what this device keeps, or a request
/// of the network's.
fn asks(
    is_here: bool,
    id: u64,
    seat: &Entity<Seat>,
    native: &VisualTestContext,
) -> Box<dyn FnOnce()> {
    use crate::runtime::kernel::{asked_for_test, read_here_for_test};
    match &mut lock(&mounted_of(seat, native)).slot {
        Slot::Ready(view) if is_here => {
            let answers = read_here_for_test(view, id);
            Box::new(move || answers(Ok(Vec::new())))
        }
        Slot::Ready(view) => {
            let answers = asked_for_test(view, id);
            Box::new(move || answers(Ok(Vec::new())))
        }
        _ => panic!("not seated"),
    }
}

/// A view that lacks the reader's language draws nothing until it has read the words kept for it. The
/// answer to that may come while a tick that has something else to hear is out, or after it.
#[gpui_kit::test]
fn what_is_typed_waits_while_a_view_that_starts_reads_its_words(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    for (program, comes_while_it_is_out) in [
        ("keyboard-tab-words", true),
        ("keyboard-tab-words-later", false),
    ] {
        let network = crate::runtime::Network::new();
        let frames = [nothing(), nothing(), two_lines("")];
        let pump = answers_in_order(&network, program, &frames);
        pump.hold();
        let (seat, _, mut native) = another(&network, cx, program, false);
        opens_with_the_keys(&seat, &mut native);
        native.simulate_input("ask Bo");
        let something_else = asks(true, 90, &seat, &native);
        let words = asks(true, 91, &seat, &native);
        one_lands(&pump, &mut native);
        assert!(is_waiting(&mut native), "{program}: it reads");
        something_else();
        native.run_until_parked();
        assert!(in_flight(&seat, &native), "{program}: the second is out");
        if comes_while_it_is_out {
            words();
            one_lands(&pump, &mut native);
        } else {
            one_lands(&pump, &mut native);
            assert!(is_waiting(&mut native), "{program}: it still reads");
            words();
            native.run_until_parked();
        }
        assert!(is_waiting(&mut native), "{program}: the line is to come");
        moves_the_focus_to("new", &seat, &native);
        everything_lands(&pump, &mut native);
        assert_eq!(reads(&seat, &mut native), ["", "ask Bo"], "{program}");
        assert!(!is_waiting(&mut native), "{program}");
    }
}

/// The network may take any time to answer, and a key may be meant for the app around the view.
#[gpui_kit::test]
fn what_is_typed_waits_for_nothing_only_the_network_can_answer(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let network = crate::runtime::Network::new();
    let pump = answers_in_order(&network, "keyboard-tab-asks", &[nothing()]);
    pump.hold();
    let (seat, _, mut native) = another(&network, cx, "keyboard-tab-asks", false);
    opens_with_the_keys(&seat, &mut native);
    native.simulate_input("ask Bo");
    let _asked = asks(false, 90, &seat, &native);
    assert!(is_waiting(&mut native));
    everything_lands(&pump, &mut native);
    assert!(!is_waiting(&mut native));
}

/// The pane came to the front while the tick after the first was out.
#[gpui_kit::test]
fn a_pane_given_the_keys_between_its_first_frames_keeps_what_is_typed(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let network = crate::runtime::Network::new();
    let frames = [nothing(), nothing(), two_lines("")];
    let pump = answers_in_order(&network, "keyboard-tab-between", &frames);
    pump.hold();
    let (seat, _, mut native) = another(&network, cx, "keyboard-tab-between", false);
    let something_else = asks(true, 90, &seat, &native);
    let words = asks(true, 91, &seat, &native);
    one_lands(&pump, &mut native);
    something_else();
    native.run_until_parked();
    assert!(in_flight(&seat, &native), "the second is out");
    opens_with_the_keys(&seat, &mut native);
    native.simulate_input("ask Bo");
    words();
    one_lands(&pump, &mut native);
    assert!(is_waiting(&mut native), "the line is still to come");
    moves_the_focus_to("new", &seat, &native);
    everything_lands(&pump, &mut native);
    assert_eq!(reads(&seat, &mut native), ["", "ask Bo"]);
}

/// A view may work on for long after it drew its page, and a key may be meant for the app around it.
#[gpui_kit::test]
fn a_view_that_works_on_keeps_the_keys_no_longer_than_its_page_takes(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let network = crate::runtime::Network::new();
    let pump = answers_in_order(&network, "keyboard-tab-works", &[goes_on(two_lines(""))]);
    pump.hold();
    let (seat, _, mut native) = another(&network, cx, "keyboard-tab-works", false);
    opens_with_the_keys(&seat, &mut native);
    native.simulate_input("ask Bo");
    for _ in 0..2 {
        assert!(is_waiting(&mut native));
        one_lands(&pump, &mut native);
    }
    assert!(in_flight(&seat, &native), "it works on");
    assert!(!is_waiting(&mut native));
    opens_with_the_keys(&seat, &mut native);
    assert!(!is_waiting(&mut native), "its pane came to the front again");
}

/// A view that asks nothing on and takes no keys as it opens leaves them where they were.
#[gpui_kit::test]
fn a_view_that_starts_keeps_the_keys_no_longer_than_its_first_frames(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let network = crate::runtime::Network::new();
    let pump = answers_in_order(&network, "keyboard-tab-quiet", &[two_lines("")]);
    pump.hold();
    let (seat, _, mut native) = another(&network, cx, "keyboard-tab-quiet", false);
    opens_with_the_keys(&seat, &mut native);
    native.simulate_input("ask Bo");
    assert!(is_waiting(&mut native));
    everything_lands(&pump, &mut native);
    assert!(!is_waiting(&mut native));
    assert_eq!(reads(&seat, &mut native), ["", ""]);
    // it is told what its first draw found in a tick of its own
    everything_lands(&pump, &mut native);
    opens_with_the_keys(&seat, &mut native);
    assert!(
        !is_waiting(&mut native),
        "it is drawn: there is nothing to wait for"
    );
}

/// The first call may never end. Under the standin of a view that was sent somewhere as it opened too.
#[gpui_kit::test]
fn a_view_whose_first_call_is_past_a_slice_keeps_the_keys_no_longer(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let network = crate::runtime::Network::new();
    let pump = answers_in_order(&network, "keyboard-tab-loops", &[two_lines("")]);
    pump.hold();
    let (seat, _, mut native) = another(&network, cx, "keyboard-tab-loops", false);
    opens_with_the_keys(&seat, &mut native);
    seat.update(&mut native, |seat, cx| {
        seat.show_standin(Standin::from(&Slot::Loading), cx)
    });
    assert!(is_waiting(&mut native));
    pump.past(1);
    native.run_until_parked();
    assert!(!is_waiting(&mut native));
    opens_with_the_keys(&seat, &mut native);
    assert!(!is_waiting(&mut native), "its pane came to the front again");
    everything_lands(&pump, &mut native);
}

fn opens_with_the_keys(seat: &Entity<Seat>, native: &mut VisualTestContext) {
    native.update(|window, cx| {
        window.activate_window();
        seat.update(cx, |seat, cx| {
            seat.set_keys_free(true, cx);
            seat.keep_keys_for_its_start(window, cx);
        });
    });
}

/// A phone writes a letter without a key, in the field of the last frame it was shown.
#[gpui_kit::test]
fn the_line_enter_was_pressed_in_takes_letters_until_its_answer_is_drawn(cx: &mut TestAppContext) {
    let (seat, mut native, pump, [old, _]) = page_of("keyboard-between", "", cx);
    native.simulate_click(old, Default::default());
    pump.hold();
    native.simulate_keystrokes("enter");
    let takes_letters = native.update(|window, cx| {
        let tree = seat.read(cx).tree().expect("the page is drawn");
        let [old, new] =
            ["old", "new"].map(|name| tree.read(cx).line_for_test(name).expect("a line"));
        let keys = gpui_kit::Focusable::focus_handle(new.read(cx), cx);
        window.focus(&keys, cx);
        old.update(cx, |old, cx| {
            gpui_kit::EntityInputHandler::accepts_text_input(old, window, cx)
        })
    });
    assert!(takes_letters, "a letter is thrown away");
    everything_lands(&pump, &mut native);
}

#[gpui_kit::test]
fn a_line_that_comes_with_the_keys_has_them_in_the_draw_that_brings_it(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    let one_line = || page(vec![line("old", "", 11)]);
    let frames = [
        one_line(),
        page(vec![line("old", "", 11), line("new", "", 12)]),
    ];
    let (seat, _, mut native, pump) = deferred(&network, cx, "keyboard-comes", &frames);
    seat.update(&mut native, |seat, cx| seat.set_keys_free(true, cx));
    native.update(|window, _| window.activate_window());
    draw_now(&mut native);
    let of_line = |native: &mut VisualTestContext, name: &str| {
        native.update(|window, cx| {
            let tree = seat.read(cx).tree().expect("the page is drawn");
            let line = tree.read(cx).line_for_test(name)?;
            let line = line.read(cx);
            let has_keys = gpui_kit::Focusable::focus_handle(line, cx).is_focused(window);
            Some((has_keys, line.input_bounds().center()))
        })
    };
    let (_, old) = of_line(&mut native, "old").expect("the first line");
    native.simulate_click(old, Default::default());
    let has_keys = |native: &mut VisualTestContext| {
        ["old", "new"].map(|name| of_line(native, name).map(|(has_keys, _)| has_keys))
    };
    assert_eq!(has_keys(&mut native), [Some(true), None]);
    pump.hold();
    native.simulate_keystrokes("enter");
    let wire::WidgetCommand::Focus { target } = focus_on("new") else {
        unreachable!()
    };
    let front = wire::WidgetCommand::CursorFront { target };
    commands(front, &seat, &native);
    moves_the_focus_to("new", &seat, &native);
    assert!(pump.release_next());
    draw_now(&mut native);
    assert_eq!(
        has_keys(&mut native),
        [Some(false), Some(true)],
        "the new line was drawn with the caret still in the one above it"
    );
}

#[gpui_kit::test]
fn the_turn_after_a_busy_frame_and_the_turn_after_a_back_move_the_focus(cx: &mut TestAppContext) {
    use super::super::first_frame_tests::frames_wat;
    cx.update(gpui_kit::init);
    for (program, busy) in [("keyboard-frame", true), ("keyboard-back", false)] {
        let frame = wire::Frame {
            busy,
            ..heard_back(two_lines(""))
        };
        let network = crate::runtime::Network::new();
        let code = crate::runtime::view::prepared_for_test(frames_wat(&[frame]));
        crate::runtime::seat_code_for_test(&network, program, 320, code);
        let (seat, _, mut native) = another(&network, cx, program, false);
        let [old, _] = middles(&seat, &mut native);
        native.simulate_click(old, Default::default());
        two_frames(&mut native);
        moves_the_focus_to("new", &seat, &native);
        if busy {
            next_frame(&mut native);
        } else {
            let back = native.update(|_, cx| seat.update(cx, |seat, cx| seat.back(cx)));
            assert_eq!(back, Back::Heard);
        }
        draw_now(&mut native);
        native.simulate_input("ask Bo");
        assert_eq!(reads(&seat, &mut native), ["", "ask Bo"], "{program}");
    }
}

#[gpui_kit::test]
fn what_is_typed_straight_after_a_press_goes_to_the_line_the_press_opens(cx: &mut TestAppContext) {
    let (seat, mut native, pump, [old, new]) = page_of("keyboard-pressed", "", cx);
    native.simulate_click(old, Default::default());
    pump.hold();
    native.simulate_click(new + gpui_kit::point(px(0.), px(24.)), Default::default());
    native.simulate_input("ask Bo");
    assert!(in_flight(&seat, &native), "the press's answer is still out");
    assert_eq!(reads(&seat, &mut native), ["", ""]);
    moves_the_focus_to("new", &seat, &native);
    everything_lands(&pump, &mut native);
    assert_eq!(reads(&seat, &mut native), ["", "ask Bo"]);
    assert!(!is_waiting(&mut native));
}

fn a_finger_presses(at: Point<Pixels>, native: &mut VisualTestContext) {
    use gpui_kit::TouchPhase::{Ended, Started};
    for phase in [Started, Ended] {
        native.simulate_event(gpui_kit::TouchEvent {
            id: gpui_kit::TouchId(1),
            phase,
            position: at,
            ..Default::default()
        });
        draw_now(native);
    }
}

fn has_the_keys_after_a_press(
    program: &'static str,
    answer: Option<&'static str>,
    cx: &mut TestAppContext,
) -> bool {
    use crate::contract::testing::{soft_keyboard_asked_for_test, touch_first_for_test};
    touch_first_for_test(true);
    let (seat, mut native, pump, [old, new]) = page_of(program, "", cx);
    a_finger_presses(old, &mut native);
    assert!(soft_keyboard_asked_for_test().contains(&"show"));
    pump.hold();
    a_finger_presses(new + gpui_kit::point(px(0.), px(24.)), &mut native);
    assert!(in_flight(&seat, &native), "the press's answer is still out");
    assert_eq!(has_keys(&seat, &mut native), [false; 2]);
    assert!(native.update(|window, _| window.still_types()));
    let takes_text = native.with_input_handler(|field| field.query_accepts_focused_text_input());
    assert_eq!(takes_text, Some(true), "at a no iOS puts its keyboard down");
    if let Some(name) = answer {
        moves_the_focus_to(name, &seat, &native);
    }
    everything_lands(&pump, &mut native);
    touch_first_for_test(false);
    assert!(!soft_keyboard_asked_for_test().contains(&"hide"));
    assert!(!native.update(|window, _| window.still_types()));
    has_keys(&seat, &mut native)[0]
}

#[gpui_kit::test]
fn a_fingers_press_that_gives_the_line_its_keys_back_leaves_the_keyboard_up(
    cx: &mut TestAppContext,
) {
    assert!(has_the_keys_after_a_press(
        "keyboard-kept-up",
        Some("old"),
        cx
    ));
}

#[gpui_kit::test]
fn a_fingers_press_that_says_nothing_of_the_keys_ends_the_typing_once_it_is_answered(
    cx: &mut TestAppContext,
) {
    assert!(!has_the_keys_after_a_press("keyboard-put-down", None, cx));
}

fn measured(name: &str) -> wire::Node {
    wire::Node::Sensor {
        id: wire::ElementIdWire::Name(name.to_owned().into()),
        on_bounds: Some(5),
        style: crate::render::test_style(div().w(px(200.)).h(px(24.)).style().clone()),
        child: Box::new(wire::Node::Container(view_wire::ContainerNode {
            id: None,
            style: crate::render::test_style(div().size_full().style().clone()),
            interactivity: Default::default(),
            children: Vec::new(),
        })),
    }
}

fn keys_and_text(
    name: &str,
    seat: &Entity<Seat>,
    native: &mut VisualTestContext,
) -> Option<(bool, String)> {
    native.update(|window, cx| {
        let tree = seat.read(cx).tree().expect("the page is drawn");
        let line = tree.read(cx).line_for_test(name)?;
        let line = line.read(cx);
        let has_keys = gpui_kit::Focusable::focus_handle(line, cx).is_focused(window);
        Some((has_keys, line.value().to_string()))
    })
}

/// A view that opens a list over its button: the answer to the press has the button's place measured, and
/// the list, whose search takes the keys, comes in the answer to that, or to the last of several `places`.
/// The first of these answers is drawn, and the second is out.
fn a_press_that_is_measured_first(
    program: &'static str,
    places: &[&str],
    press: impl Fn(Point<Pixels>, &mut VisualTestContext),
    cx: &mut TestAppContext,
) -> (Entity<Seat>, VisualTestContext, Pump) {
    let network = crate::runtime::Network::new();
    let shut = || vec![line("old", "", 11), button()];
    let opening = || {
        let places = places.iter().map(|name| measured(name));
        shut().into_iter().chain(places).collect::<Vec<_>>()
    };
    let open = opening().into_iter().chain([line("new", "", 12)]).collect();
    let answers = places.iter().skip(1).map(|_| page(opening()));
    let frames: Vec<_> = [page(shut()), page(opening())]
        .into_iter()
        .chain(answers)
        .chain([page(open)])
        .collect();
    let (seat, _, mut native, pump) = deferred(&network, cx, program, &frames);
    seat.update(&mut native, |seat, cx| seat.set_keys_free(true, cx));
    native.update(|window, _| window.activate_window());
    draw_now(&mut native);
    let old = native.update(|_, cx| {
        let tree = seat.read(cx).tree().expect("the page is drawn");
        let line = tree.read(cx).line_for_test("old").expect("a line");
        line.read(cx).input_bounds().center()
    });
    press(old, &mut native);
    let keys = keys_and_text("old", &seat, &mut native);
    assert_eq!(keys, Some((true, String::new())));
    pump.hold();
    press(old + gpui_kit::point(px(0.), px(24.)), &mut native);
    assert!(in_flight(&seat, &native), "the press's answer is still out");
    assert!(pump.release_next());
    native.run_until_parked();
    draw_now(&mut native);
    assert!(
        in_flight(&seat, &native),
        "the view is told where its button is"
    );
    assert_eq!(keys_and_text("new", &seat, &mut native), None);
    (seat, native, pump)
}

fn has_the_keys_once_it_is_measured(
    program: &'static str,
    places: &[&str],
    opens: bool,
    cx: &mut TestAppContext,
) -> bool {
    use crate::contract::testing::{soft_keyboard_asked_for_test, touch_first_for_test};
    touch_first_for_test(true);
    let (seat, mut native, pump) =
        a_press_that_is_measured_first(program, places, a_finger_presses, cx);
    for _ in places.iter().skip(1) {
        assert!(native.update(|window, _| window.still_types()));
        assert!(pump.release_next());
        native.run_until_parked();
        draw_now(&mut native);
        assert!(in_flight(&seat, &native), "the view is told the next place");
    }
    assert!(native.update(|window, _| window.still_types()));
    if opens {
        moves_the_focus_to("new", &seat, &native);
    }
    everything_lands(&pump, &mut native);
    touch_first_for_test(false);
    assert!(!soft_keyboard_asked_for_test().contains(&"hide"));
    assert!(!native.update(|window, _| window.still_types()));
    let (has_keys, _) = keys_and_text("new", &seat, &mut native).expect("the list is drawn");
    has_keys
}

#[gpui_kit::test]
fn a_keyboard_stays_up_for_a_list_that_opens_once_its_button_is_measured(cx: &mut TestAppContext) {
    let program = "keyboard-measured";
    assert!(has_the_keys_once_it_is_measured(
        program,
        &["list"],
        true,
        cx
    ));
}

#[gpui_kit::test]
fn a_keyboard_stays_up_until_the_last_of_the_places_measured_is_answered(cx: &mut TestAppContext) {
    let program = "keyboard-measured-twice";
    let places = ["button", "list"];
    assert!(has_the_keys_once_it_is_measured(program, &places, true, cx));
}

#[gpui_kit::test]
fn a_measure_that_gives_nothing_the_keys_ends_the_typing(cx: &mut TestAppContext) {
    let program = "keyboard-only-measured";
    assert!(!has_the_keys_once_it_is_measured(
        program,
        &["list"],
        false,
        cx
    ));
}

#[gpui_kit::test]
fn what_is_typed_before_a_list_has_its_place_goes_to_its_search(cx: &mut TestAppContext) {
    let click = |at, native: &mut VisualTestContext| {
        native.simulate_click(at, Default::default());
    };
    let (seat, mut native, pump) =
        a_press_that_is_measured_first("keyboard-placed", &["list"], click, cx);
    native.simulate_input("Bo");
    moves_the_focus_to("new", &seat, &native);
    everything_lands(&pump, &mut native);
    let keys = keys_and_text("new", &seat, &mut native);
    assert_eq!(keys, Some((true, "Bo".to_owned())));
    assert!(!is_waiting(&mut native));
}

#[gpui_kit::test]
fn letters_wait_for_no_measure_once_a_line_has_the_keys(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    let frames = [
        page(vec![line("old", "", 11), line("new", "", 12)]),
        page(vec![
            line("old", "", 11),
            line("new", "", 12),
            measured("line"),
        ]),
    ];
    let (seat, _, mut native, pump) = deferred(&network, cx, "keyboard-line-measured", &frames);
    let [old, _] = middles(&seat, &mut native);
    native.simulate_click(old, Default::default());
    pump.hold();
    native.simulate_keystrokes("enter");
    moves_the_focus_to("new", &seat, &native);
    assert!(pump.release_next());
    native.run_until_parked();
    two_frames(&mut native);
    assert!(
        in_flight(&seat, &native),
        "the view is told of what came with the line"
    );
    assert!(!is_waiting(&mut native));
    native.simulate_input("a");
    assert_eq!(reads(&seat, &mut native), ["", "a"]);
}

#[gpui_kit::test]
fn a_letter_after_no_key_the_view_took_waits_for_no_answer(cx: &mut TestAppContext) {
    let (seat, mut native, pump, [old, _]) = page_of("keyboard-letters", "", cx);
    native.simulate_click(old, Default::default());
    pump.hold();
    native.simulate_input("a");
    assert!(in_flight(&seat, &native), "the view is told of the letter");
    native.simulate_input("sk");
    assert_eq!(reads(&seat, &mut native), ["ask", ""]);
    assert_eq!(pump.held(), 1, "and has answered none of them");
}

#[gpui_kit::test]
fn an_answer_that_moves_no_focus_leaves_the_letters_where_they_were_typed(cx: &mut TestAppContext) {
    let (seat, mut native, pump, [old, _]) = page_of("keyboard-stays", "", cx);
    native.simulate_click(old, Default::default());
    pump.hold();
    native.simulate_keystrokes("enter");
    native.simulate_input("ask");
    assert_eq!(reads(&seat, &mut native), ["", ""]);
    assert!(pump.release_next());
    draw_now(&mut native);
    assert_eq!(reads(&seat, &mut native), ["ask", ""]);
}

#[gpui_kit::test]
fn a_taken_key_that_waited_is_waited_for_in_its_turn(cx: &mut TestAppContext) {
    let (seat, mut native, pump, [old, _]) = page_of("keyboard-turns", "", cx);
    native.simulate_click(old, Default::default());
    pump.hold();
    native.simulate_keystrokes("enter a enter b");
    moves_the_focus_to("new", &seat, &native);
    assert!(pump.release_next());
    native.run_until_parked();
    two_frames(&mut native);
    assert_eq!(reads(&seat, &mut native), ["", "a"]);
    assert!(is_waiting(&mut native), "b waits for the second Enter");
    moves_the_focus_to("old", &seat, &native);
    everything_lands(&pump, &mut native);
    assert_eq!(reads(&seat, &mut native), ["b", "a"]);
}

#[gpui_kit::test]
fn a_composition_begun_in_the_wait_goes_on_in_the_line_enter_opens(cx: &mut TestAppContext) {
    let (seat, mut native, pump, [old, _]) = page_of("keyboard-composes", "", cx);
    native.simulate_click(old, Default::default());
    pump.hold();
    native.simulate_keystrokes("enter");
    let kept = native.with_input_handler(|field| {
        field.replace_and_mark_text_in_range(None, "하", Some(1..1));
        (field.marked_text_range(), field.selected_text_range(false))
    });
    let (marked, selected) = kept.expect("a field has the keys");
    assert_eq!(
        (marked, selected.map(|at| at.range)),
        (Some(0..1), Some(1..1))
    );
    assert_eq!(reads(&seat, &mut native), ["", ""]);
    moves_the_focus_to("new", &seat, &native);
    everything_lands(&pump, &mut native);
    let marked = native.with_input_handler(|field| {
        let marked = field.marked_text_range();
        field.replace_and_mark_text_in_range(None, "한", Some(1..1));
        field.replace_text_in_range(None, "한");
        marked
    });
    assert_eq!(marked, Some(Some(0..1)), "the new line goes on composing");
    assert_eq!(reads(&seat, &mut native), ["", "한"]);
}

/// A phone's keyboard that finds another text in the middle of a word starts anew there.
#[gpui_kit::test]
fn a_word_begun_in_the_wait_reads_the_same_in_the_line_enter_opens(cx: &mut TestAppContext) {
    let (seat, mut native, pump, [old, _]) = page_of("keyboard-one-word", "", cx);
    let read = |native: &mut VisualTestContext| {
        let read = native.with_input_handler(|field| {
            let end = field.text_length_utf16()?;
            let text = field.text_for_range(0..end, &mut None)?;
            Some((text, field.selected_text_range(false)?.range))
        });
        read.flatten().expect("a field has the keys")
    };
    native.simulate_click(old, Default::default());
    native.simulate_input("Oak 2");
    everything_lands(&pump, &mut native);
    pump.hold();
    native.simulate_keystrokes("enter");
    assert_eq!(read(&mut native), (String::new(), 0..0));
    native.with_input_handler(|field| field.replace_text_in_range(None, "lo"));
    assert_eq!(read(&mut native), ("lo".into(), 2..2));
    moves_the_focus_to("new", &seat, &native);
    everything_lands(&pump, &mut native);
    assert_eq!(reads(&seat, &mut native), ["Oak 2", "lo"]);
    assert_eq!(read(&mut native), ("lo".into(), 2..2));
}

#[gpui_kit::test]
fn a_key_pressed_again_by_its_platform_is_read_where_the_answer_puts_the_focus(
    cx: &mut TestAppContext,
) {
    let (seat, mut native, pump, [old, _]) = page_of("keyboard-again", "", cx);
    native.press_kept_keys_again(|field, key| match key.keystroke.key.as_str() {
        "´" => field.replace_and_mark_text_in_range(None, "´", Some(1..1)),
        _ => field.replace_text_in_range(None, "é"),
    });
    native.simulate_click(old, Default::default());
    pump.hold();
    native.simulate_keystrokes("enter");
    native.update(|window, cx| window.blur(cx));
    draw_now(&mut native);
    let has_the_keys = native.update(|window, cx| window.focused(cx));
    assert!(
        has_the_keys.is_none(),
        "nothing has the keys while they are typed"
    );
    for key in ["´", "e"] {
        native.simulate_event(KeyDownEvent {
            keystroke: Keystroke {
                key: key.into(),
                key_char: Some(key.into()),
                modifiers: Default::default(),
            },
            is_held: false,
            prefer_character_input: false,
        });
    }
    assert_eq!(reads(&seat, &mut native), ["", ""]);
    moves_the_focus_to("new", &seat, &native);
    everything_lands(&pump, &mut native);
    assert_eq!(reads(&seat, &mut native), ["", "é"]);
}

#[cfg(feature = "page-reader")]
#[gpui_kit::test]
fn an_address_typed_in_a_line_is_by_hand_as_enter_is_pressed(cx: &mut TestAppContext) {
    let drawn = "https://drawn.example/";
    let (seat, mut native, pump, [old, _]) = page_of("keyboard-addresses", drawn, cx);
    let spends = |address: &str, native: &VisualTestContext| {
        let mounted = mounted_of(&seat, native);
        let mut locked = lock(&mounted);
        let Slot::Ready(view) = &mut locked.slot else {
            panic!("not seated")
        };
        view.by_hand.spends(address)
    };
    let typed = "https://typed.example/";
    native.simulate_click(old, Default::default());
    native.simulate_input(typed);
    everything_lands(&pump, &mut native);
    assert!(!spends(typed, &native), "typing alone gives nothing");
    native.simulate_keystrokes("enter");
    everything_lands(&pump, &mut native);
    assert!(spends(typed, &native));
    assert!(!spends(drawn, &native));
    native.simulate_keystrokes("enter");
    everything_lands(&pump, &mut native);
    assert!(!spends(typed, &native), "given at the press before");
}

#[gpui_kit::test]
fn a_paste_behind_its_key_is_written_once(cx: &mut TestAppContext) {
    let (seat, mut native, pump, [old, _]) = page_of("keyboard-pastes", "", cx);
    native.simulate_click(old, Default::default());
    pump.hold();
    let copied = ClipboardItem::new_string("Bo".into());
    native.write_to_clipboard(copied.clone());
    native.simulate_keystrokes("enter secondary-v");
    native.with_input_handler(|field| field.paste(copied));
    moves_the_focus_to("new", &seat, &native);
    everything_lands(&pump, &mut native);
    assert_eq!(reads(&seat, &mut native), ["", "Bo"]);
}

#[gpui_kit::test]
fn two_pastes_behind_a_key_each_write_their_own(cx: &mut TestAppContext) {
    let (seat, mut native, pump, [old, _]) = page_of("keyboard-two-pastes", "", cx);
    native.simulate_click(old, Default::default());
    pump.hold();
    let copies = |native: &mut VisualTestContext, words: &str| {
        native.write_to_clipboard(ClipboardItem::new_string(words.into()))
    };
    copies(&mut native, "Bo");
    native.simulate_keystrokes("enter secondary-v");
    copies(&mut native, "Oak");
    native.simulate_keystrokes("secondary-v");
    copies(&mut native, "Elm");
    moves_the_focus_to("new", &seat, &native);
    everything_lands(&pump, &mut native);
    assert_eq!(reads(&seat, &mut native), ["", "BoOak"]);
}

#[gpui_kit::test]
fn a_key_held_down_in_the_wait_goes_on_no_longer_than_it_is_held(cx: &mut TestAppContext) {
    let (seat, mut native, pump, [old, _]) = page_of("keyboard-repeats", "abc", cx);
    native.simulate_click(old, Default::default());
    pump.hold();
    native.simulate_keystrokes("enter");
    for is_held in [false, true, true] {
        native.simulate_event(KeyDownEvent {
            keystroke: Keystroke::parse("backspace").unwrap(),
            is_held,
            prefer_character_input: false,
        });
    }
    moves_the_focus_to("new", &seat, &native);
    everything_lands(&pump, &mut native);
    assert_eq!(reads(&seat, &mut native), ["", "ab"]);
}

#[gpui_kit::test]
fn a_press_puts_what_waits_where_the_keys_were_and_waits_for_no_answer(cx: &mut TestAppContext) {
    let (seat, mut native, pump, [old, new]) = page_of("keyboard-press", "", cx);
    native.simulate_click(old, Default::default());
    pump.hold();
    native.simulate_keystrokes("enter");
    native.simulate_input("ask");
    native.simulate_click(new, Default::default());
    native.simulate_input("Bo");
    assert_eq!(reads(&seat, &mut native), ["ask", "Bo"]);
    assert!(in_flight(&seat, &native), "with Enter's answer still out");
}

#[gpui_kit::test]
fn a_window_that_goes_to_the_back_keeps_nothing_waiting(cx: &mut TestAppContext) {
    let (seat, mut native, pump, [old, _]) = page_of("keyboard-back", "", cx);
    native.simulate_click(old, Default::default());
    pump.hold();
    native.simulate_keystrokes("enter");
    native.simulate_input("ask");
    native.deactivate_window();
    assert_eq!(reads(&seat, &mut native), ["ask", ""]);
    assert!(!is_waiting(&mut native));
}

#[gpui_kit::test]
fn a_call_past_a_slice_of_fuel_is_waited_for_no_longer(cx: &mut TestAppContext) {
    let (seat, mut native, pump, [old, _]) = page_of("keyboard-loops", "", cx);
    native.simulate_click(old, Default::default());
    pump.hold();
    native.simulate_keystrokes("enter");
    native.simulate_input("as");
    pump.past(1);
    native.run_until_parked();
    assert_eq!(reads(&seat, &mut native), ["as", ""]);
    native.simulate_keystrokes("enter k");
    assert_eq!(reads(&seat, &mut native), ["ask", ""]);
    pump.release_all();
}

#[gpui_kit::test]
fn a_state_asked_for_that_loops_is_waited_for_no_longer(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "keyboard-keeps";
    let (seat, mut native, pump) = kept_after_an_act(&network, cx, PROGRAM, two_lines(""));
    pump.at_once();
    let [old, _] = middles(&seat, &mut native);
    native.simulate_click(old, Default::default());
    pump.hold();
    native.simulate_keystrokes("enter");
    lands_and_is_kept(&pump, &mut native, "Enter");
    native.simulate_keystrokes("enter k");
    assert_eq!(reads(&seat, &mut native), ["", ""]);
    pump.past(1);
    native.run_until_parked();
    assert_eq!(reads(&seat, &mut native), ["k", ""]);
    crate::contract::testing::revives_for_test(false);
    pump.at_once();
    pump.release_all();
    native.run_until_parked();
}

#[gpui_kit::test]
fn a_view_that_dies_keeps_nothing_waiting(cx: &mut TestAppContext) {
    let (_seat, mut native, pump, [old, _]) = page_of("keyboard-dies", "", cx);
    native.simulate_click(old, Default::default());
    pump.hold();
    native.simulate_keystrokes("enter a");
    assert!(is_waiting(&mut native));
    pump.die();
    native.run_until_parked();
    assert!(!is_waiting(&mut native));
}

#[gpui_kit::test]
fn a_pane_put_away_keeps_nothing_waiting(cx: &mut TestAppContext) {
    let (seat, mut native, pump, [old, _]) = page_of("keyboard-put-away", "", cx);
    native.simulate_click(old, Default::default());
    pump.hold();
    native.simulate_keystrokes("enter a");
    assert!(is_waiting(&mut native));
    let _ = seat.update(&mut native, |seat, cx| seat.hide(cx));
    native.run_until_parked();
    assert!(!is_waiting(&mut native));
}

#[cfg(feature = "door")]
#[gpui_kit::test]
fn the_door_reads_once_what_waited_is_typed(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "keyboard-door";
    let (seats, seat, mut native, pump) = placed_by_seats(&network, cx, PROGRAM, &[two_lines("")]);
    let [old, _] = middles(&seat, &mut native);
    native.simulate_click(old, Default::default());
    pump.hold();
    native.simulate_keystrokes("enter a");
    commands(wire::WidgetCommand::FocusNext, &seat, &native);
    pump.at_once();
    assert_eq!(pump.release_all(), 1);
    native.run_until_parked();
    assert!(!in_flight(&seat, &native), "the answer landed");
    let read = std::rc::Rc::new(std::cell::Cell::new(false));
    let done = read.clone();
    let window = native.update(|window, _| window.window_handle());
    native
        .spawn(async move |mut cx| {
            door_settles(seats, window, None, &mut cx).await;
            done.set(true);
        })
        .detach();
    native.run_until_parked();
    assert!(!read.get(), "the letter still waits for the focus to move");
    two_frames(&mut native);
    assert!(read.get());
    assert_eq!(reads(&seat, &mut native), ["", "a"]);
}

fn written_by_tick(seat: &Entity<Seat>, native: &VisualTestContext) -> Vec<Vec<String>> {
    let mounted = mounted_of(seat, native);
    let locked = lock(&mounted);
    let Slot::Ready(view) = &locked.slot else {
        panic!("not seated");
    };
    let written = |events: &Vec<wire::Event>| -> Vec<String> {
        let texts = events.iter().filter_map(|event| match event {
            wire::Event::Text { change, .. } => Some(change.text.clone()),
            _ => None,
        });
        texts.collect()
    };
    let ticks = view.ticked_with.iter().map(written);
    ticks.filter(|texts| !texts.is_empty()).collect()
}

#[gpui_kit::test]
fn a_syllable_taken_out_for_a_fuller_one_never_leaves_the_view_an_empty_line(
    cx: &mut TestAppContext,
) {
    let (seat, mut native, pump, [old, _]) = page_of("keyboard-syllable", "", cx);
    native.simulate_click(old, Default::default());
    native.with_input_handler(|field| field.replace_text_in_range(None, "하"));
    everything_lands(&pump, &mut native);
    assert_eq!(written_by_tick(&seat, &native), [["하"]]);
    native.with_input_handler(|field| {
        field.replace_text_in_range(Some(0..1), "");
        field.replace_text_in_range(None, "한");
    });
    everything_lands(&pump, &mut native);
    assert_eq!(reads(&seat, &mut native), ["한", ""]);
    assert_eq!(
        written_by_tick(&seat, &native),
        [vec!["하"], vec!["", "한"]],
        "one touch of the keyboard is one tick"
    );
}
