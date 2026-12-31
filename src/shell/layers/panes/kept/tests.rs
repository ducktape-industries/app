//! What a person sees in a pane's place from the press that opens another screen there to that screen whole.
use crate::runtime::{Intent, Roster, intent_for_test, seat_drawing_for_test, seat_empty_for_test};
use crate::shell::entities::{Entities, SettingsPage, Spot};
use crate::shell::layers::tests::{
    self, frame, line, open_now, pane, pop_out, popped, run_spot, tree_renders,
};
use crate::shell::panes_tests::{bare_desk, console, key};
use crate::shell::{PaneMessage, WindowRoot, layout};
use ducktape_host::contract::testing::{TestHost, host_for_test};
use gpui_kit::{
    Entity, LOADING_DELAY, Modifiers, Styled as _, TestAppContext, VisualTestContext, point, px,
};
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

fn last_tab_seen(
    programs: &[&'static str],
    app: &Entities,
    native: &mut VisualTestContext,
) -> Option<&'static str> {
    let labels: Vec<_> = native.update(|_, cx| {
        let rows = app.rail.read(cx).rows();
        let label = |&program: &&'static str| {
            let content = layout::Content::View(program);
            crate::shell::panes::label(rows, content)
                .english()
                .to_string()
        };
        programs.iter().map(label).collect()
    });
    let labels: Vec<_> = labels.iter().map(String::as_str).collect();
    let last = seen(&labels, native)?;
    let nth = labels.iter().position(|label| *label == last)?;
    Some(programs[nth])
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
    ducktape_host::frames::deliver(&mut native, 2 * LOADING_DELAY);
    assert_eq!(seen(&["first"], &mut native), None);
    assert!(!keeps_something(&view, &mut native));
}

fn reads_and_says(words: &str) -> view_wire::Node {
    let mut unseen = gpui_kit::div().opacity(0.);
    let enter = view_wire::Enter {
        pose: view_wire::Pose {
            style: Some(crate::render::test_style(unseen.style().clone())),
            ..Default::default()
        },
        timing: view_wire::Timing {
            duration_ms: 1,
            delay_ms: LOADING_DELAY.as_millis() as u32,
            curve: Default::default(),
        },
        joining: false,
    };
    let interactivity = view_wire::Interactivity {
        aria: view_wire::Aria {
            busy: true,
            ..Default::default()
        },
        motion: Some(Box::new(view_wire::Motion {
            enter: Some(enter),
            ..Default::default()
        })),
        ..Default::default()
    };
    view_wire::Node::Container(view_wire::ContainerNode {
        id: Some(view_wire::ElementIdWire::Name("reads".into())),
        style: crate::render::test_style(gpui_kit::StyleRefinement::default()),
        interactivity: Some(Box::new(interactivity)),
        children: vec![line(words)],
    })
}

#[gpui_kit::test]
fn a_screen_says_that_it_reads_in_the_frame_in_which_what_stood_goes(cx: &mut TestAppContext) {
    const FIRST: &str = "kept-over-a-sign-view";
    const NEXT: &str = "kept-that-reads-view";
    let (app, _, view, mut native) = console(cx);
    seat_drawing_for_test(&app.net.network, FIRST, 400, line("first"));
    opens(FIRST, &view, &mut native);
    opens(NEXT, &view, &mut native);
    seat_drawing_for_test(&app.net.network, NEXT, 400, reads_and_says("reads"));
    let interval = native
        .update(|window, cx| window.refresh_interval(cx))
        .expect("the test display says how often it draws");
    let frames = 2 * LOADING_DELAY.as_nanos() / interval.as_nanos();
    for _ in 0..frames {
        let says = match keeps_something(&view, &mut native) {
            true => "first",
            false => "reads",
        };
        assert_eq!(seen(&["first", "reads"], &mut native), Some(says));
        ducktape_host::frames::deliver(&mut native, interval);
    }
    assert_eq!(seen(&["first", "reads"], &mut native), Some("reads"));
}

#[gpui_kit::test]
fn a_tab_and_its_screen_turn_in_one_step(cx: &mut TestAppContext) {
    const FIRST: &str = "strip-one";
    const NEXT: &str = "strip-two";
    let (app, _, view, mut native) = console(cx);
    seat_drawing_for_test(&app.net.network, FIRST, 400, line("first"));
    opens(FIRST, &view, &mut native);
    let tab = |native: &mut VisualTestContext| last_tab_seen(&[FIRST, NEXT], &app, native);
    assert_eq!(tab(&mut native), Some(FIRST));

    opens(NEXT, &view, &mut native);
    assert_eq!(in_front(&view, &mut native), Some(NEXT));
    assert_eq!(seen(&["first", "next"], &mut native), Some("first"));
    assert_eq!(tab(&mut native), Some(FIRST), "over the screen that stood");

    seat_drawing_for_test(&app.net.network, NEXT, 400, line("next"));
    frames(&mut native);
    assert_eq!(seen(&["first", "next"], &mut native), Some("next"));
    assert_eq!(tab(&mut native), Some(NEXT));
}

#[gpui_kit::test]
fn each_press_turns_the_tab_and_its_place_however_long_the_screens_take(cx: &mut TestAppContext) {
    const FIRST: &str = "strip-stood";
    const NEXT: &str = "strip-waited";
    const LAST: &str = "strip-last";
    let (app, _, view, mut native) = console(cx);
    seat_drawing_for_test(&app.net.network, FIRST, 400, line("first"));
    opens(FIRST, &view, &mut native);
    for pressed in [NEXT, LAST] {
        opens(pressed, &view, &mut native);
        ducktape_host::frames::deliver(&mut native, 2 * LOADING_DELAY);
        let tab = last_tab_seen(&[FIRST, NEXT, LAST], &app, &mut native);
        assert_eq!(tab, Some(pressed));
        let stood = seen(&["first"], &mut native);
        assert_eq!(stood, None, "the first screen stands under {pressed}'s tab");
    }
    assert!(!keeps_something(&view, &mut native));
}

#[gpui_kit::test]
fn presses_that_follow_each_other_faster_than_a_wait_share_the_wait_of_the_first(
    cx: &mut TestAppContext,
) {
    const STOOD: &str = "quick-stood";
    const PASSED: &str = "quick-passed-by";
    const LAST: &str = "quick-last";
    let (app, _, view, mut native) = console(cx);
    seat_drawing_for_test(&app.net.network, STOOD, 400, line("stood"));
    opens(STOOD, &view, &mut native);
    let tab = |native: &mut VisualTestContext| last_tab_seen(&[STOOD, PASSED, LAST], &app, native);
    let fills = |native: &mut VisualTestContext| {
        native.update(|window, _| {
            let quads = window.painted_quads().into_iter();
            let fills = quads.filter_map(|quad| quad.background.as_solid());
            fills.filter(|fill| fill.a > 0.).count()
        })
    };
    let half_a_wait = LOADING_DELAY / 2;
    opens(PASSED, &view, &mut native);
    ducktape_host::frames::deliver(&mut native, half_a_wait);
    assert_eq!(tab(&mut native), Some(STOOD));
    opens(LAST, &view, &mut native);
    ducktape_host::frames::deliver(&mut native, half_a_wait + LOADING_DELAY / 10);
    assert_eq!(tab(&mut native), Some(LAST));
    assert_eq!(seen(&["stood"], &mut native), None);
    let as_what_stood_goes = fills(&mut native);
    ducktape_host::frames::deliver(&mut native, 2 * LOADING_DELAY);
    let once_it_waited_alone = fills(&mut native);
    assert_eq!(
        as_what_stood_goes, once_it_waited_alone,
        "it was left blank"
    );
}

fn opens_for_a_link(
    program: &'static str,
    view: &Entity<WindowRoot>,
    native: &mut VisualTestContext,
) {
    native.update(|_, cx| {
        let desk = view.read(cx).desk.clone();
        desk.update(cx, |desk, cx| {
            desk.open_for_link(program, layout::Seat::Any, cx)
        });
    });
    frames(native);
}

#[gpui_kit::test]
fn a_pane_waits_for_its_own_name(cx: &mut TestAppContext) {
    const PROGRAM: &str = "desk-unread-title";
    let (app, _, view, mut native) = console(cx);
    crate::runtime::seat_reading_for_test(&app.net.network, PROGRAM, false);
    app.rail.update(&mut native, |rail, cx| {
        rail.read_off(Roster::listing(&[PROGRAM]), cx)
    });
    opens(PROGRAM, &view, &mut native);
    native.executor().advance_clock(LOADING_DELAY);
    frames(&mut native);
    let painted = words(&mut native);
    assert!(painted.iter().any(|line| line == "Screen"), "{painted:?}");
    assert!(
        !painted
            .iter()
            .any(|line| line.contains("Desk unread title"))
    );
    crate::runtime::seat_listed_for_test(&app.net.network, PROGRAM, "News", false);
    app.rail.update(&mut native, |rail, cx| rail.refresh(cx));
    frames(&mut native);
    assert_eq!(seen(&["News"], &mut native), Some("News"));
}

#[gpui_kit::test]
fn a_tab_a_link_opened_turns_with_its_name(cx: &mut TestAppContext) {
    const FIRST: &str = "strip-named-from";
    const LINKED: &str = "strip-named-to";
    let (app, _, view, mut native) = console(cx);
    native.update(|_, cx| cx.set_reduce_motion(false));
    seat_drawing_for_test(&app.net.network, FIRST, 400, line("first"));
    opens(FIRST, &view, &mut native);
    opens_for_a_link(LINKED, &view, &mut native);
    assert_eq!(in_front(&view, &mut native), Some(LINKED));
    let tab = |native: &mut VisualTestContext| last_tab_seen(&[FIRST, LINKED], &app, native);
    assert_eq!(tab(&mut native), Some(FIRST));
    native.executor().advance_clock(LOADING_DELAY);
    native.run_until_parked();
    assert_eq!(tab(&mut native), Some(LINKED));
}

#[gpui_kit::test]
fn a_tab_whose_view_never_comes_has_its_name_as_it_turns(cx: &mut TestAppContext) {
    const FIRST: &str = "strip-before-nothing";
    const LINKED: &str = "strip-over-nothing";
    let (app, _, view, mut native) = console(cx);
    seat_drawing_for_test(&app.net.network, FIRST, 400, line("first"));
    opens(FIRST, &view, &mut native);
    seat_empty_for_test(&app.net.network, LINKED);
    opens_for_a_link(LINKED, &view, &mut native);
    assert_eq!(in_front(&view, &mut native), Some(LINKED));
    assert!(
        !keeps_something(&view, &mut native),
        "it says why none comes"
    );
    let tab = last_tab_seen(&[FIRST, LINKED], &app, &mut native);
    assert_eq!(tab, Some(LINKED));
}

#[gpui_kit::test]
fn a_press_on_the_strip_meets_the_tab_that_came(cx: &mut TestAppContext) {
    const FIRST: &str = "strip-behind";
    const NEXT: &str = "strip-closed-at-once";
    let (app, _, view, mut native) = console(cx);
    seat_drawing_for_test(&app.net.network, FIRST, 400, line("first"));
    opens(FIRST, &view, &mut native);
    opens(NEXT, &view, &mut native);
    let tab = last_tab_seen(&[FIRST, NEXT], &app, &mut native);
    assert_eq!(tab, Some(FIRST), "what stood is seen still");
    native.update(|window, cx| {
        let front = view.read(cx).layout(cx).focused();
        let close = tests::native(None, &format!("pane/{front}/close"), window, cx);
        let pressed = ducktape_host::ax::natives::press(&close, "click", window, cx);
        assert_eq!(pressed, Ok(()));
    });
    frames(&mut native);
    assert_eq!(in_front(&view, &mut native), Some(FIRST));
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
    let its_name_is_out = native.update(|_, cx| {
        let layout = view.read(cx).layout(cx);
        let mut panes = layout.panes.iter();
        let pane = panes.find(|pane| pane.instance == linked);
        pane.expect("its pane is open").name_is_out()
    });
    assert!(!its_name_is_out, "it stands whole, and named nothing");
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
fn the_bare_desk_stays_until_the_screen_over_it_is_a_wait(cx: &mut TestAppContext) {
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
    let its_words = |native: &mut VisualTestContext| {
        native.update(|window, _| {
            let painted = window.painted_words();
            let its_own = painted.filter(|(words, _)| desk.contains(&words.to_string()));
            its_own
                .map(|(words, at)| (words.to_string(), at))
                .collect::<Vec<_>>()
        })
    };
    assert!(says_all(&mut native));
    let stood = its_words(&mut native);
    opens(NEXT, &view, &mut native);
    assert_eq!(in_front(&view, &mut native), Some(NEXT));
    assert_eq!(its_words(&mut native), stood, "nothing moved");
    ducktape_host::frames::deliver(&mut native, 2 * LOADING_DELAY);
    assert!(its_words(&mut native).is_empty(), "the press is not heard");
    assert!(!keeps_something(&view, &mut native));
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

/// A row of Settings, in its own window or over the desk, opens a screen that is still to come: the one beneath,
/// which nobody asked for, is never seen in its place.
#[gpui_kit::test]
fn what_lay_beneath_settings_is_not_kept_for_what_opens_from_there(cx: &mut TestAppContext) {
    let hosts = [
        (TestHost::Desktop, ["kept-behind-view", "kept-forward-view"]),
        (
            TestHost::OverCurrent,
            ["kept-beneath-view", "kept-above-view"],
        ),
    ];
    for (host, [beneath, opened]) in hosts {
        let (app, desk, view, mut native) = console(cx);
        native.update(|window, _| window.activate_window());
        seat_drawing_for_test(&app.net.network, beneath, 400, line("beneath"));
        opens(beneath, &view, &mut native);
        host_for_test(host);
        (app.windows).update(&mut native, |windows, cx| {
            windows.open_settings(Some(SettingsPage::Networks), cx)
        });
        frames(&mut native);
        if host == TestHost::Desktop {
            let (_, settings, _) = popped(&app, desk, &mut native);
            native
                .update(|_, cx| settings.update(cx, |_, window, _| window.activate_window()))
                .expect("the Settings window");
            native.run_until_parked();
        }

        let net = app.net.clone();
        (app.windows).update(&mut native, |windows, cx| {
            windows.open_place(opened, None, &net, cx)
        });
        for _ in 0..4 {
            frame(&mut native);
            assert_eq!(seen(&["beneath"], &mut native), None, "{host:?}");
        }
        assert_eq!(in_front(&view, &mut native), Some(opened));
        assert_eq!(open_now(&view, &mut native), None);
        seat_drawing_for_test(&app.net.network, opened, 400, line("opened"));
        frames(&mut native);
        assert_eq!(
            seen(&["beneath", "opened"], &mut native),
            Some("opened"),
            "{host:?}"
        );
    }
}
