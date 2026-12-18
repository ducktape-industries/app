//! The reader's zoom (the text size) between a view's pixels and the window's: the tree draws
//! every length a view writes times the zoom, so what the host measures goes back divided by it.
use view_wire as wire;
use view_wire::gpui::{Pixels, Point, px};

pub(crate) fn in_view_pixels(mut event: wire::Event, zoom: Option<f32>) -> wire::Event {
    let Some(by) = zoom else {
        return event;
    };
    let length = |value: &mut Pixels| *value = px(f32::from(*value) / by);
    let point = |at: &mut Point<Pixels>| {
        length(&mut at.x);
        length(&mut at.y);
    };
    match &mut event {
        wire::Event::Click { event, .. } | wire::Event::AuxClick { event, .. } => match event {
            wire::click::Click::Mouse { down, up, .. } => {
                point(&mut down.position);
                point(&mut up.position);
            }
            wire::click::Click::Keyboard { bounds, .. } => {
                point(&mut bounds.origin);
                length(&mut bounds.size.width);
                length(&mut bounds.size.height);
            }
            wire::click::Click::Touch { position, .. } => point(position),
        },
        wire::Event::MouseDown { event, .. } | wire::Event::MouseDownOut { event, .. } => {
            point(&mut event.position);
        }
        wire::Event::MouseUp { event, .. } | wire::Event::MouseUpOut { event, .. } => {
            point(&mut event.position);
        }
        wire::Event::MouseMove { event, .. } => point(&mut event.position),
        wire::Event::MouseExit { event, .. } => point(&mut event.position),
        wire::Event::MousePressure { event, .. } => point(&mut event.position),
        wire::Event::Pinch { event, .. } => point(&mut event.position),
        wire::Event::RichTextHover { event, .. } => point(&mut event.position),
        wire::Event::ScrollWheel { event, .. } => {
            point(&mut event.position);
            if let wire::mouse::ScrollDelta::Pixels { x, y } = &mut event.delta {
                *x /= by;
                *y /= by;
            }
        }
        wire::Event::Bounds {
            x,
            y,
            width,
            height,
            ..
        } => {
            for value in [x, y, width, height] {
                *value /= by;
            }
        }
        wire::Event::Drag { dx, dy, .. } => {
            *dx /= f64::from(by);
            *dy /= f64::from(by);
        }
        wire::Event::ScrollOffset { x, y, .. } => {
            *x /= by;
            *y /= by;
        }
        wire::Event::UniformListRange { item_height, .. } => *item_height /= by,
        _ => {}
    }
    event
}

pub(crate) fn viewport_in_view_pixels(width: f32, height: f32, zoom: Option<f32>) -> (f32, f32) {
    let by = zoom.unwrap_or(1.);
    (width / by, height / by)
}

pub(crate) fn place_in_view_pixels((x, y): (f32, f32), zoom: Option<f32>) -> (f32, f32) {
    let by = zoom.unwrap_or(1.);
    (x / by, y / by)
}

pub(crate) fn body_in_window_pixels((width, height): (f32, f32), zoom: Option<f32>) -> (f32, f32) {
    let by = zoom.unwrap_or(1.);
    (width * by, height * by)
}

pub(crate) fn canvas_in_window_pixels(
    commands: &[wire::CanvasCommand],
    zoom: Option<f32>,
) -> Vec<wire::CanvasCommand> {
    let mut commands = commands.to_vec();
    let Some(by) = zoom else {
        return commands;
    };
    let pair = |at: &mut [f32; 2]| at.iter_mut().for_each(|value| *value *= by);
    let each = |values: &mut [f32]| values.iter_mut().for_each(|value| *value *= by);
    for command in &mut commands {
        match command {
            wire::CanvasCommand::Draw { shape, stroke, .. } => {
                match shape {
                    wire::CanvasShape::Rectangle {
                        position,
                        size,
                        radius,
                    } => {
                        pair(position);
                        pair(size);
                        each(radius);
                    }
                    wire::CanvasShape::Circle { center, radius } => {
                        pair(center);
                        *radius *= by;
                    }
                    wire::CanvasShape::Line { from, to } => {
                        pair(from);
                        pair(to);
                    }
                    wire::CanvasShape::Path(segments) => {
                        for segment in segments {
                            segment_in_window_pixels(segment, by);
                        }
                    }
                }
                if let Some(stroke) = stroke {
                    stroke.width *= by;
                    each(&mut stroke.dash);
                    stroke.dash_offset = (stroke.dash_offset as f32 * by).round() as u32;
                }
            }
            wire::CanvasCommand::Push {
                translate, clip, ..
            } => {
                pair(translate);
                if let Some(clip) = clip {
                    each(clip);
                }
            }
            wire::CanvasCommand::Pop => {}
        }
    }
    commands
}

fn segment_in_window_pixels(segment: &mut wire::CanvasSegment, by: f32) {
    let pair = |at: &mut [f32; 2]| at.iter_mut().for_each(|value| *value *= by);
    match segment {
        wire::CanvasSegment::Rectangle {
            position,
            size,
            radius,
        } => {
            pair(position);
            pair(size);
            radius.iter_mut().for_each(|value| *value *= by);
        }
        wire::CanvasSegment::Circle { center, radius }
        | wire::CanvasSegment::Arc { center, radius, .. } => {
            pair(center);
            *radius *= by;
        }
        wire::CanvasSegment::Move(at) | wire::CanvasSegment::Line(at) => pair(at),
        wire::CanvasSegment::ArcTo { a, b, radius } => {
            pair(a);
            pair(b);
            *radius *= by;
        }
        wire::CanvasSegment::Ellipse { center, radius, .. } => {
            pair(center);
            pair(radius);
        }
        wire::CanvasSegment::Bezier { a, b, end } => {
            pair(a);
            pair(b);
            pair(end);
        }
        wire::CanvasSegment::Quadratic { control, end } => {
            pair(control);
            pair(end);
        }
        wire::CanvasSegment::Close => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{AbsoluteLength, DefiniteLength, Styled, div};
    use std::sync::Arc;

    const LARGER_TEXT: f32 = 23. / 17.;

    fn drawn_bottom_padding(view_pixels: f32, zoom: Option<f32>) -> f32 {
        let authored = Arc::new(div().pb(gpui_kit::px(view_pixels)).style().clone());
        match super::super::scaled(authored, zoom).padding.bottom {
            Some(DefiniteLength::Absolute(AbsoluteLength::Pixels(drawn))) => f32::from(drawn),
            other => panic!("padding drawn as {other:?}"),
        }
    }

    fn measured(height: f32) -> wire::Event {
        wire::Event::Bounds {
            handler: 1,
            x: 0.,
            y: 400.,
            width: 500.,
            height,
        }
    }

    #[test]
    fn a_measured_height_written_back_as_padding_draws_at_the_measured_height() {
        for zoom in [None, Some(19. / 17.), Some(LARGER_TEXT)] {
            let composer_drawn = 137.;
            let wire::Event::Bounds { height, .. } = in_view_pixels(measured(composer_drawn), zoom)
            else {
                unreachable!()
            };
            let reserved = drawn_bottom_padding(height, zoom);
            assert!(
                (reserved - composer_drawn).abs() < 0.01,
                "zoom {zoom:?} reserves {reserved} under a {composer_drawn} composer"
            );
        }
    }

    #[test]
    fn a_pointer_lands_inside_the_bounds_it_was_measured_against() {
        let touched = wire::Event::Click {
            handler: 2,
            event: wire::click::Click::Touch {
                position: Point {
                    x: px(270.),
                    y: px(540.),
                },
                tap_count: 1,
                long_press: false,
            },
        };
        let wire::Event::Click {
            event: wire::click::Click::Touch { position, .. },
            ..
        } = in_view_pixels(touched.clone(), Some(1.35))
        else {
            unreachable!()
        };
        assert!((f32::from(position.x) - 200.).abs() < 0.01);
        assert!((f32::from(position.y) - 400.).abs() < 0.01);
        assert_eq!(in_view_pixels(touched.clone(), None), touched);
        let wire::Event::Bounds { x, y, .. } = in_view_pixels(measured(10.), Some(1.35)) else {
            unreachable!()
        };
        assert_eq!((x, y.round()), (0., 296.));
    }

    #[test]
    fn the_viewport_is_the_window_over_the_zoom() {
        assert_eq!(viewport_in_view_pixels(1620., 540., Some(2.)), (810., 270.));
        assert_eq!(viewport_in_view_pixels(1620., 540., None), (1620., 540.));
        assert_eq!(
            body_in_window_pixels(viewport_in_view_pixels(1620., 540., Some(2.)), Some(2.)),
            (1620., 540.)
        );
    }

    #[test]
    fn a_canvas_draws_its_view_pixels_times_the_zoom() {
        let drawn = vec![
            wire::CanvasCommand::Draw {
                shape: wire::CanvasShape::Rectangle {
                    position: [10., 20.],
                    size: [100., 50.],
                    radius: [4.; 4],
                },
                fill: None,
                even_odd: false,
                stroke: Some(wire::CanvasStroke {
                    color: Default::default(),
                    width: 2.,
                    cap: wire::CanvasLineCap::Butt,
                    join: wire::CanvasLineJoin::Miter,
                    dash: vec![3., 1.],
                    dash_offset: 2,
                }),
            },
            wire::CanvasCommand::Push {
                translate: [5., 5.],
                rotate: 0.5,
                scale: [2., 2.],
                clip: Some([0., 0., 10., 10.]),
            },
            wire::CanvasCommand::Draw {
                shape: wire::CanvasShape::Path(vec![
                    wire::CanvasSegment::Move([1., 1.]),
                    wire::CanvasSegment::Arc {
                        center: [3., 3.],
                        radius: 1.,
                        start: 0.,
                        end: 1.,
                    },
                ]),
                fill: None,
                even_odd: false,
                stroke: None,
            },
            wire::CanvasCommand::Pop,
        ];
        assert_eq!(canvas_in_window_pixels(&drawn, None), drawn);
        let zoomed = canvas_in_window_pixels(&drawn, Some(2.));
        let wire::CanvasCommand::Draw {
            shape:
                wire::CanvasShape::Rectangle {
                    position,
                    size,
                    radius,
                },
            stroke: Some(stroke),
            ..
        } = &zoomed[0]
        else {
            unreachable!()
        };
        assert_eq!(
            (*position, *size, *radius),
            ([20., 40.], [200., 100.], [8.; 4])
        );
        assert_eq!(
            (stroke.width, stroke.dash.clone(), stroke.dash_offset),
            (4., vec![6., 2.], 4)
        );
        let wire::CanvasCommand::Push {
            translate,
            rotate,
            scale,
            clip,
        } = &zoomed[1]
        else {
            unreachable!()
        };
        assert_eq!(
            (*translate, *rotate, *scale, *clip),
            ([10., 10.], 0.5, [2., 2.], Some([0., 0., 20., 20.]))
        );
        let wire::CanvasCommand::Draw {
            shape: wire::CanvasShape::Path(segments),
            ..
        } = &zoomed[2]
        else {
            unreachable!()
        };
        assert_eq!(
            segments,
            &vec![
                wire::CanvasSegment::Move([2., 2.]),
                wire::CanvasSegment::Arc {
                    center: [6., 6.],
                    radius: 2.,
                    start: 0.,
                    end: 1.,
                },
            ]
        );
    }
}
