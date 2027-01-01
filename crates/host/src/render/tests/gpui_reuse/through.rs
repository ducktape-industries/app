//! What draws of a view that is shown through another transformation: nothing of one whose drawing is
//! the one it would have there.
use super::*;
use gpui_kit::{PaintPose, PathBuilder, PosedExt as _, UnderlineStyle};

/// A root that shows `held` as large and as far off as `shown` says.
struct Shown {
    root: Entity<Piece>,
    by: Rc<Cell<(f32, [f32; 2])>>,
}

/// As large as it was laid out, in its place.
const RESTING: (f32, [f32; 2]) = (1., [0.; 2]);

/// How a view is shown in turn, never at rest. Each scale is a power of two, and so is what lies between
/// any two of them: a float then holds each place whole, and it comes out the same by either way to it.
const STEPS: [(f32, [f32; 2]); 6] = [
    (2., [0.; 2]),
    (2., [-8., 16.]),
    (0.5, [32., 8.]),
    (0.25, [4., 0.]),
    (4., [-64., -32.]),
    (1., [16., 24.]),
];

fn through((scale, by): (f32, [f32; 2])) -> TransformationMatrix {
    TransformationMatrix {
        rotation_scale: [[scale, 0.], [0., scale]],
        translation: by,
    }
}

impl Shown {
    fn of(held: &Entity<Piece>, cx: &mut TestAppContext) -> Self {
        Self::in_a(held, |held| div().child(held), cx)
    }

    /// The same, with what `around` has round it that is shown so too.
    fn in_a(
        held: &Entity<Piece>,
        around: impl Fn(AnyElement) -> gpui_kit::Div + 'static,
        cx: &mut TestAppContext,
    ) -> Self {
        let by = Rc::new(Cell::new(RESTING));
        let (held, told) = (held.clone(), by.clone());
        let root = piece(cx, move |_, _| {
            let shown = told.get();
            around(held.clone().retained().into_any_element()).posed(move |_, _, _| PaintPose {
                transformation: through(shown),
                ..PaintPose::RESTING
            })
        });
        Self { root, by }
    }

    fn at(&self, shown: (f32, [f32; 2]), native: &mut VisualTestContext) {
        self.by.set(shown);
        change(&self.root, native);
    }
}

/// How often each of `views` is drawn as the first of them is shown at each of [`STEPS`] and each
/// frame is as one that is drawn whole there.
fn drawn_at_steps<const N: usize>(
    views: [&Entity<Piece>; N],
    cx: &mut TestAppContext,
) -> [usize; N] {
    let shown = Shown::of(views[0], cx);
    let mut native = open(&shown.root, cx);
    native.simulate_mouse_move(point(px(399.), px(399.)), None, Default::default());
    let mut found = [0; N];
    for (step, next) in STEPS.into_iter().zip(STEPS.into_iter().cycle().skip(1)) {
        let before = renders(views, &native);
        shown.at(step, &mut native);
        shown.at(next, &mut native);
        let after = renders(views, &native);
        for (found, (before, after)) in found.iter_mut().zip(before.into_iter().zip(after)) {
            *found += after - before;
        }
        is_drawn_as_a_whole_window_is(&mut native);
    }
    found
}

#[gpui_kit::test]
fn a_view_is_drawn_once_for_whatever_it_is_shown_through(cx: &mut TestAppContext) {
    assert_eq!(drawn_at_steps([&of_each_kind(cx)], cx), [0]);
}

/// A quad that is cut into strips where it stands, letters that reach through their underline, and a
/// curve, whose tiles hold what is near them at one size alone.
#[gpui_kit::test]
fn what_is_cut_as_it_is_painted_is_as_it_is_painted_there(cx: &mut TestAppContext) {
    let paints = piece(cx, |_, _| {
        let paints = canvas(
            |_, _, _| {},
            |bounds, _, window, _| {
                let quad = fill(bounds, green()).corner_radii(px(4.));
                window.paint_quad(quad.border_widths(px(1.)).border_color(black()));
                let mut arc = PathBuilder::fill();
                arc.move_to(bounds.origin);
                arc.curve_to(bounds.bottom_right(), bounds.top_right());
                arc.close();
                window.paint_path(arc.build().unwrap(), red());
                let style = UnderlineStyle {
                    thickness: px(2.),
                    color: Some(blue()),
                    wavy: false,
                };
                let hangs = [10., 30.].map(|at| bounds.left() + px(at));
                let hangs = hangs.map(|at| at.scale(window.scale_factor()));
                let hangs = [hangs[0]..hangs[1]];
                let (from, width) = (bounds.bottom_left(), bounds.size.width);
                window.paint_underline_with_exclusions(from, width, &style, &hangs);
            },
        );
        let card = boxed(60., 40.).rounded(px(6.)).border_1();
        card.bg(blue()).child(paints.moving_along().size_full())
    });
    assert_eq!(drawn_at_steps([&paints], cx), [0]);
}

/// A view at rest is drawn there, unless the drawing it has is the one made there.
#[gpui_kit::test]
fn a_view_that_comes_to_rest_is_as_it_is_drawn_there(cx: &mut TestAppContext) {
    for (first, drawn) in [(RESTING, 0), (STEPS[0], 1)] {
        let row = of_each_kind(cx);
        let shown = Shown::of(&row, cx);
        shown.by.set(first);
        let mut native = open(&shown.root, cx);
        native.simulate_mouse_move(point(px(399.), px(399.)), None, Default::default());
        let [before] = renders([&row], &native);
        for step in [STEPS[2], STEPS[3], RESTING] {
            shown.at(step, &mut native);
        }
        assert_eq!(renders([&row], &native), [before + drawn], "{first:?}");
        is_drawn_as_a_whole_window_is(&mut native);
    }
}

/// What a transformation shows less of than the window did holds only that, so it is drawn where more
/// of it comes in sight. One that fits what it is shown in is drawn whole, wherever the edge cuts it.
#[gpui_kit::test]
fn a_view_an_edge_cuts_is_drawn_where_it_does_not_fit_what_shows_it(cx: &mut TestAppContext) {
    for (wide, is_drawn) in [(150., false), (900., true)] {
        let row = piece(cx, move |_, _| {
            let within = boxed(10., 10.).bg(green());
            boxed(wide, 30.).bg(red()).child(within)
        });
        let shown = Shown::in_a(&row, |held| div().pl(px(300.)).child(held), cx);
        let mut native = open(&shown.root, cx);
        native.simulate_mouse_move(point(px(10.), px(390.)), None, Default::default());
        for step in [(2., [-300., 0.]), (0.5, [0.; 2])] {
            let before = renders([&row], &native);
            shown.at(step, &mut native);
            let after = renders([&row], &native);
            assert_eq!(after != before, is_drawn, "{wide}, {step:?}");
            is_drawn_as_a_whole_window_is(&mut native);
        }
    }
}

/// A row of 2000 points, and what it holds: a view at its start, one at 1000 and one at 1800 with
/// another in it.
fn far_apart(cx: &mut TestAppContext) -> (Entity<Piece>, [Entity<Piece>; 4]) {
    let card = |cx: &mut TestAppContext| {
        let within = |color| boxed(20., 20.).rounded(px(3.)).bg(color);
        piece(cx, move |_, _| {
            let card = boxed(60., 40.).flex().border_1().bg(blue());
            card.child(within(green())).child(within(red()))
        })
    };
    let [near, far, within] = std::array::from_fn(|_| card(cx));
    let held = within.clone();
    let around = piece(cx, move |_, _| {
        let held = held.clone().retained();
        boxed(100., 60.).bg(green()).p(px(10.)).child(held)
    });
    let places = [0., 1000., 1800.];
    let held = [near.clone(), far.clone(), around.clone()];
    let row = piece(cx, move |_, _| {
        let held = places.iter().zip(&held).map(|(at, held)| {
            let place = div().absolute().top_0().left(px(*at));
            place.child(held.clone().retained())
        });
        boxed(2000., 60.).relative().bg(red()).children(held)
    });
    (row, [near, far, around, within])
}

/// Nothing shows of a view out of sight, so it stands however far off it is, and is drawn as it comes
/// in sight. So is one in a view that was out of sight with it.
#[gpui_kit::test]
fn a_view_out_of_sight_is_drawn_as_it_comes_in_sight(cx: &mut TestAppContext) {
    // How the row is shown in turn, what of it is in sight then, and which views are drawn for it.
    let steps = [
        ((1., [-200., 0.]), 100..500, [0, 0, 0, 0]),
        ((0.5, [0., 0.]), 0..800, [0, 0, 0, 0]),
        ((0.5, [-400., 0.]), 400..1200, [0, 1, 0, 0]),
        ((0.25, [-200., 0.]), 400..2000, [0, 0, 1, 1]),
        ((2., [-4000., 0.]), 1000..1200, [0, 0, 0, 0]),
    ];
    for last in 0..steps.len() {
        let (row, views) = far_apart(cx);
        let shown = Shown::of(&row, cx);
        shown.by.set((2., [0.; 2]));
        let mut native = open(&shown.root, cx);
        native.simulate_mouse_move(point(px(10.), px(390.)), None, Default::default());
        for (step, ..) in &steps[..last] {
            shown.at(*step, &mut native);
        }
        let (step, in_sight, drawn) = &steps[last];
        let before = renders(views.each_ref(), &native);
        shown.at(*step, &mut native);
        let after = renders(views.each_ref(), &native);
        let found: [usize; 4] = std::array::from_fn(|view| after[view] - before[view]);
        assert_eq!(found, *drawn, "{in_sight:?}");
        is_drawn_as_a_whole_window_is(&mut native);
    }
}

/// A view that a turn paints is drawn for it, and for what it is shown through after it.
#[gpui_kit::test]
fn a_view_that_is_turned_is_drawn_for_the_turn(cx: &mut TestAppContext) {
    let row = of_each_kind(cx);
    let turns = Rc::new(Cell::new(0.));
    let (held, told) = (row.clone(), turns.clone());
    let root = piece(cx, move |_, _| {
        let turned = TransformationMatrix::about(Default::default(), [64., 32.], 2., told.get());
        let held = div().child(held.clone().retained());
        held.posed(move |_, _, _| PaintPose {
            transformation: turned,
            ..PaintPose::RESTING
        })
    });
    let mut native = open(&root, cx);
    native.simulate_mouse_move(point(px(399.), px(399.)), None, Default::default());
    for turned in [0.125, 0.25, 0.] {
        let [before] = renders([&row], &native);
        turns.set(turned);
        change(&root, &mut native);
        assert_eq!(renders([&row], &native), [before + 1], "{turned}");
        is_drawn_as_a_whole_window_is(&mut native);
    }
}

/// What a transformation shows of a view is another box of it, for whoever asks.
#[gpui_kit::test]
fn a_view_that_goes_by_what_is_in_sight_is_drawn_for_each(cx: &mut TestAppContext) {
    let asks = piece(cx, |_, _| {
        let asks = canvas(
            |_, _, _| {},
            |bounds, _, window, _| {
                let sees = window.content_mask().bounds.intersects(&bounds);
                window.paint_quad(fill(bounds, if sees { red() } else { blue() }));
            },
        );
        boxed(40., 40.).child(asks.moving_along().size_full())
    });
    let shown = Shown::of(&asks, cx);
    let mut native = open(&shown.root, cx);
    let [before] = renders([&asks], &native);
    shown.at(STEPS[0], &mut native);
    assert_eq!(renders([&asks], &native), [before + 1]);
    is_drawn_as_a_whole_window_is(&mut native);
}

/// A view that changes while it is shown through another transformation than it was drawn for is drawn
/// for that one, and the view beside it stands. So it is once all of it was drawn for that one.
#[gpui_kit::test]
fn a_view_that_changes_as_it_is_shown_through_another_is_drawn_for_that(cx: &mut TestAppContext) {
    let wide = Rc::new(Cell::new(20.));
    let told = wide.clone();
    let inner = piece(cx, move |_, _| boxed(told.get(), 10.).bg(red()));
    let beside = piece(cx, |_, _| boxed(30., 10.).rounded(px(3.)).bg(green()));
    let held = [inner.clone(), beside.clone()];
    let outer = piece(cx, move |_, _| {
        let held = held.iter().map(|held| held.clone().retained());
        boxed(100., 40.).bg(blue()).children(held)
    });
    let shown = Shown::of(&outer, cx);
    let mut native = open(&shown.root, cx);
    native.simulate_mouse_move(point(px(399.), px(399.)), None, Default::default());
    let views = [&outer, &inner, &beside];
    for (step, to) in STEPS.into_iter().zip([24., 16., 32., 40., 8., 64.]) {
        shown.at(step, &mut native);
        for to in [to, to + 4.] {
            let [_, of_inner, of_beside] = renders(views, &native);
            wide.set(to);
            change(&inner, &mut native);
            let [_, after, after_beside] = renders(views, &native);
            assert_eq!([after, after_beside], [of_inner + 1, of_beside], "{step:?}");
            is_drawn_as_a_whole_window_is(&mut native);
        }
    }
}

/// It is laid out elsewhere in the same frame that shows it through another transformation.
#[gpui_kit::test]
fn a_view_that_the_layout_moved_is_shown_where_it_is_now(cx: &mut TestAppContext) {
    let row = of_each_kind(cx);
    let above = Rc::new(Cell::new(0.));
    let told = above.clone();
    let around = move |held: AnyElement| {
        let above = boxed(10., told.get());
        div().size_full().child(column().child(above).child(held))
    };
    let shown = Shown::in_a(&row, around, cx);
    let mut native = open(&shown.root, cx);
    native.simulate_mouse_move(point(px(399.), px(399.)), None, Default::default());
    let painted = |native: &mut VisualTestContext| {
        native.update(|window, _| {
            let quads = window.painted_quads().into_iter();
            let boxes = quads.map(|quad| quad.transformation.transform_bounds(quad.bounds));
            let boxes = boxes.map(|bounds| bounds.map(|side| side.0.round() as i32));
            boxes.collect::<Vec<_>>()
        })
    };
    for (step, to) in STEPS.into_iter().zip([40., 24., 8., 72., 16., 0.]) {
        let before = renders([&row], &native);
        above.set(to);
        shown.at(step, &mut native);
        assert_eq!(renders([&row], &native), before, "{step:?}");
        let taken = painted(&mut native);
        native.update(crate::render::refresh_and_draw);
        assert_eq!(taken, painted(&mut native), "{step:?}");
    }
}
