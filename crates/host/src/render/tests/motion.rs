//! A node's declared motion, read off gpui's scene: a changed look starts from the look it had and
//! lands on the new one once gpui's clock passes its time, Reduce Motion draws it at once, a node that
//! leaves is drawn going out, a box entering turned lands unturned, a press eases into its look, and
//! a stepped repeat wakes its view once each step is due, never on every frame.
use super::*;

fn red() -> gpui_kit::Hsla {
    gpui_kit::rgb(0xff0000).into()
}

fn blue() -> gpui_kit::Hsla {
    gpui_kit::rgb(0x0000ff).into()
}

fn moves() -> wire::Motion {
    let timing = wire::Timing {
        duration_ms: 200,
        delay_ms: 0,
        curve: Default::default(),
    };
    wire::Motion {
        change: Some(timing.clone()),
        exit: Some(wire::Leg {
            pose: Default::default(),
            timing,
            alternate: false,
        }),
        ..Default::default()
    }
}

fn card(colour: gpui_kit::Hsla) -> wire::Node {
    wire::Node::Container(view_wire::ContainerNode {
        id: Some(named_id("card")),
        style: crate::render::test_style(div().w(px(40.)).h(px(40.)).bg(colour).style().clone()),
        interactivity: Some(Box::new(wire::Interactivity {
            motion: Some(Box::new(moves())),
            ..Default::default()
        })),
        children: Vec::new(),
    })
}

fn near(painted: Option<gpui_kit::Hsla>, colour: gpui_kit::Hsla) -> bool {
    let Some(painted) = painted else {
        return false;
    };
    let (a, b) = (gpui_kit::Rgba::from(painted), gpui_kit::Rgba::from(colour));
    [a.r - b.r, a.g - b.g, a.b - b.b]
        .iter()
        .all(|apart| apart.abs() < 0.05)
}

fn painted(native: &mut gpui_kit::VisualTestContext, colour: gpui_kit::Hsla) -> bool {
    native.update(|window, cx| {
        crate::render::refresh_and_draw(window, cx);
        window
            .painted_quads()
            .into_iter()
            .any(|quad| near(quad.background.as_solid(), colour))
    })
}

#[gpui_kit::test]
fn the_frame_a_look_changes_on_starts_from_the_look_it_had(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let window = cx.open_window(size(px(300.), px(200.)), |_, _| {
        ViewTree::new(container("root", [card(red())]))
    });
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    assert!(painted(&mut native, red()));
    cx.update(|cx| {
        window.update(cx, |tree, _, cx| {
            tree.replace(container("root", [card(blue())]), &[], cx)
        })
    })
    .unwrap();
    assert!(painted(&mut native, red()), "the change starts from red");
}

fn pulsing() -> wire::Node {
    let timing = wire::Timing {
        duration_ms: 300,
        delay_ms: 0,
        curve: wire::Curve {
            steps: Some(3),
            ..Default::default()
        },
    };
    wire::Node::Container(view_wire::ContainerNode {
        id: Some(named_id("pulse")),
        style: crate::render::test_style(div().w(px(40.)).h(px(40.)).bg(red()).style().clone()),
        interactivity: Some(Box::new(wire::Interactivity {
            motion: Some(Box::new(wire::Motion {
                repeat: Some(wire::Leg {
                    pose: wire::Pose {
                        scale: Some(2.),
                        ..Default::default()
                    },
                    timing,
                    alternate: false,
                }),
                ..Default::default()
            })),
            ..Default::default()
        })),
        children: Vec::new(),
    })
}

#[gpui_kit::test]
fn a_stepped_repeat_wakes_its_view_only_when_its_next_step_is_due(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(gpui_kit::init);
    let window = cx.open_window(size(px(300.), px(200.)), |_, _| {
        ViewTree::new(container("root", [pulsing()]))
    });
    let tree = window.root(cx).unwrap();
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    native.update(crate::render::refresh_and_draw);
    native.run_until_parked();
    let woken = std::rc::Rc::new(std::cell::Cell::new(0));
    let counted = woken.clone();
    native
        .update(|_, cx| cx.observe(&tree, move |_, _| counted.set(counted.get() + 1)))
        .detach();
    let asked = native.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.simulate_next_frame(cx)
    });
    assert_eq!(asked, 0, "drawing a stepped repeat asks for no next frame");
    native.run_until_parked();
    assert_eq!(woken.get(), 0, "nothing wakes the view inside a step");
    native
        .executor()
        .advance_clock(std::time::Duration::from_millis(100));
    native.run_until_parked();
    assert!(
        woken.get() >= 1,
        "the view is woken once the next step is due"
    );
}

fn later(native: &mut gpui_kit::VisualTestContext) {
    native
        .executor()
        .advance_clock(std::time::Duration::from_millis(300));
}

#[gpui_kit::test]
fn a_changed_look_lands_on_the_new_look_once_its_time_has_passed(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(gpui_kit::init);
    let window = cx.open_window(size(px(300.), px(200.)), |_, _| {
        ViewTree::new(container("root", [card(red())]))
    });
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    assert!(painted(&mut native, red()));
    cx.update(|cx| {
        window.update(cx, |tree, _, cx| {
            tree.replace(container("root", [card(blue())]), &[], cx)
        })
    })
    .unwrap();
    assert!(painted(&mut native, red()), "the change starts from red");
    later(&mut native);
    assert!(painted(&mut native, blue()), "it lands on blue");
    assert!(!painted(&mut native, red()), "red is gone");
}

#[gpui_kit::test]
fn a_box_that_entered_turned_lands_unturned_once_its_time_has_passed(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(gpui_kit::init);
    let window = cx.open_window(size(px(300.), px(200.)), |_, _| {
        ViewTree::new(container("root", []))
    });
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    native.update(crate::render::refresh_and_draw);
    cx.update(|cx| {
        window.update(cx, |tree, _, cx| {
            tree.replace(container("root", [turning_card()]), &[], cx)
        })
    })
    .unwrap();
    native.update(crate::render::refresh_and_draw);
    later(&mut native);
    let quads = native.update(|window, cx| {
        crate::render::refresh_and_draw(window, cx);
        window.painted_quads()
    });
    let card: Vec<_> = quads
        .iter()
        .filter(|quad| near(quad.background.as_solid(), red()))
        .collect();
    assert!(!card.is_empty(), "the card is painted");
    assert!(
        card.iter()
            .all(|quad| quad.transformation == gpui_kit::TransformationMatrix::unit()),
        "the card lands unturned"
    );
}

#[gpui_kit::test]
fn a_press_lands_on_the_pressed_look_once_its_time_has_passed(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let window = cx.open_window(size(px(300.), px(200.)), |_, _| {
        ViewTree::new(container("root", [pressable()]))
    });
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    assert!(painted(&mut native, red()));
    press(&mut native);
    assert!(painted(&mut native, red()), "the press eases from red");
    later(&mut native);
    assert!(painted(&mut native, blue()), "it lands on the pressed look");
}

#[gpui_kit::test]
fn under_reduce_motion_a_changed_look_is_drawn_at_once(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    cx.update(|cx| cx.set_reduce_motion(true));
    let window = cx.open_window(size(px(300.), px(200.)), |_, _| {
        ViewTree::new(container("root", [card(red())]))
    });
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    assert!(painted(&mut native, red()));
    cx.update(|cx| {
        window.update(cx, |tree, _, cx| {
            tree.replace(container("root", [card(blue())]), &[], cx)
        })
    })
    .unwrap();
    assert!(
        painted(&mut native, blue()),
        "Reduce Motion draws the new look"
    );
}

#[gpui_kit::test]
fn a_node_that_leaves_is_drawn_going_out(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let window = cx.open_window(size(px(300.), px(200.)), |_, _| {
        ViewTree::new(container("root", [card(red())]))
    });
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    assert!(painted(&mut native, red()));
    cx.update(|cx| {
        window.update(cx, |tree, _, cx| {
            tree.replace(container("root", []), &[], cx)
        })
    })
    .unwrap();
    assert!(
        painted(&mut native, red()),
        "the card that left is drawn as it goes"
    );
}

fn turning_card() -> wire::Node {
    wire::Node::Container(view_wire::ContainerNode {
        id: Some(named_id("card")),
        style: crate::render::test_style(div().w(px(40.)).h(px(40.)).bg(red()).style().clone()),
        interactivity: Some(Box::new(wire::Interactivity {
            motion: Some(Box::new(wire::Motion {
                enter: Some(wire::Leg {
                    pose: wire::Pose {
                        scale: Some(0.5),
                        rotate_turns: Some(0.25),
                        ..Default::default()
                    },
                    timing: wire::Timing {
                        duration_ms: 200,
                        ..Default::default()
                    },
                    alternate: false,
                }),
                ..Default::default()
            })),
            ..Default::default()
        })),
        children: Vec::new(),
    })
}

fn pressable() -> wire::Node {
    let timing = wire::Timing {
        duration_ms: 200,
        ..Default::default()
    };
    wire::Node::Container(view_wire::ContainerNode {
        id: Some(named_id("button")),
        style: crate::render::test_style(div().w(px(40.)).h(px(40.)).bg(red()).style().clone()),
        interactivity: Some(Box::new(wire::Interactivity {
            active: Some(crate::render::test_style(div().bg(blue()).style().clone())),
            motion: Some(Box::new(wire::Motion {
                change: Some(timing.clone()),
                press: Some(timing),
                ..Default::default()
            })),
            ..Default::default()
        })),
        children: Vec::new(),
    })
}

fn press(native: &mut gpui_kit::VisualTestContext) {
    let at = gpui_kit::point(px(20.), px(20.));
    native.simulate_mouse_down(at, gpui_kit::MouseButton::Left, Default::default());
}

#[gpui_kit::test]
fn a_box_that_enters_scaled_and_turned_is_painted_through_its_turn(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(gpui_kit::init);
    let window = cx.open_window(size(px(300.), px(200.)), |_, _| {
        ViewTree::new(container("root", []))
    });
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    native.update(crate::render::refresh_and_draw);
    cx.update(|cx| {
        window.update(cx, |tree, _, cx| {
            tree.replace(container("root", [turning_card()]), &[], cx)
        })
    })
    .unwrap();
    let turned = native.update(|window, cx| {
        crate::render::refresh_and_draw(window, cx);
        window.painted_quads().into_iter().any(|quad| {
            near(quad.background.as_solid(), red())
                && quad.transformation != gpui_kit::TransformationMatrix::unit()
        })
    });
    assert!(turned, "the entering card is painted scaled and turned");
}

#[gpui_kit::test]
fn a_press_starts_from_the_look_it_had(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let window = cx.open_window(size(px(300.), px(200.)), |_, _| {
        ViewTree::new(container("root", [pressable()]))
    });
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    assert!(painted(&mut native, red()));
    press(&mut native);
    assert!(painted(&mut native, red()), "the press eases from red");
    assert!(
        !painted(&mut native, blue()),
        "the pressed look is not drawn at once"
    );
}

#[gpui_kit::test]
fn under_reduce_motion_a_press_is_drawn_at_once(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    cx.update(|cx| cx.set_reduce_motion(true));
    let window = cx.open_window(size(px(300.), px(200.)), |_, _| {
        ViewTree::new(container("root", [pressable()]))
    });
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    assert!(painted(&mut native, red()));
    press(&mut native);
    assert!(painted(&mut native, blue()), "the pressed look");
}

fn turned() -> gpui_kit::TransformationMatrix {
    let centre = gpui_kit::point(gpui_kit::ScaledPixels(30.), gpui_kit::ScaledPixels(20.));
    let back = gpui_kit::point(gpui_kit::ScaledPixels(-30.), gpui_kit::ScaledPixels(-20.));
    gpui_kit::TransformationMatrix::unit()
        .translate(centre)
        .rotate(gpui_kit::Radians(std::f32::consts::FRAC_PI_2))
        .scale(gpui_kit::size(0.5, 0.5))
        .translate(back)
}

#[test]
fn a_turn_undone_by_its_inverse_lands_where_it_began() {
    let at = gpui_kit::point(px(7.), px(-3.));
    let back = turned().inverse().apply(turned().apply(at));
    assert!((f32::from(back.x) - 7.).abs() < 1e-3, "{back:?}");
    assert!((f32::from(back.y) + 3.).abs() < 1e-3, "{back:?}");
}

#[test]
fn the_painted_box_of_a_turned_box_holds_its_corners() {
    let bounds = gpui_kit::Bounds::from_corners(
        gpui_kit::point(gpui_kit::ScaledPixels(10.), gpui_kit::ScaledPixels(10.)),
        gpui_kit::point(gpui_kit::ScaledPixels(50.), gpui_kit::ScaledPixels(30.)),
    );
    let painted = turned().bounds_of(bounds);
    assert!((painted.size.width.0 - 10.).abs() < 1e-3, "{painted:?}");
    assert!((painted.size.height.0 - 20.).abs() < 1e-3, "{painted:?}");
    assert!((painted.center().x.0 - 30.).abs() < 1e-3, "{painted:?}");
}

#[test]
fn a_transformed_quad_is_twelve_instance_texels() {
    assert_eq!(std::mem::size_of::<gpui_kit::Quad>(), 192);
}
