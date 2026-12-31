//! `dev/screens/README.md`: the pictures of a series of view_wire frames, as the app's window shows
//! them. The renderer starts while the first frame is still on its way, and all frames share it, so a
//! picture costs its own drawing alone.
use super::*;
use gpui_kit::component::Root;
use gpui_kit::{AnyWindowHandle, HeadlessAppContext};
use picture_pixels::rendering_app;
use std::io::{BufRead, Read};
use std::path::PathBuf;

/// The first line of standard input. A frame follows as four bytes that say how long it is, least
/// first, and the bytes a view hands its host.
#[derive(serde::Deserialize)]
struct Look {
    size: [f32; 2],
    scale: f32,
    dark: bool,
    out: PathBuf,
}

struct Shown(Option<Entity<ViewTree>>);

impl Render for Shown {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        snap::framed(div().size_full().children(self.0.clone()), cx)
    }
}

/// Draws until nothing on the screen waits for another draw, such as a picture that was being read.
fn draw_through_callbacks(cx: &mut HeadlessAppContext, window: AnyWindowHandle) {
    loop {
        cx.update_window(window, |_, window, cx| window.draw(cx).clear(cx))
            .unwrap();
        cx.run_until_parked();
        let ran = cx
            .update_window(window, |_, window, cx| window.simulate_next_frame(cx))
            .unwrap();
        if ran == 0 {
            return;
        }
        cx.run_until_parked();
    }
}

fn next(from: &mut impl Read) -> Option<Vec<u8>> {
    let mut long = [0; 4];
    match from.read_exact(&mut long) {
        Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => return None,
        read => read.unwrap(),
    }
    let mut frame = vec![0; u32::from_le_bytes(long) as usize];
    from.read_exact(&mut frame).expect("a whole frame");
    Some(frame)
}

fn tree(frame: &[u8]) -> Tree {
    let mut frame: view_wire::Frame = view_wire::decode(frame).expect("a frame");
    let mut styles = view_wire::Styles::default();
    view_wire::sanitize(&mut frame, &mut styles).expect("a frame the host takes");
    Tree::of(frame.root.expect("a root"), styles)
}

/// Draws the frames of `from` one after the other, and hands each picture on.
fn drawn(from: &mut impl Read, look: &Look, mut hand: impl FnMut(image::RgbaImage)) {
    let mut cx = rendering_app(Arc::new(gpui_kit::assets::AllAssets));
    cx.update(|cx| {
        snap::theme(look.dark, cx);
        cx.set_reduce_motion(true);
    });
    let shown = cx.new(|_| Shown(None));
    let [width, height] = look.size.map(px);
    let window: AnyWindowHandle = cx
        .open_window(size(width, height), |window, cx| {
            cx.new(|cx| Root::new(shown.clone(), window, cx))
        })
        .unwrap()
        .into();
    cx.simulate_window_scale_factor_change(window, look.scale);
    while let Some(frame) = next(from) {
        let tree = tree(&frame);
        shown.update(&mut *cx, |shown, cx| {
            shown.0 = Some(cx.new(|_| ViewTree::new(tree)));
            cx.notify();
        });
        draw_through_callbacks(&mut cx, window);
        hand(cx.capture_screenshot(window).expect("a picture"));
    }
}

#[test]
fn each_frame_is_a_picture_at_the_displays_density() {
    let filled = |color| {
        let style = div().size_full().bg(rgb(color)).style().clone();
        let root = wire::Node::Container(view_wire::ContainerNode {
            id: Some(named_id("page")),
            style: view_wire::StyleId(0),
            interactivity: Default::default(),
            children: vec![],
        });
        let frame = view_wire::encode(&view_wire::Frame {
            styles: vec![crate::render::wire_style(style)],
            root: Some(root),
            ..Default::default()
        });
        [&(frame.len() as u32).to_le_bytes()[..], &frame].concat()
    };
    let look = Look {
        size: [60., 40.],
        scale: 3.,
        dark: false,
        out: PathBuf::new(),
    };
    let frames = [filled(0xff0000), filled(0x0000ff)].concat();
    let mut pictures = Vec::new();
    drawn(&mut &frames[..], &look, |picture| pictures.push(picture));
    let all = |picture: &image::RgbaImage, color| {
        assert_eq!(picture.dimensions(), (180, 120));
        assert!(picture.pixels().all(|pixel| pixel.0 == color));
    };
    assert_eq!(pictures.len(), 2);
    all(&pictures[0], [255, 0, 0, 255]);
    all(&pictures[1], [0, 0, 255, 255]);
}

#[test]
#[ignore = "draws the frames of standard input"]
fn look() {
    let mut from = std::io::stdin().lock();
    let mut line = String::new();
    from.read_line(&mut line).unwrap();
    let look: Look = serde_json::from_str(&line).expect("how to draw");
    std::thread::scope(|scope| {
        let mut at = 0;
        drawn(&mut from, &look, |picture| {
            let file = look.out.join(format!("{at}.png"));
            at += 1;
            scope.spawn(move || {
                picture
                    .save_with_format(&file, image::ImageFormat::Png)
                    .unwrap();
                println!("{}", file.display());
            });
        });
    });
}
