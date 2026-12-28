//! What a founding has made so far, each thing a card taped over the figure once it is there.

use super::super::super::ink::*;
use super::walk::Made;
use crate::a11y::Control as _;
use ducktape_host::locale::{Tongue, Words};
use ducktape_host::render::tape_colour;
use gpui_kit::*;

const STRIP: (f32, f32) = (34., 13.);
const HANGS: [(f32, f32); 5] = [(0., -10.), (6., 0.), (30., 9.), (10., -5.), (22., 7.)];

pub(super) fn taped(made: &[Made], ink: &Ink, t: Tongue) -> Option<AnyElement> {
    if made.is_empty() {
        return None;
    }
    let cards = made.iter().enumerate().map(|(nth, made)| {
        let (drop, lean) = HANGS[nth % HANGS.len()];
        let id = SharedString::from(format!("made/{nth}"));
        let told = match made {
            Made::Computer(title) => div()
                .px(px(9.))
                .pt(px(12.))
                .pb(px(8.))
                .flex()
                .flex_col()
                .items_center()
                .gap(px(5.))
                .child(icon("icons/laptop.svg", ink.ink).size(px(30.)))
                .child(
                    sans(400, 11.)
                        .text_color(ink.muted)
                        .child(words(id, title.clone())),
                ),
            Made::Part(title) => div().px(px(13.)).py(px(9.)).child(
                sans(600, 14.)
                    .truncate()
                    .child(words(id, Words::as_is((*title).to_owned()))),
            ),
        };
        let card = div()
            .bg(ink.card)
            .border_1()
            .border_color(ink.line)
            .child(told);
        div()
            .relative()
            .mt(px(drop))
            .max_w_full()
            .child(card)
            .child(tape(lean))
    });
    let cards = div()
        .id("made")
        .control(Role::Group, say!(t, made_so_far))
        .absolute()
        .inset_0()
        .overflow_hidden()
        .px(px(14.))
        .pt(px(24.))
        .flex()
        .flex_wrap()
        .items_start()
        .content_start()
        .gap_x(px(10.))
        .gap_y(px(14.))
        .children(cards);
    Some(deferred(cards).into_any_element())
}

fn tape(lean: f32) -> impl IntoElement {
    let (width, height) = STRIP;
    let (sin, cos) = lean.to_radians().sin_cos();
    let corners = [(-1., -1.), (1., -1.), (1., 1.), (-1., 1.)].map(|(x, y): (f32, f32)| {
        let (x, y) = (x * width / 2., y * height / 2.);
        (x * cos - y * sin, x * sin + y * cos)
    });
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let at = |(x, y): (f32, f32)| bounds.center() + point(px(x), px(y));
            let [first, rest @ ..] = corners;
            let mut strip = PathBuilder::fill();
            strip.move_to(at(first));
            for corner in rest {
                strip.line_to(at(corner));
            }
            strip.close();
            if let Ok(strip) = strip.build() {
                window.paint_path(strip, tape_colour());
            }
        },
    )
    .absolute()
    .top(px(-height / 2.))
    .left(relative(0.5))
    .ml(px(-width / 2.))
    .w(px(width))
    .h(px(height))
}
