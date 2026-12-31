//! `ducktape-screens <folder>` draws each screen that the folder's `manifest.json` names, as
//! `view::testing::export_screens` writes it, to a PNG beside its frame, and lays them all on sheets,
//! `sheet-1.png` on, a screen light and dark side by side: a few pictures to look at, not dozens.
mod atlas;
mod os;
mod painter;
mod sheet;
#[cfg(all(test, target_os = "linux"))]
mod tests;

use anyhow::{Context as _, Result, bail};
use design::type_scale::Step;
use ducktape_host::{fonts, letters::Lettered as _, render, runtime::pictures::Pictures, theme};
use gpui_kit::component::{ActiveTheme as _, Root, Theme, ThemeMode};
use gpui_kit::{
    App, AppContext as _, Context, Div, Entity, FontWeight, HeadlessAppContext, IntoElement,
    ParentElement as _, PlatformHeadlessRenderer, PlatformTextSystem as _, Render, Styled as _,
    Window, div, px, size,
};
use gpui_renderer_wgpu::CosmicTextSystem;
use image::{DynamicImage, RgbaImage};
use serde::Deserialize;
use std::{borrow::Cow, path::Path, process::ExitCode, sync::Arc, time::Duration};

/// The faces the app draws an emoji and a family nobody installed in, where a system has its own.
const EMOJI: &[u8] = include_bytes!("../../../assets/fonts/NotoColorEmoji.ttf");
const MISSING: &[u8] = include_bytes!("../../../assets/fonts/IBMPlexSans-Regular.ttf");

/// How long a screen has been up when its picture is taken: a face or a picture has faded in by then.
const SETTLES: Duration = Duration::from_secs(1);

#[derive(Deserialize)]
struct Screen {
    name: String,
    theme: String,
    width: f32,
    height: f32,
    touch: bool,
}

struct Drawn {
    view: Entity<render::ViewTree>,
}

impl Render for Drawn {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        framed(cx).child(self.view.clone())
    }
}

struct Label(String);

impl Render for Label {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        framed(cx)
            .set_in(Step::Body.pointer())
            .font_weight(FontWeight::MEDIUM)
            .child(self.0.clone())
    }
}

fn framed(cx: &App) -> Div {
    let mut frame = div();
    frame.text_style().font_fallbacks = Some(fonts::fallback_chain());
    frame.text_style().font_family = Some(fonts::FAMILY_UI.into());
    frame
        .size_full()
        .bg(cx.theme().background)
        .text_color(cx.theme().foreground)
}

fn text_system() -> Result<CosmicTextSystem> {
    let system = CosmicTextSystem::new_without_system_fonts(fonts::FAMILY_UI);
    let faces = fonts::BUNDLED_FACES.iter().copied().chain([EMOJI, MISSING]);
    system.add_fonts(faces.map(Cow::Borrowed).collect())?;
    Ok(system)
}

fn draw<V: Render>(
    size: (f32, f32),
    dark: bool,
    view: impl FnOnce(&mut Window, &mut Context<V>) -> V,
) -> Result<RgbaImage> {
    drawn_by(
        || Ok(Box::new(painter::Painter::default())),
        size,
        dark,
        view,
    )
}

fn drawn_by<V: Render>(
    painter: impl Fn() -> Result<Box<dyn PlatformHeadlessRenderer>> + 'static,
    (width, height): (f32, f32),
    dark: bool,
    view: impl FnOnce(&mut Window, &mut Context<V>) -> V,
) -> Result<RgbaImage> {
    let text = Arc::new(text_system()?);
    let assets = Arc::new(gpui_kit::assets::AllAssets);
    let mut cx = HeadlessAppContext::with_platform(text, assets, move || painter().map(Some));
    cx.update(|cx| {
        gpui_kit::init(cx);
        cx.set_reduce_motion(true);
        theme::configure_native_theme(cx);
        let mode = if dark {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        };
        Theme::change(mode, None, cx);
    });
    let window = cx.open_window(size(px(width), px(height)), |window, cx| {
        let view = cx.new(|cx| view(window, cx));
        cx.new(|cx| Root::new(view, window, cx))
    })?;
    cx.run_until_parked();
    cx.update_window(window.into(), |_, window, cx| window.draw(cx).clear(cx))?;
    cx.advance_clock(SETTLES);
    cx.run_until_parked();
    cx.update_window(window.into(), |_, window, cx| window.draw(cx).clear(cx))?;
    cx.capture_screenshot(window.into())
}

fn screen(folder: &Path, screen: &Screen) -> Result<RgbaImage> {
    let named = folder.join(format!("{}.frame", screen.name));
    let bytes =
        std::fs::read(&named).with_context(|| format!("{} can't be read", named.display()))?;
    let mut frame: view_wire::Frame = view_wire::decode(&bytes)
        .map_err(|why| anyhow::anyhow!("{} is no frame: {why}", named.display()))?;
    let mut styles = view_wire::Styles::default();
    view_wire::sanitize(&mut frame, &mut styles)
        .map_err(|why| anyhow::anyhow!("the app would refuse {}: {why:?}", screen.name))?;
    let Some(mut root) = frame.root else {
        bail!("{} holds no whole screen", named.display());
    };
    let mut pictures = Pictures::default();
    pictures.take(&mut root);
    let tree = render::Tree::of(root, styles);
    os::draws_for(screen.touch);
    draw(
        (screen.width, screen.height),
        screen.theme == "dark",
        |_, cx| Drawn {
            view: cx.new(|_| {
                let mut view = render::ViewTree::new(tree);
                view.set_pictures(pictures.held());
                view
            }),
        },
    )
}

fn run(folder: &Path) -> Result<()> {
    let manifest = folder.join("manifest.json");
    let manifest = std::fs::read(&manifest).with_context(|| {
        format!(
            "{} can't be read: a view's screens test writes it",
            manifest.display()
        )
    })?;
    let screens: Vec<Screen> = serde_json::from_slice(&manifest).context("manifest.json")?;
    let mut drawn = Vec::new();
    for one in &screens {
        let picture = screen(folder, one)?;
        picture.save(folder.join(format!("{}.png", one.name)))?;
        drawn.push((one.name.as_str(), picture));
    }
    os::draws_for(false);
    for (at, sheet) in sheet::of(&drawn, |name, width| {
        draw((width, sheet::LABEL), false, |_, _| Label(name.into()))
    })?
    .into_iter()
    .enumerate()
    {
        let path = folder.join(format!("sheet-{}.png", at + 1));
        DynamicImage::from(sheet.picture).into_rgb8().save(&path)?;
        println!("{}: {}", path.display(), sheet.names.join(", "));
    }
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let [folder] = args.as_slice() else {
        eprintln!(
            "usage: ducktape-screens <folder with the manifest.json a view's screens test wrote>"
        );
        return ExitCode::from(2);
    };
    match run(Path::new(folder)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("{why:#}");
            ExitCode::FAILURE
        }
    }
}
