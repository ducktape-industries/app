//! Pictures as a real renderer draws them: wgpu's headless renderer (Mesa's software one on a box with
//! no GPU) draws what the window painted, and the test reads its pixels back. A process has one such
//! device, which each renderer has to itself (`gpui_wgpu::HeadlessTurn`).
use super::*;
use gpui_kit::{AssetSource, HeadlessAppContext, PlatformHeadlessRenderer};
use gpui_wgpu::HeadlessTurn;

const SQUARE: &[u8] =
    br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24"><path d="M0 0h24v24H0z"/></svg>"#;
const WHITE: [u8; 4] = [255, 255, 255, 255];
const RED: [u8; 4] = [255, 0, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];

/// Its pictures' textures may outlive its windows' renderers, so it holds a turn of its own.
pub(in crate::render) struct RenderingApp {
    cx: HeadlessAppContext,
    _turn: HeadlessTurn,
}

impl std::ops::Deref for RenderingApp {
    type Target = HeadlessAppContext;

    fn deref(&self) -> &HeadlessAppContext {
        &self.cx
    }
}

impl std::ops::DerefMut for RenderingApp {
    fn deref_mut(&mut self) -> &mut HeadlessAppContext {
        &mut self.cx
    }
}

pub(in crate::render) fn rendering_app(assets: Arc<dyn AssetSource>) -> RenderingApp {
    let turn = HeadlessTurn::take();
    let text = Arc::new(crate::fonts::font_fallback::text_system());
    let mut cx = HeadlessAppContext::with_platform(text, assets, || {
        let renderer: Box<dyn PlatformHeadlessRenderer> =
            Box::new(gpui_wgpu::WgpuHeadlessRenderer::new()?);
        Ok(Some(renderer))
    });
    cx.update(gpui_kit::init);
    RenderingApp { cx, _turn: turn }
}

fn glyph(style: gpui_kit::Div) -> wire::Node {
    wire::Node::Svg {
        id: Some(named_id("glyph")),
        source: wire::SvgSource::Data {
            hash: 1,
            bytes: Some(SQUARE.to_vec()),
        },
        transformation: wire::SvgTransformation {
            scale: [1.0, 1.0],
            translate: [0.0, 0.0],
            rotate: 0.0,
        },
        label: None,
        style: crate::render::test_style(style.size(px(30.)).style().clone()),
        interactivity: Default::default(),
    }
}

fn painted(page: gpui_kit::Div, child: wire::Node) -> ([u8; 4], [u8; 4]) {
    let [glyph, outside] = painted_at(page, child, [(15, 15), (45, 45)]);
    (glyph, outside)
}

fn painted_at<const N: usize>(
    page: gpui_kit::Div,
    child: wire::Node,
    at: [(u32, u32); N],
) -> [[u8; 4]; N] {
    let mut cx = rendering_app(Arc::new(()));
    let root = wire::Node::Container(view_wire::ContainerNode {
        id: Some(named_id("page")),
        style: crate::render::test_style(page.size_full().bg(rgb(0xffffff)).style().clone()),
        interactivity: Default::default(),
        children: vec![child],
    });
    let window = cx
        .open_window(size(px(60.), px(60.)), |_, cx| {
            cx.new(|cx| Seat(cx.new(|_| ViewTree::new(root))))
        })
        .unwrap();
    cx.run_until_parked();
    cx.update_window(window.into(), |_, window, cx| window.draw(cx).clear(cx))
        .unwrap();
    let image = cx.capture_screenshot(window.into()).unwrap();
    let scale = image.width() / 60;
    at.map(|(x, y)| image.get_pixel(x * scale, y * scale).0)
}

fn assert_near(actual: [u8; 4], expected: [u8; 4], what: &str) {
    assert!(
        actual
            .iter()
            .zip(expected)
            .all(|(actual, expected)| actual.abs_diff(expected) <= 3),
        "{what}: {actual:?}, expected {expected:?}"
    );
}

#[test]
fn a_round_picture_paints_round() {
    let picture = wire::Node::Image {
        id: Some(named_id("face")),
        hash: 7,
        data: Some(wire::ImageData::Rgba {
            width: 1,
            height: 1,
            pixels: RED.to_vec(),
        }),
        label: None,
        image_style: wire::ImageStyle {
            grayscale: false,
            object_fit: wire::ImageObjectFit::Fill,
        },
        loading: false,
        fallback: false,
        state_children: Vec::new(),
        style: crate::render::test_style(div().size(px(60.)).rounded_full().style().clone()),
        interactivity: Default::default(),
        plays: None,
    };
    let [middle, corner] = painted_at(div(), picture, [(30, 30), (3, 3)]);
    assert_near(middle, RED, "the picture's middle");
    assert_near(corner, WHITE, "the page past the picture's round edge");
}

/// As a photo opens: its modal is laid out before it has anything to draw.
#[test]
fn a_modal_on_a_ground_of_its_own_shows_the_view_where_it_draws_nothing() {
    for full_bleed in [Some(wire::FullBleed::default()), None] {
        let filled = |key, style: gpui_kit::Div| {
            container_with_style(key, style.size_full().style().clone(), [])
        };
        let mut modal = filled("modal", div());
        if let wire::Node::Container(view_wire::ContainerNode { interactivity, .. }) = &mut modal {
            interactivity.get_or_insert_default().full_bleed = full_bleed;
        }
        let overlay = wire::Node::Overlay {
            id: named_id("overlay"),
            label: None,
            on_dismiss: None,
            children: vec![filled("base", div().bg(rgb(0xff0000))), modal],
            style: crate::render::test_style(div().size_full().style().clone()),
        };
        let [middle] = painted_at(div(), overlay, [(30, 30)]);
        let shows_the_view = middle == RED;
        assert_eq!(shows_the_view, full_bleed.is_some(), "{middle:?}");
    }
}

/// A face as the views draw one: a box of a length, a named layer in it, and a picture that fills
/// both. The picture is printed in squares far finer than the box has pixels.
#[test]
fn a_finely_printed_picture_that_fills_a_small_box_is_drawn_in_its_tones() {
    const SIDE: u32 = 1024;
    const SQUARE: u32 = 24;
    const GREY: [u8; 4] = [128, 128, 128, 255];
    let print = image::RgbaImage::from_fn(SIDE, SIDE, |x, y| {
        let is_dark = (x / SQUARE + y / SQUARE).is_multiple_of(2);
        image::Rgba(if is_dark { [0, 0, 0, 255] } else { WHITE })
    });
    let filled = || crate::render::test_style(div().size_full().style().clone());
    let picture = wire::Node::Image {
        id: Some(named_id("print")),
        hash: 9,
        data: Some(wire::ImageData::Rgba {
            width: SIDE,
            height: SIDE,
            pixels: print.into_raw(),
        }),
        label: None,
        image_style: wire::ImageStyle {
            grayscale: false,
            object_fit: wire::ImageObjectFit::Cover,
        },
        loading: false,
        fallback: false,
        state_children: Vec::new(),
        style: filled(),
        interactivity: Default::default(),
        plays: None,
    };
    let boxed = |id: Option<&str>, style, child| {
        wire::Node::Container(view_wire::ContainerNode {
            id: id.map(named_id),
            style,
            interactivity: Default::default(),
            children: vec![child],
        })
    };
    let layer = boxed(Some("layer"), filled(), picture);
    let small = crate::render::test_style(div().size(px(4.)).style().clone());
    let face = boxed(None, small, layer);
    let at: [(u32, u32); 16] = std::array::from_fn(|n| (n as u32 % 4, n as u32 / 4));
    for (at, painted) in at.iter().zip(painted_at(div(), face, at)) {
        assert_near(painted, GREY, &format!("the print at {at:?}"));
    }
}

#[test]
fn a_view_svg_paints_in_its_own_colour() {
    let (glyph, outside) = painted(div(), glyph(div().text_color(rgb(0xff0000))));
    assert_near(outside, WHITE, "the page around the glyph");
    assert_near(glyph, RED, "the glyph's middle");
}

#[test]
fn a_view_svg_with_no_colour_paints_in_the_one_it_inherits() {
    let (glyph, outside) = painted(div().text_color(rgb(0x0000ff)), glyph(div()));
    assert_near(outside, WHITE, "the page around the glyph");
    assert_near(glyph, BLUE, "the glyph's middle");
}

fn turned(scale: [f32; 2], translate: [f32; 2]) -> wire::Node {
    let mut node = glyph(div().text_color(rgb(0xff0000)));
    if let wire::Node::Svg { transformation, .. } = &mut node {
        *transformation = wire::SvgTransformation {
            scale,
            translate,
            rotate: 0.,
        };
    }
    node
}

#[test]
fn a_view_svg_takes_its_scale_and_translation() {
    let [middle, corner] = painted_at(div(), turned([0.5, 0.5], [0., 0.]), [(15, 15), (4, 4)]);
    assert_near(middle, RED, "the halved glyph's middle");
    assert_near(corner, WHITE, "the corner the halved glyph leaves");
    let [moved, left] = painted_at(div(), turned([0.5, 0.5], [20., 0.]), [(35, 15), (15, 15)]);
    assert_near(moved, RED, "the glyph moved right");
    assert_near(left, WHITE, "where it was");
}

#[test]
fn a_view_gradient_background_paints() {
    let sdk = |color: u32| view_wire::gpui::rgb(color);
    let gradient = view_wire::gpui::linear_gradient(
        90.,
        view_wire::gpui::linear_color_stop(sdk(0xff0000), 0.),
        view_wire::gpui::linear_color_stop(sdk(0x0000ff), 1.),
    );
    let mut style = crate::render::gpui_of::from_app::style(div().size_full().style());
    style.background = Some(view_wire::gpui::Fill::Color(gradient));
    let mut frame = wire::Frame {
        root: Some(wire::Node::Container(view_wire::ContainerNode {
            id: Some(named_id("gradient")),
            style: crate::render::test_style(style),
            interactivity: Default::default(),
            children: vec![],
        })),
        ..wire::Frame::default()
    };
    crate::render::sanitize_whole(&mut frame).unwrap();
    let (left, right) = painted(div(), frame.root.unwrap());
    assert!(
        left[0] > left[2] && right[2] > right[0],
        "red to blue, left to right: {left:?} then {right:?}"
    );
}

fn painted_one_by_one(
    commands: &[wire::CanvasCommand],
    origin: Point<Pixels>,
    window: &mut Window,
) {
    for command in commands {
        let wire::CanvasCommand::Draw {
            shape,
            fill: background,
            stroke,
            ..
        } = command
        else {
            continue;
        };
        let position = |p: [f32; 2]| origin + point(px(p[0]), px(p[1]));
        let (bounds, radius) = match shape {
            wire::CanvasShape::Rectangle {
                position: p,
                size: s,
                radius,
            } => (
                Bounds::new(position(*p), size(px(s[0]), px(s[1]))),
                radius[0],
            ),
            wire::CanvasShape::Circle { center, radius } => (
                Bounds::new(
                    position([center[0] - radius, center[1] - radius]),
                    size(px(2. * radius), px(2. * radius)),
                ),
                *radius,
            ),
            wire::CanvasShape::Line { from, to } => {
                if let Some(stroke) = stroke {
                    let mut path = gpui_kit::PathBuilder::stroke(px(stroke.width));
                    path.move_to(position(*from));
                    path.line_to(position(*to));
                    if let Ok(path) = path.build() {
                        window.paint_path(path, crate::render::gpui_of::hsla(stroke.color));
                    }
                    if stroke.cap == wire::CanvasLineCap::Round {
                        let r = stroke.width / 2.;
                        for p in [from, to] {
                            window.paint_quad(
                                gpui_kit::fill(
                                    Bounds::new(
                                        position([p[0] - r, p[1] - r]),
                                        size(px(2. * r), px(2. * r)),
                                    ),
                                    crate::render::gpui_of::hsla(stroke.color),
                                )
                                .corner_radii(px(r)),
                            );
                        }
                    }
                }
                continue;
            }
            wire::CanvasShape::Path(_) => continue,
        };
        let border = stroke.as_ref().map_or(0., |s| s.width);
        let expanded = Bounds::new(
            bounds.origin - point(px(border / 2.), px(border / 2.)),
            bounds.size + size(px(border), px(border)),
        );
        let color = crate::render::gpui_of::hsla(background.unwrap_or_default());
        let border_color =
            crate::render::gpui_of::hsla(stroke.as_ref().map(|s| s.color).unwrap_or_default());
        window.paint_quad(
            gpui_kit::fill(expanded, color)
                .corner_radii(px(radius + border / 2.))
                .border_widths(px(border))
                .border_color(border_color),
        );
    }
}

type Painter = fn(&[wire::CanvasCommand], Point<Pixels>, &mut Window);

struct Painted(Rc<[wire::CanvasCommand]>, Painter);

impl Render for Painted {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let (commands, painter) = (self.0.clone(), self.1);
        div().size_full().bg(rgb(0xffffff)).child(
            gpui_kit::canvas(
                |_, _, _| (),
                move |bounds, _, window, _| painter(&commands, bounds.origin, window),
            )
            .size_full(),
        )
    }
}

fn picture(commands: &[wire::CanvasCommand], painter: Painter) -> image::RgbaImage {
    let mut cx = rendering_app(Arc::new(()));
    let commands: Rc<[wire::CanvasCommand]> = commands.into();
    let window = cx
        .open_window(size(px(240.), px(140.)), |_, cx| {
            cx.new(|_| Painted(commands, painter))
        })
        .unwrap();
    cx.run_until_parked();
    cx.update_window(window.into(), |_, window, cx| window.draw(cx).clear(cx))
        .unwrap();
    cx.capture_screenshot(window.into()).unwrap()
}

fn filled(shape: wire::CanvasShape, color: gpui_kit::Rgba) -> wire::CanvasCommand {
    wire::CanvasCommand::Draw {
        shape,
        fill: Some(crate::render::gpui_of::from_app::hsla(color.into())),
        stroke: None,
        even_odd: false,
    }
}

fn stroked(
    shape: wire::CanvasShape,
    fill: Option<gpui_kit::Rgba>,
    color: gpui_kit::Rgba,
    width: f32,
    cap: wire::CanvasLineCap,
) -> wire::CanvasCommand {
    wire::CanvasCommand::Draw {
        shape,
        fill: fill.map(|fill| crate::render::gpui_of::from_app::hsla(fill.into())),
        stroke: Some(wire::CanvasStroke {
            color: crate::render::gpui_of::from_app::hsla(color.into()),
            width,
            cap,
            join: wire::CanvasLineJoin::Miter,
            dash: Vec::new(),
            dash_offset: 0,
        }),
        even_odd: false,
    }
}

fn rectangle(x: f32, y: f32, width: f32, height: f32) -> wire::CanvasShape {
    wire::CanvasShape::Rectangle {
        position: [x, y],
        size: [width, height],
        radius: [0.; 4],
    }
}

fn chart(candles: usize) -> Vec<wire::CanvasCommand> {
    let grey = gpui_kit::rgba(0x80808080);
    let mut commands = Vec::new();
    for rule in 0..4 {
        commands.push(filled(
            rectangle(0., 20. + 30. * rule as f32, 240., 1.),
            grey,
        ));
    }
    let mut seed = 7_u32;
    let mut next = move || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 8) as f32 / (1 << 24) as f32
    };
    let step = 220. / candles as f32;
    for slot in 0..candles {
        let color = match slot % 3 {
            0 => gpui_kit::rgba(0xd03030ff),
            _ => gpui_kit::rgba(0x20a060ff),
        };
        let middle = 8.3 + step * slot as f32;
        let (high, low) = (10. + 60. * next(), 70. + 40. * next());
        let (top, bottom) = (high + 12. * next(), low - 12. * next());
        commands.push(filled(rectangle(middle, high, 1., low - high), color));
        commands.push(filled(
            rectangle(
                middle - 2.6,
                top,
                step.max(1.) + 1.7,
                (bottom - top).max(1.),
            ),
            color,
        ));
        let mut clear = color;
        clear.a = 0.4;
        let volume = 25. * next();
        commands.push(filled(
            rectangle(middle - 2.6, 135. - volume, step + 1.7, volume),
            clear,
        ));
    }
    for disc in 0..5 {
        commands.push(stroked(
            wire::CanvasShape::Circle {
                center: [40.5 + 17. * disc as f32, 50.25 + 3. * disc as f32],
                radius: 12.,
            },
            Some(gpui_kit::rgba(0xffcc0080)),
            gpui_kit::rgba(0x000000c0),
            2.5,
            wire::CanvasLineCap::Butt,
        ));
    }
    commands.push(filled(
        wire::CanvasShape::Rectangle {
            position: [150.5, 30.5],
            size: [60., 40.],
            radius: [9.; 4],
        },
        gpui_kit::rgba(0x3060d080),
    ));
    for rule in 0..3 {
        commands.push(filled(
            rectangle(0., 44.5 + 21. * rule as f32, 240., 1.),
            gpui_kit::rgba(0x2040ff80),
        ));
    }
    commands
}

fn difference(
    one: &image::RgbaImage,
    other: &image::RgbaImage,
) -> Vec<(u32, u32, [u8; 4], [u8; 4])> {
    assert_eq!(one.dimensions(), other.dimensions());
    one.enumerate_pixels()
        .zip(other.pixels())
        .filter(|((_, _, a), b)| a != b)
        .map(|((x, y, a), b)| (x, y, a.0, b.0))
        .collect()
}

#[test]
fn a_line_before_a_run_lies_under_every_quad_of_it() {
    let yellow = gpui_kit::rgba(0xffcc00ff);
    let commands = [
        stroked(
            wire::CanvasShape::Line {
                from: [10., 70.],
                to: [230., 70.],
            },
            None,
            gpui_kit::rgba(0x000000ff),
            4.,
            wire::CanvasLineCap::Butt,
        ),
        filled(rectangle(10., 10., 20., 20.), yellow),
        filled(rectangle(100., 50., 40., 40.), yellow),
    ];
    let before = picture(&commands, painted_one_by_one);
    let after = picture(&commands, crate::render::canvas::paint_canvas_commands);
    let scale = after.width() / 240;
    let at = |x: u32, y: u32| after.get_pixel(x * scale, y * scale).0;
    assert_near(
        at(120, 70),
        [0xff, 0xcc, 0x00, 255],
        "the box over the line",
    );
    assert_near(at(60, 70), [0, 0, 0, 255], "the line beside the box");
    assert_eq!(
        difference(&before, &after),
        Vec::new(),
        "the pixels that differ"
    );
}

#[test]
fn quads_under_one_draw_order_are_the_picture_they_were_one_by_one() {
    for candles in [40, 160] {
        let commands = chart(candles);
        let before = picture(&commands, painted_one_by_one);
        let after = picture(&commands, crate::render::canvas::paint_canvas_commands);
        let ink = before.pixels().filter(|pixel| pixel.0 != WHITE).count();
        assert!(ink > 5_000, "the chart is drawn: {ink} pixels");
        assert_eq!(
            difference(&before, &after),
            Vec::new(),
            "{candles} candles: the pixels that differ"
        );
    }
}

#[test]
fn lines_between_runs_of_quads_lie_over_the_run_before_and_under_the_run_after() {
    let ink = gpui_kit::rgba(0x202020ff);
    let mut commands = vec![
        filled(rectangle(20., 20., 120., 80.), gpui_kit::rgba(0xd03030ff)),
        filled(rectangle(100., 10., 100., 60.), gpui_kit::rgba(0x20a06080)),
    ];
    let corners = [
        [10., 30.],
        [60., 30.],
        [60., 70.],
        [130., 70.],
        [130., 110.],
        [220., 110.],
    ];
    for ends in corners.windows(2) {
        commands.push(stroked(
            wire::CanvasShape::Line {
                from: ends[0],
                to: ends[1],
            },
            None,
            ink,
            4.,
            wire::CanvasLineCap::Butt,
        ));
    }
    commands.push(filled(
        rectangle(40., 0., 30., 140.),
        gpui_kit::rgba(0x3060d080),
    ));
    commands.push(filled(
        rectangle(0., 100., 240., 20.),
        gpui_kit::rgba(0xffcc00ff),
    ));
    let before = picture(&commands, painted_one_by_one);
    let after = picture(&commands, crate::render::canvas::paint_canvas_commands);
    let scale = before.width() / 240;
    let at = |x: u32, y: u32| before.get_pixel(x * scale, y * scale).0;
    assert_near(
        at(100, 70),
        [0x20, 0x20, 0x20, 255],
        "a step over the red box",
    );
    assert_near(at(180, 110), [0xff, 0xcc, 0x00, 255], "the bar over a step");
    assert_eq!(
        difference(&before, &after),
        Vec::new(),
        "the pixels that differ"
    );
}

fn average(
    segments: usize,
    color: gpui_kit::Rgba,
    width: f32,
    cap: wire::CanvasLineCap,
) -> Vec<wire::CanvasCommand> {
    let step = 220. / segments as f32;
    let ends: Vec<[f32; 2]> = (0..=segments)
        .map(|end| {
            [
                8.8 + step * end as f32,
                60.3 + ((end * 7) % 11) as f32 * 2.3,
            ]
        })
        .collect();
    ends.windows(2)
        .map(|ends| {
            stroked(
                wire::CanvasShape::Line {
                    from: ends[0],
                    to: ends[1],
                },
                None,
                color,
                width,
                cap,
            )
        })
        .collect()
}

/// How much of a picture's pixel the lines lie over, counted at 16 by 16 points of it.
fn share_under(lines: &[wire::CanvasCommand], pixel: [u32; 2], scale: f32) -> f32 {
    const SIDE: u32 = 16;
    let lies_under = |at: [f32; 2]| {
        lines.iter().any(|line| {
            let wire::CanvasCommand::Draw {
                shape: wire::CanvasShape::Line { from, to },
                stroke: Some(stroke),
                ..
            } = line
            else {
                return false;
            };
            let along = [to[0] - from[0], to[1] - from[1]];
            let off = [at[0] - from[0], at[1] - from[1]];
            let length = along[0].hypot(along[1]);
            let ahead = (off[0] * along[0] + off[1] * along[1]) / length;
            let aside = (off[0] * along[1] - off[1] * along[0]) / length;
            (0. ..=length).contains(&ahead) && aside.abs() <= stroke.width / 2.
        })
    };
    let at = |pixel: u32, step: u32| (pixel as f32 + (step as f32 + 0.5) / SIDE as f32) / scale;
    let points = (0..SIDE * SIDE).map(|n| [at(pixel[0], n % SIDE), at(pixel[1], n / SIDE)]);
    points.filter(|point| lies_under(*point)).count() as f32 / (SIDE * SIDE) as f32
}

#[test]
fn a_line_in_one_path_is_lighter_only_where_its_segments_drew_too_much() {
    const INK: u8 = 0x40;
    const ROUNDING: u8 = 1;
    for segments in [40, 160] {
        let commands = average(
            segments,
            gpui_kit::rgba(0x404040ff),
            1.25,
            wire::CanvasLineCap::Butt,
        );
        let before = picture(&commands, painted_one_by_one);
        let after = picture(&commands, crate::render::canvas::paint_canvas_commands);
        let ink = before.pixels().filter(|pixel| pixel.0 != WHITE).count();
        assert!(ink > 500, "the line is drawn: {ink} pixels");
        let scale = before.width() as f32 / 240.;
        let mut thinned = difference(&before, &after);
        thinned.retain(|(x, y, before, after)| {
            let under = share_under(&commands, [*x, *y], scale);
            let own = 255. - f32::from(255 - INK) * under;
            let off = |drawn: &[u8; 4]| (f32::from(drawn[0]) - own).abs();
            let lighter = after[0] > before[0].saturating_add(ROUNDING);
            lighter && off(after) >= off(before)
        });
        assert_eq!(
            thinned,
            Vec::new(),
            "{segments} segments: the pixels that lost ink of the line's own"
        );
    }
}

#[test]
fn a_line_of_another_stroke_stays_out_of_the_run() {
    let (black, red) = (gpui_kit::rgba(0x000000ff), gpui_kit::rgba(0xff0000ff));
    let line = |from: [f32; 2], to: [f32; 2], color, width| {
        stroked(
            wire::CanvasShape::Line { from, to },
            None,
            color,
            width,
            wire::CanvasLineCap::Butt,
        )
    };
    let commands = [
        line([20., 40.], [120., 40.], black, 4.),
        line([120., 40.], [220., 40.], red, 4.),
        line([20., 80.], [120., 80.], black, 4.),
        line([120., 80.], [220., 80.], black, 8.),
    ];
    let before = picture(&commands, painted_one_by_one);
    let after = picture(&commands, crate::render::canvas::paint_canvas_commands);
    let scale = after.width() / 240;
    let at = |x: u32, y: u32| after.get_pixel(x * scale, y * scale).0;
    assert_near(at(170, 40), RED, "the second line keeps its colour");
    assert_near(
        at(170, 77),
        [0, 0, 0, 255],
        "the wider line keeps its width",
    );
    assert_near(at(70, 77), WHITE, "the narrower line keeps its width");
    assert_eq!(
        difference(&before, &after),
        Vec::new(),
        "the pixels that differ"
    );
}

#[test]
fn round_capped_lines_are_the_picture_they_were() {
    for segments in [40, 160] {
        let commands = average(
            segments,
            gpui_kit::rgba(0xe0a000b0),
            2.,
            wire::CanvasLineCap::Round,
        );
        let before = picture(&commands, painted_one_by_one);
        let after = picture(&commands, crate::render::canvas::paint_canvas_commands);
        let ink = before.pixels().filter(|pixel| pixel.0 != WHITE).count();
        assert!(ink > 500, "the line is drawn: {ink} pixels");
        assert_eq!(
            difference(&before, &after),
            Vec::new(),
            "{segments} segments: the pixels that differ"
        );
    }
}

const PAST_SIXTEEN_BIT_INDICES: usize = (u16::MAX as usize + 1) / 4 + 1;

#[test]
fn a_path_takes_more_vertices_than_sixteen_bit_indices_hold() {
    let mut path = gpui_kit::PathBuilder::stroke(px(1.));
    for line in 0..PAST_SIXTEEN_BIT_INDICES {
        let y = line as f32 / 1000.;
        path.move_to(point(px(0.), px(y)));
        path.line_to(point(px(10.), px(y)));
    }
    assert!(path.build().is_ok());
}

#[test]
fn a_dash_array_that_draws_nothing_strokes_the_line_whole() {
    for dashes in [vec![0.], vec![0., 0.], vec![5., -5.], vec![f32::NAN, 2.]] {
        let mut path = gpui_kit::PathBuilder::stroke(px(1.))
            .dash_array(&dashes.iter().map(|d| px(*d)).collect::<Vec<_>>());
        path.move_to(point(px(0.), px(0.)));
        path.line_to(point(px(10.), px(0.)));
        assert!(path.build().is_ok(), "{dashes:?}");
    }
}

#[test]
fn a_run_past_sixteen_bit_indices_paints_every_line() {
    let black = gpui_kit::rgba(0x000000ff);
    let line = |from: [f32; 2], to: [f32; 2]| {
        stroked(
            wire::CanvasShape::Line { from, to },
            None,
            black,
            4.,
            wire::CanvasLineCap::Butt,
        )
    };
    let mut commands: Vec<_> = (0..PAST_SIXTEEN_BIT_INDICES)
        .map(|at| match at % 2 {
            0 => line([20., 20.], [120., 20.]),
            _ => line([120., 20.], [20., 20.]),
        })
        .collect();
    commands.push(line([20., 20.], [20., 120.]));
    let after = picture(&commands, crate::render::canvas::paint_canvas_commands);
    let scale = after.width() / 240;
    let at = |x: u32, y: u32| after.get_pixel(x * scale, y * scale).0;
    assert_near(at(70, 20), [0, 0, 0, 255], "the first path's lines");
    assert_near(at(20, 100), [0, 0, 0, 255], "the line past the first path");
}

#[test]
fn a_picture_taller_than_its_square_box_is_cut_to_the_box() {
    let [left, middle, under] = portrait_in_a_square(wire::ImageObjectFit::Cover);
    let painted = format!("left edge {left:?}, middle {middle:?}, under the box {under:?}");
    assert_near(middle, RED, &painted);
    assert_near(left, RED, &painted);
    assert_near(under, WHITE, &painted);
}

#[test]
fn a_picture_taller_than_its_square_box_is_held_whole_inside_the_box() {
    let [left, middle, under] = portrait_in_a_square(wire::ImageObjectFit::Contain);
    let painted = format!("left edge {left:?}, middle {middle:?}, under the box {under:?}");
    assert_near(middle, RED, &painted);
    assert_near(left, BLUE, &painted);
    assert_near(under, WHITE, &painted);
}

#[test]
fn a_picture_given_only_its_width_takes_its_height_from_its_own_shape() {
    let picture = wire::Node::Image {
        id: Some(named_id("picture")),
        hash: 9,
        data: Some(wire::ImageData::Rgba {
            width: 30,
            height: 40,
            pixels: RED.repeat(30 * 40),
        }),
        label: None,
        image_style: wire::ImageStyle {
            grayscale: false,
            object_fit: wire::ImageObjectFit::Contain,
        },
        loading: false,
        fallback: false,
        state_children: Vec::new(),
        style: crate::render::test_style(div().w(px(30.)).style().clone()),
        interactivity: Default::default(),
        plays: None,
    };
    let [low, under, beside] = painted_at(div(), picture, [(15, 37), (15, 47), (45, 20)]);
    let painted = format!("low in it {low:?}, under it {under:?}, beside it {beside:?}");
    assert_near(low, RED, &painted);
    assert_near(under, WHITE, &painted);
    assert_near(beside, WHITE, &painted);
}

fn portrait_in_a_square(object_fit: wire::ImageObjectFit) -> [[u8; 4]; 3] {
    let picture = wire::Node::Image {
        id: Some(named_id("picture")),
        hash: 8,
        data: Some(wire::ImageData::Rgba {
            width: 30,
            height: 40,
            pixels: RED.repeat(30 * 40),
        }),
        label: None,
        image_style: wire::ImageStyle {
            grayscale: false,
            object_fit,
        },
        loading: false,
        fallback: false,
        state_children: Vec::new(),
        style: crate::render::test_style(div().size_full().style().clone()),
        interactivity: Default::default(),
        plays: None,
    };
    let face = wire::Node::Container(view_wire::ContainerNode {
        id: Some(named_id("face")),
        style: crate::render::test_style(
            div()
                .size(px(40.))
                .flex()
                .items_center()
                .justify_center()
                .bg(rgb(0x0000ff))
                .style()
                .clone(),
        ),
        interactivity: Default::default(),
        children: vec![picture],
    });
    painted_at(div(), face, [(2, 20), (20, 20), (20, 47)])
}

#[test]
fn a_renderer_has_the_device_to_itself_until_the_last_of_its_thread_goes() {
    let another_thread_may_draw = || {
        let asked = std::thread::spawn(|| HeadlessTurn::try_take().is_some());
        asked.join().unwrap()
    };
    let first = gpui_wgpu::WgpuHeadlessRenderer::new().unwrap();
    let second = gpui_wgpu::WgpuHeadlessRenderer::new().unwrap();
    assert!(!another_thread_may_draw(), "beside two renderers");
    drop(first);
    assert!(!another_thread_may_draw(), "beside the one that is left");
    drop(second);
}

#[test]
fn a_window_of_which_parts_are_drawn_is_as_one_drawn_whole() {
    use gpui_kit::{Bounds, ContentMask, Corners, DevicePixels, Point, Quad, ScaledPixels, Scene};
    let window = Bounds::new(Point::default(), size(ScaledPixels(64.), ScaledPixels(48.)));
    let marks = |step: usize| {
        let along = 5. * step as f32;
        [
            (3. + along, 2., 9.),
            (50. - along, 18., 5.),
            (8. + along, 34., 7.),
        ]
        .map(|(x, y, side)| {
            let at = point(ScaledPixels(x), ScaledPixels(y));
            Bounds::new(at, size(ScaledPixels(side), ScaledPixels(side)))
        })
    };
    let scene = |step: usize| {
        let mut scene = Scene::default();
        let marks = marks(step).map(|mark| (mark, 0xff000099));
        for (bounds, colour) in [(window, 0x2244ccff)].into_iter().chain(marks) {
            scene.insert_primitive(Quad {
                bounds,
                content_mask: ContentMask { bounds: window },
                background: gpui_kit::rgba(colour).into(),
                corner_radii: Corners::all(ScaledPixels(if bounds == window { 0. } else { 3. })),
                ..Default::default()
            });
        }
        scene.finish();
        scene
    };
    let extent = size(DevicePixels(64), DevicePixels(48));
    let mut shown = gpui_wgpu::WgpuHeadlessRenderer::new().unwrap();
    let mut whole = gpui_wgpu::WgpuHeadlessRenderer::new().unwrap();
    for step in 0..9_usize {
        let (before, now) = (marks(step.saturating_sub(1)), marks(step));
        let changed: [_; 3] =
            std::array::from_fn(|mark| before[mark].union(&now[mark]).dilate(ScaledPixels(1.)));
        let shown = shown.render_changed_to_image(&scene(step), extent, &changed);
        let whole = whole.render_scene_to_image(&scene(step), extent);
        assert!(shown.unwrap() == whole.unwrap(), "step {step}");
    }
    let last = shown.render_changed_to_image(&scene(0), extent, &marks(0));
    let whole = whole.render_scene_to_image(&scene(0), extent);
    assert!(last.unwrap() != whole.unwrap(), "what no box holds stands");
}
