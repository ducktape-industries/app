//! `text.measure`: how big a view's runs draw in the faces the app draws them in, in the view's
//! style units, measured at the drawn size and divided by the text scale `scaled` multiplies by.
use gpui_kit::{App, FontWeight, SharedString, TextStyle, Window, px};
use view_wire::methods::{TextRun, TextSize};

pub fn measure_text(
    runs: &[TextRun],
    scale: Option<f32>,
    window: &Window,
    cx: &App,
) -> Vec<TextSize> {
    let by = scale.unwrap_or(1.);
    runs.iter()
        .map(|run| measured(run, by, window, cx))
        .collect()
}

fn measured(run: &TextRun, by: f32, window: &Window, cx: &App) -> TextSize {
    use gpui_kit::component::ActiveTheme as _;
    let named: SharedString = match run.family.is_empty() {
        true => cx.theme().font_family.clone(),
        false => run.family.clone().into(),
    };
    let family = crate::fonts::app_family(&named);
    let size = px(run.size * by);
    let style = TextStyle {
        font_fallbacks: Some(crate::fonts::fallbacks_for(&family)),
        font_family: family,
        font_size: size.into(),
        font_weight: FontWeight(run.weight),
        ..TextStyle::default()
    };
    let lines: Vec<&str> = run.text.split('\n').collect();
    let widest = (lines.iter())
        .map(|line| {
            let runs = [style.to_run(line.len())];
            let text = SharedString::from(line.to_string());
            let shaped = window.text_system().shape_line(text, size, &runs, None);
            f32::from(shaped.width)
        })
        .fold(0., f32::max);
    let line = f32::from(style.line_height_in_pixels(window.rem_size()));
    TextSize {
        width: widest / by,
        height: line * lines.len() as f32 / by,
    }
}
