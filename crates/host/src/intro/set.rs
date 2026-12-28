//! Words on a page as they are painted.

use gpui_kit::{App, Hsla, Pixels, Point, ShapedLine, TextAlign, Window, fill, px};

use super::layout::rect;

/// One line of words: where its box begins, how high that is, and the words.
pub struct Line {
    pub at: Point<Pixels>,
    pub high: f32,
    pub words: ShapedLine,
}

/// Words that belong together.
#[derive(Default)]
pub struct Set {
    pub lines: Vec<Line>,
    /// The mark of the page that is read, by its middle.
    pub mark: Option<(Point<Pixels>, Hsla)>,
}

impl Set {
    /// Paints them from a point. A letter the renderer has no room for is left out.
    pub fn paint(&self, at: Point<Pixels>, window: &mut Window, cx: &mut App) {
        for line in &self.lines {
            let (at, high) = (at + line.at, px(line.high));
            let _ = (line.words).paint(at, high, TextAlign::Left, None, window, cx);
        }
        if let Some((middle, color)) = self.mark {
            let at = at + middle;
            let dot = rect(f32::from(at.x) - 2.5, f32::from(at.y) - 2.5, 5., 5.);
            window.paint_quad(fill(dot, color).corner_radii(px(2.5)));
        }
    }
}
