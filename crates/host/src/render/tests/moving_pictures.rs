//! A moving picture is a part of its window: its frames show one after another with nothing around
//! it drawn, and the window sleeps while one stands, and all through while none is seen to move.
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

fn a_recording_of_446_decoded_megabytes() -> Vec<u8> {
    let palette = [0, 0, 0, 255, 255, 255];
    let mut encoder = gif::Encoder::new(Vec::new(), 1240, 620, &palette).unwrap();
    let mut frame = |left: u16, (width, height): (u16, u16), shade: u8| {
        let frame = gif::Frame {
            left,
            width,
            height,
            buffer: vec![shade; usize::from(width) * usize::from(height)].into(),
            delay: 10,
            ..gif::Frame::default()
        };
        encoder.write_frame(&frame).unwrap();
    };
    frame(0, (1240, 620), 0);
    for at in 1..145 {
        frame(at * 8, (8, 8), 1);
    }
    encoder.into_inner().unwrap()
}

pub(super) fn picture() -> wire::Node {
    picture_of(two_frames(), (30., 6.))
}

fn picture_of(gif: Vec<u8>, (width, height): (f32, f32)) -> wire::Node {
    wire::Node::Image {
        id: Some(named_id("dots")),
        hash: 1644,
        data: Some(wire::ImageData::Encoded(gif)),
        label: None,
        image_style: wire::ImageStyle {
            grayscale: false,
            object_fit: wire::ImageObjectFit::Fill,
        },
        loading: false,
        fallback: false,
        state_children: Vec::new(),
        style: crate::render::test_style(
            div().w(px(width)).h(px(height)).flex_none().style().clone(),
        ),
        interactivity: Default::default(),
        plays: None,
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
    native.take_shown();
    let (shown, taken) = played(&mut native);
    let changes = shown.windows(2).filter(|pair| pair[0] != pair[1]).count();
    assert!(
        (3..=4).contains(&changes),
        "two rounds of two frames changed {changes} times"
    );
    assert!(taken <= 8, "{taken} display frames for four of the picture");
    assert_eq!(
        renders("moving-picture"),
        drawn,
        "a frame of the picture rendered the view around it"
    );
    let regions = native.take_shown();
    let picture = gpui_kit::Bounds::new(point(px(0.), px(0.)), size(px(30.), px(6.)));
    let picture = picture.dilate(px(2.)).scale(2.);
    assert!(
        !regions.is_empty()
            && regions
                .iter()
                .all(|region| region.union(&picture) == picture),
        "a frame of the picture showed {regions:?}"
    );
}

#[gpui_kit::test]
fn a_gif_far_past_the_picture_memory_plays_at_its_pace(cx: &mut gpui_kit::TestAppContext) {
    let _perf = crate::perf::on_for_test();
    let recording = picture_of(a_recording_of_446_decoded_megabytes(), (620., 310.));
    let mut native = opened(container("root", [recording]), "long-gif", cx);
    let (shown, _) = played(&mut native);
    let changes = shown.windows(2).filter(|pair| pair[0] != pair[1]).count();
    assert_eq!(changes, 15, "a frame every tenth of a second");
    let [picture] = &native.update(|_, cx| ViewTree::rasters_for_test(cx))[..] else {
        panic!("one picture is held");
    };
    let entries = native.update(|window, _| window.image_atlas_entries(picture));
    assert_eq!(entries, 1, "frames of it in the atlas");
}

#[gpui_kit::test]
fn a_moving_picture_stands_still_behind_another_window_and_goes_on_from_there(
    cx: &mut gpui_kit::TestAppContext,
) {
    let _perf = crate::perf::on_for_test();
    let mut native = opened(container("root", [picture()]), "moving-behind", cx);
    let at = |native: &mut gpui_kit::VisualTestContext| {
        shown_of(&native.update(|_, cx| ViewTree::rasters_for_test(cx))[0])
    };
    let front = native.update(|window, _| window.painted_images()[0].tile);
    let stood = at(&mut native);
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
    let back = at(&mut native);
    assert!(
        (stood..=stood + 1).contains(&back),
        "it stood at {stood} and came back at {back}"
    );
    let (shown, _) = played(&mut native);
    assert!(
        shown.windows(2).any(|pair| pair[0] != pair[1]),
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
    let held = native.update(|_, cx| ViewTree::rasters_for_test(cx));
    let (shown, _) = held[0].shown_frame().expect("the picture");
    assert_eq!(shown, 0, "it went on out of sight");
}

/// A frame of each shade, so long each, made as it is asked for.
struct Shades {
    delay: std::time::Duration,
    next: u8,
}

impl gpui_kit::MovingFrames for Shades {
    fn lasts(&self) -> std::time::Duration {
        self.delay * 256
    }

    fn next(&mut self) -> Option<(std::time::Duration, image::Frame)> {
        let shade = self.next;
        self.next = shade.wrapping_add(1);
        let pixels = image::RgbaImage::from_pixel(2, 2, image::Rgba([shade; 4]));
        let delay = image::Delay::from_saturating_duration(self.delay);
        let frame = image::Frame::from_parts(pixels, 0, 0, delay);
        Some((self.delay * u32::from(shade), frame))
    }

    fn go_to(&mut self, _: std::time::Duration) {
        unreachable!("it was sent anywhere else")
    }
}

fn endless(delay: std::time::Duration) -> std::sync::Arc<gpui_kit::RenderImage> {
    let frames = Shades { delay, next: 0 };
    std::sync::Arc::new(gpui_kit::RenderImage::moving(frames, 0).unwrap())
}

/// `Shades` has nowhere to be sent, so a picture that asked it would end the test.
#[gpui_kit::test]
fn a_picture_sent_into_a_frame_it_holds_is_there_with_none_decoded_anew(
    cx: &mut gpui_kit::TestAppContext,
) {
    use std::time::Duration;
    fn is_at(picture: &gpui_kit::RenderImage, at_ms: u64, shown: usize) {
        assert_eq!(shown_of(picture), shown, "{at_ms}");
        let played_to = picture.played_to(Duration::ZERO).expect("it moves");
        assert_eq!(played_to.at, Duration::from_millis(at_ms));
    }
    let milliseconds = Duration::from_millis;
    let picture = endless(milliseconds(100));
    cx.update(|cx| {
        for (at_ms, shown) in [(40, 0), (0, 0), (99, 0), (160, 1), (110, 1)] {
            picture.go_to(milliseconds(at_ms), cx);
            is_at(&picture, at_ms, shown);
        }
    });
    for (at_ms, shown) in [(40, 0), (160, 1)] {
        let frames = Shades {
            delay: milliseconds(100),
            next: 0,
        };
        let picture = gpui_kit::RenderImage::moving(frames, 0).unwrap();
        is_at(&picture.begun_at(milliseconds(at_ms)), at_ms, shown);
    }
}

fn shown_of(picture: &gpui_kit::RenderImage) -> usize {
    let (shown, _) = picture.shown_frame().expect("a frame");
    shown
}

/// A picture painted three times, the second time by an element with no id, which stands still.
struct Painted {
    picture: std::sync::Arc<gpui_kit::RenderImage>,
}

impl gpui_kit::Render for Painted {
    fn render(
        &mut self,
        _: &mut gpui_kit::Window,
        _: &mut gpui_kit::Context<Self>,
    ) -> impl gpui_kit::IntoElement {
        use gpui_kit::InteractiveElement as _;
        let picture = || gpui_kit::img(self.picture.clone()).size(px(20.));
        div()
            .child(picture().id("first"))
            .child(picture())
            .child(picture().id("last"))
    }
}

fn painted(
    picture: &std::sync::Arc<gpui_kit::RenderImage>,
    cx: &mut gpui_kit::TestAppContext,
) -> gpui_kit::VisualTestContext {
    cx.update(gpui_kit::init);
    let picture = picture.clone();
    let window = cx.open_window(size(px(200.), px(100.)), |_, _| Painted { picture });
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    native.update(|_, cx| cx.set_reduce_motion(false));
    native.update(|window, _| window.activate_window());
    frames(&native);
    native
}

#[gpui_kit::test]
fn a_picture_is_at_one_frame_wherever_it_plays(cx: &mut gpui_kit::TestAppContext) {
    let picture = endless(TENTH);
    let mut native = painted(&picture, cx);
    let first = shown_of(&picture);
    let at = |top: f32, native: &mut gpui_kit::VisualTestContext| {
        let images = native.update(|window, _| window.painted_images());
        let image = (images.iter()).find(|image| image.bounds.origin.y.0 == top);
        image.expect("the picture").tile
    };
    let still = at(40., &mut native);
    for next in (first + 1..).take(5) {
        native.executor().advance_clock(TENTH);
        frames(&native);
        let plays = at(0., &mut native);
        assert_eq!(plays, at(80., &mut native), "it is at two frames at once");
        assert_ne!(plays, still);
        assert_eq!(at(40., &mut native), still, "it plays with no id");
        assert_eq!(shown_of(&picture), next, "each paint moved it on");
        let entries = native.update(|window, _| window.image_atlas_entries(&picture));
        assert_eq!(entries, 2);
    }
}

#[gpui_kit::test]
fn a_frame_not_decoded_in_time_shows_as_it_lands(cx: &mut gpui_kit::TestAppContext) {
    let picture = endless(std::time::Duration::ZERO);
    let mut native = painted(&picture, cx);
    let before = shown_of(&picture);
    native.update(|window, cx| {
        for _ in 0..5 {
            window.simulate_motion(cx);
        }
    });
    let while_decoding = shown_of(&picture);
    assert!(
        while_decoding <= before + 1,
        "it showed a frame before it was decoded"
    );
    native.run_until_parked();
    assert!(
        native.simulate_scheduled_frame(),
        "the frame that landed woke no window"
    );
    assert_eq!(shown_of(&picture), while_decoding + 1);
}

#[gpui_kit::test]
fn a_frame_shown_long_after_its_time_stands_its_whole_delay(cx: &mut gpui_kit::TestAppContext) {
    let picture = endless(TENTH);
    let native = painted(&picture, cx);
    let before = shown_of(&picture);
    native.executor().advance_clock(TENTH * 5);
    frames(&native);
    frames(&native);
    assert_eq!(shown_of(&picture), before + 1, "it flashed past");
    native.executor().advance_clock(TENTH);
    frames(&native);
    assert_eq!(shown_of(&picture), before + 2);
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

fn next_after(
    native: &mut gpui_kit::VisualTestContext,
    standing: gpui_kit::AtlasTile,
) -> gpui_kit::AtlasTile {
    let next = (0..8).find_map(|_| {
        native.executor().advance_clock(TENTH);
        native.update(|window, cx| {
            window.simulate_motion(cx);
            let shown = window.painted_images()[0].tile;
            (shown != standing).then_some(shown)
        })
    });
    next.expect("the picture plays")
}

#[gpui_kit::test]
fn a_picture_the_atlas_was_told_to_let_go_is_put_back_as_it_plays_on(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(gpui_kit::init);
    let delay = image::Delay::from_numer_denom_ms(400, 1);
    let frame = |shade| {
        let pixels = image::RgbaImage::from_pixel(2, 2, image::Rgba([shade; 4]));
        image::Frame::from_parts(pixels, 0, 0, delay)
    };
    let picture = std::sync::Arc::new(gpui_kit::RenderImage::new(vec![frame(0), frame(255)]));
    let shown = picture.clone();
    let window = cx.open_window(size(px(200.), px(100.)), |_, _| SlowDraw {
        picture: shown,
        opened: 0,
    });
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    native.update(|_, cx| cx.set_reduce_motion(false));
    native.update(|window, _| window.activate_window());
    native.run_until_parked();
    native.update(crate::render::refresh_and_draw);
    let first = native.update(|window, _| window.painted_images()[0].tile);
    let second = next_after(&mut native, first);
    native
        .update(|window, _| window.drop_image(picture.clone()))
        .unwrap();
    native.update(crate::render::refresh_and_draw);
    next_after(&mut native, second);
    let shown = shown_of(&picture);
    let is_in_the_atlas =
        native.update(|window, _| window.has_image_frame_atlas_entry(picture.id, shown));
    assert!(is_in_the_atlas, "a tile the atlas gave away was drawn");
}
