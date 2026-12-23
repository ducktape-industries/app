//! A moving picture plays in its window's scene: its frames show one after another with nothing
//! rendered, and the window sleeps while one stands, and all through while none is seen to move.
use super::*;

fn two_frames() -> Vec<u8> {
    let palette = [0, 0, 0, 255, 255, 255];
    let mut encoder = gif::Encoder::new(Vec::new(), 2, 2, &palette).unwrap();
    encoder.set_repeat(gif::Repeat::Infinite).unwrap();
    for shade in [0u8, 1] {
        let frame = gif::Frame {
            width: 2,
            height: 2,
            buffer: vec![shade; 4].into(),
            delay: 40,
            ..gif::Frame::default()
        };
        encoder.write_frame(&frame).unwrap();
    }
    encoder.into_inner().unwrap()
}

fn picture() -> wire::Node {
    wire::Node::Image {
        id: Some(named_id("dots")),
        hash: 1644,
        data: Some(wire::ImageData::Encoded(two_frames())),
        label: None,
        image_style: wire::ImageStyle {
            grayscale: false,
            object_fit: wire::ImageObjectFit::Fill,
        },
        loading: false,
        fallback: false,
        state_children: Vec::new(),
        style: crate::render::test_style(div().w(px(30.)).h(px(6.)).flex_none().style().clone()),
        interactivity: Default::default(),
    }
}

const TENTH: std::time::Duration = std::time::Duration::from_millis(100);

fn frames(native: &gpui_kit::VisualTestContext) -> usize {
    native.run_until_parked();
    (0..20)
        .take_while(|_| native.simulate_scheduled_frame())
        .count()
}

fn opened(
    root: wire::Node,
    program: &'static str,
    cx: &mut gpui_kit::TestAppContext,
) -> gpui_kit::VisualTestContext {
    cx.update(gpui_kit::init);
    let key = crate::perf::Key::View {
        program,
        instance: 1,
    };
    let window = cx.open_window(size(px(200.), px(100.)), |_, _| {
        ViewTree::new(root).with_perf_key(key)
    });
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    native.update(|_, cx| cx.set_reduce_motion(false));
    native.update(|window, _| window.activate_window());
    for _ in 0..3 {
        native.update(crate::render::refresh_and_draw);
        native.run_until_parked();
    }
    for _ in 0..20 {
        native.executor().advance_clock(TENTH);
        frames(&native);
    }
    native
}

fn renders(program: &str) -> u64 {
    let counted = crate::perf::snapshot(true)["views"][format!("{program}/1")]["renders"].as_u64();
    counted.expect("the view rendered")
}

/// The tiles shown over sixteen tenths of a second, two rounds of the picture, and the display
/// frames taken for them.
fn played(native: &mut gpui_kit::VisualTestContext) -> (Vec<gpui_kit::AtlasTile>, usize) {
    let mut taken = 0;
    let shown = (0..16).map(|_| {
        native.executor().advance_clock(TENTH);
        taken += frames(native);
        let images = native.update(|window, _| window.painted_images());
        images.first().expect("the picture").tile
    });
    let shown = shown.collect();
    (shown, taken)
}

#[gpui_kit::test]
fn a_moving_picture_plays_and_its_view_renders_nothing(cx: &mut gpui_kit::TestAppContext) {
    let _perf = crate::perf::on_for_test();
    let mut native = opened(container("root", [picture()]), "moving-picture", cx);
    let drawn = renders("moving-picture");
    let (shown, taken) = played(&mut native);
    let changes = shown.windows(2).filter(|pair| pair[0] != pair[1]).count();
    assert!(
        (3..=4).contains(&changes),
        "two rounds of two frames changed {changes} times"
    );
    assert!(
        shown.iter().all(|tile| [shown[0], shown[4]].contains(tile)),
        "a frame shown again took a new tile"
    );
    assert!(taken <= 8, "{taken} display frames for four of the picture");
    assert_eq!(
        renders("moving-picture"),
        drawn,
        "a frame of the picture rendered the view around it"
    );
}

#[gpui_kit::test]
fn a_moving_picture_stands_still_behind_another_window_and_goes_on_from_there(
    cx: &mut gpui_kit::TestAppContext,
) {
    let _perf = crate::perf::on_for_test();
    let mut native = opened(container("root", [picture()]), "moving-behind", cx);
    let front = native.update(|window, _| window.painted_images()[0].tile);
    native.deactivate_window();
    frames(&native);
    let (shown, taken) = played(&mut native);
    assert_eq!(taken, 0, "behind another window it took display frames");
    assert!(
        shown.iter().all(|tile| *tile == front),
        "it moved behind another window"
    );
    native.update(|window, _| window.activate_window());
    frames(&native);
    let back = native.update(|window, _| window.painted_images()[0].tile);
    assert_eq!(back, front, "it came back at another frame");
    let (shown, _) = played(&mut native);
    assert!(
        shown.iter().any(|tile| *tile != front),
        "in front again, it stood still"
    );
    native.update(|_, cx| cx.set_reduce_motion(true));
    native.update(crate::render::refresh_and_draw);
    frames(&native);
    assert_eq!(played(&mut native).1, 0, "it moved under Reduce Motion");
}

#[gpui_kit::test]
fn a_moving_picture_out_of_sight_takes_no_frame(cx: &mut gpui_kit::TestAppContext) {
    let above = sized(
        "above",
        container("nothing", []),
        Some(fill()),
        Some(fixed(300.)),
    );
    let mut native = opened(container("root", [above, picture()]), "moving-unseen", cx);
    native.executor().advance_clock(TENTH * 16);
    assert_eq!(
        frames(&native),
        0,
        "it plays where the window does not reach"
    );
    let images = native.update(|window, _| window.painted_images());
    assert!(images.is_empty(), "it was painted out of sight");
}

struct SlowDraw {
    picture: std::sync::Arc<gpui_kit::RenderImage>,
    opened: usize,
}

impl gpui_kit::Render for SlowDraw {
    fn render(
        &mut self,
        _: &mut gpui_kit::Window,
        cx: &mut gpui_kit::Context<Self>,
    ) -> impl gpui_kit::IntoElement {
        use gpui_kit::InteractiveElement as _;
        cx.background_executor().advance_clock(TENTH);
        gpui_kit::img(self.picture.clone())
            .id(("picture", self.opened))
            .size(px(20.))
    }
}

#[gpui_kit::test]
fn a_moving_picture_opens_on_its_first_frame_however_long_the_draw_takes(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(gpui_kit::init);
    let delay = image::Delay::from_numer_denom_ms(400, 1);
    let frame = |shade| {
        let pixels = image::RgbaImage::from_pixel(2, 2, image::Rgba([shade; 4]));
        image::Frame::from_parts(pixels, 0, 0, delay)
    };
    let frames = vec![frame(0), frame(255)];
    let picture = std::sync::Arc::new(gpui_kit::RenderImage::new(frames));
    let window = cx.open_window(size(px(200.), px(100.)), |_, _| SlowDraw {
        picture,
        opened: 0,
    });
    let view = window.root(cx).unwrap();
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    native.run_until_parked();
    let first = native.update(|window, _| window.painted_images()[0].tile);
    native.update(|_, cx| cx.set_reduce_motion(false));
    native.update(|window, _| window.activate_window());
    native.run_until_parked();
    let opens_on = native.update(|window, cx| {
        view.update(cx, |view, _| view.opened += 1);
        crate::render::refresh_and_draw(window, cx);
        window.painted_images()[0].tile
    });
    assert_eq!(opens_on, first, "it opened on another frame");
    let moves = (0..8).any(|_| {
        native.executor().advance_clock(TENTH);
        native.update(|window, cx| window.simulate_motion(cx));
        native.update(|window, _| window.painted_images()[0].tile) != first
    });
    assert!(moves, "it never moved on from its first frame");
}
