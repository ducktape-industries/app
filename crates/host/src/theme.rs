//! The product theme on gpui-kit: its light and dark configs from the look this
//! device chose (design crate), the app's font families, scrollbars always shown.
//! The fonts themselves live in `crate::fonts`; the shell registers them.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Chosen(pub design::Look);

impl gpui_kit::Global for Chosen {}

pub fn chosen(cx: &gpui_kit::App) -> design::Look {
    cx.try_global::<Chosen>()
        .map(|chosen| chosen.0)
        .unwrap_or_default()
}

pub fn choose(look: design::Look, cx: &mut gpui_kit::App) {
    cx.set_global(Chosen(look));
    let kit_is_up = cx.has_global::<gpui_kit::component::ThemeRegistry>();
    if kit_is_up {
        configure_native_theme(cx);
        cx.refresh_windows();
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
        registry
            .load_themes_from_str(&design::kit_theme_json(
                (&light_name, &light_palette),
                (&dark_name, &dark_palette),
            ))
            .expect("the product theme parses");
    }
    let light = with_syntax_colors(
        &registry.themes()[light_name.as_str()],
        registry.default_light_theme(),
        &light_palette,
    );
    let dark = with_syntax_colors(
        &registry.themes()[dark_name.as_str()],
        registry.default_dark_theme(),
        &dark_palette,
    );
    let theme = Theme::global_mut(cx);
    theme.light_theme = light;
    theme.dark_theme = dark;
    theme.scrollbar_mode = gpui_base::ScrollbarMode::Always;
    let mode = theme.mode;
    Theme::change(mode, None, cx);
}

fn with_syntax_colors(
    product: &std::rc::Rc<gpui_kit::component::ThemeConfig>,
    defaults: &std::rc::Rc<gpui_kit::component::ThemeConfig>,
    palette: &design::Palette,
) -> std::rc::Rc<gpui_kit::component::ThemeConfig> {
    let mut theme = (**product).clone();
    theme.font_family = Some(FAMILY_UI.into());
    theme.mono_font_family = Some(FAMILY_MONO.into());
    let mut style = defaults.highlight.clone().unwrap_or_default();
    style.editor_background = Some(hsla_of(palette.background));
    theme.highlight = Some(style);
    std::rc::Rc::new(theme)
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
