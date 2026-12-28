//! What draws of a view that is given another size: only what goes by that size.
use super::*;
use gpui_kit::Shows;

/// None is as wide as the window, which would cut the row.
pub(super) const WIDTHS: [f32; 7] = [310., 290., 333., 332.5, 391., 260., 300.];

/// A view with `held` as wide as the room it answers beside.
pub(super) fn in_a_room(
    held: &Entity<Piece>,
    cx: &mut TestAppContext,
) -> (Entity<Piece>, Rc<Cell<f32>>) {
    let room = Rc::new(Cell::new(300.));
    let (held, wide) = (held.clone(), room.clone());
    let root = piece(cx, move |_, _| {
        column().w(px(wide.get())).child(held.clone().retained())
    });
    (root, room)
}

/// In which of [`WIDTHS`] each of `views` was drawn, the first of them as wide as each. At each width
/// the window is as one that was drawn whole.
fn drawn_in<const N: usize>(views: [&Entity<Piece>; N], cx: &mut TestAppContext) -> [Vec<f32>; N] {
    let (root, room) = in_a_room(views[0], cx);
    let mut native = open(&root, cx);
    native.update(|window, _| window.simulate_a11y());
    native.run_until_parked();
    native.simulate_mouse_move(point(px(390.), px(390.)), None, Default::default());
    let mut found = std::array::from_fn(|_| Vec::new());
    for wide in WIDTHS {
        let before = renders(views, &native);
        room.set(wide);
        change(&root, &mut native);
        let after = renders(views, &native);
        for (found, (before, after)) in found.iter_mut().zip(before.into_iter().zip(after)) {
            found.extend((before != after).then_some(wide));
        }
        is_drawn_as_a_whole_window_is(&mut native);
    }
    found
}

fn never() -> Vec<f32> {
    Vec::new()
}

#[gpui_kit::test]
fn a_row_is_kept_at_every_width_that_nothing_in_it_shows(cx: &mut TestAppContext) {
    let words = piece(cx, |_, _| div().child("words"));
    let hovered = piece(cx, |_, _| {
        let row = div().id("row").role(Role::ListItem);
        row.hover(|style| style.bg(red())).child("words")
    });
    let in_a_column = piece(cx, |_, _| {
        let column = boxed(100., 30.).bg(red()).child("words");
        div().flex().justify_center().child(column)
    });
    let filled = piece(cx, |_, _| div().bg(blue()).child("words"));
    let framed = piece(cx, |_, _| {
        let row = div().p(px(3.)).border_1().border_color(green());
        row.rounded(px(200.)).bg(blue()).child("words")
    });
    let line = || div().flex_1().h(px(1.)).bg(red());
    let divided = piece(cx, move |_, _| {
        let row = div().flex().items_center();
        row.child(line()).child("words").child(line())
    });
    let until_hovered = piece(cx, |_, _| {
        let more = div().absolute().right_0().invisible().child("more");
        let more = more.group_hover("row", |more| more.visible());
        div().relative().group("row").child("words").child(more)
    });
    let kept = [
        ("words", words),
        ("hovered", hovered),
        ("centred", in_a_column),
        ("filled", filled),
        ("framed", framed),
        ("divided", divided),
        ("until hovered", until_hovered),
    ];
    for (what, row) in kept {
        assert_eq!(drawn_in([&row], cx), [never()], "{what}");
    }
}

#[gpui_kit::test]
fn a_row_is_drawn_at_each_width_that_something_in_it_shows(cx: &mut TestAppContext) {
    let shaded = piece(cx, |_, _| div().shadow_sm().child("words"));
    let at_both_ends = piece(cx, |_, _| {
        div().flex().justify_between().child("one").child("other")
    });
    let to_the_right = piece(cx, |_, _| div().text_right().child("words"));
    let cut = piece(cx, |_, _| div().overflow_hidden().child("words"));
    let does_not_say = piece(cx, |_, _| {
        div().h(px(9.)).child(
            canvas(|_, _, _| {}, |_, _, _, _| {})
                .moving_along()
                .size_full(),
        )
    });
    let drawn = [
        ("shaded", shaded),
        ("at both ends", at_both_ends),
        ("to the right", to_the_right),
        ("cut", cut),
        ("does not say", does_not_say),
    ];
    for (what, row) in drawn {
        assert_eq!(drawn_in([&row], cx), [WIDTHS.to_vec()], "{what}");
    }
}

#[gpui_kit::test]
fn words_are_drawn_at_the_widths_that_wrap_them_otherwise(cx: &mut TestAppContext) {
    let said = "some words to wrap in a narrow column, and more of them in a wide one";
    let layout: Rc<RefCell<Option<TextLayout>>> = Default::default();
    let made = layout.clone();
    let row = piece(cx, move |_, _| {
        let text = StyledText::new(said);
        *made.borrow_mut() = Some(text.layout().clone());
        div().child(text)
    });
    let lines = || {
        let layout = layout.borrow();
        let layout = layout.as_ref().unwrap();
        let begins = layout.bounds().origin;
        let at = |index| layout.position_for_index(index).unwrap() - begins;
        (0..said.len()).map(at).collect::<Vec<_>>()
    };
    let (root, room) = in_a_room(&row, cx);
    let mut native = open(&root, cx);
    let mut seen = [false; 2];
    let mut before = lines();
    for wide in (160..400).step_by(6).chain((160..400).rev().step_by(7)) {
        let drawn = renders([&row], &native);
        room.set(wide as f32);
        change(&root, &mut native);
        let now = lines();
        let is_wrapped_otherwise = now != before;
        assert_eq!(
            renders([&row], &native) != drawn,
            is_wrapped_otherwise,
            "{wide}"
        );
        is_drawn_as_a_whole_window_is(&mut native);
        seen[usize::from(is_wrapped_otherwise)] = true;
        before = now;
    }
    assert_eq!(seen, [true; 2]);
}

/// A field that is as tall as its rows, and its state.
fn field(
    cx: &mut TestAppContext,
    holds: impl Fn(TextareaState) -> TextareaState + 'static,
) -> (Entity<Piece>, Entity<TextareaState>) {
    let made = Rc::new(OnceCell::new());
    let state = made.clone();
    let row = piece(cx, move |window, cx| {
        let new =
            |cx: &mut Context<_>| holds(TextareaState::new(window, cx).auto_grow(1, usize::MAX));
        div().child(Textarea::new(state.get_or_init(|| cx.new(new))))
    });
    open(&row, cx);
    (row, made.get().unwrap().clone())
}

#[gpui_kit::test]
fn a_field_is_drawn_at_the_widths_that_break_its_rows_otherwise(cx: &mut TestAppContext) {
    let (row, _) = field(cx, |state| state.default_value("words"));
    assert_eq!(drawn_in([&row], cx), [never()]);
    let (row, _) = field(cx, |state| state);
    assert_eq!(drawn_in([&row], cx), [never()]);

    let said = "some words to wrap in a narrow column, and more of them in a wide one";
    let (row, state) = field(cx, move |state| state.default_value(said));
    let (root, room) = in_a_room(&row, cx);
    let mut native = open(&root, cx);
    // Every drawing leaves the field's rows as the whole one has them.
    let rows = |native: &mut VisualTestContext| {
        is_drawn_as_a_whole_window_is(native);
        let at = |index| {
            state.read_with(native, |state, _| {
                state.range_to_bounds(&(index..index + 1))
            })
        };
        let begins = at(0).unwrap().origin;
        let laid = (0..said.len()).map(|index| at(index).map(|laid| laid.origin - begins));
        laid.collect::<Vec<_>>()
    };
    let mut seen = [false; 2];
    let mut before = rows(&mut native);
    for wide in (160..400).step_by(6).chain((160..400).rev().step_by(7)) {
        let drawn = renders([&row], &native);
        room.set(wide as f32);
        change(&root, &mut native);
        let is_drawn = renders([&row], &native) != drawn;
        let now = rows(&mut native);
        let is_wrapped_otherwise = now != before;
        assert_eq!(is_drawn, is_wrapped_otherwise, "{wide}");
        seen[usize::from(is_wrapped_otherwise)] = true;
        before = now;
    }
    assert_eq!(seen, [true; 2]);
}

#[gpui_kit::test]
fn a_field_is_drawn_at_each_width_that_something_in_it_goes_by(cx: &mut TestAppContext) {
    let hint = "a hint too long for any of the rooms it is shown in, so that it is cut there";
    let drawn = [
        ("a hint", field(cx, move |state| state.placeholder(hint))),
        (
            "from its end",
            field(cx, |state| state.default_value("שלום")),
        ),
        ("capped", {
            field(cx, |state| state.auto_grow(1, 8).default_value("words"))
        }),
        ("on one row", {
            field(cx, |state| state.soft_wrap(false).default_value("words"))
        }),
    ];
    for (what, (row, _)) in drawn {
        assert_eq!(drawn_in([&row], cx), [WIDTHS.to_vec()], "{what}");
    }
}

#[gpui_kit::test]
fn a_field_kept_at_another_width_takes_a_press_as_far_as_it_reaches(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (row, state) = field(cx, |state| state.default_value("words"));
    let (root, room) = in_a_room(&row, cx);
    let mut native = open(&root, cx);
    for (wide, is_there) in [(350., true), (300., false), (340., true)] {
        let away = point(px(390.), px(390.));
        native.simulate_mouse_move(away, None, Default::default());
        native.update(|window, cx| {
            window.blur(cx);
            state.update(cx, |state, cx| state.set_selected_range(0..0, cx));
        });
        change(&row, &mut native);
        let before = renders([&row], &native);
        room.set(wide);
        change(&root, &mut native);
        assert_eq!(renders([&row], &native), before, "{wide}");
        let at = point(px(330.), px(5.));
        native.simulate_mouse_move(at, None, Default::default());
        native.simulate_click(at, Default::default());
        let caret = state.read_with(&native, |state, _| state.cursor());
        let expected = if is_there { "words".len() } else { 0 };
        assert_eq!(caret, expected, "{wide}");
        is_drawn_as_a_whole_window_is(&mut native);
    }
}

#[gpui_kit::test]
fn a_view_is_kept_in_one_that_is_drawn_and_draws_in_one_that_is_kept(cx: &mut TestAppContext) {
    let inner = piece(cx, |_, _| div().bg(red()).child("words"));
    let held = inner.clone();
    let outer = piece(cx, move |_, _| {
        let outer = div().shadow_sm().p(px(10.));
        outer.child(held.clone().retained())
    });
    let drawn = drawn_in([&outer, &inner], cx);
    assert_eq!(drawn, [WIDTHS.to_vec(), never()]);

    let inner = piece(cx, |_, _| div().shadow_sm().child("words"));
    let held = inner.clone();
    let outer = piece(cx, move |_, _| {
        column().child("words").child(held.clone().retained())
    });
    let [_, inner_drawn] = drawn_in([&outer, &inner], cx);
    assert_eq!(inner_drawn, WIDTHS);
}

#[gpui_kit::test]
fn what_changes_in_a_view_kept_at_another_width_is_drawn_as_wide_as_that_is(
    cx: &mut TestAppContext,
) {
    let color = Rc::new(Cell::new(None));
    let told = color.clone();
    let inner = piece(cx, move |_, _| {
        let row = div().child("words");
        row.when_some(told.get(), |row, color: Hsla| row.bg(color))
    });
    let held = inner.clone();
    let outer = piece(cx, move |_, _| {
        let outer = column().bg(blue()).child("words");
        outer.child(held.clone().retained())
    });
    let (root, room) = in_a_room(&outer, cx);
    let mut native = open(&root, cx);
    let steps = [
        (320., Some(red())),
        (280., None),
        (350., Some(green())),
        (310., Some(green())),
    ];
    for (wide, to) in steps {
        let before = renders([&outer], &native);
        room.set(wide);
        change(&root, &mut native);
        assert_eq!(renders([&outer], &native), before, "{wide}");
        color.set(to);
        change(&inner, &mut native);
        room.set(wide + 7.);
        change(&root, &mut native);
        is_drawn_as_a_whole_window_is(&mut native);
    }
}

#[gpui_kit::test]
fn a_ground_with_no_room_shows_once_its_row_has_some(cx: &mut TestAppContext) {
    let row = piece(cx, |_, _| {
        let ground = div().h(px(4.)).bg(red());
        column().pl(px(250.)).child(ground)
    });
    let (root, room) = in_a_room(&row, cx);
    room.set(250.);
    let mut native = open(&root, cx);
    let before = renders([&row], &native);
    for (wide, shown) in [(300., 1), (250., 0), (380., 1)] {
        room.set(wide);
        change(&root, &mut native);
        let painted = tops_and_opacities_painted_in(red(), &mut native);
        assert_eq!(painted.len(), shown, "{wide}");
        assert_eq!(renders([&row], &native), before, "{wide}");
    }
    is_drawn_as_a_whole_window_is(&mut native);
}

#[gpui_kit::test]
fn a_row_kept_at_another_width_goes_where_the_ones_over_it_push_it(cx: &mut TestAppContext) {
    let row = piece(cx, |_, _| {
        let row = div().id("row").border_1().border_color(green());
        row.bg(blue()).hover(|row| row.bg(red())).child("words")
    });
    let sides = [300., 20.].map(|side| Rc::new(Cell::new(side)));
    let (held, told) = (row.clone(), sides.clone());
    let root = piece(cx, move |_, _| {
        let [wide, high] = told.each_ref().map(|side| side.get());
        let over = boxed(50., high).bg(blue());
        column()
            .w(px(wide))
            .child(over)
            .child(held.clone().retained())
    });
    let mut native = open(&root, cx);
    for to in [[320., 40.], [320., 60.], [280., 20.], [281., 21.]] {
        let before = renders([&row], &native);
        sides.iter().zip(to).for_each(|(side, to)| side.set(to));
        change(&root, &mut native);
        assert_eq!(renders([&row], &native), before, "{to:?}");
        is_drawn_as_a_whole_window_is(&mut native);
    }
}

#[gpui_kit::test]
fn a_row_kept_at_another_width_hears_the_pointer_as_far_as_it_reaches(cx: &mut TestAppContext) {
    for is_in_another in [false, true] {
        let pressed = Rc::new(Cell::new(0));
        let told = pressed.clone();
        let row = piece(cx, move |_, _| {
            let told = told.clone();
            let row = div().id("row").hover(|row| row.bg(red())).child("words");
            row.on_click(move |_, _, _| told.set(told.get() + 1))
        });
        let held = row.clone();
        let around = piece(cx, move |_, _| div().child(held.clone().retained()));
        let laid = if is_in_another { &around } else { &row };
        let (root, room) = in_a_room(laid, cx);
        let mut native = open(&root, cx);
        let away = point(px(390.), px(390.));
        for (wide, is_there) in [(350., true), (300., false), (340., true)] {
            native.simulate_mouse_move(away, None, Default::default());
            let before = renders([&row], &native);
            room.set(wide);
            change(&root, &mut native);
            assert_eq!(renders([&row], &native), before, "{wide}");
            let at = point(px(330.), px(5.));
            native.simulate_mouse_move(at, None, Default::default());
            native.simulate_click(at, Default::default());
            assert_eq!(pressed.take(), usize::from(is_there), "{wide}");
            let hovered = tops_and_opacities_painted_in(red(), &mut native);
            assert_eq!(hovered.len(), usize::from(is_there), "{wide}");
            is_drawn_as_a_whole_window_is(&mut native);
        }
    }
}

#[gpui_kit::test]
fn a_place_kept_from_a_drawing_tells_how_wide_its_row_is_now(cx: &mut TestAppContext) {
    let at = Kept::default();
    let told = at.clone();
    let row = piece(cx, move |_, _| {
        let at = told.clone();
        let keeps = canvas(
            move |bounds, window, _| at.set(Some(window.drawn_bounds(bounds))),
            |_, _, _, _| {},
        );
        let keeps = keeps.moving_along().showing(Shows::Nothing);
        div().h(px(20.)).child(keeps.size_full())
    });
    let (root, room) = in_a_room(&row, cx);
    let mut native = open(&root, cx);
    let before = renders([&row], &native);
    for wide in WIDTHS {
        room.set(wide);
        change(&root, &mut native);
        let now = native.update(|window, _| at.get().unwrap().now(window));
        assert_eq!(now.size, size(px(wide), px(20.)));
    }
    assert_eq!(renders([&row], &native), before);
}

#[gpui_kit::test]
fn a_table_in_the_middle_of_its_room_is_kept_at_every_width_of_that(cx: &mut TestAppContext) {
    let fields: [_; 3] = std::array::from_fn(|_| field(cx, |state| state.default_value("a")).0);
    let cells = fields.each_ref().map(|held| {
        let held = held.clone();
        piece(cx, move |_, _| {
            let edge = div().absolute().top_0().bottom_0().left_0().w(px(1.));
            let cell = div().relative().px(px(8.)).child(held.clone().retained());
            cell.child(edge.bg(green()))
        })
    });
    let held = cells.clone();
    let table = piece(cx, move |_, _| {
        let share = |cell: &Entity<Piece>| div().flex_1().min_w_0().child(cell.clone().retained());
        // No cell is whole device pixels wide.
        let line = div().flex().w(px(201.)).border_1().border_color(green());
        let line = line.children(held.iter().map(share));
        div().flex().justify_center().child(line)
    });
    let ([one, two, three], [in_one, in_two, in_three]) = (&cells, &fields);
    let views = [&table, one, two, three, in_one, in_two, in_three];
    let (root, room) = in_a_room(&table, cx);
    let mut native = open(&root, cx);
    native.simulate_mouse_move(point(px(390.), px(390.)), None, Default::default());
    for wide in WIDTHS {
        let before = renders(views, &native);
        room.set(wide);
        change(&root, &mut native);
        assert_eq!(renders(views, &native), before, "{wide}");
        is_drawn_as_a_whole_window_is(&mut native);
    }
}
