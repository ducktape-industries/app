//! A node's declared motion, read off gpui's scene: a changed look starts from the look it had, or
//! was drawn in on its way, and lands on the new one in its own time however its place moves, Reduce
//! Motion draws it at once, a node that leaves is drawn going out, a box entering turned lands
//! unturned, a press eases into its look, and a repeat plays in the scene without its pane waking.
use super::*;

fn red() -> gpui_kit::Hsla {
    gpui_kit::rgb(0xff0000).into()
}

fn blue() -> gpui_kit::Hsla {
    gpui_kit::rgb(0x0000ff).into()
}

fn green() -> gpui_kit::Hsla {
    gpui_kit::rgb(0x00ff00).into()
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

fn posed(style: gpui_kit::StyleRefinement) -> wire::Pose {
    wire::Pose {
        style: Some(crate::render::test_style(style)),
        ..Default::default()
    }
}

fn stepped() -> wire::Curve {
    wire::Curve {
        steps: Some(3),
        ..Default::default()
    }
}

fn mark(pose: wire::Pose, curve: wire::Curve) -> wire::Node {
    let look = div()
        .absolute()
        .left(gpui_kit::relative(0.))
        .w(gpui_kit::relative(0.25))
        .h(px(40.))
        .bg(red())
        .text_color(green())
        .style()
        .clone();
    wire::Node::Container(view_wire::ContainerNode {
        id: Some(named_id("mark")),
        style: crate::render::test_style(look),
        interactivity: Some(Box::new(wire::Interactivity {
            motion: Some(Box::new(wire::Motion {
                repeat: Some(wire::Leg {
                    pose,
                    timing: wire::Timing {
                        duration_ms: 300,
                        delay_ms: 0,
                        curve,
                    },
                    alternate: false,
                }),
                ..Default::default()
            })),
            ..Default::default()
        })),
        children: vec![text("said", "working")],
    })
}

/// One second of a 120 Hz display: how often the pane was woken, and in how many frames
/// something on it moved.
fn a_second(
    tree: &gpui_kit::Entity<ViewTree>,
    native: &mut gpui_kit::VisualTestContext,
) -> (usize, usize) {
    native.update(|window, cx| {
        window.simulate_next_frame(cx);
        window.draw(cx).clear(cx);
    });
    native.run_until_parked();
    let woken = std::rc::Rc::new(std::cell::Cell::new(0));
    let counted = woken.clone();
    native
        .update(|_, cx| cx.observe(tree, move |_, _| counted.set(counted.get() + 1)))
        .detach();
    let mut moved = 0;
    for _ in 0..120 {
        native
            .executor()
            .advance_clock(std::time::Duration::from_micros(8334));
        native.run_until_parked();
        native.update(|window, cx| {
            window.simulate_next_frame(cx);
            moved += usize::from(window.simulate_motion(cx));
        });
    }
    native.run_until_parked();
    (woken.get(), moved)
}

#[gpui_kit::test]
fn a_repeating_motion_plays_without_its_pane_waking(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let poses = [
        (
            "turns",
            wire::Pose {
                rotate_turns: Some(1.),
                ..Default::default()
            },
        ),
        (
            "grows",
            wire::Pose {
                scale: Some(2.),
                ..Default::default()
            },
        ),
        (
            "slides",
            wire::Pose {
                translate: Some([10., 0.]),
                ..Default::default()
            },
        ),
        ("pulses", posed(div().opacity(0.5).style().clone())),
        ("breathes", posed(div().text_color(blue()).style().clone())),
        ("dims", posed(div().bg(blue()).style().clone())),
        (
            "runs across",
            posed(div().left(gpui_kit::relative(1.)).style().clone()),
        ),
    ];
    for (name, pose) in poses {
        for curve in [wire::Curve::default(), stepped()] {
            let steps = curve.steps;
            let node = mark(pose.clone(), curve);
            let window = cx.open_window(size(px(300.), px(200.)), |_, _| {
                ViewTree::new(container("root", [node]))
            });
            let tree = window.root(cx).unwrap();
            let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
            native.update(crate::render::refresh_and_draw);
            let (woken, moved) = a_second(&tree, &mut native);
            assert_eq!(woken, 0, "{name} {steps:?}: the pane woke");
            match steps {
                None => assert_eq!(moved, 120, "{name}: every frame moves it"),
                Some(_) => assert!((9..=11).contains(&moved), "{name}: {moved} steps in 1 s"),
            }
        }
    }
}

#[gpui_kit::test]
fn a_repeat_that_would_lay_its_pane_out_again_rests(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let grows = posed(div().h(px(80.)).style().clone());
    let window = cx.open_window(size(px(300.), px(200.)), |_, _| {
        ViewTree::new(container("root", [mark(grows, wire::Curve::default())]))
    });
    let tree = window.root(cx).unwrap();
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    native.update(crate::render::refresh_and_draw);
    assert_eq!(a_second(&tree, &mut native), (0, 0));
}

fn grounds(native: &mut gpui_kit::VisualTestContext) -> Vec<gpui_kit::Hsla> {
    native.update(|window, _| {
        window
            .painted_quads()
            .into_iter()
            .filter_map(|quad| quad.background.as_solid())
            .collect()
    })
}

fn repeating(own: gpui_kit::StyleRefinement, pose: gpui_kit::StyleRefinement) -> wire::Node {
    let wire::Node::Container(mut node) = mark(posed(pose), wire::Curve::default()) else {
        unreachable!("a mark is a container");
    };
    node.style = crate::render::test_style(own);
    wire::Node::Container(node)
}

#[gpui_kit::test]
fn a_repeat_from_an_opacity_of_nothing_is_seen(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let hidden = div()
        .w(px(40.))
        .h(px(40.))
        .bg(red())
        .opacity(0.)
        .style()
        .clone();
    let node = repeating(hidden, div().opacity(1.).style().clone());
    let window = cx.open_window(size(px(300.), px(200.)), |_, _| {
        ViewTree::new(container("root", [node]))
    });
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    native.update(crate::render::refresh_and_draw);
    let mut seen = Vec::new();
    for _ in 0..6 {
        native
            .executor()
            .advance_clock(std::time::Duration::from_millis(50));
        native.update(|window, cx| window.simulate_motion(cx));
        seen.extend(grounds(&mut native).into_iter().map(|ground| ground.a));
    }
    assert!(seen.iter().any(|a| *a > 0.6), "it comes in: {seen:?}");
    assert!(seen.iter().any(|a| *a < 0.4), "and starts over: {seen:?}");
}

#[gpui_kit::test]
fn two_own_colours_that_start_alike_and_end_apart_rest(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let own = div()
        .w(px(40.))
        .h(px(40.))
        .bg(red())
        .border_1()
        .border_color(red())
        .style()
        .clone();
    let one = div().bg(blue()).style().clone();
    let both = div().bg(blue()).border_color(blue()).style().clone();
    for (pose, plays) in [(one, false), (both, true)] {
        let node = repeating(own.clone(), pose);
        let window = cx.open_window(size(px(300.), px(200.)), |_, _| {
            ViewTree::new(container("root", [node]))
        });
        let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
        native.update(crate::render::refresh_and_draw);
        native
            .executor()
            .advance_clock(std::time::Duration::from_millis(100));
        let moved = native.update(|window, cx| window.simulate_motion(cx));
        assert_eq!(moved, plays);
    }
}

#[gpui_kit::test]
fn a_repeat_outside_what_its_pane_shows_plays_nothing(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let turns = wire::Pose {
        rotate_turns: Some(1.),
        ..Default::default()
    };
    let below = wire::Node::Container(view_wire::ContainerNode {
        id: Some(named_id("below")),
        style: crate::render::test_style(div().absolute().top(px(400.)).w(px(80.)).style().clone()),
        interactivity: None,
        children: vec![mark(turns, wire::Curve::default())],
    });
    let window = cx.open_window(size(px(300.), px(200.)), |_, _| {
        ViewTree::new(container("root", [below]))
    });
    let tree = window.root(cx).unwrap();
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    native.update(crate::render::refresh_and_draw);
    assert_eq!(a_second(&tree, &mut native), (0, 0));
}

struct Beside {
    tree: gpui_kit::Entity<ViewTree>,
    count: usize,
}

impl gpui_kit::Render for Beside {
    fn render(
        &mut self,
        _: &mut gpui_kit::Window,
        _: &mut gpui_kit::Context<Self>,
    ) -> impl gpui_kit::IntoElement {
        self.count += 1;
        let pane = gpui_kit::AnyView::from(self.tree.clone());
        let filled = div().size_full().style().clone();
        div()
            .size_full()
            .child(div().size(px(self.count as f32)).bg(blue()))
            .child(pane.cached(filled))
    }
}

#[gpui_kit::test]
fn a_repeat_plays_on_in_a_pane_the_window_reuses(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let slides = wire::Pose {
        translate: Some([30., 0.]),
        ..Default::default()
    };
    let window = cx.open_window(size(px(300.), px(200.)), |_, cx| Beside {
        tree: cx.new(|_| {
            ViewTree::new(container(
                "root",
                [card(blue()), mark(slides, wire::Curve::default())],
            ))
        }),
        count: 0,
    });
    let beside = window.root(cx).unwrap();
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    native.update(crate::render::refresh_and_draw);
    let tree = beside.read_with(&native, |beside, _| beside.tree.clone());
    let along = |native: &mut gpui_kit::VisualTestContext| -> f32 {
        let quads = native.update(|window, _| window.painted_quads());
        let (moving, still): (Vec<_>, Vec<_>) = quads
            .into_iter()
            .partition(|quad| near(quad.background.as_solid(), red()));
        assert_eq!(moving.len(), 1, "one mark is painted");
        assert!(
            still
                .iter()
                .all(|quad| quad.transformation == Default::default()),
            "nothing beside the mark moves"
        );
        moving[0].transformation.translation[0]
    };
    for _ in 0..3 {
        native
            .executor()
            .advance_clock(std::time::Duration::from_millis(150));
        native.update(|_, cx| beside.update(cx, |_, cx| cx.notify()));
        native.run_until_parked();
        native.update(|window, cx| window.draw(cx).clear(cx));
        let drawn = along(&mut native);
        native
            .executor()
            .advance_clock(std::time::Duration::from_millis(75));
        native.update(|window, cx| assert!(window.simulate_motion(cx)));
        assert_ne!(
            along(&mut native),
            drawn,
            "it plays on from the reused paint"
        );
    }
    assert_eq!(a_second(&tree, &mut native), (0, 120));
}

#[gpui_kit::test]
fn a_repeat_rests_under_reduce_motion(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    cx.update(|cx| cx.set_reduce_motion(true));
    let turns = wire::Pose {
        rotate_turns: Some(1.),
        ..Default::default()
    };
    let window = cx.open_window(size(px(300.), px(200.)), |_, _| {
        ViewTree::new(container("root", [mark(turns, wire::Curve::default())]))
    });
    let tree = window.root(cx).unwrap();
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    native.update(crate::render::refresh_and_draw);
    assert_eq!(a_second(&tree, &mut native), (0, 0));
}

fn block(colour: gpui_kit::Hsla) -> wire::Node {
    wire::Node::Container(view_wire::ContainerNode {
        id: Some(named_id("block")),
        style: crate::render::test_style(div().w(px(40.)).h(px(40.)).bg(colour).style().clone()),
        interactivity: Default::default(),
        children: Vec::new(),
    })
}

#[gpui_kit::test]
fn a_frame_limit_holds_what_animates_and_no_change_beside_it(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let dims = || {
        mark(
            posed(div().bg(blue()).style().clone()),
            wire::Curve::default(),
        )
    };
    let (still, moved) = (
        gpui_kit::rgb(0xffffff).into(),
        gpui_kit::rgb(0xffff00).into(),
    );
    for (name, before, animates) in [
        ("a repeat", dims(), dims()),
        ("a change under way", card(red()), card(blue())),
    ] {
        let options = gpui_kit::WindowOptions {
            inactive_frame_interval: Some(std::time::Duration::from_secs(3600)),
            ..Default::default()
        };
        let window = cx
            .update(|cx| {
                cx.open_window(options, |_, cx| {
                    cx.new(|_| ViewTree::new(container("root", [before, block(still)])))
                })
            })
            .unwrap();
        let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
        native.update(|_, cx| cx.set_reduce_motion(false));
        native.update(|window, _| window.activate_window());
        native.run_until_parked();
        native.deactivate_window();
        native.draw_at_display_frames();
        let mut show = |colour| {
            let root = container("root", [animates.clone(), block(colour)]);
            cx.update(|cx| window.update(cx, |tree, _, cx| tree.replace(root, &[], cx)))
                .unwrap();
            native.simulate_display_frame();
            grounds(&mut native)
        };
        show(still);
        let shown = show(moved);
        assert!(
            shown.iter().any(|ground| near(Some(*ground), moved)),
            "{name} held back a change beside it: {shown:?}"
        );
        native
            .executor()
            .advance_clock(std::time::Duration::from_millis(100));
        native.run_until_parked();
        native.simulate_display_frame();
        assert_eq!(grounds(&mut native), shown, "{name} moved past the limit");
    }
}

#[gpui_kit::test]
fn a_read_of_where_text_sits_draws_what_changed_and_shows_no_frame(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(gpui_kit::init);
    let dims = || {
        mark(
            posed(div().bg(blue()).style().clone()),
            wire::Curve::default(),
        )
    };
    let (before, typed) = (
        gpui_kit::rgb(0xffffff).into(),
        gpui_kit::rgb(0xffff00).into(),
    );
    for limited in [false, true] {
        let options = gpui_kit::WindowOptions {
            inactive_frame_interval: Some(std::time::Duration::from_secs(3600)),
            ..Default::default()
        };
        let window = cx
            .update(|cx| {
                cx.open_window(options, |_, cx| {
                    cx.new(|_| ViewTree::new(container("root", [dims(), block(before)])))
                })
            })
            .unwrap();
        let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
        native.update(|_, cx| cx.set_reduce_motion(false));
        native.update(|window, _| window.activate_window());
        native.run_until_parked();
        if limited {
            native.deactivate_window();
        }
        native.draw_at_display_frames();
        native.simulate_display_frame();
        let tick = |native: &mut gpui_kit::VisualTestContext| {
            native
                .executor()
                .advance_clock(std::time::Duration::from_millis(100));
            native.run_until_parked();
        };
        let still = grounds(&mut native);
        tick(&mut native);
        native.simulate_display_frame();
        let shown = grounds(&mut native);
        assert_eq!(shown == still, limited, "the mark plays unless limited");

        tick(&mut native);
        let presented = native.frames_presented();
        for _ in 0..3 {
            native.simulate_geometry_read();
        }
        assert_eq!(grounds(&mut native), shown, "a read moved what animates");
        assert_eq!(native.frames_presented(), presented, "a read presented");

        let root = container("root", [dims(), block(typed)]);
        cx.update(|cx| window.update(cx, |tree, _, cx| tree.replace(root, &[], cx)))
            .unwrap();
        for _ in 0..3 {
            native.simulate_geometry_read();
        }
        assert!(
            grounds(&mut native)
                .iter()
                .any(|ground| near(Some(*ground), typed)),
            "a read answered from the layout before the change"
        );
        assert_eq!(native.frames_presented(), presented, "a read presented");

        native.simulate_display_frame();
        assert_eq!(
            native.frames_presented(),
            presented + 1,
            "the display's frame left out what a read drew (limited: {limited})"
        );
    }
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
fn a_look_turned_back_on_its_way_starts_from_where_it_is_drawn(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let window = cx.open_window(size(px(300.), px(200.)), |_, _| {
        ViewTree::new(container("root", [card(red())]))
    });
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    assert!(painted(&mut native, red()));
    let turns = |colour, cx: &mut gpui_kit::TestAppContext| {
        let root = container("root", [card(colour)]);
        cx.update(|cx| window.update(cx, |tree, _, cx| tree.replace(root, &[], cx)))
            .unwrap();
    };
    turns(blue(), cx);
    assert!(painted(&mut native, red()));
    native
        .executor()
        .advance_clock(std::time::Duration::from_millis(100));
    let on_its_way = |ground: &gpui_kit::Hsla| {
        let ground = gpui_kit::Rgba::from(*ground);
        ground.g < 0.05 && ground.r > 0.1 && ground.b > 0.1
    };
    native.update(crate::render::refresh_and_draw);
    let there = grounds(&mut native).into_iter().find(on_its_way);
    let there = there.expect("the card is between its two colours");
    turns(red(), cx);
    assert!(painted(&mut native, there), "it turns back from there");
    assert!(!painted(&mut native, blue()), "and never shows its end");
    later(&mut native);
    assert!(painted(&mut native, red()), "it lands on red");
}

fn below(height: f32, left: f32, colour: gpui_kit::Hsla) -> wire::Node {
    let above = wire::Node::Container(view_wire::ContainerNode {
        id: Some(named_id("above")),
        style: crate::render::test_style(div().h(px(height)).style().clone()),
        interactivity: None,
        children: Vec::new(),
    });
    let mut card = div().w(px(40.)).h(px(40.)).ml(px(left)).bg(colour);
    let motion = wire::Motion {
        layout: moves().change,
        ..moves()
    };
    let card = wire::Node::Container(view_wire::ContainerNode {
        id: Some(named_id("card")),
        style: crate::render::test_style(card.style().clone()),
        interactivity: Some(Box::new(wire::Interactivity {
            motion: Some(Box::new(motion)),
            ..Default::default()
        })),
        children: Vec::new(),
    });
    container("root", [above, card])
}

fn drawn_card(native: &mut gpui_kit::VisualTestContext) -> (gpui_kit::Rgba, [f32; 2]) {
    native.update(|window, cx| {
        crate::render::refresh_and_draw(window, cx);
        let scale = window.scale_factor();
        let card = |quad: &gpui_kit::Quad| quad.bounds.size.width.0 == 40. * scale;
        let quad = window.painted_quads().into_iter().find(card).unwrap();
        let colour = quad.background.as_solid().unwrap();
        let at = quad.bounds.origin;
        (colour.into(), [at.x.0 / scale, at.y.0 / scale])
    })
}

fn frames(native: &mut gpui_kit::VisualTestContext, count: usize) {
    for _ in 0..count {
        native
            .executor()
            .advance_clock(std::time::Duration::from_micros(8334));
        native.update(crate::render::refresh_and_draw);
    }
}

struct Held {
    tree: gpui_kit::Entity<ViewTree>,
    left: f32,
    right: f32,
}

impl gpui_kit::Render for Held {
    fn render(
        &mut self,
        _: &mut gpui_kit::Window,
        _: &mut gpui_kit::Context<Self>,
    ) -> impl gpui_kit::IntoElement {
        div()
            .size_full()
            .pl(px(self.left))
            .pr(px(self.right))
            .child(self.tree.clone())
    }
}

fn at_the_right() -> wire::Node {
    let mut card = div()
        .absolute()
        .top_0()
        .right_0()
        .w(px(40.))
        .h(px(40.))
        .bg(red());
    let motion = wire::Motion {
        layout: moves().change,
        ..moves()
    };
    let card = wire::Node::Container(view_wire::ContainerNode {
        id: Some(named_id("card")),
        style: crate::render::test_style(card.style().clone()),
        interactivity: Some(Box::new(wire::Interactivity {
            motion: Some(Box::new(motion)),
            ..Default::default()
        })),
        children: Vec::new(),
    });
    sized("root", card, Some(fill()), Some(fill()))
}

#[gpui_kit::test]
fn a_pane_resized_or_moved_whole_carries_what_slides_in_it(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let window = cx.open_window(size(px(300.), px(200.)), |_, cx| Held {
        tree: cx.new(|_| ViewTree::new(at_the_right())),
        left: 0.,
        right: 0.,
    });
    let held = window.root(cx).unwrap();
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    let (_, [at, _]) = drawn_card(&mut native);
    assert_eq!(at, 260.);
    for (left, right) in [(0., 50.), (30., 20.), (0., 0.)] {
        held.update(&mut native, |held, cx| {
            held.left = left;
            held.right = right;
            cx.notify();
        });
        let (_, [at, _]) = drawn_card(&mut native);
        assert_eq!(at, 260. - right, "{left} {right}: it lagged behind");
    }
}

#[gpui_kit::test]
fn a_look_and_a_place_that_change_together_ease_side_by_side(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let window = cx.open_window(size(px(300.), px(200.)), |_, _| {
        ViewTree::new(below(0., 0., red()))
    });
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    let (_, [_, began]) = drawn_card(&mut native);
    cx.update(|cx| {
        window.update(cx, |tree, _, cx| {
            tree.replace(below(100., 0., blue()), &[], cx)
        })
    })
    .unwrap();
    frames(&mut native, 12);
    let (colour, [_, at]) = drawn_card(&mut native);
    assert!(colour.r > 0.1 && colour.b > 0.1, "{colour:?}");
    assert!(began + 10. < at && at < began + 90., "{began} {at}");
    frames(&mut native, 20);
    let (colour, [_, at]) = drawn_card(&mut native);
    assert!(near(Some(colour.into()), blue()), "{colour:?}");
    assert_eq!(at, began + 100.);
}

#[gpui_kit::test]
fn a_look_whose_easing_moves_its_own_place_lands_in_its_time(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let window = cx.open_window(size(px(300.), px(200.)), |_, _| {
        ViewTree::new(below(0., 0., red()))
    });
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    let (_, [began, _]) = drawn_card(&mut native);
    cx.update(|cx| {
        window.update(cx, |tree, _, cx| {
            tree.replace(below(0., 80., blue()), &[], cx)
        })
    })
    .unwrap();
    frames(&mut native, 26);
    let (colour, _) = drawn_card(&mut native);
    assert!(near(Some(colour.into()), blue()), "{colour:?}");
    frames(&mut native, 26);
    let (_, [at, _]) = drawn_card(&mut native);
    assert_eq!(at, began + 80.);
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
