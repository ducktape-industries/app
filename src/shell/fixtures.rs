//! Debug builds only: `ducktape-app --render-tree <frame.json> [--size WxH]
//! [--theme dark]` draws one whole view_wire frame (a tree and its style
//! table, as a view test's `whole_frame` exports it) in a window, with no node.

use super::launch::initialize_rendering;
use crate::fonts::fallback_chain;
use gpui_kit::{Context, Entity, IntoElement, Render, Window};

pub(crate) fn render_tree_fixture() {
    use gpui_kit::component::{Root, Theme, ThemeMode};
    use gpui_kit::*;
    let args: Vec<_> = std::env::args().collect();
    let mut frame: view_wire::Frame = serde_json::from_slice(
        &std::fs::read(
            args.get(2)
                .expect("--render-tree <json> --size WxH --theme light|dark"),
        )
        .expect("read fixture"),
    )
    .expect("decode wire frame");
    let mut styles = view_wire::Styles::default();
    view_wire::sanitize(&mut frame, &mut styles).expect("a frame the host takes");
    let tree = crate::render::Tree {
        root: frame.root.expect("a whole frame"),
        styles,
    };
    let option = |name: &str| {
        args.windows(2)
            .find(|pair| pair[0] == name)
            .map(|pair| pair[1].clone())
    };
    let dimensions = option("--size").unwrap_or_else(|| "1100x760".into());
    let (width, height) = dimensions.split_once('x').expect("size WxH");
    let dimensions = size(
        px(width.parse().expect("width")),
        px(height.parse().expect("height")),
    );
    let dark = option("--theme").as_deref() == Some("dark");
    super::launch::application()
        .with_assets(gpui_kit::assets::AllAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            Theme::change(
                if dark {
                    ThemeMode::Dark
                } else {
                    ThemeMode::Light
                },
                None,
                cx,
            );
            initialize_rendering(cx);
            let opening = cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        point(px(0.), px(0.)),
                        dimensions,
                    ))),
                    titlebar: None,
                    app_id: Some("dev.ducktape.tree-fixture".into()),
                    ..Default::default()
                },
                move |window, cx| {
                    let tree = cx.new(|_| crate::render::ViewTree::new(tree));
                    let frame = cx.new(|_| TreeFixtureFrame { tree });
                    cx.new(|cx| Root::new(frame, window, cx))
                },
            );
            cx.spawn(async move |cx| {
                opening.await.expect("open fixture window");
                cx.update(|cx| cx.activate(true));
            })
            .detach();
        });
}

struct TreeFixtureFrame {
    tree: Entity<crate::render::ViewTree>,
}

impl Render for TreeFixtureFrame {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        use gpui_kit::component::ActiveTheme as _;
        use gpui_kit::*;
        let mut frame = div();
        frame.text_style().font_fallbacks = Some(fallback_chain());
        frame.text_style().font_family = Some(super::theme::FAMILY_UI.into());
        frame
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(self.tree.clone())
    }
}
