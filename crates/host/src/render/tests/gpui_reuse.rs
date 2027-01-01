//! Which cached views gpui draws again, and that what it takes from the last frame is what a fresh
//! drawing would have been: `vendor/gpui`'s own rules, which the owners of a view's tree stand on.
use crate::perf::draws::told::{drawn, listen};
use gpui_kit::base::input::{Textarea, TextareaState};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, AnyView, App, AvailableSpace, Bounds, BoxShadow, Context, DragMoveEvent,
    DrawnBounds, Edges, Entity, FocusHandle, GaveUp, HitboxBehavior, Hsla, ListAlignment,
    ListState, MouseButton, MouseDownEvent, Pixels, Point, Role, ScrollHandle, SharedString,
    Stateful, StyledText, TestAppContext, TextLayout, TextRun, TransformationMatrix,
    VisualTestContext, Whole, Window, WindowInsets, black, blue, canvas, deferred, div, fill,
    green, point, px, red, size,
};
use std::cell::{Cell, OnceCell, RefCell};
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::time::Duration;

mod around;
mod fit;
mod through;

type Draw = Rc<dyn Fn(&mut Window, &mut App) -> AnyElement>;

/// A view that draws what it is told to and counts how often.
pub(super) struct Piece {
    renders: usize,
    draw: Draw,
}

impl Render for Piece {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.renders += 1;
        (self.draw.clone())(window, cx)
    }
}

pub(super) fn piece<E: IntoElement>(
    cx: &mut TestAppContext,
    draw: impl Fn(&mut Window, &mut App) -> E + 'static,
) -> Entity<Piece> {
    let draw: Draw = Rc::new(move |window, cx| draw(window, cx).into_any_element());
    cx.update(|cx| cx.new(|_| Piece { renders: 0, draw }))
}

pub(super) fn open(root: &Entity<Piece>, cx: &mut TestAppContext) -> VisualTestContext {
    let root = root.clone();
    let window = cx.open_window(size(px(400.), px(400.)), move |_, _| Piece {
        renders: 0,
        draw: Rc::new(move |_, _| div().size_full().child(root.clone()).into_any_element()),
    });
    let native = VisualTestContext::from_window(window.into(), cx);
    native.run_until_parked();
    native
}

fn change(piece: &Entity<Piece>, native: &mut VisualTestContext) {
    piece.update(native, |_, cx| cx.notify());
    native.run_until_parked();
}

fn renders<const N: usize>(pieces: [&Entity<Piece>; N], native: &VisualTestContext) -> [usize; N] {
    pieces.map(|piece| piece.read_with(native, |piece, _| piece.renders))
}

fn tops_and_opacities_painted_in(color: Hsla, native: &mut VisualTestContext) -> Vec<(f32, f32)> {
    native.update(|window, _| {
        let scale = window.scale_factor();
        let quads = window.painted_quads().into_iter();
        let mut tops: Vec<(f32, f32)> = quads
            .filter_map(|quad| {
                let solid = quad.background.as_solid()?;
                let same = Hsla {
                    a: color.a,
                    ..solid
                } == color;
                same.then_some((quad.bounds.origin.y.0 / scale, solid.a))
            })
            .collect();
        tops.sort_by(|one, other| one.0.total_cmp(&other.0));
        tops
    })
}

pub(super) fn sized(width: f32, height: f32) -> gpui_kit::StyleRefinement {
    div().w(px(width)).h(px(height)).style().clone()
}

pub(super) fn boxed(width: f32, height: f32) -> gpui_kit::Div {
    div().w(px(width)).h(px(height)).flex_shrink_0()
}

pub(super) fn column() -> gpui_kit::Div {
    div().flex().flex_col()
}

fn stacked<const N: usize>(
    rows: &[Entity<Piece>; N],
    cx: &mut TestAppContext,
) -> VisualTestContext {
    let held = rows.clone();
    let root = piece(cx, move |_, _| {
        column().children(held.iter().map(|row| row.clone().retained()))
    });
    open(&root, cx)
}

fn handles<const N: usize>(cx: &mut TestAppContext) -> [FocusHandle; N] {
    std::array::from_fn(|_| cx.update(|cx| cx.focus_handle()))
}

/// A square that is red while the keys are in it.
fn keyed(handle: &FocusHandle, cx: &mut TestAppContext) -> Entity<Piece> {
    let handle = handle.clone();
    piece(cx, move |window, _| {
        let color = if handle.is_focused(window) {
            red()
        } else {
            blue()
        };
        boxed(10., 10.).bg(color).track_focus(&handle)
    })
}

fn give_the_keys_to(handle: &FocusHandle, native: &mut VisualTestContext) {
    native.update(|window, cx| window.focus(handle, cx));
    native.run_until_parked();
}

#[gpui_kit::test]
fn a_cached_view_that_draws_keeps_the_unchanged_ones_in_it(cx: &mut TestAppContext) {
    let inner = piece(cx, |_, _| boxed(10., 10.).bg(red()));
    let held = inner.clone();
    let outer = piece(cx, move |_, _| {
        div().child(AnyView::from(held.clone()).cached(sized(10., 10.)))
    });
    let held = outer.clone();
    let root = piece(cx, move |_, _| {
        div().child(AnyView::from(held.clone()).cached(sized(50., 50.)))
    });
    let mut native = open(&root, cx);
    for _ in 0..3 {
        change(&outer, &mut native);
    }
    assert_eq!(renders([&root, &outer, &inner], &native), [1, 4, 1]);
    assert_eq!(
        tops_and_opacities_painted_in(red(), &mut native),
        [(0., 1.)]
    );
    change(&inner, &mut native);
    assert_eq!(renders([&root, &outer, &inner], &native), [1, 4, 2]);
}

#[gpui_kit::test]
fn a_view_taken_with_the_one_around_it_is_found_where_it_went(cx: &mut TestAppContext) {
    let row = piece(cx, |_, _| boxed(10., 10.).bg(red()));
    let dot = piece(cx, |_, _| boxed(5., 5.).bg(blue()));
    let (held_row, held_dot) = (row.clone(), dot.clone());
    let holder = piece(cx, move |_, _| {
        column()
            .child(held_row.clone().retained())
            .child(held_dot.clone())
    });
    let before = Rc::new(Cell::new(1));
    let (held, drawn) = (holder.clone(), before.clone());
    let root = piece(cx, move |_, _| {
        let first = (0..drawn.get()).map(|_| boxed(100., 1.).absolute().bg(green()));
        div()
            .size_full()
            .children(first)
            .child(AnyView::from(held.clone()).cached(sized(200., 200.)))
    });
    let mut native = open(&root, cx);
    for (count, counted) in [(4, [2, 1, 1]), (2, [3, 1, 1])] {
        before.set(count);
        change(&root, &mut native);
        assert_eq!(renders([&root, &holder, &row], &native), counted);
    }
    change(&dot, &mut native);
    assert_eq!(renders([&root, &holder, &row], &native), [3, 2, 1]);
    assert_eq!(
        tops_and_opacities_painted_in(red(), &mut native),
        [(0., 1.)]
    );
    assert_eq!(
        tops_and_opacities_painted_in(blue(), &mut native),
        [(10., 1.)]
    );
    assert_eq!(tops_and_opacities_painted_in(green(), &mut native).len(), 2);
}

#[gpui_kit::test]
fn a_view_in_a_deferred_element_is_kept_as_the_one_beside_it_draws(cx: &mut TestAppContext) {
    let near = piece(cx, |_, _| boxed(10., 10.).bg(red()));
    let far = piece(cx, |_, _| boxed(10., 10.).bg(blue()));
    let held = [near.clone(), far.clone()];
    let menus = Rc::new(Cell::new(0));
    let open_menus = menus.clone();
    let desk = piece(cx, move |_, _| {
        let menus = (0..open_menus.get()).map(|_| deferred(boxed(5., 5.).absolute()));
        let panes = held.iter().enumerate().map(|(at, pane)| {
            let place = div().absolute().top(px(10. * at as f32));
            deferred(place.child(pane.clone().retained()))
        });
        div().size_full().children(menus).children(panes)
    });
    let before = Rc::new(Cell::new(1));
    let (held, drawn) = (desk.clone(), before.clone());
    let root = piece(cx, move |_, _| {
        let first = (0..drawn.get()).map(|_| boxed(100., 1.).absolute().bg(green()));
        div()
            .size_full()
            .children(first)
            .child(AnyView::from(held.clone()).cached(sized(200., 200.)))
    });
    let mut native = open(&root, cx);
    let drawn = |changed: &Entity<Piece>, native: &mut VisualTestContext| {
        change(changed, native);
        let near_and_far = [red(), blue()].map(|of| tops_and_opacities_painted_in(of, native));
        assert_eq!(near_and_far, [[(0., 1.)], [(10., 1.)]]);
        renders([&root, &desk, &near, &far], native)
    };
    assert_eq!(drawn(&near, &mut native), [1, 1, 2, 1]);
    menus.set(2);
    assert_eq!(drawn(&desk, &mut native), [2, 2, 2, 1]);
    before.set(4);
    assert_eq!(drawn(&root, &mut native), [3, 2, 2, 1]);
    assert_eq!(drawn(&far, &mut native), [3, 2, 2, 2]);
    menus.set(0);
    assert_eq!(drawn(&desk, &mut native), [4, 3, 2, 2]);
}

#[gpui_kit::test]
fn a_change_reaches_a_deferred_element_that_was_taken_whole(cx: &mut TestAppContext) {
    let field = piece(cx, |_, _| boxed(10., 10.).bg(red()));
    let held = field.clone();
    let opener = piece(cx, move |_, _| {
        div().child(deferred(div().absolute().child(held.clone())))
    });
    let held = opener.clone();
    let root = piece(cx, move |_, _| {
        div().child(AnyView::from(held.clone()).cached(sized(50., 50.)))
    });
    let mut native = open(&root, cx);
    for _ in 0..2 {
        change(&root, &mut native);
    }
    assert_eq!(renders([&root, &opener, &field], &native), [3, 1, 1]);
    change(&field, &mut native);
    assert_eq!(renders([&root, &opener, &field], &native), [4, 2, 2]);
}

#[gpui_kit::test]
fn a_retained_view_has_the_size_of_its_contents_and_draws_when_it_changes(cx: &mut TestAppContext) {
    let lines: [Rc<Cell<usize>>; 3] = Default::default();
    let rows = [0, 1, 2].map(|at| {
        let lines = lines[at].clone();
        piece(cx, move |_, _| {
            column()
                .child(boxed(5., 20.).bg(red()))
                .children((0..lines.get()).map(|_| boxed(5., 10.)))
        })
    });
    let held = rows.clone();
    let root = piece(cx, move |_, _| {
        column().children(held.iter().map(|row| row.clone().retained()))
    });
    let mut native = open(&root, cx);
    let counts =
        |native: &VisualTestContext| renders([&root, &rows[0], &rows[1], &rows[2]], native);
    assert_eq!(
        tops_and_opacities_painted_in(red(), &mut native),
        [(0., 1.), (20., 1.), (40., 1.)]
    );
    change(&root, &mut native);
    assert_eq!(counts(&native), [2, 1, 1, 1]);
    lines[2].set(2);
    change(&rows[2], &mut native);
    assert_eq!(
        counts(&native),
        [3, 1, 1, 2],
        "what outgrew its place is drawn once, with what is around it"
    );
    lines[0].set(1);
    change(&rows[0], &mut native);
    assert_eq!(
        counts(&native),
        [4, 2, 1, 2],
        "what lies under it is taken along"
    );
    assert_eq!(
        tops_and_opacities_painted_in(red(), &mut native),
        [(0., 1.), (30., 1.), (50., 1.)]
    );
}

#[gpui_kit::test]
fn a_retained_view_only_moved_keeps_the_size_the_view_around_gave_it(cx: &mut TestAppContext) {
    let (above, width) = (Rc::new(Cell::new(0.)), Rc::new(Cell::new(0.)));
    let seen = width.clone();
    let row = piece(cx, move |_, _| {
        let seen = seen.clone();
        let measure = canvas(
            move |bounds, _, _| seen.set(f32::from(bounds.size.width)),
            |_, _, _, _| {},
        );
        div()
            .h(px(10.))
            .child(measure.absolute().inset_0())
            .child("a word")
    });
    let (held, height) = (row.clone(), above.clone());
    let root = piece(cx, move |_, _| {
        column()
            .size_full()
            .child(boxed(5., height.get()))
            .child(held.clone().retained())
    });
    let mut native = open(&root, cx);
    for top in [20., 40.] {
        assert_eq!(width.replace(0.), 400.);
        above.set(top);
        change(&root, &mut native);
    }
    assert_eq!(width.get(), 400.);
    assert_eq!(renders([&root, &row], &native), [3, 3]);
}

/// What lies in a view that is drawn again wherever that comes to lie.
fn stays() -> impl IntoElement {
    canvas(|_, _, _| {}, |_, _, _, _| {}).absolute().size_0()
}

fn moved_as_it_comes_out_otherwise(
    was: &[&'static str],
    now: &[&'static str],
    cx: &mut TestAppContext,
) {
    let above = Rc::new(Cell::new(10.));
    let shown = Rc::new(RefCell::new(was.to_vec()));
    let words = shown.clone();
    let row = piece(cx, move |_, _| {
        let lines = words.borrow();
        let lines = lines.iter().map(|words| {
            div()
                .flex()
                .flex_wrap()
                .child(div().bg(red()).child(*words))
        });
        column().children(lines).child(stays())
    });
    let (held, height) = (row.clone(), above.clone());
    let root = piece(cx, move |_, _| {
        column()
            .size_full()
            .child(boxed(5., height.get()))
            .child(held.clone().retained())
    });
    let mut native = open(&root, cx);
    above.set(20.);
    *shown.borrow_mut() = now.to_vec();
    change(&root, &mut native);
    let moved = tops_and_opacities_painted_in(red(), &mut native);
    native.update(|window, _| window.refresh());
    native.run_until_parked();
    assert_eq!(moved, tops_and_opacities_painted_in(red(), &mut native));
    assert_eq!(moved.len(), now.len());
}

#[gpui_kit::test]
fn a_view_that_moves_as_one_of_its_texts_changes_its_size_measures_the_others_too(
    cx: &mut TestAppContext,
) {
    moved_as_it_comes_out_otherwise(&["a word", "the rest"], &["another word", "the rest"], cx);
}

#[gpui_kit::test]
fn a_view_that_moves_as_it_gains_or_loses_a_text_measures_the_ones_it_has(cx: &mut TestAppContext) {
    moved_as_it_comes_out_otherwise(&["a word", "the rest"], &["a word", "the rest", "more"], cx);
    moved_as_it_comes_out_otherwise(&["a word", "the rest"], &["a word"], cx);
}

fn moved_as_a_line_comes(
    tall: Option<f32>,
    cx: &mut TestAppContext,
) -> ([Entity<Piece>; 2], VisualTestContext) {
    let top = Rc::new(Cell::new(10.));
    let shown = Rc::new(Cell::new("a word"));
    let words = shown.clone();
    let row = piece(cx, move |_, _| div().child(words.get()).child(stays()));
    let page = piece(cx, move |_, _| {
        column()
            .when_some(tall, |page, tall| page.h(px(tall)))
            .child(row.clone().retained())
            .child(boxed(10., 10.).bg(blue()))
    });
    let (held, height) = (page.clone(), top.clone());
    let root = piece(cx, move |_, _| {
        column()
            .size_full()
            .child(boxed(5., height.get()))
            .child(held.clone().retained())
    });
    let mut native = open(&root, cx);
    top.set(20.);
    shown.set("a word\nand another");
    change(&root, &mut native);
    ([root, page], native)
}

fn is_where_a_whole_drawing_has_it(native: &mut VisualTestContext) {
    let below = tops_and_opacities_painted_in(blue(), native);
    native.update(|window, _| window.refresh());
    native.run_until_parked();
    assert_eq!(below, tops_and_opacities_painted_in(blue(), native));
}

#[gpui_kit::test]
fn a_view_that_moves_as_it_grows_moves_what_is_under_it(cx: &mut TestAppContext) {
    let (_, mut native) = moved_as_a_line_comes(None, cx);
    is_where_a_whole_drawing_has_it(&mut native);
}

#[gpui_kit::test]
fn a_view_that_moves_as_it_grows_is_laid_out_anew_in_the_one_that_has_room(
    cx: &mut TestAppContext,
) {
    let ([root, page], mut native) = moved_as_a_line_comes(Some(200.), cx);
    assert_eq!(
        renders([&root, &page], &native),
        [2, 2],
        "the page is taken as it moves and drawn as what is in it grew"
    );
    is_where_a_whole_drawing_has_it(&mut native);
}

#[gpui_kit::test]
fn a_view_that_moves_as_it_grows_in_the_one_drawn_alone_moves_what_is_under_it(
    cx: &mut TestAppContext,
) {
    let top = Rc::new(Cell::new(10.));
    let shown = Rc::new(Cell::new("a word"));
    let (height, words) = (top.clone(), shown.clone());
    let row = piece(cx, move |_, _| div().child(words.get()).child(stays()));
    let page = piece(cx, move |_, _| {
        column()
            .h(px(200.))
            .child(boxed(5., height.get()))
            .child(row.clone().retained())
            .child(boxed(10., 10.).bg(blue()))
    });
    let held = page.clone();
    let root = piece(cx, move |_, _| div().child(held.clone().retained()));
    let mut native = open(&root, cx);
    top.set(20.);
    shown.set("a word\nand another");
    change(&page, &mut native);
    assert_eq!(renders([&root], &native), [1]);
    is_where_a_whole_drawing_has_it(&mut native);
}

#[gpui_kit::test]
fn what_grows_is_drawn_once_with_the_views_it_moved(cx: &mut TestAppContext) {
    let rows: [Entity<Piece>; 4] =
        std::array::from_fn(|_| piece(cx, |_, _| boxed(10., 10.).bg(red())));
    let shown = Rc::new(Cell::new(1));
    let (held, count) = (rows.clone(), shown.clone());
    let section = piece(cx, move |_, _| {
        let rows = held[..count.get()].iter();
        column().children(rows.map(|row| row.clone().retained()))
    });
    let above = piece(cx, |_, _| boxed(10., 10.));
    let held = [above.clone(), section.clone()];
    let page = piece(cx, move |_, _| {
        column().children(held.iter().map(|part| part.clone().retained()))
    });
    let held = page.clone();
    let pane = piece(cx, move |_, _| column().child(held.clone().retained()));
    let held = pane.clone();
    let root = piece(cx, move |_, _| {
        div().child(AnyView::from(held.clone()).cached(sized(200., 200.)))
    });
    let views = [&root, &pane, &page, &section, &above];
    let mut native = open(&root, cx);
    for (count, drawn_before) in [(2, None), (3, Some(&above)), (4, Some(&root))] {
        if let Some(view) = drawn_before {
            change(view, &mut native);
        }
        let before = renders(views, &native);
        shown.set(count);
        change(&section, &mut native);
        let after = renders(views, &native);
        let drawn: [usize; 5] = std::array::from_fn(|view| after[view] - before[view]);
        assert_eq!(drawn, [0, 1, 1, 1, 0], "as it came to hold {count} rows");
        let tops = (1..=count).map(|row| (row as f32 * 10., 1.));
        assert_eq!(
            tops_and_opacities_painted_in(red(), &mut native),
            tops.collect::<Vec<_>>()
        );
    }
    assert_eq!(renders(rows.each_ref(), &native), [1; 4]);
}

/// A view that draws `held` in as many boxes as it is told, each `room` larger at its top than what
/// is in it.
fn in_boxes(
    boxes: &Rc<Cell<usize>>,
    room: f32,
    held: impl Fn() -> AnyElement + 'static,
    cx: &mut TestAppContext,
) -> Entity<Piece> {
    let boxes = boxes.clone();
    piece(cx, move |_, _| {
        (0..boxes.get()).fold(held(), |held, _| {
            div().pt(px(room)).child(held).into_any_element()
        })
    })
}

pub(super) fn change_at_once(pieces: &[&Entity<Piece>], native: &mut VisualTestContext) {
    native.update(|_, cx| {
        for piece in pieces {
            piece.update(cx, |_, cx| cx.notify());
        }
    });
    native.run_until_parked();
}

fn red_square() -> AnyElement {
    boxed(10., 10.).bg(red()).into_any_element()
}

/// The view between one 20 tall and a blue one, in a page the window gives a size.
fn in_a_page(view: &Entity<Piece>, cx: &mut TestAppContext) -> VisualTestContext {
    let held = view.clone();
    let page = piece(cx, move |_, _| {
        column()
            .child(boxed(5., 20.))
            .child(held.clone().retained())
            .child(boxed(10., 10.).bg(blue()))
    });
    let root = piece(cx, move |_, _| {
        div().child(AnyView::from(page.clone()).cached(sized(200., 200.)))
    });
    open(&root, cx)
}

fn stands_in_the_page(room: f32, native: &mut VisualTestContext, said: &str) {
    let tops = [red(), blue()].map(|color| tops_and_opacities_painted_in(color, native));
    let expected = [vec![(20. + room, 1.)], vec![(30. + room, 1.)]];
    assert_eq!(tops, expected, "{said}");
}

#[gpui_kit::test]
fn a_view_that_comes_to_lie_in_more_boxes_or_fewer_stays_in_its_place(cx: &mut TestAppContext) {
    for room in [0., 5.] {
        let boxes = Rc::<Cell<usize>>::default();
        let row = in_boxes(&boxes, room, red_square, cx);
        let mut native = in_a_page(&row, cx);
        for count in (0..16).flat_map(|nth| [nth / 4, nth % 4]) {
            boxes.set(count);
            change(&row, &mut native);
            stands_in_the_page(count as f32 * room, &mut native, &format!("in {count}"));
        }
        let unlike = native.update(|window, cx| window.unlike_drawn_whole(cx));
        assert_eq!(unlike, Vec::<String>::new());
    }
}

/// Has a view and the one it holds each lie in every number of boxes after every other, both told of
/// it at once where both change.
fn each_after_each_other(least_around: usize, room: f32, cx: &mut TestAppContext) {
    let boxes: [Rc<Cell<usize>>; 2] = Default::default();
    boxes[0].set(least_around);
    let inner = in_boxes(&boxes[1], room, red_square, cx);
    let held = inner.clone();
    let outer = in_boxes(
        &boxes[0],
        room,
        move || held.clone().retained().into_any_element(),
        cx,
    );
    let mut native = in_a_page(&outer, cx);
    let counts = (0..9).map(|nth| [least_around + nth / 3, nth % 3]);
    let counts = counts.collect::<Vec<_>>();
    let mut stood = counts[0];
    for one in &counts {
        for other in &counts {
            for now in [*one, *other] {
                let was = std::mem::replace(&mut stood, now);
                native.update(|_, cx| {
                    for (at, view) in [&outer, &inner].into_iter().enumerate() {
                        boxes[at].set(now[at]);
                        if was[at] != now[at] {
                            view.update(cx, |_, cx| cx.notify());
                        }
                    }
                });
                native.run_until_parked();
                let above = (now[0] + now[1]) as f32 * room;
                stands_in_the_page(above, &mut native, &format!("{was:?} then {now:?}"));
            }
        }
    }
    let unlike = native.update(|window, cx| window.unlike_drawn_whole(cx));
    assert_eq!(unlike, Vec::<String>::new());
}

#[gpui_kit::test]
fn a_view_and_the_one_in_it_stay_in_their_places_as_either_takes_more_boxes_or_fewer(
    cx: &mut TestAppContext,
) {
    for room in [0., 5.] {
        each_after_each_other(1, room, cx);
    }
}

#[gpui_kit::test]
fn a_view_that_draws_no_more_than_the_one_in_it_stays_in_its_place(cx: &mut TestAppContext) {
    for room in [0., 5.] {
        each_after_each_other(0, room, cx);
    }
}

#[gpui_kit::test]
fn a_view_laid_out_in_a_size_it_was_given_stays_there_in_more_boxes_or_fewer(
    cx: &mut TestAppContext,
) {
    let boxes = Rc::<Cell<usize>>::default();
    let row = in_boxes(&boxes, 5., red_square, cx);
    let held = row.clone();
    let holder = piece(cx, move |_, _| held.clone().retained());
    let root = piece(cx, move |_, _| {
        column()
            .child(boxed(5., 20.))
            .child(AnyView::from(holder.clone()).cached(sized(100., 100.)))
    });
    let mut native = open(&root, cx);
    for count in [1, 0, 2, 1, 3, 0, 1] {
        boxes.set(count);
        change(&row, &mut native);
        let tops = tops_and_opacities_painted_in(red(), &mut native);
        assert_eq!(tops, [(20. + count as f32 * 5., 1.)], "in {count}");
    }
}

/// A red square at the bottom of what is as tall as it is let be, in `count` boxes more than one.
fn at_the_bottom(count: usize) -> AnyElement {
    (0..=count).fold(red_square(), |held, _| {
        column().justify_end().child(held).into_any_element()
    })
}

fn all_of_a_window(view: &Entity<Piece>, cx: &mut TestAppContext) -> VisualTestContext {
    let view = view.clone();
    let window = cx.open_window(size(px(400.), px(400.)), move |_, _| Piece {
        renders: 0,
        draw: Rc::new(move |_, _| view.clone().retained().into_any_element()),
    });
    let native = VisualTestContext::from_window(window.into(), cx);
    native.run_until_parked();
    native
}

#[gpui_kit::test]
fn a_view_that_is_all_a_window_draws_fills_it_in_more_boxes_or_fewer(cx: &mut TestAppContext) {
    let boxes = Rc::<Cell<usize>>::default();
    let count = boxes.clone();
    let page = piece(cx, move |_, _| at_the_bottom(count.get()));
    let mut native = all_of_a_window(&page, cx);
    for count in [0, 1, 0, 2, 0] {
        boxes.set(count);
        change(&page, &mut native);
        let tops = tops_and_opacities_painted_in(red(), &mut native);
        assert_eq!(tops, [(390., 1.)], "in {count} more");
    }
}

#[gpui_kit::test]
fn a_view_that_is_all_a_window_draws_fills_it_as_it_boxes_the_one_it_draws(
    cx: &mut TestAppContext,
) {
    let counts: [Rc<Cell<usize>>; 2] = Default::default();
    let count = counts[1].clone();
    let inner = piece(cx, move |_, _| at_the_bottom(count.get()));
    let held = inner.clone();
    let draws = move || held.clone().retained().into_any_element();
    let outer = in_boxes(&counts[0], 5., draws, cx);
    let mut native = all_of_a_window(&outer, cx);
    for now in (0..16).flat_map(|nth| [nth / 4, nth % 4]) {
        let [around, within] = [now / 2, now % 2];
        counts[0].set(around);
        counts[1].set(within);
        change_at_once(&[&outer, &inner], &mut native);
        let top = match around {
            0 => 390.,
            _ => 5.,
        };
        let tops = tops_and_opacities_painted_in(red(), &mut native);
        assert_eq!(tops, [(top, 1.)], "in {around} around {within} more");
        let unlike = native.update(|window, cx| window.unlike_drawn_whole(cx));
        assert_eq!(unlike, Vec::<String>::new());
    }
}

#[gpui_kit::test]
fn a_view_that_draws_more_than_the_one_it_drew_stays_in_its_place(cx: &mut TestAppContext) {
    let boxes = Rc::<Cell<usize>>::default();
    let inner = in_boxes(&boxes, 5., red_square, cx);
    let beside = piece(cx, |_, _| boxed(5., 0.));
    let drawn_so = Rc::<Cell<usize>>::default();
    let (held, so) = (inner.clone(), drawn_so.clone());
    let outer = piece(cx, move |_, _| {
        let inner = held.clone().retained();
        match so.get() {
            0 => inner.into_any_element(),
            1 => div().text_size(px(20.)).child(inner).into_any_element(),
            _ => div()
                .child(inner)
                .child(beside.clone().retained())
                .into_any_element(),
        }
    });
    let mut native = in_a_page(&outer, cx);
    let (both, one) = ([&outer, &inner], [&inner]);
    for more in [1, 2, 1, 2] {
        let steps: [(usize, usize, &[&Entity<Piece>]); 6] = [
            (2, 0, &both),
            (2, 0, &one),
            (2, more, &[&outer]),
            (2, 0, &both),
            (2, 0, &one),
            (0, more, &both),
        ];
        for (count, so, changed) in steps {
            boxes.set(count);
            drawn_so.set(so);
            change_at_once(changed, &mut native);
            let said = format!("in {count}, drawn {so}");
            stands_in_the_page(count as f32 * 5., &mut native, &said);
        }
    }
    let unlike = native.update(|window, cx| window.unlike_drawn_whole(cx));
    assert_eq!(unlike, Vec::<String>::new());
}

#[gpui_kit::test]
fn a_view_told_of_a_change_after_it_outgrew_its_place_shows_it_then(cx: &mut TestAppContext) {
    let (tall, tells) = (Rc::new(Cell::new(10.)), Rc::new(Cell::new(false)));
    let height = tall.clone();
    let row = piece(cx, move |_, _| boxed(10., height.get()));
    let (held, height, tell) = (row.clone(), tall.clone(), tells.clone());
    let page = piece(cx, move |_, cx| {
        if tell.take() {
            height.set(30.);
            held.update(cx, |_, cx| cx.notify());
        }
        column().child(held.clone().retained())
    });
    let held = page.clone();
    let root = piece(cx, move |_, _| {
        div().child(AnyView::from(held.clone()).cached(sized(50., 50.)))
    });
    let mut native = open(&root, cx);
    tall.set(20.);
    tells.set(true);
    change(&row, &mut native);
    assert_eq!(renders([&root, &page, &row], &native), [1, 2, 3]);
}

/// The new words fit in the old ones' width when they are cut short, so only what the box asks for
/// where it is given no width says that it is another.
#[gpui_kit::test]
fn words_that_are_cut_short_take_the_room_there_is_once_they_grow(cx: &mut TestAppContext) {
    for sizes_before in [0, 40] {
        let said = Rc::new(Cell::new("000000000"));
        let beside = Rc::new(Cell::new(0.));
        let (says, stands) = (said.clone(), beside.clone());
        let row = piece(cx, move |_, _| {
            let words = div().min_w_0().truncate().bg(red()).child(says.get());
            let row = div().w(px(300.)).flex().child(words);
            row.child(boxed(stands.get(), 10.)).child(div().flex_1())
        });
        let held = row.clone();
        let root = piece(cx, move |_, _| column().child(held.clone().retained()));
        let mut native = open(&root, cx);
        for size in 0..sizes_before {
            beside.set(200. + size as f32);
            change(&row, &mut native);
        }
        beside.set(0.);
        change(&row, &mut native);

        said.set("000000000000000000000000000000000000000000000000000000000000");
        change(&row, &mut native);
        let width = native.update(|window, _| {
            let mut quads = window.painted_quads().into_iter();
            let words = quads.find(|quad| quad.background.as_solid() == Some(red()));
            words.expect("they are drawn").bounds.size.width.0 / window.scale_factor()
        });
        assert_eq!(width, 300., "after {sizes_before} sizes");
        is_drawn_as_a_whole_window_is(&mut native);
    }
}

#[gpui_kit::test]
fn what_a_text_draws_among_its_words_is_as_wide_as_what_it_says_now(cx: &mut TestAppContext) {
    let name = Rc::new(Cell::new("Ada"));
    let above = Rc::new(Cell::new(10.));
    let says = name.clone();
    let row = piece(cx, move |_, _| {
        let named = div().bg(red()).child(says.get()).into_any_element();
        div().child(StyledText::new("Thanks @ada for this").with_elements([(7..11, named)]))
    });
    let (held, height) = (row.clone(), above.clone());
    let root = piece(cx, move |_, _| {
        column()
            .size_full()
            .child(boxed(5., height.get()))
            .child(held.clone().retained())
    });
    let mut native = open(&root, cx);
    for says in ["Ada Lovelace", "Al"] {
        name.set(says);
        let around = renders([&root], &native);
        change(&row, &mut native);
        assert_eq!(renders([&root], &native), around, "{says} is drawn alone");
        is_drawn_as_a_whole_window_is(&mut native);
    }
    for says in ["Grace Hopper", "Bo"] {
        name.set(says);
        above.set(above.get() + 5.);
        change_at_once(&[&root, &row], &mut native);
        is_drawn_as_a_whole_window_is(&mut native);
    }
}

#[gpui_kit::test]
fn a_window_that_changes_scale_lays_out_anew_what_its_views_had_kept(cx: &mut TestAppContext) {
    let row = piece(cx, |_, _| boxed(10., 10.).bg(red()));
    let held = row.clone();
    let root = piece(cx, move |_, _| {
        column()
            .child(boxed(10., 20.))
            .child(held.clone().retained())
    });
    let mut native = open(&root, cx);
    for scale in [1.5, 1., 2.] {
        native.update(|window, _| window.set_scale_factor(scale));
        native.run_until_parked();
        let drawn = renders([&row], &native);
        change(&root, &mut native);
        assert_eq!(renders([&row], &native), drawn);
        assert_eq!(
            tops_and_opacities_painted_in(red(), &mut native),
            [(20., 1.)]
        );
    }
}

#[gpui_kit::test]
fn a_view_retained_at_two_places_draws_at_both(cx: &mut TestAppContext) {
    let row = piece(cx, |_, _| boxed(10., 10.).bg(red()));
    let root = piece(cx, move |_, _| {
        column()
            .child(div().id("one").child(row.clone().retained()))
            .child(boxed(5., 30.))
            .child(div().id("other").child(row.clone().retained()))
    });
    let mut native = open(&root, cx);
    for _ in 0..2 {
        assert_eq!(
            tops_and_opacities_painted_in(red(), &mut native),
            [(0., 1.), (40., 1.)]
        );
        change(&root, &mut native);
    }
}

#[gpui_kit::test]
fn the_keys_moving_draw_the_view_they_left_and_the_one_they_reached(cx: &mut TestAppContext) {
    let handles: [_; 3] = handles(cx);
    let views = handles.clone().map(|handle| keyed(&handle, cx));
    let mut native = stacked(&views, cx);
    for (at, drawn) in [(0, [2, 1, 1]), (1, [3, 2, 1]), (2, [3, 3, 2])] {
        give_the_keys_to(&handles[at], &mut native);
        assert_eq!(
            tops_and_opacities_painted_in(red(), &mut native),
            [(10. * at as f32, 1.)]
        );
        assert_eq!(renders([&views[0], &views[1], &views[2]], &native), drawn);
    }
}

#[gpui_kit::test]
fn a_view_taken_with_the_one_around_it_draws_as_the_keys_reach_it(cx: &mut TestAppContext) {
    let [near, far] = handles(cx);
    let views = [keyed(&near, cx), keyed(&far, cx)];
    let [held_near, held_far] = views.clone();
    let holder = piece(cx, move |_, _| {
        let place = div().absolute().top(px(10.));
        column()
            .child(held_near.clone())
            .child(deferred(place.child(held_far.clone().retained())))
    });
    let held = holder.clone();
    let root = piece(cx, move |_, _| {
        div().child(AnyView::from(held.clone()).cached(sized(50., 50.)))
    });
    let mut native = open(&root, cx);
    for (handle, top, drawn) in [(&near, 0., [2, 2, 1]), (&far, 10., [3, 3, 2])] {
        for _ in 0..2 {
            change(&root, &mut native);
        }
        give_the_keys_to(handle, &mut native);
        assert_eq!(
            tops_and_opacities_painted_in(red(), &mut native),
            [(top, 1.)]
        );
        assert_eq!(renders([&holder, &views[0], &views[1]], &native), drawn);
    }
}

#[gpui_kit::test]
fn a_window_coming_to_the_front_draws_the_views_that_show_it(cx: &mut TestAppContext) {
    let shows = piece(cx, |window, _| {
        let color = if window.is_window_active() {
            red()
        } else {
            blue()
        };
        boxed(10., 10.).bg(color)
    });
    let plain = piece(cx, |_, _| boxed(10., 10.));
    let mut native = stacked(&[shows.clone(), plain.clone()], cx);
    native.update(|window, _| window.activate_window());
    native.run_until_parked();
    let [showed, _] = renders([&shows, &plain], &native);
    native.deactivate_window();
    assert_eq!(tops_and_opacities_painted_in(red(), &mut native), []);
    assert_eq!(renders([&shows, &plain], &native), [showed + 1, 1]);
    native.update(|window, _| window.activate_window());
    native.run_until_parked();
    assert_eq!(
        tops_and_opacities_painted_in(red(), &mut native),
        [(0., 1.)]
    );
    assert_eq!(renders([&shows, &plain], &native), [showed + 2, 1]);
}

#[gpui_kit::test]
fn a_window_that_fills_the_screen_draws_the_views_that_show_it(cx: &mut TestAppContext) {
    let shows = piece(cx, |window, _| {
        let color = if window.is_fullscreen() {
            red()
        } else {
            blue()
        };
        boxed(10., 10.).bg(color)
    });
    let plain = piece(cx, |_, _| boxed(10., 10.));
    let mut native = stacked(&[shows.clone(), plain.clone()], cx);
    let [showed, _] = renders([&shows, &plain], &native);
    for (shown, drawn) in [(vec![(0., 1.)], 1), (vec![], 2)] {
        native.update(|window, _| window.toggle_fullscreen());
        native.run_until_parked();
        assert_eq!(tops_and_opacities_painted_in(red(), &mut native), shown);
        assert_eq!(renders([&shows, &plain], &native), [showed + drawn, 1]);
    }
}

#[gpui_kit::test]
fn what_covers_the_window_draws_the_views_that_go_by_it_and_told_again_none(
    cx: &mut TestAppContext,
) {
    let lit = |is_lit: bool| boxed(10., 10.).bg(if is_lit { red() } else { blue() });
    let by_the_keyboard = piece(
        cx,
        move |window, _| lit(window.insets().ime.bottom > px(0.)),
    );
    let by_what_is_in_sight = piece(cx, move |window, _| {
        lit(window.fully_visible_bounds().size != window.viewport_size())
    });
    let plain = piece(cx, |_, _| boxed(10., 10.));
    let rows = [by_the_keyboard, by_what_is_in_sight, plain];
    let mut native = stacked(&rows, cx);
    native.update(|_, cx| listen(cx));
    let drew = |native: &mut VisualTestContext, tell: &dyn Fn(&VisualTestContext)| {
        let before = renders(rows.each_ref(), native);
        tell(native);
        native.run_until_parked();
        let after = renders(rows.each_ref(), native);
        let rendered: [usize; 3] = std::array::from_fn(|row| after[row] - before[row]);
        (rendered, !drawn().is_empty())
    };
    let keyboard = |height: f32| {
        move |native: &VisualTestContext| {
            let ime = Edges {
                bottom: px(height),
                ..Default::default()
            };
            native.simulate_insets_change(WindowInsets {
                ime,
                ..Default::default()
            })
        }
    };
    assert_eq!(drew(&mut native, &keyboard(0.)), ([0, 0, 0], false));
    assert_eq!(drew(&mut native, &keyboard(300.)), ([1, 1, 0], true));
    assert_eq!(
        tops_and_opacities_painted_in(red(), &mut native),
        [(0., 1.), (10., 1.)]
    );
    assert_eq!(drew(&mut native, &keyboard(300.)), ([0, 0, 0], false));
    assert_eq!(drew(&mut native, &keyboard(0.)), ([1, 1, 0], true));
    assert_eq!(tops_and_opacities_painted_in(red(), &mut native), []);

    let window = native.update(|window, _| window.window_handle());
    let upper_part = |native: &VisualTestContext| {
        let in_sight = Bounds::new(Point::default(), size(px(400.), px(100.)));
        native.simulate_window_visual_viewport_change(window, in_sight);
    };
    assert_eq!(drew(&mut native, &upper_part), ([0, 1, 0], true));
    assert_eq!(
        tops_and_opacities_painted_in(red(), &mut native),
        [(10., 1.)]
    );
}

#[gpui_kit::test]
fn a_press_and_its_release_draw_the_view_they_land_in(cx: &mut TestAppContext) {
    let rows = [(); 2].map(|()| {
        piece(cx, |_, _| {
            boxed(10., 10.)
                .id("row")
                .bg(blue())
                .active(|style| style.bg(red()))
                .on_click(|_, _, _| {})
        })
    });
    let mut native = stacked(&rows, cx);
    let at = point(px(5.), px(15.));
    native.simulate_mouse_move(at, None, Default::default());
    native.simulate_mouse_down(at, MouseButton::Left, Default::default());
    assert_eq!(
        tops_and_opacities_painted_in(red(), &mut native),
        [(10., 1.)]
    );
    native.simulate_mouse_up(at, MouseButton::Left, Default::default());
    assert_eq!(tops_and_opacities_painted_in(red(), &mut native), []);
    assert_eq!(renders([&rows[0]], &native), [1]);
}

#[gpui_kit::test]
fn a_key_takes_the_hover_from_the_view_under_the_pointer_and_draws_no_other(
    cx: &mut TestAppContext,
) {
    let rows = [(); 2].map(|()| {
        piece(cx, |_, _| {
            boxed(10., 10.)
                .id("row")
                .bg(blue())
                .hover(|style| style.bg(red()))
        })
    });
    let mut native = stacked(&rows, cx);
    let over = |left: f32, native: &mut VisualTestContext| {
        native.simulate_mouse_move(point(px(left), px(15.)), None, Default::default());
        assert_eq!(tops_and_opacities_painted_in(red(), native), [(10., 1.)]);
    };
    over(4., &mut native);
    let beside = renders([&rows[0]], &native);
    for left in [5., 6.] {
        native.simulate_keystrokes("a");
        assert_eq!(tops_and_opacities_painted_in(red(), &mut native), []);
        over(left, &mut native);
    }
    assert_eq!(renders([&rows[0]], &native), beside);
}

#[gpui_kit::test]
fn a_view_drawn_under_the_pointer_gives_the_hover_up_as_the_pointer_leaves(
    cx: &mut TestAppContext,
) {
    for of_its_group in [false, true] {
        let rows = [(); 2].map(|()| {
            piece(cx, move |_, _| {
                let row = boxed(10., 10.);
                if of_its_group {
                    let part = boxed(10., 10.).group_hover("row", |style| style.bg(red()));
                    row.group("row").child(part)
                } else {
                    row.hover(|style| style.bg(red()))
                }
            })
        });
        let mut native = stacked(&rows, cx);
        assert_eq!(
            tops_and_opacities_painted_in(red(), &mut native),
            [(0., 1.)]
        );
        native.simulate_mouse_move(point(px(5.), px(15.)), None, Default::default());
        assert_eq!(
            tops_and_opacities_painted_in(red(), &mut native),
            [(10., 1.)]
        );
        let above = point(px(5.), px(5.));
        native.simulate_mouse_down(above, MouseButton::Left, Default::default());
        assert_eq!(
            tops_and_opacities_painted_in(red(), &mut native),
            [(0., 1.)]
        );
    }
}

#[gpui_kit::test]
fn a_tooltip_draws_the_view_it_is_of(cx: &mut TestAppContext) {
    let tip = piece(cx, |_, _| boxed(5., 5.).bg(red()));
    let rows = [(); 2].map(|()| {
        let tip = tip.clone();
        piece(cx, move |_, _| {
            let tip = tip.clone();
            boxed(10., 10.)
                .id("row")
                .tooltip(move |_, _| tip.clone().into())
        })
    });
    let mut native = stacked(&rows, cx);
    let at = point(px(5.), px(15.));
    native.simulate_mouse_move(at, None, Default::default());
    native.executor().advance_clock(Duration::from_secs(1));
    native.run_until_parked();
    assert_eq!(tops_and_opacities_painted_in(red(), &mut native).len(), 1);
    native.simulate_mouse_down(at, MouseButton::Left, Default::default());
    assert_eq!(tops_and_opacities_painted_in(red(), &mut native), []);
    assert_eq!(renders([&rows[0]], &native), [1]);
}

#[gpui_kit::test]
fn a_pressed_element_shows_no_tooltip_until_the_pointer_has_left_it(cx: &mut TestAppContext) {
    let tip = piece(cx, |_, _| boxed(5., 5.).bg(red()));
    let button = piece(cx, move |_, _| {
        let tip = tip.clone();
        (boxed(10., 10.).id("menu")).tooltip(move |_, _| tip.clone().into())
    });
    let mut native = stacked(&[button], cx);
    let rests_at = |x, native: &mut VisualTestContext| {
        native.simulate_mouse_move(point(px(x), px(5.)), None, Default::default());
        native.executor().advance_clock(Duration::from_secs(1));
        native.run_until_parked();
        tops_and_opacities_painted_in(red(), native).len()
    };
    native.simulate_mouse_move(point(px(5.), px(5.)), None, Default::default());
    native.simulate_click(point(px(5.), px(5.)), Default::default());
    native.executor().advance_clock(Duration::from_secs(1));
    native.run_until_parked();
    let shown = tops_and_opacities_painted_in(red(), &mut native);
    assert_eq!(shown, [], "the pointer came, pressed at once and stayed");
    assert_eq!(
        rests_at(6., &mut native),
        0,
        "a hand that trembles is no other visit"
    );
    assert_eq!(rests_at(50., &mut native), 0);
    assert_eq!(rests_at(5., &mut native), 1, "it came back");
}

#[gpui_kit::test]
fn a_text_style_or_an_opacity_set_around_a_view_reaches_it_in_the_same_frame(
    cx: &mut TestAppContext,
) {
    let row = piece(cx, |_, _| {
        div().child("a word").border_t_1().border_color(red())
    });
    let mark = piece(cx, |_, _| boxed(10., 10.).bg(red()));
    let style = Rc::new(Cell::new((10., 1.)));
    let (row, now) = (row.clone(), style.clone());
    let held = mark.clone();
    let root = piece(cx, move |_, _| {
        let (text_size, opacity) = now.get();
        column()
            .text_size(px(text_size))
            .line_height(px(text_size))
            .child(row.clone().retained())
            .child(div().opacity(opacity).child(held.clone().retained()))
    });
    let mut native = open(&root, cx);
    let shown = |native: &mut VisualTestContext| {
        tops_and_opacities_painted_in(red(), native).last().copied()
    };
    assert_eq!(shown(&mut native), Some((11., 1.)));
    style.set((30., 1.));
    change(&root, &mut native);
    assert_eq!(shown(&mut native), Some((31., 1.)));
    style.set((30., 0.5));
    change(&root, &mut native);
    assert_eq!(shown(&mut native), Some((31., 0.5)));
    assert_eq!(renders([&root, &mark], &native), [3, 3]);
}

#[gpui_kit::test]
fn a_change_reaches_the_screen_after_another_view_had_read_it_first(cx: &mut TestAppContext) {
    let color = Rc::new(Cell::new(red()));
    let shown = color.clone();
    let view = piece(cx, move |_, _| boxed(10., 10.).bg(shown.get()));
    let peeks = Rc::new(Cell::new(true));
    let (held, peek) = (view.clone(), peeks.clone());
    let root = piece(cx, move |_, cx| {
        if peek.get() {
            held.read(cx);
        }
        div().child(AnyView::from(held.clone()).cached(sized(10., 10.)))
    });
    let mut native = open(&root, cx);
    peeks.set(false);
    change(&root, &mut native);
    assert_eq!(renders([&root, &view], &native), [2, 1]);
    color.set(blue());
    change(&view, &mut native);
    assert_eq!(
        tops_and_opacities_painted_in(blue(), &mut native),
        [(0., 1.)]
    );
    assert_eq!(tops_and_opacities_painted_in(red(), &mut native), []);
}

/// What reads `model` where it stands: as it renders, as it paints, or in what it defers.
fn reads(model: &Entity<Piece>, at: usize, cx: &mut App) -> AnyElement {
    let held = model.clone();
    let paints = canvas(
        |_, _, _| (),
        move |_, _, _, cx| {
            held.read(cx);
        },
    );
    let paints = paints.size(px(10.));
    match at {
        0 => {
            model.read(cx);
            div().into_any_element()
        }
        1 => paints.into_any_element(),
        _ => deferred(paints).into_any_element(),
    }
}

#[gpui_kit::test]
fn a_change_draws_the_window_only_for_what_read_it_outside_every_kept_view(
    cx: &mut TestAppContext,
) {
    for at in 0..3 {
        let [kept, unkept] = [(); 2].map(|_| piece(cx, |_, _| div()));
        let read = kept.clone();
        let view = piece(cx, move |_, cx| div().child(reads(&read, at, cx)));
        let (held, read) = (view.clone(), unkept.clone());
        let root = piece(cx, move |_, cx| {
            div()
                .child(AnyView::from(held.clone()).cached(sized(10., 10.)))
                .child(reads(&read, at, cx))
        });
        let mut native = open(&root, cx);
        assert_eq!(renders([&root, &view], &native), [1, 1]);
        change(&kept, &mut native);
        assert_eq!(renders([&root, &view], &native), [1, 1], "{at}");
        change(&unkept, &mut native);
        assert_eq!(renders([&root, &view], &native), [2, 1], "{at}");
        change(&view, &mut native);
        let [root_drawn, view_drawn] = renders([&root, &view], &native);
        change(&kept, &mut native);
        assert_eq!(renders([&root], &native), [root_drawn], "{at}");
        change(&unkept, &mut native);
        let drawn = [root_drawn + 1, view_drawn];
        assert_eq!(renders([&root, &view], &native), drawn, "{at}");
    }
}

#[gpui_kit::test]
fn a_view_that_is_drawn_no_more_draws_nothing_as_it_changes(cx: &mut TestAppContext) {
    let gone = piece(cx, |_, _| boxed(10., 10.));
    let holds = Rc::new(Cell::new(true));
    let (held, is_held) = (gone.clone(), holds.clone());
    let list = piece(cx, move |_, _| {
        let row = is_held.get().then(|| held.clone().retained());
        column().size(px(50.)).children(row)
    });
    let held = list.clone();
    let root = piece(cx, move |_, _| {
        div().child(AnyView::from(held.clone()).cached(sized(50., 50.)))
    });
    let mut native = open(&root, cx);
    holds.set(false);
    change(&list, &mut native);
    assert_eq!(renders([&root, &list, &gone], &native), [1, 2, 1]);
    change(&gone, &mut native);
    assert_eq!(renders([&root, &list, &gone], &native), [1, 2, 1]);
}

#[gpui_kit::test]
fn a_view_at_two_places_changes_at_both_and_at_the_one_that_is_left(cx: &mut TestAppContext) {
    let [is_red, holds] = [false, true].map(|is| Rc::new(Cell::new(is)));
    let is_shown_red = is_red.clone();
    let row = piece(cx, move |_, _| {
        boxed(10., 10.).when(is_shown_red.get(), |row| row.bg(red()))
    });
    let mut place = |always: bool| {
        let (row, is_held) = (row.clone(), holds.clone());
        piece(cx, move |_, _| {
            let row = (always || is_held.get()).then(|| row.clone().retained());
            column().size(px(50.)).children(row)
        })
    };
    let (one, other) = (place(true), place(false));
    let held = [one, other.clone()];
    let root = piece(cx, move |_, _| {
        let held = held.clone().map(AnyView::from);
        column().children(held.map(|held| held.cached(sized(50., 50.))))
    });
    let mut native = open(&root, cx);
    is_red.set(true);
    change(&row, &mut native);
    let at_both = tops_and_opacities_painted_in(red(), &mut native);
    assert_eq!(at_both, [(0., 1.), (50., 1.)]);
    holds.set(false);
    change(&other, &mut native);
    let at_one = tops_and_opacities_painted_in(red(), &mut native);
    assert_eq!(at_one, [(0., 1.)]);
    is_red.set(false);
    change(&row, &mut native);
    assert_eq!(tops_and_opacities_painted_in(red(), &mut native), []);
}

#[gpui_kit::test]
fn a_view_told_of_a_change_as_the_one_around_it_draws_shows_it_then(cx: &mut TestAppContext) {
    let inner = piece(cx, |_, _| boxed(10., 10.));
    let held = inner.clone();
    let outer = piece(cx, move |_, _| div().child(held.clone().retained()));
    let tells = Rc::new(Cell::new(false));
    let (told, held, tell) = (inner.clone(), outer.clone(), tells.clone());
    let root = piece(cx, move |_, cx| {
        if tell.take() {
            told.update(cx, |_, cx| cx.notify());
        }
        div().child(held.clone().retained())
    });
    let mut native = open(&root, cx);
    tells.set(true);
    change(&root, &mut native);
    assert_eq!(renders([&root, &outer, &inner], &native), [2, 2, 2]);
    change(&root, &mut native);
    assert_eq!(renders([&root, &outer, &inner], &native), [3, 2, 2]);
}

fn one_that_is_covered(cx: &mut TestAppContext) -> ([Entity<Piece>; 2], Rc<Cell<bool>>) {
    let view = piece(cx, |_, _| {
        div()
            .id("under")
            .size(px(50.))
            .bg(blue())
            .hover(|style| style.bg(red()))
    });
    let covered = Rc::new(Cell::new(false));
    let (held, cover) = (view.clone(), covered.clone());
    let root = piece(cx, move |_, _| {
        let over = (cover.get()).then(|| boxed(50., 50.).absolute().top_0().left_0().occlude());
        div()
            .size_full()
            .child(AnyView::from(held.clone()).cached(sized(50., 50.)))
            .children(over)
    });
    ([view, root], covered)
}

#[gpui_kit::test]
fn a_view_found_wrong_is_drawn_once_more_alone_in_the_same_draw(cx: &mut TestAppContext) {
    let ([view, root], covered) = one_that_is_covered(cx);
    let mut native = open(&root, cx);
    native.update(|_, cx| listen(cx));
    native.simulate_mouse_move(point(px(20.), px(20.)), None, Default::default());
    native.run_until_parked();
    let [around, covers] = renders([&root, &view], &native);
    drawn();
    covered.set(true);
    let asking = gpui_kit::asking("cover");
    change(&root, &mut native);
    drop(asking);
    assert_eq!(
        renders([&root, &view], &native),
        [around + 1, covers + 1],
        "neither was drawn for nothing"
    );
    let told = drawn();
    let [one] = &told[..] else {
        panic!("{told:?}");
    };
    assert_eq!(one.asked_by, ["cover"]);
    assert_eq!(one.whole, Some(Whole::Unkept));
    assert!(one.views > 2, "those of the first pass and the covered");
}

#[gpui_kit::test]
fn a_frame_is_asked_for_anew_once_the_one_before_it_is_drawn(cx: &mut TestAppContext) {
    let ([_, covers], covered) = one_that_is_covered(cx);
    let [first, second] = handles(cx);
    let asked_at = Rc::new(Cell::new(None));
    let (held, told) = (covers.clone(), asked_at.clone());
    let (one, other) = (first.clone(), second.clone());
    let root = piece(cx, move |window, cx| {
        told.set(Some(window.asked_at(cx)));
        div()
            .child(held.clone())
            .child(boxed(5., 5.).track_focus(&one))
            .child(boxed(5., 5.).track_focus(&other))
    });
    let mut native = open(&root, cx);
    native.update(|window, _| window.activate_window());
    native.simulate_mouse_move(point(px(20.), px(20.)), None, Default::default());
    native.run_until_parked();
    let (from, to) = (first.clone(), second.clone());
    let _moves_the_keys_on = root.update_in(&mut native, |_, window, cx| {
        cx.on_focus(&from, window, move |_, window, cx| window.focus(&to, cx))
    });
    covered.set(true);
    native.update(|window, cx| {
        window.focus(&first, cx);
        covers.update(cx, |_, cx| cx.notify());
    });
    native.run_until_parked();
    assert!(native.update(|window, _| second.is_focused(window)));
    native.executor().advance_clock(Duration::from_secs(1));
    change(&root, &mut native);
    assert_eq!(asked_at.get(), Some(native.executor().now()));
}

#[gpui_kit::test]
fn a_view_the_pointer_left_as_something_came_over_it_is_not_shown_hovered(cx: &mut TestAppContext) {
    let ([_, root], covered) = one_that_is_covered(cx);
    let mut native = open(&root, cx);
    native.simulate_mouse_move(point(px(20.), px(20.)), None, Default::default());
    native.run_until_parked();
    assert_eq!(tops_and_opacities_painted_in(red(), &mut native).len(), 1);
    covered.set(true);
    change(&root, &mut native);
    assert_eq!(tops_and_opacities_painted_in(red(), &mut native).len(), 0);
    assert_eq!(tops_and_opacities_painted_in(blue(), &mut native).len(), 1);
    covered.set(false);
    change(&root, &mut native);
    assert_eq!(tops_and_opacities_painted_in(red(), &mut native).len(), 1);
}

#[gpui_kit::test]
fn a_view_in_the_one_something_came_over_is_not_shown_hovered(cx: &mut TestAppContext) {
    let ([under, _], _) = one_that_is_covered(cx);
    let inner = under.clone();
    let around = piece(cx, move |_, _| {
        div().child(AnyView::from(inner.clone()).cached(sized(50., 50.)))
    });
    let covered = Rc::new(Cell::new(false));
    let (held, cover) = (around.clone(), covered.clone());
    let root = piece(cx, move |_, _| {
        let over = (cover.get()).then(|| boxed(50., 50.).absolute().top_0().left_0().occlude());
        div()
            .size_full()
            .child(AnyView::from(held.clone()).cached(sized(50., 50.)))
            .children(over)
    });
    let mut native = open(&root, cx);
    native.simulate_mouse_move(point(px(20.), px(20.)), None, Default::default());
    native.run_until_parked();
    assert_eq!(tops_and_opacities_painted_in(red(), &mut native).len(), 1);
    covered.set(true);
    change(&root, &mut native);
    assert_eq!(tops_and_opacities_painted_in(red(), &mut native).len(), 0);
    assert_eq!(tops_and_opacities_painted_in(blue(), &mut native).len(), 1);
}

#[gpui_kit::test]
fn a_view_in_a_group_that_was_drawn_again_still_answers_its_hover(cx: &mut TestAppContext) {
    let view = piece(cx, |_, _| {
        boxed(10., 10.)
            .bg(blue())
            .group_hover("row", |style| style.bg(red()))
    });
    let held = view.clone();
    let root = piece(cx, move |_, _| {
        div()
            .group("row")
            .size(px(50.))
            .child(AnyView::from(held.clone()).cached(sized(10., 10.)))
    });
    let mut native = open(&root, cx);
    change(&root, &mut native);
    native.simulate_mouse_move(point(px(40.), px(40.)), None, Default::default());
    native.run_until_parked();
    assert_eq!(tops_and_opacities_painted_in(red(), &mut native).len(), 1);
}

/// A group is one in every frame, so what lies in it goes by the same hitbox after it was drawn again.
#[gpui_kit::test]
fn a_view_in_a_group_that_grows_moves_along_and_answers_its_hover(cx: &mut TestAppContext) {
    let look = piece(cx, |_, _| {
        let look = boxed(10., 10.).absolute().top_0().right_0().bg(blue());
        look.group_hover("row", |style| style.bg(red()))
    });
    let (held, width) = (look.clone(), Rc::new(Cell::new(100.)));
    let wide = width.clone();
    let row = piece(cx, move |_, _| {
        let row = boxed(wide.get(), 50.).id("row").group("row");
        row.child(held.clone().retained())
    });
    let mut native = open(&row, cx);
    native.update(|_, cx| listen(cx));
    native.simulate_mouse_move(AWAY, None, Default::default());
    for to in [100., 160., 120.] {
        width.set(to);
        let rendered = rendered_for(&row, [&look], &mut native);
        assert_eq!(rendered, ([0], Vec::new()), "{to}");
        for (at, lit) in [(ON_THE_ROW, 1), (AWAY, 0)] {
            native.simulate_mouse_move(at, None, Default::default());
            native.run_until_parked();
            let red = tops_and_opacities_painted_in(red(), &mut native);
            assert_eq!(red.len(), lit, "{to}");
        }
    }
    is_drawn_as_a_whole_window_is(&mut native);
}

#[gpui_kit::test]
fn a_view_answers_the_group_that_came_to_be_around_it(cx: &mut TestAppContext) {
    let view = piece(cx, |_, _| {
        boxed(10., 10.)
            .bg(blue())
            .group_hover("row", |style| style.bg(red()))
    });
    let (held, named) = (view.clone(), Rc::new(Cell::new(false)));
    let names = named.clone();
    let root = piece(cx, move |_, _| {
        let row = div()
            .size(px(50.))
            .when(names.get(), |row| row.group("row"));
        row.child(AnyView::from(held.clone()).cached(sized(10., 10.)))
    });
    let mut native = open(&root, cx);
    native.simulate_mouse_move(point(px(60.), px(60.)), None, Default::default());
    change(&root, &mut native);
    assert_eq!(renders([&view], &native), [1]);
    named.set(true);
    change(&root, &mut native);
    native.simulate_mouse_move(point(px(40.), px(40.)), None, Default::default());
    native.run_until_parked();
    assert_eq!(tops_and_opacities_painted_in(red(), &mut native).len(), 1);
    named.set(false);
    change(&root, &mut native);
    assert_eq!(tops_and_opacities_painted_in(red(), &mut native), []);
}

#[gpui_kit::test]
fn the_state_a_view_made_as_it_was_laid_out_outlives_the_frames_that_reuse_it(
    cx: &mut TestAppContext,
) {
    let held = Rc::new(RefCell::new(Vec::new()));
    let seen = held.clone();
    let view = piece(cx, move |window, cx| {
        let state = window.use_keyed_state("kept", cx, |_, _| 0);
        seen.borrow_mut().push(state.entity_id());
        boxed(10., 10.)
    });
    let kept = view.clone();
    let root = piece(cx, move |_, _| div().child(kept.clone().retained()));
    let mut native = open(&root, cx);
    for _ in 0..3 {
        change(&root, &mut native);
    }
    change(&view, &mut native);
    let held = held.borrow();
    assert_eq!(held.len(), 2);
    assert_eq!(held[0], held[1]);
}

#[gpui_kit::test]
fn the_state_a_view_made_as_it_was_laid_out_outlives_its_outgrowing_its_place(
    cx: &mut TestAppContext,
) {
    let held = Rc::new(RefCell::new(Vec::new()));
    let tall = Rc::new(Cell::new(10.));
    let (seen, height) = (held.clone(), tall.clone());
    let view = piece(cx, move |window, cx| {
        let state = window.use_keyed_state("kept", cx, |_, _| 0);
        seen.borrow_mut().push(state.entity_id());
        boxed(10., height.get())
    });
    let kept = view.clone();
    let page = piece(cx, move |_, _| column().child(kept.clone().retained()));
    let root = piece(cx, move |_, _| {
        div().child(AnyView::from(page.clone()).cached(sized(50., 50.)))
    });
    let mut native = open(&root, cx);
    for taller in [20., 30., 30.] {
        tall.set(taller);
        change(&view, &mut native);
    }
    let held = held.borrow();
    assert_eq!(held[..], [held[0]; 4]);
}

#[gpui_kit::test]
fn what_a_view_holds_lasts_as_long_as_its_drawing(cx: &mut TestAppContext) {
    let (made, shown) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(true)));
    let lent = Rc::new(RefCell::new(Weak::<()>::new()));
    let view = piece(cx, |_, _| boxed(10., 10.).bg(red()));
    let (kept, makes, shows, lends) = (view.clone(), made.clone(), shown.clone(), lent.clone());
    let around = piece(cx, move |_, _| {
        let held = lends.borrow().upgrade().unwrap_or_else(|| {
            makes.set(makes.get() + 1);
            Rc::new(())
        });
        *lends.borrow_mut() = Rc::downgrade(&held);
        let view = AnyView::from(kept.clone()).retained().holding(held);
        div().children(shows.get().then_some(view))
    });
    let kept = around.clone();
    let root = piece(cx, move |_, _| {
        div().child(AnyView::from(kept.clone()).cached(sized(50., 50.)))
    });
    let mut native = open(&root, cx);
    change(&root, &mut native);
    change(&around, &mut native);
    change(&view, &mut native);
    assert_eq!(renders([&root, &around, &view], &native), [2, 2, 2]);
    assert_eq!(made.get(), 1, "through the frames that reuse it");
    shown.set(false);
    change(&around, &mut native);
    assert!(lent.borrow().upgrade().is_none(), "and gone with it");
}

#[gpui_kit::test]
fn a_view_prepainted_and_taken_back_is_drawn_whole(cx: &mut TestAppContext) {
    let view = piece(cx, |_, _| {
        div()
            .id("row")
            .size(px(10.))
            .bg(red())
            .hover(|style| style.bg(blue()))
    });
    let held = view.clone();
    let root = piece(cx, move |_, _| {
        let held = held.clone();
        let place = |held: &Entity<Piece>, top: f32, window: &mut Window, cx: &mut App| {
            let mut element = AnyView::from(held.clone())
                .cached(sized(10., 10.))
                .into_any_element();
            let at = point(px(0.), px(top));
            element.prepaint_as_root(at, AvailableSpace::min_size(), window, cx);
            element
        };
        canvas(
            move |_, window, cx| {
                let undone = window.transact(|window| {
                    place(&held, 0., window, cx);
                    Err::<(), ()>(())
                });
                assert!(undone.is_err());
                place(&held, 0., window, cx)
            },
            |_, mut element, window, cx| element.paint(window, cx),
        )
        .size(px(20.))
    });
    let mut native = open(&root, cx);
    native.simulate_mouse_move(point(px(30.), px(30.)), None, Default::default());
    for _ in 0..2 {
        change(&root, &mut native);
        assert_eq!(
            tops_and_opacities_painted_in(red(), &mut native),
            [(0., 1.)]
        );
    }
    native.simulate_mouse_move(point(px(5.), px(5.)), None, Default::default());
    native.run_until_parked();
    assert_eq!(
        tops_and_opacities_painted_in(blue(), &mut native),
        [(0., 1.)]
    );
}

#[gpui_kit::test]
fn a_retained_text_answers_for_its_glyphs_after_the_view_around_it_narrows(
    cx: &mut TestAppContext,
) {
    let layout: Rc<RefCell<Option<TextLayout>>> = Default::default();
    let made = layout.clone();
    let words = piece(cx, move |_, _| {
        let text = StyledText::new("some words to wrap in a narrow column");
        *made.borrow_mut() = Some(text.layout().clone());
        div().child(text)
    });
    let width = Rc::new(Cell::new(300.));
    let (held, now) = (words.clone(), width.clone());
    let root = piece(cx, move |_, _| {
        column()
            .w(px(now.get()))
            .items_start()
            .child(held.clone().retained())
    });
    let mut native = open(&root, cx);
    for narrower in [200., 80., 300.] {
        width.set(narrower);
        change(&root, &mut native);
        let bounds = layout.borrow().as_ref().unwrap().bounds();
        assert!(bounds.size.width <= px(narrower));
        let first = layout
            .borrow()
            .as_ref()
            .unwrap()
            .index_for_position(bounds.origin);
        assert!(matches!(first, Ok(0) | Err(0)), "{first:?}");
    }
}

#[gpui_kit::test]
fn a_line_a_retained_text_shows_is_not_shaped_again(cx: &mut TestAppContext) {
    let text = SharedString::from("shaped once");
    let shown = text.clone();
    let words = piece(cx, move |_, _| div().child(shown.clone()));
    let root = piece(cx, move |_, _| div().child(words.clone().retained()));
    let mut native = open(&root, cx);
    let shaped = |native: &mut VisualTestContext| {
        native.update(|window, _| {
            let style = window.text_style();
            let run = TextRun {
                color: black(),
                ..style.to_run(text.len())
            };
            let at = style.font_size.to_pixels(window.rem_size());
            let line = window
                .text_system()
                .shape_line(text.clone(), at, &[run], None);
            Arc::as_ptr(&*line) as usize
        })
    };
    let first = shaped(&mut native);
    for _ in 0..4 {
        change(&root, &mut native);
    }
    assert_eq!(shaped(&mut native), first);
}

fn roles_within_roles(native: &mut VisualTestContext) -> Vec<(String, String)> {
    let json = native
        .update(|window, _| window.debug_a11y_tree_json())
        .unwrap();
    let tree: serde_json::Value = serde_json::from_str(&json).unwrap();
    let nodes = tree["nodes"].as_object().unwrap();
    let role = |node: &serde_json::Value| node["aria"]["role"].as_str().unwrap().to_owned();
    let mut spoken = Vec::new();
    for node in nodes.values() {
        for child in node["children"].as_array().into_iter().flatten() {
            spoken.push((role(node), role(&nodes[child.as_str().unwrap()])));
        }
    }
    spoken.sort();
    spoken
}

#[gpui_kit::test]
fn the_accessibility_tree_holds_a_view_that_was_reused(cx: &mut TestAppContext) {
    let card = piece(cx, |_, _| {
        let button = div().id("press").role(Role::Button).size(px(10.));
        div().id("card").role(Role::Group).child(button)
    });
    let over = piece(cx, |_, _| div().id("over").role(Role::Dialog).size(px(10.)));
    let (held, held_over) = (card.clone(), over.clone());
    let list = piece(cx, move |_, _| {
        div()
            .id("list")
            .role(Role::List)
            .child(held.clone().retained())
            .child(deferred(held_over.clone().retained()))
    });
    let held = list.clone();
    let root = piece(cx, move |_, _| div().child(held.clone().retained()));
    let mut native = open(&root, cx);
    native.update(|window, _| window.simulate_a11y());
    native.run_until_parked();
    let drawn = roles_within_roles(&mut native);
    assert_eq!(drawn.len(), 4);
    let before = renders([&list, &card, &over], &native);
    change(&root, &mut native);
    assert_eq!(roles_within_roles(&mut native), drawn);
    assert_eq!(renders([&list, &card, &over], &native), before);
    change(&list, &mut native);
    assert_eq!(roles_within_roles(&mut native), drawn);
    let [list_before, held @ ..] = before;
    let [list_now, held_now @ ..] = renders([&list, &card, &over], &native);
    assert_eq!((list_now, held_now), (list_before + 1, held));
}

/// The button is one view, and what takes a press on it another view inside it.
#[gpui_kit::test]
fn a_reader_presses_what_was_drawn_alone(cx: &mut TestAppContext) {
    use gpui_kit::accesskit::{Action, ActionRequest, NodeId, TreeId};
    let presses = Rc::new(Cell::new(0));
    let counts = presses.clone();
    let pressed = piece(cx, move |_, _| {
        let counts = counts.clone();
        let pressed = boxed(40., 20.).id("pressed");
        pressed.on_click(move |_, _, _| counts.set(counts.get() + 1))
    });
    let held = pressed.clone();
    let button = piece(cx, move |_, _| {
        let button = boxed(40., 20.).id("button").role(Role::Button);
        button.child(held.clone().retained())
    });
    let held = button.clone();
    let root = piece(cx, move |_, _| {
        let page = column().id("page").role(Role::Group);
        page.child(boxed(10., 50.)).child(held.clone().retained())
    });
    let mut native = open(&root, cx);
    native.update(|window, _| window.simulate_a11y());
    native.run_until_parked();
    for (nth, drawn) in [&pressed, &button, &pressed].into_iter().enumerate() {
        let before = renders([&root], &native);
        change(drawn, &mut native);
        assert_eq!(renders([&root], &native), before);
        native.update(|window, cx| {
            let json = window.debug_a11y_tree_json().expect("a tree");
            let tree: serde_json::Value = serde_json::from_str(&json).unwrap();
            let mut nodes = tree["nodes"].as_object().unwrap().values();
            let told = nodes.find(|node| node["aria"]["role"] == "Button");
            let id = told.expect("the button is told")["accesskit_id"].as_str();
            let press = ActionRequest {
                action: Action::Click,
                target_tree: TreeId::ROOT,
                target_node: NodeId(id.unwrap().parse().unwrap()),
                data: None,
            };
            window.simulate_a11y_action(press, cx);
        });
        assert_eq!(presses.get(), nth + 1);
        let unlike = native.update(|window, cx| window.unlike_drawn_whole(cx));
        assert_eq!(unlike, [""; 0]);
    }
}

/// A window of 400 by 400 that scrolls `row`, laid 500 down.
struct Scrolls {
    root: Entity<Piece>,
    handle: ScrollHandle,
    above: Rc<Cell<f32>>,
    height: Rc<Cell<f32>>,
}

impl Scrolls {
    fn over(row: &Entity<Piece>, cx: &mut TestAppContext) -> Self {
        let handle = ScrollHandle::new();
        let [above, height] = [500., 400.].map(|side| Rc::new(Cell::new(side)));
        let (row, tracks) = (row.clone(), handle.clone());
        let (laid, high) = (above.clone(), height.clone());
        let root = piece(cx, move |_, _| {
            let rows = column()
                .child(boxed(10., laid.get()))
                .child(row.clone().retained())
                .child(boxed(10., 3000.));
            div()
                .id("view")
                .w_full()
                .h(px(high.get()))
                .overflow_y_scroll()
                .track_scroll(&tracks)
                .child(rows)
        });
        Self {
            root,
            handle,
            above,
            height,
        }
    }

    fn to(&self, down: f32, native: &mut VisualTestContext) {
        self.handle.set_offset(point(px(0.), px(-down)));
        change(&self.root, native);
    }
}

#[gpui_kit::test]
fn a_view_draws_once_for_wherever_a_scroll_takes_it_and_an_edge_cuts_it(cx: &mut TestAppContext) {
    let row = |cx: &mut TestAppContext| {
        piece(cx, |_, _| {
            let shadow = BoxShadow {
                color: blue(),
                offset: point(px(0.), px(0.)),
                blur_radius: px(0.),
                spread_radius: px(30.),
                inset: false,
            };
            boxed(100., 20.).bg(red()).shadow(vec![shadow])
        })
    };
    let first_near: &[_] = &[
        (10., 1, "it stays out of sight"),
        (869., 1, "its shadow stays out of sight"),
        (
            880.,
            2,
            "its shadow is in sight, and it was drawn far from there",
        ),
        (910., 2, "the bottom edge cuts it"),
        (1100., 2, "it is in sight, under the pointer"),
        (1310., 2, "the top edge cuts it"),
        (1360., 2, "it has just left"),
        (1000., 2, "it is in sight"),
        (10., 2, "it is far from sight"),
        (1900., 2, "it passed through sight"),
        (910., 2, "the bottom edge cuts it"),
    ];
    let first_past: &[_] = &[
        (
            1900.,
            2,
            "it passed through sight, and was drawn far from there",
        ),
        (1910., 2, "it stays away on the other side"),
        (1200., 3, "it is in sight, and was drawn far from there"),
        (910., 3, "the bottom edge cuts it"),
    ];
    for steps in [first_near, first_past] {
        let row = row(cx);
        let scrolls = Scrolls::over(&row, cx);
        scrolls.above.set(1300.);
        let mut native = open(&scrolls.root, cx);
        native.simulate_mouse_move(point(px(50.), px(200.)), None, Default::default());
        for (to, drawn, why) in steps {
            scrolls.to(*to, &mut native);
            assert_eq!(renders([&row], &native), [*drawn], "{to}: {why}");
        }
        let tops = tops_and_opacities_painted_in(red(), &mut native);
        assert_eq!(tops, [(390., 1.)]);
        let unlike = native.update(|window, cx| window.unlike_drawn_whole(cx));
        assert_eq!(unlike, [""; 0]);
    }
}

#[gpui_kit::test]
fn a_view_that_goes_by_what_is_in_sight_draws_as_an_edge_cuts_it(cx: &mut TestAppContext) {
    for asks in [false, true] {
        let row = piece(cx, move |_, _| {
            let held = canvas(
                move |_, window, _| {
                    if asks {
                        window.content_mask();
                    } else {
                        window.clipped_by();
                        window.paints_within();
                    }
                },
                |_, _, _, _| {},
            );
            boxed(100., 20.).child(held.moving_along().size_full())
        });
        let scrolls = Scrolls::over(&row, cx);
        let mut native = open(&scrolls.root, cx);
        for (to, drawn, why) in [
            (200., 2, "it comes in sight"),
            (250., 2, "it stays in sight"),
            (110., 3, "the edge cuts it"),
            (130., 4, "the edge had cut it"),
            (180., 4, "it stays in sight"),
        ] {
            scrolls.to(to, &mut native);
            let drawn = if asks { drawn } else { 1 };
            assert_eq!(renders([&row], &native), [drawn], "{asks}, {to}: {why}");
        }
    }
}

#[gpui_kit::test]
fn a_view_larger_than_what_clips_it_draws_as_an_edge_cuts_it(cx: &mut TestAppContext) {
    let row = piece(cx, |_, _| boxed(100., 500.).bg(red()));
    let scrolls = Scrolls::over(&row, cx);
    let mut native = open(&scrolls.root, cx);
    for (to, drawn, why) in [
        (50., 1, "it stays out of sight"),
        (200., 2, "it comes in sight"),
        (550., 3, "both edges cut it"),
        (1100., 4, "it has just left"),
        (1200., 4, "it stays away"),
        (700., 5, "the top edge cuts it"),
    ] {
        scrolls.to(to, &mut native);
        assert_eq!(renders([&row], &native), [drawn], "{to}: {why}");
    }
    let unlike = native.update(|window, cx| window.unlike_drawn_whole(cx));
    assert_eq!(unlike, [""; 0]);
}

#[gpui_kit::test]
fn what_a_scroller_in_a_view_cuts_stays_cut_where_a_scroll_takes_the_view(cx: &mut TestAppContext) {
    let square = piece(cx, |_, _| {
        let square = boxed(10., 40.).id("square").bg(red());
        square.hover(|style| style.bg(green()))
    });
    let held = square.clone();
    let row = piece(cx, move |_, _| {
        let rows = column()
            .child(boxed(10., 30.))
            .child(held.clone().retained())
            .child(boxed(10., 200.));
        let scroller = boxed(100., 50.).id("inner").overflow_y_scroll();
        scroller.child(rows)
    });
    let scrolls = Scrolls::over(&row, cx);
    let mut native = open(&scrolls.root, cx);
    let away = point(px(300.), px(10.));
    let mut within = 0.;
    for by in [0., 15., 30.] {
        within += by;
        scrolls.to(300., &mut native);
        super::embedded::wheel(&mut native, point(px(50.), px(225.)), -by);
        native.simulate_mouse_move(away, None, Default::default());
        let before = renders([&row, &square], &native);
        for to in [200., 110., 140., 480., 535., 300.] {
            scrolls.to(to, &mut native);
            let drawn = renders([&row, &square], &native);
            assert_eq!(drawn, before, "scrolled by {within}, to {to}");
        }
        let square_top = 200. + 30. - within;
        let [seen, cut] = [(200_f32).max(square_top) + 1., 252.];
        for (at, is_there) in [(seen, true), (cut, false)] {
            native.simulate_mouse_move(point(px(5.), px(at)), None, Default::default());
            let hovered = tops_and_opacities_painted_in(green(), &mut native);
            assert_eq!(hovered.len(), usize::from(is_there), "by {within}, at {at}");
        }
        native.simulate_mouse_move(away, None, Default::default());
        for to in [110., 140., 480., 535.] {
            scrolls.to(to, &mut native);
            let unlike = native.update(|window, cx| window.unlike_drawn_whole(cx));
            assert_eq!(unlike, [""; 0], "scrolled by {within}, to {to}");
        }
    }
}

#[gpui_kit::test]
fn what_a_scroller_does_below_the_edge_that_cuts_it_shows_once_a_scroll_has_it_in_sight(
    cx: &mut TestAppContext,
) {
    let square = piece(cx, |_, _| boxed(10., 40.).id("square").bg(red()));
    let long = piece(cx, |_, _| {
        let long = boxed(10., 120.).id("long").bg(blue());
        long.hover(|style| style.bg(green()))
    });
    let high = Rc::new(Cell::new(50.));
    let (held, tall) = ([square, long], high.clone());
    let row = piece(cx, move |_, _| {
        let rows = column()
            .child(boxed(10., 160.))
            .children(held.iter().map(|held| held.clone().retained()))
            .child(boxed(10., 200.));
        let scroller = boxed(100., tall.get()).id("inner").overflow_y_scroll();
        scroller.child(rows)
    });
    let scrolls = Scrolls::over(&row, cx);
    let mut native = open(&scrolls.root, cx);
    for (what, by, height) in [
        ("the square comes into the scroller", 140., 50.),
        ("the long one does, larger than the scroller", 45., 50.),
        ("the scroller grows over more of it", 0., 90.),
    ] {
        scrolls.to(110., &mut native);
        super::embedded::wheel(&mut native, point(px(50.), px(395.)), -by);
        high.set(height);
        change(&row, &mut native);
        scrolls.to(300., &mut native);
        let unlike = native.update(|window, cx| window.unlike_drawn_whole(cx));
        assert_eq!(unlike, [""; 0], "{what}");
    }
}

/// A row with something of each kind that is painted, that a pointer meets and that a reader is told.
fn of_each_kind(cx: &mut TestAppContext) -> Entity<Piece> {
    let within = piece(cx, |_, _| boxed(10., 10.).bg(green()));
    piece(cx, move |_, _| {
        let shadow = BoxShadow {
            color: black(),
            offset: point(px(1.), px(2.)),
            blur_radius: px(4.),
            spread_radius: px(2.),
            inset: false,
        };
        let shrunk = canvas(
            |_, _, _| {},
            |bounds, _, window, _| {
                let centre = bounds.center().scale(window.scale_factor());
                let shrunk = TransformationMatrix::about(centre, [2., 3.], 0.5, 0.);
                window.with_element_transform(shrunk, |window| {
                    window.paint_quad(fill(bounds, red()))
                });
            },
        );
        let row = boxed(100., 30.).id("row").role(Role::ListItem).relative();
        row.bg(blue())
            .border_1()
            .shadow(vec![shadow])
            .hover(|style| style.bg(red()))
            .child(div().overflow_hidden().underline().child("words"))
            .child(within.clone().retained())
            .child(shrunk.moving_along().absolute().right_0().size(px(8.)))
    })
}

#[gpui_kit::test]
fn what_a_scroll_moved_in_sight_is_as_it_is_drawn_there(cx: &mut TestAppContext) {
    let row = of_each_kind(cx);
    let scrolls = Scrolls::over(&row, cx);
    let mut native = open(&scrolls.root, cx);
    native.update(|window, _| window.simulate_a11y());
    native.run_until_parked();
    native.simulate_mouse_move(point(px(300.), px(10.)), None, Default::default());
    scrolls.to(200., &mut native);
    for to in [230., 199.6, 350.3, 170., 112., 515.3, 520., 100.4, 300.] {
        let before = renders([&row], &native);
        scrolls.to(to, &mut native);
        assert_eq!(renders([&row], &native), before, "{to}");
        let unlike = native.update(|window, cx| window.unlike_drawn_whole(cx));
        assert_eq!(unlike, [""; 0], "{to}");
    }
}

/// A view that has `held` in the middle of the room it answers beside.
fn in_the_middle(held: &Entity<Piece>, cx: &mut TestAppContext) -> (Entity<Piece>, Rc<Cell<f32>>) {
    let room = Rc::new(Cell::new(300.));
    let (held, wide) = (held.clone(), room.clone());
    let root = piece(cx, move |_, _| {
        let room = boxed(wide.get(), 50.).flex().justify_center();
        room.child(held.clone().retained())
    });
    (root, room)
}

#[gpui_kit::test]
fn what_the_layout_moved_is_as_it_is_drawn_there(cx: &mut TestAppContext) {
    let row = of_each_kind(cx);
    let (root, room) = in_the_middle(&row, cx);
    let mut native = open(&root, cx);
    native.update(|window, _| window.simulate_a11y());
    native.run_until_parked();
    native.simulate_mouse_move(point(px(390.), px(390.)), None, Default::default());
    for steps in [[310., 290.], [290.5, 333.], [332.5, 301.5]] {
        let before = renders([&row], &native);
        for to in steps {
            room.set(to);
            change(&root, &mut native);
        }
        assert_eq!(renders([&row], &native), before, "{steps:?}");
        let unlike = native.update(|window, cx| window.unlike_drawn_whole(cx));
        assert_eq!(unlike, [""; 0], "{steps:?}");
    }
}

/// A view that has `held` in a box that clips it, in the middle of the room the first cell says and
/// as high as the second does.
fn clipped_in_the_middle(
    held: &Entity<Piece>,
    cx: &mut TestAppContext,
) -> (Entity<Piece>, [Rc<Cell<f32>>; 2]) {
    let sides = [300., 30.].map(|side| Rc::new(Cell::new(side)));
    let (held, told) = (held.clone(), sides.clone());
    let root = piece(cx, move |_, _| {
        let [wide, high] = told.each_ref().map(|side| side.get());
        let clips = boxed(100., high).overflow_hidden();
        let room = boxed(wide, 50.).flex().justify_center();
        room.child(clips.child(held.clone().retained()))
    });
    (root, sides)
}

#[gpui_kit::test]
fn what_the_layout_moved_with_its_clip_is_as_it_is_drawn_there(cx: &mut TestAppContext) {
    let fits = of_each_kind(cx);
    let is_cut = piece(cx, |_, _| boxed(100., 500.).bg(red()));
    for row in [fits, is_cut] {
        let (root, [room, _]) = clipped_in_the_middle(&row, cx);
        let mut native = open(&root, cx);
        native.simulate_mouse_move(point(px(390.), px(390.)), None, Default::default());
        for steps in [[320., 290.], [350., 340.]] {
            let before = renders([&row], &native);
            for to in steps {
                room.set(to);
                change(&root, &mut native);
            }
            assert_eq!(renders([&row], &native), before, "{steps:?}");
            is_drawn_as_a_whole_window_is(&mut native);
        }
    }
}

#[gpui_kit::test]
fn a_view_draws_as_what_clips_it_changes_only_where_that_cut_it(cx: &mut TestAppContext) {
    for (high, drawn) in [(30., 0), (500., 1)] {
        for (wide, to) in [(300., 20.), (320., 15.), (300., 45.)] {
            let row = piece(cx, move |_, _| boxed(100., high).bg(red()));
            let (root, [room, clips]) = clipped_in_the_middle(&row, cx);
            let mut native = open(&root, cx);
            let [before] = renders([&row], &native);
            room.set(wide);
            clips.set(to);
            change(&root, &mut native);
            assert_eq!(renders([&row], &native), [before + drawn], "{high} in {to}");
            is_drawn_as_a_whole_window_is(&mut native);
        }
    }
}

#[gpui_kit::test]
fn a_part_of_a_view_is_cut_by_what_clips_that_view_now(cx: &mut TestAppContext) {
    for (high, drawn) in [(30., 0), (500., 1)] {
        let [room, reach] = [100., 10.].map(|side| Rc::new(Cell::new(side)));
        let told = reach.clone();
        let part = piece(cx, move |_, _| {
            let shows_what_clips_it = canvas(
                |_, _, _| {},
                |_, _, window, _| {
                    let clip = window.content_mask().bounds;
                    window.paint_quad(fill(clip, blue()));
                },
            );
            let reaches = told.get() > 100.;
            let row = boxed(100., 10.).child(boxed(told.get(), 10.).bg(red()));
            row.when(reaches, |row| {
                row.child(shows_what_clips_it.absolute().size_0())
            })
        });
        let held = part.clone();
        let view = piece(cx, move |_, _| {
            boxed(100., high).child(held.clone().retained())
        });
        let (held, wide) = (view.clone(), room.clone());
        let root = piece(cx, move |_, _| {
            let clips = boxed(wide.get(), 50.).overflow_hidden();
            clips.child(held.clone().retained())
        });
        let mut native = open(&root, cx);
        native.update(|_, cx| listen(cx));
        room.set(150.);
        assert_eq!(rendered_for(&root, [&view], &mut native), ([0], Vec::new()));
        for (to, drawn) in [(130., drawn), (140., 0)] {
            reach.set(to);
            let rendered = rendered_for(&part, [&view], &mut native);
            assert_eq!(rendered, ([drawn], Vec::new()), "{high}, {to}");
            is_drawn_as_a_whole_window_is(&mut native);
        }
    }
}

#[gpui_kit::test]
fn a_part_of_a_view_that_moved_is_drawn_into_the_layout_it_has(cx: &mut TestAppContext) {
    for is_drawn_alone in [false, true] {
        let [room, high] = [300., 10.].map(|side| Rc::new(Cell::new(side)));
        let tall = high.clone();
        let row = piece(cx, move |_, _| {
            let tall = tall.clone();
            let part = gpui_kit::part(move |_, _| boxed(10., tall.get()).bg(red()));
            let below = boxed(10., 10.).bg(blue());
            column().child(part).child(below).child(stays())
        });
        let (held, wide) = (row.clone(), room.clone());
        let page = piece(cx, move |_, _| {
            let room = boxed(wide.get(), 50.).flex().justify_center();
            boxed(400., 50.).child(room.child(held.clone().retained()))
        });
        let held = page.clone();
        let around = piece(cx, move |_, _| div().child(held.clone().retained()));
        let root = if is_drawn_alone { &around } else { &page };
        let mut native = open(root, cx);
        native.update(|_, cx| listen(cx));
        for (to, tall) in [(310., 10.), (290., 10.), (330., 20.), (320., 20.)] {
            let grows = high.replace(tall) != tall;
            room.set(to);
            let rendered = rendered_for(&page, [&row], &mut native);
            if !grows {
                assert_eq!(rendered, ([1], Vec::new()), "{is_drawn_alone}, {to}");
            }
            is_drawn_as_a_whole_window_is(&mut native);
        }
    }
}

/// A field that grows with its rows is asked how high it is at every width it comes to, in a column on
/// trial too. One that got another size has its view drawn once more, here by itself between two
/// widths, so each width finds the view with nothing of its own to draw.
#[gpui_kit::test]
fn a_view_as_wide_as_a_room_that_is_dragged_draws_once_at_each_width(cx: &mut TestAppContext) {
    let field = OnceCell::new();
    let row = piece(cx, move |window, cx| {
        let state = field.get_or_init(|| {
            cx.new(|cx| {
                let words = "words that wrap in a narrow room and in a wide one stand in a line";
                let state = TextareaState::new(window, cx).auto_grow(1, 8);
                state.default_value(words)
            })
        });
        column().w_full().child(Textarea::new(state))
    });
    let (held, room) = (row.clone(), Rc::new(Cell::new(200.)));
    let wide = room.clone();
    let root = piece(cx, move |_, _| {
        boxed(wide.get(), 300.).child(held.clone().retained())
    });
    let mut native = open(&root, cx);
    native.update(|_, cx| listen(cx));
    let wider = (0..24).map(|step| 200. + 8. * step as f32);
    let there_and_back = wider.clone().skip(1).chain(wider.rev().skip(1));
    for to in there_and_back {
        change(&row, &mut native);
        room.set(to);
        let rendered = rendered_for(&root, [&row], &mut native);
        assert_eq!(rendered, ([1], Vec::new()), "{to}");
    }
    is_drawn_as_a_whole_window_is(&mut native);
}

/// A field beside another box is asked how wide it has to be as well, where it is offered no width.
/// What it answers there goes by its words, and by no width it wrapped them at before, so one that
/// wraps into other rows as its room is dragged fits the layout made by its answers.
#[gpui_kit::test]
fn a_field_that_wraps_into_other_rows_at_each_width_is_drawn_once(cx: &mut TestAppContext) {
    let field = OnceCell::new();
    let row = piece(cx, move |window, cx| {
        let state = field.get_or_init(|| {
            cx.new(|cx| {
                let words = "words that wrap in a narrow room and in a wide one stand in a line";
                let state = TextareaState::new(window, cx).auto_grow(1, 8);
                state.default_value(words)
            })
        });
        let cell = div().flex_1().child(Textarea::new(state));
        div().w_full().flex().child(cell).child(boxed(20., 10.))
    });
    let (held, room) = (row.clone(), Rc::new(Cell::new(200.)));
    let wide = room.clone();
    let root = piece(cx, move |_, _| {
        boxed(wide.get(), 300.).child(held.clone().retained())
    });
    let mut native = open(&root, cx);
    native.update(|_, cx| listen(cx));
    for to in [120., 380., 90., 260., 100., 200.] {
        room.set(to);
        let rendered = rendered_for(&root, [&row], &mut native);
        assert_eq!(rendered, ([1], Vec::new()), "{to}");
        is_drawn_as_a_whole_window_is(&mut native);
    }
}

#[gpui_kit::test]
fn a_view_with_an_edge_between_pixels_draws_where_what_it_shows_is_snapped_apart(
    cx: &mut TestAppContext,
) {
    type Holding = fn(gpui_kit::Div) -> gpui_kit::Div;
    let ground: Holding = |row| row.justify_center().child(boxed(9.5, 10.).bg(red()));
    let alone: Holding = |row| row.justify_center().child(boxed(9.5, 10.).shadow_sm());
    let beside_words: Holding = |row| {
        let words = div().absolute().top_0().left_0().child("words");
        let row = row.relative().justify_center().child(words);
        row.child(boxed(9.5, 10.).shadow_sm())
    };
    let down: Holding = |row| row.items_center().child(boxed(10., 9.5).shadow_sm());
    for (between, drawn) in [(ground, 0), (alone, 0), (beside_words, 1), (down, 0)] {
        let row = piece(cx, move |_, _| between(boxed(100., 30.).bg(blue()).flex()));
        let (root, room) = in_the_middle(&row, cx);
        let mut native = open(&root, cx);
        for (to, drawn) in [(310., 0), (310.5, drawn), (320.5, 0), (321., drawn)] {
            let [before] = renders([&row], &native);
            room.set(to);
            change(&root, &mut native);
            assert_eq!(renders([&row], &native), [before + drawn], "{to}");
            let unlike = native.update(|window, cx| window.unlike_drawn_whole(cx));
            assert_eq!(unlike, [""; 0], "{to}");
        }
    }
}

#[gpui_kit::test]
fn what_goes_by_its_place_in_the_layout_draws_as_that_changes_and_by_no_scroll(
    cx: &mut TestAppContext,
) {
    let laid = Rc::new(Cell::new(Point::default()));
    let tells = laid.clone();
    let row = piece(cx, move |_, _| {
        let tells = tells.clone();
        let mark = canvas(
            move |bounds, window, _| tells.set(window.laid_at(bounds)),
            |_, _, _, _| {},
        );
        boxed(100., 30.).child(mark.moving_along().size(px(5.)))
    });
    let scrolls = Scrolls::over(&row, cx);
    let mut native = open(&scrolls.root, cx);
    scrolls.to(200., &mut native);
    let before = renders([&row], &native);
    scrolls.to(230., &mut native);
    assert_eq!(renders([&row], &native), before);
    assert_eq!(laid.get(), point(px(0.), px(500.)));
    scrolls.above.set(520.);
    change(&scrolls.root, &mut native);
    assert_eq!(laid.get(), point(px(0.), px(520.)));
}

#[gpui_kit::test]
fn what_a_view_holds_is_where_the_layout_has_it_also_as_that_view_comes_apart(
    cx: &mut TestAppContext,
) {
    let told = Rc::new(RefCell::new(Vec::new()));
    let tall = Rc::new(Cell::new(30.));
    let (tells, height) = (told.clone(), tall.clone());
    let row = piece(cx, move |_, _| {
        let tells = tells.clone();
        let mark = canvas(
            move |bounds, window, _| tells.borrow_mut().push(window.laid_at(bounds)),
            |_, _, _, _| {},
        );
        boxed(100., height.get()).child(mark.moving_along().size(px(5.)))
    });
    let (root, room) = in_the_middle(&row, cx);
    let mut native = open(&root, cx);
    told.borrow_mut().clear();
    tall.set(40.);
    room.set(320.);
    change(&root, &mut native);
    let told = told.borrow();
    let is_in_place = |at: &Point<gpui_kit::Pixels>| *at == point(px(110.), px(0.));
    assert!(!told.is_empty() && told.iter().all(is_in_place), "{told:?}");
}

#[gpui_kit::test]
fn what_changes_in_a_view_the_layout_took_along_has_that_one_drawn_once(cx: &mut TestAppContext) {
    let laid = Rc::new(Cell::new(None));
    let asks = Rc::new(Cell::new(false));
    let (tells, does_ask) = (laid.clone(), asks.clone());
    let within = piece(cx, move |_, _| {
        let tells = tells.clone();
        let mark = canvas(
            move |bounds, window, _| tells.set(Some(window.laid_at(bounds))),
            |_, _, _, _| {},
        );
        let mark = does_ask.get().then(|| mark.moving_along().size(px(5.)));
        boxed(10., 10.).bg(green()).children(mark)
    });
    let held = within.clone();
    let row = piece(cx, move |_, _| {
        boxed(100., 30.).bg(blue()).child(held.clone().retained())
    });
    let (root, room) = in_the_middle(&row, cx);
    let mut native = open(&root, cx);
    room.set(320.);
    change(&root, &mut native);
    assert_eq!(renders([&root, &row, &within], &native), [2, 1, 1]);
    asks.set(true);
    for drawn in [[0, 1, 1], [0, 0, 1]] {
        let before = renders([&root, &row, &within], &native);
        change(&within, &mut native);
        let after = renders([&root, &row, &within], &native);
        let since: [_; 3] = std::array::from_fn(|at| after[at] - before[at]);
        assert_eq!(since, drawn);
        assert_eq!(laid.get(), Some(point(px(110.), px(0.))));
        let unlike = native.update(|window, cx| window.unlike_drawn_whole(cx));
        assert_eq!(unlike, [""; 0]);
    }
}

#[gpui_kit::test]
fn a_scroll_that_takes_the_pointer_from_row_to_row_draws_those_two(cx: &mut TestAppContext) {
    for lights in [true, false] {
        let rows: [_; 5] = std::array::from_fn(|_| {
            piece(cx, move |_, _| {
                let row = boxed(100., 30.).id("row").bg(blue());
                let hears = row.on_mouse_down(MouseButton::Left, |_, _, _| {});
                hears.when(lights, |row| row.hover(|style| style.bg(red())))
            })
        });
        let held = rows.clone();
        let list = piece(cx, move |_, _| {
            column().children(held.iter().map(|row| row.clone().retained()))
        });
        let scrolls = Scrolls::over(&list, cx);
        let mut native = open(&scrolls.root, cx);
        scrolls.to(300., &mut native);
        native.simulate_mouse_move(point(px(5.), px(215.)), None, Default::default());
        let mut was_on = 0;
        for (to, is_on) in [
            (309., 0),
            (330., 1),
            (300., 0),
            (365., 2),
            (420., 4),
            (420., 4),
            (300., 0),
            (330., 1),
        ] {
            let before = renders(rows.each_ref(), &native);
            scrolls.to(to, &mut native);
            let after = renders(rows.each_ref(), &native);
            let drawn: Vec<_> = (0..rows.len())
                .filter(|row| after[*row] != before[*row])
                .collect();
            let mut met = vec![was_on, is_on];
            met.sort();
            met.retain(|_| lights && was_on != is_on);
            assert_eq!(drawn, met, "to {to}, {lights}");
            let unlike = native.update(|window, cx| window.unlike_drawn_whole(cx));
            assert_eq!(unlike, [""; 0], "to {to}, {lights}");
            was_on = is_on;
        }
    }
}

#[gpui_kit::test]
fn a_view_goes_along_with_a_scroll_after_what_it_holds_was_drawn_alone(cx: &mut TestAppContext) {
    let within = piece(cx, |_, _| boxed(10., 10.).bg(green()));
    let held = within.clone();
    let row = piece(cx, move |_, _| {
        boxed(100., 30.).bg(blue()).child(held.clone().retained())
    });
    let scrolls = Scrolls::over(&row, cx);
    let mut native = open(&scrolls.root, cx);
    scrolls.to(200., &mut native);
    for to in [250., 220.] {
        change(&within, &mut native);
        let before = renders([&row, &within], &native);
        scrolls.to(to, &mut native);
        assert_eq!(renders([&row, &within], &native), before, "{to}");
        let unlike = native.update(|window, cx| window.unlike_drawn_whole(cx));
        assert_eq!(unlike, [""; 0], "{to}");
    }
}

/// `Scrolls::over` a column of `rows`, in a view that keeps its drawing.
fn scrolls_beside(rows: &[Entity<Piece>], cx: &mut TestAppContext) -> (Scrolls, VisualTestContext) {
    let held = rows.to_vec();
    let list = piece(cx, move |_, _| {
        column().children(held.iter().map(|row| row.clone().retained()))
    });
    let scrolls = Scrolls::over(&list, cx);
    let scroller = scrolls.root.clone();
    let window = piece(cx, move |_, _| {
        div().size_full().child(scroller.clone().retained())
    });
    let native = open(&window, cx);
    (scrolls, native)
}

#[gpui_kit::test]
fn what_a_scroll_brings_the_pointer_to_is_drawn_alone_where_it_looks_otherwise(
    cx: &mut TestAppContext,
) {
    let looks: [_; 5] = std::array::from_fn(|_| {
        piece(cx, |_, _| {
            let look = boxed(60., 20.).id("look").bg(blue());
            look.group_hover("row", |style| style.bg(red()))
        })
    });
    let rows: [_; 5] = std::array::from_fn(|at| {
        let look = looks[at].clone();
        piece(cx, move |_, _| {
            boxed(100., 30.)
                .id("row")
                .group("row")
                .overflow_hidden()
                .on_mouse_down(MouseButton::Left, |_, _, _| {})
                .child(look.clone().retained())
        })
    });
    let (scrolls, mut native) = scrolls_beside(&rows, cx);
    scrolls.to(300., &mut native);
    native.simulate_mouse_move(point(px(5.), px(215.)), None, Default::default());
    let mut was_on = 0;
    for (to, is_on) in [
        (309., 0),
        (330., 1),
        (300., 0),
        (365., 2),
        (420., 4),
        (420., 4),
        (300., 0),
        (330.5, 1),
    ] {
        let rows_before = renders(rows.each_ref(), &native);
        let before = renders(looks.each_ref(), &native);
        let [scrolled] = renders([&scrolls.root], &native);
        scrolls.to(to, &mut native);
        assert_eq!(renders(rows.each_ref(), &native), rows_before, "to {to}");
        assert_eq!(renders([&scrolls.root], &native), [scrolled + 1], "to {to}");
        let after = renders(looks.each_ref(), &native);
        let drawn: Vec<_> = (0..looks.len())
            .filter(|look| after[*look] != before[*look])
            .collect();
        let mut met = vec![was_on, is_on];
        met.sort();
        met.retain(|_| was_on != is_on);
        assert_eq!(drawn, met, "to {to}");
        assert_eq!(tops_and_opacities_painted_in(red(), &mut native).len(), 1);
        let unlike = native.update(|window, cx| window.unlike_drawn_whole(cx));
        assert_eq!(unlike, [""; 0], "to {to}");
        was_on = is_on;
    }
}

#[gpui_kit::test]
fn words_first_drawn_under_the_pointer_take_its_color_as_it_moves(cx: &mut TestAppContext) {
    let words = piece(cx, |_, _| {
        let words = boxed(60., 20.).id("words").text_color(blue());
        words.hover(|style| style.text_color(red())).child("words")
    });
    let mut native = open(&words, cx);
    let [first] = renders([&words], &native);
    for by in 1..4 {
        let within = point(px(5. + by as f32), px(5.));
        native.simulate_mouse_move(within, None, Default::default());
        native.run_until_parked();
        assert_eq!(renders([&words], &native), [first + 1], "moved {by} times");
    }
    let unlike = native.update(|window, cx| window.unlike_drawn_whole(cx));
    assert_eq!(unlike, [""; 0]);
}

#[gpui_kit::test]
fn what_changes_in_a_view_that_scrolls_took_along_is_drawn_alone_where_they_have_it(
    cx: &mut TestAppContext,
) {
    let color = Rc::new(Cell::new(green()));
    let paints = color.clone();
    let deep = piece(cx, |_, _| boxed(10., 10.).bg(blue()));
    let held = deep.clone();
    let within = piece(cx, move |_, _| {
        let within = boxed(40., 24.).id("within").bg(paints.get());
        let within = within.hover(|style| style.bg(red()));
        within.child(held.clone().retained())
    });
    let held = within.clone();
    let row = piece(cx, move |_, _| {
        let row = boxed(100., 30.).id("row").overflow_hidden().pt(px(12.));
        row.child(held.clone().retained())
    });
    let (scrolls, mut native) = scrolls_beside(std::slice::from_ref(&row), cx);
    let away = point(px(390.), px(390.));
    native.simulate_mouse_move(away, None, Default::default());
    scrolls.to(200., &mut native);
    let mut shades = (1..).map(|shade| shade as f32 / 40.);
    for to in [250., 220., 220.5, 505., 490., 120., 300.] {
        let [scroller, row_before, within_before, deep_before] =
            renders([&scrolls.root, &row, &within, &deep], &native);
        for to in [to, to + 7.] {
            scrolls.to(to, &mut native);
            let l = shades.next().expect("one more shade");
            color.set(Hsla { l, ..green() });
            change(&within, &mut native);
        }
        assert_eq!(
            renders([&scrolls.root, &row, &within, &deep], &native),
            [scroller + 2, row_before, within_before + 2, deep_before],
            "after {to}"
        );
        for changed in [None, Some(&deep)] {
            if let Some(changed) = changed {
                scrolls.to(to, &mut native);
                change(changed, &mut native);
            }
            let unlike = native.update(|window, cx| window.unlike_drawn_whole(cx));
            assert_eq!(unlike, [""; 0], "after {to}");
        }
        scrolls.to(to + 3., &mut native);
        let over_it = point(px(5.), px(517. - to));
        native.simulate_mouse_move(over_it, None, Default::default());
        assert_eq!(tops_and_opacities_painted_in(red(), &mut native).len(), 1);
        let unlike = native.update(|window, cx| window.unlike_drawn_whole(cx));
        assert_eq!(unlike, [""; 0], "pointed at after {to}");
        native.simulate_mouse_move(away, None, Default::default());
    }
}

/// A row that hears the keys, with `strip` over it, hidden until the pointer is on either.
fn with_a_strip(
    strip: impl Fn() -> gpui_kit::Div + 'static,
    holds: &Entity<Piece>,
    keys: &Rc<Cell<usize>>,
    cx: &mut TestAppContext,
) -> Entity<Piece> {
    let holds = holds.clone();
    let strip = piece(cx, move |_, _| {
        let strip = strip().id("strip").bg(green()).invisible();
        let strip = strip.group_hover("row", |style| style.visible());
        let strip = strip.hover(|style| style.visible());
        strip.child(holds.clone().retained())
    });
    let keys = keys.clone();
    piece(cx, move |_, _| {
        let keys = keys.clone();
        let row = boxed(100., 50.).id("row").group("row");
        let row = row.on_key_down(move |_, _, _| keys.set(keys.get() + 1));
        row.child(strip.clone().retained())
    })
}

const ON_THE_ROW: Point<Pixels> = Point {
    x: px(5.),
    y: px(5.),
};
const AWAY: Point<Pixels> = Point {
    x: px(390.),
    y: px(390.),
};

#[gpui_kit::test]
fn a_hidden_box_of_its_own_size_builds_what_it_holds_as_the_pointer_shows_it(
    cx: &mut TestAppContext,
) {
    let holds = piece(cx, |_, _| boxed(10., 10.).bg(red()));
    let strip = || boxed(40., 20.).absolute().top_0().right_0();
    let row = with_a_strip(strip, &holds, &Rc::default(), cx);
    let shown = Rc::new(Cell::new(false));
    let (held, shows) = (row.clone(), shown.clone());
    let root = piece(cx, move |_, _| {
        div().children(shows.get().then(|| held.clone().retained()))
    });
    let mut native = open(&root, cx);
    native.simulate_mouse_move(AWAY, None, Default::default());
    shown.set(true);
    change(&root, &mut native);
    assert_eq!(renders([&holds], &native), [0]);
    for times in 1..4 {
        native.simulate_mouse_move(ON_THE_ROW, None, Default::default());
        native.run_until_parked();
        assert_eq!(tops_and_opacities_painted_in(red(), &mut native).len(), 1);
        let unlike = native.update(|window, cx| window.unlike_drawn_whole(cx));
        assert_eq!(unlike, [""; 0], "shown {times} times");
        native.simulate_mouse_move(AWAY, None, Default::default());
        native.run_until_parked();
        assert_eq!(tops_and_opacities_painted_in(red(), &mut native).len(), 0);
        let built = renders([&holds], &native);
        change(&row, &mut native);
        change(&root, &mut native);
        assert_eq!(renders([&holds], &native), built, "hidden {times} times");
        let unlike = native.update(|window, cx| window.unlike_drawn_whole(cx));
        assert_eq!(unlike, [""; 0], "hidden {times} times");
    }
}

#[gpui_kit::test]
fn a_hidden_box_first_drawn_under_the_pointer_is_shown_by_the_next_frame(cx: &mut TestAppContext) {
    let holds = piece(cx, |_, _| boxed(10., 10.).bg(red()));
    let strip = || boxed(40., 20.).absolute().top_0().right_0();
    let row = with_a_strip(strip, &holds, &Rc::default(), cx);
    let mut native = open(&row, cx);
    native.update(|window, cx| window.simulate_next_frame(cx));
    native.run_until_parked();
    for color in [green(), red()] {
        assert_eq!(tops_and_opacities_painted_in(color, &mut native).len(), 1);
    }
    let asked = native.update(|window, cx| window.simulate_next_frame(cx));
    assert_eq!(asked, 0);
}

#[gpui_kit::test]
fn a_hidden_box_that_holds_the_only_stop_of_a_scroller_is_shown_with_it(cx: &mut TestAppContext) {
    let [button] = handles(cx);
    let button = button.tab_stop(true);
    let holds = piece(cx, move |_, _| {
        boxed(10., 10.).bg(red()).track_focus(&button)
    });
    let strip = || boxed(40., 20.).absolute().top_0().right_0();
    let row = with_a_strip(strip, &holds, &Rc::default(), cx);
    let handle = ScrollHandle::new();
    let (held, tracks) = (row.clone(), handle.clone());
    let page = piece(cx, move |_, _| {
        let page = div().id("page").size_full().overflow_y_scroll();
        let page = page.track_scroll(&tracks).scroll_by_keys();
        let rows = column().child(boxed(10., 500.));
        page.child(rows.child(held.clone().retained()).child(boxed(10., 3000.)))
    });
    let held = page.clone();
    let root = piece(cx, move |_, _| {
        div().size_full().child(held.clone().retained())
    });
    let mut native = open(&root, cx);
    native.simulate_mouse_move(point(px(5.), px(45.)), None, Default::default());
    for (to, shown) in [(500., true), (450., false), (460., true), (300., false)] {
        handle.set_offset(point(px(0.), px(-to)));
        change(&page, &mut native);
        native.update(|window, cx| window.simulate_next_frame(cx));
        native.run_until_parked();
        let painted = tops_and_opacities_painted_in(red(), &mut native);
        assert_eq!(painted.len(), usize::from(shown), "at {to}");
        let asked = native.update(|window, cx| window.simulate_next_frame(cx));
        assert_eq!(asked, 0, "at {to}");
        let unlike = native.update(|window, cx| window.unlike_drawn_whole(cx));
        assert_eq!(unlike, [""; 0], "at {to}");
    }
}

#[gpui_kit::test]
fn a_hidden_box_is_laid_out_by_what_it_holds_where_it_has_no_size_or_takes_room(
    cx: &mut TestAppContext,
) {
    let strips: [fn() -> gpui_kit::Div; 3] = [
        || div().absolute().top_0().right_0(),
        || div().absolute().top_0().right_0().w(px(40.)),
        || boxed(40., 20.),
    ];
    for strip in strips {
        let holds = piece(cx, |_, _| boxed(10., 10.).bg(red()));
        let row = with_a_strip(strip, &holds, &Rc::default(), cx);
        let mut native = open(&row, cx);
        native.simulate_mouse_move(AWAY, None, Default::default());
        change(&row, &mut native);
        assert_ne!(renders([&holds], &native), [0]);
    }
}

#[gpui_kit::test]
fn a_hidden_box_keeps_what_has_the_keys(cx: &mut TestAppContext) {
    let [handle] = handles(cx);
    let holds = keyed(&handle, cx);
    let keys: Rc<Cell<usize>> = Rc::default();
    let strip = || boxed(40., 20.).absolute().top_0().right_0();
    let row = with_a_strip(strip, &holds, &keys, cx);
    let mut native = open(&row, cx);
    native.update(|window, _| window.activate_window());
    native.simulate_mouse_move(AWAY, None, Default::default());
    native.simulate_mouse_move(ON_THE_ROW, None, Default::default());
    give_the_keys_to(&handle, &mut native);
    native.simulate_mouse_move(AWAY, None, Default::default());
    change(&row, &mut native);
    assert_eq!(tops_and_opacities_painted_in(red(), &mut native).len(), 0);
    native.simulate_keystrokes("a");
    assert_eq!(keys.get(), 1);
}

#[gpui_kit::test]
fn a_moved_view_is_drawn_where_it_stands_before_the_pointer_meets_it(cx: &mut TestAppContext) {
    let pressed: Rc<Cell<Option<Point<Pixels>>>> = Default::default();
    let told = pressed.clone();
    let hears = piece(cx, move |_, _| {
        let told = told.clone();
        let hears = canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                window.on_mouse_event(move |event: &MouseDownEvent, phase, _, _| {
                    if phase.bubble() && bounds.contains(&event.position) {
                        told.set(Some(event.position - bounds.origin));
                    }
                })
            },
        );
        boxed(100., 20.).child(hears.moving_along().size_full())
    });
    let held = hears.clone();
    let row = piece(cx, move |_, _| {
        let row = boxed(100., 20.).id("row").bg(red());
        row.hover(|style| style.bg(green()))
            .child(held.clone().retained())
    });
    let scrolls = Scrolls::over(&row, cx);
    let mut native = open(&scrolls.root, cx);
    let at = point(px(10.), px(255.));
    let away = point(px(300.), px(10.));
    for (from, to, is_there) in [(200., 250., true), (250., 200., false)] {
        native.simulate_mouse_move(away, None, Default::default());
        scrolls.to(from, &mut native);
        let before = renders([&row, &hears], &native);
        scrolls.to(to, &mut native);
        assert_eq!(renders([&row, &hears], &native), before, "{to}");
        native.simulate_mouse_move(at, None, Default::default());
        native.simulate_mouse_down(at, MouseButton::Left, Default::default());
        native.simulate_mouse_up(at, MouseButton::Left, Default::default());
        let within = is_there.then(|| point(px(10.), px(5.)));
        assert_eq!(pressed.take(), within, "scrolled to {to}");
        let hovered = tops_and_opacities_painted_in(green(), &mut native);
        assert_eq!(hovered.len(), usize::from(is_there), "scrolled to {to}");
    }
}

#[gpui_kit::test]
fn a_moved_view_is_not_drawn_for_a_pointer_that_something_else_holds(cx: &mut TestAppContext) {
    let moves: Rc<Cell<usize>> = Rc::default();
    let told = moves.clone();
    let row = piece(cx, move |_, _| {
        let told = told.clone();
        let row = boxed(100., 20.).id("row");
        row.on_mouse_move(move |_, _, _| told.set(told.get() + 1))
    });
    let is_held: Rc<Cell<bool>> = Rc::default();
    let holds = is_held.clone();
    let grip = piece(cx, move |_, _| {
        let holds = holds.clone();
        let grip = canvas(
            move |bounds, window, _| {
                let grip = window.insert_hitbox(bounds, HitboxBehavior::Normal);
                if holds.get() {
                    window.capture_pointer(grip.id);
                }
            },
            |_, _, _, _| {},
        );
        boxed(20., 20.).child(grip.size_full())
    });
    let scrolls = Scrolls::over(&row, cx);
    let (scrolled, held) = (scrolls.root.clone(), grip.clone());
    let root = piece(cx, move |_, _| {
        let corner = div().absolute().top_0().right_0();
        let window = div().relative().size_full().child(scrolled.clone());
        window.child(corner.child(held.clone().retained()))
    });
    let mut native = open(&root, cx);
    let (on_the_grip, on_the_row) = (point(px(390.), px(10.)), point(px(10.), px(255.)));
    native.simulate_mouse_move(on_the_grip, None, Default::default());
    native.simulate_mouse_down(on_the_grip, MouseButton::Left, Default::default());
    is_held.set(true);
    change(&grip, &mut native);
    scrolls.to(200., &mut native);
    scrolls.to(250., &mut native);
    let [before] = renders([&row], &native);
    native.simulate_mouse_move(on_the_row, MouseButton::Left, Default::default());
    assert_eq!((renders([&row], &native), moves.get()), ([before], 0));
    is_held.set(false);
    native.simulate_mouse_up(on_the_row, MouseButton::Left, Default::default());
    native.simulate_mouse_move(on_the_row, None, Default::default());
    assert_eq!((renders([&row], &native), moves.get()), ([before + 1], 1));
}

#[gpui_kit::test]
fn a_drag_is_told_where_a_scroll_has_each_view(cx: &mut TestAppContext) {
    let told: Rc<Cell<Option<Bounds<Pixels>>>> = Default::default();
    let hears = told.clone();
    let row = piece(cx, move |_, _| {
        let hears = hears.clone();
        let row = boxed(100., 20.).id("row");
        row.on_drag_move(move |event: &DragMoveEvent<()>, _, _| hears.set(Some(event.bounds)))
    });
    let scrolls = Scrolls::over(&row, cx);
    let held = scrolls.root.clone();
    let root = piece(cx, move |_, _| {
        let dragged = boxed(20., 20.).id("dragged").absolute().top_0().right_0();
        let dragged = dragged.on_drag((), |_, _, _, cx| {
            cx.new(|_| Piece {
                renders: 0,
                draw: Rc::new(|_, _| div().into_any_element()),
            })
        });
        let window = div().relative().size_full();
        window.child(held.clone()).child(dragged)
    });
    let mut native = open(&root, cx);
    scrolls.to(200., &mut native);
    let before = renders([&row], &native);
    scrolls.to(250., &mut native);
    assert_eq!(renders([&row], &native), before, "it stays in sight");
    let [from, on, further] = [(390., 10.), (380., 40.), (370., 60.)];
    let at = |(x, y): (f32, f32)| point(px(x), px(y));
    native.simulate_mouse_move(at(from), None, Default::default());
    native.simulate_mouse_down(at(from), MouseButton::Left, Default::default());
    native.simulate_mouse_move(at(on), MouseButton::Left, Default::default());
    native.simulate_mouse_move(at(further), MouseButton::Left, Default::default());
    assert_eq!(told.get().map(|bounds| bounds.top()), Some(px(250.)));
}

#[gpui_kit::test]
fn a_view_in_sight_draws_on_each_scroll_while_a_place_in_it_is_gone_by(cx: &mut TestAppContext) {
    for moves_along in [false, true] {
        let row = piece(cx, move |_, _| {
            let held = canvas(|_, _, _| {}, |_, _, _, _| {});
            let held = match moves_along {
                true => held.moving_along(),
                false => held,
            };
            boxed(100., 20.).child(held.size_full())
        });
        let scrolls = Scrolls::over(&row, cx);
        let mut native = open(&scrolls.root, cx);
        let selects = Rc::new(Cell::new(false));
        let lasts = selects.clone();
        native.update(|window, _| window.draw_in_place_while(move |_| lasts.get()));
        scrolls.to(200., &mut native);
        for (goes_by_all, tos) in [
            (false, [210., 230.]),
            (true, [250., 240.]),
            (false, [220., 200.]),
        ] {
            selects.set(goes_by_all);
            let [before] = renders([&row], &native);
            for to in tos {
                scrolls.to(to, &mut native);
            }
            let [after] = renders([&row], &native);
            let each = goes_by_all || !moves_along;
            let drawn = if each { 2 } else { 0 };
            assert_eq!(after - before, drawn, "{moves_along}, {goes_by_all}");
        }
    }
}

#[gpui_kit::test]
fn a_moved_view_that_changes_is_drawn_alone_where_it_stands(cx: &mut TestAppContext) {
    let colours = [Rc::new(Cell::new(red())), Rc::new(Cell::new(blue()))];
    let [around, within] = colours.clone();
    let square = piece(cx, move |_, _| boxed(10., 10.).bg(within.get()));
    let held = square.clone();
    let row = piece(cx, move |_, _| {
        boxed(100., 20.)
            .bg(around.get())
            .child(held.clone().retained())
    });
    let scrolls = Scrolls::over(&row, cx);
    let mut native = open(&scrolls.root, cx);
    for (changes, colour) in [(&row, &colours[0]), (&square, &colours[1])] {
        scrolls.to(200., &mut native);
        scrolls.to(250., &mut native);
        let before = renders([&scrolls.root], &native);
        colour.set(green());
        change(changes, &mut native);
        assert_eq!(renders([&scrolls.root], &native), before);
        let tops = tops_and_opacities_painted_in(green(), &mut native);
        assert_eq!(tops, [(250., 1.)], "drawn alone");
        let drawn = renders([&row, &square], &native);
        for (to, top) in [(250., 250.), (230., 270.)] {
            scrolls.to(to, &mut native);
            let tops = tops_and_opacities_painted_in(green(), &mut native);
            assert_eq!(tops, [(top, 1.)], "scrolled to {to}");
            assert_eq!(renders([&row, &square], &native), drawn, "{to}");
        }
        let unlike = native.update(|window, cx| window.unlike_drawn_whole(cx));
        assert_eq!(unlike, [""; 0]);
        colour.set(black());
        change(changes, &mut native);
    }
}

#[gpui_kit::test]
fn a_view_out_of_sight_draws_as_it_changes_and_not_as_it_moved_or_less_shows_it(
    cx: &mut TestAppContext,
) {
    let row = piece(cx, |_, _| boxed(100., 20.).bg(red()));
    let scrolls = Scrolls::over(&row, cx);
    let mut native = open(&scrolls.root, cx);
    scrolls.to(10., &mut native);
    assert_eq!(renders([&row], &native), [1]);
    scrolls.above.set(520.);
    scrolls.to(20., &mut native);
    assert_eq!(renders([&row], &native), [1], "it is laid elsewhere");
    scrolls.height.set(380.);
    scrolls.to(30., &mut native);
    assert_eq!(renders([&row], &native), [1], "less of the window shows it");
    change(&row, &mut native);
    assert_eq!(renders([&row], &native), [2], "it changed");
}

#[gpui_kit::test]
fn a_view_out_of_sight_draws_while_a_hitbox_of_it_is_in_sight(cx: &mut TestAppContext) {
    let row = piece(cx, |_, _| {
        let handle = canvas(
            |bounds, window, _| {
                let over = point(px(0.), px(30.));
                let reached = Bounds::new(bounds.origin - over, bounds.size);
                window.insert_hitbox(reached, HitboxBehavior::Normal)
            },
            |_, _, _, _| {},
        );
        boxed(100., 20.).child(handle.size_full())
    });
    let scrolls = Scrolls::over(&row, cx);
    let mut native = open(&scrolls.root, cx);
    for (to, drawn, why) in [
        (60., 1, "its hitbox stays out of sight"),
        (80., 2, "its hitbox is in sight"),
        (85., 3, "its hitbox moves in sight"),
        (60., 4, "its hitbox has just left"),
        (50., 4, "it stays away"),
    ] {
        scrolls.to(to, &mut native);
        assert_eq!(renders([&row], &native), [drawn], "{to}: {why}");
    }
}

#[gpui_kit::test]
fn a_view_out_of_sight_draws_while_letters_that_hang_out_of_it_are_in_sight(
    cx: &mut TestAppContext,
) {
    let row = piece(cx, |_, _| {
        let hangs = div().absolute().bottom_0().text_size(px(20.));
        boxed(500., 20.)
            .relative()
            .child(hangs.line_height(px(4.)).child("ada"))
    });
    let scrolls = Scrolls::over(&row, cx);
    let mut native = open(&scrolls.root, cx);
    for (to, drawn, why) in [
        (
            560.,
            2,
            "it passed through sight, and its letters are above the view",
        ),
        (535., 2, "they stay above it"),
        (523., 3, "they hang into the view, and the row does not"),
    ] {
        scrolls.to(to, &mut native);
        assert_eq!(renders([&row], &native), [drawn], "{to}: {why}");
    }
}

#[gpui_kit::test]
fn a_view_out_of_sight_draws_when_the_keys_come_to_it_or_leave(cx: &mut TestAppContext) {
    let [around, within] = handles(cx);
    let square = keyed(&within, cx);
    let (held, handle) = (square.clone(), around.clone());
    let row = piece(cx, move |window, _| {
        let color = if handle.is_focused(window) {
            green()
        } else {
            black()
        };
        boxed(100., 20.)
            .bg(color)
            .track_focus(&handle)
            .child(held.clone().retained())
    });
    let scrolls = Scrolls::over(&row, cx);
    let mut native = open(&scrolls.root, cx);
    for (to, handle, drawn, why) in [
        (10., &around, [2, 1], "the keys came to it"),
        (20., &within, [3, 2], "they went to the view in it"),
        (30., &around, [4, 3], "they came back"),
    ] {
        scrolls.to(to, &mut native);
        give_the_keys_to(handle, &mut native);
        assert_eq!(renders([&row, &square], &native), drawn, "{to}: {why}");
    }
}

#[gpui_kit::test]
fn what_a_view_out_of_sight_deferred_goes_where_a_scroll_takes_it(cx: &mut TestAppContext) {
    let row = piece(cx, |_, _| {
        let over = div().absolute().top(px(-200.)).size(px(10.)).bg(blue());
        boxed(100., 20.).relative().child(deferred(over))
    });
    let scrolls = Scrolls::over(&row, cx);
    let mut native = open(&scrolls.root, cx);
    for to in [0., 10., 30.] {
        scrolls.to(to, &mut native);
        let tops = tops_and_opacities_painted_in(blue(), &mut native);
        assert_eq!(tops, [(300. - to, 1.)]);
    }
}

fn tops_told(native: &mut VisualTestContext) -> Vec<(String, f64)> {
    let (json, scale) = native.update(|window, _| {
        let json = window.debug_a11y_tree_json().expect("a tree");
        (json, f64::from(window.scale_factor()))
    });
    let tree: serde_json::Value = serde_json::from_str(&json).unwrap();
    let nodes = tree["nodes"].as_object().unwrap().values();
    let mut told: Vec<_> = nodes
        .filter_map(|node| {
            let role = node["aria"]["role"].as_str()?.to_owned();
            Some((role, node["bounds"][1].as_f64()? / scale))
        })
        .filter(|(role, _)| role.starts_with("List"))
        .collect();
    told.sort_by(|one, other| one.0.cmp(&other.0));
    told
}

#[gpui_kit::test]
fn a_reader_is_told_where_a_scroll_has_what_was_not_drawn(cx: &mut TestAppContext) {
    let row = piece(cx, |_, _| boxed(100., 20.).id("row").role(Role::ListItem));
    let held = row.clone();
    let list = piece(cx, move |_, _| {
        let above = boxed(10., 40.);
        let list = column().id("list").role(Role::List);
        list.child(above).child(held.clone().retained())
    });
    let scrolls = Scrolls::over(&list, cx);
    let mut native = open(&scrolls.root, cx);
    native.update(|window, _| window.simulate_a11y());
    native.run_until_parked();
    let before = renders([&row], &native);
    for (to, list_changes) in [
        (10., false),
        (25., false),
        (25., true),
        (30., true),
        (42., false),
        (10., true),
        (0., false),
        (0., true),
    ] {
        if list_changes {
            list.update(&mut native, |_, cx| cx.notify());
        }
        scrolls.to(to, &mut native);
        let at = 500. - f64::from(to);
        let expected = [("List".to_owned(), at), ("ListItem".to_owned(), at + 40.)];
        assert_eq!(tops_told(&mut native), expected, "at {to}, {list_changes}");
    }
    assert_eq!(renders([&row], &native), before);
}

#[gpui_kit::test]
fn a_view_with_no_area_that_goes_by_what_is_in_sight_draws_once_it_is(cx: &mut TestAppContext) {
    let row = piece(cx, |_, _| {
        let asks = canvas(
            |_, window, _| {
                window.content_mask();
            },
            |_, _, _, _| {},
        );
        boxed(100., 0.).child(asks.moving_along().size_full())
    });
    let scrolls = Scrolls::over(&row, cx);
    let mut native = open(&scrolls.root, cx);
    for (to, drawn, why) in [
        (60., 1, "it stays out of sight"),
        (150., 2, "it is in sight"),
        (60., 3, "it has just left"),
        (50., 3, "it stays away"),
        (1000., 4, "it passed through sight"),
        (1100., 4, "it stays away on the other side"),
    ] {
        scrolls.to(to, &mut native);
        assert_eq!(renders([&row], &native), [drawn], "{to}: {why}");
    }
}

type Kept = Rc<Cell<Option<DrawnBounds>>>;

fn keeps_its_place(at: &Kept) -> gpui_kit::Div {
    let at = at.clone();
    let keeps = canvas(
        move |bounds, window, _| at.set(Some(window.drawn_bounds(bounds))),
        |_, _, _, _| {},
    );
    boxed(100., 20.).child(keeps.size_full())
}

#[gpui_kit::test]
fn a_place_kept_from_a_drawing_tells_where_a_scroll_has_it_now(cx: &mut TestAppContext) {
    let kept: [Kept; 2] = Default::default();
    let [in_the_row, in_the_list] = kept.clone();
    let row = piece(cx, move |_, _| keeps_its_place(&in_the_row));
    let held = row.clone();
    let list = piece(cx, move |_, _| {
        column()
            .child(held.clone().retained())
            .child(keeps_its_place(&in_the_list))
    });
    let scrolls = Scrolls::over(&list, cx);
    let tops = {
        let kept = kept.clone();
        move |window: &Window| {
            kept.each_ref()
                .map(|at| at.get().unwrap().now(window).top())
        }
    };
    let as_it_draws: Rc<Cell<_>> = Default::default();
    let root = {
        let (told, asks, scrolls) = (as_it_draws.clone(), tops.clone(), scrolls.root.clone());
        piece(cx, move |_, _| {
            let (told, asks) = (told.clone(), asks.clone());
            let after = canvas(move |_, window, _| told.set(asks(window)), |_, _, _, _| {});
            div().size_full().child(scrolls.clone()).child(after)
        })
    };
    let mut native = open(&root, cx);
    let before = renders([&row], &native);
    for (to, list_changes) in [
        (10., false),
        (25., false),
        (25., true),
        (30., true),
        (42., false),
        (10., true),
        (0., false),
        (0., true),
    ] {
        if list_changes {
            list.update(&mut native, |_, cx| cx.notify());
        }
        scrolls.to(to, &mut native);
        let expected = [500. - to, 520. - to].map(px);
        let shown = native.update(|window, _| tops(window));
        assert_eq!(shown, expected, "at {to}, {list_changes}");
        assert_eq!(
            as_it_draws.get(),
            expected,
            "at {to}, as the frame is drawn"
        );
    }
    assert_eq!(renders([&row], &native), before);
}

#[gpui_kit::test]
fn a_scroller_taken_along_out_of_sight_says_where_it_stands(cx: &mut TestAppContext) {
    let scroller = ScrollHandle::new();
    let listed = ListState::new(1, ListAlignment::Top, px(0.));
    let (tracks, shown) = (scroller.clone(), listed.clone());
    let row = piece(cx, move |_, _| {
        let holds = boxed(100., 20.).id("holds").overflow_y_scroll();
        let holds = holds.track_scroll(&tracks).child(boxed(10., 60.));
        let item = |_, _: &mut Window, _: &mut App| boxed(10., 20.).into_any_element();
        let list = gpui_kit::list(shown.clone(), item).w(px(100.)).h(px(20.));
        column().child(holds).child(list)
    });
    let scrolls = Scrolls::over(&row, cx);
    let mut native = open(&scrolls.root, cx);
    let drawn = renders([&row], &native);
    for to in [20., 60.] {
        scrolls.to(to, &mut native);
        assert_eq!(renders([&row], &native), drawn, "at {to} it is not drawn");
        let scroller = [Some(scroller.bounds()), scroller.bounds_for_item(0)];
        let list = [Some(listed.viewport_bounds()), listed.bounds_for_item(0)];
        for (tops, stands) in [(scroller, 500. - to), (list, 520. - to)] {
            let tops = tops.map(|at| at.expect("drawn").top());
            assert_eq!(tops, [px(stands); 2], "at {to}");
        }
    }
}

#[gpui_kit::test]
fn a_place_kept_from_a_view_drawn_alone_after_a_scroll_is_where_it_stands(cx: &mut TestAppContext) {
    let kept: Kept = Default::default();
    let at = kept.clone();
    let row = piece(cx, move |_, _| keeps_its_place(&at));
    let scrolls = Scrolls::over(&row, cx);
    let mut native = open(&scrolls.root, cx);
    for to in [20., 60., 200.] {
        scrolls.to(to, &mut native);
        let before = renders([&scrolls.root], &native);
        change(&row, &mut native);
        assert_eq!(renders([&scrolls.root], &native), before, "drawn alone");
        let now = native.update(|window, _| kept.get().expect("drawn").now(window));
        assert_eq!(now.top(), px(500. - to), "at {to}");
    }
}

#[gpui_kit::test]
fn a_drag_whose_press_was_scrolled_away_begins_from_where_the_view_is_now(cx: &mut TestAppContext) {
    let held: Rc<Cell<Option<Point<Pixels>>>> = Default::default();
    let told = held.clone();
    let row = piece(cx, move |_, _| {
        let told = told.clone();
        let dragged = boxed(100., 20.).id("row");
        dragged.on_drag((), move |_, at, _, cx| {
            told.set(Some(at));
            cx.new(|_| Piece {
                renders: 0,
                draw: Rc::new(|_, _| div().into_any_element()),
            })
        })
    });
    let scrolls = Scrolls::over(&row, cx);
    let mut native = open(&scrolls.root, cx);
    scrolls.to(300., &mut native);
    let pressed = point(px(10.), px(205.));
    native.simulate_mouse_move(pressed, None, Default::default());
    native.simulate_mouse_down(pressed, MouseButton::Left, Default::default());
    scrolls.to(1000., &mut native);
    let [left] = renders([&row], &native);
    scrolls.to(1100., &mut native);
    assert_eq!(renders([&row], &native), [left], "it is not drawn there");
    let moved = point(px(10.), px(250.));
    native.simulate_mouse_move(moved, MouseButton::Left, Default::default());
    assert_eq!(held.get(), Some(point(px(10.), px(850.))));
}

#[gpui_kit::test]
fn a_scroller_is_a_stop_only_while_none_came_to_a_view_in_it(cx: &mut TestAppContext) {
    let [button] = handles(cx);
    let has_a_stop = Rc::new(Cell::new(false));
    let (has, handle) = (has_a_stop.clone(), button.clone());
    let row = piece(cx, move |_, _| {
        let row = boxed(40., 20.).id("row");
        match has.get() {
            true => row.track_focus(&handle.clone().tab_stop(true)),
            false => row,
        }
    });
    let held = row.clone();
    let root = piece(cx, move |_, _| {
        let scroller = div().id("scroller").h(px(100.)).overflow_y_scroll();
        let scroller = scroller.child(held.clone().retained());
        scroller.child(boxed(40., 300.)).scroll_by_keys()
    });
    let mut native = open(&root, cx);
    let before = renders([&root], &native);
    change(&row, &mut native);
    assert_eq!(renders([&root], &native), before);
    for has in [true, false] {
        has_a_stop.set(has);
        change(&row, &mut native);
        let (button_has_them, anything_has) = native.update(|window, cx| {
            window.focus_prev(cx);
            (button.is_focused(window), window.focused(cx).is_some())
        });
        assert_eq!((button_has_them, anything_has), (has, true));
        native.update(|window, cx| window.blur(cx));
        native.run_until_parked();
    }
}

/// A page that holds a scroller and a section with `row` in it, the section in the scroller or beside
/// it. Answers the page, the scroller's view and the section.
fn beside_or_in_a_scroller(
    row: &Entity<Piece>,
    is_in_it: bool,
    scrolls: fn(Stateful<gpui_kit::Div>) -> Stateful<gpui_kit::Div>,
    cx: &mut TestAppContext,
) -> [Entity<Piece>; 3] {
    let held = row.clone();
    let section = piece(cx, move |_, _| column().child(held.clone().retained()));
    let held = section.clone();
    let scroller = piece(cx, move |_, _| {
        let scroller = div().id("scroller").h(px(100.)).overflow_y_scroll();
        let section = is_in_it.then(|| held.clone().retained());
        scrolls(scroller.child(boxed(40., 300.)).children(section))
    });
    let held = (section.clone(), scroller.clone());
    let page = piece(cx, move |_, _| {
        let section = (!is_in_it).then(|| held.0.clone().retained());
        column().children(section).child(held.1.clone().retained())
    });
    [page, scroller, section]
}

fn is_drawn_as_a_whole_window_is(native: &mut VisualTestContext) {
    let unlike = native.update(|window, cx| window.unlike_drawn_whole(cx));
    assert_eq!(unlike, [""; 0]);
}

/// How often each view renders as `row` changes, and what the draw gave up.
fn rendered_for<const N: usize>(
    row: &Entity<Piece>,
    views: [&Entity<Piece>; N],
    native: &mut VisualTestContext,
) -> ([usize; N], Vec<GaveUp>) {
    let before = renders(views, native);
    drawn();
    change(row, native);
    let after = renders(views, native);
    let given_up = drawn().into_iter().flat_map(|told| told.given_up);
    let rendered = std::array::from_fn(|view| after[view] - before[view]);
    (rendered, given_up.collect())
}

#[gpui_kit::test]
fn a_stop_that_comes_or_goes_draws_no_more_than_the_scroller_it_is_in(cx: &mut TestAppContext) {
    for in_the_scroller in [false, true] {
        let [button] = handles(cx);
        let has_a_stop = Rc::new(Cell::new(false));
        let has = has_a_stop.clone();
        let row = piece(cx, move |_, _| {
            let row = boxed(40., 20.).id("row");
            match has.get() {
                true => row.track_focus(&button.clone().tab_stop(true)),
                false => row,
            }
        });
        let views = beside_or_in_a_scroller(
            &row,
            in_the_scroller,
            |scroller| scroller.scroll_by_keys(),
            cx,
        );
        let [page, scroller, section] = &views;
        let mut native = open(page, cx);
        native.update(|_, cx| listen(cx));
        for has in [true, false] {
            has_a_stop.set(has);
            let (rendered, given_up) = rendered_for(&row, [page, scroller, section], &mut native);
            let around = usize::from(in_the_scroller);
            assert_eq!(rendered, [0, around, around], "holds a stop: {has}");
            assert_eq!(given_up, vec![GaveUp::Stops; around]);
        }
    }
}

#[gpui_kit::test]
fn what_asks_to_be_seen_draws_no_more_than_the_scroller_it_is_in(cx: &mut TestAppContext) {
    for in_the_scroller in [false, true] {
        let [control] = handles(cx);
        let comes = Rc::new(Cell::new(false));
        let (come, handle) = (comes.clone(), control.clone());
        let row = piece(cx, move |_, _| {
            let row = boxed(40., 20.).id("row");
            match come.get() {
                true => row.track_focus(&handle).seen_by_keys(),
                false => row,
            }
        });
        let shows = |scroller: Stateful<gpui_kit::Div>| scroller.shows_what_keys_reach();
        let views = beside_or_in_a_scroller(&row, in_the_scroller, shows, cx);
        let [page, scroller, section] = &views;
        let mut native = open(page, cx);
        native.update(|window, cx| {
            listen(cx);
            window.focus(&control, cx);
        });
        native.simulate_keystrokes("shift");

        comes.set(true);
        let (rendered, given_up) = rendered_for(&row, [page, scroller, section], &mut native);
        let around = usize::from(in_the_scroller);
        assert_eq!(rendered, [0, around, around], "in it: {in_the_scroller}");
        assert_eq!(given_up, vec![GaveUp::Seen; around]);
        native.update(|window, cx| window.simulate_next_frame(cx));
        native.run_until_parked();
        is_drawn_as_a_whole_window_is(&mut native);
    }
}

#[gpui_kit::test]
fn what_a_reader_is_told_anew_draws_no_more_than_the_view_with_the_node_around_it(
    cx: &mut TestAppContext,
) {
    let has_two = Rc::new(Cell::new(false));
    let has = has_two.clone();
    let row = piece(cx, move |_, _| {
        let told = |id: &'static str| boxed(10., 5.).id(id).role(Role::ListItem);
        let other = has.get().then(|| told("other"));
        boxed(40., 20.).child(told("one")).children(other)
    });
    let held = row.clone();
    let section = piece(cx, move |_, _| column().child(held.clone().retained()));
    let held = section.clone();
    let list = piece(cx, move |_, _| {
        let list = column().id("list").role(Role::List);
        list.child(held.clone().retained())
    });
    let held = list.clone();
    let page = piece(cx, move |_, _| column().child(held.clone().retained()));
    let mut native = open(&page, cx);
    native.update(|window, cx| {
        window.simulate_a11y();
        listen(cx);
    });
    native.run_until_parked();
    for two in [true, false] {
        has_two.set(two);
        let (rendered, given_up) = rendered_for(&row, [&page, &list, &section], &mut native);
        assert_eq!(rendered, [0, 1, 1], "has two: {two}");
        assert_eq!(given_up, [GaveUp::ReadAloud]);
        let told = roles_within_roles(&mut native);
        assert_eq!(told.len(), 2 + usize::from(two));
        is_drawn_as_a_whole_window_is(&mut native);
    }
}

#[gpui_kit::test]
fn what_leaves_a_view_drawn_alone_leaves_no_state_behind(cx: &mut TestAppContext) {
    let holds = Rc::new(Cell::new(true));
    let has = holds.clone();
    let row = piece(cx, move |_, _| {
        let within = has.get().then(|| boxed(10., 10.).id("within"));
        boxed(40., 20.).id("row").children(within)
    });
    let held = row.clone();
    let section = piece(cx, move |_, _| column().child(held.clone().retained()));
    let held = section.clone();
    let page = piece(cx, move |_, _| column().child(held.clone().retained()));
    let mut native = open(&page, cx);
    native.update(|_, cx| listen(cx));
    holds.set(false);
    let (rendered, given_up) = rendered_for(&row, [&page, &section], &mut native);
    assert_eq!((rendered, given_up), ([0, 0], Vec::new()));
    is_drawn_as_a_whole_window_is(&mut native);
}

/// A list keeps to its last row as one comes, while what stands under it takes less room. Drawn alone
/// the list has its first row no longer, and in the room it then gets it has that one again. The row
/// is drawn for the room, and the button in it only came back. Which of the two is drawn first goes
/// by their numbers.
#[gpui_kit::test]
fn a_row_that_leaves_a_list_and_is_back_in_the_same_draw_is_drawn_anew(cx: &mut TestAppContext) {
    let mut left_and_was_back = false;
    for made_between in 0..8 {
        let pressed = Rc::<Cell<Option<usize>>>::default();
        let buttons: [_; 4] = std::array::from_fn(|nth| {
            let pressed = pressed.clone();
            piece(cx, move |_, _| {
                let pressed = pressed.clone();
                let button = boxed(50., 20.).id("button").bg(red());
                button.on_mouse_down(MouseButton::Left, move |_, _, _| pressed.set(Some(nth)))
            })
        });
        let rows = buttons.clone().map(|button| {
            piece(cx, move |_, _| {
                boxed(50., 20.).child(button.clone().retained())
            })
        });
        let state = ListState::new(3, ListAlignment::Bottom, px(0.));
        let (held, shown) = (rows.clone(), state.clone());
        let list = piece(cx, move |_, _| {
            let held = held.clone();
            let row = move |nth: usize, _: &mut Window, _: &mut App| {
                held[nth].clone().retained().into_any_element()
            };
            gpui_kit::list(shown.clone(), row).size_full()
        });
        let _between: Vec<_> = (0..made_between).map(|_| piece(cx, |_, _| div())).collect();
        let height = Rc::new(Cell::new(40.));
        let high = height.clone();
        let under = piece(cx, move |_, _| boxed(50., high.get()));
        let held = (list.clone(), under.clone());
        let page = piece(cx, move |_, _| {
            let filled = div().flex_1().w_full().min_h_0().style().clone();
            let list = AnyView::from(held.0.clone()).cached(filled);
            let page = column().size_full().child(list);
            page.child(held.1.clone().retained())
        });
        let held = page.clone();
        let root = piece(cx, move |_, _| {
            div().child(AnyView::from(held.clone()).cached(sized(200., 100.)))
        });
        let mut native = open(&root, cx);
        native.update(|_, cx| listen(cx));
        let before = renders([&root, &page, &list], &native);
        drawn();
        state.splice(3..3, 1);
        height.set(20.);
        change_at_once(&[&list, &under], &mut native);
        let after = renders([&root, &page, &list], &native);
        let given_up = drawn().into_iter().flat_map(|told| told.given_up);
        assert_eq!(
            given_up.collect::<Vec<_>>(),
            [GaveUp::Moved],
            "what stands under the list does not fit where it stood, and nothing else"
        );
        let [root_drawn, page_drawn, list_drawn] =
            std::array::from_fn(|view| after[view] - before[view]);
        assert_eq!([root_drawn, page_drawn], [0, 1], "the page is drawn alone");
        left_and_was_back |= list_drawn == 2;
        for nth in 0..buttons.len() {
            let at = point(px(5.), px(nth as f32 * 20. + 10.));
            native.simulate_mouse_down(at, MouseButton::Left, Default::default());
            native.simulate_mouse_up(at, MouseButton::Left, Default::default());
            assert_eq!(
                pressed.take(),
                Some(nth),
                "{made_between} made between them"
            );
        }
        is_drawn_as_a_whole_window_is(&mut native);
    }
    assert!(
        left_and_was_back,
        "the list took its place before what is under it was drawn"
    );
}

/// One that shows a hover, and `N` kept views over all of it that each cover it or not. Answers the
/// page, the section they all lie in, the one under them and those over it.
fn one_under<const N: usize>(
    covers: &[Rc<Cell<bool>>; N],
    cx: &mut TestAppContext,
) -> ([Entity<Piece>; 3], [Entity<Piece>; N]) {
    let ([under, _], _) = one_that_is_covered(cx);
    let over = covers.clone().map(|covers| {
        piece(cx, move |_, _| {
            let cover = covers.get().then(|| boxed(50., 50.).occlude());
            let over = boxed(50., 50.).absolute().top_0().left_0();
            over.children(cover)
        })
    });
    let held = (under.clone(), over.clone());
    let section = piece(cx, move |_, _| {
        let under = AnyView::from(held.0.clone()).cached(sized(50., 50.));
        let over = held.1.iter().map(|over| over.clone().retained());
        div().relative().child(under).children(over)
    });
    let held = section.clone();
    let page = piece(cx, move |_, _| column().child(held.clone().retained()));
    ([page, section, under], over)
}

#[gpui_kit::test]
fn what_the_pointer_leaves_beside_a_view_drawn_alone_is_drawn_after_it_and_nothing_around_them(
    cx: &mut TestAppContext,
) {
    let covers = [Rc::new(Cell::new(false))];
    let ([page, section, under], [over]) = one_under(&covers, cx);
    let mut native = open(&page, cx);
    native.update(|_, cx| listen(cx));
    native.simulate_mouse_move(point(px(20.), px(20.)), None, Default::default());
    native.run_until_parked();
    for is_covered in [true, false] {
        covers[0].set(is_covered);
        let views = [&page, &section, &over, &under];
        let (rendered, given_up) = rendered_for(&over, views, &mut native);
        assert_eq!(rendered, [0, 0, 1, 1], "covered: {is_covered}");
        assert!(given_up.is_empty(), "{given_up:?}");
        let hovered = tops_and_opacities_painted_in(red(), &mut native).len();
        assert_eq!(hovered, usize::from(!is_covered));
        is_drawn_as_a_whole_window_is(&mut native);
    }
}

#[gpui_kit::test]
fn what_lies_in_no_view_that_keeps_its_drawing_stands_as_a_view_drawn_alone_covers_it(
    cx: &mut TestAppContext,
) {
    covers_a_bar(|bar| bar, None, cx);
}

#[gpui_kit::test]
fn what_lies_in_no_view_that_keeps_its_drawing_and_goes_by_the_pointer_is_drawn_as_one_covers_it(
    cx: &mut TestAppContext,
) {
    let goes_by_the_pointer = |bar: Stateful<gpui_kit::Div>| bar.hover(|style| style.bg(red()));
    covers_a_bar(goes_by_the_pointer, Some(Whole::Unkept), cx);
}

fn covers_a_bar(
    drawn_as: fn(Stateful<gpui_kit::Div>) -> Stateful<gpui_kit::Div>,
    whole: Option<Whole>,
    cx: &mut TestAppContext,
) {
    let covers = Rc::new(Cell::new(false));
    let is_covering = covers.clone();
    let over = piece(cx, move |_, _| {
        let cover = is_covering.get().then(|| boxed(50., 50.).occlude());
        let over = boxed(50., 50.).absolute().top_0().left_0();
        over.children(cover)
    });
    let held = over.clone();
    let root = piece(cx, move |_, _| {
        let bar = drawn_as(boxed(50., 50.).id("bar").occlude());
        div().relative().child(bar).child(held.clone().retained())
    });
    let mut native = open(&root, cx);
    native.update(|_, cx| listen(cx));
    native.simulate_mouse_move(point(px(20.), px(20.)), None, Default::default());
    native.run_until_parked();
    for is_covered in [true, false] {
        covers.set(is_covered);
        drawn();
        change(&over, &mut native);
        let told = drawn();
        assert_eq!(told[0].whole, whole);
        assert!(told.iter().all(|told| told.given_up.is_empty()));
        let hovered = tops_and_opacities_painted_in(red(), &mut native).len();
        assert_eq!(hovered, usize::from(whole.is_some() && !is_covered));
        is_drawn_as_a_whole_window_is(&mut native);
    }
}

#[gpui_kit::test]
fn a_view_that_one_part_uncovers_and_another_covers_is_drawn_by_where_the_pointer_ends(
    cx: &mut TestAppContext,
) {
    for covers_first in [0, 1] {
        let covers = [0, 1].map(|over| Rc::new(Cell::new(over == covers_first)));
        let ([page, section, under], over) = one_under(&covers, cx);
        let mut native = open(&page, cx);
        native.simulate_mouse_move(point(px(20.), px(20.)), None, Default::default());
        native.run_until_parked();
        let the_other_covers = [covers_first == 1, covers_first == 0];
        for (now, hovered) in [(the_other_covers, 0), ([false, false], 1)] {
            covers.iter().zip(now).for_each(|(one, now)| one.set(now));
            let before = renders([&page, &section, &under], &native);
            native.update(|_, cx| {
                for over in &over {
                    over.update(cx, |_, cx| cx.notify());
                }
            });
            native.run_until_parked();
            let after = renders([&page, &section, &under], &native);
            let rendered: [usize; 3] = std::array::from_fn(|view| after[view] - before[view]);
            assert!(matches!(rendered, [0, 0, 0 | 1]), "{rendered:?}");
            let shown = tops_and_opacities_painted_in(red(), &mut native).len();
            assert_eq!(shown, hovered, "{covers_first} covered first, now {now:?}");
            is_drawn_as_a_whole_window_is(&mut native);
        }
    }
}

#[gpui_kit::test]
fn a_view_that_comes_to_defer_an_element_is_drawn_with_the_window_at_once(cx: &mut TestAppContext) {
    let opens = Rc::new(Cell::new(false));
    let is_open = opens.clone();
    let beside = piece(cx, |_, _| boxed(10., 10.).bg(red()));
    let held = beside.clone();
    let row = piece(cx, move |_, _| {
        let menu = is_open.get().then(|| deferred(boxed(5., 5.).absolute()));
        let row = boxed(40., 20.).relative();
        row.child(held.clone().retained()).children(menu)
    });
    let held = row.clone();
    let section = piece(cx, move |_, _| column().child(held.clone().retained()));
    let held = section.clone();
    let page = piece(cx, move |_, _| column().child(held.clone().retained()));
    let held = page.clone();
    let root = piece(cx, move |_, _| column().child(held.clone().retained()));
    let mut native = open(&root, cx);
    native.update(|_, cx| listen(cx));
    opens.set(true);
    let (rendered, given_up) = rendered_for(&row, [&root, &page, &section], &mut native);
    assert_eq!((rendered, given_up), ([1; 3], vec![GaveUp::OfTheWindow]));
    assert_eq!(renders([&row, &beside], &native), [2, 1]);
    is_drawn_as_a_whole_window_is(&mut native);
}

#[gpui_kit::test]
fn a_control_that_had_the_keys_before_it_was_drawn_is_brought_into_sight(cx: &mut TestAppContext) {
    for is_a_stop in [true, false] {
        let [control] = handles(cx);
        let comes = Rc::new(Cell::new(false));
        let (come, handle) = (comes.clone(), control.clone());
        let row = piece(cx, move |_, _| {
            let row = boxed(40., 20.).id("row");
            match come.get() {
                true => row
                    .track_focus(&handle.clone().tab_stop(is_a_stop))
                    .seen_by_keys(),
                false => row,
            }
        });
        let scrolled = ScrollHandle::new();
        let (held, handle) = (row.clone(), scrolled.clone());
        let root = piece(cx, move |_, _| {
            let scroller = div().id("scroller").h(px(100.)).overflow_y_scroll();
            let scroller = scroller.track_scroll(&handle).shows_what_keys_reach();
            let above = boxed(40., 300.);
            scroller.child(above).child(held.clone().retained())
        });
        let mut native = open(&root, cx);
        native.update(|window, cx| window.focus(&control, cx));
        native.simulate_keystrokes("shift");
        assert_eq!(scrolled.offset().y, px(0.));

        comes.set(true);
        change(&row, &mut native);
        assert_eq!(scrolled.offset().y, px(-220.), "a stop: {is_a_stop}");
    }
}

#[gpui_kit::test]
fn a_font_that_comes_as_a_view_is_drawn_alone_has_the_window_drawn(cx: &mut TestAppContext) {
    for opens_a_menu in [false, true] {
        let comes = Rc::new(Cell::new(false));
        let come = comes.clone();
        let words = piece(cx, move |_, cx| {
            let comes = come.take();
            if comes {
                cx.text_system().add_fonts(Vec::new()).expect("it is taken");
            }
            let menu = (comes && opens_a_menu).then(|| deferred(boxed(5., 5.).absolute()));
            div().child("words").children(menu)
        });
        let held = words.clone();
        let root = piece(cx, move |_, _| {
            column().child("above").child(held.clone().retained())
        });
        let mut native = open(&root, cx);
        let before = renders([&root], &native);
        change(&words, &mut native);
        assert_eq!(renders([&root], &native), before, "no font came");

        comes.set(true);
        change(&words, &mut native);
        assert!(renders([&root], &native) > before, "a font came");
        let unlike = native.update(|window, cx| window.unlike_drawn_whole(cx));
        assert_eq!(unlike, [""; 0]);
    }
}
