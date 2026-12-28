//! Where everything of a page stands, in points. A narrow window has the figure over its words, a wide one beside them. The letters are
//! as large as the reader asked for and still fit, and the figure gives up room for them first.

use std::ops::Range;

use ducktape_intro::Room;
use gpui_kit::{
    Bounds, Edges, FontFallbacks, Hsla, Pixels, ShapedLine, SharedString, Size, TextRun,
    UnderlineStyle, WindowTextSystem, bounds, font, point, px, size,
};

use super::says;
use super::story::{LAST, PAGES};
use crate::locale::Tongue;

/// From here on there is room for a figure and a column of words side by side.
const WIDE: f32 = 740.;
const MARGIN: f32 = 24.;
/// How wide the column of words is beside a figure: this much of the window, within these.
const COLUMN: f32 = 424. / 960.;
const COLUMN_WITHIN: [f32; 2] = [360., 480.];
/// A window lower than this has everything a little smaller.
const TALL: f32 = 780.;
/// A figure lower than this is none.
const LEAST_FIGURE: f32 = 80.;
/// Letters are made smaller by this much at a time until they fit, and no smaller than this.
const SMALLER: f32 = 0.94;
const SMALLEST: f32 = 0.6;
/// The least a finger presses (docs/ax.md, AX-129).
const FINGER: f32 = 44.;
/// The caption's line, and how far it is over the rule.
const CAPTION: f32 = 16.;
const CAPTION_OVER: f32 = 24.;
/// The tape is paid out this many points at a time.
const STEP: f32 = 12.;

/// How large letters are set, in points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Letters {
    pub say: f32,
    pub line: f32,
    pub row: f32,
    pub label: f32,
}

impl Letters {
    const NARROW: Self = Self {
        say: 20.,
        line: 29.,
        row: 36.,
        label: 15.,
    };
    const LOW: Self = Self {
        say: 18.,
        line: 26.,
        row: 34.,
        label: 15.,
    };
    const WIDE: Self = Self {
        say: 22.5,
        line: 33.,
        row: 42.,
        label: 16.,
    };

    fn times(self, by: f32) -> Self {
        Self {
            say: self.say * by,
            line: (self.line * by).round(),
            row: (self.row * by).round(),
            label: self.label * by,
        }
    }
}

/// How a piece of text is set.
#[derive(Clone, Copy, Debug)]
pub struct Hand {
    pub family: &'static str,
    pub size: f32,
    pub color: Hsla,
}

/// What sets the letters of a window.
#[derive(Clone, Copy)]
pub struct Setter<'a>(pub &'a WindowTextSystem);

impl Setter<'_> {
    /// One line of text, of which the first `underlined` bytes stand on a line.
    pub fn set(self, text: &str, underlined: usize, hand: Hand) -> ShapedLine {
        let mut font = font(hand.family);
        font.fallbacks = Some(FontFallbacks::from_fonts(vec![
            design::fonts::FAMILY_UI_HANGUL.to_owned(),
        ]));
        let run = |len, underline| TextRun {
            len,
            font: font.clone(),
            color: hand.color,
            background_color: None,
            underline,
            strikethrough: None,
        };
        let under = UnderlineStyle {
            thickness: px(1.),
            color: Some(hand.color),
            wavy: false,
        };
        let runs = [
            run(underlined, Some(under)),
            run(text.len() - underlined, None),
        ];
        let runs = runs.into_iter().filter(|run| run.len > 0);
        let runs: Vec<TextRun> = runs.collect();
        let text = SharedString::from(text.to_owned());
        self.0.shape_line(text, px(hand.size), &runs, None)
    }
}

/// A page's paragraph, broken into lines.
#[derive(Clone, Debug)]
pub struct Paragraph {
    pub text: String,
    /// How much of it is its claim, which is underlined.
    pub claim: usize,
    pub lines: Vec<Range<usize>>,
}

/// Breaks at spaces alone: Korean broken within a word reads as two.
fn lines(text: &str, set: &ShapedLine, wide: f32) -> Vec<Range<usize>> {
    let mut lines = Vec::new();
    let (mut from, mut fits) = (0, 0);
    let spaces = text.match_indices(' ').map(|(at, _)| at);
    for end in spaces.chain([text.len()]) {
        let long = f32::from(set.x_for_index(end) - set.x_for_index(from));
        if (long > wide) & (fits > from) {
            lines.push(from..fits);
            from = fits + 1;
        }
        fits = end;
    }
    lines.push(from..text.len());
    lines
}

impl Paragraph {
    fn of(page: usize, tongue: Tongue, say: f32, wide: f32, setter: Setter<'_>) -> Self {
        let page = &says::PAGES[page];
        let claim = page.claim.said(tongue);
        let text = format!("{claim} {}", page.rest.said(tongue));
        let hand = Hand {
            family: says::SANS,
            size: say,
            color: Hsla::default(),
        };
        let set = setter.set(&text, 0, hand);
        Self {
            lines: lines(&text, &set, wide),
            claim: claim.len(),
            text,
        }
    }
}

/// What a window leaves a page, in points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Given {
    pub size: Size<Pixels>,
    pub safe: Edges<Pixels>,
    /// Whether it is pressed with fingers.
    pub touched: bool,
    /// How many times larger than usual the reader wants letters.
    pub letters: f32,
    pub tongue: Tongue,
}

#[derive(Clone, Debug)]
pub struct Layout {
    pub size: [f32; 2],
    pub wide: bool,
    pub letters: Letters,
    /// The column of words: where it begins, and how wide it is.
    pub column: [f32; 2],
    pub top: f32,
    pub rule: f32,
    /// None where there is no room for one.
    pub figure: Option<Bounds<Pixels>>,
    pub caption: Bounds<Pixels>,
    pub say: Bounds<Pixels>,
    pub rows: f32,
    pub paragraphs: [Paragraph; PAGES],
}

pub fn rect(x: f32, y: f32, wide: f32, high: f32) -> Bounds<Pixels> {
    bounds(point(px(x), px(y)), size(px(wide), px(high)))
}

impl Layout {
    pub fn of(given: Given, setter: Setter<'_>) -> Self {
        let mut by = given.letters;
        loop {
            let (layout, fits) = Self::with(given, by, setter);
            if fits | (by <= SMALLEST) {
                return layout;
            }
            by *= SMALLER;
        }
    }

    /// With letters `by` times their size, and whether everything found room.
    fn with(given: Given, by: f32, setter: Setter<'_>) -> (Self, bool) {
        let [w, h] = [given.size.width, given.size.height].map(f32::from);
        let safe = given.safe.map(|side| f32::from(*side));
        let wide = w >= WIDE;
        let letters = match (wide, h >= TALL) {
            (true, _) => Letters::WIDE,
            (false, true) => Letters::NARROW,
            (false, false) => Letters::LOW,
        };
        let mut letters = letters.times(by);
        if given.touched {
            letters.row = letters.row.max(FINGER);
        }
        let [left, right] = [safe.left + MARGIN, w - safe.right - MARGIN];
        let column = match wide {
            true => {
                let [least, most] = COLUMN_WITHIN;
                let long = (w * COLUMN).round().clamp(least, most);
                [right - long, long]
            }
            false => [left, right - left],
        };
        let paragraphs = std::array::from_fn(|page| {
            Paragraph::of(page, given.tongue, letters.say, column[1], setter)
        });
        let most = (paragraphs.iter()).map(|one: &Paragraph| one.lines.len());
        let deep = most.max().unwrap_or_default() as f32 * letters.line;
        let foot = match wide {
            true => (safe.bottom + 14.).max(48.),
            false => (safe.bottom + 12.).max(18.),
        };
        let rows = h - foot - letters.row * PAGES as f32;
        let mut layout = Self {
            size: [w, h],
            wide,
            letters,
            column,
            top: 0.,
            rule: 0.,
            figure: None,
            caption: Bounds::default(),
            say: Bounds::default(),
            rows,
            paragraphs,
        };
        let (say, figure, over) = match wide {
            true => {
                layout.top = (safe.top + 4.).max(20.);
                layout.rule = layout.top + 40.;
                let (say, beside) = (layout.rule + 18., column[0] - MARGIN);
                layout.caption = rect(left, h - foot - CAPTION, beside - left - 18., CAPTION);
                let figure = rect(safe.left, 0., beside - safe.left, h - foot - 26.);
                (say, figure, rows - 10. - say - deep)
            }
            false => {
                layout.top = safe.top.max(16.);
                let tall = h >= TALL;
                let say = rows - if tall { 14. } else { 10. } - deep;
                layout.rule = say - 14.;
                let under = layout.rule - CAPTION_OVER;
                layout.caption = rect(left, under, right - left, CAPTION);
                let from = layout.top + if tall { 30. } else { 26. };
                let high = under - 4. - from;
                (
                    say,
                    rect(safe.left, from, w - safe.left - safe.right, high),
                    high,
                )
            }
        };
        layout.say = rect(column[0], say, column[1], deep);
        let seen = f32::from(figure.size.height) >= LEAST_FIGURE;
        layout.figure = seen.then_some(figure);
        (layout, over >= 0.)
    }

    pub fn row(&self, nth: usize) -> Bounds<Pixels> {
        let high = self.letters.row;
        let [x, wide] = self.column;
        rect(x, self.rows + high * nth as f32, wide, high)
    }

    /// What a finger or a pointer is to meet to skip, around words this wide.
    pub fn skip(&self, wide: f32) -> Bounds<Pixels> {
        let [x, long] = self.column;
        rect(x + long - wide - 20., self.top - 14., wide + 40., 49.)
    }

    /// The figure's room, and where the last page wants its tape: over the last row, as wide as that is high.
    pub fn room(&self, scale: f32) -> Room {
        let figure = self.figure.unwrap_or_default();
        let [x, wide] = self.column;
        let high = self.letters.row;
        let from = f32::from(figure.origin.x);
        let size = [figure.size.width, figure.size.height].map(f32::from);
        let middle = match self.wide {
            true => size[0] / 2. + 3.,
            false => x + wide - high / 2. - from,
        };
        Room {
            size,
            scale,
            wide: self.wide,
            tape: [middle, high],
        }
    }

    /// The last page's tape below the figure and along the last row, while it is paid out by `paid` from 0 to 1 and once it has been
    /// torn off for `torn` seconds; and how much of it is out in all.
    pub fn tape(&self, paid: f32, torn: f32) -> (f32, [Bounds<Pixels>; 2]) {
        let room = self.room(1.);
        let [hangs, left] = room.tape_hangs();
        let [middle, high] = room.tape;
        let figure = self.figure.unwrap_or_default();
        let x = (f32::from(figure.origin.x) + middle - high / 2.).round();
        let from = f32::from(figure.bottom()) - 3.;
        let along = f32::from(self.row(LAST).origin.y);
        let down = along + high - from;
        let [column, wide] = self.column;
        let run = match self.wide {
            true => column + wide - x,
            false => wide,
        };
        let out = left + paid * (hangs + down + run);
        let out = (out / STEP).floor() * STEP;
        let falls = room.tape_falls(torn) - hangs * 0.5;
        let falls = falls.clamp(0., down);
        let hung = (out - hangs + 3.).clamp(0., down);
        let first = rect(x, from + falls, high, (hung - falls).max(0.));
        let far = match torn > 0. {
            true => 0.,
            false => (out - hangs - down).clamp(0., run),
        };
        let begins = if self.wide { x } else { x + high - far };
        (out, [first, rect(begins, along, far, high)])
    }
}
