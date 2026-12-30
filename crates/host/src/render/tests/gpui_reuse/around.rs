//! What draws of a view that holds one which has to be drawn: that one, and nothing around it that does
//! not go by it.
use super::fit::{WIDTHS, in_a_room};
use super::*;

/// What a view draws around the one in it.
type Around = fn(AnyElement) -> gpui_kit::Div;

/// A row that is drawn at every width it is given.
fn drawn_at_each(cx: &mut TestAppContext) -> Entity<Piece> {
    piece(cx, |_, _| {
        let row = div().id("shaded").bg(blue()).shadow_sm().child("words");
        row.hover(|row| row.bg(red()))
    })
}

/// A view that draws `around` with `held` in it.
fn holding(
    held: &Entity<Piece>,
    cx: &mut TestAppContext,
    around: impl Fn(AnyElement) -> gpui_kit::Div + 'static,
) -> Entity<Piece> {
    let held = held.clone();
    piece(cx, move |_, _| {
        around(held.clone().retained().into_any_element())
    })
}

/// How often each of `views` is drawn as `to` is done, twice before the window is held against one that
/// was drawn whole: what was taken around a view is taken so again.
fn drawn_as<const N: usize>(
    views: [&Entity<Piece>; N],
    native: &mut VisualTestContext,
    mut to: impl FnMut(f32, &mut VisualTestContext),
) -> [usize; N] {
    native.simulate_mouse_move(point(px(399.), px(399.)), None, Default::default());
    let mut found = [0; N];
    for wide in WIDTHS {
        let before = renders(views, native);
        to(wide - 11., native);
        to(wide, native);
        let after = renders(views, native);
        for (found, (before, after)) in found.iter_mut().zip(before.into_iter().zip(after)) {
            *found += after - before;
        }
        is_drawn_as_a_whole_window_is(native);
    }
    found
}

/// The same, as `held` is given each of [`WIDTHS`].
fn drawn_in<const N: usize>(
    held: &Entity<Piece>,
    views: [&Entity<Piece>; N],
    cx: &mut TestAppContext,
) -> [usize; N] {
    let (root, room) = in_a_room(held, cx);
    let mut native = open(&root, cx);
    drawn_as(views, &mut native, |wide, native| {
        room.set(wide);
        change(&root, native);
    })
}

const EACH_TIME: usize = 2 * WIDTHS.len();

#[gpui_kit::test]
fn a_view_is_kept_around_one_that_is_drawn(cx: &mut TestAppContext) {
    let around: [(&str, Around); 6] = [
        ("alone", |inner| div().child(inner)),
        ("beside", |inner| {
            let column = column().bg(green()).p(px(4.)).child("over it");
            column.child(inner).child("under it")
        }),
        ("covered", |inner| {
            let over = boxed(20., 10.).absolute().top_0().left_0();
            div().relative().child(inner).child(over.bg(green()))
        }),
        ("styled", |inner| {
            let around = div().text_size(px(9.)).text_color(red());
            around.opacity(0.5).child(div().opacity(0.5).child(inner))
        }),
        ("in the middle", |inner| {
            let column = boxed(100., 30.).bg(green()).child(inner);
            div().flex().justify_center().child(column)
        }),
        ("stopped at", |inner| {
            let stop = |id: &'static str| div().id(id).tab_index(0).child(id);
            column().child(stop("one")).child(inner).child(stop("two"))
        }),
    ];
    for (what, around) in around {
        let inner = match what {
            "in the middle" => piece(cx, |_, _| {
                let more = div().absolute().right_0().child(stays());
                div().relative().child("words").child(more)
            }),
            _ => drawn_at_each(cx),
        };
        let outer = holding(&inner, cx, around);
        let drawn = drawn_in(&outer, [&outer, &inner], cx);
        assert_eq!(drawn, [0, EACH_TIME], "{what}");
    }
}

#[gpui_kit::test]
fn a_view_is_kept_around_a_field_given_another_width(cx: &mut TestAppContext) {
    let field = OnceCell::new();
    let row = piece(cx, move |window, cx| {
        let state = field.get_or_init(|| {
            cx.new(|cx| {
                let words = "words that wrap in a narrow room and in a wide one stand in a line";
                let state = TextareaState::new(window, cx).auto_grow(1, 8);
                state.default_value(words)
            })
        });
        div().child(Textarea::new(state))
    });
    let outer = holding(&row, cx, |row| column().p(px(4.)).child(row).child("words"));
    let around = holding(&outer, cx, |outer| div().child(outer));
    let views = [&around, &outer, &row];
    assert_eq!(drawn_in(&around, views, cx), [0, 0, EACH_TIME]);
}

#[gpui_kit::test]
fn views_are_kept_around_views_that_are_kept_around_one_that_is_drawn(cx: &mut TestAppContext) {
    let [one, other] = [drawn_at_each(cx), drawn_at_each(cx)];
    let kept = piece(cx, |_, _| div().bg(green()).child("words"));
    let around_one = holding(&one, cx, |one| column().p(px(3.)).child(one).child("words"));
    let held = [around_one.clone(), kept.clone(), other.clone()];
    let outer = piece(cx, move |_, _| {
        let [around_one, kept, other] = held.clone();
        let as_wide = div().w_full().h(px(20.)).style().clone();
        column()
            .child(around_one.retained())
            .child(kept.retained())
            .child("words")
            .child(AnyView::from(other).cached(as_wide))
    });
    let views = [&outer, &around_one, &kept, &one, &other];
    let drawn = drawn_in(&outer, views, cx);
    assert_eq!(drawn, [0, 0, 0, EACH_TIME, EACH_TIME]);
}

#[gpui_kit::test]
fn a_view_is_drawn_with_the_one_it_draws_some_of(cx: &mut TestAppContext) {
    let outer: Rc<OnceCell<Entity<Piece>>> = Default::default();
    let told = outer.clone();
    let inner = piece(cx, move |window, _| {
        let drawn_in = told.get().map(Entity::entity_id);
        drawn_in.into_iter().for_each(|view| window.drawn_in(view));
        div().shadow_sm().child("words")
    });
    let around = outer.get_or_init(|| holding(&inner, cx, |inner| div().child(inner)));
    assert_eq!(drawn_in(around, [around, &inner], cx), [EACH_TIME; 2]);
}

#[gpui_kit::test]
fn a_view_moves_along_around_one_that_stays(cx: &mut TestAppContext) {
    for clips in [false, true] {
        let inner = piece(cx, |_, _| div().bg(blue()).child("words").child(stays()));
        let outer = holding(&inner, cx, move |inner| {
            let middle = boxed(200., 9.).when(clips, |middle| middle.overflow_hidden());
            let column = column().bg(green()).child("over it");
            column.child(middle.child(inner)).child("under it")
        });
        let around = holding(&outer, cx, |outer| div().pl(px(7.)).child(outer));
        let over = Rc::new(Cell::new(10.));
        let (held, high) = (around.clone(), over.clone());
        let root = piece(cx, move |_, _| {
            let over = boxed(50., high.get()).bg(red());
            column().child(over).child(held.clone().retained())
        });
        let mut native = open(&root, cx);
        let views = [&around, &outer, &inner];
        let drawn = drawn_as(views, &mut native, |high, native| {
            over.set(high - 200.);
            change(&root, native);
        });
        // What clips one tells a view around it nothing of where it is once that moves.
        let of_outer = if clips { EACH_TIME } else { 0 };
        assert_eq!(drawn, [0, of_outer, EACH_TIME], "{clips}");
    }
}

#[gpui_kit::test]
fn a_scroll_takes_along_a_view_kept_around_one_that_was_drawn(cx: &mut TestAppContext) {
    let inner = drawn_at_each(cx);
    let outer = holding(&inner, cx, |inner| {
        let column = column().bg(green()).child("over it");
        column.child(inner).child("under it")
    });
    let (handle, room) = (ScrollHandle::new(), Rc::new(Cell::new(300.)));
    let (held, scrolls, wide) = (outer.clone(), handle.clone(), room.clone());
    let root = piece(cx, move |_, _| {
        let scroller = div().id("scroller").w(px(wide.get())).h(px(100.));
        let scroller = scroller.overflow_y_scroll().track_scroll(&scrolls);
        let long = boxed(10., 500.);
        scroller.child(held.clone().retained()).child(long)
    });
    let mut native = open(&root, cx);
    let mut down = 0.;
    let drawn = drawn_as([&outer, &inner], &mut native, |wide, native| {
        for wide in [wide, wide, wide + 5.] {
            down = (down + 13.) % 40.;
            handle.set_offset(point(px(0.), px(-down)));
            room.set(wide);
            change(&root, native);
        }
    });
    assert_eq!(drawn[0], 0);
    assert_eq!(drawn[1], 2 * EACH_TIME);
}

#[gpui_kit::test]
fn what_is_drawn_in_a_view_kept_around_it_hears_the_pointer_and_shows_a_change(
    cx: &mut TestAppContext,
) {
    let pressed = Rc::new(Cell::new([0; 2]));
    let count = |at: usize| {
        let told = pressed.clone();
        move |_: &gpui_kit::ClickEvent, _: &mut Window, _: &mut App| {
            let mut pressed = told.get();
            pressed[at] += 1;
            told.set(pressed);
        }
    };
    let (inner_told, outer_told) = (count(0), count(1));
    let color = Rc::new(Cell::new(blue()));
    let shown = color.clone();
    let inner = piece(cx, move |_, _| {
        let row = div().id("inner").bg(shown.get()).shadow_sm().child("words");
        let row = row.group_hover("outer", |row| row.bg(red()));
        row.on_click(inner_told.clone())
    });
    let held = inner.clone();
    let outer = piece(cx, move |_, _| {
        let row = div().id("outer").group("outer").pb(px(20.));
        let row = row.on_click(outer_told.clone());
        row.child(held.clone().retained())
    });
    let (root, room) = in_a_room(&outer, cx);
    let mut native = open(&root, cx);
    let away = point(px(399.), px(399.));
    for (wide, is_there) in [(350., true), (300., false), (340., true), (345., true)] {
        native.simulate_mouse_move(away, None, Default::default());
        color.set(if is_there { green() } else { blue() });
        change(&inner, &mut native);
        let before = renders([&outer], &native);
        room.set(wide);
        change(&root, &mut native);
        assert_eq!(renders([&outer], &native), before, "{wide}");
        let painted = tops_and_opacities_painted_in(color.get(), &mut native);
        assert_eq!(painted.len(), 1, "{wide}");

        let on_inner = point(px(330.), px(5.));
        native.simulate_mouse_move(on_inner, None, Default::default());
        let hovered = tops_and_opacities_painted_in(red(), &mut native);
        assert_eq!(hovered.len(), usize::from(is_there), "{wide}");
        native.simulate_click(on_inner, Default::default());
        assert_eq!(pressed.take(), [usize::from(is_there); 2], "{wide}");
        is_drawn_as_a_whole_window_is(&mut native);
    }
}

#[gpui_kit::test]
fn what_changes_in_a_view_kept_around_it_is_drawn_alone(cx: &mut TestAppContext) {
    let along = Rc::new(Cell::new(0));
    let shown = along.clone();
    let inner = piece(cx, move |_, _| {
        let mark = boxed(4., 4.).bg(red()).ml(px(shown.get() as f32));
        div().h(px(20.)).shadow_sm().child("words").child(mark)
    });
    let outer = holding(&inner, cx, |inner| {
        let column = column().p(px(4.)).bg(green()).child("over it");
        column.child(inner).child("under it")
    });
    let around = holding(&outer, cx, |outer| div().child(outer));
    let (root, room) = in_a_room(&around, cx);
    let mut native = open(&root, cx);
    for wide in WIDTHS {
        room.set(wide);
        change(&root, &mut native);
        let views = [&root, &around, &outer, &inner];
        let before = renders(views, &native);
        for _ in 0..2 {
            along.set(along.get() + 1);
            change(&inner, &mut native);
        }
        let [root, around, outer, inner] = before;
        assert_eq!(renders(views, &native), [root, around, outer, inner + 2]);
        is_drawn_as_a_whole_window_is(&mut native);
    }
}

/// A line that comes to a view with room for it changes nothing around the view, which has another root
/// from then on.
#[gpui_kit::test]
fn a_view_that_a_line_came_to_goes_where_the_one_kept_around_it_has_it(cx: &mut TestAppContext) {
    let lines = Rc::new(Cell::new(1));
    let shown = lines.clone();
    let inner = piece(cx, move |_, _| {
        let lines = (0..shown.get()).map(|_| div().child("words"));
        column().h(px(80.)).bg(blue()).shadow_sm().children(lines)
    });
    let outer = holding(&inner, cx, |inner| {
        column().p(px(12.)).bg(green()).child(inner)
    });
    let around = holding(&outer, cx, |outer| {
        column()
            .pt(px(30.))
            .pl(px(16.))
            .child("over it")
            .child(outer)
    });
    let (root, room) = in_a_room(&around, cx);
    let mut native = open(&root, cx);
    for wide in WIDTHS {
        let before = renders([&around, &outer, &inner], &native);
        lines.set(3 - lines.get());
        change(&inner, &mut native);
        room.set(wide);
        change(&root, &mut native);
        let after = renders([&around, &outer, &inner], &native);
        is_drawn_as_a_whole_window_is(&mut native);
        let [around_drawn, outer_drawn, inner_drawn] = before;
        assert_eq!(
            after,
            [around_drawn, outer_drawn, inner_drawn + 2],
            "{wide}"
        );
    }
}
