use super::*;
use gpui_kit::Keystroke;

fn line(tree: &Entity<ViewTree>, cx: &impl gpui_kit::AppContext) -> Entity<InputState> {
    tree.read_with(cx, |tree, _| {
        tree.first_input_for_test().expect("a one-line field")
    })
}

fn mounted(
    root: wire::Node,
    cx: &mut gpui_kit::TestAppContext,
) -> (Entity<ViewTree>, gpui_kit::VisualTestContext) {
    cx.update(gpui_kit::init);
    let window = cx.open_window(size(px(400.), px(300.)), |_, _| ViewTree::new(root));
    let tree = window.root(cx).unwrap();
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    native.update(crate::render::draw_frame);
    (tree, native)
}

fn focus(
    tree: &Entity<ViewTree>,
    native: &mut gpui_kit::VisualTestContext,
    path: &[wire::ElementIdWire],
) {
    native.update(|window, cx| {
        tree.update(cx, |tree, cx| {
            tree.execute_widget_command(
                wire::WidgetCommand::Focus {
                    target: path.to_vec(),
                },
                window,
                cx,
            )
            .unwrap();
        });
        crate::render::draw_frame(window, cx);
    });
}

fn text(tree: &Entity<ViewTree>, native: &mut gpui_kit::VisualTestContext) -> String {
    native.update(|window, cx| {
        crate::render::draw_frame(window, cx);
        let tree = tree.read(cx);
        tree.fields.values().next().expect("a field").value(cx)
    })
}

fn text_at(
    tree: &Entity<ViewTree>,
    native: &mut gpui_kit::VisualTestContext,
    path: &[wire::ElementIdWire],
) -> String {
    native.update(|window, cx| {
        crate::render::draw_frame(window, cx);
        tree.read(cx).fields[path].value(cx)
    })
}

const UNDO: &str = if cfg!(target_os = "macos") {
    "cmd-z"
} else {
    "ctrl-z"
};

const REDO: &str = if cfg!(target_os = "macos") {
    "cmd-shift-z"
} else {
    "ctrl-y"
};

fn pressed(native: &mut gpui_kit::VisualTestContext, keys: &[&'static str]) {
    native.update(|window, cx| {
        for key in keys {
            window.dispatch_keystroke(Keystroke::parse(key).unwrap(), cx);
            crate::render::draw_frame(window, cx);
        }
    });
    native.run_until_parked();
}

fn told(events: &Rc<RefCell<Vec<wire::Event>>>) -> Vec<String> {
    events
        .borrow()
        .iter()
        .filter_map(|event| match event {
            wire::Event::Text { change, .. } => Some(change.text.clone()),
            _ => None,
        })
        .collect()
}

fn last_change(events: &Rc<RefCell<Vec<wire::Event>>>) -> wire::TextChange {
    events
        .borrow()
        .iter()
        .filter_map(|event| match event {
            wire::Event::Text { change, .. } => Some(change.clone()),
            _ => None,
        })
        .next_back()
        .expect("the view heard a change")
}

fn replace_in(
    generation: u64,
    target: &[wire::ElementIdWire],
    revision: u64,
    range: std::ops::Range<usize>,
    text: &str,
) -> wire::WidgetCommand {
    wire::WidgetCommand::Replace {
        target: target.to_vec(),
        generation,
        revision,
        range: range.clone().into(),
        text: text.into(),
        token: None,
        cursor: wire::TextRange::caret(range.start + text.len()),
    }
}

fn replace(
    target: &[wire::ElementIdWire],
    revision: u64,
    range: std::ops::Range<usize>,
    text: &str,
) -> wire::WidgetCommand {
    replace_in(1, target, revision, range, text)
}

fn others(range: std::ops::Range<usize>, text: &str) -> wire::TakenEdit {
    wire::TakenEdit {
        range: range.into(),
        text: text.into(),
        token: None,
    }
}

fn put_in(
    tree: &Entity<ViewTree>,
    native: &mut gpui_kit::VisualTestContext,
    revision: u64,
    edits: Vec<wire::TakenEdit>,
) {
    native.update(|window, cx| {
        let command = wire::WidgetCommand::TakeIn {
            target: vec![named_id("doc")],
            generation: 1,
            revision,
            edits,
        };
        tree.update(cx, |tree, cx| {
            tree.execute_widget_command(command, window, cx).unwrap()
        });
    });
    native.run_until_parked();
}

fn document(
    text: &str,
    cx: &mut gpui_kit::TestAppContext,
) -> (Entity<ViewTree>, gpui_kit::VisualTestContext) {
    let look = div().w(px(240.)).h(px(80.)).style().clone();
    let (tree, mut native) = mounted(area("doc", None, text, look), cx);
    focus(&tree, &mut native, &[named_id("doc")]);
    (tree, native)
}

#[gpui_kit::test]
fn undo_takes_back_what_the_writer_wrote_and_leaves_what_others_did(
    cx: &mut gpui_kit::TestAppContext,
) {
    let (tree, mut native) = document("", cx);
    let (events, _subscription) = emitted(&tree, &mut native);
    native.simulate_input("mine");
    native.run_until_parked();
    let read = last_change(&events).revision;
    native.simulate_input("!");
    native.run_until_parked();
    let heard = told(&events).len();
    put_in(
        &tree,
        &mut native,
        read,
        vec![others(0..0, "theirs "), others(2..2, "xx")],
    );
    assert_eq!(text(&tree, &mut native), "theirs mixxne!");
    let change = last_change(&events);
    assert_eq!(told(&events).len(), heard + 1, "one answer to one ask");
    assert_eq!(change.cursor, wire::TextRange::caret(14));
    assert_eq!(
        change.edit,
        Some(wire::Edit {
            range: (0..2).into(),
            len: 11,
        })
    );
    pressed(&mut native, &[UNDO]);
    assert_eq!(text(&tree, &mut native), "theirs xx");
    pressed(&mut native, &[REDO]);
    assert_eq!(text(&tree, &mut native), "theirs mixxne!");
    pressed(&mut native, &[UNDO, UNDO]);
    assert_eq!(text(&tree, &mut native), "theirs xx");
}

#[gpui_kit::test]
fn a_selection_keeps_its_words_as_others_write_around_and_inside_it(
    cx: &mut gpui_kit::TestAppContext,
) {
    let (tree, mut native) = document("one two", cx);
    let (events, _subscription) = emitted(&tree, &mut native);
    native.update(|window, cx| {
        let command = wire::WidgetCommand::Select {
            target: vec![named_id("doc")],
            start: 4,
            end: 7,
        };
        tree.update(cx, |tree, cx| {
            tree.execute_widget_command(command, window, cx).unwrap()
        });
    });
    let read = last_change(&events).revision;
    let around = vec![others(0..3, "1"), others(5..5, "-"), others(7..7, "!")];
    put_in(&tree, &mut native, read, around);
    assert_eq!(text(&tree, &mut native), "1 t-wo!");
    assert_eq!(last_change(&events).cursor, (2..6).into());
}

#[gpui_kit::test]
fn what_others_wrote_waits_for_a_composition_and_undo_leaves_it(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::EntityInputHandler as _;
    let look = div().w(px(240.)).h(px(80.)).style().clone();
    let (tree, mut native) = mounted(area("doc", None, "ab", look), cx);
    let state = native.update(|window, cx| {
        let state = match &tree.read(cx).fields.values().next().unwrap().engine {
            super::super::inputs::Engine::Area(state) => state.clone(),
            super::super::inputs::Engine::Line(_) => unreachable!(),
        };
        state.update(cx, |state, cx| {
            state.focus(window, cx);
            state.set_selected_range(2..2, cx);
            state.replace_and_mark_text_in_range(None, "ㅎ", None, window, cx);
        });
        state
    });
    native.run_until_parked();
    put_in(&tree, &mut native, 0, vec![others(0..0, "x")]);
    assert_eq!(text(&tree, &mut native), "abㅎ");
    native.update(|window, cx| {
        state.update(cx, |state, cx| {
            state.replace_text_in_range(None, "하", window, cx)
        });
    });
    native.run_until_parked();
    assert_eq!(text(&tree, &mut native), "xab하");
    pressed(&mut native, &[UNDO]);
    assert_eq!(text(&tree, &mut native), "xab");
}

#[gpui_kit::test]
fn a_mention_others_wrote_is_one_span_and_no_step_of_the_writers(
    cx: &mut gpui_kit::TestAppContext,
) {
    let (tree, mut native) = document("", cx);
    let (events, _subscription) = emitted(&tree, &mut native);
    native.simulate_input("hi");
    native.run_until_parked();
    let read = last_change(&events).revision;
    let mention = wire::TakenEdit {
        token: Some("<@1>".into()),
        ..others(0..0, "@Alice")
    };
    put_in(&tree, &mut native, read, vec![mention, others(1..1, "-")]);
    assert_eq!(text(&tree, &mut native), "@Aliceh-i");
    let span = |range: std::ops::Range<usize>| wire::TextToken {
        range: range.into(),
        id: "<@1>".into(),
    };
    assert_eq!(last_change(&events).tokens, [span(0..6)]);
    pressed(&mut native, &[UNDO]);
    assert_eq!(text(&tree, &mut native), "@Alice-");
    assert_eq!(last_change(&events).tokens, [span(0..6)]);
}

#[gpui_kit::test]
fn what_the_writer_already_took_out_is_no_edit_and_tells_nothing(
    cx: &mut gpui_kit::TestAppContext,
) {
    let (tree, mut native) = document("ab", cx);
    let (events, _subscription) = emitted(&tree, &mut native);
    pressed(&mut native, &["end", "backspace"]);
    assert_eq!(text(&tree, &mut native), "a");
    let heard = told(&events).len();
    put_in(&tree, &mut native, 0, vec![others(1..2, "")]);
    assert_eq!(text(&tree, &mut native), "a");
    assert_eq!(told(&events).len(), heard);
}

#[gpui_kit::test]
fn typed_input_state_is_scoped_by_its_authored_parent(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let field = |handler| {
        let mut node = input("Message", false, false);
        let wire::Node::Field {
            id,
            value,
            cursor,
            on_change,
            on_submit,
            ..
        } = &mut node
        else {
            unreachable!()
        };
        *id = wire::ElementIdWire::Name("field".into());
        value.clear();
        *cursor = Default::default();
        *on_change = Some(handler);
        *on_submit = Some(handler + 10);
        node
    };
    let branch = |id, child| {
        wire::Node::Container(view_wire::ContainerNode {
            id: Some(id),
            style: crate::render::test_style(gpui_kit::StyleRefinement::default()),
            interactivity: Default::default(),
            children: vec![child],
        })
    };
    let root = container(
        "form",
        [
            branch(wire::ElementIdWire::Integer(1), field(1)),
            branch(named_id("1"), field(2)),
        ],
    );
    let window = cx.open_window(size(px(500.), px(200.)), |_, _| ViewTree::new(root));
    let tree = window.root(cx).unwrap();
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    native.update(crate::render::draw_frame);

    let left_path = vec![
        named_id("form"),
        wire::ElementIdWire::Integer(1),
        named_id("field"),
    ];
    let right_path = vec![named_id("form"), named_id("1"), named_id("field")];
    let (left, right) = tree.read_with(&native, |tree, _| {
        assert_eq!(tree.fields.len(), 2);
        let line = |path: &AuthoredPath| match &tree.fields[path].engine {
            crate::render::inputs::Engine::Line(state) => state.clone(),
            crate::render::inputs::Engine::Area(_) => unreachable!(),
        };
        (line(&left_path), line(&right_path))
    });
    assert_ne!(left.entity_id(), right.entity_id());

    native.update(|window, cx| {
        tree.update(cx, |tree, cx| {
            tree.execute_widget_command(
                wire::WidgetCommand::Focus {
                    target: left_path.clone(),
                },
                window,
                cx,
            )
            .unwrap();
            assert!(tree.target_focused(&left_path, window, cx));
            assert!(!tree.target_focused(&right_path, window, cx));
        });
    });

    let (events, _subscription) = emitted(&tree, &mut native);
    native.update(|window, cx| left.update(cx, |state, cx| state.focus(window, cx)));
    native.simulate_input("hello");
    native.run_until_parked();
    assert!(events.borrow().iter().any(
        |event| matches!(event, wire::Event::Text { handler: 1, change } if change.text == "hello")
    ));
    assert_eq!(
        right.read_with(&native, |state, _| state.value().to_string()),
        ""
    );
}

#[gpui_kit::test]
fn a_read_only_field_takes_no_typing(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    for (read_only, disabled, changes) in [
        (true, false, false),
        (false, true, false),
        (false, false, true),
    ] {
        let mut field = input("Room name", false, disabled);
        let wire::Node::Field { options, .. } = &mut field else {
            unreachable!()
        };
        options.read_only = read_only;
        let root = container("form", [field]);
        let window = cx.open_window(size(px(400.), px(200.)), |_, _| ViewTree::new(root));
        let tree = window.root(cx).unwrap();
        let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
        let (events, _subscription) = emitted(&tree, &mut native);
        let state = native.update(|window, cx| {
            crate::render::draw_frame(window, cx);
            crate::render::draw_frame(window, cx);
            let state = tree.read(cx).first_input_for_test().unwrap();
            state.update(cx, |state, cx| state.focus(window, cx));
            state
        });
        native.simulate_input(" typed");
        native.update(crate::render::draw_frame);
        native.run_until_parked();
        let value = state.read_with(&native, |state, _| state.value().to_string());
        let told = told(&events);
        match changes {
            true => {
                assert_eq!(value, "hunter2 typed");
                assert!(told.contains(&"hunter2 typed".into()), "{told:?}");
            }
            false => assert_eq!((value.as_str(), told), ("hunter2", Vec::new())),
        }
    }
}

fn filter_row(width: impl Into<gpui_kit::Length> + Clone, border: gpui_kit::Hsla) -> wire::Node {
    let mut field = input("Filter", false, false);
    let wire::Node::Field { style, .. } = &mut field else {
        unreachable!()
    };
    *style = crate::render::test_style(
        div()
            .ml(px(16.))
            .w(width)
            .h(px(32.))
            .px_2()
            .border_1()
            .border_color(border)
            .style()
            .clone(),
    );
    container_with_style(
        "row",
        div().flex().items_center().w(px(600.)).style().clone(),
        [
            field,
            container_with_style("spacer", div().flex_1().style().clone(), []),
            container_with_style("end", div().w(px(100.)).h(px(32.)).style().clone(), []),
        ],
    )
}

#[gpui_kit::test]
fn a_focused_field_wears_one_ring_on_its_own_box(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let grey: gpui_kit::Hsla = gpui_kit::rgb(0x808080).into();
    let root = filter_row(px(260.), grey);
    let window = cx.open_window(size(px(600.), px(200.)), |_, _| ViewTree::new(root));
    let tree = window.root(cx).unwrap();
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    let drawn = |native: &mut gpui_kit::VisualTestContext| {
        native.update(|window, cx| {
            crate::render::draw_frame(window, cx);
            let scale = window.scale_factor();
            let quads = window.painted_quads();
            let bordered = || {
                quads
                    .iter()
                    .filter(|quad| quad.border_widths.left.as_f32() > 0.)
            };
            let field = bordered()
                .find(|quad| quad.bounds.size.width.as_f32() == 260. * scale)
                .expect("the field's box is drawn");
            let over = bordered()
                .filter(|quad| quad.bounds != field.bounds && quad.bounds.intersects(&field.bounds))
                .count();
            let origin = field.bounds.origin.x.as_f32() / scale;
            (origin, field.border_color, over)
        })
    };
    let unfocused = drawn(&mut native);
    assert_eq!(unfocused, (16., grey, 0));
    let state = line(&tree, &native);
    native.update(|window, cx| state.update(cx, |state, cx| state.focus(window, cx)));
    let (origin, border, over) = drawn(&mut native);
    let ink = native.update(|_, cx| crate::a11y::ink(cx));
    assert_eq!(
        (origin, border, over),
        (16., ink, 0),
        "one mark, the field's"
    );
    let end = native.update(|window, _| window.find(crate::render::view_id("end")).bounds());
    assert_eq!(
        (end.left(), end.right()),
        (px(500.), px(600.)),
        "the row's last box keeps its width and its place"
    );
}

#[gpui_kit::test]
fn a_fraction_wide_field_takes_its_fraction_once(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let grey: gpui_kit::Hsla = gpui_kit::rgb(0x808080).into();
    let root = filter_row(gpui_kit::relative(0.5), grey);
    let window = cx.open_window(size(px(600.), px(200.)), |_, _| ViewTree::new(root));
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    let width = native.update(|window, cx| {
        crate::render::draw_frame(window, cx);
        let scale = window.scale_factor();
        window
            .painted_quads()
            .iter()
            .find(|quad| quad.border_widths.left.as_f32() > 0. && quad.border_color == grey)
            .expect("the field's box is drawn")
            .bounds
            .size
            .width
            .as_f32()
            / scale
    });
    assert_eq!(width, 300.);
}

#[gpui_kit::test]
fn a_disabled_field_wears_no_ring(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let grey: gpui_kit::Hsla = gpui_kit::rgb(0x808080).into();
    let mut field = input("Filter", false, true);
    let wire::Node::Field { style, .. } = &mut field else {
        unreachable!()
    };
    *style = crate::render::test_style(
        div()
            .w(px(260.))
            .h(px(32.))
            .border_1()
            .border_color(grey)
            .style()
            .clone(),
    );
    let root = container_with_style("row", div().w(px(600.)).style().clone(), [field]);
    let window = cx.open_window(size(px(600.), px(200.)), |_, _| ViewTree::new(root));
    let tree = window.root(cx).unwrap();
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    let border = native.update(|window, cx| {
        let state = tree.read(cx).first_input_for_test().unwrap();
        state.update(cx, |state, cx| state.focus(window, cx));
        crate::render::draw_frame(window, cx);
        let scale = window.scale_factor();
        window
            .painted_quads()
            .iter()
            .find(|quad| {
                quad.border_widths.left.as_f32() > 0.
                    && quad.bounds.size.width.as_f32() == 260. * scale
            })
            .expect("the field's box is drawn")
            .border_color
    });
    assert_eq!(border, grey);
}

#[gpui_kit::test]
fn a_focused_editor_wears_the_ring_on_the_views_box(cx: &mut gpui_kit::TestAppContext) {
    let grey: gpui_kit::Hsla = gpui_kit::rgb(0x808080).into();
    let style = div()
        .w(px(240.))
        .h(px(60.))
        .px_2()
        .border_1()
        .border_color(grey)
        .style()
        .clone();
    let (tree, mut native) = mounted(area("document", None, "", style), cx);
    let border = |native: &mut gpui_kit::VisualTestContext| {
        native.update(|window, cx| {
            crate::render::draw_frame(window, cx);
            let scale = window.scale_factor();
            window
                .painted_quads()
                .into_iter()
                .find(|quad| quad.bounds.size.width.as_f32() == 240. * scale)
                .expect("the view's box is drawn")
                .border_color
        })
    };
    assert_eq!(border(&mut native), grey);
    focus(&tree, &mut native, &[named_id("document")]);
    let ink = native.update(|_, cx| crate::a11y::ink(cx));
    assert_eq!(border(&mut native), ink);
}

#[gpui_kit::test]
fn a_focused_editor_is_marked_by_one_pixel_in_the_chosen_accent(cx: &mut gpui_kit::TestAppContext) {
    let grey: gpui_kit::Hsla = gpui_kit::rgb(0x808080).into();
    let style = div()
        .w(px(240.))
        .h(px(60.))
        .px_2()
        .border_1()
        .border_color(grey)
        .style()
        .clone();
    let (tree, mut native) = mounted(area("document", None, "", style), cx);
    let blue = design::Look {
        accent: design::look::Accent::Blue,
        ..design::Look::default()
    };
    let accent = native.update(|_, cx| {
        crate::theme::configure_native_theme(cx);
        crate::theme::choose(blue, cx);
        crate::theme::hsla(crate::theme::palette(cx).accent)
    });
    focus(&tree, &mut native, &[named_id("document")]);
    let (width, color) = native.update(|window, cx| {
        crate::render::draw_frame(window, cx);
        let scale = window.scale_factor();
        let thinnest = (window.painted_quads().into_iter())
            .filter(|quad| quad.bounds.size.width.as_f32() == 240. * scale)
            .map(|side| (side.content_mask.bounds.size.width.as_f32(), side))
            .min_by(|(one, _), (other, _)| one.total_cmp(other));
        let (width, side) = thinnest.expect("the view's box is drawn");
        (width / scale, side.background.as_solid())
    });
    assert_eq!((width, color), (1., Some(accent)));
    let mut marked = crate::a11y::around_field(div(), true, accent);
    let mark = crate::a11y::field_mark(accent);
    assert_eq!(marked.style().box_shadow, Some(vec![mark.clone()]));
    assert_eq!((mark.spread_radius, mark.inset), (px(1.), true));
}

#[gpui_kit::test]
fn a_box_lights_while_the_field_inside_it_holds_the_keyboard(cx: &mut gpui_kit::TestAppContext) {
    let grey: gpui_kit::Hsla = gpui_kit::rgb(0x808080).into();
    let lit: gpui_kit::Hsla = gpui_kit::rgb(0xffffff).into();
    let field = area(
        "document",
        Some("Message"),
        "",
        div().w(px(200.)).h(px(40.)).style().clone(),
    );
    let mut boxed = container_with_style(
        "box",
        div()
            .w(px(240.))
            .h(px(60.))
            .border_1()
            .border_color(grey)
            .style()
            .clone(),
        [field],
    );
    if let wire::Node::Container(view_wire::ContainerNode { interactivity, .. }) = &mut boxed {
        let interactivity = interactivity.get_or_insert_default();
        interactivity.focus_handle = Some(1);
        interactivity.focus_within = Some(crate::render::test_style(
            div().border_color(lit).style().clone(),
        ));
    }
    let (tree, mut native) = mounted(boxed, cx);
    let edge = |native: &mut gpui_kit::VisualTestContext| {
        native.update(|window, cx| {
            crate::render::draw_frame(window, cx);
            let scale = window.scale_factor();
            window
                .painted_quads()
                .into_iter()
                .find(|quad| quad.bounds.size.width.as_f32() == 240. * scale)
                .expect("the box is drawn")
                .border_color
        })
    };
    assert_eq!(
        edge(&mut native),
        grey,
        "nothing inside it holds the keyboard"
    );
    focus(&tree, &mut native, &[named_id("box"), named_id("document")]);
    assert_eq!(
        edge(&mut native),
        lit,
        "the field inside it holds the keyboard"
    );
}

#[gpui_kit::test]
fn a_cursor_command_moves_the_caret_without_taking_the_keys(cx: &mut gpui_kit::TestAppContext) {
    let style = div().w(px(240.)).h(px(80.)).style().clone();
    let (tree, mut native) = mounted(area("document", None, "some words", style), cx);
    let path = [named_id("document")];
    let run = |native: &mut gpui_kit::VisualTestContext, command: wire::WidgetCommand| {
        native.update(|window, cx| {
            tree.update(cx, |tree, cx| {
                tree.execute_widget_command(command, window, cx).unwrap();
            });
            let tree = tree.read(cx);
            let field = &tree.fields[path.as_slice()];
            (field.is_focused(window, cx), field.selection(cx))
        })
    };
    assert_eq!(
        run(
            &mut native,
            wire::WidgetCommand::CursorFront {
                target: path.to_vec()
            }
        ),
        (false, 0..0),
        "CursorFront took the keys"
    );
    assert_eq!(
        run(
            &mut native,
            wire::WidgetCommand::SelectAll {
                target: path.to_vec()
            }
        ),
        (false, 0..10),
        "SelectAll took the keys"
    );
    assert!(
        run(
            &mut native,
            wire::WidgetCommand::Focus {
                target: path.to_vec()
            }
        )
        .0
    );
}

#[gpui_kit::test]
fn a_key_in_a_native_editor_activates_the_view_and_escape_does_not(
    cx: &mut gpui_kit::TestAppContext,
) {
    let claim = |named| view_wire::KeyClaim {
        key: view_wire::keyboard::Key::Named(named),
        modifiers: Default::default(),
        command: false,
    };
    let mut root = area(
        "document",
        None,
        "some words",
        div().w(px(240.)).h(px(80.)).style().clone(),
    );
    let wire::Node::Field { claims, .. } = &mut root else {
        unreachable!()
    };
    *claims = Box::new([
        claim(view_wire::keyboard::Named::Escape),
        claim(view_wire::keyboard::Named::Enter),
    ]);
    let (tree, mut native) = mounted(root, cx);
    let path = [named_id("document")];
    focus(&tree, &mut native, &path);
    let (events, _subscription) = emitted(&tree, &mut native);
    tree.read_with(&native, |tree, _| tree.take_activation());
    let press = |native: &mut gpui_kit::VisualTestContext, key: &'static str| {
        native.update(|window, cx| {
            window.dispatch_keystroke(gpui_kit::Keystroke::parse(key).unwrap(), cx);
            crate::render::draw_frame(window, cx);
        });
        native.run_until_parked();
    };
    press(&mut native, "escape");
    tree.read_with(&native, |tree, _| {
        assert!(
            tree.take_activation().is_none(),
            "Escape activated the view"
        );
    });
    press(&mut native, "enter");
    tree.read_with(&native, |tree, _| {
        assert!(
            tree.take_activation().is_some(),
            "a claimed key did not activate the view"
        );
    });
    let claimed: Vec<_> = events
        .borrow()
        .iter()
        .filter_map(|event| match event {
            wire::Event::KeyDown { handler, event, .. } => {
                Some((*handler, event.state.key.clone()))
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        claimed,
        vec![
            (
                2,
                view_wire::keyboard::Key::Named(view_wire::keyboard::Named::Escape)
            ),
            (
                2,
                view_wire::keyboard::Key::Named(view_wire::keyboard::Named::Enter)
            ),
        ],
        "the view hears the keys it claimed, and the engine does not"
    );
    assert_eq!(text(&tree, &mut native), "some words");
    press(&mut native, "a");
    tree.read_with(&native, |tree, _| {
        assert!(
            tree.take_activation().is_some(),
            "typing did not activate the view"
        );
    });
    native.simulate_mouse_down(
        gpui_kit::point(px(5.), px(5.)),
        gpui_kit::MouseButton::Left,
        Default::default(),
    );
    native.update(crate::render::draw_frame);
    tree.read_with(&native, |tree, _| {
        assert!(
            tree.take_activation().is_some(),
            "a press on the field did not activate the view"
        );
    });
    for command in [
        wire::WidgetCommand::CursorFront {
            target: path.to_vec(),
        },
        wire::WidgetCommand::SelectAll {
            target: path.to_vec(),
        },
    ] {
        native.update(|window, cx| {
            tree.update(cx, |tree, cx| {
                tree.execute_widget_command(command, window, cx).unwrap();
            });
            crate::render::draw_frame(window, cx);
        });
        native.run_until_parked();
        tree.read_with(&native, |tree, _| {
            assert!(
                tree.take_activation().is_none(),
                "the view's own cursor command activated it"
            );
        });
    }
}

#[gpui_kit::test]
fn editor_obeys_authored_size_and_height_limits(cx: &mut gpui_kit::TestAppContext) {
    for (height, minimum, maximum, expected) in [
        (Some(60.), None, None, 60.),
        (Some(60.), Some(100.), None, 100.),
        (Some(180.), None, Some(100.), 100.),
        (None, None, None, 300.),
    ] {
        let mut authored = div().w(px(240.));
        if let Some(height) = height {
            authored = authored.h(px(height));
        } else {
            authored = authored.h_full();
        }
        if let Some(minimum) = minimum {
            authored = authored.min_h(px(minimum));
        }
        if let Some(maximum) = maximum {
            authored = authored.max_h(px(maximum));
        }
        let mut root = area("document", None, "", authored.style().clone());
        let wire::Node::Field { options, .. } = &mut root else {
            unreachable!()
        };
        options.read_only = true;
        let (_, mut native) = mounted(root, cx);
        native.update(crate::render::draw_frame);
        let bounds = native.update(|window, _| window.find(host_id("field")).bounds());
        assert_eq!(bounds.size, size(px(240.), px(expected)));
    }
}

#[gpui_kit::test]
fn a_shrunk_editor_is_as_tall_as_all_of_its_lines(cx: &mut gpui_kit::TestAppContext) {
    let words = "one\ntwo\nthree\nfour\nfive\nsix";
    let leading = 20.;
    let mut authored = div()
        .w(px(240.))
        .text_size(px(14.))
        .line_height(px(leading));
    let root = area("document", None, words, authored.style().clone());
    let root = sized("card", root, Some(fill()), Some(fill()));
    let (_, mut native) = mounted(root, cx);
    native.update(crate::render::draw_frame);
    let bounds = native.update(|window, _| window.find(host_id("field")).bounds());
    let lines = f32::from(bounds.size.height) / leading;
    assert!(
        (lines - 6.).abs() < 0.5,
        "six lines were laid out {lines} lines tall ({:?})",
        bounds.size
    );
}

#[gpui_kit::test]
fn an_editor_of_less_height_than_its_lines_is_cut_there(cx: &mut gpui_kit::TestAppContext) {
    let words = "one\ntwo\nthree\nfour\nfive\nsix";
    let mut authored = div()
        .w(px(240.))
        .h(px(40.))
        .text_size(px(14.))
        .line_height(px(20.));
    let root = area("document", None, words, authored.style().clone());
    let (tree, mut native) = mounted(root, cx);
    for (y, is_in_it) in [(70., false), (30., true)] {
        native.simulate_click(gpui_kit::point(px(5.), px(y)), Default::default());
        let has_the_keys = native.update(|window, cx| {
            tree.read(cx).fields[[named_id("document")].as_slice()].is_focused(window, cx)
        });
        assert_eq!(has_the_keys, is_in_it, "a press at {y}");
    }
}

#[gpui_kit::test]
fn a_growing_editor_holds_its_lines_whole_at_a_fractional_scale(cx: &mut gpui_kit::TestAppContext) {
    for (words, lines) in [("one line", 1.), ("one\ntwo\nthree", 3.)] {
        let mut authored = div().w(px(240.)).text_size(px(14.)).line_height(px(23.));
        let root = area("document", None, words, authored.style().clone());
        let (tree, mut native) = mounted(root, cx);
        native.simulate_scale_factor_change(1.5);
        native.update(crate::render::draw_frame);
        native.update(crate::render::draw_frame);
        native.update(crate::render::draw_frame);
        let (held, leading) = native.update(|window, cx| {
            let path = [named_id("document")];
            let field = &tree.read(cx).fields[path.as_slice()];
            let crate::render::inputs::Engine::Area(state) = &field.engine else {
                unreachable!()
            };
            let leading = state
                .read(cx)
                .line_height()
                .expect("the editor laid its lines");
            (window.find(host_id("words")).bounds(), leading)
        });
        assert_eq!(
            leading,
            px(23.),
            "{words:?} laid its lines {leading:?} apart"
        );
        assert!(
            held.size.height >= leading * lines,
            "{words:?} needs {:?} but was laid out {held:?}",
            leading * lines
        );
    }
}

#[gpui_kit::test]
fn a_wrapping_field_is_never_narrower_than_its_widest_unbreakable_run(
    cx: &mut gpui_kit::TestAppContext,
) {
    let leading = px(20.);
    let mut widths = Vec::new();
    let mut heights = Vec::new();
    for words in [
        "Tuesday",
        "the plan for tomorrow",
        "theplanfortomorrow",
        "日",
        "日本語の文章です",
    ] {
        let mut text = div().text_size(px(14.)).line_height(leading);
        let field = area("document", None, words, text.style().clone());
        let mut cell = div().flex_grow(1.);
        cell.style().flex_basis = Some(px(0.).into());
        let cell = container_with_style("cell", cell.style().clone(), [field]);
        let mut row = div().flex().w(px(10.));
        let root = container_with_style("row", row.style().clone(), [cell]);
        let (_, mut native) = mounted(root, cx);
        native.update(crate::render::draw_frame);
        native.update(crate::render::draw_frame);
        native.update(crate::render::draw_frame);
        let held = native.update(|window, _| window.find(host_id("field")).bounds().size);
        widths.push(held.width);
        heights.push(held.height);
    }
    let [word, sentence, joined, glyph, cjk] = widths[..] else {
        unreachable!()
    };
    for (words, height) in [("Tuesday", heights[0]), ("theplanfortomorrow", heights[2])] {
        assert!(
            height < leading * 1.5,
            "{words:?} broke into rows {height:?} tall"
        );
    }
    assert!(word > px(10.), "a word was squeezed to {word:?}");
    assert!(sentence < joined, "{sentence:?} broke nowhere ({joined:?})");
    assert!(
        (glyph > px(0.)) & (cjk < glyph * 4.),
        "spaceless CJK held {cjk:?}, one glyph {glyph:?}"
    );
}

#[gpui_kit::test]
fn a_nowrap_field_keeps_each_line_whole_inside_its_box(cx: &mut gpui_kit::TestAppContext) {
    let leading = px(20.);
    let words = "+--------------+     +--------------+     +--------------+";
    let rooted = |nowrap: bool| {
        let mut text = div().w_full().text_size(px(14.)).line_height(leading);
        if nowrap {
            text = text.whitespace_nowrap();
        }
        let field = area("document", None, words, text.style().clone());
        let mut cell = div().flex_grow(1.).min_w_0();
        cell.style().flex_basis = Some(px(0.).into());
        let cell = container_with_style("cell", cell.style().clone(), [field]);
        let mut row = div().flex().w(px(120.));
        container_with_style("row", row.style().clone(), [cell])
    };
    let laid = |nowrap: bool, cx: &mut gpui_kit::TestAppContext| {
        let (tree, mut native) = mounted(rooted(nowrap), cx);
        native.update(crate::render::draw_frame);
        native.update(crate::render::draw_frame);
        let held = native.update(|window, _| window.find(host_id("field")).bounds().size);
        (tree, native, held)
    };
    let (_, _, wrapped) = laid(false, cx);
    let (tree, mut native, whole) = laid(true, cx);
    assert!(
        wrapped.height > leading * 1.5,
        "a wrapping field held {wrapped:?}"
    );
    assert!(
        whole.height < leading * 2.,
        "a nowrap field broke into {whole:?}: one row and its bar's room are less than two rows"
    );
    assert_eq!(
        whole.width,
        px(120.),
        "a nowrap field left its box: {whole:?}"
    );
    native.update(|window, cx| {
        tree.update(cx, |tree, cx| {
            tree.replace(rooted(false), &[], cx);
        });
        crate::render::draw_frame(window, cx);
    });
    native.update(crate::render::draw_frame);
    native.update(crate::render::draw_frame);
    let rewrapped = native.update(|window, _| window.find(host_id("field")).bounds().size);
    assert!(
        rewrapped.height > leading * 1.5,
        "a field whose style dropped nowrap held {rewrapped:?}"
    );
}

#[gpui_kit::test]
fn a_capped_editor_keeps_its_lines_inside_under_an_ancestors_leading(
    cx: &mut gpui_kit::TestAppContext,
) {
    let words = "1\n2\n3\n4\n5\n6\n7\n8\n9";
    let mut authored = div().w(px(240.)).max_h(px(100.));
    let root = area("document", None, words, authored.style().clone());
    let mut leading = div().w(px(240.)).line_height(px(40.));
    let root = container_with_style("card", leading.style().clone(), [root]);
    let (_, mut native) = mounted(root, cx);
    native.update(crate::render::draw_frame);
    native.update(crate::render::draw_frame);
    let field = native.update(|window, _| window.find(host_id("field")).bounds());
    let lines = native.update(|window, _| window.find(host_id("words")).bounds());
    assert!(
        field.size.height <= px(100.),
        "{field:?} grew past its max height"
    );
    assert!(
        lines.bottom() <= field.bottom(),
        "the lines {lines:?} spill out of the field {field:?}"
    );
}

#[test]
fn geometry_and_pixels_keep_the_wire_meaning() {
    use crate::render::canvas::{append_arc, append_arc_to};
    use crate::render::picture_resources::decode_image;
    let mut path = String::new();
    let end = append_arc_to(&mut path, [0.0, 0.0], [10.0, 0.0], [10.0, 10.0], 2.0);
    assert!((end[0] - 10.0).abs() < 0.001 && (end[1] - 2.0).abs() < 0.001);
    assert!(path.contains("A2 2"));
    path.clear();
    append_arc(
        &mut path,
        [10.0, 10.0],
        [5.0, 5.0],
        0.0,
        0.0,
        std::f32::consts::TAU,
    );
    assert_eq!(path.as_str().matches('A').count(), 2);
    path.clear();
    let many_turns = 1000.0 * std::f32::consts::TAU + std::f32::consts::FRAC_PI_2;
    append_arc(&mut path, [10.0, 10.0], [5.0, 5.0], 0.0, 0.0, many_turns);
    assert_eq!(
        path.as_str().matches('A').count(),
        3,
        "one whole turn, then the rest"
    );
    let last: Vec<f32> = path
        .split_whitespace()
        .rev()
        .take(2)
        .map(|n| n.parse().unwrap())
        .collect();
    let (x, y) = (10.0 + 5.0 * many_turns.cos(), 10.0 + 5.0 * many_turns.sin());
    assert!(
        (last[1] - x).abs() < 0.01 && (last[0] - y).abs() < 0.01,
        "{path}"
    );
    let pixels = wire::ImageData::Rgba {
        width: 1,
        height: 1,
        pixels: vec![255, 10, 20, 255],
    };
    let image = decode_image(&pixels, None).expect("one valid pixel");
    assert_eq!(image.as_bytes(), Some([20, 10, 255, 255].as_slice()));
    assert!(decode_image(&wire::ImageData::Encoded(vec![1, 2, 3]), None).is_none());
}

#[gpui_kit::test]
fn a_backward_selection_crosses_into_the_tree_of_new_code(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let root = || container("form", [input("Room name", false, false)]);
    let window = cx.open_window(size(px(400.), px(200.)), |_, _| ViewTree::new(root()));
    let tree = window.root(cx).unwrap();
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    native.update(|window, cx| {
        crate::render::draw_frame(window, cx);
        let state = tree.read(cx).first_input_for_test().unwrap();
        state.update(cx, |state, cx| {
            state.focus(window, cx);
            state.set_selected_range(5..5, cx);
        });
        crate::render::draw_frame(window, cx);
        for _ in 0..3 {
            window.dispatch_keystroke(Keystroke::parse("shift-left").unwrap(), cx);
        }
        let selected = state.read_with(cx, |state, _| (state.selected_range(), state.cursor()));
        assert_eq!(selected, (2..5, 2));
    });
    let tree = drawn_by_new_code(&tree, root(), &mut native);
    let state = line(&tree, &native);
    let restored = state.read_with(&native, |state, _| (state.selected_range(), state.cursor()));
    assert_eq!(restored, (2..5, 2));
}

#[gpui_kit::test]
fn what_was_written_is_undone_in_the_tree_of_new_code(cx: &mut gpui_kit::TestAppContext) {
    let shows = || input("Message", false, false);
    let (tree, mut native) = mounted(shows(), cx);
    focus(&tree, &mut native, &[named_id("i")]);
    native.simulate_input("!");
    let tree = drawn_by_new_code(&tree, shows(), &mut native);
    assert_eq!(text(&tree, &mut native), "hunter2!");
    pressed(&mut native, &[UNDO]);
    assert_eq!(text(&tree, &mut native), "hunter2");
}

#[gpui_kit::test]
fn a_field_new_code_has_other_words_for_shows_them_and_keeps_the_keys(
    cx: &mut gpui_kit::TestAppContext,
) {
    let (tree, mut native) = mounted(input("Message", false, false), cx);
    focus(&tree, &mut native, &[named_id("i")]);
    native.simulate_input("!");
    let mut other = input("Message", false, false);
    let wire::Node::Field { value, cursor, .. } = &mut other else {
        unreachable!()
    };
    *value = "ask".into();
    *cursor = wire::TextRange::caret("ask".len());
    let tree = drawn_by_new_code(&tree, other, &mut native);
    assert_eq!(text(&tree, &mut native), "ask");
    native.simulate_input("!");
    assert_eq!(text(&tree, &mut native), "ask!");
}

#[gpui_kit::test]
fn a_focus_takes_the_field_at_its_whole_path(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let field = || {
        let mut node = input("Message", false, false);
        let wire::Node::Field { id, .. } = &mut node else {
            unreachable!()
        };
        *id = named_id("input");
        node
    };
    let root = wire::Node::Container(view_wire::ContainerNode {
        id: None,
        style: crate::render::plain_style(),
        interactivity: Default::default(),
        children: vec![
            container("a", [container("b", [field()])]),
            container("b", [field()]),
        ],
    });
    let window = cx.open_window(size(px(500.), px(200.)), |_, _| ViewTree::new(root));
    let tree = window.root(cx).unwrap();
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    native.update(crate::render::draw_frame);
    let nested = vec![named_id("a"), named_id("b"), named_id("input")];
    let alone = vec![named_id("b"), named_id("input")];
    native.update(|window, cx| {
        tree.update(cx, |tree, cx| {
            tree.execute_widget_command(
                wire::WidgetCommand::Focus {
                    target: alone.clone(),
                },
                window,
                cx,
            )
            .unwrap();
            assert!(tree.target_focused(&alone, window, cx), "the one asked for");
            assert!(!tree.target_focused(&nested, window, cx));
        })
    });
}

#[gpui_kit::test]
fn an_ime_commit_inside_the_echo_window_is_kept(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::EntityInputHandler as _;
    cx.update(gpui_kit::init);
    let field = |value: &str| {
        let mut node = input("Message", false, false);
        let wire::Node::Field {
            value: shown,
            cursor,
            ..
        } = &mut node
        else {
            unreachable!()
        };
        *shown = value.into();
        *cursor = wire::TextRange::caret(value.len());
        node
    };
    let window = cx.open_window(size(px(400.), px(200.)), |_, _| {
        ViewTree::new(container("form", [field("ab")]))
    });
    let tree = window.root(cx).unwrap();
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    let state = native.update(|window, cx| {
        crate::render::draw_frame(window, cx);
        let state = tree.read(cx).first_input_for_test().unwrap();
        state.update(cx, |state, cx| state.focus(window, cx));
        state
    });
    native.simulate_input("c");
    native.run_until_parked();
    native.update(|window, cx| {
        state.update(cx, |state, cx| {
            state.replace_text_in_range(None, "d", window, cx)
        });
    });
    native.run_until_parked();
    native.update(|window, cx| {
        tree.update(cx, |tree, cx| {
            tree.replace(container("form", [field("abc")]), &[], cx)
        });
        crate::render::draw_frame(window, cx);
    });
    assert_eq!(
        state.read_with(&native, |state, _| state.value().to_string()),
        "abcd"
    );
}

fn typed_over_a_selection(
    text_before: &str,
    lo: usize,
    hi: usize,
    typed: &str,
    cx: &mut gpui_kit::TestAppContext,
) -> String {
    let style = div().w(px(240.)).h(px(80.)).style().clone();
    let (tree, mut native) = mounted(area("doc", None, text_before, style.clone()), cx);
    let path = [named_id("doc")];
    focus(&tree, &mut native, &path);
    native.update(|window, cx| {
        let crate::render::inputs::Engine::Area(state) =
            tree.read(cx).fields[path.as_slice()].engine.clone()
        else {
            unreachable!()
        };
        state.update(cx, |state, cx| state.set_selected_range(lo..hi, cx));
        crate::render::draw_frame(window, cx);
    });
    pressed(&mut native, &["backspace"]);
    native.simulate_input(typed);
    native.run_until_parked();
    native.update(|window, cx| {
        tree.update(cx, |tree, cx| {
            tree.replace(area("doc", None, text_before, style), &[], cx)
        });
        crate::render::draw_frame(window, cx);
    });
    text(&tree, &mut native)
}

#[gpui_kit::test]
fn a_letter_typed_behind_a_claimed_backspace_replaces_what_was_selected(
    cx: &mut gpui_kit::TestAppContext,
) {
    for (lo, hi, then) in [(4, 8, "say x now"), (0, 3, "x word now")] {
        assert_eq!(
            typed_over_a_selection("say word now", lo, hi, "x", cx),
            then,
            "{lo}..{hi}"
        );
    }
}

#[gpui_kit::test]
fn a_letter_typed_ahead_of_a_claimed_enter_is_kept(cx: &mut gpui_kit::TestAppContext) {
    let mut root = area(
        "doc",
        None,
        "hello",
        div().w(px(240.)).h(px(80.)).style().clone(),
    );
    let wire::Node::Field { claims, .. } = &mut root else {
        unreachable!()
    };
    *claims = Box::new([view_wire::KeyClaim {
        key: view_wire::keyboard::Key::Named(view_wire::keyboard::Named::Enter),
        modifiers: Default::default(),
        command: false,
    }]);
    let (tree, mut native) = mounted(root, cx);
    let path = [named_id("doc")];
    focus(&tree, &mut native, &path);
    let (events, _subscription) = emitted(&tree, &mut native);
    pressed(&mut native, &["enter"]);
    assert!(
        events
            .borrow()
            .iter()
            .any(|event| matches!(event, wire::Event::KeyDown { handler: 2, .. })),
        "the view heard its Enter"
    );
    native.simulate_input("x");
    native.run_until_parked();
    assert_eq!(text(&tree, &mut native), "hellox");
    native.update(|window, cx| {
        tree.update(cx, |tree, cx| {
            tree.execute_widget_command(replace(&path, 0, 0..5, ""), window, cx)
                .unwrap();
        });
    });
    native.run_until_parked();
    assert_eq!(text(&tree, &mut native), "x");
    let heard = last_change(&events);
    assert_eq!((heard.text.as_str(), heard.cursor), ("x", (1..1).into()));
}

#[gpui_kit::test]
fn the_view_hears_the_edit_a_clear_made_not_a_diff_of_the_texts(cx: &mut gpui_kit::TestAppContext) {
    let (tree, mut native) = mounted(
        area(
            "doc",
            None,
            "ok",
            div().w(px(240.)).h(px(80.)).style().clone(),
        ),
        cx,
    );
    let path = [named_id("doc")];
    focus(&tree, &mut native, &path);
    let (events, _subscription) = emitted(&tree, &mut native);
    native.simulate_input("o");
    native.run_until_parked();
    assert_eq!(text(&tree, &mut native), "oko");
    native.update(|window, cx| {
        tree.update(cx, |tree, cx| {
            tree.execute_widget_command(replace(&path, 0, 0..2, ""), window, cx)
                .unwrap();
        });
    });
    native.run_until_parked();
    let edits: Vec<_> = events
        .borrow()
        .iter()
        .filter_map(|event| match event {
            wire::Event::Text { change, .. } => Some((change.text.clone(), change.edit)),
            _ => None,
        })
        .collect();
    let edit = |range: std::ops::Range<usize>, len| {
        Some(wire::Edit {
            range: range.into(),
            len,
        })
    };
    assert_eq!(
        edits,
        [
            ("oko".to_owned(), edit(2..2, 1)),
            ("o".to_owned(), edit(0..2, 0))
        ]
    );
}

#[gpui_kit::test]
fn a_letter_typed_inside_the_words_a_send_clears_is_kept(cx: &mut gpui_kit::TestAppContext) {
    let (tree, mut native) = mounted(
        area(
            "doc",
            None,
            "hello",
            div().w(px(240.)).h(px(80.)).style().clone(),
        ),
        cx,
    );
    let path = [named_id("doc")];
    focus(&tree, &mut native, &path);
    let (events, _subscription) = emitted(&tree, &mut native);
    native.update(|window, cx| {
        let crate::render::inputs::Engine::Area(state) =
            tree.read(cx).fields[path.as_slice()].engine.clone()
        else {
            unreachable!()
        };
        state.update(cx, |state, cx| state.set_selected_range(3..3, cx));
        crate::render::draw_frame(window, cx);
    });
    native.simulate_input("x");
    native.run_until_parked();
    assert_eq!(text(&tree, &mut native), "helxlo");
    native.update(|window, cx| {
        tree.update(cx, |tree, cx| {
            tree.execute_widget_command(replace(&path, 0, 0..5, ""), window, cx)
                .unwrap();
        });
    });
    native.run_until_parked();
    let heard = last_change(&events);
    assert_eq!((heard.text.as_str(), heard.cursor), ("x", (1..1).into()));
    pressed(&mut native, &[UNDO]);
    assert_eq!(text(&tree, &mut native), "helxlo", "one undo step");
}

#[gpui_kit::test]
fn frames_arriving_before_an_ask_runs_keep_the_edits_it_read_against(
    cx: &mut gpui_kit::TestAppContext,
) {
    let style = div().w(px(240.)).h(px(80.)).style().clone();
    let (tree, mut native) = mounted(area("doc", None, "hello", style.clone()), cx);
    let path = [named_id("doc")];
    focus(&tree, &mut native, &path);
    let (events, _subscription) = emitted(&tree, &mut native);
    native.simulate_input("a");
    native.update(|window, cx| {
        let crate::render::inputs::Engine::Area(state) =
            tree.read(cx).fields[path.as_slice()].engine.clone()
        else {
            unreachable!()
        };
        state.update(cx, |state, cx| state.set_selected_range(2..2, cx));
        crate::render::draw_frame(window, cx);
    });
    native.simulate_input("b");
    native.run_until_parked();
    assert_eq!(text(&tree, &mut native), "heblloa");
    native.update(|window, cx| {
        for _ in 0..2 {
            let mut root = area("doc", None, "heblloa", style.clone());
            let wire::Node::Field { revision, .. } = &mut root else {
                unreachable!()
            };
            *revision = 2;
            tree.update(cx, |tree, cx| tree.replace(root, &[(path.to_vec(), 1)], cx));
            crate::render::draw_frame(window, cx);
        }
    });
    native.update(|window, cx| {
        tree.update(cx, |tree, cx| {
            tree.execute_widget_command(replace(&path, 1, 0..5, ""), window, cx)
                .unwrap();
        });
    });
    native.run_until_parked();
    assert_eq!(text(&tree, &mut native), "ba");
    assert_eq!(told(&events).last().map(String::as_str), Some("ba"));
}

#[gpui_kit::test]
fn unacknowledged_edits_never_stop_the_view(cx: &mut gpui_kit::TestAppContext) {
    let (tree, mut native) = mounted(
        area(
            "doc",
            None,
            "",
            div().w(px(240.)).h(px(80.)).style().clone(),
        ),
        cx,
    );
    focus(&tree, &mut native, &[named_id("doc")]);
    let (events, _subscription) = emitted(&tree, &mut native);
    for _ in 0..129 {
        native.simulate_input("a");
    }
    native.run_until_parked();
    assert_eq!(text(&tree, &mut native), "a".repeat(129));
    let told = told(&events);
    assert_eq!(told.len(), 129, "129 edits typed ahead of the view");
    assert_eq!(told.last().map(String::len), Some(129));
}

#[gpui_kit::test]
fn a_held_backspace_drains_at_repeat_rate(cx: &mut gpui_kit::TestAppContext) {
    let (tree, mut native) = mounted(
        area(
            "doc",
            None,
            "aaaaa",
            div().w(px(240.)).h(px(80.)).style().clone(),
        ),
        cx,
    );
    focus(&tree, &mut native, &[named_id("doc")]);
    native.update(|window, cx| {
        for _ in 0..5 {
            window.dispatch_keystroke(Keystroke::parse("backspace").unwrap(), cx);
        }
    });
    native.run_until_parked();
    assert_eq!(
        text(&tree, &mut native),
        "",
        "five Backspaces, one frame later"
    );
}

#[gpui_kit::test]
fn undo_crosses_a_tab(cx: &mut gpui_kit::TestAppContext) {
    let (tree, mut native) = mounted(
        area(
            "tabs",
            None,
            "",
            div().w(px(240.)).h(px(80.)).style().clone(),
        ),
        cx,
    );
    focus(&tree, &mut native, &[named_id("tabs")]);
    native.simulate_input("one");
    native.run_until_parked();
    pressed(&mut native, &["tab"]);
    assert_eq!(text(&tree, &mut native), "one  ");
    pressed(&mut native, &[UNDO]);
    assert_eq!(text(&tree, &mut native), "one");
}

#[gpui_kit::test]
fn undo_after_the_view_cleared_a_sent_draft_brings_the_words_back(
    cx: &mut gpui_kit::TestAppContext,
) {
    let (tree, mut native) = mounted(
        area(
            "draft",
            None,
            "",
            div().w(px(240.)).h(px(80.)).style().clone(),
        ),
        cx,
    );
    let path = [named_id("draft")];
    focus(&tree, &mut native, &path);
    let (events, _subscription) = emitted(&tree, &mut native);
    native.simulate_input("hi");
    native.run_until_parked();
    let revision = events
        .borrow()
        .iter()
        .filter_map(|event| match event {
            wire::Event::Text { change, .. } => Some(change.revision),
            _ => None,
        })
        .next_back()
        .expect("the view heard the draft");
    native.update(|window, cx| {
        tree.update(cx, |tree, cx| {
            tree.execute_widget_command(replace(&path, revision, 0..2, ""), window, cx)
                .unwrap();
        });
    });
    native.run_until_parked();
    assert_eq!(text(&tree, &mut native), "");
    pressed(&mut native, &[UNDO]);
    assert_eq!(text(&tree, &mut native), "hi");
}

#[gpui_kit::test]
fn esc_then_tab_leaves_the_field_and_any_other_key_takes_tab_back(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(gpui_kit::init);
    let root = container(
        "form",
        [
            area(
                "doc",
                None,
                "",
                div().w(px(240.)).h(px(80.)).style().clone(),
            ),
            input("Next", false, false),
        ],
    );
    let mut mounted = None;
    let window = cx.open_window(size(px(400.), px(300.)), |window, cx| {
        let tree = cx.new(|_| ViewTree::new(root));
        mounted = Some(tree.clone());
        gpui_kit::component::Root::new(tree, window, cx)
    });
    let tree = mounted.expect("the tree is mounted");
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    native.update(crate::render::draw_frame);
    let path = [named_id("form"), named_id("doc")];
    let focused = |tree: &Entity<ViewTree>, native: &mut gpui_kit::VisualTestContext| {
        native.update(|window, cx| tree.read(cx).fields[path.as_slice()].is_focused(window, cx))
    };
    focus(&tree, &mut native, &path);
    pressed(&mut native, &["escape", "a", "tab"]);
    assert_eq!(
        text_at(&tree, &mut native, &path),
        "a  ",
        "a key between took Tab back"
    );
    assert!(focused(&tree, &mut native));
    pressed(&mut native, &["escape", "tab"]);
    assert!(
        !focused(&tree, &mut native),
        "Esc then Tab leaves the field"
    );
    assert_eq!(text_at(&tree, &mut native, &path), "a  ");
}

#[gpui_kit::test]
fn a_mention_lands_as_one_span_and_its_space_follows_it(cx: &mut gpui_kit::TestAppContext) {
    let (tree, mut native) = mounted(
        area(
            "doc",
            None,
            "hi @al",
            div().w(px(240.)).h(px(80.)).style().clone(),
        ),
        cx,
    );
    let path = [named_id("doc")];
    let (events, _subscription) = emitted(&tree, &mut native);
    native.update(|window, cx| {
        tree.update(cx, |tree, cx| {
            let label = wire::WidgetCommand::Replace {
                target: path.to_vec(),
                generation: 1,
                revision: 0,
                range: (3..6).into(),
                text: "@Alice".into(),
                token: Some("<@1>".into()),
                cursor: wire::TextRange::caret(9),
            };
            tree.execute_widget_command(label, window, cx).unwrap();
            tree.execute_widget_command(replace(&path, 0, 6..6, " "), window, cx)
                .unwrap();
        });
    });
    native.run_until_parked();
    assert_eq!(text(&tree, &mut native), "hi @Alice ");
    let last = events
        .borrow()
        .iter()
        .filter_map(|event| match event {
            wire::Event::Text { change, .. } => Some(change.clone()),
            _ => None,
        })
        .next_back()
        .expect("the view heard the mention");
    assert_eq!(last.cursor, wire::TextRange::caret(10));
    assert_eq!(
        last.tokens,
        vec![wire::TextToken {
            range: (3..9).into(),
            id: "<@1>".into(),
        }]
    );
}

fn mention(width: f32) -> wire::Node {
    let style = div().w(px(240.)).h(px(80.)).style().clone();
    let mut root = area("doc", None, "hi @Ada @Bo", style);
    let wire::Node::Field {
        tokens,
        drawn_tokens,
        children,
        ..
    } = &mut root
    else {
        unreachable!()
    };
    let token = |range: std::ops::Range<usize>, id: &str| wire::TextToken {
        range: range.into(),
        id: id.into(),
    };
    *tokens = vec![token(3..7, "<@7>"), token(8..11, "<@8>")].into();
    *drawn_tokens = vec!["<@7>".to_owned()].into();
    let pill = div().w(px(width)).h(px(12.)).style().clone();
    *children = vec![container_with_style("pill", pill, [])];
    root
}

#[gpui_kit::test]
fn a_token_is_drawn_as_the_child_its_field_gives_for_its_id(cx: &mut gpui_kit::TestAppContext) {
    let (tree, mut native) = mounted(mention(64.), cx);
    let drawn = |native: &mut gpui_kit::VisualTestContext| {
        native.update(|window, _| window.find(crate::render::view_id("pill")).bounds())
    };
    assert_eq!(drawn(&mut native).size.width, px(64.));
    assert_eq!(text(&tree, &mut native), "hi @Ada @Bo", "the words stay");
    native.update(|window, cx| {
        tree.update(cx, |tree, cx| tree.replace(mention(90.), &[], cx));
        crate::render::draw_frame(window, cx);
    });
    assert_eq!(drawn(&mut native).size.width, px(90.));
}

#[gpui_kit::test]
fn a_field_with_a_drawn_token_leaves_with_its_row(cx: &mut gpui_kit::TestAppContext) {
    let listed = |field: wire::Node, revision: u64, commands: Vec<wire::ListCommand>| {
        let row = |key: &str, held: Vec<wire::Node>| {
            container_with_style(key, div().w_full().h(px(200.)).style().clone(), held)
        };
        let rows = vec![
            row("first", vec![field]),
            row("second", Vec::new()),
            row("third", Vec::new()),
            row("fourth", Vec::new()),
        ];
        let list = wire::Node::List {
            id: named_id("messages"),
            path: vec![named_id("page"), named_id("messages")],
            item_count: rows.len(),
            alignment: wire::ListAlignment::Top,
            overdraw: 0.,
            sizing: wire::ListSizingBehavior::Auto,
            following_tail: false,
            revision,
            commands,
            request_handler: 41,
            scroll_handler: None,
            range_start: 0,
            style: crate::render::test_style(div().w_full().h(px(300.)).style().clone()),
            interactivity: Default::default(),
            children: rows,
        };
        container_with_style("page", div().size_full().style().clone(), [list])
    };
    cx.update(gpui_kit::init);
    let mut left = Vec::new();
    let style = div().w(px(240.)).h(px(80.)).style().clone();
    let plain = area("doc", None, "hi @Ada @Bo", style);
    for (field, drawn) in [(mention(64.), true), (plain, false)] {
        let first = listed(field.clone(), 0, Vec::new());
        let window = cx.open_window(size(px(400.), px(300.)), |_, _| ViewTree::new(first));
        let tree = window.root(cx).unwrap();
        let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
        native.update(crate::render::draw_frame);
        let pill = |window: &mut Window, _: &mut App| {
            window.try_find(crate::render::view_id("pill")).is_some()
        };
        assert_eq!(native.update(pill), drawn);
        let at_the_end = listed(field, 1, vec![wire::ListCommand::ScrollToEnd]);
        native.update(|_, cx| tree.update(cx, |tree, cx| tree.replace(at_the_end, &[], cx)));
        for _ in 0..3 {
            native.update(crate::render::refresh_and_draw);
            native.run_until_parked();
        }
        assert!(!native.update(pill), "the row scrolled away");
        left.push(tree.read_with(&native, |tree, _| tree.holds().len()));
    }
    assert_eq!(left[0], left[1], "its row is still held as drawn");
}

#[gpui_kit::test]
fn a_clear_asked_against_a_seed_lands_after_the_adopt(cx: &mut gpui_kit::TestAppContext) {
    let style = div().w(px(240.)).h(px(80.)).style().clone();
    let (tree, mut native) = mounted(area("doc", None, "", style.clone()), cx);
    let path = [named_id("doc")];
    let (events, _subscription) = emitted(&tree, &mut native);
    let seed = |generation: u64, value: &str| {
        let mut root = area("doc", None, value, style.clone());
        let wire::Node::Field {
            generation: shown, ..
        } = &mut root
        else {
            unreachable!()
        };
        *shown = generation;
        root
    };
    native.update(|window, cx| {
        tree.update(cx, |tree, cx| {
            tree.replace(seed(2, "hello"), &[(path.to_vec(), 0)], cx)
        });
        crate::render::draw_frame(window, cx);
    });
    native.run_until_parked();
    let adopt = last_change(&events);
    assert_eq!(
        (
            adopt.generation,
            adopt.revision,
            adopt.edit,
            adopt.text.as_str()
        ),
        (2, 1, None, "hello")
    );
    native.update(|window, cx| {
        tree.update(cx, |tree, cx| {
            tree.execute_widget_command(replace_in(1, &path, 0, 0..5, "x"), window, cx)
                .unwrap();
        });
    });
    native.run_until_parked();
    assert_eq!(text(&tree, &mut native), "hello");
    native.update(|window, cx| {
        tree.update(cx, |tree, cx| {
            tree.execute_widget_command(replace_in(2, &path, 0, 0..5, ""), window, cx)
                .unwrap();
        });
    });
    native.run_until_parked();
    assert_eq!(text(&tree, &mut native), "");
    let cleared = last_change(&events);
    assert_eq!(
        (cleared.generation, cleared.revision, cleared.edit),
        (
            2,
            2,
            Some(wire::Edit {
                range: (0..5).into(),
                len: 0
            })
        )
    );
    native.update(|window, cx| {
        tree.update(cx, |tree, cx| {
            tree.execute_widget_command(replace_in(3, &path, 0, 0..3, "yo"), window, cx)
                .unwrap();
        });
    });
    native.run_until_parked();
    assert_eq!(text(&tree, &mut native), "");
    native.update(|window, cx| {
        tree.update(cx, |tree, cx| tree.replace(seed(3, "abcde"), &[], cx));
        crate::render::draw_frame(window, cx);
    });
    native.run_until_parked();
    assert_eq!(text(&tree, &mut native), "yode");
    assert_eq!(told(&events).last().map(String::as_str), Some("yode"));
}

#[gpui_kit::test]
fn an_adopt_held_by_an_ime_keeps_the_old_generation_until_it_lands(
    cx: &mut gpui_kit::TestAppContext,
) {
    use gpui_kit::EntityInputHandler as _;
    let style = div().w(px(240.)).h(px(80.)).style().clone();
    let (tree, mut native) = mounted(area("doc", None, "ab", style.clone()), cx);
    let path = [named_id("doc")];
    let (events, _subscription) = emitted(&tree, &mut native);
    let state = native.update(|_, cx| {
        let crate::render::inputs::Engine::Area(state) =
            tree.read(cx).fields[&path[..]].engine.clone()
        else {
            unreachable!()
        };
        state
    });
    native.update(|window, cx| {
        state.update(cx, |state, cx| {
            state.focus(window, cx);
            state.set_selected_range(2..2, cx);
            state.replace_and_mark_text_in_range(None, "k", None, window, cx);
        });
    });
    native.run_until_parked();
    native.update(|window, cx| {
        let mut root = area("doc", None, "hello", style.clone());
        let wire::Node::Field { generation, .. } = &mut root else {
            unreachable!()
        };
        *generation = 2;
        tree.update(cx, |tree, cx| tree.replace(root, &[], cx));
        crate::render::draw_frame(window, cx);
    });
    native.run_until_parked();
    native.update(|window, cx| {
        state.update(cx, |state, cx| {
            state.replace_and_mark_text_in_range(None, "ka", None, window, cx);
        });
    });
    native.run_until_parked();
    let composing = last_change(&events);
    assert_eq!(
        (composing.generation, composing.text.as_str()),
        (1, "abka"),
        "the field is the old document until the adopt lands"
    );
    native.update(|window, cx| {
        state.update(cx, |state, cx| {
            state.replace_text_in_range(None, "か", window, cx);
        });
    });
    native.run_until_parked();
    let adopt = last_change(&events);
    assert_eq!(
        (adopt.generation, adopt.edit, adopt.text.as_str()),
        (2, None, "hello")
    );
    assert_eq!(text(&tree, &mut native), "hello");
}

#[gpui_kit::test]
fn under_touch_a_press_on_the_field_that_holds_the_keys_asks_for_the_keyboard_again(
    cx: &mut gpui_kit::TestAppContext,
) {
    crate::contract::testing::touch_first_for_test(true);
    let filled = || crate::render::test_style(sized_style(Some(fill()), Some(fill())));
    let mut line = input("Name", false, false);
    if let wire::Node::Field { style, .. } = &mut line {
        *style = filled();
    }
    let composer = area(
        "c",
        Some("Message"),
        "hi",
        sized_style(Some(fill()), Some(fill())),
    );
    for (field, id) in [(line, "i"), (composer, "c")] {
        let root = sized("root", field, Some(fill()), Some(fill()));
        let (tree, mut native) = mounted(root, cx);
        native.update(|window, _| window.activate_window());
        native.run_until_parked();
        crate::contract::testing::soft_keyboard_asked_for_test();
        focus(&tree, &mut native, &[named_id("root"), named_id(id)]);
        native.run_until_parked();
        assert_eq!(
            crate::contract::testing::soft_keyboard_asked_for_test(),
            ["show"],
            "{id}: taking the keys raised the keyboard once"
        );
        native.simulate_click(
            gpui_kit::point(px(200.), px(150.)),
            gpui_kit::Modifiers::none(),
        );
        native.run_until_parked();
        assert_eq!(
            crate::contract::testing::soft_keyboard_asked_for_test(),
            ["show"],
            "{id}: the keyboard went down while the field kept the keys, and a press on it never asked for it again"
        );
    }
    crate::contract::testing::touch_first_for_test(false);
}

#[gpui_kit::test]
fn return_from_a_software_keyboard_submits_a_one_line_field_once(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut field = input("Message", false, false);
    let wire::Node::Field { id, on_submit, .. } = &mut field else {
        unreachable!()
    };
    *id = wire::ElementIdWire::Name("field".into());
    *on_submit = Some(7);
    let (tree, mut native) = mounted(container("form", [field]), cx);
    focus(&tree, &mut native, &[named_id("form"), named_id("field")]);
    let before = text(&tree, &mut native);
    let (events, _subscription) = emitted(&tree, &mut native);
    native.simulate_input("\n");
    native.run_until_parked();
    let submits = events
        .borrow()
        .iter()
        .filter(|event| matches!(event, wire::Event::Message(7)))
        .count();
    assert_eq!(submits, 1, "Return is the field's submit, once");
    assert_eq!(text(&tree, &mut native), before, "and it types nothing");
    let on_the_field =
        line(&tree, &native).read_with(&native, |state, _| state.input_bounds().center());
    native.simulate_click(on_the_field, gpui_kit::Modifiers::none());
    native.run_until_parked();
    native.simulate_keystrokes("enter");
    native.run_until_parked();
    let submits = events
        .borrow()
        .iter()
        .filter(|event| matches!(event, wire::Event::Message(7)))
        .count();
    assert_eq!(submits, 2, "a hardware Enter is one more submit, never two");
    assert_eq!(text(&tree, &mut native), before);
}

#[gpui_kit::test]
fn a_field_raises_the_keyboard_it_asks_for_and_again_when_that_changes(
    cx: &mut gpui_kit::TestAppContext,
) {
    use crate::contract::{Keyboard, SoftKeyboard};
    crate::contract::testing::touch_first_for_test(true);
    let form_acting = |secure, action| {
        let mut field = input("Email", secure, false);
        let wire::Node::Field { options, .. } = &mut field else {
            unreachable!()
        };
        options.text_input.virtual_keyboard = wire::VirtualKeyboard::Email;
        options.text_input.input_action = action;
        container("form", [field])
    };
    let form = |secure| form_acting(secure, wire::TextInputAction::Unspecified);
    let email = |secure| {
        SoftKeyboard::Show(Keyboard {
            kind: wire::VirtualKeyboard::Email,
            secure,
            takes_pictures: false,
        })
    };
    let (tree, mut native) = mounted(form(false), cx);
    native.update(|window, _| window.activate_window());
    native.run_until_parked();
    crate::contract::testing::keyboards_asked_for_test();
    focus(&tree, &mut native, &[named_id("form"), named_id("i")]);
    native.run_until_parked();
    assert_eq!(
        crate::contract::testing::keyboards_asked_for_test(),
        [email(false)],
        "taking the keys raised the field's own keyboard"
    );
    native.update(|window, cx| {
        tree.update(cx, |tree, cx| tree.replace(form(true), &[], cx));
        crate::render::draw_frame(window, cx);
    });
    native.run_until_parked();
    assert_eq!(
        crate::contract::testing::keyboards_asked_for_test(),
        [email(true)],
        "a field that turns secret while it holds the keys tells the keyboard again"
    );
    native.update(|window, cx| {
        tree.update(cx, |tree, cx| tree.replace(form(true), &[], cx));
        crate::render::draw_frame(window, cx);
    });
    native.run_until_parked();
    assert_eq!(
        crate::contract::testing::keyboards_asked_for_test(),
        [],
        "a frame that changes nothing asks nothing"
    );
    native.update(|window, cx| {
        let sends = form_acting(true, wire::TextInputAction::Send);
        tree.update(cx, |tree, cx| tree.replace(sends, &[], cx));
        crate::render::draw_frame(window, cx);
    });
    native.run_until_parked();
    assert_eq!(
        crate::contract::testing::keyboards_asked_for_test(),
        [],
        "a field that changes only its return key keeps the keyboard it has"
    );
    crate::contract::testing::touch_first_for_test(false);
}

fn growing(
    tree: &Entity<ViewTree>,
    cx: &gpui_kit::App,
) -> Entity<gpui_kit::base::input::TextareaState> {
    let field = tree.read(cx).fields.values().next().expect("a field");
    match &field.engine {
        crate::render::inputs::Engine::Area(state) => state.clone(),
        crate::render::inputs::Engine::Line(_) => unreachable!("a growing field is an area"),
    }
}

fn carets_drawn(
    tree: &Entity<ViewTree>,
    native: &mut gpui_kit::VisualTestContext,
) -> Vec<Point<Pixels>> {
    use gpui_kit::EntityInputHandler as _;
    for _ in 0..3 {
        native.update(crate::render::draw_frame);
    }
    native.update(|window, cx| {
        growing(tree, cx).update(cx, |state, cx| {
            (0..=state.text().len())
                .map(|ix| {
                    let caret = state.bounds_for_range(ix..ix, Bounds::default(), window, cx);
                    caret.expect("a laid-out caret").origin
                })
                .collect()
        })
    })
}

fn laid_out_carets(
    words: &str,
    marks: Vec<wire::TextMark>,
    width: Pixels,
    cx: &mut gpui_kit::TestAppContext,
) -> (Vec<Point<Pixels>>, Pixels) {
    let mut field = area("document", None, words, div().w(width).style().clone());
    if let wire::Node::Field { marks: held, .. } = &mut field {
        *held = marks.into();
    }
    let (tree, mut native) = mounted(field, cx);
    let carets = carets_drawn(&tree, &mut native);
    let width = native.update(|window, _| window.find(host_id("field")).bounds().size.width);
    (carets, width)
}

fn code_mark(range: std::ops::Range<usize>) -> wire::TextMark {
    wire::TextMark {
        range: range.into(),
        mark: wire::Mark::Code,
    }
}

fn within_half_a_pixel(a: Pixels, b: Pixels) -> bool {
    (a - b).abs() < px(0.5)
}

#[gpui_kit::test]
fn inline_code_in_a_field_has_room_laid_out_at_its_sides(cx: &mut gpui_kit::TestAppContext) {
    let words = "ab ccc ef";
    let (plain, _) = laid_out_carets(words, Vec::new(), px(300.), cx);
    let (code, _) = laid_out_carets(words, vec![code_mark(3..6)], px(300.), cx);
    let pad = px(design::spacing::XS as f32);
    let glyph = code[5].x - code[4].x;
    let lead = code[4].x - code[3].x - glyph;
    let trail = code[6].x - code[5].x - glyph;
    assert!(
        within_half_a_pixel(lead, pad) & within_half_a_pixel(trail, pad),
        "room {lead:?} and {trail:?}, not {pad:?}"
    );
    let before_moves = (0..=3).any(|ix| !within_half_a_pixel(code[ix].x, plain[ix].x));
    let after_moves = (6..=words.len())
        .any(|ix| !within_half_a_pixel(code[ix].x - code[6].x, plain[ix].x - plain[6].x));
    assert!(!before_moves & !after_moves, "{code:?} against {plain:?}");
}

#[gpui_kit::test]
fn a_code_block_body_in_a_field_lays_out_no_room(cx: &mut gpui_kit::TestAppContext) {
    let words = "ab\ncc\ndd";
    let (carets, _) = laid_out_carets(words, vec![code_mark(3..8)], px(300.), cx);
    let line_starts = [carets[0].x, carets[3].x, carets[6].x];
    let aligned = (line_starts.iter()).all(|x| within_half_a_pixel(*x, line_starts[0]));
    let glyph = carets[7].x - carets[6].x;
    let no_trailing_room = within_half_a_pixel(carets[8].x - carets[7].x, glyph);
    assert!(aligned & no_trailing_room, "{carets:?}");
}

fn block_mark(range: std::ops::Range<usize>) -> wire::TextMark {
    wire::TextMark {
        range: range.into(),
        mark: wire::Mark::CodeBlock {
            language: String::new(),
        },
    }
}

#[gpui_kit::test]
fn a_block_of_code_in_a_field_is_laid_out_in_from_its_box(cx: &mut gpui_kit::TestAppContext) {
    let text = format!("```\n{}\n```\nwords", "a".repeat(40));
    let (opened, closed) = (3, 4 + 40 + 1);
    let marks = vec![block_mark(opened..closed)];
    let (carets, width) = laid_out_carets(&text, marks, px(120.), cx);
    let inset = px(design::spacing::SM as f32);
    let words = carets[closed + 4];
    for start in [0, opened + 1, closed] {
        let room = carets[start].x - words.x;
        assert!(within_half_a_pixel(room, inset), "{room:?} at {start}");
    }
    let code = &carets[opened + 1..closed];
    let right = (code.iter()).fold(px(0.), |right, caret| right.max(caret.x));
    assert!(
        right <= width - inset,
        "a row to {right:?} in {width:?}: {code:?}"
    );
    assert!(code[39].y > code[0].y, "the line breaks inside its box");
}

#[gpui_kit::test]
fn each_block_of_code_in_a_field_has_one_box_and_an_empty_one_too(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut field = area(
        "document",
        None,
        "```\na\nb\n```\nwords\n```\n\n```",
        div().w(px(240.)).h(px(200.)).style().clone(),
    );
    if let wire::Node::Field { marks, .. } = &mut field {
        *marks = vec![block_mark(3..8), block_mark(21..23)].into();
    }
    let (_tree, mut native) = mounted(field, cx);
    let boxes = native.update(|window, cx| {
        crate::render::draw_frame(window, cx);
        let ground = crate::theme::hsla(crate::theme::palette(cx).surface);
        let quads = window.painted_quads().into_iter();
        quads
            .filter(|quad| quad.background == ground.into())
            .count()
    });
    assert_eq!(boxes, 2);
}

#[gpui_kit::test]
fn a_field_says_who_made_each_change(cx: &mut gpui_kit::TestAppContext) {
    use wire::ChangedBy::{Hand, History, View};
    let (tree, mut native) = document("", cx);
    let (events, _subscription) = emitted(&tree, &mut native);
    native.simulate_input("mine");
    native.run_until_parked();
    assert_eq!(last_change(&events).by, Some(Hand));
    let read = last_change(&events).revision;
    put_in(&tree, &mut native, read, vec![others(0..0, "x")]);
    assert_eq!(last_change(&events).by, Some(View));
    for (key, text, by) in [
        (UNDO, "x", History),
        (REDO, "xmine", History),
        ("backspace", "xmin", Hand),
        (UNDO, "xmine", History),
        ("left", "xmine", Hand),
    ] {
        pressed(&mut native, &[key]);
        let change = last_change(&events);
        assert_eq!((change.text.as_str(), change.by), (text, Some(by)), "{key}");
    }
}

fn gives(tree: &Entity<ViewTree>, native: &mut gpui_kit::VisualTestContext) -> Vec<String> {
    tree.update(native, |tree, _| tree.gives_addresses())
}

#[gpui_kit::test]
fn an_address_typed_is_given_once_and_none_the_view_cut(cx: &mut gpui_kit::TestAppContext) {
    let (tree, mut native) = document("", cx);
    let (events, _subscription) = emitted(&tree, &mut native);
    let (one, two) = ("https://one.example/typed", "https://two.example/typed");
    native.simulate_input(one);
    native.run_until_parked();
    assert_eq!(gives(&tree, &mut native), [one]);
    assert_eq!(gives(&tree, &mut native), [""; 0]);
    native.simulate_input(&format!(" {two}"));
    native.run_until_parked();
    let read = last_change(&events).revision;
    let end = one.len() + 1 + two.len();
    put_in(&tree, &mut native, read, vec![others(end - 5..end, "")]);
    assert_eq!(
        text(&tree, &mut native),
        "https://one.example/typed https://two.example/"
    );
    assert_eq!(gives(&tree, &mut native), [""; 0]);
}

#[gpui_kit::test]
fn an_address_undo_brings_back_is_not_given(cx: &mut gpui_kit::TestAppContext) {
    let (tree, mut native) = document("", cx);
    native.simulate_input("https://a.example/typed");
    native.run_until_parked();
    pressed(&mut native, &[UNDO]);
    assert_eq!(gives(&tree, &mut native), [""; 0]);
    pressed(&mut native, &[REDO]);
    assert_eq!(text(&tree, &mut native), "https://a.example/typed");
    assert_eq!(gives(&tree, &mut native), [""; 0]);
}

#[gpui_kit::test]
fn enter_gives_the_fields_the_paste_key_the_clipboard_and_other_keys_nothing(
    cx: &mut gpui_kit::TestAppContext,
) {
    use crate::runtime::Gives;
    let paste = if cfg!(target_os = "macos") {
        "cmd-v"
    } else {
        "ctrl-v"
    };
    let the_clipboard = Gives {
        fields: false,
        clipboard: true,
    };
    let (tree, mut native) = document("", cx);
    let taken = |native: &gpui_kit::VisualTestContext| {
        tree.read_with(native, |tree, _| {
            (tree.take_activation(), tree.take_gives())
        })
    };
    taken(&native);
    for (key, given) in [
        ("a", Gives::default()),
        ("backspace", Gives::default()),
        (paste, the_clipboard),
        ("enter", Gives::THE_FIELDS),
    ] {
        pressed(&mut native, &[key]);
        let (activation, gives) = taken(&native);
        assert!(activation.is_some(), "{key}");
        assert_eq!(gives, given, "{key}");
    }
    tree.read_with(&native, |tree, _| tree.activate());
    assert_eq!(taken(&native).1, Gives::THE_FIELDS, "a click");
}

#[gpui_kit::test]
fn a_secret_field_gives_no_address_and_a_field_drawn_anew_keeps_what_it_gave(
    cx: &mut gpui_kit::TestAppContext,
) {
    let typed = "https://a.example/typed";
    for (secure, gave) in [(true, false), (false, false), (false, true)] {
        let told = match secure || gave {
            true => Vec::new(),
            false => vec![typed.to_owned()],
        };
        let holding = |held: &str| {
            let mut root = input("Address", secure, false);
            let wire::Node::Field { value, cursor, .. } = &mut root else {
                unreachable!()
            };
            *value = held.into();
            *cursor = wire::TextRange::caret(held.len());
            root
        };
        let (tree, mut native) = mounted(holding(""), cx);
        native.update(|window, cx| {
            let state = tree.read(cx).first_input_for_test().unwrap();
            state.update(cx, |state, cx| state.focus(window, cx));
        });
        native.simulate_input(typed);
        native.run_until_parked();
        if gave {
            assert_eq!(gives(&tree, &mut native), [typed]);
        }
        let tree = drawn_by_new_code(&tree, holding(typed), &mut native);
        assert_eq!(gives(&tree, &mut native), told);
    }
}

#[gpui_kit::test]
fn a_secret_field_answers_each_caret_after_its_own_mask(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::EntityInputHandler as _;
    let (tree, mut native) = mounted(input("Password", true, false), cx);
    let state = line(&tree, &native);
    let carets: Vec<Pixels> = native.update(|window, cx| {
        crate::render::draw_frame(window, cx);
        (0..="hunter2".len())
            .map(|ix| {
                let caret = state.update(cx, |state, cx| {
                    state.bounds_for_range(ix..ix, Bounds::default(), window, cx)
                });
                caret.expect("a laid-out caret").origin.x
            })
            .collect()
    });
    let mask = carets[1] - carets[0];
    assert!(mask > px(0.), "{carets:?}");
    for pair in carets.windows(2) {
        assert!(within_half_a_pixel(pair[1] - pair[0], mask), "{carets:?}");
    }
}

#[test]
fn a_canvas_of_curves_is_painted_as_paths_and_only_push_or_a_dash_offset_is_rasterized() {
    use crate::render::canvas::native_canvas_commands;
    let stroke = wire::CanvasStroke {
        color: Default::default(),
        width: 2.,
        cap: wire::CanvasLineCap::Round,
        join: wire::CanvasLineJoin::Round,
        dash: vec![],
        dash_offset: 0,
    };
    let curve = |stroke: wire::CanvasStroke| wire::CanvasCommand::Draw {
        shape: wire::CanvasShape::Path(vec![
            wire::CanvasSegment::Move([0., 0.]),
            wire::CanvasSegment::Bezier {
                a: [10., 10.],
                b: [20., 10.],
                end: [30., 0.],
            },
            wire::CanvasSegment::Ellipse {
                center: [15., 15.],
                radius: [10., 5.],
                rotation: 0.,
                start: 0.,
                end: std::f32::consts::TAU,
            },
            wire::CanvasSegment::Close,
        ]),
        fill: Some(Default::default()),
        even_odd: true,
        stroke: Some(stroke),
    };
    let dashed = wire::CanvasStroke {
        dash: vec![4., 2.],
        ..stroke.clone()
    };
    assert!(native_canvas_commands(&[
        curve(stroke.clone()),
        curve(dashed.clone())
    ]));
    let offset = wire::CanvasStroke {
        dash_offset: 3,
        ..dashed
    };
    assert!(!native_canvas_commands(&[curve(offset)]));
    let pushed = wire::CanvasCommand::Push {
        translate: [1., 1.],
        rotate: 0.,
        scale: [1., 1.],
        clip: None,
    };
    assert!(!native_canvas_commands(&[
        pushed,
        curve(stroke),
        wire::CanvasCommand::Pop
    ]));
}

const HANGUL: [(bool, &str); 13] = [
    (false, "ㅇ"),
    (true, "아"),
    (true, "안"),
    (false, "ㄴ"),
    (true, "녀"),
    (true, "녕"),
    (false, " "),
    (false, "ㅎ"),
    (true, "하"),
    (false, "ㅅ"),
    (true, "세"),
    (false, "ㅇ"),
    (true, "요"),
];

macro_rules! contract {
    ($contract:expr, |$keys:ident| $body:expr) => {
        match $contract {
            crate::render::inputs::Contract::Line($keys) => $body,
            crate::render::inputs::Contract::Area($keys) => $body,
        }
    };
}

struct Caret {
    laid: Bounds<Pixels>,
    painted: bool,
}

fn caret_drawn(
    tree: &Entity<ViewTree>,
    window: &mut gpui_kit::Window,
    cx: &mut gpui_kit::App,
) -> Caret {
    crate::render::draw_frame(window, cx);
    let field = tree.read(cx).fields.values().next().expect("a field");
    let geometry = match &field.engine {
        crate::render::inputs::Engine::Line(state) => state.read(cx).prepaint_caret_geometry(),
        crate::render::inputs::Engine::Area(state) => state.read(cx).prepaint_caret_geometry(),
    }
    .expect("the field laid out its caret");
    let mut laid = geometry.cursor_bounds();
    laid.origin.y += geometry.scroll_offset().y;
    let painted = caret_opacity(laid, window).is_some();
    Caret { laid, painted }
}

fn caret_opacity(laid: Bounds<Pixels>, window: &gpui_kit::Window) -> Option<f32> {
    let scale = window.scale_factor();
    let quads = window.painted_quads();
    let caret = quads.iter().find(|quad| {
        let x = quad.bounds.origin.x.0 / scale;
        let y = quad.bounds.origin.y.0 / scale;
        let width = quad.bounds.size.width.0 / scale;
        (x - f32::from(laid.origin.x)).abs() <= 1.
            && (y - f32::from(laid.origin.y)).abs() <= 1.
            && width <= 3.
    })?;
    caret.background.as_solid().map(|color| color.a)
}

#[gpui_kit::test]
fn a_caret_blinks_and_its_view_renders_nothing(cx: &mut gpui_kit::TestAppContext) {
    use std::time::Duration;
    const KEY: crate::perf::Key = crate::perf::Key::View {
        program: "caret-blinks",
        instance: 1,
    };
    cx.update(gpui_kit::init);
    cx.update(crate::theme::configure_native_theme);
    let _perf = crate::perf::on_for_test();
    let root = sized(
        "root",
        input("Name", false, false),
        Some(fill()),
        Some(fill()),
    );
    let window = cx.open_window(size(px(400.), px(300.)), |_, _| {
        ViewTree::new(root).with_perf_key(KEY)
    });
    let tree = window.root(cx).unwrap();
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    native.update(|window, _| window.activate_window());
    native.run_until_parked();
    focus(&tree, &mut native, &[named_id("root"), named_id("i")]);
    let laid = native.update(|window, cx| caret_drawn(&tree, window, cx).laid);
    let frames = |native: &gpui_kit::VisualTestContext| {
        native.run_until_parked();
        (0..10)
            .take_while(|_| native.simulate_scheduled_frame())
            .count()
    };
    let shown = |native: &mut gpui_kit::VisualTestContext| {
        native.update(|window, _| caret_opacity(laid, window).is_some_and(|opacity| opacity > 0.))
    };
    let renders = || crate::perf::snapshot(true)["views"]["caret-blinks/1"]["renders"].as_u64();
    assert!(frames(&native) < 10, "a caret keeps the frames coming");
    assert!(shown(&mut native), "a caret starts hidden");
    let drawn = renders();
    assert!(drawn.is_some());
    native.take_shown();
    for solid in [false, true, false, true] {
        native.executor().advance_clock(Duration::from_millis(499));
        assert_eq!(frames(&native), 0, "a frame came between two blinks");
        native.executor().advance_clock(Duration::from_millis(1));
        assert!((1..10).contains(&frames(&native)), "a blink took no frame");
        assert_eq!(shown(&mut native), solid);
    }
    assert_eq!(
        renders(),
        drawn,
        "a blink rendered the view around its field"
    );
    let shown = native.take_shown();
    let caret = laid.dilate(px(2.)).scale(2.);
    assert!(
        !shown.is_empty() && shown.iter().all(|region| region.union(&caret) == caret),
        "a blink showed {shown:?}, and the caret is at {laid:?}"
    );
}

#[gpui_kit::test]
fn under_ios_the_field_draws_its_caret_where_it_lays_out_the_text(
    cx: &mut gpui_kit::TestAppContext,
) {
    use crate::contract::testing::{os_edits_touched_text_for_test, touch_first_for_test};
    use gpui_kit::EntityInputHandler as _;
    os_edits_touched_text_for_test(true);
    touch_first_for_test(true);
    let composer = area("c", Some("Message"), "", sized_style(Some(fill()), None));
    for (field, id) in [(input("Name", false, false), "i"), (composer, "c")] {
        let root = sized("root", field, Some(fill()), Some(fill()));
        let path = [named_id("root"), named_id(id)];
        let (tree, mut native) = mounted(root, cx);
        native.update(|window, _| window.activate_window());
        native.run_until_parked();
        focus(&tree, &mut native, &path);
        native.run_until_parked();
        let contract = native.update(|_, cx| {
            tree.read(cx)
                .fields
                .values()
                .next()
                .expect("a field")
                .contract
                .clone()
        });
        let mut syllable = native.update(|window, cx| {
            let end = contract!(&contract, |keys| keys.update(cx, |keys, cx| {
                keys.selected_text_range(false, window, cx)
                    .expect("a caret")
                    .range
                    .end
            }));
            end..end
        });
        for (step, (composes, jamo)) in HANGUL.iter().cycle().take(HANGUL.len() * 8).enumerate() {
            if *composes {
                native.update(|window, cx| {
                    contract!(&contract, |keys| keys.update(cx, |keys, cx| {
                        keys.set_selected_text_range(syllable.clone(), window, cx)
                    }));
                    window.dispatch_keystroke(Keystroke::parse("backspace").unwrap(), cx);
                });
            }
            native.update(|window, cx| {
                contract!(&contract, |keys| keys.update(cx, |keys, cx| {
                    keys.replace_text_in_range(None, jamo, window, cx)
                }));
            });
            let start = if *composes {
                syllable.start
            } else {
                syllable.end
            };
            syllable = start..start + jamo.encode_utf16().count();
            let (asked, keyed) = native.update(|window, cx| {
                let caret = caret_drawn(&tree, window, cx);
                let asked = contract!(&contract, |keys| keys.update(cx, |keys, cx| {
                    let end = keys
                        .selected_text_range(false, window, cx)
                        .expect("a caret")
                        .range
                        .end;
                    keys.bounds_for_range(end..end, Bounds::default(), window, cx)
                }))
                .expect("UIKit reads a caret");
                (asked, caret)
            });
            native.run_until_parked();
            let settled = native.update(|window, cx| caret_drawn(&tree, window, cx));
            let shown = text_at(&tree, &mut native, &path);
            let middle = keyed.laid.center().y;
            assert!(
                keyed.painted && settled.painted,
                "{id} step {step} after {shown:?}: the field draws no caret at {:?} (keyed) or {:?} (settled)",
                keyed.laid,
                settled.laid
            );
            assert!(
                within_half_a_pixel(asked.origin.x, keyed.laid.origin.x)
                    && asked.top() <= middle
                    && middle <= asked.bottom(),
                "{id} step {step} after {shown:?}: UIKit reads {asked:?} where the field lays out {:?}",
                keyed.laid
            );
        }
    }
    touch_first_for_test(false);
    os_edits_touched_text_for_test(false);
}

#[gpui_kit::test]
fn a_bold_word_ends_where_the_view_says_it_does_as_the_writer_goes_on(
    cx: &mut gpui_kit::TestAppContext,
) {
    let words = "a **b**";
    let bold = wire::TextMark {
        range: (2..7).into(),
        mark: wire::Mark::Strong,
    };
    let frame = |read: u64| {
        let mut field = area("doc", None, words, div().w(px(240.)).style().clone());
        if let wire::Node::Field {
            marks, revision, ..
        } = &mut field
        {
            *marks = vec![bold.clone()].into();
            *revision = read;
        }
        field
    };
    let (tree, mut native) = mounted(frame(0), cx);
    let path = [named_id("doc")];
    focus(&tree, &mut native, &path);
    let (events, _subscription) = emitted(&tree, &mut native);
    let mut typed = |letter: &str| {
        native.simulate_input(letter);
        native.run_until_parked();
        let heard = last_change(&events);
        native.update(|window, cx| {
            let read = [(path.to_vec(), heard.revision)];
            tree.update(cx, |tree, cx| {
                tree.replace(frame(heard.revision), &read, cx)
            });
            crate::render::draw_frame(window, cx);
        });
        heard.marks.expect("the field's marks")[0].range.end
    };
    assert_eq!(
        typed("c"),
        8,
        "the field takes what is typed at a bold word as bold"
    );
    assert_eq!(
        typed("d"),
        7,
        "until the view has read it and says where the word ends"
    );
}

#[gpui_kit::test]
fn hidden_markup_takes_no_room_until_the_caret_is_at_its_words(cx: &mut gpui_kit::TestAppContext) {
    let words = "ab **cd** ef";
    let (plain, _) = laid_out_carets(words, Vec::new(), px(300.), cx);
    let mut field = area("document", None, words, div().w(px(300.)).style().clone());
    if let wire::Node::Field { conceal, .. } = &mut field {
        let hidden = |range: std::ops::Range<usize>| wire::TextHidden {
            range: range.into(),
            shown: String::new(),
        };
        *conceal = vec![wire::TextConceal {
            span: (3..9).into(),
            hidden: vec![hidden(3..5), hidden(7..9)],
        }]
        .into();
    }
    let (tree, mut native) = mounted(field, cx);
    let hidden = carets_drawn(&tree, &mut native);
    assert!(within_half_a_pixel(hidden[5].x, hidden[3].x), "{hidden:?}");
    assert!(within_half_a_pixel(hidden[9].x, hidden[7].x), "{hidden:?}");
    let shown = plain[7].x - plain[5].x;
    assert!(
        within_half_a_pixel(hidden[7].x - hidden[5].x, shown),
        "{hidden:?}"
    );

    native.update(|_, cx| {
        growing(&tree, cx).update(cx, |state, cx| state.set_selected_range(6..6, cx));
    });
    let revealed = carets_drawn(&tree, &mut native);
    let as_written = (revealed.iter())
        .zip(&plain)
        .all(|(at, plain)| within_half_a_pixel(at.x, plain.x));
    assert!(as_written, "{revealed:?} against {plain:?}");
}
