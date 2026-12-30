//! A node's declared motion, read off gpui's scene: a changed look starts from the look it had, or
//! was drawn in on its way, and lands on the new one in its own time however its place moves, Reduce
//! Motion draws it at once, a node that leaves is drawn going out, a box entering turned lands
//! unturned, a press eases into its look and out of it wherever it is let go, a repeat is drawn
//! without its pane, and
//! a node drawn under its own name in another row next slides and grows there, with what it holds,
//! also where a sheet grew as it went.
//! What leaves stands out its delay under Reduce Motion too, and so does the entrance of a node
//! that says it is busy; any other entrance waits for none.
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
        exit: Some(wire::Exit {
            timing,
            ..Default::default()
        }),
        ..Default::default()
    }
}

pub(super) fn goes(name: Option<&str>) -> wire::Moves {
    wire::Moves {
        timing: moves().change.unwrap(),
        name: name.map(str::to_owned),
        ..Default::default()
    }
}

pub(super) fn slides(name: Option<&str>) -> Option<wire::Moves> {
    Some(wire::Moves {
        slides: true,
        ..goes(name)
    })
}

pub(super) fn card(colour: gpui_kit::Hsla) -> wire::Node {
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

pub(super) fn near(painted: Option<gpui_kit::Hsla>, colour: gpui_kit::Hsla) -> bool {
    let Some(painted) = painted else {
        return false;
    };
    let (a, b) = (gpui_kit::Rgba::from(painted), gpui_kit::Rgba::from(colour));
    [a.r - b.r, a.g - b.g, a.b - b.b]
        .iter()
        .all(|apart| apart.abs() < 0.05)
}

pub(super) fn painted(native: &mut gpui_kit::VisualTestContext, colour: gpui_kit::Hsla) -> bool {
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

#[gpui_kit::test]
fn what_stands_still_is_drawn_once_and_asks_for_no_frame(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let (tree, native) = super::redraw::seated(container("root", [card(red())]), cx);
    let drawn = super::redraw::renders(&tree, &native);
    super::alone::display_frames(2, &native);
    assert_eq!(super::redraw::renders(&tree, &native), drawn);
}

#[gpui_kit::test]
fn a_change_that_takes_no_time_is_there_from_its_first_frame(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let at_once = |colour: gpui_kit::Hsla| {
        let mut card = card(colour);
        let motion = card.interactivity_mut().unwrap().motion.as_mut();
        motion.unwrap().change.as_mut().unwrap().duration_ms = 0;
        container("root", [card])
    };
    let (tree, mut native) = super::redraw::seated(at_once(red()), cx);
    assert!(painted(&mut native, red()));
    tree.update(&mut native, |tree, cx| {
        tree.replace(at_once(blue()), &[], cx)
    });
    assert!(painted(&mut native, blue()));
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
                repeat: Some(wire::Repeat {
                    pose,
                    timing: wire::Timing {
                        duration_ms: 300,
                        delay_ms: 0,
                        curve,
                    },
                    ..Default::default()
                }),
                ..Default::default()
            })),
            ..Default::default()
        })),
        children: vec![text("said", "working")],
    })
}

/// One second of a 120 Hz display: how often the pane was woken, and how many frames its window
/// asked for and showed.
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
    native.update(|window, _| window.activate_window());
    let display_frames = |count: usize| {
        let before = native.frames_presented();
        for _ in 0..count {
            native
                .executor()
                .advance_clock(std::time::Duration::from_micros(8334));
            native.run_until_parked();
            native.simulate_scheduled_frame();
        }
        native.frames_presented() - before
    };
    display_frames(4);
    let shown = display_frames(120);
    (woken.get(), shown)
}

#[gpui_kit::test]
fn a_repeating_motion_shows_thirty_frames_a_second_and_wakes_no_pane(
    cx: &mut gpui_kit::TestAppContext,
) {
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
            let (woken, shown) = a_second(&tree, &mut native);
            assert_eq!(woken, 0, "{name} {steps:?}: the pane woke");
            let due = match steps {
                None => 29..=31,
                Some(_) => 9..=11,
            };
            assert!(due.contains(&shown), "{name} {steps:?}: {shown} in 1 s");
        }
    }
}

#[gpui_kit::test]
fn marks_of_different_rounds_are_shown_in_the_same_frames(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let marks = [800, 1000, 900, 620, 700].map(|lasts| {
        let turns = wire::Pose {
            rotate_turns: Some(1.),
            ..Default::default()
        };
        let mut node = mark(turns, wire::Curve::default());
        let wire::Node::Container(own) = &mut node else {
            unreachable!("a mark is a container");
        };
        own.id = Some(named_id(&format!("mark-{lasts}")));
        let own = own.interactivity.as_mut().unwrap();
        let round = own.motion.as_mut().unwrap().repeat.as_mut().unwrap();
        round.timing.duration_ms = lasts;
        node
    });
    let window = cx.open_window(size(px(300.), px(200.)), |_, _| {
        ViewTree::new(container("root", marks))
    });
    let tree = window.root(cx).unwrap();
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    native.update(crate::render::refresh_and_draw);
    let (woken, shown) = a_second(&tree, &mut native);
    assert_eq!(woken, 0);
    assert!((29..=31).contains(&shown), "{shown} in 1 s");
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

fn across(quad: &gpui_kit::Quad) -> f32 {
    quad.bounds.origin.x.0 + quad.transformation.translation[0]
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
        across(&moving[0])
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
    let (woken, shown) = a_second(&tree, &mut native);
    assert_eq!(woken, 0);
    assert!((29..=31).contains(&shown), "{shown} in 1 s");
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
async fn a_frame_limit_holds_what_animates_and_no_change_beside_it(
    cx: &mut gpui_kit::TestAppContext,
) {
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
                cx.open_window(options, move |_, cx| {
                    cx.new(|_| ViewTree::new(container("root", [before, block(still)])))
                })
            })
            .await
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
async fn a_read_of_where_text_sits_draws_what_changed_and_shows_no_frame(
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
                cx.open_window(options, move |_, cx| {
                    cx.new(|_| ViewTree::new(container("root", [dims(), block(before)])))
                })
            })
            .await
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

pub(super) fn later(native: &mut gpui_kit::VisualTestContext) {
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
        moves: slides(None),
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

pub(super) fn drawn_card(native: &mut gpui_kit::VisualTestContext) -> (gpui_kit::Rgba, [f32; 2]) {
    native.update(crate::render::refresh_and_draw);
    shown_card(native)
}

pub(super) fn shown_card(native: &mut gpui_kit::VisualTestContext) -> (gpui_kit::Rgba, [f32; 2]) {
    native.update(|window, _| {
        let scale = window.scale_factor();
        let card = |quad: &gpui_kit::Quad| quad.bounds.size.width.0 == 40. * scale;
        let quad = window.painted_quads().into_iter().find(card).unwrap();
        let colour = quad.background.as_solid().unwrap();
        let at = quad.bounds.origin;
        (colour.into(), [at.x.0 / scale, at.y.0 / scale])
    })
}

pub(super) fn frames(native: &mut gpui_kit::VisualTestContext, count: usize) {
    for _ in 0..count {
        native
            .executor()
            .advance_clock(std::time::Duration::from_micros(8334));
        native.update(crate::render::refresh_and_draw);
    }
}

/// A tree in a pane that stands this far from the edges of its window.
pub(super) struct Held {
    pub(super) tree: gpui_kit::Entity<ViewTree>,
    pub(super) left: f32,
    pub(super) right: f32,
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
            .child(crate::render::pointer::Layer)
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
        moves: slides(None),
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
fn what_stood_still_as_its_pane_was_resized_slides_the_next_time_it_moves(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(gpui_kit::init);
    let window = cx.open_window(size(px(300.), px(200.)), |_, cx| Held {
        tree: cx.new(|_| ViewTree::new(below(0., 0., red()))),
        left: 0.,
        right: 0.,
    });
    let held = window.root(cx).unwrap();
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    let (_, began) = drawn_card(&mut native);
    held.update(&mut native, |held, cx| {
        held.right = 50.;
        cx.notify();
    });
    native.run_until_parked();
    assert_eq!(shown_card(&mut native).1, began);
    let tree = held.read_with(&native, |held, _| held.tree.clone());
    tree.update(&mut native, |tree, cx| {
        tree.replace(below(100., 0., red()), &[], cx)
    });
    native.run_until_parked();
    assert_eq!(shown_card(&mut native).1, began, "it jumped");
    frames(&mut native, 40);
    assert_eq!(drawn_card(&mut native).1, [began[0], began[1] + 100.]);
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

#[gpui_kit::test]
fn under_reduce_motion_what_left_stands_out_its_delay_and_an_entrance_waits_for_none(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(gpui_kit::init);
    cx.update(|cx| cx.set_reduce_motion(true));
    let timing = wire::Timing {
        duration_ms: 200,
        delay_ms: 1000,
        curve: Default::default(),
    };
    let mut held = card(red());
    if let wire::Node::Container(card) = &mut held {
        card.interactivity = Some(Box::new(wire::Interactivity {
            motion: Some(Box::new(wire::Motion {
                enter: Some(wire::Enter {
                    pose: posed(div().bg(blue()).style().clone()),
                    timing: timing.clone(),
                    joining: false,
                }),
                exit: Some(wire::Exit {
                    pose: posed(div().opacity(0.).style().clone()),
                    timing,
                    dust: false,
                }),
                ..Default::default()
            })),
            ..Default::default()
        }));
    }
    let window = cx.open_window(size(px(300.), px(200.)), |_, _| {
        ViewTree::new(container("root", []))
    });
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    assert!(!painted(&mut native, red()));
    let holds = |children: Vec<wire::Node>| {
        let root = container("root", children);
        cx.update(|cx| window.update(cx, |tree, _, cx| tree.replace(root, &[], cx)))
            .unwrap();
    };
    holds(vec![held]);
    assert!(
        painted(&mut native, red()),
        "an entrance is drawn at its end"
    );
    holds(Vec::new());
    assert!(painted(&mut native, red()), "what left still says it");
    let clock = native.executor();
    clock.advance_clock(std::time::Duration::from_millis(900));
    assert!(painted(&mut native, red()), "for as long as its delay");
    clock.advance_clock(std::time::Duration::from_millis(101));
    frames(&mut native, 3);
    assert!(!painted(&mut native, red()), "and then it is gone");
}

fn for_a_while(opacity: f32) -> wire::Enter {
    wire::Enter {
        pose: posed(div().opacity(opacity).style().clone()),
        timing: wire::Timing {
            duration_ms: 1,
            delay_ms: 200,
            curve: Default::default(),
        },
        joining: false,
    }
}

fn reading(is_busy: bool) -> wire::Node {
    let bobs = wire::Repeat {
        pose: wire::Pose {
            translate: Some([0., 4.]),
            ..Default::default()
        },
        timing: wire::Timing {
            duration_ms: 1000,
            delay_ms: 0,
            curve: Default::default(),
        },
        alternate: true,
        light: None,
    };
    let mut shape = card(red());
    if let wire::Node::Container(shape) = &mut shape {
        shape.interactivity = Some(Box::new(wire::Interactivity {
            motion: Some(Box::new(wire::Motion {
                repeat: Some(bobs),
                ..Default::default()
            })),
            ..Default::default()
        }));
    }
    let mut sign = container("sign", vec![shape]);
    if let wire::Node::Container(sign) = &mut sign {
        sign.interactivity = Some(Box::new(wire::Interactivity {
            aria: wire::Aria {
                busy: is_busy,
                ..Default::default()
            },
            motion: Some(Box::new(wire::Motion {
                enter: Some(for_a_while(0.)),
                ..Default::default()
            })),
            ..Default::default()
        }));
    }
    container("root", vec![sign])
}

fn covered(mut held: wire::Node, cover: &str, is_busy: bool) -> wire::Node {
    let mut ground = div().absolute().inset_0().bg(blue()).opacity(0.);
    let mut over_it = container_with_style(cover, ground.style().clone(), []);
    if let wire::Node::Container(over_it) = &mut over_it {
        over_it.interactivity = Some(Box::new(wire::Interactivity {
            aria: wire::Aria {
                busy: is_busy,
                ..Default::default()
            },
            motion: Some(Box::new(wire::Motion {
                enter: Some(for_a_while(1.)),
                ..Default::default()
            })),
            ..Default::default()
        }));
    }
    if let wire::Node::Container(held) = &mut held {
        held.children.push(over_it);
    }
    held
}

fn first_drawn(held: wire::Node, cx: &mut gpui_kit::TestAppContext) -> gpui_kit::VisualTestContext {
    cx.update(gpui_kit::init);
    let window = cx.open_window(size(px(300.), px(200.)), |_, _| ViewTree::new(held));
    gpui_kit::VisualTestContext::from_window(window.into(), cx)
}

#[gpui_kit::test]
fn what_says_a_view_reads_waits_from_its_first_drawing(cx: &mut gpui_kit::TestAppContext) {
    let mut native = first_drawn(reading(false), cx);
    assert!(
        painted(&mut native, red()),
        "a view opens with all it holds standing"
    );
    for reduces_motion in [false, true] {
        cx.update(|cx| cx.set_reduce_motion(reduces_motion));
        let mut native = first_drawn(reading(true), cx);
        assert!(
            !painted(&mut native, red()),
            "a read that is quick says nothing"
        );
        let clock = native.executor();
        clock.advance_clock(std::time::Duration::from_millis(160));
        frames(&mut native, 3);
        assert!(
            !painted(&mut native, red()),
            "nor does what repeats in it, which is drawn alone"
        );
        clock.advance_clock(std::time::Duration::from_millis(16));
        frames(&mut native, 3);
        assert!(
            painted(&mut native, red()),
            "one that takes longer says it reads"
        );
    }
}

#[gpui_kit::test]
fn what_a_screen_on_its_way_reads_next_is_seen_from_its_first_drawing(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(gpui_kit::init);
    let reads = |what: &str| {
        let mut held = reading(true);
        let children = match &mut held {
            wire::Node::Container(root) => &mut root.children,
            _ => unreachable!(),
        };
        if let Some(wire::Node::Container(sign)) = children.first_mut() {
            sign.id = Some(named_id(what));
        }
        held
    };
    let window = cx.open_window(size(px(300.), px(200.)), |_, _| {
        let mut tree = ViewTree::new(reads("channel"));
        tree.set_wait(Some(Default::default()));
        tree
    });
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    assert!(!painted(&mut native, red()), "it may be over in a moment");
    let clock = native.executor();
    clock.advance_clock(std::time::Duration::from_millis(201));
    frames(&mut native, 3);
    assert!(painted(&mut native, red()));
    let goes_on = |tree: &mut ViewTree, what: &str, cx: &mut gpui_kit::Context<ViewTree>| {
        tree.replace(reads(what), &[], cx)
    };
    cx.update(|cx| window.update(cx, |tree, _, cx| goes_on(tree, "messages", cx)))
        .unwrap();
    assert!(painted(&mut native, red()), "the same wait goes on");
    cx.update(|cx| {
        window.update(cx, |tree, _, cx| {
            tree.set_wait(None);
            goes_on(tree, "older", cx)
        })
    })
    .unwrap();
    assert!(
        !painted(&mut native, red()),
        "once the screen stood whole, what it reads is a wait of its own"
    );
}

#[gpui_kit::test]
fn as_the_wait_of_a_screen_ends_its_signs_are_seen_and_what_covers_them_is_gone(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(gpui_kit::init);
    let window = cx.open_window(size(px(300.), px(200.)), |_, _| {
        let mut tree = ViewTree::new(reading(true));
        tree.set_wait(Some(Default::default()));
        tree
    });
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    let clock = native.executor();
    let goes_by = |millis| clock.advance_clock(std::time::Duration::from_millis(millis));
    let comes = |cover: &str| {
        let held = covered(reading(true), cover, true);
        cx.update(|cx| window.update(cx, |tree, _, cx| tree.replace(held, &[], cx)))
            .unwrap();
    };
    assert!(!painted(&mut native, red()));
    goes_by(100);
    comes("room");
    assert!(painted(&mut native, blue()), "its signs are unseen yet");
    goes_by(99);
    assert!(painted(&mut native, blue()));
    assert!(!painted(&mut native, red()));
    goes_by(1);
    assert!(
        painted(&mut native, red()),
        "in the very frame in which what stood before it goes"
    );
    assert!(
        !painted(&mut native, blue()),
        "however late in the wait it came"
    );
    comes("thread");
    assert!(
        !painted(&mut native, blue()),
        "nothing is unseen any more that it would cover"
    );
}

#[gpui_kit::test]
fn two_parts_that_take_turns_and_say_nothing_of_a_read_do_so_while_a_screen_is_on_its_way(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(gpui_kit::init);
    let window = cx.open_window(size(px(300.), px(200.)), |_, cx| {
        let mut tree = ViewTree::new(container("root", []));
        let pressed = crate::motion::now(cx);
        tree.set_wait(Some(crate::motion::Wait::begun(pressed)));
        tree
    });
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    assert!(!painted(&mut native, red()));
    let clock = native.executor();
    let goes_by = |millis| clock.advance_clock(std::time::Duration::from_millis(millis));
    let holds = |held: wire::Node| {
        cx.update(|cx| window.update(cx, |tree, _, cx| tree.replace(held, &[], cx)))
            .unwrap();
    };
    for late in [100, 300] {
        goes_by(late);
        holds(covered(reading(false), "arrow", false));
        for waited in [0, 199] {
            goes_by(waited);
            assert!(painted(&mut native, blue()), "{late} ms late, {waited} on");
            assert!(!painted(&mut native, red()), "{late} ms late, {waited} on");
        }
        goes_by(1);
        assert!(painted(&mut native, red()), "{late} ms late");
        assert!(!painted(&mut native, blue()), "{late} ms late");
        holds(container("root", []));
        assert!(!painted(&mut native, red()));
    }
}

#[gpui_kit::test]
fn what_nobody_saw_leaves_nothing_behind(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let hidden = div().invisible().style().clone();
    let mut below_the_edge = div().w(px(40.)).h(px(40.)).pt(px(60.)).overflow_hidden();
    for around in [hidden, below_the_edge.style().clone()] {
        let holds = container_with_style("holds", around, [card(red())]);
        let window = cx.open_window(size(px(300.), px(200.)), |_, _| {
            ViewTree::new(container("root", [holds]))
        });
        let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
        assert!(!painted(&mut native, red()));
        cx.update(|cx| {
            window.update(cx, |tree, _, cx| {
                tree.replace(container("root", []), &[], cx)
            })
        })
        .unwrap();
        assert!(
            !painted(&mut native, red()),
            "it goes as unseen as it stood"
        );
    }
}

fn turning_card() -> wire::Node {
    wire::Node::Container(view_wire::ContainerNode {
        id: Some(named_id("card")),
        style: crate::render::test_style(div().w(px(40.)).h(px(40.)).bg(red()).style().clone()),
        interactivity: Some(Box::new(wire::Interactivity {
            motion: Some(Box::new(wire::Motion {
                enter: Some(wire::Enter {
                    pose: wire::Pose {
                        scale: Some(0.5),
                        rotate_turns: Some(0.25),
                        ..Default::default()
                    },
                    timing: wire::Timing {
                        duration_ms: 200,
                        ..Default::default()
                    },
                    joining: false,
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
                press: Some(wire::Press {
                    timing,
                    ripple: None,
                }),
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

fn let_go(native: &mut gpui_kit::VisualTestContext) {
    let at = gpui_kit::point(px(20.), px(20.));
    native.simulate_mouse_up(at, gpui_kit::MouseButton::Left, Default::default());
}

/// A row that is blue while it is held, and in it a button that keeps its click to itself.
fn row_with_a_button() -> wire::Node {
    let mut button =
        container_with_style("compare", div().w(px(40.)).h(px(40.)).style().clone(), []);
    if let wire::Node::Container(view_wire::ContainerNode { interactivity, .. }) = &mut button {
        let interactivity = interactivity.get_or_insert_default();
        interactivity.role = Some(gpui_kit::Role::Button);
        interactivity.aria.label = Some("Compare".into());
        interactivity.on_click = Some(31);
        interactivity.consumes_click = true;
    }
    let mut row = pressable();
    if let wire::Node::Container(view_wire::ContainerNode { children, .. }) = &mut row {
        children.push(button);
    }
    row
}

fn page(key: &str, depth: u32, child: Option<wire::Node>) -> wire::Node {
    let mut page = container_with_style(key, div().size_full().style().clone(), child);
    if let wire::Node::Container(view_wire::ContainerNode { interactivity, .. }) = &mut page {
        interactivity.get_or_insert_default().page = Some(depth);
    }
    container_with_style("view", div().size_full().style().clone(), [page])
}

fn shows(tree: &Entity<ViewTree>, native: &mut gpui_kit::VisualTestContext, root: wire::Node) {
    tree.update(native, |tree, cx| tree.replace(root, &[], cx));
    native.update(crate::render::draw_frame);
    let page_has_moved = std::time::Duration::from_secs(1);
    native.executor().advance_clock(page_has_moved);
    native.update(crate::render::draw_frame);
}

#[gpui_kit::test]
fn a_row_is_let_go_though_a_button_in_it_takes_the_click(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let window = cx.open_window(size(px(300.), px(200.)), |_, _| {
        ViewTree::new(container("root", [row_with_a_button()]))
    });
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    assert!(painted(&mut native, red()));
    press(&mut native);
    assert!(painted(&mut native, red()), "the press eases from red");
    later(&mut native);
    assert!(painted(&mut native, blue()), "the row is held");
    let_go(&mut native);
    assert!(painted(&mut native, blue()), "it eases back from blue");
    later(&mut native);
    assert!(painted(&mut native, red()), "the row is still held");
}

#[gpui_kit::test]
fn a_row_whose_page_was_left_by_a_press_in_it_rests_after_back(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let refs = || page("refs", 0, Some(row_with_a_button()));
    let change = || page("change", 1, None);
    for leaves_while_held in [false, true] {
        let window = cx.open_window(size(px(300.), px(200.)), |_, _| ViewTree::new(refs()));
        let tree = window.root(cx).unwrap();
        let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
        assert!(painted(&mut native, red()));
        press(&mut native);
        if leaves_while_held {
            shows(&tree, &mut native, change());
            let_go(&mut native);
        } else {
            let_go(&mut native);
            shows(&tree, &mut native, change());
        }
        assert!(!painted(&mut native, red()), "another page covers the row");
        shows(&tree, &mut native, refs());
        assert!(
            painted(&mut native, red()),
            "the row is drawn held, left while held: {leaves_while_held}"
        );
    }
}

#[gpui_kit::test]
fn a_row_held_as_its_view_goes_elsewhere_rests_when_it_is_drawn_again(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(gpui_kit::init);
    let window = cx.open_window(size(px(300.), px(200.)), |_, _| {
        ViewTree::new(container("root", [row_with_a_button()]))
    });
    let tree = window.root(cx).unwrap();
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    assert!(painted(&mut native, red()));
    press(&mut native);
    tree.update(&mut native, |tree, _| tree.goes_elsewhere());
    assert!(
        painted(&mut native, red()),
        "no release was heard for the row"
    );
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
    let painted = turned().transform_bounds(bounds);
    assert!((painted.size.width.0 - 10.).abs() < 1e-3, "{painted:?}");
    assert!((painted.size.height.0 - 20.).abs() < 1e-3, "{painted:?}");
    assert!((painted.center().x.0 - 30.).abs() < 1e-3, "{painted:?}");
}

#[test]
fn a_transformed_quad_is_twelve_instance_texels() {
    assert_eq!(std::mem::size_of::<gpui_kit::Quad>(), 192);
}

#[test]
fn a_path_is_split_anew_where_a_turn_puts_it() {
    let corner = |at: f32| gpui_kit::point(gpui_kit::ScaledPixels(at), gpui_kit::ScaledPixels(at));
    let mut arc = gpui_kit::PathBuilder::fill();
    arc.move_to(point(px(0.), px(0.)));
    arc.curve_to(point(px(100.), px(100.)), point(px(100.), px(0.)));
    arc.close();
    let turn = gpui_kit::TransformationMatrix::unit()
        .rotate(gpui_kit::Radians(-std::f32::consts::FRAC_PI_4));
    let painted = gpui_kit::PaintedPath::through(
        arc.build().unwrap(),
        1.,
        turn,
        gpui_kit::ContentMask {
            bounds: Bounds::from_corners(corner(-500.), corner(500.)),
        },
        red().into(),
    );
    let (mut paints, mut curves, mut tiles) = (Vec::new(), Vec::new(), Vec::new());
    painted.append_to(&mut paints, &mut curves, &mut tiles);
    let top = paints[0].bounds.origin.y.0;
    let summit = -100. / 8f32.sqrt();
    assert!(
        (top - summit).abs() < 0.1,
        "{top} is not the arc's own {summit}"
    );
}

#[gpui_kit::test]
fn a_repeat_inside_a_repeat_moves_with_both(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let slides = |by: f32| wire::Pose {
        translate: Some([by, 0.]),
        ..Default::default()
    };
    let wire::Node::Container(mut outer) = mark(slides(20.), wire::Curve::default()) else {
        unreachable!("a mark is a container");
    };
    let around = div().w(px(100.)).h(px(60.)).bg(blue()).style().clone();
    outer.id = Some(named_id("around"));
    outer.style = crate::render::test_style(around);
    outer.children = vec![mark(slides(10.), wire::Curve::default())];
    let window = cx.open_window(size(px(300.), px(200.)), |_, _| {
        ViewTree::new(container("root", [wire::Node::Container(outer)]))
    });
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    native.update(crate::render::refresh_and_draw);
    for _ in 0..5 {
        native
            .executor()
            .advance_clock(std::time::Duration::from_millis(50));
        let (around, inside) = native.update(|window, cx| {
            window.simulate_motion(cx);
            let moved = |colour: gpui_kit::Hsla| {
                let quads = window.painted_quads();
                let quad = (quads.iter())
                    .find(|quad| near(quad.background.as_solid(), colour))
                    .expect("the box");
                across(quad)
            };
            (moved(blue()), moved(red()))
        });
        assert!(around > 0., "the box around it stands still");
        let both = around * 1.5;
        assert!((inside - both).abs() <= 0.5, "{inside} is not {both}");
    }
}

fn moving(
    id: &str,
    look: gpui_kit::Div,
    motion: wire::Motion,
    children: Vec<wire::Node>,
) -> wire::Node {
    let mut look = look;
    wire::Node::Container(view_wire::ContainerNode {
        id: Some(named_id(id)),
        style: crate::render::test_style(look.style().clone()),
        interactivity: Some(Box::new(wire::Interactivity {
            motion: Some(Box::new(motion)),
            ..Default::default()
        })),
        children,
    })
}

fn named_card(id: &str, wide: f32) -> wire::Node {
    let motion = wire::Motion {
        moves: slides(Some("face")),
        ..Default::default()
    };
    moving(
        id,
        div().w(px(wide)).h(px(40.)).bg(red()),
        motion,
        Vec::new(),
    )
}

/// Slides, comes in from thirty pixels lower and stays as a ghost once it leaves.
fn comes_and_goes(name: Option<&str>) -> wire::Motion {
    let from = wire::Pose {
        translate: Some([0., 30.]),
        ..Default::default()
    };
    let enter = moves().exit.map(|exit| wire::Enter {
        pose: from,
        timing: exit.timing,
        joining: false,
    });
    wire::Motion {
        enter,
        moves: slides(name),
        ..moves()
    }
}

fn lively_card(name: Option<&str>, holds: Vec<wire::Node>) -> wire::Node {
    let look = div().w(px(40.)).h(px(40.)).bg(red());
    moving("card", look, comes_and_goes(name), holds)
}

fn rows(held: [Option<wire::Node>; 2]) -> wire::Node {
    let row = |(at, card): (usize, Option<wire::Node>)| {
        let look = div().w_full().h(px(60.)).flex_none().style().clone();
        container_with_style(&format!("row-{at}"), look, card)
    };
    container("root", held.into_iter().enumerate().map(row))
}

const PAPER: f32 = 120.;

/// Twelve rows of sixty pixels in a list `PAPER` high, from row `top` on: every one is sent, two are
/// in sight and one holds `card`. What the page holds `below` stands under the list.
fn paper(top: usize, held: usize, card: wire::Node, below: Option<wire::Node>) -> wire::Node {
    let mut card = Some(card);
    let row = |at: usize| {
        let look = div().w_full().h(px(60.)).flex_none().style().clone();
        let card = card.take_if(|_| at == held);
        container_with_style(&format!("row-{at}"), look, card)
    };
    let list = wire::Node::List {
        id: named_id("paper"),
        path: vec![named_id("page"), named_id("sheet"), named_id("paper")],
        item_count: 12,
        alignment: wire::ListAlignment::Top,
        overdraw: 0.,
        sizing: wire::ListSizingBehavior::Auto,
        following_tail: false,
        revision: 0,
        commands: vec![wire::ListCommand::ScrollTo(wire::ListOffset {
            item_ix: top,
            offset_in_item: 0.,
        })],
        request_handler: 41,
        scroll_handler: None,
        range_start: 0,
        style: crate::render::test_style(div().size_full().style().clone()),
        interactivity: Default::default(),
        children: (0..12).map(row).collect(),
    };
    let sheet = div().w_full().h(px(PAPER)).flex_none().style().clone();
    let sheet = container_with_style("sheet", sheet, [list]);
    container("page", [sheet].into_iter().chain(below))
}

fn face_in(top: usize, held: usize) -> wire::Node {
    paper(top, held, named_card("card", 40.), None)
}

fn cards(native: &mut gpui_kit::VisualTestContext) -> Vec<[f32; 4]> {
    seen(native, red())
}

/// Each box of `colour` as it is seen, in the order it is painted: where, and how wide and high.
pub(super) fn seen(
    native: &mut gpui_kit::VisualTestContext,
    colour: gpui_kit::Hsla,
) -> Vec<[f32; 4]> {
    native.update(crate::render::refresh_and_draw);
    shown(native, colour)
}

fn shown(native: &mut gpui_kit::VisualTestContext, colour: gpui_kit::Hsla) -> Vec<[f32; 4]> {
    native.update(|window, _| {
        let scale = window.scale_factor();
        let quads = window.painted_quads().into_iter();
        quads
            .filter(|quad| near(quad.background.as_solid(), colour))
            .map(|quad| {
                let painted = quad.transformation.transform_bounds(quad.bounds);
                let seen = painted.intersect(&quad.content_mask.bounds);
                let (at, size) = (seen.origin, seen.size);
                [at.x, at.y, size.width, size.height].map(|side| side.0 / scale)
            })
            .collect()
    })
}

struct Rows {
    window: gpui_kit::WindowHandle<ViewTree>,
    native: gpui_kit::VisualTestContext,
}

impl Rows {
    fn open(held: [Option<wire::Node>; 2], cx: &mut gpui_kit::TestAppContext) -> Self {
        Self::draw(rows(held), cx)
    }

    fn draw(root: wire::Node, cx: &mut gpui_kit::TestAppContext) -> Self {
        cx.update(gpui_kit::init);
        let window = cx.open_window(size(px(300.), px(200.)), |_, _| ViewTree::new(root));
        let native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
        Self { window, native }
    }

    fn holds(&mut self, held: [Option<wire::Node>; 2], cx: &mut gpui_kit::TestAppContext) {
        self.takes(rows(held), cx);
    }

    fn takes(&mut self, root: wire::Node, cx: &mut gpui_kit::TestAppContext) {
        let window = self.window;
        cx.update(|cx| window.update(cx, |tree, _, cx| tree.replace(root, &[], cx)))
            .unwrap();
    }

    fn card(&mut self) -> [f32; 4] {
        let cards = cards(&mut self.native);
        assert_eq!(cards.len(), 1, "one card is drawn: {cards:?}");
        cards[0]
    }
}

fn close(a: [f32; 4], b: [f32; 4]) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1.)
}

#[gpui_kit::test]
fn a_named_node_drawn_in_another_row_slides_there(cx: &mut gpui_kit::TestAppContext) {
    let mut rows = Rows::open([Some(named_card("card", 40.)), None], cx);
    let began = rows.card();
    rows.holds([None, Some(named_card("card", 40.))], cx);
    assert_eq!(rows.card(), began, "it starts where it was");
    frames(&mut rows.native, 12);
    let [_, at, ..] = rows.card();
    assert!(began[1] + 5. < at && at < began[1] + 55., "{at}");
    frames(&mut rows.native, 20);
    let [_, at, ..] = rows.card();
    assert_eq!(at, began[1] + 60.);
}

/// A sheet as tall as what it holds: two choices with a mark under the one `picked`, and a field
/// that only the second has.
fn two_ways(picked: usize) -> wire::Node {
    let choice = |at: usize| {
        let mark = (at == picked).then(|| {
            let motion = wire::Motion {
                moves: Some(goes(Some("picked"))),
                ..Default::default()
            };
            let look = div().absolute().inset_0().bg(red());
            moving("mark", look, motion, Vec::new())
        });
        let look = div().relative().w(px(100.)).h(px(40.)).style().clone();
        container_with_style(&format!("choice-{at}"), look, mark)
    };
    let row = div().flex().flex_row().style().clone();
    let choices = container_with_style("choices", row, [choice(0), choice(1)]);
    let field = (picked == 1).then(|| {
        let look = div().w_full().h(px(80.)).flex_none().style().clone();
        container_with_style("field", look, [])
    });
    let sheet = wire::Node::Sheet {
        id: named_id("ways"),
        label: Some("Add an account".into()),
        style: crate::render::plain_style(),
        detents: Vec::new(),
        on_dismiss: None,
        docks_below: None,
        child: Box::new(container("rows", [choices].into_iter().chain(field))),
    };
    let page = container("page", [sheet]);
    sized("root", page, Some(fill()), Some(fill()))
}

fn the_mark_of_a_choice_slides_as_its_sheet_grows(
    window: [f32; 2],
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(gpui_kit::init);
    let [wide, high] = window.map(px);
    let window = cx.open_window(size(wide, high), |_, _| ViewTree::new(two_ways(0)));
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    frames(&mut native, 120);
    let on_its_row = |native: &mut gpui_kit::VisualTestContext| {
        let marks = cards(native);
        assert_eq!(marks.len(), 1, "one mark is drawn: {marks:?}");
        let row = native.update(|window, _| {
            let choices = window.find(crate::render::view_id("choices"));
            choices.bounds().origin.map(f32::from)
        });
        let [x, y, ..] = marks[0];
        [x - row.x, y - row.y].map(f32::round)
    };
    assert_eq!(on_its_row(&mut native), [0., 0.]);
    cx.update(|cx| window.update(cx, |tree, _, cx| tree.replace(two_ways(1), &[], cx)))
        .unwrap();
    assert_eq!(on_its_row(&mut native), [0., 0.], "it jumped");
    frames(&mut native, 12);
    let [x, y] = on_its_row(&mut native);
    assert!(5. < x && x < 95., "{x}");
    assert_eq!(y, 0., "it left its row");
    frames(&mut native, 60);
    assert_eq!(on_its_row(&mut native), [100., 0.]);
}

#[gpui_kit::test]
fn a_mark_slides_in_a_dialog_that_grows_with_the_choice(cx: &mut gpui_kit::TestAppContext) {
    the_mark_of_a_choice_slides_as_its_sheet_grows([1000., 900.], cx);
}

#[gpui_kit::test]
fn a_mark_slides_in_a_docked_sheet_that_grows_with_the_choice(cx: &mut gpui_kit::TestAppContext) {
    crate::contract::testing::touch_first_for_test(true);
    the_mark_of_a_choice_slides_as_its_sheet_grows([390., 844.], cx);
}

#[gpui_kit::test]
fn a_node_that_only_goes_by_its_name_moves_with_what_holds_it(cx: &mut gpui_kit::TestAppContext) {
    let card = || {
        let motion = wire::Motion {
            moves: Some(goes(Some("face"))),
            ..Default::default()
        };
        let look = div().w(px(40.)).h(px(40.)).bg(red());
        moving("card", look, motion, Vec::new())
    };
    let root = |above: f32, held: [Option<wire::Node>; 2]| {
        let above = div().h(px(above)).flex_none().style().clone();
        container(
            "root",
            [container_with_style("above", above, []), rows(held)],
        )
    };
    cx.update(gpui_kit::init);
    let window = cx.open_window(size(px(300.), px(400.)), |_, _| {
        ViewTree::new(root(0., [Some(card()), None]))
    });
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    let show = |tree: wire::Node, cx: &mut gpui_kit::TestAppContext| {
        cx.update(|cx| window.update(cx, |held, _, cx| held.replace(tree, &[], cx)))
            .unwrap();
    };
    assert_eq!(cards(&mut native), [[0., 0., 40., 40.]]);
    show(root(100., [Some(card()), None]), cx);
    assert_eq!(cards(&mut native), [[0., 100., 40., 40.]]);
    show(root(100., [None, Some(card())]), cx);
    assert_eq!(cards(&mut native), [[0., 100., 40., 40.]]);
    frames(&mut native, 12);
    let [_, at, ..] = cards(&mut native)[0];
    assert!((105. ..155.).contains(&at), "{at}");
    frames(&mut native, 20);
    assert_eq!(cards(&mut native), [[0., 160., 40., 40.]]);
}

#[gpui_kit::test]
fn a_node_that_goes_over_all_is_cut_by_what_holds_it_only_once_it_has_come(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(gpui_kit::init);
    let window = cx.open_window(size(px(300.), px(400.)), |_, _| ViewTree::new(tiles(0)));
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    assert_eq!(cards(&mut native), [[0., 0., 40., 30.]]);
    cx.update(|cx| window.update(cx, |held, _, cx| held.replace(tiles(1), &[], cx)))
        .unwrap();
    assert_eq!(cards(&mut native), [[0., 0., 40., 40.]]);
    frames(&mut native, 12);
    let [_, at, _, tall] = cards(&mut native)[0];
    assert!((3. ..28.).contains(&at), "{at}");
    assert_eq!(tall, 40.);
    frames(&mut native, 20);
    assert_eq!(cards(&mut native), [[0., 30., 40., 30.]]);
}

#[gpui_kit::test]
fn a_move_that_has_ended_stays_ended_as_a_dialog_opens_and_closes_over_it(
    cx: &mut gpui_kit::TestAppContext,
) {
    let page = |held: [Option<wire::Node>; 2], is_open: bool| {
        let over = match is_open {
            false => container("over", [rows(held)]),
            true => wire::Node::Overlay {
                id: named_id("over"),
                label: Some("Picture".to_owned()),
                style: crate::render::plain_style(),
                on_dismiss: None,
                children: vec![rows(held), container("dialog", [])],
            },
        };
        container("page", [over])
    };
    let moved = || [None, Some(named_card("card", 40.))];
    let mut rows = Rows::draw(page([Some(named_card("card", 40.)), None], false), cx);
    let [left, top, ..] = rows.card();
    rows.takes(page(moved(), false), cx);
    frames(&mut rows.native, 32);
    let there = [left, top + 60., 40., 40.];
    assert_eq!(rows.card(), there);
    for is_open in [true, false] {
        rows.takes(page(moved(), is_open), cx);
        assert_eq!(rows.card(), there, "as it opens: {is_open}");
        frames(&mut rows.native, 6);
        assert_eq!(rows.card(), there, "once it opened: {is_open}");
    }
}

#[gpui_kit::test]
fn a_named_node_slides_where_only_what_changed_is_drawn(cx: &mut gpui_kit::TestAppContext) {
    let mut rows = Rows::open([Some(named_card("card", 40.)), None], cx);
    let began = rows.card();
    rows.holds([None, Some(named_card("card", 40.))], cx);
    rows.native.run_until_parked();
    assert_eq!(shown(&mut rows.native, red()), [began]);
}

#[gpui_kit::test]
fn what_a_named_node_holds_is_its_own_where_the_same_was_drawn_before(
    cx: &mut gpui_kit::TestAppContext,
) {
    let card = |name: &str, colour: gpui_kit::Hsla| {
        let dot = div().w(px(10.)).h(px(10.)).bg(colour);
        let dot = moving("dot", dot, moves(), Vec::new());
        let motion = wire::Motion {
            moves: Some(wire::Moves {
                name: Some(name.into()),
                ..Default::default()
            }),
            ..Default::default()
        };
        Some(moving(
            "card",
            div().w(px(40.)).h(px(40.)),
            motion,
            vec![dot],
        ))
    };
    let dots = |native: &mut gpui_kit::VisualTestContext| {
        native.run_until_parked();
        native.update(|window, _| {
            let side = 10. * window.scale_factor();
            let quads = window.painted_quads().into_iter();
            let dots = quads.filter(|quad| quad.bounds.size.width.0 == side);
            let colours = dots.filter_map(|quad| quad.background.as_solid());
            colours.collect::<Vec<_>>()
        })
    };
    let mut rows = Rows::open([card("one", red()), card("two", blue())], cx);
    rows.native.update(crate::render::refresh_and_draw);
    rows.holds([card("one", blue()), card("two", blue())], cx);
    rows.native.update(crate::render::refresh_and_draw);
    frames(&mut rows.native, 12);
    let before = dots(&mut rows.native);
    assert!(!near(Some(before[0]), red()), "{before:?}");
    assert!(!near(Some(before[0]), blue()), "{before:?}");
    rows.holds([card("two", blue()), card("one", blue())], cx);
    let traded = dots(&mut rows.native);
    assert!(near(Some(traded[0]), blue()), "{traded:?}");
    assert!(near(Some(traded[1]), before[0]), "{before:?} {traded:?}");
}

#[gpui_kit::test]
fn a_repeat_is_drawn_where_it_stands_once_it_is_laid_elsewhere(cx: &mut gpui_kit::TestAppContext) {
    let below = |height: f32| {
        let above = div().h(px(height)).flex_none().style().clone();
        let own = div().w(px(40.)).h(px(40.)).bg(red()).style().clone();
        let mut mark = repeating(own, div().opacity(0.5).style().clone());
        let motion = mark.interactivity_mut().and_then(|has| has.motion.as_mut());
        motion.unwrap().moves = slides(None);
        container("root", [container_with_style("above", above, []), mark])
    };
    cx.update(gpui_kit::init);
    let window = cx.open_window(size(px(300.), px(200.)), |_, _| ViewTree::new(below(0.)));
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    assert_eq!(cards(&mut native), [[0., 0., 40., 40.]]);
    let next = below(100.);
    cx.update(|cx| window.update(cx, |tree, _, cx| tree.replace(next, &[], cx)))
        .unwrap();
    assert_eq!(cards(&mut native), [[0., 100., 40., 40.]]);
    frames(&mut native, 4);
    assert_eq!(cards(&mut native), [[0., 100., 40., 40.]]);
}

#[gpui_kit::test]
fn a_named_node_drawn_larger_elsewhere_grows_from_the_box_it_had(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut rows = Rows::open([Some(named_card("small", 40.)), None], cx);
    let began = rows.card();
    rows.holds([None, Some(named_card("large", 120.))], cx);
    assert!(close(rows.card(), began), "{began:?} {:?}", rows.card());
    frames(&mut rows.native, 12);
    let [_, _, wide, high] = rows.card();
    assert!(45. < wide && wide < 115., "{wide}");
    assert!((high - 40.).abs() < 1., "its height never changed: {high}");
    frames(&mut rows.native, 20);
    let landed = [began[0], began[1] + 60., 120., 40.];
    assert_eq!(rows.card(), landed);
}

#[gpui_kit::test]
fn a_named_node_carried_back_on_its_way_goes_on_from_where_it_is_drawn(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut rows = Rows::open([Some(named_card("card", 40.)), None], cx);
    let began = rows.card();
    rows.holds([None, Some(named_card("card", 40.))], cx);
    rows.card();
    frames(&mut rows.native, 12);
    let there = rows.card();
    assert!(there[1] > began[1] + 5., "{there:?}");
    rows.holds([Some(named_card("card", 40.)), None], cx);
    assert!(close(rows.card(), there), "{there:?} {:?}", rows.card());
    frames(&mut rows.native, 32);
    assert_eq!(rows.card(), began);
}

#[gpui_kit::test]
fn two_nodes_of_one_name_are_each_drawn_where_they_stand(cx: &mut gpui_kit::TestAppContext) {
    let mut rows = Rows::open([Some(named_card("one", 40.)), None], cx);
    let [left, top, ..] = rows.card();
    let both = [Some(named_card("one", 40.)), Some(named_card("two", 40.))];
    rows.holds(both, cx);
    let stand = [[left, top, 40., 40.], [left, top + 60., 40., 40.]];
    assert_eq!(cards(&mut rows.native), stand);
    frames(&mut rows.native, 12);
    assert_eq!(cards(&mut rows.native), stand);
}

#[gpui_kit::test]
fn a_named_node_that_was_in_no_row_is_drawn_where_it_comes(cx: &mut gpui_kit::TestAppContext) {
    let mut rows = Rows::open([Some(named_card("card", 40.)), None], cx);
    let [left, top, ..] = rows.card();
    rows.holds([None, None], cx);
    assert!(cards(&mut rows.native).is_empty());
    rows.holds([None, Some(named_card("card", 40.))], cx);
    assert_eq!(rows.card(), [left, top + 60., 40., 40.]);
}

#[gpui_kit::test]
fn under_reduce_motion_a_named_node_is_drawn_in_its_new_row_at_once(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut rows = Rows::open([Some(named_card("card", 40.)), None], cx);
    cx.update(|cx| cx.set_reduce_motion(true));
    let [left, top, ..] = rows.card();
    rows.holds([None, Some(named_card("card", 120.))], cx);
    assert_eq!(rows.card(), [left, top + 60., 120., 40.]);
}

#[gpui_kit::test]
fn a_node_that_stays_where_it_is_is_the_same_node_with_a_name_and_without(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut rows = Rows::open([Some(lively_card(None, Vec::new())), None], cx);
    let stands = rows.card();
    for name in [Some("face"), None, Some("face")] {
        rows.holds([Some(lively_card(name, Vec::new())), None], cx);
        assert_eq!(
            rows.card(),
            stands,
            "it neither leaves nor comes in: {name:?}"
        );
        frames(&mut rows.native, 4);
        assert_eq!(rows.card(), stands);
    }
}

#[gpui_kit::test]
fn what_a_named_node_holds_goes_with_it_as_it_stood_in_it(cx: &mut gpui_kit::TestAppContext) {
    let card = || {
        let dot = div().absolute().left(px(8.)).top(px(6.));
        let dot = dot.w(px(10.)).h(px(10.)).bg(green());
        let dot = moving("dot", dot, comes_and_goes(None), Vec::new());
        lively_card(Some("face"), vec![dot])
    };
    let mut rows = Rows::open([Some(card()), None], cx);
    let began = rows.card();
    rows.holds([None, Some(card())], cx);
    assert_eq!(rows.card(), began);
    for _ in 0..8 {
        let [left, top, ..] = rows.card();
        let dots = seen(&mut rows.native, green());
        assert_eq!(dots.len(), 1, "none is left behind: {dots:?}");
        let stands = [left + 8., top + 6., 10., 10.];
        assert!(close(dots[0], stands), "{dots:?} {stands:?}");
        frames(&mut rows.native, 4);
    }
    assert_eq!(rows.card()[1], began[1] + 60.);
}

#[gpui_kit::test]
fn what_a_named_node_holds_takes_no_place_of_the_node_that_stood_there(
    cx: &mut gpui_kit::TestAppContext,
) {
    let card = |id: &str, name: Option<&str>, left: f32| {
        let dot = div().absolute().left(px(left)).top(px(6.));
        let dot = dot.w(px(10.)).h(px(10.)).bg(green());
        let dot = moving("dot", dot, comes_and_goes(None), Vec::new());
        let look = div().w(px(40.)).h(px(40.)).bg(red());
        Some(moving(id, look, comes_and_goes(name), vec![dot]))
    };
    let another = || card("card", None, 28.);
    let begins = || [card("card", Some("face"), 8.), another()];
    let mut rows = Rows::open(begins(), cx);
    for through_a_frame_not_drawn in [false, true] {
        rows.holds(begins(), cx);
        frames(&mut rows.native, 32);
        let began = cards(&mut rows.native)[0];
        if through_a_frame_not_drawn {
            rows.holds([card("other", Some("face"), 8.), another()], cx);
        }
        rows.holds([None, card("card", Some("face"), 8.)], cx);
        assert_eq!(rows.card(), began);
        for _ in 0..8 {
            let [left, top, ..] = rows.card();
            let dots = seen(&mut rows.native, green());
            let stands = [left + 8., top + 6., 10., 10.];
            assert!(
                dots.len() == 1 && close(dots[0], stands),
                "{dots:?} {stands:?}"
            );
            frames(&mut rows.native, 4);
        }
    }
}

#[gpui_kit::test]
fn a_node_that_takes_its_name_back_slides_from_where_the_name_was(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut rows = Rows::open([Some(lively_card(Some("face"), Vec::new())), None], cx);
    let small = rows.card();
    let bare = Some(lively_card(None, Vec::new()));
    rows.holds([bare, Some(named_card("large", 120.))], cx);
    let both = cards(&mut rows.native);
    assert_eq!(both.len(), 2, "{both:?}");
    assert!(both.iter().all(|card| close(*card, small)), "{both:?}");
    frames(&mut rows.native, 32);
    let large = [small[0], small[1] + 60., 120., 40.];
    assert_eq!(cards(&mut rows.native), [small, large]);
    rows.holds([Some(lively_card(Some("face"), Vec::new())), None], cx);
    assert!(close(rows.card(), large), "{large:?} {:?}", rows.card());
    frames(&mut rows.native, 32);
    assert_eq!(rows.card(), small);
}

#[gpui_kit::test]
fn a_row_leaves_without_the_named_node_that_goes_on_in_another(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let row = |id: &str, holds: Vec<wire::Node>| {
        let look = div().w_full().h(px(60.)).flex_none().bg(green());
        moving(id, look, moves(), holds)
    };
    let card = || vec![named_card("card", 40.)];
    let began = container("root", [row("one", card()), row("two", Vec::new())]);
    let window = cx.open_window(size(px(300.), px(200.)), |_, _| ViewTree::new(began));
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    assert_eq!(cards(&mut native).len(), 1);
    let one_leaves = container("root", [row("two", card())]);
    cx.update(|cx| window.update(cx, |tree, _, cx| tree.replace(one_leaves, &[], cx)))
        .unwrap();
    assert_eq!(seen(&mut native, green()).len(), 2, "the row goes out");
    assert_eq!(cards(&mut native).len(), 1, "the card is drawn once");
}

#[gpui_kit::test]
fn a_named_node_slides_between_rows_of_a_list_that_are_in_sight(cx: &mut gpui_kit::TestAppContext) {
    let mut rows = Rows::draw(face_in(0, 0), cx);
    let [left, top, ..] = rows.card();
    rows.takes(face_in(0, 1), cx);
    assert_eq!(rows.card(), [left, top, 40., 40.], "it starts where it was");
    frames(&mut rows.native, 12);
    let [_, at, ..] = rows.card();
    assert!(top < at && at < top + 60., "{at}");
    frames(&mut rows.native, 20);
    assert_eq!(rows.card(), [left, top + 60., 40., 40.]);
}

#[gpui_kit::test]
fn a_named_node_that_goes_to_a_row_out_of_sight_leaves_past_that_edge_of_its_list(
    cx: &mut gpui_kit::TestAppContext,
) {
    for (top, to) in [(0, 9), (6, 1)] {
        let mut rows = Rows::draw(face_in(top, top), cx);
        let began = rows.card();
        rows.takes(face_in(top, to), cx);
        assert_eq!(rows.card(), began, "it starts where it was");
        let mut at = began[1];
        let mut low = at + began[3];
        for _ in 0..30 {
            frames(&mut rows.native, 1);
            let Some([left, now, _, high]) = cards(&mut rows.native).pop() else {
                break;
            };
            assert_eq!(left, began[0]);
            match to > top {
                true => assert!(at < now && now + high < PAPER + 0.1, "{now} after {at}"),
                false => assert!(now == 0. && now + high < low, "{high} after {low}"),
            }
            (at, low) = (now, now + high);
        }
        frames(&mut rows.native, 30);
        assert!(cards(&mut rows.native).is_empty(), "it is past the edge");
    }
}

#[gpui_kit::test]
fn a_named_node_that_comes_from_a_row_out_of_sight_comes_in_over_that_edge_of_its_list(
    cx: &mut gpui_kit::TestAppContext,
) {
    for (top, from) in [(0, 9), (6, 1)] {
        let mut rows = Rows::draw(face_in(top, from), cx);
        assert!(cards(&mut rows.native).is_empty());
        rows.takes(face_in(top, top + 1), cx);
        assert!(
            cards(&mut rows.native).is_empty(),
            "it starts past the edge"
        );
        frames(&mut rows.native, 12);
        let [left, at, ..] = rows.card();
        match from > top {
            true => assert!(60. < at && at < PAPER, "{at}"),
            false => assert!(at < 60., "{at}"),
        }
        frames(&mut rows.native, 20);
        assert_eq!(rows.card(), [left, 60., 40., 40.]);
    }
}

#[gpui_kit::test]
fn a_named_node_called_back_on_its_way_out_of_sight_goes_on_from_where_it_is_drawn(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut rows = Rows::draw(face_in(0, 0), cx);
    let began = rows.card();
    rows.takes(face_in(0, 9), cx);
    rows.card();
    frames(&mut rows.native, 12);
    let turned = rows.card();
    assert!(began[1] + 5. < turned[1], "{turned:?}");
    rows.takes(face_in(0, 0), cx);
    let now = rows.card();
    assert!(close(now, turned), "{now:?} {turned:?}");
    frames(&mut rows.native, 32);
    assert_eq!(rows.card(), began);
}

#[gpui_kit::test]
fn a_named_node_sent_out_of_sight_and_back_between_two_drawings_is_drawn_once(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut rows = Rows::draw(face_in(0, 0), cx);
    let [left, top, ..] = rows.card();
    rows.takes(face_in(0, 9), cx);
    rows.takes(face_in(0, 1), cx);
    assert_eq!(rows.card(), [left, top, 40., 40.]);
    frames(&mut rows.native, 32);
    assert_eq!(rows.card(), [left, top + 60., 40., 40.]);
}

#[gpui_kit::test]
fn a_named_node_taken_out_of_sight_from_beside_the_list_leaves_as_it_does(
    cx: &mut gpui_kit::TestAppContext,
) {
    let named = || lively_card(Some("face"), Vec::new());
    let other = || container("other", None);
    let mut rows = Rows::draw(paper(0, 0, other(), Some(named())), cx);
    let began = rows.card();
    rows.takes(paper(0, 9, named(), None), cx);
    assert_eq!(rows.card(), began, "it is drawn leaving");
    frames(&mut rows.native, 32);
    assert!(cards(&mut rows.native).is_empty());
}

#[gpui_kit::test]
fn a_named_node_come_out_of_sight_to_beside_the_list_enters(cx: &mut gpui_kit::TestAppContext) {
    let named = || lively_card(Some("face"), Vec::new());
    let mut rows = Rows::draw(paper(0, 11, named(), None), cx);
    assert!(cards(&mut rows.native).is_empty());
    rows.takes(paper(0, 12, named(), Some(named())), cx);
    assert_eq!(rows.card()[1], PAPER + 30., "it comes in from thirty lower");
    frames(&mut rows.native, 32);
    assert_eq!(rows.card()[1], PAPER);
}

#[gpui_kit::test]
fn a_named_node_that_slides_nowhere_comes_out_of_sight_and_goes_there_as_itself(
    cx: &mut gpui_kit::TestAppContext,
) {
    let named = || {
        let motion = wire::Motion {
            moves: Some(wire::Moves {
                name: Some("face".into()),
                ..Default::default()
            }),
            ..comes_and_goes(None)
        };
        let look = div().w(px(40.)).h(px(40.)).bg(red());
        moving("card", look, motion, Vec::new())
    };
    let mut rows = Rows::draw(paper(0, 11, named(), None), cx);
    assert!(cards(&mut rows.native).is_empty());
    rows.takes(paper(0, 0, named(), None), cx);
    assert_eq!(rows.card()[1], 30., "it comes in from thirty lower");
    frames(&mut rows.native, 32);
    let rests = rows.card();
    assert_eq!(rests[1], 0.);
    rows.takes(paper(0, 11, named(), None), cx);
    assert_eq!(rows.card(), rests, "it is drawn leaving where it stood");
    frames(&mut rows.native, 32);
    assert!(cards(&mut rows.native).is_empty());
}

#[gpui_kit::test]
fn a_named_node_that_goes_out_of_sight_as_its_row_leaves_is_drawn_leaving_once(
    cx: &mut gpui_kit::TestAppContext,
) {
    let named = || lively_card(Some("face"), Vec::new());
    let look = div().w_full().h(px(60.)).flex_none();
    let mut page = paper(0, 12, named(), None);
    let list = &mut page.children_mut()[0].children_mut()[0];
    list.children_mut()[0] = moving("removed", look, moves(), vec![named()]);
    let mut rows = Rows::draw(page, cx);
    let began = rows.card();
    rows.takes(paper(0, 9, named(), None), cx);
    assert_eq!(rows.card(), began);
    frames(&mut rows.native, 32);
    assert!(cards(&mut rows.native).is_empty());
}

/// A plot that holds `held`, as far down its page as `above`.
fn plot(above: f32, held: Option<wire::Node>) -> wire::Node {
    let above = div().h(px(above)).flex_none().style().clone();
    let plot = div().relative().w(px(80.)).h(px(50.)).style().clone();
    let above = container_with_style("above", above, []);
    container("page", [above, container_with_style("plot", plot, held)])
}

fn in_a_dialog(page: wire::Node) -> wire::Node {
    let whole = || div().size_full().style().clone();
    wire::Node::Overlay {
        id: named_id("form"),
        label: Some("Form".into()),
        on_dismiss: None,
        children: vec![
            container("base", []),
            container_with_style("modal", whole(), [page]),
        ],
        style: crate::render::test_style(whole()),
    }
}

#[gpui_kit::test]
fn what_leaves_goes_where_what_held_it_goes(cx: &mut gpui_kit::TestAppContext) {
    for over_the_page in [false, true] {
        let page = |above, held| match over_the_page {
            true => in_a_dialog(plot(above, held)),
            false => plot(above, held),
        };
        let mut drawn = Rows::draw(page(0., Some(card(red()))), cx);
        assert_eq!(drawn.card(), [0., 0., 40., 40.]);
        for above in [100., 60.] {
            drawn.takes(page(above, None), cx);
            assert_eq!(drawn.card(), [0., above, 40., 40.]);
        }
        frames(&mut drawn.native, 30);
        assert!(cards(&mut drawn.native).is_empty(), "and is gone");
    }
}

#[gpui_kit::test]
fn what_leaves_goes_with_its_container_whatever_stands_between(cx: &mut gpui_kit::TestAppContext) {
    let breathes = || wire::Interactivity {
        motion: Some(Box::new(wire::Motion {
            repeat: Some(wire::Repeat {
                timing: moves().change.unwrap(),
                ..Default::default()
            }),
            ..Default::default()
        })),
        ..Default::default()
    };
    for under_a_layer in [false, true] {
        let whole = || crate::render::test_style(div().size_full().style().clone());
        let page = |above, held: Option<wire::Node>| {
            let unnamed = wire::Node::Container(view_wire::ContainerNode {
                id: None,
                style: whole(),
                interactivity: (!under_a_layer).then(|| Box::new(breathes())),
                children: held.into_iter().collect(),
            });
            let between = match under_a_layer {
                true => wire::Node::Overlay {
                    id: named_id("form"),
                    label: None,
                    on_dismiss: None,
                    children: vec![unnamed],
                    style: whole(),
                },
                false => unnamed,
            };
            plot(above, Some(between))
        };
        let mut drawn = Rows::draw(page(0., Some(card(red()))), cx);
        assert_eq!(drawn.card(), [0., 0., 40., 40.]);
        drawn.takes(page(100., None), cx);
        assert_eq!(drawn.card(), [0., 100., 40., 40.]);
    }
}

#[gpui_kit::test]
fn what_leaves_is_gone_with_what_holds_it(cx: &mut gpui_kit::TestAppContext) {
    let mut drawn = Rows::draw(plot(20., Some(card(red()))), cx);
    drawn.takes(plot(20., None), cx);
    assert_eq!(drawn.card(), [0., 20., 40., 40.]);
    drawn.takes(container("page", []), cx);
    assert!(cards(&mut drawn.native).is_empty());
}

#[gpui_kit::test]
fn what_leaves_with_what_held_it_goes_with_what_held_both(cx: &mut gpui_kit::TestAppContext) {
    let under = |above: f32, page: wire::Node| {
        let above = div().h(px(above)).flex_none().style().clone();
        container("root", [container_with_style("over", above, []), page])
    };
    let mut drawn = Rows::draw(under(0., plot(20., None)), cx);
    drawn.takes(under(0., plot(20., Some(card(red())))), cx);
    assert_eq!(drawn.card(), [0., 20., 40., 40.]);
    drawn.takes(under(50., container("page", [])), cx);
    assert_eq!(drawn.card(), [0., 70., 40., 40.]);
}

#[gpui_kit::test]
fn what_leaves_with_all_that_held_it_goes_out_where_it_stood(cx: &mut gpui_kit::TestAppContext) {
    let mut drawn = Rows::draw(plot(20., Some(card(red()))), cx);
    assert_eq!(drawn.card(), [0., 20., 40., 40.]);
    drawn.takes(container("another", []), cx);
    assert_eq!(drawn.card(), [0., 20., 40., 40.]);
}

#[gpui_kit::test]
fn what_leaves_goes_where_a_name_takes_what_held_it(cx: &mut gpui_kit::TestAppContext) {
    let holder = |held: Option<wire::Node>| {
        let motion = wire::Motion {
            moves: slides(Some("face")),
            ..Default::default()
        };
        let look = div().w(px(50.)).h(px(50.)).bg(green());
        moving("holder", look, motion, held.into_iter().collect())
    };
    let mut rows = Rows::open([Some(holder(Some(card(red())))), None], cx);
    let began = rows.card();
    rows.holds([None, Some(holder(None))], cx);
    assert_eq!(rows.card(), began, "it sets off where it stood");
    frames(&mut rows.native, 12);
    let [_, at, ..] = rows.card();
    let [_, held_at, ..] = seen(&mut rows.native, green())[0];
    assert!(began[1] + 5. < at && at < began[1] + 55., "{at}");
    assert!((at - held_at).abs() < 0.1, "{at} is not {held_at}");
}

#[gpui_kit::test]
fn a_row_that_leaves_goes_with_its_list(cx: &mut gpui_kit::TestAppContext) {
    let page = |above: f32, has_it: bool| {
        let mut page = paper(0, 12, container("other", None), None);
        if has_it {
            let look = div().w(px(40.)).h(px(40.)).flex_none().bg(red());
            let list = &mut page.children_mut()[0].children_mut()[0];
            list.children_mut()[0] = moving("removed", look, moves(), Vec::new());
        }
        let wire::Node::Container(held) = &mut page else {
            unreachable!("it is a container");
        };
        let above = div().h(px(above)).flex_none().style().clone();
        let above = container_with_style("above", above, []);
        held.children.insert(0, above);
        page
    };
    let mut rows = Rows::draw(page(0., true), cx);
    assert_eq!(rows.card(), [0., 0., 40., 40.]);
    rows.takes(page(50., false), cx);
    assert_eq!(rows.card(), [0., 50., 40., 40.]);
}

#[gpui_kit::test]
fn under_reduce_motion_a_named_node_is_out_of_sight_and_back_at_once(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut rows = Rows::draw(face_in(0, 0), cx);
    cx.update(|cx| cx.set_reduce_motion(true));
    let began = rows.card();
    rows.takes(face_in(0, 9), cx);
    assert!(cards(&mut rows.native).is_empty());
    rows.takes(face_in(0, 0), cx);
    assert_eq!(rows.card(), began);
}

/// A red card that goes to another place over everything its tree draws.
pub(super) fn flying_card() -> wire::Node {
    let motion = wire::Motion {
        moves: Some(wire::Moves {
            above: true,
            ..goes(Some("face"))
        }),
        ..Default::default()
    };
    let look = div().w(px(40.)).h(px(40.)).bg(red());
    moving("card", look, motion, Vec::new())
}

/// Two tiles that cut what they hold, the card in the one `held`.
fn tiles(held: usize) -> wire::Node {
    let tile = |at: usize| {
        let mut look = div().w(px(40.)).h(px(30.)).flex_none().overflow_hidden();
        let card = (at == held).then(flying_card);
        container_with_style(&format!("tile-{at}"), look.style().clone(), card)
    };
    container("root", (0..2).map(tile))
}

/// The tree of tiles in a pane that goes by the name of its place, and is covered where it has none.
struct Shelf {
    tree: gpui_kit::Entity<ViewTree>,
    place: Option<&'static str>,
}

impl gpui_kit::Render for Shelf {
    fn render(
        &mut self,
        _: &mut gpui_kit::Window,
        _: &mut gpui_kit::Context<Self>,
    ) -> impl gpui_kit::IntoElement {
        let pane = |place| div().id(place).size_full().child(self.tree.clone());
        div().size_full().children(self.place.map(pane))
    }
}

struct Flown {
    shelf: gpui_kit::Entity<Shelf>,
    native: gpui_kit::VisualTestContext,
}

impl Flown {
    /// The card a moment after it set off for its other tile, `frames` drawn since.
    fn after(count: usize, cx: &mut gpui_kit::TestAppContext) -> Self {
        cx.update(gpui_kit::init);
        let window = cx.open_window(size(px(300.), px(400.)), |_, cx| Shelf {
            tree: cx.new(|_| ViewTree::new(tiles(0))),
            place: Some("first"),
        });
        let shelf = window.root(cx).unwrap();
        let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
        assert_eq!(cards(&mut native), [[0., 0., 40., 30.]]);
        let tree = shelf.read_with(&native, |shelf, _| shelf.tree.clone());
        tree.update(&mut native, |tree, cx| tree.replace(tiles(1), &[], cx));
        assert_eq!(cards(&mut native), [[0., 0., 40., 40.]]);
        frames(&mut native, count);
        Self { shelf, native }
    }

    fn stands(&mut self, place: Option<&'static str>) -> Vec<[f32; 4]> {
        self.shelf.update(&mut self.native, |shelf, cx| {
            shelf.place = place;
            cx.notify();
        });
        cards(&mut self.native)
    }
}

#[gpui_kit::test]
fn what_played_stays_played_wherever_its_pane_is_drawn_next(cx: &mut gpui_kit::TestAppContext) {
    let mut flown = Flown::after(32, cx);
    let there = vec![[0., 30., 40., 30.]];
    assert_eq!(cards(&mut flown.native), there);
    for place in ["second", "first"] {
        assert_eq!(flown.stands(Some(place)), there, "as it stands {place}");
        frames(&mut flown.native, 6);
        assert_eq!(cards(&mut flown.native), there, "once it stands {place}");
        assert!(flown.stands(None).is_empty());
        assert_eq!(flown.stands(Some(place)), there, "uncovered as the {place}");
        frames(&mut flown.native, 6);
        assert_eq!(cards(&mut flown.native), there, "back as the {place}");
    }
}

/// Nobody sees a card go in a covered pane: it lies in its place once the pane is back.
#[gpui_kit::test]
fn a_move_under_way_goes_on_as_its_pane_moves_and_is_over_once_it_was_covered(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut flown = Flown::after(8, cx);
    let height = |cards: Vec<[f32; 4]>| match cards[..] {
        [[_, at, _, tall]] => {
            assert_eq!(tall, 40., "over everything on its way");
            at
        }
        _ => panic!("one card is drawn: {cards:?}"),
    };
    let left = height(cards(&mut flown.native));
    assert!(0. < left && left < 30., "{left}");
    assert_eq!(height(flown.stands(Some("second"))), left);
    frames(&mut flown.native, 4);
    let further = height(cards(&mut flown.native));
    assert!(left < further && further < 30., "{left}, then {further}");
    assert!(flown.stands(None).is_empty());
    assert_eq!(flown.stands(Some("second")), [[0., 30., 40., 30.]]);
}

/// The card in one of two boxes, the first of which stands half out of the page on the side `out`.
pub(super) fn flying_in(out: gpui_kit::Div, held: usize) -> wire::Node {
    let within = div().left(px(50.)).top(px(50.));
    let place = |(at, place): (usize, gpui_kit::Div)| {
        let mut look = place.absolute().w(px(40.)).h(px(40.));
        let card = (at == held).then(flying_card);
        container_with_style(&format!("place-{at}"), look.style().clone(), card)
    };
    let page = div().relative().size_full().style().clone();
    container_with_style(
        "root",
        page,
        [out, within].into_iter().enumerate().map(place),
    )
}

#[gpui_kit::test]
fn what_goes_over_all_its_tree_draws_stays_in_its_pane(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let out = || div().left(px(-20.)).top_0();
    let window = cx.open_window(size(px(300.), px(200.)), |_, cx| Held {
        tree: cx.new(|_| ViewTree::new(flying_in(out(), 0))),
        left: 100.,
        right: 100.,
    });
    let held = window.root(cx).unwrap();
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    assert_eq!(cards(&mut native), [[100., 0., 20., 40.]]);
    let tree = held.read_with(&native, |held, _| held.tree.clone());
    tree.update(&mut native, |tree, cx| {
        tree.replace(flying_in(out(), 1), &[], cx)
    });
    assert_eq!(cards(&mut native), [[100., 0., 20., 40.]], "as it sets off");
    frames(&mut native, 32);
    assert_eq!(cards(&mut native), [[150., 50., 40., 40.]]);
}
