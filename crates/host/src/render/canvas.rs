//! The Canvas node's two painters: `paint_canvas_commands` paints every Draw as gpui quads and
//! tessellated paths; `canvas_svg` rasterizes only what gpui paths cannot carry (a transform or
//! clip from Push, a dash offset). Both trace a shape through one `Trace`.
use super::*;

pub(super) fn native_canvas_commands(commands: &[wire::CanvasCommand]) -> bool {
    commands.iter().all(|command| match command {
        wire::CanvasCommand::Draw { stroke, .. } => {
            stroke.as_ref().is_none_or(|s| s.dash_offset == 0)
        }
        wire::CanvasCommand::Push { .. } | wire::CanvasCommand::Pop => false,
    })
}

pub(super) fn paint_canvas_commands(
    commands: &[wire::CanvasCommand],
    origin: Point<Pixels>,
    window: &mut Window,
) {
    let mut rest = commands;
    while let Some(first) = rest.first() {
        let mut run = 0;
        let mut around: Option<Bounds<Pixels>> = None;
        for quad in rest.iter().map_while(|command| quad(command, origin)) {
            around = Some(around.map_or(quad.bounds, |around| around.union(&quad.bounds)));
            run += 1;
        }
        if let Some(around) = around {
            let (quads, after) = rest.split_at(run);
            window.paint_layer(around, |window| {
                for quad in quads.iter().filter_map(|command| quad(command, origin)) {
                    window.paint_quad(quad);
                }
            });
            rest = after;
            continue;
        }
        let Some((from, to, stroke)) = line(first) else {
            paint_shape(first, origin, window);
            rest = &rest[1..];
            continue;
        };
        let position = |p: [f32; 2]| origin + point(px(p[0]), px(p[1]));
        let mut run = 1;
        let mut end = to;
        if stroke.cap == wire::CanvasLineCap::Butt {
            for (from, to, next) in rest[1..].iter().map_while(line) {
                if from != end || next != stroke {
                    break;
                }
                end = to;
                run += 1;
            }
        }
        let (lines, after) = rest.split_at(run);
        rest = after;
        let mut path = gpui_kit::PathBuilder::stroke(px(stroke.width));
        for (from, to, _) in lines.iter().filter_map(line) {
            path.move_to(position(from));
            path.line_to(position(to));
        }
        if let Ok(path) = path.build() {
            window.paint_path(path, super::gpui_of::hsla(stroke.color));
        }
        if stroke.cap == wire::CanvasLineCap::Round {
            let r = stroke.width / 2.;
            for p in [from, to] {
                window.paint_quad(
                    fill(
                        Bounds::new(position([p[0] - r, p[1] - r]), size(px(2. * r), px(2. * r))),
                        super::gpui_of::hsla(stroke.color),
                    )
                    .corner_radii(px(r)),
                );
            }
        }
    }
}

fn paint_shape(command: &wire::CanvasCommand, origin: Point<Pixels>, window: &mut Window) {
    let wire::CanvasCommand::Draw {
        shape,
        fill,
        even_odd,
        stroke,
    } = command
    else {
        return;
    };
    if let Some(color) = fill {
        let rule = match even_odd {
            true => gpui_kit::FillRule::EvenOdd,
            false => gpui_kit::FillRule::NonZero,
        };
        let options = gpui_kit::FillOptions::default().with_fill_rule(rule);
        let mut traced = Native {
            path: gpui_kit::PathBuilder::fill().with_style(gpui_kit::PathStyle::Fill(options)),
            origin,
        };
        trace(shape, &mut traced);
        if let Ok(path) = traced.path.build() {
            window.paint_path(path, super::gpui_of::hsla(*color));
        }
    }
    let Some(stroke) = stroke else {
        return;
    };
    let cap = match stroke.cap {
        wire::CanvasLineCap::Butt => gpui_kit::LineCap::Butt,
        wire::CanvasLineCap::Square => gpui_kit::LineCap::Square,
        wire::CanvasLineCap::Round => gpui_kit::LineCap::Round,
    };
    let join = match stroke.join {
        wire::CanvasLineJoin::Miter => gpui_kit::LineJoin::Miter,
        wire::CanvasLineJoin::Round => gpui_kit::LineJoin::Round,
        wire::CanvasLineJoin::Bevel => gpui_kit::LineJoin::Bevel,
    };
    let options = gpui_kit::StrokeOptions::default()
        .with_line_width(stroke.width)
        .with_line_cap(cap)
        .with_line_join(join);
    let mut path = gpui_kit::PathBuilder::stroke(px(stroke.width))
        .with_style(gpui_kit::PathStyle::Stroke(options));
    if !stroke.dash.is_empty() {
        path = path.dash_array(&stroke.dash.iter().map(|d| px(*d)).collect::<Vec<_>>());
    }
    let mut traced = Native { path, origin };
    trace(shape, &mut traced);
    if let Ok(path) = traced.path.build() {
        window.paint_path(path, super::gpui_of::hsla(stroke.color));
    }
}

pub(super) trait Trace {
    fn move_to(&mut self, to: [f32; 2]);
    fn line_to(&mut self, to: [f32; 2]);
    fn quad_to(&mut self, control: [f32; 2], to: [f32; 2]);
    fn cubic_to(&mut self, a: [f32; 2], b: [f32; 2], to: [f32; 2]);
    fn arc_to(&mut self, radius: [f32; 2], rotation: f32, large: bool, sweep: bool, to: [f32; 2]);
    fn close(&mut self);
}

impl Trace for String {
    fn move_to(&mut self, [x, y]: [f32; 2]) {
        use std::fmt::Write;
        let _ = write!(self, "M{x} {y} ");
    }
    fn line_to(&mut self, [x, y]: [f32; 2]) {
        use std::fmt::Write;
        let _ = write!(self, "L{x} {y} ");
    }
    fn quad_to(&mut self, [cx, cy]: [f32; 2], [x, y]: [f32; 2]) {
        use std::fmt::Write;
        let _ = write!(self, "Q{cx} {cy} {x} {y} ");
    }
    fn cubic_to(&mut self, a: [f32; 2], b: [f32; 2], to: [f32; 2]) {
        use std::fmt::Write;
        let _ = write!(
            self,
            "C{} {} {} {} {} {} ",
            a[0], a[1], b[0], b[1], to[0], to[1]
        );
    }
    fn arc_to(
        &mut self,
        [rx, ry]: [f32; 2],
        rotation: f32,
        large: bool,
        sweep: bool,
        [x, y]: [f32; 2],
    ) {
        use std::fmt::Write;
        let _ = write!(
            self,
            "A{rx} {ry} {rotation} {} {} {x} {y} ",
            i32::from(large),
            i32::from(sweep)
        );
    }
    fn close(&mut self) {
        self.push_str("Z ");
    }
}

struct Native {
    path: gpui_kit::PathBuilder,
    origin: Point<Pixels>,
}

impl Native {
    fn at(&self, p: [f32; 2]) -> Point<Pixels> {
        self.origin + point(px(p[0]), px(p[1]))
    }
}

impl Trace for Native {
    fn move_to(&mut self, to: [f32; 2]) {
        let to = self.at(to);
        self.path.move_to(to);
    }
    fn line_to(&mut self, to: [f32; 2]) {
        let to = self.at(to);
        self.path.line_to(to);
    }
    fn quad_to(&mut self, control: [f32; 2], to: [f32; 2]) {
        let (control, to) = (self.at(control), self.at(to));
        self.path.curve_to(to, control);
    }
    fn cubic_to(&mut self, a: [f32; 2], b: [f32; 2], to: [f32; 2]) {
        let (a, b, to) = (self.at(a), self.at(b), self.at(to));
        self.path.cubic_bezier_to(to, a, b);
    }
    fn arc_to(&mut self, radius: [f32; 2], rotation: f32, large: bool, sweep: bool, to: [f32; 2]) {
        let to = self.at(to);
        self.path.arc_to(
            point(px(radius[0]), px(radius[1])),
            px(rotation),
            large,
            sweep,
            to,
        );
    }
    fn close(&mut self) {
        self.path.close();
    }
}

fn line(command: &wire::CanvasCommand) -> Option<([f32; 2], [f32; 2], &wire::CanvasStroke)> {
    match command {
        wire::CanvasCommand::Draw {
            shape: wire::CanvasShape::Line { from, to },
            stroke: Some(stroke),
            ..
        } => {
            let plain = stroke.dash.is_empty() && stroke.cap != wire::CanvasLineCap::Square;
            plain.then_some((*from, *to, stroke))
        }
        _ => None,
    }
}

fn quad(command: &wire::CanvasCommand, origin: Point<Pixels>) -> Option<gpui_kit::PaintQuad> {
    let wire::CanvasCommand::Draw {
        shape,
        fill: background,
        stroke,
        ..
    } = command
    else {
        return None;
    };
    let dashed = stroke.as_ref().is_some_and(|s| !s.dash.is_empty());
    if dashed {
        return None;
    }
    let position = |p: [f32; 2]| origin + point(px(p[0]), px(p[1]));
    let (bounds, radius) = match shape {
        wire::CanvasShape::Rectangle {
            position: p,
            size: s,
            radius,
        } if radius.iter().all(|r| *r == radius[0]) => (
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
        wire::CanvasShape::Rectangle { .. }
        | wire::CanvasShape::Line { .. }
        | wire::CanvasShape::Path(_) => return None,
    };
    let border = stroke.as_ref().map_or(0., |s| s.width);
    let expanded = Bounds::new(
        bounds.origin - point(px(border / 2.), px(border / 2.)),
        bounds.size + size(px(border), px(border)),
    );
    let color = background.map(super::gpui_of::hsla).unwrap_or_default();
    let border_color = stroke
        .as_ref()
        .map(|s| super::gpui_of::hsla(s.color))
        .unwrap_or_default();
    Some(
        fill(expanded, color)
            .corner_radii(px(radius + border / 2.))
            .border_widths(px(border))
            .border_color(border_color),
    )
}

fn svg_color(color: view_wire::gpui::Hsla) -> String {
    let color = color.to_rgb();
    let (r, g, b, a) = (color.r, color.g, color.b, color.a);
    format!(
        "rgba({},{},{},{a})",
        (r * 255.0) as u8,
        (g * 255.0) as u8,
        (b * 255.0) as u8
    )
}

pub(super) fn canvas_svg(commands: &[wire::CanvasCommand], width: f32, height: f32) -> Vec<u8> {
    use std::fmt::Write;
    let mut svg =
        format!("<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{width}\" height=\"{height}\">");
    let mut depth = 0;
    for (index, command) in commands.iter().enumerate() {
        match command {
            wire::CanvasCommand::Push {
                translate,
                rotate,
                scale,
                clip,
            } => {
                let _ = write!(
                    svg,
                    "<g transform=\"translate({} {}) rotate({}) scale({} {})\">",
                    translate[0],
                    translate[1],
                    rotate.to_degrees(),
                    scale[0],
                    scale[1]
                );
                if let Some([x, y, w, h]) = clip {
                    let _ = write!(
                        svg,
                        "<defs><clipPath id=\"c{index}\"><rect x=\"{x}\" y=\"{y}\" width=\"{w}\" height=\"{h}\"/></clipPath></defs><g clip-path=\"url(#c{index})\">"
                    );
                } else {
                    svg.push_str("<g>");
                }
                depth += 1;
            }
            wire::CanvasCommand::Pop => {
                if depth > 0 {
                    svg.push_str("</g></g>");
                    depth -= 1;
                }
            }
            wire::CanvasCommand::Draw {
                shape,
                fill,
                even_odd,
                stroke,
            } => {
                let mut path = String::new();
                trace(shape, &mut path);
                let color = fill.map(svg_color).unwrap_or_else(|| "none".into());
                let rule = match even_odd {
                    true => "evenodd",
                    false => "nonzero",
                };
                let _ = write!(
                    svg,
                    "<path d=\"{path}\" fill=\"{color}\" fill-rule=\"{rule}\""
                );
                if let Some(stroke) = stroke {
                    let cap = match stroke.cap {
                        wire::CanvasLineCap::Butt => "butt",
                        wire::CanvasLineCap::Square => "square",
                        wire::CanvasLineCap::Round => "round",
                    };
                    let join = match stroke.join {
                        wire::CanvasLineJoin::Miter => "miter",
                        wire::CanvasLineJoin::Round => "round",
                        wire::CanvasLineJoin::Bevel => "bevel",
                    };
                    let dash = stroke
                        .dash
                        .iter()
                        .map(f32::to_string)
                        .collect::<Vec<_>>()
                        .join(" ");
                    let _ = write!(
                        svg,
                        " stroke=\"{}\" stroke-width=\"{}\" stroke-linecap=\"{cap}\" stroke-linejoin=\"{join}\" stroke-dasharray=\"{dash}\" stroke-dashoffset=\"{}\"",
                        svg_color(stroke.color),
                        stroke.width,
                        stroke.dash_offset
                    );
                }
                svg.push_str("/>");
            }
        }
    }
    for _ in 0..depth {
        svg.push_str("</g></g>");
    }
    svg.push_str("</svg>");
    svg.into_bytes()
}

fn trace(shape: &wire::CanvasShape, path: &mut impl Trace) {
    let segments = match shape {
        wire::CanvasShape::Rectangle {
            position,
            size,
            radius,
        } => vec![wire::CanvasSegment::Rectangle {
            position: *position,
            size: *size,
            radius: *radius,
        }],
        wire::CanvasShape::Circle { center, radius } => vec![wire::CanvasSegment::Circle {
            center: *center,
            radius: *radius,
        }],
        wire::CanvasShape::Line { from, to } => vec![
            wire::CanvasSegment::Move(*from),
            wire::CanvasSegment::Line(*to),
        ],
        wire::CanvasShape::Path(segments) => segments.clone(),
    };
    let mut cursor = [0.0, 0.0];
    let mut origin = cursor;
    for segment in segments {
        match segment {
            wire::CanvasSegment::Move(to) => {
                path.move_to(to);
                cursor = to;
                origin = cursor;
            }
            wire::CanvasSegment::Line(to) => {
                path.line_to(to);
                cursor = to;
            }
            wire::CanvasSegment::Close => {
                path.close();
                cursor = origin;
            }
            wire::CanvasSegment::Rectangle {
                position: [x, y],
                size: [w, h],
                radius: [tl, tr, br, bl],
            } => {
                path.move_to([x + tl, y]);
                path.line_to([x + w - tr, y]);
                path.quad_to([x + w, y], [x + w, y + tr]);
                path.line_to([x + w, y + h - br]);
                path.quad_to([x + w, y + h], [x + w - br, y + h]);
                path.line_to([x + bl, y + h]);
                path.quad_to([x, y + h], [x, y + h - bl]);
                path.line_to([x, y + tl]);
                path.quad_to([x, y], [x + tl, y]);
                path.close();
            }
            wire::CanvasSegment::Circle {
                center: [x, y],
                radius,
            } => {
                path.move_to([x - radius, y]);
                path.arc_to([radius, radius], 0.0, true, false, [x + radius, y]);
                path.arc_to([radius, radius], 0.0, true, false, [x - radius, y]);
                path.close();
            }
            wire::CanvasSegment::Bezier { a, b, end } => {
                path.cubic_to(a, b, end);
                cursor = end;
            }
            wire::CanvasSegment::Quadratic { control, end } => {
                path.quad_to(control, end);
                cursor = end;
            }
            wire::CanvasSegment::Arc {
                center,
                radius,
                start,
                end,
            } => {
                append_arc(path, center, [radius, radius], 0.0, start, end);
                cursor = [
                    center[0] + radius * end.cos(),
                    center[1] + radius * end.sin(),
                ];
            }
            wire::CanvasSegment::Ellipse {
                center,
                radius,
                rotation,
                start,
                end,
            } => {
                append_arc(path, center, radius, rotation, start, end);
                cursor = [
                    center[0] + radius[0] * end.cos() * rotation.cos()
                        - radius[1] * end.sin() * rotation.sin(),
                    center[1]
                        + radius[0] * end.cos() * rotation.sin()
                        + radius[1] * end.sin() * rotation.cos(),
                ];
            }
            wire::CanvasSegment::ArcTo { a, b, radius } => {
                cursor = append_arc_to(path, cursor, a, b, radius);
            }
        }
    }
}

pub(super) fn append_arc(
    path: &mut impl Trace,
    center: [f32; 2],
    radius: [f32; 2],
    rotation: f32,
    start: f32,
    end: f32,
) {
    let point = |angle: f32| {
        let x = radius[0] * angle.cos();
        let y = radius[1] * angle.sin();
        [
            center[0] + x * rotation.cos() - y * rotation.sin(),
            center[1] + x * rotation.sin() + y * rotation.cos(),
        ]
    };
    use std::f32::consts::{PI, TAU};
    let a = point(start);
    let sweep = end >= start;
    path.move_to(a);
    let turned = (end - start).abs();
    let past_a_turn = turned > TAU;
    let swept = match past_a_turn {
        true => (TAU + turned % TAU).copysign(end - start),
        false => end - start,
    };
    let steps = (swept.abs() / PI).ceil().max(1.0) as usize;
    for index in 1..=steps {
        let b = point(start + swept * index as f32 / steps as f32);
        path.arc_to(radius, rotation.to_degrees(), false, sweep, b);
    }
}

pub(super) fn append_arc_to(
    path: &mut impl Trace,
    current: [f32; 2],
    a: [f32; 2],
    b: [f32; 2],
    radius: f32,
) -> [f32; 2] {
    let from = [current[0] - a[0], current[1] - a[1]];
    let to = [b[0] - a[0], b[1] - a[1]];
    let first = from[0].hypot(from[1]);
    let second = to[0].hypot(to[1]);
    let cross = from[0] * to[1] - from[1] * to[0];
    let degenerate = radius <= 0.0
        || first < f32::EPSILON
        || second < f32::EPSILON
        || cross.abs() < f32::EPSILON;
    if degenerate {
        path.line_to(a);
        return a;
    }
    let from = [from[0] / first, from[1] / first];
    let to = [to[0] / second, to[1] / second];
    let angle = (from[0] * to[0] + from[1] * to[1]).clamp(-1.0, 1.0).acos();
    let distance = radius / (angle / 2.0).tan();
    let enter = [a[0] + from[0] * distance, a[1] + from[1] * distance];
    let exit = [a[0] + to[0] * distance, a[1] + to[1] * distance];
    path.line_to(enter);
    path.arc_to([radius, radius], 0.0, false, cross < 0.0, exit);
    exit
}
