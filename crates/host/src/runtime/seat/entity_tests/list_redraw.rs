use super::*;

fn list(rows: Vec<wire::Node>) -> wire::Frame {
    let id = wire::ElementIdWire::Name("items".into());
    wire::Frame {
        root: Some(wire::Node::List {
            path: vec![id.clone()],
            id,
            item_count: 1,
            alignment: wire::ListAlignment::Top,
            overdraw: 0.,
            sizing: wire::ListSizingBehavior::Auto,
            following_tail: false,
            revision: 0,
            commands: Vec::new(),
            request_handler: 1,
            scroll_handler: None,
            range_start: 0,
            style: crate::render::test_style(gpui_kit::StyleRefinement::default().size_full()),
            interactivity: Default::default(),
            children: rows,
        }),
        ..Default::default()
    }
}

fn answer(cx: &mut TestAppContext, reply: wire::Frame) -> usize {
    cx.update(crate::perf::draws::told::listen);
    let network = crate::runtime::Network::new();
    let quiet = wire::Frame {
        unchanged: true,
        ..Default::default()
    };
    let program = "list-redraw";
    crate::runtime::seat_ticking_for_test(&network, program, 0, &[list(vec![]), reply, quiet]);
    let (seat, _, native) = open(&network, cx, program, false);
    let mounted = mounted_of(&seat, &native);
    let locked = mounted.lock().unwrap();
    let Slot::Ready(view) = &locked.slot else {
        panic!("the list is seated")
    };
    view.ticked_with
        .iter()
        .flatten()
        .filter(|event| matches!(event, wire::Event::ListRequest { .. }))
        .count()
}

#[gpui_kit::test]
#[should_panic(expected = "layout stalled: list-redraw")]
fn redrawing_the_missing_row_as_missing_fails_before_another_draw(cx: &mut TestAppContext) {
    answer(cx, list(vec![]));
}

#[gpui_kit::test]
fn providing_the_requested_row_settles_the_draw(cx: &mut TestAppContext) {
    assert_eq!(answer(cx, list(vec![wire::Node::empty()])), 1);
    let drawn = crate::perf::draws::told::drawn_for("program");
    assert!(!drawn.is_empty(), "the row is said to be the program's");
}

#[gpui_kit::test]
fn no_redraw_needs_no_rows(cx: &mut TestAppContext) {
    let unchanged = wire::Frame {
        unchanged: true,
        ..Default::default()
    };
    assert_eq!(answer(cx, unchanged), 1);
}
