//! The painter beside the app's own renderer: one page that holds each kind of shape a screen is drawn
//! of, painted by both, light and dark.
use super::*;
use gpui::{BoxShadow, ColorSpace, Transformation, checkerboard, pattern_slash, radians};
use gpui_kit::{
    InteractiveElement as _, PathBuilder, StatefulInteractiveElement as _, canvas, hsla,
    linear_color_stop, linear_gradient, opaque_grey, point, relative, svg,
};
use gpui_renderer_wgpu::{HeadlessTurn, WgpuHeadlessRenderer};

/// How far apart a colour may come out, of 255: what is left of rounding on the edge of a shape.
const APART: u8 = 4;
const PAGE: (f32, f32) = (420., 500.);
/// At any other angle the app's sampler takes in, along an icon's edge, a little of what stands beside
/// it in the atlas.
const QUARTER_TURN: f32 = std::f32::consts::FRAC_PI_2;

struct Page;

impl Render for Page {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let line = cx.theme().foreground;
        let trace = canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let mut path = PathBuilder::stroke(px(1.5));
                let at = |x: f32, y: f32| bounds.origin + point(px(x), px(y));
                path.move_to(at(0., 30.));
                path.line_to(at(40., 4.));
                path.curve_to(at(100., 24.), at(70., 44.));
                if let Ok(path) = path.build() {
                    window.paint_path(path, line);
                }
            },
        );
        let boxes = div()
            .flex()
            .gap(px(12.))
            .child(div().size(px(40.)).bg(line).rounded(px(6.)))
            .child(div().size(px(40.)).border_1().border_color(line))
            .child(
                div()
                    .size(px(40.))
                    .border_2()
                    .border_dashed()
                    .border_color(hsla(0.02, 0.8, 0.5, 1.))
                    .rounded(px(10.)),
            )
            .child(div().size(px(40.)).rounded_full().bg(linear_gradient(
                90.,
                linear_color_stop(hsla(0.6, 0.8, 0.5, 1.), 0.),
                linear_color_stop(hsla(0.9, 0.8, 0.5, 0.2), 1.),
            )))
            .child(
                div()
                    .size(px(40.))
                    .rounded(px(4.))
                    .bg(opaque_grey(0.5, 1.))
                    .shadow_lg(),
            );
        let rarer = div()
            .flex()
            .gap(px(12.))
            .child(div().size(px(40.)).bg(pattern_slash(line, 2., 6.)))
            .child(div().size(px(40.)).bg(checkerboard(line, 5.)))
            .child(
                div().size(px(40.)).rounded(px(6.)).bg(linear_gradient(
                    45.,
                    linear_color_stop(hsla(0.1, 0.9, 0.5, 1.), 0.2),
                    linear_color_stop(hsla(0.55, 0.9, 0.4, 1.), 0.9),
                )
                .color_space(ColorSpace::Oklab)),
            )
            .child(div().size(px(40.)).rounded(px(8.)).shadow(vec![BoxShadow {
                color: line,
                offset: point(px(2.), px(3.)),
                blur_radius: px(6.),
                spread_radius: px(1.),
                inset: true,
            }]))
            .child(
                div()
                    .size(px(40.))
                    .border_1()
                    .border_l_4()
                    .border_color(line)
                    .rounded_t(px(12.)),
            )
            .child(
                svg()
                    .path("icons/arrow-up.svg")
                    .size(px(40.))
                    .text_color(line)
                    .with_transformation(Transformation::rotate(radians(QUARTER_TURN))),
            );
        let words = div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(div().set_in(Step::Large.pointer()).child("1,204"))
            .child(
                div()
                    .font_weight(FontWeight::MEDIUM)
                    .child("Cups of coffee"),
            )
            .child(
                div()
                    .set_in(Step::Body.pointer())
                    .underline()
                    .child("커피 잔 수"),
            )
            .child(
                div()
                    .set_in(Step::Title.pointer())
                    .opacity(0.4)
                    .child("Added by Haneul 🦆"),
            )
            .child(
                div()
                    .set_in(Step::Title.pointer())
                    .underline()
                    .text_decoration_wavy()
                    .child("Misspelt wrods"),
            );
        let icon = svg().path("icons/plus.svg").size(px(24.)).text_color(line);
        let held = div()
            .id("held")
            .h(px(40.))
            .w(relative(0.5))
            .overflow_y_scroll()
            .rounded(px(8.))
            .bg(hsla(0.1, 0.5, 0.5, 0.3))
            .child(
                div()
                    .h(px(80.))
                    .p(px(12.))
                    .child("Cut off below, and at the corners"),
            );
        framed(cx)
            .flex()
            .flex_col()
            .gap(px(14.))
            .p(px(16.))
            .child(boxes)
            .child(rarer)
            .child(words)
            .child(icon)
            .child(trace.w(px(120.)).h(px(48.)))
            .child(held)
    }
}

#[test]
fn a_page_comes_out_as_the_app_draws_it() {
    let _turn = HeadlessTurn::take();
    os::draws_for(false);
    for dark in [false, true] {
        let ours = draw(PAGE, dark, |_, _| Page).unwrap();
        let the_app = || -> Result<Box<dyn PlatformHeadlessRenderer>> {
            Ok(Box::new(WgpuHeadlessRenderer::new()?))
        };
        let theirs = drawn_by(the_app, PAGE, dark, |_, _| Page).unwrap();
        assert_eq!(ours.dimensions(), theirs.dimensions());
        let apart = ours.enumerate_pixels().map(|(x, y, ours)| {
            let theirs = theirs.get_pixel(x, y);
            let colours = ours.0.iter().zip(theirs.0);
            let far = colours.map(|(ours, theirs)| ours.abs_diff(theirs)).max();
            (far.unwrap_or_default(), x, y, ours.0, theirs.0)
        });
        let mut apart: Vec<_> = apart.filter(|(far, ..)| *far > APART).collect();
        apart.sort_by_key(|(far, ..)| std::cmp::Reverse(*far));
        let worst = &apart[..apart.len().min(8)];
        assert!(
            apart.is_empty(),
            "dark {dark}: {} pixels are apart, the worst {worst:?}",
            apart.len()
        );
    }
}
