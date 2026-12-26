//! The product theme on gpui-kit: its light and dark configs from the look to draw
//! (`session::Prefs::drawn_look`), the app's font families (`crate::fonts`), scrollbars always
//! shown. Where a look's control is on screen ([`Keeps`]), a look chosen spreads from the press
//! over the last one.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Chosen(pub design::Look);

impl gpui_kit::Global for Chosen {}

pub fn chosen(cx: &gpui_kit::App) -> design::Look {
    cx.try_global::<Chosen>()
        .map(|chosen| chosen.0)
        .unwrap_or_default()
}

pub fn choose(look: design::Look, cx: &mut gpui_kit::App) {
    let kit_is_up = cx.has_global::<gpui_kit::component::ThemeRegistry>();
    if !kit_is_up {
        cx.set_global(Chosen(look));
        return;
    }
    changes(cx, |cx| {
        cx.set_global(Chosen(look));
        configure_native_theme(cx);
        #[expect(clippy::disallowed_methods, reason = "every drawing reads the look")]
        cx.refresh_windows();
    });
}

pub fn appear(
    appearance: crate::backend::Appearance,
    window: Option<&mut gpui_kit::Window>,
    cx: &mut gpui_kit::App,
) {
    use crate::backend::Appearance;
    use gpui_kit::component::{Theme, ThemeMode};
    changes(cx, |cx| match appearance {
        Appearance::Light => Theme::change(ThemeMode::Light, window, cx),
        Appearance::Dark => Theme::change(ThemeMode::Dark, window, cx),
        Appearance::System => Theme::sync_system_appearance(window, cx),
    });
}

const SPREADS: crate::motion::Motion = crate::motion::Motion {
    duration: std::time::Duration::from_millis(620),
    curve: crate::motion::Curve::EaseInOut,
    slides: true,
};

fn changes(cx: &mut gpui_kit::App, change: impl FnOnce(&mut gpui_kit::App)) {
    let was = palette(cx);
    change(cx);
    let spreads = palette(cx) != was && !crate::motion::reduced(cx);
    if spreads {
        let grown = crate::motion::Tween::start(SPREADS, cx);
        let clock = cx.background_executor().clone();
        crate::platform::spreads(std::rc::Rc::new(move || grown.at(clock.now())));
    }
}

/// Drawn beside a look's control: while it is on screen its window keeps what it last showed, for
/// the look chosen there to spread over.
#[derive(gpui_kit::IntoElement)]
pub struct Keeps;

impl gpui_kit::RenderOnce for Keeps {
    fn render(
        self,
        window: &mut gpui_kit::Window,
        cx: &mut gpui_kit::App,
    ) -> impl gpui_kit::IntoElement {
        window.use_keyed_state("keeps", cx, |window, _| {
            let window = crate::platform::reach(window.window_handle());
            window.map(crate::platform::Keeping::of)
        });
        gpui_kit::Empty
    }
}

pub fn configure_native_theme(cx: &mut gpui_kit::App) {
    use gpui_kit::component::{Theme, ThemeRegistry};
    let look = chosen(cx);
    let light_palette = look.palette(false);
    let dark_palette = look.palette(true);
    let keys: Vec<&str> = look.pairs().iter().map(|(_, key)| *key).collect();
    let keys = keys.join(" ");
    let light_name = format!("{} {keys}", design::LIGHT_THEME);
    let dark_name = format!("{} {keys}", design::DARK_THEME);
    let registry = ThemeRegistry::global_mut(cx);
    let registered = registry.themes().contains_key(light_name.as_str());
    if !registered {
        let highlights = [
            (
                light_name.as_str(),
                highlight(registry.default_light_theme(), &light_palette),
            ),
            (
                dark_name.as_str(),
                highlight(registry.default_dark_theme(), &dark_palette),
            ),
        ];
        let set =
            design::kit_theme_json((&light_name, &light_palette), (&dark_name, &dark_palette));
        registry
            .load_themes_from_str(&product_set(&set, &highlights))
            .expect("the product theme parses");
    }
    let light = registry.themes()[light_name.as_str()].clone();
    let dark = registry.themes()[dark_name.as_str()].clone();
    let theme = Theme::global_mut(cx);
    theme.light_theme = light;
    theme.dark_theme = dark;
    theme.scrollbar_mode = gpui_base::ScrollbarMode::Always;
    theme.cursor_blink = theme.cursor_blink.played_by_window();
    let mode = theme.mode;
    Theme::change(mode, None, cx);
}

fn highlight(
    defaults: &gpui_kit::component::ThemeConfig,
    palette: &design::Palette,
) -> serde_json::Value {
    let mut style = defaults.highlight.clone().unwrap_or_default();
    style.editor_background = Some(hsla_of(palette.background));
    serde_json::to_value(style).expect("a highlight style serializes")
}

fn product_set(set: &str, highlights: &[(&str, serde_json::Value)]) -> String {
    let mut set: serde_json::Value = serde_json::from_str(set).expect("the product theme parses");
    let themes = set
        .get_mut("themes")
        .and_then(serde_json::Value::as_array_mut);
    for theme in themes.into_iter().flatten() {
        theme["font.family"] = FAMILY_UI.into();
        theme["mono_font.family"] = FAMILY_MONO.into();
        let named = highlights.iter().find(|(name, _)| theme["name"] == *name);
        if let Some((_, style)) = named {
            theme["highlight"] = style.clone();
        }
    }
    set.to_string()
}

fn hsla_of(color: design::Color) -> gpui_kit::Hsla {
    let [r, g, b, a] = color;
    gpui_kit::Rgba { r, g, b, a }.into()
}

pub fn palette(cx: &gpui_kit::App) -> design::Palette {
    let dark = gpui_kit::component::Theme::global(cx).is_dark();
    chosen(cx).palette(dark)
}

pub fn hsla(color: design::Color) -> gpui_kit::Hsla {
    hsla_of(color)
}

pub use crate::fonts::{FAMILY_MONO, FAMILY_UI};

#[cfg(test)]
#[gpui_kit::test]
fn every_bar_stays_shown_through_a_theme_switch(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::component::{Theme, ThemeMode};
    cx.update(|cx| {
        gpui_kit::init(cx);
        configure_native_theme(cx);
        let shown = |cx: &gpui_kit::App| gpui_base::Theme::global(cx).scrollbar.mode();
        assert_eq!(shown(cx), gpui_base::ScrollbarMode::Always);
        Theme::change(ThemeMode::Dark, None, cx);
        assert_eq!(shown(cx), gpui_base::ScrollbarMode::Always);
        Theme::sync_system_appearance(None, cx);
        assert_eq!(shown(cx), gpui_base::ScrollbarMode::Always);
    });
}

#[cfg(test)]
#[gpui_kit::test]
fn a_chosen_look_repaints_the_kit_and_the_host_palette(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::component::{Theme, ThemeMode};
    cx.update(|cx| {
        gpui_kit::init(cx);
        configure_native_theme(cx);
        Theme::change(ThemeMode::Light, None, cx);
        assert_eq!(palette(cx), design::LIGHT);
        assert_eq!(Theme::global(cx).background, hsla(design::LIGHT.background));
        let paper = design::Look {
            preset: design::look::Preset::Paper,
            ..design::Look::default()
        };
        choose(paper, cx);
        assert_eq!(chosen(cx), paper);
        assert_eq!(palette(cx), paper.palette(false));
        assert_eq!(
            Theme::global(cx).background,
            hsla(paper.palette(false).background)
        );
        Theme::change(ThemeMode::Dark, None, cx);
        assert_eq!(
            Theme::global(cx).background,
            hsla(paper.palette(true).background)
        );
    });
}

#[cfg(test)]
#[gpui_kit::test]
fn the_kit_draws_in_the_app_faces_after_its_registry_reloads(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::component::{Theme, ThemeRegistry};
    cx.update(|cx| {
        gpui_kit::init(cx);
        configure_native_theme(cx);
    });
    cx.update(|cx| {
        let theme = Theme::global(cx);
        assert_eq!(theme.font_family.as_ref(), FAMILY_UI);
        assert_eq!(theme.mono_font_family.as_ref(), FAMILY_MONO);
        let product = |name: &str| {
            name.starts_with(design::LIGHT_THEME) || name.starts_with(design::DARK_THEME)
        };
        let registered = ThemeRegistry::global(cx).themes();
        let ours: Vec<_> = registered
            .iter()
            .filter(|(name, _)| product(name))
            .collect();
        assert_eq!(ours.len(), 2);
        for (_, config) in ours {
            assert_eq!(config.font_family.as_deref(), Some(FAMILY_UI));
            assert_eq!(config.mono_font_family.as_deref(), Some(FAMILY_MONO));
        }
    });
}

#[cfg(test)]
#[gpui_kit::test]
fn a_mode_switch_after_a_reload_paints_code_in_that_mode(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::component::{Theme, ThemeMode};
    cx.update(|cx| {
        gpui_kit::init(cx);
        configure_native_theme(cx);
    });
    let editor = |cx: &gpui_kit::App| Theme::global(cx).highlight_theme.style.editor_background;
    cx.update(|cx| {
        Theme::change(ThemeMode::Dark, None, cx);
        assert_eq!(editor(cx), Some(hsla(design::DARK.background)));
        Theme::change(ThemeMode::Light, None, cx);
        assert_eq!(editor(cx), Some(hsla(design::LIGHT.background)));
        Theme::change(ThemeMode::Dark, None, cx);
        assert_eq!(editor(cx), Some(hsla(design::DARK.background)));
    });
}
