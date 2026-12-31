//! One frame drawn to pixels through the headless wgpu renderer, in the app's theme and faces with
//! the bundled assets in. `ducktape-screens` (`crates/screens`) draws a view's screens to look at.
use super::*;
use gpui_kit::component::{ActiveTheme as _, Root, Theme, ThemeMode};
use picture_pixels::rendering_app;

struct Framed(Entity<ViewTree>);

impl Render for Framed {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        framed(self.0.clone(), cx)
    }
}

pub(super) fn framed(child: impl IntoElement, cx: &App) -> Div {
    let mut frame = div();
    frame.text_style().font_fallbacks = Some(crate::fonts::fallback_chain());
    frame.text_style().font_family = Some(crate::fonts::FAMILY_UI.into());
    frame
        .size_full()
        .bg(cx.theme().background)
        .text_color(cx.theme().foreground)
        .child(child)
}

pub(super) fn theme(dark: bool, cx: &mut App) {
    crate::theme::configure_native_theme(cx);
    let mode = if dark {
        ThemeMode::Dark
    } else {
        ThemeMode::Light
    };
    Theme::change(mode, None, cx);
}

fn drawn(tree: Tree, width: f32, height: f32, dark: bool) -> image::RgbaImage {
    let mut cx = rendering_app(Arc::new(gpui_kit::assets::AllAssets));
    cx.update(|cx| theme(dark, cx));
    let window = cx
        .open_window(size(px(width), px(height)), |window, cx| {
            let tree = cx.new(|_| ViewTree::new(tree));
            let framed = cx.new(|_| Framed(tree));
            cx.new(|cx| Root::new(framed, window, cx))
        })
        .unwrap();
    cx.run_until_parked();
    cx.update_window(window.into(), |_, window, cx| window.draw(cx).clear(cx))
        .unwrap();
    cx.capture_screenshot(window.into()).unwrap()
}

#[test]
fn a_bundled_icon_draws() {
    let icon = wire::Node::Svg {
        id: Some(named_id("icon")),
        source: wire::SvgSource::Asset("icons/plus.svg".into()),
        transformation: wire::SvgTransformation {
            scale: [1.0, 1.0],
            translate: [0.0, 0.0],
            rotate: 0.0,
        },
        label: None,
        style: crate::render::test_style(
            div()
                .size(px(30.))
                .text_color(rgb(0xff0000))
                .style()
                .clone(),
        ),
        interactivity: Default::default(),
    };
    let page = wire::Node::Container(view_wire::ContainerNode {
        id: Some(named_id("page")),
        style: crate::render::test_style(div().size_full().bg(rgb(0xffffff)).style().clone()),
        interactivity: Default::default(),
        children: vec![icon],
    });
    let tree = Tree::of(page, crate::render::test_styles());
    let image = drawn(tree, 60., 60., false);
    let scale = image.width() / 60;
    let inked = (0..30 * scale)
        .flat_map(|x| (0..30 * scale).map(move |y| (x, y)))
        .filter(|&(x, y)| {
            let [r, g, b, _] = image.get_pixel(x, y).0;
            r > 200 && g < 80 && b < 80
        })
        .count();
    assert!(inked > 0, "the plus draws in red inside its box");
}
