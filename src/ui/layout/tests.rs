//! The pane model, moved by hand: selection, splitting, focus, pop-in,
//! placement, clamping, rescaling, cycling.

use super::*;

const DESK: (f32, f32) = (1400., 860.);

#[test]
fn rail_selection_focuses_existing_or_replaces_only_focused() {
    let network = crate::runtime::Network::new();
    let mut layout = Layout::default();
    assert!(layout.select("chat"));
    let chat = layout.panes[0].instance;
    layout.split("files");
    assert!(layout.select("chat"));
    assert_eq!(layout.focused, 0);
    assert_eq!(layout.panes[0].instance, chat);
    assert!(!layout.select("chat"));
    layout.place(DESK, &network);
    let frame = layout.panes[0].frame;
    assert!(layout.select("calendar"));
    assert_eq!(layout.panes.len(), 2);
    assert_eq!(layout.panes[0].program, "calendar");
    assert_eq!(
        layout.panes[0].frame, frame,
        "a replaced view keeps its window"
    );
    assert_ne!(layout.panes[0].instance, chat);
    assert_eq!(layout.panes[1].program, "files");
}

#[test]
fn split_opens_on_top_with_unique_instances_and_any_count() {
    let mut layout = Layout::default();
    layout.split("chat");
    layout.split("files");
    assert!(layout.focus(0));
    layout.split("chat");
    assert_eq!(layout.focused, 1);
    assert_eq!(layout.panes[1].program, "chat");
    assert_eq!(
        *layout.stacking().last().unwrap(),
        1,
        "the new window is on top"
    );
    assert_ne!(layout.panes[0].instance, layout.panes[1].instance);
    for _ in 0..64 {
        layout.split("calendar");
    }
    assert_eq!(layout.panes.len(), 67);
    assert!(!layout.focus(67));
}

#[test]
fn a_notice_takes_a_frames_top_and_leaves_its_foot() {
    let frame = part(12., 12., 776., 576.).unwrap();
    assert_eq!(Some(frame.below(60.)), part(12., 60., 776., 528.));
    let lower = part(12., 100., 776., 300.).unwrap();
    assert_eq!(lower.below(60.), lower);
}

#[test]
fn focus_raises_and_closing_focuses_the_window_left_on_top() {
    let mut layout = Layout::default();
    for program in ["chat", "files", "calendar"] {
        layout.split(program);
    }
    assert!(layout.focus(0));
    assert_eq!(layout.stacking(), vec![1, 2, 0]);
    layout.measure(DESK);
    for (index, pane) in layout.panes.iter_mut().enumerate() {
        pane.frame = part(INSET, INSET, 776., 576.);
        pane.frame.as_mut().unwrap().x += index as f32 * 100.;
    }
    assert_eq!(layout.under((50., 50.)), Some(0), "the top of three");
    assert_eq!(layout.under((250., 50.)), Some(0));
    assert_eq!(
        layout.under((850., 50.)),
        Some(2),
        "only the last reaches here"
    );
    assert_eq!(layout.under((990., 50.)), Some(2), "just past its border");
    assert_eq!(layout.under((5., 5.)), None, "the desk's inset");
    layout.panes[0].frame.as_mut().unwrap().x = -200.;
    assert_eq!(layout.under((-50., 50.)), None, "off the desk");
    assert_eq!(layout.under((50., 50.)), Some(0), "on the desk");
    layout.panes[0].frame.as_mut().unwrap().x = INSET;
    layout.over = 60.;
    assert_eq!(layout.under((50., 50.)), None, "on the notice over it");
    assert_eq!(layout.under((50., 70.)), Some(0), "below the notice");
    layout.over = 0.;
    assert!(!layout.focus(0), "already focused and on top");
    assert!(layout.close(0).is_some());
    assert_eq!(layout.focused, 1);
    assert!(layout.close(1).is_some());
    assert!(layout.close(0).is_some());
    assert!(layout.panes.is_empty());
    assert!(layout.close(0).is_none());
    assert!(!layout.focus(0));
}

#[test]
fn popout_and_popin_transfer_instance_and_add_a_window() {
    let mut source = Layout::default();
    source.split("chat");
    let original = source.panes[0].instance;
    let pane = source.close(0).unwrap();
    assert!(source.panes.is_empty());
    let mut destination = Layout::default();
    destination.popin(pane);
    assert_eq!(destination.panes[0].instance, original);
    for _ in 0..16 {
        destination.split("files");
    }
    destination.focus(1);
    let pane = Pane::new("chat");
    let incoming = pane.instance;
    destination.popin(pane);
    assert_eq!(destination.panes.len(), 18);
    assert_eq!(destination.panes[17].instance, incoming);
    assert_eq!(destination.focused, 17);
    assert!(destination.close(18).is_none());
}

#[test]
fn the_first_window_opens_centred_and_later_ones_cascade_inside_it() {
    let network = crate::runtime::Network::new();
    let mut layout = Layout::default();
    layout.split("chat");
    layout.place(DESK, &network);
    let first = layout.panes[0].frame.unwrap();
    assert_eq!(first.x * 2. + first.w, DESK.0);
    assert_eq!(first.y * 2. + first.h, DESK.1);
    assert!(first.w < DESK.0 && first.h < DESK.1);
    layout.split("files");
    layout.place(DESK, &network);
    let second = layout.panes[1].frame.unwrap();
    assert_eq!((second.x, second.y), (first.x + CASCADE, first.y + CASCADE));
    assert!(second.x + second.w <= DESK.0 && second.y + second.h <= DESK.1);
}

#[test]
fn a_frame_stays_wholly_on_the_desk_and_invalid_input_is_refused() {
    let network = crate::runtime::Network::new();
    let mut layout = Layout::default();
    layout.split("chat");
    layout.place(DESK, &network);
    let far = Frame {
        x: 5000.,
        y: -300.,
        w: 10.,
        h: 10.,
    };
    assert!(layout.set_frame(0, far, DESK, &network));
    let kept = layout.panes[0].frame.unwrap();
    assert_eq!(
        kept,
        Frame {
            x: DESK.0 - MIN_WIDTH,
            y: 0.,
            w: MIN_WIDTH,
            h: MIN_HEIGHT,
        }
    );
    let window = Frame {
        x: 200.,
        y: 100.,
        w: 600.,
        h: 400.,
    };
    for (past, inside) in [
        (
            Frame {
                x: DESK.0 - 100.,
                ..window
            },
            Frame {
                x: DESK.0 - 600.,
                ..window
            },
        ),
        (
            Frame {
                y: DESK.1 - 100.,
                ..window
            },
            Frame {
                y: DESK.1 - 400.,
                ..window
            },
        ),
        (Frame { x: -300., ..window }, Frame { x: 0., ..window }),
        (Frame { y: -300., ..window }, Frame { y: 0., ..window }),
    ] {
        assert!(layout.set_frame(0, past, DESK, &network));
        assert_eq!(layout.panes[0].frame, Some(inside), "{past:?}");
    }
    let kept = layout.panes[0].frame.unwrap();
    let nan = Frame {
        x: f32::NAN,
        ..kept
    };
    assert!(!layout.set_frame(0, nan, DESK, &network));
    assert!(!layout.set_frame(3, kept, DESK, &network));
    assert_eq!(layout.panes[0].frame, Some(kept));
}

#[test]
fn a_desk_that_shrinks_brings_every_window_back_inside() {
    let network = crate::runtime::Network::new();
    let mut layout = Layout::default();
    layout.split("chat");
    layout.split("files");
    layout.measure(DESK);
    layout.settle(&network);
    let corner = Frame {
        x: DESK.0 - 700.,
        y: DESK.1 - 500.,
        w: 700.,
        h: 500.,
    };
    assert!(layout.set_frame(1, corner, DESK, &network));
    let small = (600., 400.);
    layout.measure(small);
    layout.settle(&network);
    for frame in layout.panes.iter().filter_map(|pane| pane.frame) {
        assert!(frame.x >= 0. && frame.y >= 0., "{frame:?}");
        assert!(
            frame.x + frame.w <= small.0 && frame.y + frame.h <= small.1,
            "{frame:?} on {small:?}"
        );
    }
}

#[test]
fn a_window_is_never_narrower_than_its_view() {
    let network = crate::runtime::Network::new();
    let narrow = Frame {
        x: 100.,
        y: 100.,
        w: 10.,
        h: 400.,
    };
    assert_eq!(narrow.clamped(DESK, 682.).w, 682.);
    assert_eq!(narrow.clamped((600., 400.), 682.).w, 600., "the desk");
    let least = narrow.clamped((230., 150.), 682.);
    assert_eq!(
        (least.x, least.y, least.w, least.h),
        (0., 0., 230., 150.),
        "a desk smaller than a pane's least, as large letters leave it"
    );
    crate::runtime::seat_for_test(&network, "layout-wide-view", 680);
    let mut layout = Layout::default();
    layout.split("layout-wide-view");
    layout.place(DESK, &network);
    assert_eq!(layout.panes[0].min_width(&network), 682.);
    assert!(layout.set_frame(0, narrow, DESK, &network));
    assert_eq!(layout.panes[0].frame.unwrap().w, 682.);
    crate::runtime::seat_for_test(&network, "layout-narrow-view", 280);
    assert_eq!(
        Pane::new("layout-narrow-view").min_width(&network),
        MIN_WIDTH
    );
}

#[test]
fn a_window_opens_at_the_width_its_view_asks() {
    let network = crate::runtime::Network::new();
    let opened = |program: &'static str, desk: (f32, f32)| {
        let mut layout = Layout::default();
        layout.split(program);
        layout.place(desk, &network);
        layout
    };
    crate::runtime::seat_for_test(&network, "layout-asks-wide", 560);
    crate::runtime::width_for_test(&network, "layout-asks-wide", 1200);
    let mut layout = opened("layout-asks-wide", DESK);
    let first = layout.panes[0].frame.unwrap();
    assert_eq!(first.w, 1202., "the width and its border, past the share");
    assert_eq!(first.x * 2. + first.w, DESK.0, "centred");
    layout.split("layout-asks-wide");
    layout.place(DESK, &network);
    let second = layout.panes[1].frame.unwrap();
    assert_eq!(
        (second.x, second.y, second.w),
        (first.x + CASCADE, first.y + CASCADE, 1202.),
        "cascaded"
    );
    let narrow = (1000., 700.);
    let frame = opened("layout-asks-wide", narrow).panes[0].frame.unwrap();
    assert_eq!((frame.x, frame.w), (0., narrow.0), "the desk");
    crate::runtime::seat_for_test(&network, "layout-asks-under-its-min", 900);
    crate::runtime::width_for_test(&network, "layout-asks-under-its-min", 600);
    let frame = opened("layout-asks-under-its-min", DESK).panes[0]
        .frame
        .unwrap();
    assert_eq!(frame.w, 902., "the view's minimum and its border");
    crate::runtime::seat_for_test(&network, "layout-asks-nothing", 560);
    let frame = opened("layout-asks-nothing", DESK).panes[0].frame.unwrap();
    assert_eq!(
        frame.w,
        (DESK.0 * NEW_WINDOW_DESK_SHARE.0).round(),
        "the share"
    );
}

#[test]
fn a_late_width_widens_only_a_window_the_person_left_alone() {
    let network = crate::runtime::Network::new();
    let programs = [
        "layout-late-alone",
        "layout-late-sized",
        "layout-late-right",
    ];
    let mut layout = Layout::default();
    for program in programs {
        layout.split(program);
    }
    layout.measure(DESK);
    layout.settle(&network);
    let left = layout.panes[0].frame.unwrap();
    assert_eq!(
        (left.w, left.x * 2. + left.w),
        ((DESK.0 * NEW_WINDOW_DESK_SHARE.0).round(), DESK.0),
        "no view yet: the share, centred"
    );
    assert!(layout.set_frame(0, left, DESK, &network));
    assert!(!layout.panes[0].by_hand, "a press that moves nothing");
    let by_hand = Frame {
        w: 700.,
        ..layout.panes[1].frame.unwrap()
    };
    assert!(layout.set_frame(1, by_hand, DESK, &network));
    layout.panes[2].frame.as_mut().unwrap().x = 500.;
    for program in programs {
        crate::runtime::seat_for_test(&network, program, 560);
        crate::runtime::width_for_test(&network, program, 1200);
    }
    layout.settle(&network);
    let widened = layout.panes[0].frame.unwrap();
    assert_eq!(
        (widened.w, widened.y),
        (1202., left.y),
        "the width and its border"
    );
    assert_eq!(widened.x * 2. + widened.w, DESK.0, "about its own centre");
    let right = layout.panes[2].frame.unwrap();
    assert_eq!((right.x, right.w), (DESK.0 - 1202., 1202.), "on the desk");
    assert_eq!(layout.panes[1].frame, Some(by_hand), "the person's");
}

#[test]
fn filling_the_desk_and_filling_it_again_leaves_every_frame_as_it_was() {
    let mut layout = held_pair();
    let frames = |layout: &Layout| {
        layout
            .panes
            .iter()
            .map(|pane| pane.frame)
            .collect::<Vec<_>>()
    };
    let before = frames(&layout);
    layout.toggle_fill();
    assert!(layout.filled);
    assert_eq!(frames(&layout), before, "fill rewrites no frame");
    layout.toggle_fill();
    assert!(!layout.filled);
    assert_eq!(frames(&layout), before);
    layout.clear();
    layout.toggle_fill();
    assert!(!layout.filled, "an empty desk has nothing to fill");
}

#[test]
fn fill_stays_on_as_windows_come_forward_until_the_last_one_closes() {
    let mut layout = held_pair();
    layout.toggle_fill();
    assert!(layout.focus(0));
    assert!(layout.cycle(true));
    layout.split("calendar");
    layout.popin(Pane::new("files"));
    assert!(layout.filled, "kept through focus, cycle, split, pop-in");
    layout.close(layout.focused);
    assert!(layout.filled, "the window beneath the front fills");
    while layout.panes.len() > 1 {
        layout.close(0);
    }
    assert!(layout.filled);
    layout.close(0);
    assert!(!layout.filled, "the last window closed");
}

#[test]
fn a_filled_desk_is_the_window_in_front_wherever_it_is_pressed() {
    let mut layout = tiled(&[
        ("chat", part(700., 430., 600., 400.)),
        ("files", part(20., 20., 400., 300.)),
    ]);
    layout.measure(DESK);
    assert_eq!(layout.under((800., 500.)), Some(0), "the window there");
    layout.toggle_fill();
    assert_eq!(layout.under((800., 500.)), Some(1), "the window in front");
    assert_eq!(layout.under((DESK.0 + 5., 500.)), None, "off the desk");
}

#[test]
fn a_title_is_set_once_and_empty_is_none() {
    let mut layout = held_pair();
    let instance = layout.panes[1].instance;
    assert!(layout.set_title(instance, Some("#general".into())));
    assert_eq!(layout.panes[1].title.as_deref(), Some("#general"));
    assert_eq!(layout.panes[0].title, None, "the other pane's own");
    assert!(
        !layout.set_title(instance, Some("#general".into())),
        "the same"
    );
    assert!(layout.set_title(instance, Some(String::new())));
    assert_eq!(layout.panes[1].title, None, "empty is none");
    assert!(!layout.set_title(instance, None));
    assert!(
        !layout.set_title(u64::MAX, Some("gone".into())),
        "no such pane"
    );
}

fn part(x: f32, y: f32, w: f32, h: f32) -> Option<Frame> {
    Some(Frame { x, y, w, h })
}

fn tiled(frames: &[(&'static str, Option<Frame>)]) -> Layout {
    let mut layout = Layout::default();
    for &(program, frame) in frames {
        layout.split(program);
        layout.panes[layout.focused].frame = frame;
    }
    layout
}

#[test]
fn closing_a_window_leaves_the_others_where_they_are() {
    let (left, top) = (part(12., 12., 688., 836.), part(700., 12., 688., 418.));
    let mut layout = tiled(&[
        ("chat", left),
        ("files", top),
        ("calendar", part(700., 430., 688., 418.)),
    ]);
    layout.close(2);
    assert_eq!(layout.panes[0].frame, left);
    assert_eq!(layout.panes[1].frame, top);
    layout.close(0);
    assert_eq!(layout.panes[0].frame, top);
}

#[test]
fn a_resized_desk_scales_every_window_with_it() {
    let network = crate::runtime::Network::new();
    let mut layout = tiled(&[
        ("chat", part(12., 12., 688., 836.)),
        (EMPTY, part(700., 12., 688., 836.)),
    ]);
    layout.measure(DESK);
    let small = Frame {
        x: 100.,
        y: 80.,
        w: 500.,
        h: 400.,
    };
    layout.split("files");
    layout.place(DESK, &network);
    layout.set_frame(2, small, DESK, &network);
    let big = (DESK.0 * 1.6, DESK.1 * 1.5);
    layout.measure(big);
    layout.settle(&network);
    let (left, right) = (
        layout.panes[0].frame.unwrap(),
        layout.panes[1].frame.unwrap(),
    );
    assert_eq!((left.x, left.y), (INSET, INSET));
    assert_eq!(left.x + left.w, right.x, "edge to edge stays flush");
    assert_eq!(right.x + right.w, big.0 - INSET);
    assert_eq!(left.h, big.1 - 2. * INSET);
    let floating = layout.panes[2].frame.unwrap();
    let share = |at: f32, of: f32, desk: f32| {
        (at - INSET) / (desk - 2. * INSET) - (of - INSET) / (DESK.0 - 2. * INSET)
    };
    assert!(share(floating.x, small.x, big.0).abs() < 1e-4);
    layout.measure(DESK);
    layout.settle(&network);
    let back = layout.panes[2].frame.unwrap();
    for (a, b) in [
        (back.x, small.x),
        (back.y, small.y),
        (back.w, small.w),
        (back.h, small.h),
    ] {
        assert!((a - b).abs() < 1e-3, "{back:?} != {small:?}");
    }
    assert_eq!(
        layout.panes[0].frame.unwrap().w + layout.panes[1].frame.unwrap().w,
        DESK.0 - 2. * INSET
    );
}

#[test]
fn the_menu_bar_fills_an_empty_window_focuses_an_open_one_else_opens_another() {
    let mut layout = Layout::default();
    layout.split(EMPTY);
    let empty = layout.panes[0].instance;
    assert!(layout.open("chat", Seat::Root));
    assert_eq!((layout.panes.len(), layout.panes[0].program), (1, "chat"));
    assert_ne!(layout.panes[0].instance, empty);
    assert!(layout.open("files", Seat::Root), "a window of its own");
    assert_eq!((layout.panes.len(), layout.focused), (2, 1), "and the keys");
    assert!(layout.open("chat", Seat::Root));
    assert_eq!((layout.panes.len(), layout.focused), (2, 0));
}

#[test]
fn a_programs_root_takes_only_a_pane_showing_its_root_and_a_route_takes_any_of_its_panes() {
    for program in ["chat", "pages"] {
        let mut layout = Layout::default();
        layout.split(program);
        layout.panes[0].item = Some("an-item".into());
        layout.open(program, Seat::Root);
        assert_eq!(
            (layout.panes.len(), layout.focused),
            (2, 1),
            "{program}'s root opens beside its open item"
        );
        assert_eq!(layout.panes[1].item, None);
        layout.open(program, Seat::Root);
        assert_eq!(
            (layout.panes.len(), layout.focused),
            (2, 1),
            "{program}'s root shown already is focused, not opened twice"
        );
        layout.open(program, Seat::Any);
        assert_eq!(
            (layout.panes.len(), layout.focused),
            (2, 0),
            "a route still goes to {program}'s first pane"
        );
    }
}

#[test]
fn cycling_visits_every_window_and_back_returns() {
    let mut layout = Layout::default();
    for program in ["chat", "files", "calendar"] {
        layout.split(program);
    }
    let mut seen = vec![];
    for _ in 0..3 {
        assert!(layout.cycle(true));
        assert_eq!(*layout.stacking().last().unwrap(), layout.focused);
        seen.push(layout.focused);
    }
    assert_eq!(seen, vec![0, 1, 2]);
    assert!(layout.cycle(false));
    assert_eq!(layout.focused, 1);
    assert!(layout.cycle(true));
    assert_eq!(layout.focused, 2);
    layout.close(layout.focused);
    assert_eq!(layout.panes.len(), 2);
    assert_eq!(layout.focused, 1, "the one beneath takes focus");
    layout.close(0);
    assert!(!layout.cycle(true), "one window has nowhere to go");
}

fn held_pair() -> Layout {
    let network = crate::runtime::Network::new();
    let mut layout = Layout::default();
    layout.split("chat");
    layout.split("files");
    layout.place(DESK, &network);
    layout
}

#[test]
fn the_keyboard_holds_a_window_once_it_has_a_frame() {
    let network = crate::runtime::Network::new();
    let mut layout = Layout::default();
    layout.split("chat");
    layout.hold(0);
    assert_eq!(layout.held, None, "no frame yet: nothing to move");
    layout.place(DESK, &network);
    layout.hold(5);
    assert_eq!(layout.held, None, "no such window");
    layout.hold(0);
    assert_eq!(
        layout.held.map(|held| held.instance),
        Some(layout.panes[0].instance)
    );
    layout.hold(0);
    assert_eq!(layout.held, None, "holding it again lets it go");
}

#[test]
fn letting_go_keeps_the_window_or_puts_it_back_as_it_was() {
    let network = crate::runtime::Network::new();
    let mut layout = held_pair();
    let before = layout.panes[1].frame.unwrap();
    layout.hold(1);
    let moved = Frame {
        x: before.x + 40.,
        ..before
    };
    layout.set_frame(1, moved, DESK, &network);
    layout.release(true, DESK, &network);
    assert_eq!(layout.held, None);
    assert_eq!(layout.panes[1].frame, Some(moved), "kept");

    layout.hold(1);
    layout.set_frame(1, Frame { w: 500., ..moved }, DESK, &network);
    layout.release(false, DESK, &network);
    assert_eq!(layout.panes[1].frame, Some(moved), "put back");
}

#[test]
fn a_hold_leaves_fill_and_escape_puts_it_back() {
    let network = crate::runtime::Network::new();
    let mut layout = held_pair();
    layout.toggle_fill();
    let frame = layout.panes[1].frame;
    layout.hold(1);
    assert!(!layout.filled, "held: the window at its frame, to move");
    let now = frame.unwrap();
    layout.set_frame(
        1,
        Frame {
            x: now.x + 20.,
            ..now
        },
        DESK,
        &network,
    );
    layout.release(false, DESK, &network);
    assert_eq!((layout.panes[1].frame, layout.filled), (frame, true));
    layout.hold(1);
    layout.release(true, DESK, &network);
    assert!(!layout.filled, "kept: fill stays off");
}

#[test]
fn a_hold_ends_when_another_window_comes_to_the_front() {
    let network = crate::runtime::Network::new();
    let mut layout = held_pair();
    layout.hold(1);
    layout.settle(&network);
    assert!(layout.held.is_some());
    layout.focus(0);
    layout.settle(&network);
    assert_eq!(layout.held, None);
}

#[test]
fn a_snapped_window_takes_its_half_of_the_desk_and_leaves_fill() {
    let network = crate::runtime::Network::new();
    let mut layout = Layout::default();
    layout.split("chat");
    layout.measure(DESK);
    layout.place(DESK, &network);
    layout.toggle_fill();
    let (w, h) = (DESK.0 - 2. * INSET, DESK.1 - 2. * INSET);
    for (side, want) in [
        (Side::Left, part(INSET, INSET, w / 2., h)),
        (Side::Right, part(INSET + w / 2., INSET, w / 2., h)),
        (Side::Top, part(INSET, INSET, w, h / 2.)),
        (Side::Bottom, part(INSET, INSET + h / 2., w, h / 2.)),
    ] {
        layout.snap(side, &network);
        assert_eq!(layout.panes[0].frame, want, "{side:?}");
        assert!(!layout.filled, "{side:?}");
        assert!(layout.panes[0].by_hand, "{side:?}");
    }
}

#[test]
fn a_half_narrower_than_the_window_allows_stays_on_the_desk() {
    let network = crate::runtime::Network::new();
    let narrow = (500., 400.);
    let mut layout = Layout::default();
    layout.split("chat");
    layout.measure(narrow);
    layout.place(narrow, &network);
    for side in [Side::Left, Side::Right] {
        layout.snap(side, &network);
        let frame = layout.panes[0].frame.unwrap();
        assert_eq!(frame.w, MIN_WIDTH, "{side:?}");
        assert!(
            frame.x >= 0. && frame.x + frame.w <= narrow.0,
            "{side:?}: {frame:?}"
        );
    }
}

#[test]
fn a_window_is_beneath_only_where_the_windows_above_it_cover_it_and_its_grips() {
    let pane = |program, z, x, y, w, h| Pane {
        frame: Some(Frame { x, y, w, h }),
        z,
        ..Pane::new(program)
    };
    let layout = Layout::restored(
        vec![
            pane("harness", 1, 100., 100., 400., 300.),
            pane("chat", 2, 50., 50., 300., 500.),
            pane("telegram", 3, 340., 80., 600., 500.),
        ],
        2,
        false,
        Some(DESK),
    );
    assert!(layout.beneath(0), "two windows above cover it between them");
    assert!(!layout.beneath(1));
    assert!(!layout.beneath(2), "nothing is above the top window");
    let mut gap = layout.clone();
    gap.panes[2].frame = Some(Frame {
        x: 360.,
        y: 80.,
        w: 600.,
        h: 500.,
    });
    assert!(!gap.beneath(0), "a strip between them shows it");
    let mut grips = layout.clone();
    grips.panes[1].frame = Some(Frame {
        x: 100.,
        y: 50.,
        w: 250.,
        h: 500.,
    });
    assert!(!grips.beneath(0), "its grips past its left edge show");
    let mut past_the_desk = layout.clone();
    past_the_desk.panes[0].frame = Some(Frame {
        x: 100.,
        y: 100.,
        w: 1310.,
        h: 300.,
    });
    past_the_desk.panes[2].frame = Some(Frame {
        x: 340.,
        y: 80.,
        w: 1060.,
        h: 500.,
    });
    assert!(
        past_the_desk.beneath(0),
        "what runs past the desk's edge shows nowhere"
    );
    let filled = Layout::restored(layout.panes.clone(), 0, true, Some(DESK));
    assert!(!filled.beneath(0), "the window filling the desk");
}

#[test]
fn only_a_filled_window_covers_the_others() {
    let pane = |program, z, x, y, w, h| Pane {
        frame: Some(Frame { x, y, w, h }),
        z,
        ..Pane::new(program)
    };
    let panes = vec![
        pane("harness", 1, 100., 100., 400., 300.),
        pane("chat", 2, 50., 50., 600., 500.),
        pane("telegram", 3, 0., 0., DESK.0, DESK.1),
    ];
    let covered = |filled| {
        let layout = Layout::restored(panes.clone(), 1, filled, Some(DESK));
        [0, 1, 2].map(|index| layout.covered(index))
    };
    assert_eq!(covered(false), [false; 3], "windows over it leave it drawn");
    assert_eq!(covered(true), [true, false, true], "chat fills the desk");
}

/// Help beneath a program's window, which last had the keys.
fn help_beneath(program: Frame, filled: bool) -> Layout {
    let pane = |program, z, frame| Pane {
        frame: Some(frame),
        z,
        ..Pane::new(program)
    };
    let help = Frame {
        x: 100.,
        y: 100.,
        w: 400.,
        h: 300.,
    };
    let panes = vec![pane(HELP, 1, help), pane("chat", 2, program)];
    Layout::restored(panes, 1, filled, Some(DESK))
}

#[test]
fn a_pane_off_the_desk_covers_nothing_and_has_no_keys_and_is_back_in_front() {
    let over = Frame {
        x: 50.,
        y: 50.,
        w: 600.,
        h: 500.,
    };
    for filled in [true, false] {
        let mut layout = help_beneath(over, filled);
        assert_eq!(layout.covered(0), filled);
        layout.set_unread(true);
        assert!(!layout.covered(0), "filled: {filled}");
        assert!(layout.covered(1));
        assert_eq!(layout.stacking(), [0]);
        assert_eq!(layout.front(), Some(0), "what a key acts on");
        assert_eq!(layout.under((200., 200.)), Some(0));
        assert!(!layout.cycle(true), "one window is on the desk");
        layout.split(EMPTY);
        assert_eq!(layout.panes.len(), 2, "nothing to find a program in");
        layout.set_unread(false);
        assert_eq!(layout.front(), Some(1), "chat is where it was");
        assert_eq!((layout.covered(0), layout.fills(1)), (filled, filled));
    }
}

#[test]
fn a_window_raised_over_a_pane_off_the_desk_stays_raised() {
    let beside = Frame {
        x: 300.,
        y: 200.,
        w: 600.,
        h: 500.,
    };
    let mut layout = help_beneath(beside, false);
    let both = (400., 300.);
    assert_eq!(layout.under(both), Some(1));
    layout.set_unread(true);
    assert_eq!(layout.under(both), Some(0));
    assert_eq!(layout.under((800., 600.)), None, "chat is not there");
    assert!(
        layout.focus(0),
        "the press counts, though Help was in front"
    );
    layout.set_unread(false);
    assert_eq!((layout.front(), layout.under(both)), (Some(0), Some(0)));
    layout.close(0);
    layout.set_unread(true);
    assert_eq!(layout.front(), None, "a key acts on no window");
}

#[test]
fn a_window_keeps_its_text_size_as_another_view_loads_into_it() {
    let mut layout = Layout::default();
    layout.load("chat");
    let instance = layout.panes[0].instance;
    let size = Some(TextSize::of_points(Some(21)));
    assert!(layout.set_text_size(instance, size));
    assert!(!layout.set_text_size(instance, size), "unchanged");
    layout.load("files");
    assert_eq!(layout.panes[0].program, "files");
    assert_eq!(layout.panes[0].text_size, size);
    layout.split("chat");
    assert_eq!(
        layout.panes[1].text_size, None,
        "a new window starts at every window's size"
    );
}

#[test]
fn a_pane_holds_what_it_was_opened_for_until_its_view_goes_elsewhere() {
    let mut layout = Layout::default();
    let instance = layout.open_new("chat", Some("general".into()), None, true);
    let holds = |layout: &Layout, item: &str| layout.panes.iter().any(|p| p.holds("chat", item));
    assert!(holds(&layout, "general"), "its view has said nothing yet");
    assert!(!holds(&layout, "random"));
    assert!(!layout.panes[0].holds("files", "general"));
    assert!(!Seat::Root.takes(&layout.panes[0], "chat"));
    layout.set_showing(instance, Some("general/1".into()));
    assert!(holds(&layout, "general"), "its place's item is still asked");
    layout.set_item(instance, Some("general".into()));
    assert!(holds(&layout, "general"));
    layout.set_showing(instance, Some("random".into()));
    assert!(!holds(&layout, "general"), "the view went elsewhere");
    layout.set_item(instance, Some("random".into()));
    assert!(holds(&layout, "random"));
    layout.set_showing(instance, None);
    assert!(Seat::Root.takes(&layout.panes[0], "chat"));
}
