//! The app's own mark as both shells stand it in the middle of a screen that has nothing to show, always still, over
//! why the network cannot be reached, its own place outlined and empty meanwhile; and the breath a network's mark takes
//! in its place while the network is asked for. Its shapes are `assets/icon.svg`'s, painted in the file's units.
use super::opening::Landing;
use crate::a11y;
use gpui_kit::accesskit::Live;
use gpui_kit::{
    AnyElement, App, Bounds, Div, Hsla, InteractiveElement as _, IntoElement as _, MotionRound,
    PaintMotion, PaintPose, ParentElement as _, PathBuilder, Pixels, PlayedExt as _, Role,
    Stateful, Styled as _, Window, canvas, div, fill, point, px, rgb,
};
use std::rc::Rc;
use std::time::Duration;

const YELLOW: u32 = 0xf5b301;
const INK: u32 = 0x111111;

const TILE_FROM: f32 = 25.6;
const TILE: f32 = 204.8;
const CORNER: f32 = 44.8;

const HUB: [f32; 2] = [116.56, 128.];
const TAPE: [f32; 2] = [45.56, 25.7];
const CORE: [f32; 2] = [19.86, 10.51];
const FREE_END: [[f32; 2]; 4] = [
    [116.56, 173.56],
    [189., 173.56],
    [179.65, 158.38],
    [116.56, 158.38],
];

const IN_THE_MIDDLE: f32 = 84.;
pub(super) const ABOVE_THE_MIDDLE: f32 = 34.;
const OVER_THE_WORDS: f32 = 28.;

const BREATH: Duration = Duration::from_millis(2400);
const BREATH_DEEP: f32 = 0.045;

/// The mark, still, over `words` where there are any, and heard as `said`.
pub fn mark_in_the_middle(
    said: crate::locale::Words,
    words: Option<AnyElement>,
    landing: &Landing,
) -> Stateful<Div> {
    let mark = app_mark(px(IN_THE_MIDDLE))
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

/// A network's `mark`, breathing while the network is asked for.
pub fn breathing(mark: AnyElement, asked_for: bool, window: &Window, cx: &App) -> AnyElement {
    let breathes = asked_for && !cx.reduce_motion() && window.is_window_active();
    match breathes {
        true => mark.played(breath).into_any_element(),
        false => mark,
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

fn app_mark(side: Pixels) -> Div {
    let painted = canvas(
        |_, _, _| (),
        |at, (), window, _| paint_mark(at, 1., 1., window),
    );
    div().size(side).flex_none().child(painted.size_full())
}

pub(super) fn paint_mark(tile: Bounds<Pixels>, drawn_out: f32, shown: f32, window: &mut Window) {
    let [yellow, ink] = [YELLOW, INK].map(|ink| Hsla::from(rgb(ink)).opacity(shown));
    let corner = tile.size.width * (CORNER / TILE);
    window.paint_quad(fill(tile, yellow).corner_radii(corner));
    let unit = tile.size.width / TILE;
    let at = |[x, y]: [f32; 2]| tile.origin + point(unit * (x - TILE_FROM), unit * (y - TILE_FROM));
    let ring = |[outer, inner]: [f32; 2]| {
        let mut ring = PathBuilder::fill();
        for radius in [outer, inner] {
            let [x, y] = HUB;
            let radii = point(unit * radius, unit * radius);
            ring.move_to(at([x - radius, y]));
            ring.arc_to(radii, px(0.), true, false, at([x + radius, y]));
            ring.arc_to(radii, px(0.), true, false, at([x - radius, y]));
            ring.close();
        }
        ring
    };
    let mut free_end = PathBuilder::fill();
    let end = |[x, y]: [f32; 2]| at([HUB[0] + (x - HUB[0]) * drawn_out, y]);
    free_end.add_polygon(&FREE_END.map(end), true);
    for shape in [ring(TAPE), free_end, ring(CORE)] {
        if let Ok(shape) = shape.build() {
            window.paint_path(shape, ink);
        }
    }
}

fn breathed(round: f32) -> f32 {
    1. + BREATH_DEEP * (round * std::f32::consts::TAU).sin()
}

fn breath(at: Bounds<Pixels>, window: &Window) -> PaintMotion {
    let at = at.scale(window.scale_factor());
    let middle = at.center();
    PaintMotion {
        round: MotionRound::Smooth(BREATH),
        delay: Duration::ZERO,
        essential: false,
        within: at.dilate(at.size.width * BREATH_DEEP),
        pose: Rc::new(move |round| PaintPose::about(middle, [0.; 2], breathed(round), 0.)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{Context, Render, TestAppContext};

    enum Shows {
        InTheMiddle { why: bool },
        InItsPlace,
    }

    impl Render for Shows {
        fn render(
            &mut self,
            window: &mut Window,
            cx: &mut Context<Self>,
        ) -> impl gpui_kit::IntoElement {
            let shown = match *self {
                Shows::InTheMiddle { why } => {
                    let said = crate::locale::Tongue::English.says("Connecting", "연결하는 중");
                    let words = why.then(|| div().child("why").into_any_element());
                    mark_in_the_middle(said, words, &Landing::default()).into_any_element()
                }
                Shows::InItsPlace => {
                    breathing(app_mark(px(36.)).into_any_element(), true, window, cx)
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
        let mut moves = |what: Shows| {
            shows.update(cx, |shows, cx| {
                *shows = what;
                cx.notify();
            });
            cx.run_until_parked();
            cx.update(crate::render::draw_frame);
            cx.executor().advance_clock(Duration::from_millis(300));
            cx.update(|window, cx| window.simulate_motion(cx))
        };
        assert!(moves(Shows::InItsPlace));
        for why in [false, true] {
            assert!(!moves(Shows::InTheMiddle { why }), "over words: {why}");
        }
    }

    #[test]
    fn the_mark_is_the_apps_icon() {
        let icon = include_str!("../../../../assets/icon.svg");
        let arcs = TAPE.into_iter().chain(CORE).chain([CORNER]);
        let corners = FREE_END.map(|[x, y]| format!("{x} {y}"));
        let shapes = (arcs.map(|radius| format!("a{radius} {radius} 0 ")))
            .chain([format!("M{}Z", corners.join("L"))])
            .chain([YELLOW, INK].map(|ink| format!("fill=\"#{ink:06x}\"")));
        for shape in shapes {
            assert!(icon.contains(&shape), "no {shape} in assets/icon.svg");
        }
    }
}
