//! What a person sees in a pane's place from the press that opens another screen there to that screen whole.
use crate::runtime::{Intent, Roster, intent_for_test, seat_drawing_for_test};
use crate::shell::entities::Spot;
use crate::shell::layers::tests::{frame, line, pane, pop_out, run_spot, tree_renders};
use crate::shell::panes_tests::{bare_desk, console, key};
use crate::shell::{PaneMessage, WindowRoot, layout};
use ducktape_host::motion::LONGEST_KEPT;
use gpui_kit::{Entity, Modifiers, Styled as _, TestAppContext, VisualTestContext, point, px};
use std::cell::Cell;
use std::rc::Rc;

fn opens(program: &'static str, view: &Entity<WindowRoot>, native: &mut VisualTestContext) {
    run_spot(view, Spot::Open(program), native);
    frames(native);
}

fn frames(native: &mut VisualTestContext) {
    native.run_until_parked();
    for _ in 0..4 {
        frame(native);
    }
}

fn words(native: &mut VisualTestContext) -> Vec<String> {
    native.update(|window, _| {
        let painted = window.painted_words();
        painted.map(|(words, _)| words.to_string()).collect()
    })
}

fn seen<'a>(screens: &[&'a str], native: &mut VisualTestContext) -> Option<&'a str> {
    let painted = words(native);
    let screen_of = |words: &String| screens.iter().copied().find(|screen| screen == words);
    painted.iter().rev().find_map(screen_of)
}

fn in_front(view: &Entity<WindowRoot>, native: &mut VisualTestContext) -> Option<&'static str> {
    native.update(|_, cx| view.read(cx).layout(cx).front_pane()?.program())
}

fn keeps_something(view: &Entity<WindowRoot>, native: &mut VisualTestContext) -> bool {
    native.update(|_, cx| {
        let panes = view.read(cx).panes.clone();
        !panes.read(cx).kept.over.is_empty()
    })
}

#[gpui_kit::test]
fn a_press_turns_one_screen_into_the_next(cx: &mut TestAppContext) {
    const FIRST: &str = "kept-turned-from-view";
    const NEXT: &str = "kept-turned-to-view";
    let _on = crate::perf::on_for_test();
    let (app, _, view, mut native) = console(cx);
    seat_drawing_for_test(&app.net.network, FIRST, 400, line("first"));
    opens(FIRST, &view, &mut native);
    let seen = |native: &mut VisualTestContext| seen(&["first", "next"], native);
    assert_eq!(seen(&mut native), Some("first"));
    let renders = tree_renders(FIRST);

    opens(NEXT, &view, &mut native);
    assert_eq!(in_front(&view, &mut native), Some(NEXT));
    assert_eq!(
        seen(&mut native),
        Some("first"),
        "the next is still to come"
    );
    assert_eq!(
        tree_renders(FIRST),
        renders,
        "what is kept is drawn already"
    );

    seat_drawing_for_test(&app.net.network, NEXT, 400, line("next"));
    for _ in 0..8 {
        frame(&mut native);
        assert!(seen(&mut native).is_some(), "nothing stood there");
    }
    assert_eq!(seen(&mut native), Some("next"));
    assert!(!words(&mut native).contains(&"first".to_owned()));
    assert!(!keeps_something(&view, &mut native));
}

#[gpui_kit::test]
fn a_screen_that_takes_long_is_said_to_load(cx: &mut TestAppContext) {
    const FIRST: &str = "kept-until-a-wait-view";
    const NEXT: &str = "kept-never-comes-view";
    let (app, _, view, mut native) = console(cx);
    seat_drawing_for_test(&app.net.network, FIRST, 400, line("first"));
    opens(FIRST, &view, &mut native);
    opens(NEXT, &view, &mut native);
    assert_eq!(seen(&["first"], &mut native), Some("first"));
    ducktape_host::frames::deliver(&mut native, 2 * LONGEST_KEPT.duration);
    assert_eq!(seen(&["first"], &mut native), None);
    assert!(!keeps_something(&view, &mut native));
}

#[gpui_kit::test]
fn a_tab_whose_screen_stands_is_shown_at_once(cx: &mut TestAppContext) {
    const FIRST: &str = "kept-tab-one-view";
    const NEXT: &str = "kept-tab-two-view";
    let (app, _, view, mut native) = console(cx);
    for (program, word) in [(FIRST, "first"), (NEXT, "next")] {
        seat_drawing_for_test(&app.net.network, program, 400, line(word));
        opens(program, &view, &mut native);
    }
    assert_eq!(seen(&["first", "next"], &mut native), Some("next"));
    opens(FIRST, &view, &mut native);
    assert_eq!(seen(&["first", "next"], &mut native), Some("first"));
    assert!(!keeps_something(&view, &mut native));
}

#[gpui_kit::test]
fn a_screen_passed_by_before_it_came_is_never_seen(cx: &mut TestAppContext) {
    const FIRST: &str = "kept-passing-from-view";
    const PASSED: &str = "kept-passed-by-view";
    const NEXT: &str = "kept-passing-to-view";
    let (app, _, view, mut native) = console(cx);
    seat_drawing_for_test(&app.net.network, FIRST, 400, line("first"));
    opens(FIRST, &view, &mut native);
    opens(PASSED, &view, &mut native);
    opens(NEXT, &view, &mut native);
    assert_eq!(seen(&["first"], &mut native), Some("first"));
    seat_drawing_for_test(&app.net.network, NEXT, 400, line("next"));
    frames(&mut native);
    assert_eq!(seen(&["first", "next"], &mut native), Some("next"));
}

#[gpui_kit::test]
fn a_tab_brought_up_by_a_link_is_seen_first_where_the_link_leads(cx: &mut TestAppContext) {
    const FROM: &str = "kept-link-from-view";
    const LINKED: &str = "kept-link-to-view";
    let (app, _, view, mut native) = console(cx);
    let roster = Roster::listing(&[FROM, LINKED]);
    app.rail
        .update(&mut native, |rail, cx| rail.read_off(roster, cx));
    for (program, word) in [(LINKED, "linked"), (FROM, "from")] {
        seat_drawing_for_test(&app.net.network, program, 400, line(word));
        opens(program, &view, &mut native);
    }
    let instance = |program: &str, native: &mut VisualTestContext| {
        native.update(|_, cx| {
            let layout = view.read(cx).layout(cx);
            let mut panes = layout.panes.iter();
            let pane = panes.find(|pane| pane.program() == Some(program));
            pane.expect("its pane is open").instance
        })
    };
    let (from, linked) = (instance(FROM, &mut native), instance(LINKED, &mut native));
    let left_its_place = Rc::new(Cell::new(false));
    native.update(|_, cx| {
        let seat = app.seats.read(cx).seat(linked).expect("it is seated");
        assert!(seat.read(cx).has_come());
        let left_its_place = left_its_place.clone();
        cx.observe(&seat, move |seat, cx| {
            left_its_place.set(left_its_place.get() || !seat.read(cx).has_come());
        })
        .detach();
    });
    let link = Intent::OpenLink(format!("duck://{LINKED}/room/7"));
    intent_for_test(&app.net.network, FROM, from, link);
    for _ in 0..2 {
        app.seats.update(&mut native, |seats, cx| seats.settle(cx));
        frames(&mut native);
    }
    assert_eq!(in_front(&view, &mut native), Some(LINKED));
    assert_eq!(
        instance(LINKED, &mut native),
        linked,
        "the tab that was open"
    );
    assert!(left_its_place.get());
    assert_eq!(seen(&["from", "linked"], &mut native), Some("linked"));
}

#[gpui_kit::test]
fn a_place_just_split_off_keeps_nothing(cx: &mut TestAppContext) {
    const FIRST: &str = "kept-split-from-view";
    const NEXT: &str = "kept-split-off-view";
    let (app, _, view, mut native) = console(cx);
    seat_drawing_for_test(&app.net.network, FIRST, 400, line("first"));
    opens(FIRST, &view, &mut native);
    opens(NEXT, &view, &mut native);
    pane(&view, PaneMessage::Carry(layout::Side::Right), &mut native);
    frames(&mut native);
    let shown = native.update(|_, cx| view.read(cx).layout(cx).shown().len());
    assert_eq!(shown, 2);
    assert!(!keeps_something(&view, &mut native));
    let first = words(&mut native);
    let first = first.iter().filter(|words| *words == "first");
    assert_eq!(first.count(), 1);
}

#[gpui_kit::test]
fn a_program_opens_again_while_the_picture_of_its_closed_tab_stays(cx: &mut TestAppContext) {
    const PROGRAM: &str = "kept-closed-view";
    let (app, _, view, mut native) = console(cx);
    seat_drawing_for_test(&app.net.network, PROGRAM, 400, line("closed"));
    opens(PROGRAM, &view, &mut native);
    key(&mut native, "secondary-w");
    frames(&mut native);
    assert_ne!(in_front(&view, &mut native), Some(PROGRAM));
    assert!(keeps_something(&view, &mut native));

    seat_drawing_for_test(&app.net.network, PROGRAM, 400, line("again"));
    opens(PROGRAM, &view, &mut native);
    assert_eq!(seen(&["closed", "again"], &mut native), Some("again"));
}

#[gpui_kit::test]
fn the_bare_desk_stays_until_a_screen_has_come_over_it(cx: &mut TestAppContext) {
    const NEXT: &str = "bare-desk";
    let (app, _, view, mut native) = console(cx);
    let stood = words(&mut native);
    bare_desk(&app, &view, &mut native);
    frames(&mut native);
    let mut desk = words(&mut native);
    desk.retain(|words| !stood.contains(words));
    assert!(!desk.is_empty(), "the bare desk says what may be done");
    let says_all = |native: &mut VisualTestContext| {
        let painted = words(native);
        desk.iter().all(|words| painted.contains(words))
    };
    assert!(says_all(&mut native));
    opens(NEXT, &view, &mut native);
    assert_eq!(in_front(&view, &mut native), Some(NEXT));
    assert!(says_all(&mut native), "{desk:?}: {:?}", words(&mut native));
    seat_drawing_for_test(&app.net.network, NEXT, 400, line("next"));
    frames(&mut native);
    assert!(words(&mut native).contains(&"next".to_owned()));
    assert!(!says_all(&mut native));
}

fn field() -> view_wire::Node {
    let mut at_the_top = gpui_kit::div().w(px(200.)).h(px(24.));
    view_wire::Node::Field {
        options: Box::new(view_wire::InputOptions {
            label: "Search".into(),
            ..Default::default()
        }),
        id: view_wire::ElementIdWire::Name("search".into()),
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
        style: crate::render::test_style(at_the_top.style().clone()),
        language: None,
        drawn_tokens: Default::default(),
        children: Vec::new(),
    }
}

#[gpui_kit::test]
fn the_desk_that_stood_for_unread_programs_is_not_kept(cx: &mut TestAppContext) {
    const PROGRAM: &str = "kept-left-out-while-unread";
    let (app, _, view, mut native) = console(cx);
    opens(PROGRAM, &view, &mut native);
    let reads = |roster: Roster, native: &mut VisualTestContext| {
        app.rail
            .update(native, |rail, cx| rail.read_off(roster, cx));
        frames(native);
        native.update(|_, cx| view.read(cx).layout(cx).shown().len())
    };
    let shown = reads(Roster::unlisted("no route"), &mut native);
    assert_eq!(shown, 0, "the desk says why");
    let shown = reads(Roster::listing(&[PROGRAM]), &mut native);
    assert_eq!(shown, 1);
    assert!(!keeps_something(&view, &mut native));
}

#[gpui_kit::test]
fn a_pane_that_went_to_a_window_of_its_own_is_drawn_there_alone(cx: &mut TestAppContext) {
    const GOES: &str = "kept-goes-out-view";
    const BEHIND: &str = "kept-behind-it-view";
    let (app, console, view, mut native) = console(cx);
    opens(BEHIND, &view, &mut native);
    seat_drawing_for_test(&app.net.network, GOES, 400, line("goes"));
    opens(GOES, &view, &mut native);
    pop_out(&app, console, &view, &mut native);
    frames(&mut native);
    assert_eq!(in_front(&view, &mut native), Some(BEHIND));
    assert_eq!(seen(&["goes"], &mut native), None);
    assert!(!keeps_something(&view, &mut native));
}

#[gpui_kit::test]
fn no_press_or_key_reaches_what_is_kept(cx: &mut TestAppContext) {
    const FIRST: &str = "kept-with-a-field-view";
    const NEXT: &str = "kept-over-a-field-view";
    let (app, _, view, mut native) = console(cx);
    seat_drawing_for_test(&app.net.network, FIRST, 400, field());
    opens(FIRST, &view, &mut native);
    let place = native.update(|window, _| {
        let first = format!("seat/{FIRST}");
        let mut drawn = window.drawn_as(&first);
        drawn.next().expect("the first stands").origin
    });
    let in_the_field = place + point(px(20.), px(12.));
    let pressed = |native: &mut VisualTestContext| {
        native.simulate_click(in_the_field, Modifiers::none());
        frames(native);
        native.update(|window, cx| window.focused(cx))
    };
    let field = pressed(&mut native);
    assert!(field.is_some(), "a press puts the keys in the field");

    opens(NEXT, &view, &mut native);
    assert!(keeps_something(&view, &mut native));
    assert_ne!(pressed(&mut native), field, "by a press");
    for _ in 0..24 {
        key(&mut native, "tab");
        assert_ne!(
            native.update(|window, cx| window.focused(cx)),
            field,
            "by Tab"
        );
    }
}
