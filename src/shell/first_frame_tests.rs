//! A pane's size is in the host's hands before its view's first tick, and
//! the view hears it: the console as the app opens it, a view whose load
//! lands after the desk has drawn, and the body its first tick carried
//! against the body its root was laid out in.
use super::entities::Screen;
use super::layers::tests::{Seed, WINDOW, open_console};
use super::layers::{STRIP, TITLE};
use gpui_kit::{Styled as _, TestAppContext, VisualTestContext, div, px, size};
use view_wire as wire;

fn counted(program: &str, stage: &str) -> Option<u64> {
    crate::perf::snapshot(false)["views"][program][stage].as_u64()
}

#[gpui_kit::test]
fn a_views_first_tick_carries_the_body_its_pane_lays_it_out_in(cx: &mut TestAppContext) {
    const PROGRAM: &str = "first-frame-size-test";
    let _on = crate::perf::on_for_test();
    let mut seed = Seed::boot();
    seed.roster = Default::default();
    seed.center = Default::default();
    seed.screen = Screen::Desk;
    seed.active = Some(PROGRAM);
    let (app, _key, view, mut native) = open_console(seed, cx);
    let layout = native.update(|_, cx| view.read(cx).layout(cx));
    let desk = layout
        .desk
        .expect("the desk is measured before it is seeded");
    assert_eq!(layout.panes.len(), 1);
    let pane = layout.panes[0].clone();
    assert_eq!(pane.program(), Some(PROGRAM));
    let room = layout
        .frame(0)
        .expect("the pane has its room before its view loads");
    assert_eq!((room.w, room.h), desk, "all of the desk");
    assert_eq!(counted(PROGRAM, "ticks"), None, "the view has not ticked");
    let seat = app
        .seats
        .read_with(&native, |seats, _| seats.seat(pane.instance))
        .expect("the pane's seat is placed");
    assert!(
        seat.read_with(&native, |seat, _| seat.standin().is_some_and(|s| s.loads())),
        "the pane shows the load"
    );

    let card = wire::Node::Container(view_wire::ContainerNode {
        id: Some(wire::ElementIdWire::Name("card".into())),
        style: crate::render::test_style(div().size_full().style().clone()),
        interactivity: Default::default(),
        children: Vec::new(),
    });
    crate::runtime::seat_drawing_for_test(&app.net.network, PROGRAM, 900, card);
    native.run_until_parked();
    assert_eq!(counted(PROGRAM, "ticks"), Some(1), "the first tick ran");
    let body = (room.w, room.h - STRIP);
    let ticks = crate::runtime::ticks_for_test(&app.net.network, PROGRAM);
    let viewport = ticks[0].iter().find_map(|event| match event {
        wire::Event::Viewport { width, height, .. } => Some((*width, *height)),
        _ => None,
    });
    assert_eq!(
        viewport,
        Some(body),
        "the first tick carried the body: {:?}",
        ticks[0]
    );

    native.update(|window, cx| {
        window.draw(cx).clear(cx);
    });
    native.run_until_parked();
    let bounds = native.update(|window, _| {
        use gpui_kit::test::TestWindowExt as _;
        window.find(ducktape_host::render::view_id("card")).bounds()
    });
    assert_eq!(
        (f32::from(bounds.size.width), f32::from(bounds.size.height)),
        body,
        "the root is laid out in the body the tick named"
    );
}

#[gpui_kit::test]
fn a_live_windows_view_is_laid_out_in_the_whole_window(cx: &mut TestAppContext) {
    const PROGRAM: &str = "first-frame-live-test";
    let mut seed = Seed::boot();
    seed.roster = Default::default();
    seed.center = Default::default();
    seed.screen = Screen::Desk;
    let (app, _key, view, mut native) = super::layers::tests::open_live(seed, PROGRAM, cx);
    let layout = native.update(|_, cx| view.read(cx).layout(cx));
    let desk = layout.desk.expect("the desk is measured");
    assert_eq!(layout.panes.len(), 1, "the live view is seeded");
    let pane = layout.panes[0].clone();
    let seat = app
        .seats
        .read_with(&native, |seats, _| seats.seat(pane.instance))
        .expect("the pane's seat is placed");
    assert_eq!(
        seat.read_with(&native, |seat, _| seat.body()),
        Some((desk.0, desk.1 - TITLE)),
        "the body is the window's"
    );
}

#[gpui_kit::test]
fn the_first_frame_of_a_resized_window_has_its_panes_at_the_new_size(cx: &mut TestAppContext) {
    let mut seed = Seed::boot();
    seed.roster = Default::default();
    seed.center = Default::default();
    seed.screen = Screen::Desk;
    seed.active = Some("first-frame-resized-test");
    let (_app, _key, _view, mut native) = open_console(seed, cx);
    let pane = |native: &mut VisualTestContext| {
        let pane = native.debug_bounds("pane/0").expect("the pane is drawn");
        (f32::from(pane.size.width), f32::from(pane.size.height))
    };
    let (wide, tall) = pane(&mut native);
    let grown = size(px(WINDOW.0 + 200.), px(WINDOW.1 + 100.));
    native.simulate_resize(grown);
    assert_eq!(pane(&mut native), (wide + 200., tall + 100.));
}
