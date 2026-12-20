//! A moving picture on screen leaves its window idle between its frames: drawing it asks for no next
//! frame, and its view is woken only once the picture's next frame is due on gpui's clock.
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

#[gpui_kit::test]
fn a_moving_picture_wakes_its_window_only_when_its_next_frame_is_due(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(gpui_kit::init);
    let window = cx.open_window(size(px(200.), px(100.)), |_, _| {
        ViewTree::new(container("root", [picture()]))
    });
    let tree = window.root(cx).unwrap();
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    native.update(|window, _| window.activate_window());
    for _ in 0..3 {
        native.update(crate::render::refresh_and_draw);
        native.run_until_parked();
    }
    let woken = std::rc::Rc::new(std::cell::Cell::new(0));
    let counted = woken.clone();
    native
        .update(|_, cx| cx.observe(&tree, move |_, _| counted.set(counted.get() + 1)))
        .detach();
    let asked = native.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.simulate_next_frame(cx)
    });
    assert_eq!(asked, 0, "drawing the picture asks for no next frame");
    native.run_until_parked();
    assert_eq!(
        woken.get(),
        0,
        "nothing wakes the view before the next frame is due"
    );
    native
        .executor()
        .advance_clock(std::time::Duration::from_millis(400));
    native.run_until_parked();
    assert!(
        woken.get() >= 1,
        "the view is woken once the next frame is due"
    );
}
