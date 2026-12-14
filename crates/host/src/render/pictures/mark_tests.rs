use super::*;
use gpui_kit::test::{TestSupportExt as _, TestWindowExt as _};

struct Tile(Option<NetworkMark>);

impl Render for Tile {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let letter = div()
            .id(crate::render::view_id("initial"))
            .child("N")
            .test_support();
        network_mark(self.0.as_ref(), px(32.), letter)
    }
}

#[gpui_kit::test]
fn the_initial_is_drawn_until_the_picture_lands_and_on_failure_or_removal(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(gpui_kit::init);
    let window = cx.open_window(size(px(64.), px(64.)), |_, _| Tile(None));
    let tile = window.root(cx).unwrap();
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    let initial = |native: &mut gpui_kit::VisualTestContext| {
        native.run_until_parked();
        native.update(crate::render::draw_frame);
        native.update(|window, _| window.try_find(crate::render::view_id("initial")).is_some())
    };
    assert!(initial(&mut native));
    for (byte, success) in [(1, true), (2, false)] {
        let key = native.update(|window, cx| {
            let picture = NetworkMark {
                digest: [byte; 32],
                network: std::sync::Weak::new(),
            };
            let ids = [format!("sha256:{}", abi::hex(&picture.digest))];
            let mut square = div().size(px(32.));
            let fit = raster_fit(square.style(), wire::ImageObjectFit::Contain, window);
            let key = blob_key(cx.default_global::<Rasters>(), 0, &ids, fit);
            let reader = Viewer::Shell(cx.new(|_| ()).downgrade());
            cx.default_global::<Rasters>()
                .decoding(key, gpui_kit::Task::ready(()), reader);
            tile.update(cx, |tile, cx| {
                tile.0 = Some(picture);
                cx.notify();
            });
            key
        });
        assert!(initial(&mut native));
        native.update(|_, cx| {
            let answer = match success {
                true => Ok(RenderImage::new(vec![image::Frame::new(
                    image::RgbaImage::new(4, 4),
                )])),
                false => Err("not in the store".to_owned()),
            };
            rasters::land(key, answer, cx);
        });
        assert_eq!(initial(&mut native), !success);
    }
    native.update(|_, cx| {
        tile.update(cx, |tile, cx| {
            tile.0 = None;
            cx.notify();
        });
    });
    assert!(initial(&mut native));
}
