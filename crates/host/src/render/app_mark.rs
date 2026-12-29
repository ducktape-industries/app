//! The app's own mark, `assets/icon.svg` with its strip of tape as far as it is drawn out; the mark both shells stand in
//! the middle of a screen with nothing to show, a network's logo or the app's mark, always still, over why the network
//! cannot be reached; and the breath a network's mark takes in its place while the network is asked for.
use super::opening::Landing;
use super::{Worn, network_mark::worn_mark};
use crate::a11y;
use crate::motion::goes_round;
use gpui_kit::accesskit::Live;
use gpui_kit::{
    AnyElement, App, Bounds, Div, Hsla, InteractiveElement as _, IntoElement as _, PaintPose,
    ParentElement as _, PathBuilder, Pixels, PosedExt as _, Role, Stateful, Styled as _, Window,
    div, part, point, px, rgb,
};
use std::sync::LazyLock;
use std::time::Duration;
use usvg::tiny_skia_path::{Path, PathSegment, Point};

const ICON: &[u8] = include_bytes!("../../../../assets/icon.svg");

const TILE_FROM: f32 = 25.6;
const TILE: f32 = 204.8;
const CORNER: f32 = 44.8;

const IN_THE_MIDDLE: f32 = 84.;
pub(super) const ABOVE_THE_MIDDLE: f32 = 34.;
const OVER_THE_WORDS: f32 = 28.;

const LINES_A_CURVE: usize = 12;

const BREATH: Duration = Duration::from_millis(2400);
const BREATH_DEEP: f32 = 0.045;

pub fn mark_in_the_middle(
    said: crate::locale::Words,
    words: Option<AnyElement>,
    worn: &Worn,
    landing: &Landing,
) -> Stateful<Div> {
    let mark = worn_mark(worn.clone(), px(IN_THE_MIDDLE))
        .debug_selector(|| "app-mark".to_owned())
        .child(landing.in_the_middle());
    let under = words.map(|words| {
        let hung = div()
            .w_full()
            .pt(px(OVER_THE_WORDS))
            .flex()
            .flex_col()
            .items_center()
            .text_center()
            .child(words);
        div().w_full().h(px(0.)).flex_none().child(hung)
    });
    let room = div()
        .id("app-mark")
        .size_full()
        .flex_1()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .pb(px(2. * ABOVE_THE_MIDDLE));
    a11y::live(room, Role::Status, Live::Polite, said)
        .child(mark)
        .children(under)
}

pub fn breathing(
    mark: impl Fn() -> AnyElement + 'static,
    asked_for: bool,
    window: &Window,
    cx: &App,
) -> AnyElement {
    let breathes = asked_for && !cx.reduce_motion() && window.is_window_active();
    match breathes {
        true => part(move |_, _| mark().posed(breath)).into_any_element(),
        false => mark(),
    }
}

/// The mark's own place while it stands in the middle: as large, outlined and empty.
pub fn mark_place(side: Pixels, line: Hsla) -> Div {
    div()
        .debug_selector(|| "app-mark/place".to_owned())
        .size(side)
        .flex_none()
        .rounded(side * (CORNER / TILE))
        .border_1()
        .border_color(line)
}

/// One filled shape of the icon, in the icon's own units.
struct Shape {
    ink: Hsla,
    outline: Path,
}

static SHAPES: LazyLock<Vec<Shape>> = LazyLock::new(|| {
    let icon = usvg::Tree::from_data(ICON, &usvg::Options::default());
    let mut shapes = Vec::new();
    gather(icon.expect("assets/icon.svg is SVG").root(), &mut shapes);
    shapes
});

fn gather(group: &usvg::Group, shapes: &mut Vec<Shape>) {
    for node in group.children() {
        match node {
            usvg::Node::Group(group) => gather(group, shapes),
            usvg::Node::Path(path) => shapes.extend(shape(path)),
            usvg::Node::Image(_) | usvg::Node::Text(_) => {}
        }
    }
}

fn shape(path: &usvg::Path) -> Option<Shape> {
    let usvg::Paint::Color(ink) = path.fill()?.paint() else {
        return None;
    };
    let [red, green, blue] = [ink.red, ink.green, ink.blue].map(u32::from);
    let outline = path.data().clone().transform(path.abs_transform())?;
    Some(Shape {
        ink: rgb(red << 16 | green << 8 | blue).into(),
        outline,
    })
}

impl Shape {
    fn paint(&self, at: impl Fn(Point) -> gpui_kit::Point<Pixels>, window: &mut Window) {
        let mut path = PathBuilder::fill();
        for segment in self.outline.segments() {
            match segment {
                PathSegment::MoveTo(to) => path.move_to(at(to)),
                PathSegment::LineTo(to) => path.line_to(at(to)),
                PathSegment::QuadTo(by, to) => path.curve_to(at(to), at(by)),
                PathSegment::CubicTo(by, then_by, to) => {
                    path.cubic_bezier_to(at(to), at(by), at(then_by))
                }
                PathSegment::Close => path.close(),
            }
        }
        if let Ok(path) = path.build() {
            window.paint_path(path, self.ink);
        }
    }

    fn corner_drawn_out_along_the_first_side(&self, corner: Point, drawn_out: f32) -> Point {
        let [from, to, ..] = *self.outline.points() else {
            return corner;
        };
        let along = to - from;
        let into = (corner - from).dot(along) / along.dot(along);
        let short = into * (1. - drawn_out);
        Point::from_xy(corner.x - along.x * short, corner.y - along.y * short)
    }
}

pub fn tape_colour() -> Hsla {
    let strip = SHAPES.last();
    strip.expect("assets/icon.svg has a strip of tape").ink
}

pub fn outlines_of_duck_and_tape() -> [Vec<Vec<[f32; 2]>>; 2] {
    let shapes = SHAPES.last_chunk::<2>();
    let shapes = shapes.expect("assets/icon.svg has a duck and a strip of tape");
    shapes.each_ref().map(|shape| lines_around(&shape.outline))
}

fn lines_around(outline: &Path) -> Vec<Vec<[f32; 2]>> {
    let curved = |along: &dyn Fn(f32) -> Point| {
        let steps = 1..=LINES_A_CURVE;
        let along = steps.map(|step| along(step as f32 / LINES_A_CURVE as f32));
        along.collect::<Vec<_>>()
    };
    let mut contours: Vec<Vec<Point>> = Vec::new();
    for segment in outline.segments() {
        let from = contours.last().and_then(|line| line.last());
        let from = from.copied().unwrap_or_default();
        let drawn = match segment {
            PathSegment::MoveTo(to) => {
                contours.push(Vec::new());
                vec![to]
            }
            PathSegment::LineTo(to) => vec![to],
            PathSegment::QuadTo(by, to) => {
                curved(&|t| between(between(from, by, t), between(by, to, t), t))
            }
            PathSegment::CubicTo(by, then_by, to) => curved(&|t| {
                let middle = between(by, then_by, t);
                let first = between(between(from, by, t), middle, t);
                let last = between(middle, between(then_by, to, t), t);
                between(first, last, t)
            }),
            PathSegment::Close => Vec::new(),
        };
        if let Some(line) = contours.last_mut() {
            line.extend(drawn);
        }
    }
    let lines = contours.into_iter();
    lines
        .map(|line| line.into_iter().map(|at| [at.x, at.y]).collect())
        .collect()
}

fn between(from: Point, to: Point, share: f32) -> Point {
    let way = to - from;
    Point::from_xy(from.x + way.x * share, from.y + way.y * share)
}

pub(super) fn paint_mark(tile: Bounds<Pixels>, drawn_out: f32, window: &mut Window) {
    let unit = tile.size.width / TILE;
    let at = |to: Point| tile.origin + point(unit * (to.x - TILE_FROM), unit * (to.y - TILE_FROM));
    let Some((strip, under)) = SHAPES.split_last() else {
        return;
    };
    for shape in under {
        shape.paint(at, window);
    }
    let drawn = |corner| at(strip.corner_drawn_out_along_the_first_side(corner, drawn_out));
    strip.paint(drawn, window);
}

fn breathed(round: f32) -> f32 {
    1. + BREATH_DEEP * (round * std::f32::consts::TAU).sin()
}

fn breath(at: Bounds<Pixels>, window: &mut Window, cx: &mut App) -> PaintPose {
    let round = goes_round(at, BREATH, window, cx);
    let middle = at.center().scale(window.scale_factor());
    PaintPose::about(middle, [0.; 2], breathed(round), 0.)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{Context, Render, TestAppContext};

    enum Shows {
        InTheMiddle { why: bool, worn: Worn },
        InItsPlace,
    }

    impl Render for Shows {
        fn render(
            &mut self,
            window: &mut Window,
            cx: &mut Context<Self>,
        ) -> impl gpui_kit::IntoElement {
            let shown = match self {
                Shows::InTheMiddle { why, worn } => {
                    let said = crate::locale::Words::as_is("Connecting");
                    let words = why.then(|| div().child("why").into_any_element());
                    mark_in_the_middle(said, words, worn, &Landing::default()).into_any_element()
                }
                Shows::InItsPlace => {
                    let mark = || worn_mark(Worn::Nothing, px(36.)).into_any_element();
                    breathing(mark, true, window, cx)
                }
            };
            div().size_full().child(shown)
        }
    }

    #[gpui_kit::test]
    fn the_mark_in_the_middle_never_moves_and_a_networks_does_while_it_is_asked_for(
        cx: &mut TestAppContext,
    ) {
        cx.update(gpui_kit::init);
        cx.update(|cx| cx.set_reduce_motion(false));
        let (shows, cx) = cx.add_window_view(|_, _| Shows::InItsPlace);
        cx.update(|window, _| window.activate_window());
        let pictures = |cx: &mut gpui_kit::VisualTestContext| {
            cx.update(|window, _| window.painted_images().len())
        };
        let moves = |what: Shows, cx: &mut gpui_kit::VisualTestContext| {
            shows.update(cx, |shows, cx| {
                *shows = what;
                cx.notify();
            });
            cx.run_until_parked();
            cx.update(crate::render::draw_frame);
            cx.executor().advance_clock(Duration::from_millis(300));
            cx.update(|window, cx| window.simulate_motion(cx))
        };
        assert!(moves(Shows::InItsPlace, cx));
        let logo = Worn::Picture(super::super::KeptPicture::of_shade(1));
        for (worn, shown) in [(Worn::Nothing, 0), (logo, 1)] {
            for why in [false, true] {
                let worn = worn.clone();
                let moved = moves(Shows::InTheMiddle { why, worn }, cx);
                assert!(!moved, "over words: {why}");
                assert_eq!(pictures(cx), shown, "the network's logo in the middle");
            }
        }
    }

    #[test]
    fn the_mark_is_the_icons_tile_and_duck_under_a_strip_drawn_out_from_one_end() {
        let [tile, duck, strip] = &SHAPES[..] else {
            panic!("{} shapes in assets/icon.svg", SHAPES.len());
        };
        for (shape, ink) in [(tile, 0x111111), (duck, 0xffffff), (strip, 0x2a5fff)] {
            assert_eq!(shape.ink, Hsla::from(rgb(ink)));
        }
        assert_eq!(tape_colour(), strip.ink);
        let within = tile.outline.bounds();
        for (stands, wanted) in [
            (within.left(), TILE_FROM),
            (within.top(), TILE_FROM),
            (within.width(), TILE),
            (within.height(), TILE),
            (tile.outline.points()[0].x, TILE_FROM + CORNER),
        ] {
            assert!((stands - wanted).abs() < 0.01, "{stands}, not {wanted}");
        }

        let [lines, taped] = outlines_of_duck_and_tape();
        assert_eq!(
            lines.len(),
            3,
            "the duck's own outline, its eye and its wing"
        );
        let bounds = duck.outline.bounds();
        for [x, y] in lines.into_iter().flatten() {
            assert!(x > bounds.left() - 0.01 && x < bounds.right() + 0.01, "{x}");
            assert!(y > bounds.top() - 0.01 && y < bounds.bottom() + 0.01, "{y}");
        }
        let corners: Vec<[f32; 2]> = strip
            .outline
            .points()
            .iter()
            .map(|at| [at.x, at.y])
            .collect();
        assert_eq!(taped, [corners]);

        let whole = strip.outline.points();
        let [start, end, far_end, far_start] = *whole else {
            panic!("the strip has {} corners", whole.len());
        };
        let half =
            |from: Point, to: Point| Point::from_xy((from.x + to.x) / 2., (from.y + to.y) / 2.);
        let halves = [half(start, end), half(far_start, far_end)];
        for (drawn_out, stands) in [
            (0., [start, start, far_start, far_start]),
            (0.5, [start, halves[0], halves[1], far_start]),
            (1., [start, end, far_end, far_start]),
        ] {
            for (corner, to) in whole.iter().zip(stands) {
                let off = strip
                    .corner_drawn_out_along_the_first_side(*corner, drawn_out)
                    .distance(to);
                assert!(off < 0.1, "{drawn_out} drawn out, a corner is {off} off");
            }
        }
    }
}
